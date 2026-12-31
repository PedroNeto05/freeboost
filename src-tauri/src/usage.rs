//! Último uso de programas, a partir do que o próprio Windows registra (somente leitura):
//! - UserAssist (HKCU): programas abertos pelo Explorer/menu Iniciar/atalhos, com data da última
//!   abertura. Não precisa de admin; não registra o que é aberto por outros programas.
//! - Prefetch (`%SystemRoot%\Prefetch\*.pf`): o Windows atualiza o arquivo a cada execução,
//!   qualquer que seja a origem. Só dá para listar como administrador.
//!
//! Nada aqui escreve no sistema. Datas em segundos Unix.

use std::collections::HashMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::util::FILETIME_UNIX_DIFF_SECS;

const USERASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";

#[derive(Debug, Default)]
pub struct UsageIndex {
    /// Caminho completo em minúsculas → última abertura.
    by_path: HashMap<String, i64>,
    /// Nome do executável em minúsculas (`vlc.exe`) → última execução (Prefetch).
    by_exe: HashMap<String, i64>,
    /// PackageFamilyName em minúsculas (apps da Store) → última abertura.
    by_family: HashMap<String, i64>,
    /// O Prefetch pôde ser lido (precisa de admin).
    pub prefetch_read: bool,
    /// O Windows está registrando os programas abertos (Start_TrackProgs != 0).
    pub tracking_enabled: bool,
}

impl UsageIndex {
    pub fn collect() -> Self {
        let mut idx = Self {
            tracking_enabled: tracking_enabled(),
            ..Default::default()
        };
        idx.read_userassist();
        idx.read_prefetch();
        idx
    }

    /// Só o UserAssist (sem varrer o Prefetch): basta para apps da Store.
    pub fn collect_userassist() -> Self {
        let mut idx = Self {
            tracking_enabled: tracking_enabled(),
            ..Default::default()
        };
        idx.read_userassist();
        idx
    }

    fn read_userassist(&mut self) {
        let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(USERASSIST) else {
            return;
        };
        let mut entries: Vec<(String, i64)> = Vec::new();
        for guid in root.enum_keys().flatten() {
            let Ok(count) = root.open_subkey(format!(r"{guid}\Count")) else {
                continue;
            };
            for (name, value) in count.enum_values().flatten() {
                if let Some(t) = userassist_time(&value.bytes) {
                    entries.push((rot13(&name), t));
                }
            }
        }
        // Atalhos abertos (barra de tarefas, menu Iniciar, área de trabalho): vale o programa de destino.
        let mut lnk: Option<crate::apps::LnkReader> = None;
        for (entry, t) in entries {
            let Some(path) = self.add_userassist(&entry, t) else {
                continue;
            };
            if path.to_lowercase().ends_with(".lnk") && Path::new(&path).is_file() {
                let reader = lnk.get_or_insert_with(crate::apps::LnkReader::new);
                if let Some(target) = reader.target_path(Path::new(&path)) {
                    bump(&mut self.by_path, target.to_lowercase(), t);
                }
            }
        }
    }

    /// Registra a entrada e devolve o caminho resolvido (se for um caminho).
    fn add_userassist(&mut self, entry: &str, t: i64) -> Option<String> {
        // Apps da Store: "Familia_editor!App".
        if let Some((family, _)) = entry.split_once('!').filter(|(f, _)| !f.contains('\\')) {
            bump(&mut self.by_family, family.to_lowercase(), t);
            return None;
        }
        let path = resolve_known_folder(entry)?;
        bump(&mut self.by_path, path.to_lowercase(), t);
        Some(path)
    }

    fn read_prefetch(&mut self) {
        let dir = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("Prefetch");
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        self.prefetch_read = true;
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Some(exe) = prefetch_exe(&name) else { continue };
            let Some(t) = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            else {
                continue;
            };
            bump(&mut self.by_exe, exe.to_string(), t.as_secs() as i64);
        }
    }

    /// Última vez que algo dentro de `dirs` (ou um destes executáveis) foi aberto.
    pub fn last_for(&self, dirs: &[String], exe_names: &[String]) -> Option<i64> {
        let dirs: Vec<String> = dirs
            .iter()
            .map(|d| format!("{}\\", d.trim_end_matches('\\').to_lowercase()))
            .filter(|d| d.len() > 4)
            .collect();
        let by_path = self
            .by_path
            .iter()
            .filter(|(p, _)| dirs.iter().any(|d| p.starts_with(d.as_str())))
            .map(|(_, t)| *t);
        // O Prefetch só guarda o nome do exe: nomes genéricos dariam o último uso de outro programa.
        let by_exe = exe_names
            .iter()
            .map(|e| e.to_lowercase())
            .filter(|e| !is_generic_exe(e))
            .filter_map(|e| self.by_exe.get(&e).copied());
        by_path.chain(by_exe).max()
    }

    pub fn last_for_family(&self, family: &str) -> Option<i64> {
        self.by_family.get(&family.to_lowercase()).copied()
    }
}

