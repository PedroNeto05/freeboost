//! Jogos instalados: detecção 100% somente-leitura, para a aba "Jogos".
//!
//! Para cada jogo detectado, a UI oferece um perfil de otimizações do Windows
//! (`tweaks::profiles`, aplicado por `apply_tweaks`). O FreeBoost NUNCA escreve em pastas
//! ou configs de jogos, da Steam ou dos launchers, nunca abre handle no processo do jogo,
//! nunca usa IFEO nem shims de compatibilidade (AppCompatFlags).
//!
//! Fontes (só leitura):
//! - Steam: `libraryfolders.vdf` + `appmanifest_<id>.acf`, via crate `steamlocate`;
//! - Epic Games: manifestos JSON em `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests`;
//! - Riot: chaves `Uninstall` do registro (`DisplayName`/`InstallLocation`, com a pasta presente).
//!
//! As pastas padrão desses launchers são protegidas em `safety.rs` (ver testes): qualquer
//! helper de escrita do app recusaria tocá-las. Única exceção (aprovada pelo dono): o benchmark do
//! CS2 (`cs2bench`) edita `cs2_video.txt` e, no `cs2_machine_convars.vcfg`, o contraste e os limites de FPS pela
//! checagem própria `safety::ensure_cs2_config_edit_allowed`.

use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

use crate::error::{AppError, AppResult};
use crate::util::registry::UNINSTALL;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Launcher {
    Steam,
    Epic,
    Riot,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledGame {
    /// Id estável do jogo (ex.: "cs2"), usado pela UI para dicas.
    pub id: String,
    pub name: String,
    pub launcher: Launcher,
    /// Perfil de `tweaks::profiles` recomendado para o jogo.
    pub profile_id: String,
    /// Pasta do jogo (só para exibir).
    pub install_path: Option<String>,
}

/// Perfil usado por jogos sem perfil próprio.
pub const GENERIC_PROFILE: &str = "performance";

struct Known {
    id: &'static str,
    name: &'static str,
    profile: &'static str,
    steam: &'static [u32],
    /// `AppName` do manifesto da Epic.
    epic: &'static [&'static str],
    /// `DisplayName` exato na chave Uninstall (jogos da Riot).
    riot: &'static [&'static str],
    /// Executáveis do jogo (minúsculas), para saber pelo nome do processo se ele está aberto.
    exe: &'static [&'static str],
}

const fn steam(
    id: &'static str,
    name: &'static str,
    profile: &'static str,
    ids: &'static [u32],
    exe: &'static [&'static str],
) -> Known {
    Known {
        id,
        name,
        profile,
        steam: ids,
        epic: &[],
        riot: &[],
        exe,
    }
}

const KNOWN: &[Known] = &[
    steam("cs2", "Counter-Strike 2", "cs2-competitive", &[730], &["cs2.exe"]),
    Known {
        id: "valorant",
        name: "VALORANT",
        profile: "valorant",
        steam: &[],
        epic: &[],
        riot: &["VALORANT"],
        exe: &["valorant.exe", "valorant-win64-shipping.exe"],
    },
    Known {
        id: "lol",
        name: "League of Legends",
        profile: GENERIC_PROFILE,
        steam: &[],
        epic: &[],
        riot: &["League of Legends"],
        exe: &["league of legends.exe"],
    },
    Known {
        id: "fortnite",
        name: "Fortnite",
        profile: "battle-royale",
        steam: &[],
        epic: &["Fortnite"],
        riot: &[],
        exe: &["fortniteclient-win64-shipping.exe"],
    },
    steam(
        "apex",
        "Apex Legends",
        "battle-royale",
        &[1172470],
        &["r5apex.exe", "r5apex_dx12.exe"],
    ),
    steam(
        "pubg",
        "PUBG: BATTLEGROUNDS",
        "battle-royale",
        &[578080],
        &["tslgame.exe"],
    ),
    steam(
        "cod",
        "Call of Duty / Warzone",
        "battle-royale",
        &[1938090],
        &["cod.exe"],
    ),
    steam(
        "r6",
        "Rainbow Six Siege",
        GENERIC_PROFILE,
        &[359550],
        &["rainbowsix.exe", "rainbowsix_dx11.exe"],
    ),
    steam(
        "overwatch",
        "Overwatch 2",
        GENERIC_PROFILE,
        &[2357570],
        &["overwatch.exe"],
    ),
    steam(
        "marvel-rivals",
        "Marvel Rivals",
        GENERIC_PROFILE,
        &[2767030],
        &["marvel-win64-shipping.exe"],
    ),
    steam(
        "deadlock",
        "Deadlock",
        GENERIC_PROFILE,
        &[1422450],
        &["deadlock.exe", "project8.exe"],
    ),
    steam(
        "the-finals",
        "THE FINALS",
        GENERIC_PROFILE,
        &[2073850],
        &["discovery.exe"],
    ),
    steam("dota2", "Dota 2", GENERIC_PROFILE, &[570], &["dota2.exe"]),
    steam("rust", "Rust", GENERIC_PROFILE, &[252490], &["rustclient.exe"]),
    steam(
        "tf2",
        "Team Fortress 2",
        GENERIC_PROFILE,
        &[440],
        &["tf_win64.exe", "tf.exe"],
    ),
    steam(
        "gta5",
        "GTA V",
        GENERIC_PROFILE,
        &[271590, 3240220],
        &["gta5.exe", "gta5_enhanced.exe"],
    ),
    Known {
        id: "rocket-league",
        name: "Rocket League",
        profile: GENERIC_PROFILE,
        steam: &[],
        epic: &["Sugar"],
        riot: &[],
        exe: &["rocketleague.exe"],
    },
];

