//! Avisos de conflito: programas/situações DESTE PC que um tweak pode afetar.
//!
//! Um "retrato" barato do ambiente (`Snapshot`) é montado uma vez por chamada de
//! `list_tweaks`/`set_tweak`, só com leituras de registro + lista de processos (sem PowerShell).
//! As regras são dados: um conflito só aparece se o detector encontrar algo real neste PC.

use rust_i18n::t;
use serde::Serialize;
use winreg::enums::KEY_READ;

use crate::util::registry::{APPX_REPO, DISPLAY_CLASS, Hive, NT_CURRENT_VERSION, SERVICES, open};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TweakConflict {
    pub program: String,
    pub message: String,
    pub trigger: ConflictTrigger,
    pub severity: ConflictSeverity,
}

/// `Enable` = ao ligar o toggle / executar a ação; `Disable` = ao desligar o toggle.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConflictTrigger {
    Enable,
    Disable,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ConflictSeverity {
    Info,
    Warning,
}

// ---------------------------------------------------------------------------
// Retrato do ambiente
// ---------------------------------------------------------------------------

/// Tudo em minúsculas para comparação por substring.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// `DisplayName` dos programas instalados (Uninstall HKLM, WOW6432Node e HKCU).
    pub programs: Vec<String>,
    /// Nomes completos dos pacotes Appx/Store do usuário.
    pub appx: Vec<String>,
    /// Nomes dos executáveis em execução.
    pub processes: Vec<String>,
    /// Chaves de serviço/driver existentes (só as que as regras consultam).
    pub services: Vec<String>,
    /// Nomes das placas de vídeo (DriverDesc).
    pub gpus: Vec<String>,
    pub has_battery: bool,
    /// Alguma interface de rede com IP fixo (EnableDHCP=0 com IPAddress válido).
    pub static_ip: bool,
    /// A pasta do OneDrive existe e tem arquivos.
    pub onedrive_has_files: bool,
    /// Inscrito no Windows Insider.
    pub insider: bool,
    /// Outros sistemas no PC (dual boot). `None` = varredura indisponível: nenhuma regra afirma nada.
    pub dualboot: Option<crate::dualboot::DualBootInfo>,
    /// Build do Windows (`CurrentBuild`), ex.: 19045 (Win10 22H2), 26100 (Win11 24H2).
    pub windows_build: Option<u32>,
    /// Revisão da build (`UBR`), ex.: 2361 em 22621.2361.
    pub windows_ubr: Option<u32>,
    /// O OneDrive está instalado (executável presente).
    pub onedrive_installed: bool,
    /// A hibernação está desativada (`HibernateEnabled=0`).
    pub hibernation_off: bool,
    /// FACEIT (cliente ou AC) / Vanguard e estado do HVCI (a FACEIT trava o "Desativar Isolamento do Núcleo").
    pub anticheat: crate::anticheat::AntiCheatStatus,
}

impl Snapshot {
    fn program(&self, needles: &[&str]) -> bool {
        self.programs.iter().any(|p| needles.iter().any(|n| p.contains(n)))
    }
    fn appx(&self, needles: &[&str]) -> bool {
        self.appx.iter().any(|p| needles.iter().any(|n| p.contains(n)))
    }
    fn process(&self, names: &[&str]) -> bool {
        self.processes.iter().any(|p| names.iter().any(|n| p == n))
    }
    fn service(&self, names: &[&str]) -> bool {
        self.services
            .iter()
            .any(|s| names.iter().any(|n| s.eq_ignore_ascii_case(n)))
    }
    fn gpu(&self, pred: impl Fn(&str) -> bool) -> Option<String> {
        self.gpus.iter().find(|g| pred(g)).cloned()
    }
    /// App Microsoft Copilot (Store) instalado para o usuário.
    pub fn has_copilot_app(&self) -> bool {
        self.appx(&["microsoft.copilot_"])
    }
    /// Nome dos outros sistemas instalados ("Ubuntu e Windows (D:)").
    fn other_os(&self) -> Option<String> {
        self.dualboot.as_ref().and_then(|d| d.label())
    }
    /// Nome dos outros sistemas que usam relógio em UTC (Linux/macOS).
    fn utc_os(&self) -> Option<String> {
        self.dualboot.as_ref().and_then(|d| d.utc_label())
    }
    /// A varredura rodou e não achou Linux nem macOS.
    fn no_utc_os(&self) -> bool {
        self.dualboot.as_ref().is_some_and(|d| !d.utc_clock)
    }

