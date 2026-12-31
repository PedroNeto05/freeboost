//! Opções da página Vídeo do CS2 que ficam no `cs2_machine_convars.vcfg`: contraste dos jogadores e os
//! limites de FPS (no jogo e nos menus).
//!
//! Os perfis ativam o contraste (27 de 31 pros usam) e põem o limite no jogo (`fps_max`) em 999
//! (decisões do dono); o usuário pode trocar ou manter o atual. O limite nos menus só muda se ele escolher.
//! Sempre numa linha que o jogo já gravou: o app nunca cria a linha. O `$2` de `fps_max_ui$2` faz parte da chave. Em 59 arquivos publicados no GitHub,
//! todos com sufixo usam `$2` e os antigos têm a chave sem sufixo (com outro padrão, 120 em vez de 200):
//! parece ser a versão do valor padrão da convar. Por isso a chave sem sufixo não é gravada.
//!
//! Contraste: 1 = Ativado, conferido no jogo; 0 = Desativado, valor comum nos mesmos arquivos. **[a testar]**

use rust_i18n::t;
use serde::Serialize;

use super::kv;
use super::video::{Cs2VideoSetting, VideoOption, VideoOverride};
use crate::safety::cs2_convar_value_allowed;

pub const FPS_MAX: &str = "fps_max";
const FPS_MAX_UI: &str = "fps_max_ui$2";
pub const CONTRAST: &str = "r_player_visibility_mode";
/// Telemetria de tempo de quadro (`0`, `1` ou `2`): o mapa do benchmark zera e só devolve ao terminar.
/// Nunca faz parte dos perfis nem das escolhas do usuário.
pub const TELEMETRY: &str = "cl_hud_telemetry_frametime_show";
/// Valor do contraste nos perfis.
const CONTRAST_DEFAULT: &str = "1";
/// Valor do `fps_max` nos perfis.
const FPS_MAX_DEFAULT: &str = "999";

/// Opções que são ajustes do perfil (vêm em `videoOverrides`), com o padrão de todos os perfis.
pub const PROFILE_DEFAULTS: [(&str, &str); 2] = [(CONTRAST, CONTRAST_DEFAULT), (FPS_MAX, FPS_MAX_DEFAULT)];

pub fn is_profile_key(key: &str) -> bool {
    PROFILE_DEFAULTS.iter().any(|(k, _)| *k == key)
}

/// Limites oferecidos (0 = sem limite). Os extremos do controle do jogo estão **[a testar]**.
const FPS_LIMITS: &[&str] = &[
    "0", "60", "120", "144", "165", "180", "240", "280", "300", "360", "400", "480", "500", "600", "800", "999", "1000",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvarSetting {
    pub key: String,
    /// Nome no menu do jogo.
    pub label: String,
    /// `None` = o jogo ainda não gravou esta linha, ou ela tem um valor inesperado: não é editável.
    pub current_value_label: Option<String>,
    /// Vazio = não é editável.
    pub options: Vec<VideoOption>,
}

pub fn label(key: &str) -> String {
    match key {
        CONTRAST => t!("cs2bench.convar.contrast"),
        FPS_MAX => t!("cs2bench.convar.fpsMax"),
        _ => t!("cs2bench.convar.fpsMaxUi"),
    }
    .into_owned()
}

fn options(key: &str) -> &'static [&'static str] {
    match key {
        CONTRAST => &["1", "0"],
        FPS_MAX | FPS_MAX_UI => FPS_LIMITS,
        _ => &[],
    }
}

/// O jogo grava `0`, `0.000000` ou `356.674164`: compara e mostra como número.
fn number(value: &str) -> Option<f64> {
    value.trim().parse().ok()
}

pub fn value_label(key: &str, value: &str) -> String {
    match (key, number(value)) {
        (CONTRAST, Some(0.0)) => t!("cs2bench.video.value.off").into_owned(),
        (CONTRAST, Some(_)) => t!("cs2bench.video.value.on").into_owned(),
        (_, Some(0.0)) => t!("cs2bench.convar.noLimit").into_owned(),
        (_, Some(fps)) => format!("{} FPS", fps.round()),
        (_, None) => value.to_string(),
    }
}

/// Valor atual de uma chave que dá para editar: a linha existe e o valor poderia ser gravado de volta.
fn editable(text: &str, key: &str) -> Option<String> {
    kv::get_value(text, key).filter(|v| cs2_convar_value_allowed(key, v))
}

