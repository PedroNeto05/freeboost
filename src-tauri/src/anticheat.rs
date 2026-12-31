//! Anti-cheats ligados à Integridade de Memória (HVCI): o FACEIT AC exige ela ligada; o Riot Vanguard
//! pode exigir em alguns PCs.
//!
//! Somente leitura: verifica se as chaves de serviço existem, lê as entradas de programas instalados,
//! a existência de executáveis conhecidos, os nomes dos processos abertos (snapshot do Toolhelp) e o
//! estado do HVCI. Nunca abre handle em processo nem mexe nesses serviços/drivers.

use std::path::Path;

use rust_i18n::t;
use serde::Serialize;
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};

use crate::error::{AppError, AppResult};
use crate::util::registry::{Hive, RegData, SERVICES, read_value};

// Fonte ÚNICA dos nomes de serviço/driver que o app consulta para detectar anti-cheats (trava do HVCI
// aqui e avisos em `tweaks/conflicts.rs`). Todos também ficam protegidos em `safety::ANTICHEAT_SERVICES`.

/// Driver e serviço do FACEIT AC (`FACEIT_AC.sys` / `faceitservice.exe`).
pub const FACEIT_SERVICES: &[&str] = &["FACEIT", "FACEITService"];
/// Driver e serviço do Riot Vanguard (`vgk.sys` / `vgc.exe`).
pub const VANGUARD_SERVICES: &[&str] = &["vgk", "vgc"];
/// Anti-cheat da Gamers Club.
pub const GAMERSCLUB_SERVICES: &[&str] = &["GCSecure", "gcac"];
/// Evento emitido para o frontend quando um comando é recusado por FACEIT ou Gamers Club abertos.
pub const BLOCKED_EVENT: &str = "anticheat-blocked";
/// Processos em execução do Riot Vanguard (somente aviso; nunca bloqueia).
const VANGUARD_PROCESSES: &[&str] = &["vgc.exe", "vgtray.exe"];
/// Trecho do `DisplayName` (minúsculas) nas chaves Uninstall: o cliente aparece como "FACEIT" (HKCU) e o
/// anti-cheat como "FACEIT Anti-Cheat" (HKLM).
const FACEIT_PROGRAM: &str = "faceit";
/// Processos do cliente (`FACEIT.exe`, `FACEIT-launcher.exe`) e do AC (`faceitclient.exe`, `faceitservice.exe`).
const FACEIT_PROCESSES: &[&str] = &[
    "faceit.exe",
    "faceit-launcher.exe",
    "faceitclient.exe",
    "faceitservice.exe",
];
/// Executáveis do cliente, relativos a `%LOCALAPPDATA%`.
const FACEIT_CLIENT_FILES: &[&str] = &[r"FACEIT\FACEIT-launcher.exe"];
/// Executáveis do anti-cheat, relativos a `%ProgramFiles%`.
const FACEIT_AC_FILES: &[&str] = &[r"FACEIT AC\faceitservice.exe", r"FACEIT AC\faceitclient.exe"];

/// O que foi lido do PC sobre a FACEIT (texto em minúsculas).
#[derive(Debug, Clone, Copy, Default)]
pub struct FaceitFacts<'a> {
    /// Existe a chave de serviço `FACEIT` ou `FACEITService`.
    pub ac_service: bool,
    /// `DisplayName` dos programas instalados.
    pub programs: &'a [String],
    /// Nomes dos executáveis em execução.
    pub processes: &'a [String],
    /// Algum executável conhecido do cliente ou do AC existe no disco.
    pub files: bool,
}

/// Critério ÚNICO de "joga FACEIT" (trava do HVCI e aviso de conflito): cliente da FACEIT ou FACEIT AC
/// instalado (serviço, entrada de programa instalado ou executável no disco) ou aberto agora.
pub fn faceit_detected(f: &FaceitFacts) -> bool {
    f.ac_service
        || f.files
        || f.programs.iter().any(|p| p.contains(FACEIT_PROGRAM))
        || f.processes.iter().any(|p| FACEIT_PROCESSES.contains(&p.as_str()))
}