    /// Monta o retrato do PC atual (só leituras).
    pub fn capture() -> Self {
        let programs = crate::util::registry::installed_program_names();
        let processes = running_processes();
        // Mesmos programas/processos já lidos aqui: a trava e o aviso usam o mesmo critério.
        let anticheat = crate::anticheat::detect_with(&programs, &processes);
        Self {
            programs,
            appx: appx_packages(),
            processes,
            services: existing_services(),
            gpus: gpu_names(),
            has_battery: has_battery(),
            static_ip: has_static_ip(),
            onedrive_has_files: onedrive_has_files(),
            insider: is_insider(),
            // Cache aquecido no boot do app; só a primeira chamada pode esperar a varredura.
            dualboot: Some(crate::dualboot::get()).filter(|d| d.scanned),
            windows_build: windows_build(),
            windows_ubr: windows_ubr(),
            onedrive_installed: super::actions::onedrive_installed(),
            hibernation_off: super::custom::check(super::catalog::Custom::Hibernation) == Some(true),
            anticheat,
        }
    }
}

fn appx_packages() -> Vec<String> {
    open(Hive::Hkcu, APPX_REPO)
        .map(|k| k.enum_keys().filter_map(Result::ok).map(|n| n.to_lowercase()).collect())
        .unwrap_or_default()
}

/// Nomes dos processos abertos (snapshot do Toolhelp: não abre handle em processo nenhum).
fn running_processes() -> Vec<String> {
    crate::util::processes::names_lowercase()
}

/// Serviços/drivers consultados pelas regras (só verifica se a chave existe). Os nomes vêm de
/// `anticheat.rs` (fonte única); os da FACEIT ficam lá, que decide a trava e o aviso do HVCI.
fn watched_services() -> impl Iterator<Item = &'static str> {
    use crate::anticheat::{GAMERSCLUB_SERVICES, VANGUARD_SERVICES};
    VANGUARD_SERVICES.iter().chain(GAMERSCLUB_SERVICES).copied()
}

fn existing_services() -> Vec<String> {
    let Some(root) = open(Hive::Hklm, SERVICES) else {
        return Vec::new();
    };
    watched_services()
        .filter(|s| root.open_subkey_with_flags(s, KEY_READ).is_ok())
        .map(str::to_string)
        .collect()
}

fn gpu_names() -> Vec<String> {
    let Some(root) = open(Hive::Hklm, DISPLAY_CLASS) else {
        return Vec::new();
    };
    root.enum_keys()
        .filter_map(Result::ok)
        .filter(|k| k.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|k| root.open_subkey_with_flags(&k, KEY_READ).ok())
        .filter_map(|k| k.get_value::<String, _>("DriverDesc").ok())
        .map(|d| d.to_lowercase())
        .collect()
}

fn has_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    // BatteryFlag: 128 = sem bateria, 255 = desconhecido.
    unsafe { GetSystemPowerStatus(&mut st).is_ok() && st.BatteryFlag != 128 && st.BatteryFlag != 255 }
}

fn has_static_ip() -> bool {
    let Some(root) = open(
        Hive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces",
    ) else {
        return false;
    };
    root.enum_keys()
        .filter_map(Result::ok)
        .filter_map(|n| root.open_subkey_with_flags(&n, KEY_READ).ok())
        .any(|k| {
            let dhcp_off = matches!(k.get_value::<u32, _>("EnableDHCP"), Ok(0));
            let ips: Vec<String> = k.get_value("IPAddress").unwrap_or_default();
            dhcp_off && ips.iter().any(|ip| !ip.trim().is_empty() && ip.trim() != "0.0.0.0")
        })
}

fn onedrive_has_files() -> bool {
    std::env::var_os("OneDrive")
        .and_then(|p| std::fs::read_dir(p).ok())
        .is_some_and(|mut rd| {
            rd.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().eq_ignore_ascii_case("desktop.ini")))
        })
}

