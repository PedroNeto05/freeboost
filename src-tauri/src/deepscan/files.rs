//! Grupos de arquivos do Deep Scan (onde procurar e com quais filtros).

use std::fs;
use std::path::{Path, PathBuf};

use crate::cleanup::fsutil::{Rule, rule_root};
use crate::cleanup::sources::{self, local_appdata, local_low, roaming_appdata};

/// Definição de um grupo de arquivos. Nome, descrição, motivo dos itens e texto da fase no progresso
/// ficam no frontend (`groups.<id>` em `src/locales/*/deepscan.json`), pelo `id`.
pub(crate) struct FileGroupDef {
    pub id: &'static str,
    pub safe: bool,
    /// Vem marcado na UI (grupos seguros, menos os que custam algo depois, como shaders).
    pub default_selected: bool,
    /// Envia para a Lixeira em vez de apagar para sempre.
    pub to_recycle_bin: bool,
    pub rules: Vec<Rule>,
}

/// Subpastas de cache de um perfil Chromium/Electron (nunca perfis, cookies ou histórico).
const CHROMIUM_PROFILE_CACHES: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
];

/// Caches no nível de "User Data".
const CHROMIUM_ROOT_CACHES: &[&str] = &["ShaderCache", "GrShaderCache", "GraphiteDawnCache"];

fn push_dir_rules(base: &Path, directory: &Path, names: &[&str], out: &mut Vec<Rule>) {
    for n in names {
        let rule = Rule::dir(base, directory.join(n));
        if rule.root.is_current() {
            out.push(rule);
        }
    }
}

fn read_dir(base: &Path, relative: &Path) -> Option<fs::ReadDir> {
    fs::read_dir(rule_root(base, relative)?).ok()
}

fn is_chromium_profile(name: &str) -> bool {
    name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" || name == "System Profile"
}

/// `user_data` = pasta "User Data" de um navegador Chromium.
fn chromium_user_data(base: &Path, user_data: &Path, out: &mut Vec<Rule>) {
    push_dir_rules(base, user_data, CHROMIUM_ROOT_CACHES, out);
    let Some(rd) = read_dir(base, user_data) else { return };
    for e in rd.flatten() {
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir && is_chromium_profile(&e.file_name().to_string_lossy()) {
            push_dir_rules(base, &user_data.join(e.file_name()), CHROMIUM_PROFILE_CACHES, out);
        }
    }
}

pub(crate) fn browser_rules() -> Vec<Rule> {
    let mut v = Vec::new();
    if let Some(l) = local_appdata() {
        for rel in [
            r"Google\Chrome\User Data",
            r"Google\Chrome Beta\User Data",
            r"Microsoft\Edge\User Data",
            r"BraveSoftware\Brave-Browser\User Data",
            r"Vivaldi\User Data",
            r"Chromium\User Data",
            r"Yandex\YandexBrowser\User Data",
        ] {
            chromium_user_data(&l, Path::new(rel), &mut v);
        }
        // Opera: o próprio diretório é o perfil; o cache fica em %LOCALAPPDATA%.
        for rel in [r"Opera Software\Opera GX Stable", r"Opera Software\Opera Stable"] {
            push_dir_rules(&l, Path::new(rel), CHROMIUM_PROFILE_CACHES, &mut v);
        }
        // Firefox: cache fica no perfil local.
        let profiles = Path::new(r"Mozilla\Firefox\Profiles");
        if let Some(rd) = read_dir(&l, profiles) {
            for e in rd.flatten() {
                push_dir_rules(&l, &profiles.join(e.file_name()), &["cache2", "startupCache"], &mut v);
            }
        }
    }
    if let Some(r) = roaming_appdata() {
        for rel in [r"Opera Software\Opera GX Stable", r"Opera Software\Opera Stable"] {
            push_dir_rules(&r, Path::new(rel), CHROMIUM_PROFILE_CACHES, &mut v);
        }
    }
    v
}

pub(crate) fn app_cache_rules() -> Vec<Rule> {
    let mut v = Vec::new();
    if let Some(r) = roaming_appdata() {
        // Apps Electron: Discord, Slack, Teams clássico, VS Code.
        for rel in [
            "discord",
            "discordptb",
            "discordcanary",
            "Slack",
            r"Microsoft\Teams",
            "Code",
        ] {
            push_dir_rules(&r, Path::new(rel), CHROMIUM_PROFILE_CACHES, &mut v);
        }
    }
    if let Some(l) = local_appdata() {
        // Spotify (instalador clássico e Microsoft Store).
        push_dir_rules(&l, Path::new("Spotify"), &["Data"], &mut v);
        let packages = Path::new("Packages");
        if let Some(rd) = read_dir(&l, packages) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let package = packages.join(e.file_name());
                if name.starts_with("spotifyab.spotifymusic_") {
                    push_dir_rules(&l, &package.join(r"LocalCache\Spotify"), &["Data"], &mut v);
                } else if name.starts_with("msteams_") {
                    chromium_user_data(&l, &package.join(r"LocalCache\Microsoft\MSTeams\EBWebView"), &mut v);
                }
            }
        }
    }
    v
}