/// Algum executável conhecido da FACEIT existe (`%LOCALAPPDATA%` / `%ProgramFiles%`).
fn faceit_files_exist() -> bool {
    let under = |var: &str, rels: &[&str]| -> bool {
        std::env::var_os(var).is_some_and(|base| rels.iter().any(|r| Path::new(&base).join(r).is_file()))
    };
    under("LOCALAPPDATA", FACEIT_CLIENT_FILES) || under("ProgramFiles", FACEIT_AC_FILES)
}

pub(crate) const HVCI_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AntiCheatStatus {
    /// Joga FACEIT: cliente da FACEIT ou FACEIT AC instalado ou aberto (`faceit_detected`).
    pub faceit: bool,
    /// Riot Vanguard instalado (driver `vgk` ou serviço `vgc`).
    pub vanguard: bool,
    /// Integridade de Memória rodando agora. `None` = não deu para ler.
    pub hvci_running: Option<bool>,
    /// Integridade de Memória ligada no registro (`Enabled=1`); vale a partir do próximo boot.
    pub hvci_enabled: bool,
}

impl AntiCheatStatus {
    /// Monta o status a partir dos fatos lidos (puro, para testes). `faceit` recebe os fatos sem o serviço,
    /// que vem de `service_exists`.
    fn from_parts(
        service_exists: impl Fn(&str) -> bool,
        faceit: FaceitFacts,
        hvci_running: Option<bool>,
        hvci_enabled: bool,
    ) -> Self {
        let faceit = FaceitFacts {
            ac_service: faceit.ac_service || FACEIT_SERVICES.iter().any(|s| service_exists(s)),
            ..faceit
        };
        Self {
            faceit: faceit_detected(&faceit),
            vanguard: VANGUARD_SERVICES.iter().any(|s| service_exists(s)),
            hvci_running,
            hvci_enabled,
        }
    }

    /// Motivo para travar o tweak "Desativar Isolamento do Núcleo" (`None` = liberado).
    /// Trava se o cliente da FACEIT ou o FACEIT AC estiver no PC: o AC recusa iniciar com o HVCI desligado
    /// (decisão do dono: quem tem o cliente da FACEIT joga FACEIT). O Riot Vanguard só *pode* exigir
    /// em alguns PCs, então não trava; o aviso dele vem pelos conflitos (`conflicts.rs`).
    pub fn core_isolation_lock(&self) -> Option<String> {
        self.faceit.then(|| t!("safety.hvciLock").into_owned())
    }
}

/// Lê tudo (registro, arquivos, processos e uma consulta ao kernel). Barato: pode rodar a cada `list_tweaks`.
pub fn detect() -> AntiCheatStatus {
    detect_with(
        &crate::util::registry::installed_program_names(),
        &crate::util::processes::names_lowercase(),
    )
}

/// Como `detect`, reaproveitando programas instalados e processos já lidos (minúsculas).
pub fn detect_with(programs: &[String], processes: &[String]) -> AntiCheatStatus {
    let services = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(SERVICES, KEY_READ)
        .ok();
    let exists = |name: &str| {
        services
            .as_ref()
            .is_some_and(|k| k.open_subkey_with_flags(name, KEY_READ).is_ok())
    };
    let faceit = FaceitFacts {
        ac_service: false,
        programs,
        processes,
        files: faceit_files_exist(),
    };
    AntiCheatStatus::from_parts(exists, faceit, hvci_running(), hvci_enabled())
}

pub(crate) fn diagnostic_process_active(processes: &[String]) -> bool {
    processes.iter().any(|name| {
        FACEIT_PROCESSES.iter().any(|known| name.eq_ignore_ascii_case(known))
            || matches!(
                crate::safety::diagnostic_process_block(name),
                Some(crate::safety::ProcessBlock::AntiCheat)
            )
    })
}

