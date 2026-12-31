//! "Já feito": otimizações que não têm o que fazer neste PC porque o resultado já existe
//! (ex.: remover o OneDrive quando ele nem está instalado). A UI mostra como concluídas.
//!
//! Só entram casos em que dá para afirmar com certeza a partir do `Snapshot` (leituras baratas).
//! Na dúvida, fica de fora: a otimização continua disponível para o usuário.

use rust_i18n::t;

use super::conflicts::Snapshot;

/// Primeira build do Windows 11.
pub(super) const WIN11: u32 = 22000;
/// Windows 10 1803: o WiFi Sense (conexão automática a hotspots sugeridos) foi removido do Windows.
const WIN10_1803: u32 = 17134;
/// Windows 11 22H2.
const WIN11_22H2: u32 = 22621;
/// UBR do 22H2 em que o "Finalizar tarefa" chegou (KB5030310 / Moment 4, build 22621.2361, set/2023).
const WIN11_22H2_END_TASK_UBR: u32 = 2361;
/// Windows 11 23H2: já vem com "Finalizar tarefa" no botão direito da barra de tarefas.
const WIN11_23H2: u32 = 22631;
/// Windows 11 24H2: o Copilot integrado deu lugar ao app Microsoft Copilot (pacote da Store).
const WIN11_24H2: u32 = 26100;

/// Motivo (já traduzido no idioma atual) pelo qual a otimização já está feita neste PC, ou `None`.
pub fn reason(id: &str, s: &Snapshot) -> Option<String> {
    reason_key(id, s).map(|key| t!(key).into_owned())
}

/// Chave em `locales/tweaks.yml` do motivo de "já feito".
fn reason_key(id: &str, s: &Snapshot) -> Option<&'static str> {
    let win10 = s.windows_build.is_some_and(|b| b < WIN11);
    match id {
        "remove-onedrive" if !s.onedrive_installed => Some("tweaks.done.oneDriveMissing"),
        "taskbar-left" if win10 => Some("tweaks.done.taskbarLeftWin10"),
        "classic-context-menu" if win10 => Some("tweaks.done.contextMenuWin10"),
        "hide-gallery-home" if win10 => Some("tweaks.done.galleryHomeWin10"),
        "start-recommendations" if win10 => Some("tweaks.done.startRecommendationsWin10"),
        "copilot" if s.windows_build.is_some_and(|b| b >= WIN11_24H2) && !s.has_copilot_app() => {
            Some("tweaks.done.copilotMissing")
        }
        "fast-startup" if s.hibernation_off => Some("tweaks.done.fastStartupNoHibernation"),
        "wifi-sense" if s.windows_build.is_some_and(|b| b >= WIN10_1803) => Some("tweaks.done.wifiSenseRemoved"),
        _ => None,
    }
}

/// "Finalizar tarefa" existe nesta versão: 23H2+ (22631) ou 22H2 (22621) com a atualização de setembro
/// de 2023 (Moment 4, KB5030310, build 22621.2361) ou mais nova. Build desconhecida = não afirma nada (libera);
/// 22H2 sem UBR legível = não dá para confirmar (trava).
fn has_end_task(build: Option<u32>, ubr: Option<u32>) -> bool {
    match build {
        None => true,
        Some(b) if b >= WIN11_23H2 => true,
        Some(WIN11_22H2) => ubr.is_some_and(|u| u >= WIN11_22H2_END_TASK_UBR),
        Some(_) => false,
    }
}