fn old_tmp_rules() -> Vec<Rule> {
    let mut roots: Vec<PathBuf> = Vec::new();
    roots.extend(local_appdata());
    roots.extend(local_low());
    roots.extend(roaming_appdata());
    roots
        .into_iter()
        .map(|r| {
            Rule::dir(r, "")
                .with_patterns(&["*.tmp", "*.temp", "~*.tmp"])
                .older_than(30)
                .keep_dirs()
        })
        .collect()
}

fn old_log_rules() -> Vec<Rule> {
    let win = sources::win_dir();
    ["Logs", "Panther"]
        .iter()
        .map(|d| {
            Rule::dir(&win, d)
                .with_patterns(&["*.log", "*.etl"])
                .older_than(14)
                .keep_dirs()
        })
        .collect()
}

fn installer_rules() -> Vec<Rule> {
    sources::downloads_dir()
        .map(|d| vec![Rule::flat(d, "", &["*.msi", "*.exe"]).older_than(90)])
        .unwrap_or_default()
}

/// Todos os grupos de arquivos, na ordem de varredura. A ordem importa: um arquivo
/// que já entrou num grupo anterior não é repetido nos seguintes.
pub(crate) fn file_groups() -> Vec<FileGroupDef> {
    let mut dumps = sources::crash_dump_rules();
    dumps.extend(sources::wer_rules());
    vec![
        FileGroupDef {
            id: "temp",
            safe: true,
            default_selected: true,
            to_recycle_bin: false,
            rules: sources::temp_rules(),
        },
        FileGroupDef {
            id: "browser_cache",
            safe: true,
            default_selected: true,
            to_recycle_bin: false,
            rules: browser_rules(),
        },
        FileGroupDef {
            id: "app_cache",
            safe: true,
            default_selected: true,
            to_recycle_bin: false,
            rules: app_cache_rules(),
        },
        FileGroupDef {
            id: "shader_cache",
            safe: true,
            default_selected: false,
            to_recycle_bin: false,
            rules: sources::shader_rules(),
        },
        FileGroupDef {
            id: "crash_dumps",
            safe: true,
            default_selected: true,
            to_recycle_bin: false,
            rules: dumps,
        },
        FileGroupDef {
            id: "wu_leftovers",
            safe: true,
            default_selected: false,
            to_recycle_bin: false,
            rules: sources::wu_download_rules(),
        },
        FileGroupDef {
            id: "old_temp",
            safe: false,
            default_selected: false,
            to_recycle_bin: false,
            rules: old_tmp_rules(),
        },
        FileGroupDef {
            id: "old_logs",
            safe: false,
            default_selected: false,
            to_recycle_bin: false,
            rules: old_log_rules(),
        },
        FileGroupDef {
            id: "old_installers",
            safe: false,
            default_selected: false,
            to_recycle_bin: true,
            rules: installer_rules(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::{TempDir, junction};

    #[test]
    fn chromium_only_cache_dirs() {
        let t = TempDir::new("chromium");
        t.file(r"Default\Cache\Cache_Data\f_0001", 10);
        t.file(r"Default\Code Cache\js\abc", 10);
        t.file(r"Default\Cookies", 10);
        t.file(r"Default\History", 10);
        t.file(r"Profile 1\GPUCache\data_0", 10);
        t.file(r"GrShaderCache\data_1", 10);
        t.file(r"NotAProfile\Cache\x", 10);
        junction(&t.0.join("Profile 2"), &t.0.join("NotAProfile"));
        let mut rules = Vec::new();
        chromium_user_data(&t.0, Path::new(""), &mut rules);
        let mut roots: Vec<String> = rules
            .iter()
            .map(|r| r.root.path.strip_prefix(&t.0).unwrap().to_string_lossy().into_owned())
            .collect();
        roots.sort();
        assert_eq!(
            roots,
            vec![
                r"Default\Cache",
                r"Default\Code Cache",
                "GrShaderCache",
                r"Profile 1\GPUCache"
            ]
        );
    }

    #[test]
    fn group_ids_unique_and_safe_flags() {
        let groups = file_groups();
        let mut ids: Vec<_> = groups.iter().map(|g| g.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(n, ids.len());
        for g in &groups {
            let expect_unsafe = matches!(g.id, "old_temp" | "old_logs" | "old_installers");
            assert_eq!(g.safe, !expect_unsafe, "{}", g.id);
            // Coerente com a Limpeza rápida: shaders e downloads do Windows Update não vêm marcados.
            let expect_preselected = g.safe && !matches!(g.id, "shader_cache" | "wu_leftovers");
            assert_eq!(g.default_selected, expect_preselected, "{}", g.id);
            assert_eq!(g.to_recycle_bin, g.id == "old_installers", "{}", g.id);
            for r in &g.rules {
                assert!(!crate::safety::is_protected_path(&r.root.path.to_string_lossy()));
            }
        }
    }
}