/// Nomes de executável que muitos programas diferentes usam (launchers, instaladores, atualizadores,
/// executáveis "app/main" de frameworks). Pelo Prefetch não dá para saber de qual programa são.
const GENERIC_EXES: &[&str] = &[
    "launcher",
    "launch",
    "setup",
    "install",
    "installer",
    "uninstall",
    "uninst",
    "update",
    "updater",
    "autoupdate",
    "bootstrapper",
    "app",
    "main",
    "start",
    "run",
    "client",
    "server",
    "service",
    "game",
    "helper",
    "crashhandler",
    "crashreporter",
    "crashpad_handler",
    "notification_helper",
    "elevate",
    "maintenancetool",
    "squirrel",
    "unity",
    "unitycrashhandler",
    "java",
    "javaw",
    "python",
    "pythonw",
    "node",
    "electron",
    "cmd",
    "powershell",
];

fn is_generic_exe(exe: &str) -> bool {
    let lower = exe.to_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    // unins000.exe, uninstall64.exe, setup_x64.exe, update-1.2.exe...
    let stem = ["_x64", "-x64", "_x86", "-x86"]
        .iter()
        .find_map(|s| stem.strip_suffix(s))
        .unwrap_or(stem);
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '_' | '-' | '.'));
    base.starts_with("unins") || GENERIC_EXES.contains(&base)
}

fn bump(map: &mut HashMap<String, i64>, key: String, t: i64) {
    let slot = map.entry(key).or_insert(t);
    *slot = (*slot).max(t);
}

/// "Rastrear inicializações de aplicativos" desligado nas Configurações = UserAssist parado.
fn tracking_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced")
        .and_then(|k| k.get_value::<u32, _>("Start_TrackProgs"))
        .map_or(true, |v| v != 0)
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Valor do UserAssist (Windows 7+, 72 bytes): FILETIME da última abertura no offset 60.
fn userassist_time(bytes: &[u8]) -> Option<i64> {
    let ft = u64::from_le_bytes(bytes.get(60..68)?.try_into().ok()?);
    filetime_to_unix(ft)
}

fn filetime_to_unix(ft: u64) -> Option<i64> {
    let secs = (ft / 10_000_000).checked_sub(FILETIME_UNIX_DIFF_SECS)?;
    // Descarta lixo: antes de 2000 ou absurdamente no futuro.
    (946_684_800..4_102_444_800).contains(&secs).then_some(secs as i64)
}