fn diagnostic_service_active(name: &str) -> bool {
    // safety also protects Steam services. Steam alone is not an anti-cheat.
    let steam = name.trim().to_ascii_lowercase().starts_with("steam");
    FACEIT_SERVICES
        .iter()
        .chain(VANGUARD_SERVICES)
        .chain(GAMERSCLUB_SERVICES)
        .any(|known| name.eq_ignore_ascii_case(known))
        || (!steam && crate::safety::is_anticheat_service(name))
}

#[cfg(test)]
thread_local! {
    pub(crate) static DIAGNOSTIC_SERVICE_QUERY_FORBIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Queries the SCM's active services and kernel drivers, including ones with no user-mode process.
/// A partial or denied enumeration is unknown, so the diagnostic cannot start a kernel trace.
pub(crate) fn diagnostic_services_active() -> Option<bool> {
    use windows::Win32::Foundation::ERROR_MORE_DATA;
    use windows::Win32::System::Services::{
        CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO,
        SC_HANDLE, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_DRIVER, SERVICE_WIN32,
    };
    use windows::core::PCWSTR;

    #[cfg(test)]
    DIAGNOSTIC_SERVICE_QUERY_FORBIDDEN.with(|forbidden| assert!(!forbidden.get()));

    struct Manager(SC_HANDLE);
    impl Drop for Manager {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by OpenSCManagerW.
            let _ = unsafe { CloseServiceHandle(self.0) };
        }
    }

    // SAFETY: null names select the local active SCM database, with enumeration rights only.
    let manager =
        Manager(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }.ok()?);
    let mut storage = vec![0_u64; 8 * 1024]; // Aligned for ENUM_SERVICE_STATUS_PROCESSW.
    // SAFETY: storage is exclusive and the byte view spans its initialized allocation.
    let buffer = unsafe { std::slice::from_raw_parts_mut(storage.as_mut_ptr().cast(), storage.len() * 8) };
    let mut resume = 0;
    loop {
        let previous = resume;
        let (mut needed, mut count) = (0, 0);
        // SAFETY: all outputs refer to live allocations. SERVICE_ACTIVE includes pending and paused services.
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_DRIVER | SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(buffer),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        if result.as_ref().is_err_and(|e| e.code() != ERROR_MORE_DATA.to_hresult()) {
            return None;
        }
        let count = count as usize;
        if count > buffer.len() / std::mem::size_of::<ENUM_SERVICE_STATUS_PROCESSW>() {
            return None;
        }
        // SAFETY: SCM returns count initialized, aligned records followed by the referenced name strings.
        let entries =
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count) };
        for entry in entries {
            if entry.lpServiceName.is_null() {
                return None;
            }
            let name = unsafe { entry.lpServiceName.to_string() }.ok()?;
            if diagnostic_service_active(&name) {
                return Some(true);
            }
        }
        if result.is_ok() {
            return Some(false);
        }
        if resume == 0 || resume == previous {
            return None;
        }
    }
}

/// HVCI em execução agora, pelo mesmo dado que o `Win32_DeviceGuard` usa
/// (`SystemCodeIntegrityInformation`, bit `CODEINTEGRITY_OPTION_HVCI_KMCI_ENABLED`).
pub fn hvci_running() -> Option<bool> {
    use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemCodeIntegrityInformation};

    #[repr(C)]
    struct CodeIntegrityInfo {
        length: u32,
        options: u32,
    }
    const HVCI_KMCI_ENABLED: u32 = 0x400;

    let mut info = CodeIntegrityInfo {
        length: std::mem::size_of::<CodeIntegrityInfo>() as u32,
        options: 0,
    };
    let mut returned = 0u32;
    let status = unsafe {
        NtQuerySystemInformation(
            SystemCodeIntegrityInformation,
            (&mut info as *mut CodeIntegrityInfo).cast(),
            info.length,
            &mut returned,
        )
    };
    status.is_ok().then_some(info.options & HVCI_KMCI_ENABLED != 0)
}

/// `Enabled=1` na chave do HVCI (o que a tela Isolamento do núcleo grava).
pub fn hvci_enabled() -> bool {
    matches!(read_value(Hive::Hklm, HVCI_KEY, "Enabled"), Ok(Some(RegData::Dword(1))))
}