pub(super) fn windows_build() -> Option<u32> {
    open(Hive::Hklm, NT_CURRENT_VERSION)?
        .get_value::<String, _>("CurrentBuild")
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Revisão da build (`UBR`, DWORD): sobe a cada atualização cumulativa (ex.: 22621.**2361**).
pub(super) fn windows_ubr() -> Option<u32> {
    open(Hive::Hklm, NT_CURRENT_VERSION)?.get_value::<u32, _>("UBR").ok()
}

fn is_insider() -> bool {
    let Some(k) = open(Hive::Hklm, r"SOFTWARE\Microsoft\WindowsSelfHost\Applicability") else {
        return false;
    };
    let branch = k.get_value::<String, _>("BranchName").unwrap_or_default();
    let preview = k.get_value::<u32, _>("EnablePreviewBuilds").unwrap_or(0);
    !branch.trim().is_empty() || preview != 0
}

// ---------------------------------------------------------------------------
// Regras
// ---------------------------------------------------------------------------

use ConflictSeverity::{Info, Warning};
use ConflictTrigger::{Disable, Enable};

struct Rule {
    tweak: &'static str,
    trigger: ConflictTrigger,
    severity: ConflictSeverity,
    /// Chave do texto em `locales/tweaks.yml` (traduzido ao montar o conflito).
    message: &'static str,
    /// Devolve o nome do programa/situação detectado, ou `None` se não se aplica a este PC.
    detect: fn(&Snapshot) -> Option<String>,
}

/// Nome próprio (não se traduz), ex.: "WhatsApp".
fn when(hit: bool, label: &str) -> Option<String> {
    hit.then(|| label.to_string())
}

/// Situação descrita em texto (chave em `locales/tweaks.yml`), traduzida no idioma atual.
fn when_t(hit: bool, key: &str) -> Option<String> {
    hit.then(|| t!(key).into_owned())
}

/// Clientes de VPN conhecidos: (rótulo, trechos do nome instalado em minúsculas).
const VPNS: &[(&str, &[&str])] = &[
    ("Radmin VPN", &["radmin vpn"]),
    ("Hamachi", &["hamachi"]),
    ("WireGuard", &["wireguard"]),
    ("OpenVPN", &["openvpn"]),
    ("NordVPN", &["nordvpn"]),
    ("ProtonVPN", &["proton vpn", "protonvpn"]),
    ("Tailscale", &["tailscale"]),
    ("ZeroTier", &["zerotier"]),
    ("ExpressVPN", &["expressvpn"]),
    ("Surfshark", &["surfshark"]),
    ("Cloudflare WARP", &["cloudflare warp"]),
];

/// Antivírus de terceiros (instalados) — se nenhum, desligar o Defender deixa o PC desprotegido.
const OTHER_AV: &[&str] = &[
    "kaspersky",
    "avast",
    "avg antivirus",
    "avg internet",
    "bitdefender",
    "eset ",
    "norton",
    "mcafee",
    "malwarebytes",
    "avira",
    "sophos",
    "trend micro",
    "panda dome",
    "f-secure",
    "webroot",
    "comodo",
    "360 total security",
    "g data",
    "emsisoft",
    "k7 ",
];

fn rules() -> Vec<Rule> {
    vec![
        // ------------------------------------------------ Apps da Store em segundo plano
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.whatsapp",
            detect: |s| when(s.appx(&["whatsappdesktop"]), "WhatsApp"),
        },
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.phoneLink",
            detect: |s| when_t(s.appx(&["microsoft.yourphone"]), "tweaks.conflict.program.phoneLink"),
        },
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.teams",
            detect: |s| when(s.appx(&["msteams", "microsoftteams"]), "Microsoft Teams"),
        },
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.telegram",
            detect: |s| when(s.appx(&["telegramdesktop"]), "Telegram (Store)"),
        },
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.discord",
            detect: |s| when(s.appx(&["discord"]), "Discord (Store)"),
        },
        Rule {
            tweak: "background-apps",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.spotify",
            detect: |s| when(s.appx(&["spotifyab.spotifymusic"]), "Spotify (Store)"),
        },
        // ------------------------------------------------ Isolamento do Núcleo
        Rule {
            tweak: "core-isolation",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.vanguard",
            detect: |s| {
                when(
                    s.program(&["riot vanguard"])
                        || s.service(crate::anticheat::VANGUARD_SERVICES)
                        || s.process(&["vgtray.exe"]),
                    "Riot Vanguard",
                )
            },
        },
        Rule {
            tweak: "core-isolation",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.faceit",
            // Mesmo critério da trava (`anticheat::faceit_detected`): cliente ou AC da FACEIT.
            detect: |s| when(s.anticheat.faceit, "FACEIT"),
        },
        Rule {
            tweak: "core-isolation",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.gamersClub",
            detect: |s| {
                when(
                    s.program(&["gamers club", "gamersclub"]) || s.service(crate::anticheat::GAMERSCLUB_SERVICES),
                    "Gamers Club Anti-Cheat",
                )
            },
        },
        // ------------------------------------------------ Defender
        Rule {
            tweak: "defender-realtime",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.noAntivirus",
            detect: |s| when_t(!s.program(OTHER_AV), "tweaks.conflict.program.noAntivirus"),
        },
        // ------------------------------------------------ Game DVR
        Rule {
            tweak: "game-dvr",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.gameBar",
            detect: |s| when(s.appx(&["microsoft.xboxgamingoverlay"]), "Xbox Game Bar"),
        },
        // ------------------------------------------------ Serviços para Manual
        Rule {
            tweak: "services-manual",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.xboxServices",
            detect: |s| when_t(s.appx(&["microsoft.gamingapp"]), "tweaks.conflict.program.xboxApp"),
        },
        Rule {
            tweak: "services-manual",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.fax",
            detect: |s| when_t(s.program(&["fax"]), "tweaks.conflict.program.fax"),
        },
        Rule {
            tweak: "services-manual",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.mapsOffline",
            detect: |s| when_t(s.appx(&["microsoft.windowsmaps"]), "tweaks.conflict.program.maps"),
        },
        // ------------------------------------------------ Localização
        Rule {
            tweak: "location-tracking",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.mapsLocation",
            detect: |s| when_t(s.appx(&["microsoft.windowsmaps"]), "tweaks.conflict.program.maps"),
        },
        Rule {
            tweak: "location-tracking",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.weatherLocation",
            detect: |s| when_t(s.appx(&["microsoft.bingweather"]), "tweaks.conflict.program.weather"),
        },
        // ------------------------------------------------ Telemetria
        Rule {
            tweak: "telemetry",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.insider",
            detect: |s| when(s.insider, "Windows Insider"),
        },
        // ------------------------------------------------ Energia
        Rule {
            tweak: "hibernation",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.hibernationBattery",
            detect: |s| when_t(s.has_battery, "tweaks.conflict.program.laptop"),
        },
        Rule {
            tweak: "ultimate-power",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.ultimatePowerBattery",
            detect: |s| when_t(s.has_battery, "tweaks.conflict.program.laptop"),
        },
        Rule {
            tweak: "fast-startup",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.fastStartupBattery",
            detect: |s| when_t(s.has_battery, "tweaks.conflict.program.laptop"),
        },
        // ------------------------------------------------ Dual boot
        Rule {
            tweak: "utc-time",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.utcNoOtherOs",
            detect: |s| when_t(s.no_utc_os(), "tweaks.conflict.program.noUtcOs"),
        },
        Rule {
            tweak: "utc-time",
            trigger: Disable,
            severity: Warning,
            message: "tweaks.conflict.utcOtherOs",
            detect: |s| s.utc_os(),
        },
        Rule {
            tweak: "fast-startup",
            trigger: Disable,
            severity: Warning,
            message: "tweaks.conflict.fastStartupDualBoot",
            detect: |s| s.other_os(),
        },
        Rule {
            tweak: "hibernation",
            trigger: Disable,
            severity: Info,
            message: "tweaks.conflict.hibernationDualBoot",
            detect: |s| s.other_os(),
        },
        // ------------------------------------------------ HAGS
        Rule {
            tweak: "hags",
            trigger: Disable,
            severity: Warning,
            message: "tweaks.conflict.hagsFrameGen",
            detect: |s| {
                s.gpu(|g| g.contains("nvidia") && (g.contains("rtx 40") || g.contains("rtx 50")))
                    .map(|g| title_case_gpu(&g))
            },
        },
        Rule {
            tweak: "hags",
            trigger: Enable,
            severity: Info,
            message: "tweaks.conflict.hagsObs",
            detect: |s| {
                when(
                    s.program(&["obs studio", "streamlabs", "xsplit"])
                        || s.process(&["obs64.exe", "streamlabs obs.exe"]),
                    "OBS / Streamlabs",
                )
            },
        },
        // ------------------------------------------------ Redefinir rede
        Rule {
            tweak: "network-reset",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.networkResetVpn",
            detect: |s| {
                let found: Vec<&str> = VPNS
                    .iter()
                    .filter(|(_, needles)| s.program(needles))
                    .map(|(label, _)| *label)
                    .collect();
                (!found.is_empty()).then(|| found.join(", "))
            },
        },
        Rule {
            tweak: "network-reset",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.networkResetStaticIp",
            detect: |s| when_t(s.static_ip, "tweaks.conflict.program.staticIp"),
        },
        // ------------------------------------------------ OneDrive
        Rule {
            tweak: "remove-onedrive",
            trigger: Enable,
            severity: Warning,
            message: "tweaks.conflict.oneDriveFiles",
            detect: |s| when_t(s.onedrive_has_files, "tweaks.conflict.program.oneDriveFolder"),
        },
    ]
}

