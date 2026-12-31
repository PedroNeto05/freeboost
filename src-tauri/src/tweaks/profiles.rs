//! Perfis pré-definidos: conjuntos de tweaks que o usuário aplica de uma vez.
//!
//! Regras:
//! - Perfis NUNCA incluem tweaks `Dangerous` (Isolamento do Núcleo, Defender) — há teste para isso.
//! - Perfis só LIGAM tweaks (aditivos); nunca desligam o que o usuário já tem.
//! - Todos os perfis são seguros para anti-cheat (FACEIT, Gamers Club, Vanguard).

use rust_i18n::t;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProfileCategory {
    General,
    Game,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: ProfileCategory,
    /// Nome de ícone lucide (kebab-case) sugerido para a UI.
    pub icon: String,
    /// Tweaks `Toggle` que o perfil liga.
    pub enable: Vec<String>,
    /// Ações executadas ao aplicar (ex.: liberar memória em espera).
    pub actions: Vec<String>,
}

struct Def {
    id: &'static str,
    /// Segmento da chave de tradução: `profiles.<key>.name` / `profiles.<key>.description` (locales/profiles.yml).
    key: &'static str,
    category: ProfileCategory,
    icon: &'static str,
    /// Grupos somados pelo `catalog()` (sem repetir).
    enable: &'static [&'static [&'static str]],
    actions: &'static [&'static str],
}

const BALANCED: &[&str] = &[
    "game-mode",
    "menu-delay",
    "telemetry",
    "lockscreen-tips",
    "bing-search",
    "file-extensions",
    "end-task",
    "verbose-bsod",
];

const PERFORMANCE_EXTRA: &[&str] = &[
    "game-priority",
    "win32-priority",
    "game-dvr",
    "transparency",
    "background-apps",
    "network-optimization",
    "hags",
    "windowed-optimizations",
];

const MAX_EXTRA: &[&str] = &[
    "ultimate-power",
    "services-manual",
    "fast-startup",
    "hibernation",
    "sticky-keys",
    "filter-keys",
    "toggle-keys",
    "mouse-acceleration",
];

const COMPETITIVE_FPS: &[&str] = &[
    "game-mode",
    "game-priority",
    "win32-priority",
    "mouse-acceleration",
    "game-dvr",
    "network-optimization",
    "ultimate-power",
    "sticky-keys",
    "filter-keys",
    "toggle-keys",
    "windowed-optimizations",
    "background-apps",
    "menu-delay",
];

const DEFS: &[Def] = &[
    // ----- Gerais -----
    Def {
        id: "balanced",
        key: "balanced",
        category: ProfileCategory::General,
        icon: "scale",
        enable: &[BALANCED],
        actions: &[],
    },
    Def {
        id: "performance",
        key: "performance",
        category: ProfileCategory::General,
        icon: "gauge",
        enable: &[BALANCED, PERFORMANCE_EXTRA],
        actions: &[],
    },
    Def {
        id: "max-performance",
        key: "maxPerformance",
        category: ProfileCategory::General,
        icon: "zap",
        enable: &[BALANCED, PERFORMANCE_EXTRA, MAX_EXTRA],
        actions: &["purge-standby", "flush-dns"],
    },
    Def {
        id: "privacy",
        key: "privacy",
        category: ProfileCategory::General,
        icon: "shield",
        enable: &[&[
            "telemetry",
            "location-tracking",
            "lockscreen-tips",
            "copilot",
            "bing-search",
            "background-apps",
        ]],
        actions: &[],
    },
    Def {
        id: "laptop",
        key: "laptop",
        category: ProfileCategory::General,
        icon: "laptop",
        enable: &[&[
            "game-mode",
            "menu-delay",
            "telemetry",
            "lockscreen-tips",
            "bing-search",
            "background-apps",
            "transparency",
            "game-dvr",
        ]],
        actions: &[],
    },
    // ----- Jogos -----
    Def {
        id: "cs2-competitive",
        key: "cs2Competitive",
        category: ProfileCategory::Game,
        icon: "crosshair",
        enable: &[COMPETITIVE_FPS],
        actions: &["purge-standby", "flush-dns"],
    },
    Def {
        id: "valorant",
        key: "valorant",
        category: ProfileCategory::Game,
        icon: "target",
        enable: &[COMPETITIVE_FPS],
        actions: &["purge-standby", "flush-dns"],
    },
    Def {
        id: "battle-royale",
        key: "battleRoyale",
        category: ProfileCategory::Game,
        icon: "swords",
        enable: &[&[
            "game-mode",
            "hags",
            "game-priority",
            "win32-priority",
            "game-dvr",
            "ultimate-power",
            "windowed-optimizations",
            "network-optimization",
            "background-apps",
        ]],
        actions: &["purge-standby"],
    },
    Def {
        id: "streaming",
        key: "streaming",
        category: ProfileCategory::Game,
        icon: "radio",
        enable: &[&[
            "game-mode",
            "hags",
            "game-priority",
            "network-optimization",
            "ultimate-power",
            "telemetry",
            "menu-delay",
        ]],
        actions: &[],
    },
    Def {
        id: "low-end",
        key: "lowEnd",
        category: ProfileCategory::Game,
        icon: "cpu",
        enable: &[&[
            "game-mode",
            "transparency",
            "background-apps",
            "services-manual",
            "game-dvr",
            "ultimate-power",
            "telemetry",
            "menu-delay",
            "game-priority",
        ]],
        actions: &["purge-standby"],
    },
];