/// Nome do jogo conhecido que está aberto, pelos nomes dos processos (nunca abre o processo).
pub(crate) fn running_game(processes: &[String]) -> Option<&'static str> {
    KNOWN
        .iter()
        .find(|k| {
            k.exe
                .iter()
                .any(|e| processes.iter().any(|p| p.eq_ignore_ascii_case(e)))
        })
        .map(|k| k.name)
}

/// Lista os jogos conhecidos instalados (somente leitura).
#[tauri::command]
pub async fn games_list() -> AppResult<Vec<InstalledGame>> {
    tauri::async_runtime::spawn_blocking(detect)
        .await
        .map_err(|e| AppError::Msg(t!("games.detectFailed", error = e).into_owned()))
}

fn detect() -> Vec<InstalledGame> {
    let steam = steam_apps();
    let epic = epic_apps();
    let riot = uninstall_entries();

    let mut out = Vec::new();
    for k in KNOWN {
        let found = k
            .steam
            .iter()
            .find_map(|id| steam.iter().find(|(a, _)| a == id))
            .map(|(_, p)| (Launcher::Steam, Some(p.clone())))
            .or_else(|| {
                k.epic
                    .iter()
                    .find_map(|n| epic.iter().find(|(a, _)| a == n))
                    .map(|(_, p)| (Launcher::Epic, p.clone()))
            })
            .or_else(|| riot_match(&riot, k.riot, |p| Path::new(p).is_dir()).map(|p| (Launcher::Riot, Some(p))));
        if let Some((launcher, install_path)) = found {
            out.push(InstalledGame {
                id: k.id.to_string(),
                name: k.name.to_string(),
                launcher,
                profile_id: k.profile.to_string(),
                install_path,
            });
        }
    }
    out
}

/// (app id, pasta) de cada jogo da Steam com pasta presente.
fn steam_apps() -> Vec<(u32, String)> {
    let Ok(steam) = steamlocate::SteamDir::locate() else {
        return Vec::new();
    };
    let Ok(libraries) = steam.libraries() else {
        return Vec::new();
    };
    let wanted: Vec<u32> = KNOWN.iter().flat_map(|k| k.steam.iter().copied()).collect();
    let mut out = Vec::new();
    for library in libraries.flatten() {
        for &id in library.app_ids() {
            if !wanted.contains(&id) {
                continue;
            }
            let Some(Ok(app)) = library.app(id) else { continue };
            let dir = library.resolve_app_dir(&app);
            if dir.is_dir() {
                out.push((id, dir.to_string_lossy().into_owned()));
            }
        }
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    app_name: String,
    install_location: Option<String>,
}

fn epic_manifest_dir() -> Option<PathBuf> {
    let program_data = std::env::var_os("ProgramData")?;
    Some(Path::new(&program_data).join(r"Epic\EpicGamesLauncher\Data\Manifests"))
}

/// (AppName, pasta) de cada jogo da Epic cuja pasta existe.
fn epic_apps() -> Vec<(String, Option<String>)> {
    let Some(dir) = epic_manifest_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("item")))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|s| parse_epic_manifest(&s))
        .filter(|(_, loc)| loc.as_deref().is_some_and(|l| Path::new(l).is_dir()))
        .collect()
}

fn parse_epic_manifest(json: &str) -> Option<(String, Option<String>)> {
    let m: EpicManifest = serde_json::from_str(json).ok()?;
    Some((m.app_name, m.install_location.filter(|l| !l.is_empty())))
}

/// Pasta do jogo da Riot pelo `DisplayName`. Entradas antigas no Uninstall (jogo apagado sem
/// desinstalar) não contam: a pasta de instalação tem que existir.
fn riot_match(
    entries: &[(String, Option<String>)],
    names: &[&str],
    dir_exists: impl Fn(&str) -> bool,
) -> Option<String> {
    names.iter().find_map(|n| {
        entries
            .iter()
            .filter(|(d, _)| d.eq_ignore_ascii_case(n))
            .find_map(|(_, p)| p.as_deref().filter(|p| dir_exists(p)).map(str::to_string))
    })
}

