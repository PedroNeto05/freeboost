//! Locais de limpeza compartilhados entre a limpeza rápida e o Deep Scan.
//! Tudo calculado a partir das variáveis de ambiente do usuário atual. Raízes perigosas
//! (perfil, AppData, Windows, pastas pessoais, raiz de unidade...) são recusadas em
//! `fsutil::is_dangerous_root` para toda regra larga, venha de onde vier.

use std::path::{Path, PathBuf};

use super::fsutil::Rule;

pub(crate) fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Caminho real de uma pasta conhecida do Windows (ex.: `FOLDERID_Downloads`), mesmo se o
/// usuário a moveu para outra unidade.
pub(crate) fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // SAFETY: a string devolvida é liberada com CoTaskMemFree logo depois de copiada.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// Pasta Downloads do usuário (a real, via shell; `%USERPROFILE%\Downloads` como reserva).
pub(crate) fn downloads_dir() -> Option<PathBuf> {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Downloads).or_else(|| user_profile().map(|p| p.join("Downloads")))
}

/// O Windows Update tem uma atualização baixada esperando reinício: os downloads ainda são usados.
pub(crate) fn wu_reboot_pending() -> bool {
    crate::util::registry::key_exists(
        crate::util::registry::Hive::Hklm,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    )
}

pub(crate) fn win_dir() -> PathBuf {
    env_dir("SystemRoot")
        .or_else(|| env_dir("windir"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

pub(crate) fn local_appdata() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA")
}

pub(crate) fn roaming_appdata() -> Option<PathBuf> {
    env_dir("APPDATA")
}

pub(crate) fn user_profile() -> Option<PathBuf> {
    env_dir("USERPROFILE")
}

pub(crate) fn local_low() -> Option<PathBuf> {
    user_profile().map(|p| p.join("AppData").join("LocalLow"))
}

pub(crate) fn program_data() -> PathBuf {
    env_dir("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

/// %TEMP% do usuário + C:\Windows\Temp, só arquivos com mais de 1 dia (instaladores e
/// programas abertos costumam usar o que acabaram de criar). A regra é larga, então só vale se a
/// pasta (já canônica) for mesmo de temporários: `TEMP=C:\Jogos\CS` não é limpo.
pub(crate) fn temp_rules() -> Vec<Rule> {
    let mut v = Vec::new();
    if let Some(t) = env_dir("TEMP").or_else(|| env_dir("TMP")) {
        v.push(Rule::dir(t, "").older_than(1));
    }
    v.push(Rule::dir(win_dir(), "Temp").older_than(1));
    v.retain(|r| super::fsutil::is_temp_dir(&r.root.path));
    v
}

pub(crate) fn prefetch_rules() -> Vec<Rule> {
    vec![Rule::flat(win_dir(), "Prefetch", &["*.pf"])]
}

/// Vazio enquanto houver atualização esperando reinício (os arquivos ainda serão instalados).
pub(crate) fn wu_download_rules() -> Vec<Rule> {
    if wu_reboot_pending() {
        return Vec::new();
    }
    vec![Rule::dir(win_dir(), r"SoftwareDistribution\Download")]
}

pub(crate) fn thumbnail_rules() -> Vec<Rule> {
    local_appdata()
        .map(|l| {
            vec![Rule::flat(
                l,
                r"Microsoft\Windows\Explorer",
                &["thumbcache_*.db", "iconcache_*.db"],
            )]
        })
        .unwrap_or_default()
}

/// Caches de shaders por fabricante: (nome, pastas em %LOCALAPPDATA%, pastas em LocalLow).
/// Só pastas que o driver recria sozinho: nunca a pasta inteira do fabricante (lá ficam
/// ajustes, perfis, gravações e logs).
const SHADER_DIRS: &[(&str, &[&str], &[&str])] = &[
    ("DirectX", &["D3DSCache"], &[]),
    (
        "NVIDIA",
        &[r"NVIDIA\DXCache", r"NVIDIA\GLCache", r"NVIDIA Corporation\NV_Cache"],
        &[r"NVIDIA\PerDriverVersion\DXCache", r"NVIDIA\PerDriverVersion\GLCache"],
    ),
    (
        "AMD",
        &[
            r"AMD\Dx9Cache",
            r"AMD\DxCache",
            r"AMD\DxcCache",
            r"AMD\GLCache",
            r"AMD\OglCache",
            r"AMD\OglpCache",
            r"AMD\VkCache",
        ],
        &[
            r"AMD\Dx9Cache",
            r"AMD\DxCache",
            r"AMD\DxcCache",
            r"AMD\GLCache",
            r"AMD\OglpCache",
            r"AMD\VkCache",
        ],
    ),
    ("Intel", &[r"Intel\ShaderCache"], &[r"Intel\ShaderCache"]),
];

/// Regras de shaders separadas por fabricante, a partir das bases informadas.
pub(crate) fn shader_vendor_rules_in(local: Option<&Path>, low: Option<&Path>) -> Vec<(&'static str, Vec<Rule>)> {
    SHADER_DIRS
        .iter()
        .map(|&(vendor, in_local, in_low)| {
            let mut rules = Vec::new();
            for (base, dirs) in [(local, in_local), (low, in_low)] {
                if let Some(base) = base {
                    rules.extend(dirs.iter().map(|rel| Rule::dir(base, rel)));
                }
            }
            (vendor, rules)
        })
        .collect()
}

/// Caches de shaders de DirectX/NVIDIA/AMD/Intel do usuário atual. Nunca o shadercache da Steam
/// (fica em steamapps e é protegido em `safety.rs`).
pub(crate) fn shader_vendor_rules() -> Vec<(&'static str, Vec<Rule>)> {
    shader_vendor_rules_in(local_appdata().as_deref(), local_low().as_deref())
}

pub(crate) fn shader_rules() -> Vec<Rule> {
    shader_vendor_rules().into_iter().flat_map(|(_, rules)| rules).collect()
}

pub(crate) fn crash_dump_rules() -> Vec<Rule> {
    let win = win_dir();
    let mut v = vec![Rule::dir(&win, "Minidump"), Rule::flat(&win, "", &["memory.dmp"])];
    if let Some(l) = local_appdata() {
        v.push(Rule::dir(l, "CrashDumps"));
    }
    v
}

pub(crate) fn wer_rules() -> Vec<Rule> {
    let mut v = Vec::new();
    for base in [Some(program_data()), local_appdata()].into_iter().flatten() {
        v.push(Rule::dir(&base, r"Microsoft\Windows\WER\ReportArchive"));
        v.push(Rule::dir(&base, r"Microsoft\Windows\WER\ReportQueue"));
    }
    v
}

pub(crate) fn delivery_optimization_rules() -> Vec<Rule> {
    let win = win_dir();
    vec![
        Rule::dir(&win, r"SoftwareDistribution\DeliveryOptimization"),
        Rule::dir(
            &win,
            r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_rules_skip_recent_files() {
        let rules = temp_rules();
        assert!(!rules.is_empty());
        assert!(rules.iter().all(|r| r.min_age_days == Some(1)));
    }

    #[test]
    fn downloads_folder_resolves() {
        let d = downloads_dir().expect("pasta Downloads");
        assert!(d.is_absolute(), "{d:?}");
    }
}