fn merge(parts: &[&[&str]]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        for id in *part {
            if !out.iter().any(|x| x == id) {
                out.push((*id).to_string());
            }
        }
    }
    out
}

pub fn catalog() -> Vec<TweakProfile> {
    DEFS.iter()
        .map(|d| {
            let name_key = format!("profiles.{}.name", d.key);
            let description_key = format!("profiles.{}.description", d.key);
            TweakProfile {
                id: d.id.to_string(),
                name: t!(&name_key).into_owned(),
                description: t!(&description_key).into_owned(),
                category: d.category,
                icon: d.icon.to_string(),
                enable: merge(d.enable),
                actions: d.actions.iter().map(|s| s.to_string()).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tweaks::{RiskLevel, TweakKind, catalog::catalog as tweak_catalog};

    #[test]
    fn profiles_reference_real_safe_tweaks() {
        let tweaks = tweak_catalog();
        for p in catalog() {
            assert!(!p.enable.is_empty(), "perfil {} vazio", p.id);
            for id in &p.enable {
                let t = tweaks
                    .iter()
                    .find(|t| t.id == id)
                    .unwrap_or_else(|| panic!("perfil {}: tweak inexistente {id}", p.id));
                assert_eq!(t.kind(), TweakKind::Toggle, "perfil {}: {id} não é toggle", p.id);
                assert_ne!(t.risk, RiskLevel::Dangerous, "perfil {}: {id} é perigoso", p.id);
                assert!(
                    t.anticheat_warning.is_none(),
                    "perfil {}: {id} tem aviso anti-cheat",
                    p.id
                );
            }
            for id in &p.actions {
                let t = tweaks
                    .iter()
                    .find(|t| t.id == id)
                    .unwrap_or_else(|| panic!("perfil {}: ação inexistente {id}", p.id));
                assert_eq!(t.kind(), TweakKind::Action, "perfil {}: {id} não é ação", p.id);
                assert_ne!(t.risk, RiskLevel::Dangerous);
            }
        }
    }

    #[test]
    fn competitive_profiles_disable_accessibility_hotkeys() {
        let c = catalog();
        for pid in ["cs2-competitive", "max-performance", "valorant"] {
            let p = c.iter().find(|p| p.id == pid).unwrap();
            for id in ["sticky-keys", "filter-keys", "toggle-keys"] {
                assert!(p.enable.iter().any(|e| e == id), "perfil {pid} sem {id}");
            }
        }
    }

    #[test]
    fn no_profile_enables_wifi_sense() {
        // O WiFi Sense não existe desde o Windows 10 1803: aparece como "Já feito" e fica fora dos perfis.
        assert!(catalog().iter().all(|p| !p.enable.iter().any(|e| e == "wifi-sense")));
    }

    #[test]
    fn every_profile_is_translated() {
        for d in DEFS {
            for field in ["name", "description"] {
                let key = format!("profiles.{}.{field}", d.key);
                let en = t!(&key, locale = "en");
                let pt = t!(&key, locale = "pt-BR");
                // Chave inexistente: o rust-i18n devolve a própria chave.
                assert!(en != key && pt != key, "{key} sem tradução");
            }
        }
        let c = catalog();
        let cs2 = c.iter().find(|p| p.id == "cs2-competitive").unwrap();
        assert_eq!(cs2.name, "CS2 Competitive", "sem set_locale o idioma é en");
        assert_eq!(t!("profiles.cs2Competitive.name", locale = "pt-BR"), "CS2 Competitivo");
    }

    #[test]
    fn ids_unique() {
        let c = catalog();
        for (i, p) in c.iter().enumerate() {
            assert!(c.iter().skip(i + 1).all(|q| q.id != p.id));
        }
    }
}