/// Estado do bloqueio na abertura e nos comandos que alteram o PC (somente nomes de processos, sem abrir handles).
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AntiCheatGate {
    pub faceit: bool,
    pub gamers_club: bool,
    pub vanguard: bool,
}

impl AntiCheatGate {
    pub fn blocked(&self) -> bool {
        self.faceit || self.gamers_club
    }

    pub fn blocked_error(&self) -> AppError {
        let key = match (self.faceit, self.gamers_club) {
            (true, false) => "safety.gate.blockedFaceit",
            (false, true) => "safety.gate.blockedGamersClub",
            _ => "safety.gate.blockedBoth",
        };
        AppError::Msg(t!(key).into_owned())
    }
}

/// Monta o estado do bloqueio a partir de um snapshot `(PID, nome)` (puro, para testes).
/// Uma lista vazia (snapshot indisponível) não bloqueia aqui.
pub fn gate_from_snapshot(snap: &[(u32, String)]) -> AntiCheatGate {
    let third = crate::cs2bench::procs::third_party(snap);
    let vanguard = snap
        .iter()
        .any(|(_, name)| VANGUARD_PROCESSES.iter().any(|p| name.eq_ignore_ascii_case(p)));
    AntiCheatGate {
        faceit: third.faceit,
        gamers_club: third.gamers_club,
        vanguard,
    }
}