/// `{6D809377-...}\VideoLAN\VLC\vlc.exe` → `C:\Program Files\VideoLAN\VLC\vlc.exe`.
/// Caminhos absolutos passam direto; pastas conhecidas fora desta lista são ignoradas.
fn resolve_known_folder(entry: &str) -> Option<String> {
    if entry.len() > 2 && entry.as_bytes()[1] == b':' {
        return Some(entry.to_string());
    }
    let (guid, rest) = entry.strip_prefix('{')?.split_once("}\\")?;
    let env = |v: &str, fallback: &str| std::env::var(v).unwrap_or_else(|_| fallback.to_string());
    let base = match guid.to_ascii_uppercase().as_str() {
        "6D809377-6AF0-444B-8957-A3773F02200E" => env("ProgramW6432", r"C:\Program Files"),
        "7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E" => env("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => format!(r"{}\System32", env("SystemRoot", r"C:\Windows")),
        "D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27" => format!(r"{}\SysWOW64", env("SystemRoot", r"C:\Windows")),
        "F38BF404-1D43-42F2-9305-67DE0B28FC23" => env("SystemRoot", r"C:\Windows"),
        // Pastas de atalhos (resolvidos para o programa de destino em `read_userassist`).
        "A77F5D77-2E2B-44C3-A6A2-ABA601054A51" => {
            format!(r"{}\Microsoft\Windows\Start Menu\Programs", env("APPDATA", ""))
        }
        "0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8" => {
            format!(
                r"{}\Microsoft\Windows\Start Menu\Programs",
                env("ProgramData", r"C:\ProgramData")
            )
        }
        "9E3995AB-1F9C-4F13-B827-48B24B6C7174" => {
            format!(
                r"{}\Microsoft\Internet Explorer\Quick Launch\User Pinned",
                env("APPDATA", "")
            )
        }
        "B4BFCC3A-DB2C-424C-B029-7FE99A87C641" => format!(r"{}\Desktop", env("USERPROFILE", "")),
        "C4AA340D-F20F-4863-AFEF-F87EF2E6BA25" => format!(r"{}\Desktop", env("PUBLIC", r"C:\Users\Public")),
        _ => return None,
    };
    Some(format!(r"{base}\{rest}"))
}

/// `vlc.exe-1a2b3c4d.pf` → `vlc.exe`.
fn prefetch_exe(file: &str) -> Option<&str> {
    let stem = file.strip_suffix(".pf")?;
    let (exe, hash) = stem.rsplit_once('-')?;
    (hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) && exe.ends_with(".exe")).then_some(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rot13_roundtrip() {
        assert_eq!(
            rot13("P:\\Cebtenz Svyrf\\IvqrbYNA\\IYP\\iyp.rkr"),
            "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"
        );
        assert_eq!(
            rot13(&rot13("Microsoft.X_8wekyb3d8bbwe!App")),
            "Microsoft.X_8wekyb3d8bbwe!App"
        );
    }

    #[test]
    fn parses_userassist_value() {
        let mut v = vec![0u8; 72];
        // 2026-01-01 00:00:00 UTC
        let ft: u64 = (1_767_225_600 + FILETIME_UNIX_DIFF_SECS) * 10_000_000;
        v[60..68].copy_from_slice(&ft.to_le_bytes());
        assert_eq!(userassist_time(&v), Some(1_767_225_600));
        assert_eq!(userassist_time(&[0u8; 72]), None, "nunca aberto");
        assert_eq!(userassist_time(&[0u8; 16]), None, "formato antigo/curto");
    }

    #[test]
    fn prefetch_names() {
        assert_eq!(prefetch_exe("vlc.exe-1a2b3c4d.pf"), Some("vlc.exe"));
        assert_eq!(prefetch_exe("my-app.exe-0000abcd.pf"), Some("my-app.exe"));
        assert_eq!(prefetch_exe("layout.ini"), None);
        assert_eq!(prefetch_exe("agrobroker-1234.pf"), None);
    }

    #[test]
    fn index_matches_dirs_exes_and_families() {
        let mut idx = UsageIndex::default();
        idx.add_userassist(r"C:\Tools\CPU-Z\cpuz.exe", 100);
        idx.add_userassist(r"C:\Tools\CPU-Z\cpuz.exe", 50);
        idx.add_userassist("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", 70);
        idx.by_exe.insert("ltspice.exe".into(), 300);
        assert_eq!(idx.last_for(&[r"c:\tools\cpu-z".into()], &[]), Some(100));
        // "CPU-Z2" não pode casar com "CPU-Z".
        assert_eq!(idx.last_for(&[r"C:\Tools\CPU".into()], &[]), None);
        assert_eq!(idx.last_for(&[], &["LTspice.exe".into()]), Some(300));
        assert_eq!(
            idx.last_for_family("microsoft.windowscalculator_8wekyb3d8bbwe"),
            Some(70)
        );
    }

    #[test]
    fn generic_exe_names_are_ignored_by_prefetch() {
        for n in [
            "launcher.exe",
            "Launcher.exe",
            "setup.exe",
            "setup_x64.exe",
            "uninstall.exe",
            "unins000.exe",
            "Uninstall64.exe",
            "update.exe",
            "Update-1.2.exe",
            "app.exe",
            "main.exe",
            "UnityCrashHandler64.exe",
        ] {
            assert!(is_generic_exe(n), "{n}");
        }
        for n in [
            "vlc.exe",
            "ltspice.exe",
            "obs64.exe",
            "discord.exe",
            "cs2.exe",
            "applauncher-pro.exe",
            "mainframe.exe",
        ] {
            assert!(!is_generic_exe(n), "{n}");
        }
        let mut idx = UsageIndex::default();
        idx.by_exe.insert("launcher.exe".into(), 500);
        idx.by_exe.insert("unins000.exe".into(), 400);
        idx.by_exe.insert("myapp.exe".into(), 200);
        // O launcher.exe de outro programa não pode virar o "último uso" deste.
        assert_eq!(idx.last_for(&[], &["Launcher.exe".into(), "unins000.exe".into()]), None);
        assert_eq!(
            idx.last_for(&[], &["launcher.exe".into(), "MyApp.exe".into()]),
            Some(200)
        );
    }

    /// Somente leitura: `cargo test --lib usage::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        let idx = UsageIndex::collect();
        println!(
            "userassist paths={} families={} prefetch={} ({} exes) tracking={}",
            idx.by_path.len(),
            idx.by_family.len(),
            idx.prefetch_read,
            idx.by_exe.len(),
            idx.tracking_enabled
        );
    }
}