/// (DisplayName, InstallLocation) das chaves Uninstall (HKLM 64/32 bits e HKCU). Só leitura.
fn uninstall_entries() -> Vec<(String, Option<String>)> {
    let roots = [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_READ),
    ];
    let mut out = Vec::new();
    for (hive, flags) in roots {
        let Ok(base) = RegKey::predef(hive).open_subkey_with_flags(UNINSTALL, flags) else {
            continue;
        };
        for name in base.enum_keys().flatten() {
            let Ok(key) = base.open_subkey_with_flags(&name, flags) else {
                continue;
            };
            let Ok(display) = key.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let location = key
                .get_value::<String, _>("InstallLocation")
                .ok()
                .filter(|l| !l.is_empty())
                // A Riot grava "C:/Riot Games/..." com barras normais.
                .map(|l| l.replace('/', "\\"));
            out.push((display, location));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety;

    /// Pastas padrão de jogos/launchers: o app inteiro recusaria escrever nelas.
    #[test]
    fn game_locations_are_write_protected() {
        for p in [
            r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg\autoexec.cfg",
            r"D:\SteamLibrary\steamapps\common\Apex Legends",
            r"C:\Program Files (x86)\Steam\userdata\123\730\local\cfg\cs2_user_convars_0_slot0.vcfg",
            r"C:\Program Files (x86)\Steam\userdata\123\config\localconfig.vdf",
            r"C:\Riot Games\VALORANT\live",
            r"D:\Jogos\VALORANT\live\ShooterGame",
            r"C:\Riot Games\League of Legends",
            r"C:\Program Files\Epic Games\Fortnite",
            r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\abc.item",
        ] {
            assert!(safety::ensure_path_allowed(p).is_err(), "deveria ser protegido: {p}");
        }
    }

    #[test]
    fn known_games_are_unique_and_have_a_source() {
        for (i, k) in KNOWN.iter().enumerate() {
            assert!(
                !k.steam.is_empty() || !k.epic.is_empty() || !k.riot.is_empty(),
                "{} sem fonte",
                k.id
            );
            assert!(KNOWN.iter().skip(i + 1).all(|o| o.id != k.id), "id repetido: {}", k.id);
        }
    }

    #[test]
    fn every_known_game_is_detected_while_running() {
        for k in KNOWN {
            assert!(!k.exe.is_empty(), "{} sem executável", k.id);
            for exe in k.exe {
                assert_eq!(*exe, exe.to_lowercase(), "{}", k.id);
                assert_eq!(running_game(&[exe.to_uppercase()]), Some(k.name));
            }
        }
        assert_eq!(running_game(&["steam.exe".into(), "explorer.exe".into()]), None);
    }

    #[test]
    fn known_games_use_existing_profiles() {
        let profiles = crate::tweaks::profiles::catalog();
        for k in KNOWN {
            assert!(
                profiles.iter().any(|p| p.id == k.profile),
                "{}: perfil inexistente {}",
                k.id,
                k.profile
            );
        }
        assert!(profiles.iter().any(|p| p.id == GENERIC_PROFILE));
    }

    #[test]
    fn riot_requires_existing_folder() {
        let entries = vec![
            ("VALORANT".to_string(), Some(r"C:\Riot Games\VALORANT\live".to_string())),
            ("VALORANT".to_string(), Some(r"D:\Riot Games\VALORANT\live".to_string())),
            ("League of Legends".to_string(), None),
        ];
        let exists = |p: &str| p.starts_with('D');
        // A primeira entrada é antiga (pasta apagada): vale a que existe.
        assert_eq!(
            riot_match(&entries, &["VALORANT"], exists).as_deref(),
            Some(r"D:\Riot Games\VALORANT\live")
        );
        assert_eq!(riot_match(&entries, &["valorant"], |_| false), None);
        // Sem InstallLocation não dá para confirmar a instalação.
        assert_eq!(riot_match(&entries, &["League of Legends"], |_| true), None);
    }

    #[test]
    fn parses_epic_manifest() {
        let json = r#"{"FormatVersion":0,"AppName":"Fortnite","DisplayName":"Fortnite","InstallLocation":"C:\\Program Files\\Epic Games\\Fortnite"}"#;
        assert_eq!(
            parse_epic_manifest(json),
            Some(("Fortnite".into(), Some(r"C:\Program Files\Epic Games\Fortnite".into())))
        );
        assert_eq!(parse_epic_manifest("lixo"), None);
    }

    /// Roda a detecção nesta máquina (somente leitura).
    /// `cargo test games::tests::live_detect -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_detect() {
        for g in detect() {
            println!("{g:?}");
        }
    }
}