/// Motivo (traduzido) para não deixar LIGAR por falta do recurso nesta versão do Windows (`None` = liberado).
/// Diferente do "já feito": aqui o resultado NÃO existe, só não há como obtê-lo neste PC.
pub fn unavailable(id: &str, windows_build: Option<u32>, windows_ubr: Option<u32>) -> Option<String> {
    match id {
        "end-task" if !has_end_task(windows_build, windows_ubr) => Some(t!("tweaks.unavailable.endTask").into_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_only_with_evidence() {
        // Retrato vazio (build desconhecida, OneDrive presente): nada é afirmado.
        let s = Snapshot {
            onedrive_installed: true,
            ..Default::default()
        };
        for id in [
            "remove-onedrive",
            "taskbar-left",
            "classic-context-menu",
            "hide-gallery-home",
            "start-recommendations",
            "copilot",
            "fast-startup",
        ] {
            assert_eq!(reason(id, &s), None, "{id}");
        }
    }

    #[test]
    fn windows_10_and_missing_apps() {
        let s = Snapshot {
            windows_build: Some(19045),
            ..Default::default()
        };
        assert!(reason("remove-onedrive", &s).is_some());
        assert!(reason("taskbar-left", &s).is_some());
        assert!(reason("classic-context-menu", &s).is_some());
        assert!(reason("hide-gallery-home", &s).is_some());
        assert!(reason("start-recommendations", &s).is_some());
        // Copilot no Windows 10 pode ser integrado: não afirmamos nada.
        assert_eq!(reason("copilot", &s), None);

        let w11 = Snapshot {
            windows_build: Some(26100),
            onedrive_installed: true,
            ..Default::default()
        };
        assert_eq!(reason("taskbar-left", &w11), None);
        assert_eq!(reason("hide-gallery-home", &w11), None);
        assert_eq!(reason("start-recommendations", &w11), None);
        assert!(reason("copilot", &w11).is_some());
        let with_app = Snapshot {
            appx: vec!["microsoft.copilot_1.25.0.0_x64__8wekyb3d8bbwe".into()],
            ..w11
        };
        assert_eq!(reason("copilot", &with_app), None);
    }

    /// Somente leitura, no PC real: `cargo test --lib satisfied::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        let s = Snapshot::capture();
        println!(
            "build={:?} onedrive={} hibernation_off={}",
            s.windows_build, s.onedrive_installed, s.hibernation_off
        );
        for id in [
            "remove-onedrive",
            "taskbar-left",
            "classic-context-menu",
            "copilot",
            "fast-startup",
        ] {
            println!("{id}: {:?}", reason(id, &s));
        }
        for d in super::super::catalog::catalog()
            .iter()
            .filter(|d| d.id == "utc-time" || d.id == "sync-time")
        {
            println!(
                "{} -> {:?} conflicts={:?}",
                d.id,
                super::super::adapted(d, &s),
                super::super::conflicts::for_tweak(d.id, &s)
            );
        }
    }

    #[test]
    fn wifi_sense_and_end_task_by_build() {
        let at = |b: u32| Snapshot {
            windows_build: Some(b),
            onedrive_installed: true,
            ..Default::default()
        };
        assert_eq!(reason("wifi-sense", &at(16299)), None);
        assert!(reason("wifi-sense", &at(17134)).is_some());
        assert!(reason("wifi-sense", &at(19045)).is_some());
        assert!(reason("wifi-sense", &at(26100)).is_some());
        assert_eq!(reason("wifi-sense", &Snapshot::default()), None, "build desconhecida");

        assert!(unavailable("end-task", Some(19045), Some(9999)).is_some());
        assert!(unavailable("end-task", Some(22000), Some(9999)).is_some(), "21H2");
        assert!(unavailable("end-task", Some(22621), None).is_some(), "22H2 sem UBR");
        assert!(
            unavailable("end-task", Some(22621), Some(2283)).is_some(),
            "22H2 antigo"
        );
        assert_eq!(unavailable("end-task", Some(22621), Some(2361)), None, "22H2 Moment 4");
        assert_eq!(unavailable("end-task", Some(22621), Some(4890)), None);
        assert_eq!(unavailable("end-task", Some(22631), None), None);
        assert_eq!(unavailable("end-task", Some(26100), Some(1)), None);
        assert_eq!(unavailable("end-task", None, None), None, "build desconhecida");
        assert_eq!(unavailable("dark-mode", Some(19045), None), None);
        assert!(unavailable("end-task", Some(19045), None).unwrap().contains("22H2"));
        assert!(t!("tweaks.unavailable.endTask", locale = "pt-BR").contains("22H2 atualizado (build 22621.2361)"));
    }

    #[test]
    fn fast_startup_needs_hibernation() {
        let s = Snapshot {
            hibernation_off: true,
            onedrive_installed: true,
            ..Default::default()
        };
        assert!(reason("fast-startup", &s).is_some());
    }
}