/// Lê os processos em execução (snapshot do Toolhelp, sem abrir handles) e monta o estado do bloqueio.
pub fn gate() -> AntiCheatGate {
    gate_from_snapshot(&crate::cs2bench::procs::snapshot())
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

/// Verifica se FACEIT, Gamers Club ou Riot Vanguard estão em execução (somente nomes de processos).
/// Na primeira resposta liberada, dispara uma única vez as tarefas de manutenção da abertura.
#[tauri::command]
pub async fn anticheat_gate(app: tauri::AppHandle) -> AppResult<AntiCheatGate> {
    let current = tauri::async_runtime::spawn_blocking(gate)
        .await
        .map_err(|e| AppError::Msg(t!("safety.anticheatCheckFailed", error = e).into_owned()))?;
    if !current.blocked() {
        crate::run_startup_work_once(&app);
    }
    Ok(current)
}

/// FACEIT (cliente ou AC) / Vanguard instalados e estado da Integridade de Memória (somente leitura).
#[tauri::command]
pub async fn anticheat_status() -> AppResult<AntiCheatStatus> {
    tauri::async_runtime::spawn_blocking(detect)
        .await
        .map_err(|e| AppError::Msg(t!("safety.anticheatCheckFailed", error = e).into_owned()))
}

/// Abre Segurança do Windows > Isolamento do núcleo. Religar o HVCI fica com a tela da Microsoft,
/// que verifica drivers incompatíveis antes (o FreeBoost não grava o registro para isso).
#[tauri::command]
pub async fn open_core_isolation_settings() -> AppResult<()> {
    crate::util::blocking(open_core_isolation).await
}

/// Abre a tela Isolamento do núcleo (também usada ao desligar o tweak "Desativar Isolamento do Núcleo").
pub fn open_core_isolation() -> AppResult<()> {
    crate::system::shell_execute("open", "windowsdefender://coreisolation")
        .map_err(|e| e.into_app(|code| t!("safety.openCoreIsolationFailed", code = code).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(services: &[&str]) -> AntiCheatStatus {
        status_with(services, FaceitFacts::default())
    }

    fn status_with(services: &[&str], faceit: FaceitFacts) -> AntiCheatStatus {
        AntiCheatStatus::from_parts(
            |n| services.iter().any(|s| s.eq_ignore_ascii_case(n)),
            faceit,
            Some(true),
            true,
        )
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn faceit_client_counts_as_faceit() {
        let none = FaceitFacts::default();
        assert!(!faceit_detected(&none));
        // Programa instalado: cliente ("FACEIT", HKCU) ou AC ("FACEIT Anti-Cheat", HKLM).
        for name in ["faceit", "faceit anti-cheat"] {
            let p = strings(&[name]);
            assert!(faceit_detected(&FaceitFacts { programs: &p, ..none }), "{name}");
        }
        let other = strings(&["steam", "gamers club", "riot vanguard", "discord"]);
        assert!(!faceit_detected(&FaceitFacts {
            programs: &other,
            ..none
        }));
        // Processos abertos do cliente ou do AC (nome exato).
        for exe in [
            "faceit.exe",
            "faceit-launcher.exe",
            "faceitclient.exe",
            "faceitservice.exe",
        ] {
            let p = strings(&[exe]);
            assert!(faceit_detected(&FaceitFacts { processes: &p, ..none }), "{exe}");
        }
        let procs = strings(&["steam.exe", "cs2.exe", "notfaceit.exe.bak"]);
        assert!(!faceit_detected(&FaceitFacts {
            processes: &procs,
            ..none
        }));
        // Executável no disco ou serviço do AC.
        assert!(faceit_detected(&FaceitFacts { files: true, ..none }));
        assert!(faceit_detected(&FaceitFacts {
            ac_service: true,
            ..none
        }));
    }

    #[test]
    fn client_alone_locks_core_isolation() {
        let p = strings(&["faceit"]);
        let s = status_with(
            &[],
            FaceitFacts {
                programs: &p,
                ..Default::default()
            },
        );
        assert!(s.faceit && !s.vanguard);
        let msg = s.core_isolation_lock().expect("o cliente da FACEIT trava");
        assert!(
            msg.contains("FACEIT client") && msg.contains("FACEIT AC requires"),
            "{msg}"
        );
        let pt = t!("safety.hvciLock", locale = "pt-BR");
        assert!(
            pt.contains("cliente da FACEIT") && pt.contains("FACEIT AC exige"),
            "{pt}"
        );
        let s = status_with(
            &[],
            FaceitFacts {
                files: true,
                ..Default::default()
            },
        );
        assert!(s.core_isolation_lock().is_some());
    }

    #[test]
    fn detects_by_service_name() {
        let none = AntiCheatStatus {
            hvci_running: Some(true),
            hvci_enabled: true,
            ..Default::default()
        };
        assert_eq!(status(&[]), none);
        assert_eq!(
            status(&["GCSecure", "Steam Client Service"]),
            none,
            "GC não trava o HVCI"
        );
        let f = status(&["FACEIT"]);
        assert!(f.faceit && !f.vanguard);
        assert!(status(&["FACEITService"]).faceit);
        let v = status(&["vgc"]);
        assert!(v.vanguard && !v.faceit);
        assert!(status(&["vgk"]).vanguard);
    }

    #[test]
    fn diagnostics_distinguishes_active_anticheat_drivers_from_steam() {
        for service in [
            "FACEIT_AC",
            "vgk",
            "gcac",
            "EasyAntiCheat_EOS",
            "BEDaisy",
            "ESEADriver2",
        ] {
            assert!(diagnostic_service_active(service), "{service}");
        }
        for service in ["Steam Client Service", "steam", "Winmgmt"] {
            assert!(!diagnostic_service_active(service), "{service}");
        }
    }

    #[test]
    fn lock_message_names_the_anticheat() {
        assert_eq!(status(&[]).core_isolation_lock(), None);
        assert!(
            status(&["FACEIT"])
                .core_isolation_lock()
                .unwrap()
                .contains("FACEIT AC requires")
        );
        // Vanguard sozinho não trava (só avisa, pelos conflitos).
        assert_eq!(status(&["vgk"]).core_isolation_lock(), None);
        assert_eq!(status(&["vgc"]).core_isolation_lock(), None);
        assert!(
            status(&["FACEIT", "vgk"])
                .core_isolation_lock()
                .unwrap()
                .contains("FACEIT AC requires")
        );
    }

    #[test]
    fn detected_services_are_all_protected() {
        for s in FACEIT_SERVICES
            .iter()
            .chain(VANGUARD_SERVICES)
            .chain(GAMERSCLUB_SERVICES)
        {
            assert!(crate::safety::is_anticheat_service(s), "{s}");
            assert!(
                crate::safety::ANTICHEAT_SERVICES
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(s)),
                "{s} fora de safety::ANTICHEAT_SERVICES"
            );
        }
    }

    #[test]
    fn serializes_camel_case() {
        let j = serde_json::to_string(&status(&["vgk"])).unwrap();
        assert_eq!(
            j,
            r#"{"faceit":false,"vanguard":true,"hvciRunning":true,"hvciEnabled":true}"#
        );
    }

    #[test]
    fn gate_from_snapshot_detects_faceit_gc_and_vanguard() {
        let snap = |names: &[&str]| -> Vec<(u32, String)> {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (i as u32 + 1, (*n).to_string()))
                .collect()
        };

        // Lista vazia (snapshot indisponível) não bloqueia.
        let empty = gate_from_snapshot(&[]);
        assert_eq!(empty, AntiCheatGate::default());
        assert!(!empty.blocked());

        // Só Steam / CS2 / sistema.
        let steam_only = gate_from_snapshot(&snap(&["explorer.exe", "steam.exe", "cs2.exe"]));
        assert_eq!(steam_only, AntiCheatGate::default());
        assert!(!steam_only.blocked());

        // Cliente da FACEIT e processo de serviço do AC (maiúsculas e minúsculas).
        for exe in [
            "FACEIT.exe",
            "faceit.exe",
            "FACEIT-launcher.exe",
            "faceitclient.exe",
            "FACEITService.EXE",
        ] {
            let g = gate_from_snapshot(&snap(&["steam.exe", exe]));
            assert!(g.faceit && !g.gamers_club && !g.vanguard && g.blocked(), "{exe}");
        }

        // Gamers Club (client e anti-cheat, maiúsculas e minúsculas).
        for exe in ["GamersClub.exe", "gcac.exe", "GCAC.EXE", "GCSecure.exe"] {
            let g = gate_from_snapshot(&snap(&[exe]));
            assert!(!g.faceit && g.gamers_club && !g.vanguard && g.blocked(), "{exe}");
        }

        // Só Riot Vanguard (nunca bloqueia).
        for exe in ["vgc.exe", "vgtray.exe", "VGC.EXE", "VgTray.exe"] {
            let g = gate_from_snapshot(&snap(&["steam.exe", exe]));
            assert!(!g.faceit && !g.gamers_club && g.vanguard && !g.blocked(), "{exe}");
        }

        // Todos juntos.
        let both = gate_from_snapshot(&snap(&["FACEIT.EXE", "gcac.exe", "vgtray.exe"]));
        assert!(both.faceit && both.gamers_club && both.vanguard && both.blocked());
    }

    #[test]
    fn gate_serializes_camel_case_and_translates_error() {
        let g = AntiCheatGate {
            faceit: false,
            gamers_club: true,
            vanguard: true,
        };
        assert_eq!(
            serde_json::to_string(&g).unwrap(),
            r#"{"faceit":false,"gamersClub":true,"vanguard":true}"#
        );
        assert!(g.blocked_error().to_string().contains("Gamers Club"));
        let f = AntiCheatGate {
            faceit: true,
            ..Default::default()
        };
        assert!(f.blocked_error().to_string().contains("FACEIT"));
        let both = AntiCheatGate {
            faceit: true,
            gamers_club: true,
            vanguard: false,
        };
        let msg = both.blocked_error().to_string();
        assert!(msg.contains("FACEIT") && msg.contains("Gamers Club"), "{msg}");
        for key in [
            "safety.gate.blockedFaceit",
            "safety.gate.blockedGamersClub",
            "safety.gate.blockedBoth",
        ] {
            for locale in crate::i18n::SUPPORTED_LOCALES {
                assert!(
                    crate::_rust_i18n_try_translate(locale, key).is_some(),
                    "falta {key} em {locale}"
                );
            }
        }
    }

    /// Lê o estado real nesta máquina (somente leitura). `cargo test anticheat -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_detect() {
        println!("{:#?}", detect());
    }
}