fn video_options(key: &str) -> Vec<VideoOption> {
    options(key)
        .iter()
        .map(|v| VideoOption {
            value: v,
            label: value_label(key, v),
        })
        .collect()
}

/// O contraste e o `fps_max` como configurações de um perfil. `None` = arquivo desconhecido (Steam fechada).
/// Sem a linha no arquivo, vai sem opções: não é editável.
pub fn profile_settings(text: Option<&str>) -> impl Iterator<Item = Cs2VideoSetting> {
    PROFILE_DEFAULTS.into_iter().map(move |(key, default)| {
        let current = text.and_then(|t| editable(t, key));
        Cs2VideoSetting {
            key: key.into(),
            label: label(key),
            value: default.into(),
            value_label: value_label(key, default),
            options: if text.is_some() && current.is_none() {
                Vec::new()
            } else {
                video_options(key)
            },
            current_value_label: current.map(|v| value_label(key, &v)),
            nvidia_only: false,
        }
    })
}

/// Os limites de FPS fora dos perfis: só o dos menus.
pub fn settings(text: &str) -> Vec<ConvarSetting> {
    let current = editable(text, FPS_MAX_UI);
    vec![ConvarSetting {
        key: FPS_MAX_UI.into(),
        label: label(FPS_MAX_UI),
        options: match current {
            Some(_) => video_options(FPS_MAX_UI),
            None => Vec::new(),
        },
        current_value_label: current.map(|v| value_label(FPS_MAX_UI, &v)),
    }]
}

/// O valor que o perfil deixa em `key`: a escolha do usuário ou, sem escolha, o padrão. `Some(None)` = não
/// mexer (manter, ou o padrão sem a linha no arquivo). `None` = escolha que não dá para gravar.
fn profile_target<'a>(
    text: &str,
    profile_overrides: &'a [VideoOverride],
    key: &str,
    default: &'static str,
) -> Option<Option<&'a str>> {
    let mut choices = profile_overrides.iter().filter(|o| o.key == key);
    let choice = choices.next();
    if choices.next().is_some() {
        return None;
    }
    let value = match choice {
        Some(o) => match o.value.as_deref() {
            Some(v) if options(key).contains(&v) => v,
            Some(_) => return None,
            None => return Some(None),
        },
        None => default,
    };
    match editable(text, key) {
        Some(_) => Some(Some(value)),
        None if choice.is_some() => None,
        None => Some(None),
    }
}

/// O `fps_max` que o perfil deixa no arquivo (`None` = o atual continua).
pub fn fps_max_target(text: &str, profile_overrides: &[VideoOverride]) -> Option<String> {
    profile_target(text, profile_overrides, FPS_MAX, FPS_MAX_DEFAULT)?.map(str::to_owned)
}