/// "nvidia geforce rtx 4070" -> "NVIDIA GeForce RTX 4070" (só para exibição).
fn title_case_gpu(g: &str) -> String {
    g.split_whitespace()
        .map(|w| match w {
            "geforce" => "GeForce".to_string(),
            "laptop" => "Laptop".to_string(),
            "gpu" => "GPU".to_string(),
            _ => w.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Conflitos do tweak neste PC.
pub fn for_tweak(id: &str, snap: &Snapshot) -> Vec<TweakConflict> {
    rules()
        .into_iter()
        .filter(|r| r.tweak == id)
        .filter_map(|r| {
            (r.detect)(snap).map(|program| TweakConflict {
                program,
                message: t!(r.message).into_owned(),
                trigger: r.trigger,
                severity: r.severity,
            })
        })
        .collect()
}

/// Ids de tweak que têm regras (para testes de consistência).
#[cfg(test)]
pub fn rule_tweak_ids() -> Vec<&'static str> {
    rules().iter().map(|r| r.tweak).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Snapshot {
        // Sem nada instalado, mas com "antivírus" para não disparar a regra do Defender.
        Snapshot {
            programs: vec!["bitdefender total security".into()],
            ..Default::default()
        }
    }

    #[test]
    fn nothing_detected_means_no_conflicts() {
        let s = empty();
        for id in rule_tweak_ids() {
            assert!(for_tweak(id, &s).is_empty(), "{id} emitiu conflito sem detecção");
        }
    }

    #[test]
    fn store_apps_background() {
        let s = Snapshot {
            appx: vec![
                "5319275a.whatsappdesktop_2.2412.1.0_x64__cv1g1gvanyjgm".into(),
                "microsoft.yourphone_1.24.0.0_x64__8wekyb3d8bbwe".into(),
            ],
            ..empty()
        };
        let c = for_tweak("background-apps", &s);
        let names: Vec<_> = c.iter().map(|c| c.program.as_str()).collect();
        assert_eq!(names, ["WhatsApp", &*t!("tweaks.conflict.program.phoneLink")]);
        assert_eq!(
            t!("tweaks.conflict.program.phoneLink", locale = "pt-BR"),
            "Vincular ao Celular (Phone Link)"
        );
        assert!(
            c.iter()
                .all(|c| c.trigger == ConflictTrigger::Enable && c.severity == ConflictSeverity::Warning)
        );
    }

    #[test]
    fn anticheats_and_defender() {
        let s = Snapshot {
            services: vec!["vgk".into()],
            anticheat: crate::anticheat::AntiCheatStatus {
                faceit: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let c = for_tweak("core-isolation", &s);
        assert_eq!(c.len(), 2);
        assert!(c.iter().any(|c| c.program == "Riot Vanguard"));
        assert!(c.iter().any(|c| c.program == "FACEIT"));
        // O aviso da FACEIT segue só o critério da trava (`anticheat.faceit`), não a lista de programas solta.
        let only_name = Snapshot {
            programs: vec!["faceit".into()],
            ..empty()
        };
        assert!(for_tweak("core-isolation", &only_name).is_empty());
        // Vanguard sozinho não trava o tweak, então o aviso (ao ativar) tem que aparecer.
        let v = for_tweak(
            "core-isolation",
            &Snapshot {
                services: vec!["vgc".into()],
                ..empty()
            },
        );
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].program, "Riot Vanguard");
        assert_eq!(
            (v[0].trigger, v[0].severity),
            (ConflictTrigger::Enable, ConflictSeverity::Warning)
        );
        assert_eq!(v[0].message, t!("tweaks.conflict.vanguard"));
        assert!(t!("tweaks.conflict.vanguard", locale = "pt-BR").contains("pode exigir"));
        // Sem antivírus de terceiros -> aviso no Defender.
        assert_eq!(for_tweak("defender-realtime", &s).len(), 1);
        assert!(for_tweak("defender-realtime", &empty()).is_empty());
    }

    #[test]
    fn watched_services_keep_the_same_coverage() {
        // Mesma cobertura de antes da unificação (lista que ficava aqui).
        let watched: Vec<&str> = watched_services().collect();
        assert_eq!(watched, ["vgk", "vgc", "GCSecure", "gcac"]);
        // Cada serviço vigiado dispara o aviso certo no Isolamento do Núcleo.
        for (svc, program) in [
            ("vgk", "Riot Vanguard"),
            ("vgc", "Riot Vanguard"),
            ("GCSecure", "Gamers Club Anti-Cheat"),
            ("gcac", "Gamers Club Anti-Cheat"),
        ] {
            let c = for_tweak(
                "core-isolation",
                &Snapshot {
                    services: vec![svc.into()],
                    ..empty()
                },
            );
            assert_eq!(c.len(), 1, "{svc}");
            assert_eq!(c[0].program, program, "{svc}");
        }
    }

    #[test]
    fn hags_rules() {
        let s = Snapshot {
            gpus: vec!["nvidia geforce rtx 4070 super".into()],
            ..empty()
        };
        let c = for_tweak("hags", &s);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].trigger, ConflictTrigger::Disable);
        assert_eq!(c[0].program, "NVIDIA GeForce RTX 4070 SUPER");

        let s = Snapshot {
            gpus: vec!["nvidia geforce rtx 3080".into()],
            processes: vec!["obs64.exe".into()],
            ..empty()
        };
        let c = for_tweak("hags", &s);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].trigger, ConflictTrigger::Enable);
        assert_eq!(c[0].severity, ConflictSeverity::Info);
    }

    #[test]
    fn network_reset_lists_vpns() {
        let s = Snapshot {
            programs: vec!["radmin vpn 1.4".into(), "tailscale".into(), "bitdefender".into()],
            static_ip: true,
            ..Default::default()
        };
        let c = for_tweak("network-reset", &s);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].program, "Radmin VPN, Tailscale");
        assert_eq!(c[1].program, t!("tweaks.conflict.program.staticIp"));
    }

    #[test]
    fn battery_rules() {
        let s = Snapshot {
            has_battery: true,
            ..empty()
        };
        assert_eq!(for_tweak("ultimate-power", &s).len(), 1);
        assert_eq!(for_tweak("hibernation", &s).len(), 1);
        assert_eq!(for_tweak("fast-startup", &s)[0].severity, ConflictSeverity::Info);
        assert!(for_tweak("ultimate-power", &empty()).is_empty());
    }

    #[test]
    fn dual_boot_rules() {
        use crate::dualboot::{DualBootInfo, OsKind, OtherSystem};
        let linux = DualBootInfo {
            scanned: true,
            detected: true,
            utc_clock: true,
            systems: vec![OtherSystem {
                kind: OsKind::Linux,
                name: "Ubuntu".into(),
                locations: vec![],
            }],
            ..Default::default()
        };
        let s = Snapshot {
            dualboot: Some(linux),
            ..empty()
        };
        assert!(
            for_tweak("utc-time", &s)
                .iter()
                .all(|c| c.trigger == ConflictTrigger::Disable)
        );
        assert_eq!(for_tweak("utc-time", &s)[0].program, "Ubuntu");
        assert_eq!(for_tweak("fast-startup", &s)[0].trigger, ConflictTrigger::Disable);
        assert_eq!(for_tweak("hibernation", &s)[0].severity, ConflictSeverity::Info);

        // Varredura feita, só Windows: avisa ao ligar o UTC; nada sobre Inicialização Rápida.
        let none = Snapshot {
            dualboot: Some(DualBootInfo {
                scanned: true,
                ..Default::default()
            }),
            ..empty()
        };
        let c = for_tweak("utc-time", &none);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].trigger, ConflictTrigger::Enable);
        assert!(for_tweak("fast-startup", &none).is_empty());
    }

    #[test]
    fn serializes_camel_case() {
        let c = TweakConflict {
            program: "X".into(),
            message: "Y".into(),
            trigger: ConflictTrigger::Disable,
            severity: ConflictSeverity::Warning,
        };
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(
            j,
            r#"{"program":"X","message":"Y","trigger":"disable","severity":"warning"}"#
        );
    }
}