/// Edições do arquivo: os ajustes do perfil (contraste e `fps_max`, com as escolhas do usuário em
/// `profile_overrides`) e o limite dos menus escolhido (`value: None` = manter). `None` = chave, valor ou
/// linha que não dá para mudar. O valor que já é o atual (`0` e `0.000000`) não vira edição.
pub fn edits_for<'a>(
    text: &str,
    profile_overrides: &'a [VideoOverride],
    limits: &'a [VideoOverride],
) -> Option<Vec<(&'static str, &'a str)>> {
    let differs = |key: &str, value: &str| editable(text, key).is_some_and(|v| number(&v) != number(value));
    let mut out: Vec<(&'static str, &'a str)> = Vec::new();
    for (key, default) in PROFILE_DEFAULTS {
        if let Some(value) = profile_target(text, profile_overrides, key, default)?
            && differs(key, value)
        {
            out.push((key, value));
        }
    }
    for (i, choice) in limits.iter().enumerate() {
        if choice.key != FPS_MAX_UI || limits[..i].iter().any(|c| c.key == choice.key) {
            return None;
        }
        let Some(value) = choice.value.as_deref() else { continue };
        editable(text, FPS_MAX_UI)?;
        if !options(FPS_MAX_UI).contains(&value) {
            return None;
        }
        if differs(FPS_MAX_UI, value) {
            out.push((FPS_MAX_UI, value));
        }
    }
    Some(out)
}
#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Recorte do arquivo do dono (dez/2026).
    pub const FILE: &str = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"cl_radar_scale\"\t\t\"0.7\"\n\t\t\"fps_max\"\t\t\"0\"\n\t\t\"fps_max_tools\"\t\t\"120\"\n\t\t\"fps_max_ui$2\"\t\t\"60\"\n\t\t\"r_fullscreen_gamma\"\t\t\"2.2\"\n\t\t\"r_player_visibility_mode\"\t\t\"1\"\n\t}\n}\n";

    pub fn choice(key: &str, value: Option<&str>) -> VideoOverride {
        VideoOverride {
            key: key.into(),
            value: value.map(Into::into),
        }
    }

    #[test]
    fn shows_the_current_values() {
        let shown = |text: &str| -> Vec<_> { settings(text).into_iter().map(|s| s.current_value_label).collect() };
        let profile = |text: &str| -> Vec<_> {
            profile_settings(Some(text))
                .map(|s| (s.value, s.current_value_label))
                .collect()
        };
        assert_eq!(shown(FILE), [Some("60 FPS".into())]);
        assert_eq!(
            profile(FILE),
            [
                ("1".into(), Some("Enabled".into())),
                ("999".into(), Some("No limit".into()))
            ]
        );
        // Formato que o jogo também grava.
        let float = FILE
            .replace("\"0\"", "\"356.674164\"")
            .replace("\"60\"", "\"0.000000\"");
        assert_eq!(shown(&float), [Some("No limit".to_string())]);
        assert_eq!(profile(&float)[1].1.as_deref(), Some("357 FPS"));
        assert!(settings(FILE).iter().all(|s| !s.options.is_empty()));
        for s in profile_settings(Some(FILE)) {
            assert!(!s.options.is_empty());
            assert!(s.options.iter().any(|o| o.value == s.value), "{}", s.key);
            for o in s.options {
                assert!(cs2_convar_value_allowed(&s.key, o.value), "{}={}", s.key, o.value);
            }
        }
        for s in settings(FILE) {
            for o in s.options {
                assert!(cs2_convar_value_allowed(&s.key, o.value), "{}={}", s.key, o.value);
            }
        }
    }

    #[test]
    fn a_line_the_game_did_not_write_is_not_editable() {
        // Versão antiga do jogo: a chave sem o sufixo não é a que o jogo lê hoje.
        let old = FILE.replace("fps_max_ui$2", "fps_max_ui");
        let ui = settings(&old).pop().unwrap();
        assert_eq!((ui.current_value_label, ui.options.len()), (None, 0));
        assert_eq!(edits_for(&old, &[], &[choice(FPS_MAX_UI, Some("120"))]), None);
        assert_eq!(edits_for(&old, &[], &[choice("fps_max_ui", Some("120"))]), None);
        assert_eq!(
            edits_for(&old, &[], &[choice(FPS_MAX_UI, None)]),
            Some(vec![(FPS_MAX, "999")])
        );
    }

    #[test]
    fn profiles_cap_the_game_at_999_unless_the_user_chose_otherwise() {
        assert_eq!(edits_for(FILE, &[], &[]), Some(vec![(FPS_MAX, "999")]));
        assert_eq!(fps_max_target(FILE, &[]).as_deref(), Some("999"));
        // Já é 999 (também no formato com casas do jogo): nada a gravar, mas é o valor do perfil.
        let already = FILE.replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"999.000000\"");
        assert_ne!(already, FILE);
        assert_eq!(edits_for(&already, &[], &[]), Some(vec![]));
        assert_eq!(fps_max_target(&already, &[]).as_deref(), Some("999"));
        // Outro valor e "manter".
        let other = [choice(FPS_MAX, Some("240"))];
        assert_eq!(edits_for(FILE, &other, &[]), Some(vec![(FPS_MAX, "240")]));
        assert_eq!(fps_max_target(FILE, &other).as_deref(), Some("240"));
        let keep = [choice(FPS_MAX, None)];
        assert_eq!(edits_for(FILE, &keep, &[]), Some(vec![]));
        assert_eq!(fps_max_target(FILE, &keep), None);
        // Sem a linha, o padrão é pulado (o app não a cria) e a escolha explícita é recusada.
        let missing = kv::remove_key(FILE, FPS_MAX);
        assert_eq!(edits_for(&missing, &[], &[]), Some(vec![]));
        assert_eq!(fps_max_target(&missing, &[]), None);
        assert_eq!(edits_for(&missing, &other, &[]), None);
        assert!(profile_settings(Some(&missing)).nth(1).unwrap().options.is_empty());
        for bad in [
            vec![choice(FPS_MAX, Some("1"))],
            vec![choice(FPS_MAX, Some("998"))],
            vec![choice(FPS_MAX, Some("999.000000"))],
            vec![choice(FPS_MAX, Some("-1"))],
            vec![choice(FPS_MAX, None), choice(FPS_MAX, Some("999"))],
        ] {
            assert_eq!(edits_for(FILE, &bad, &[]), None, "{bad:?}");
        }
    }

    #[test]
    fn accepts_only_the_listed_choices() {
        let keep = choice(FPS_MAX, None);
        assert_eq!(
            edits_for(
                FILE,
                &[choice(CONTRAST, Some("0")), keep.clone()],
                &[choice(FPS_MAX_UI, Some("240"))]
            ),
            Some(vec![(CONTRAST, "0"), (FPS_MAX_UI, "240")])
        );
        // Já é o valor atual.
        assert_eq!(edits_for(FILE, &[choice(FPS_MAX, Some("0"))], &[]), Some(vec![]));
        for bad in [
            choice(FPS_MAX_UI, Some("1")),
            choice(FPS_MAX_UI, Some("0.000000")),
            choice(FPS_MAX_UI, Some("-1")),
            // O contraste e o fps_max vêm com os ajustes do perfil, não com os limites.
            choice(FPS_MAX, Some("240")),
            choice(CONTRAST, Some("0")),
            choice("r_fullscreen_gamma", Some("2")),
            choice("fps_max_tools", Some("60")),
        ] {
            assert_eq!(edits_for(FILE, &[], std::slice::from_ref(&bad)), None, "{bad:?}");
        }
        assert_eq!(
            edits_for(
                FILE,
                &[],
                &[choice(FPS_MAX_UI, Some("60")), choice(FPS_MAX_UI, Some("120"))]
            ),
            None
        );
    }
    #[test]
    fn profiles_turn_contrast_on_unless_the_user_chose_otherwise() {
        let file = FILE.replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"999\"");
        let off = file.replace("visibility_mode\"\t\t\"1\"", "visibility_mode\"\t\t\"0\"");
        assert_ne!(off, file);
        assert_eq!(edits_for(&off, &[], &[]), Some(vec![(CONTRAST, "1")]));
        assert_eq!(edits_for(&file, &[], &[]), Some(vec![]), "já ativado");
        // Desativar e manter são respeitados.
        assert_eq!(
            edits_for(&file, &[choice(CONTRAST, Some("0"))], &[]),
            Some(vec![(CONTRAST, "0")])
        );
        assert_eq!(edits_for(&off, &[choice(CONTRAST, None)], &[]), Some(vec![]));
        for bad in [
            vec![choice(CONTRAST, Some("2"))],
            vec![choice(CONTRAST, None), choice(CONTRAST, Some("1"))],
        ] {
            assert_eq!(edits_for(&off, &bad, &[]), None, "{bad:?}");
        }
        // O jogo ainda não gravou a linha (ou tem um valor desconhecido): o perfil segue sem o contraste.
        for text in [
            kv::remove_key(&file, CONTRAST),
            off.replace("visibility_mode\"\t\t\"0\"", "visibility_mode\"\t\t\"7\""),
        ] {
            assert_eq!(edits_for(&text, &[], &[]), Some(vec![]));
            assert_eq!(edits_for(&text, &[choice(CONTRAST, Some("1"))], &[]), None);
            assert!(profile_settings(Some(&text)).next().unwrap().options.is_empty());
        }
        assert_eq!(profile_settings(None).next().unwrap().options.len(), 2);
    }

    #[test]
    fn telemetry_is_never_exposed_or_editable_in_profiles_or_user_choices() {
        let with_telemetry = kv::set_or_insert(FILE, TELEMETRY, "1");
        assert!(!is_profile_key(TELEMETRY));
        assert!(profile_settings(Some(&with_telemetry)).all(|s| s.key != TELEMETRY));
        assert!(settings(&with_telemetry).iter().all(|s| s.key != TELEMETRY));
        assert_eq!(edits_for(&with_telemetry, &[], &[choice(TELEMETRY, Some("2"))]), None);
        assert_eq!(edits_for(&with_telemetry, &[], &[choice(TELEMETRY, None)]), None);
    }
}
