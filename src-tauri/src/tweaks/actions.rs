//! Ações (botão "Executar"): podem ser repetidas sempre que o usuário quiser.

use std::path::PathBuf;
use std::process::Command;

use rust_i18n::t;

use crate::error::{AppError, AppResult};
use crate::progress::Reporter;
use crate::repair::tool_output::{Line, percent, stream};
use crate::util::{ActionResult, hidden_command, require_admin, run_cmd};

use super::catalog::Action;

pub fn run(a: Action, progress: &mut Reporter) -> AppResult<ActionResult> {
    match a {
        Action::FlushDns => {
            run_cmd("ipconfig.exe", &["/flushdns"])?;
            Ok(ActionResult::ok(t!("tweaks.action.dnsFlushed")))
        }
        Action::PurgeStandby => purge_standby(),
        Action::DiskCleanup => {
            Command::new("cleanmgr.exe").spawn()?;
            Ok(ActionResult::ok(t!("tweaks.action.diskCleanupOpened")))
        }
        Action::SsdTrim => ssd_trim(progress),
        Action::RepairSystem => crate::repair::run_system_repair(progress),
        Action::NetworkReset => network_reset(progress),
        Action::RemoveOneDrive => remove_onedrive(),
        Action::SyncTime => sync_time(progress),
    }
}

// ---------------------------------------------------------------------------
// Relógio (W32Time)
// ---------------------------------------------------------------------------

const TIME_SERVICE: &str = "W32Time";

/// Garante o serviço Horário do Windows rodando e força a ressincronização.
/// `Err` só para falhas de pré-condição; falha do w32tm vem como texto.
fn resync(progress: &mut Reporter) -> AppResult<Result<(), String>> {
    // W32Time é dependência protegida contra parar/desativar; iniciar e ressincronizar é seguro.
    crate::safety::ensure_service_start_allowed(TIME_SERVICE)?;
    progress.stage(1, 2, "timeService");
    // "net start" falha se já estiver rodando: tanto faz, o que importa é o resync.
    let _ = hidden_command("net.exe").args(["start", TIME_SERVICE]).output();
    progress.stage(2, 2, "timeSync");
    let out = hidden_command("w32tm.exe").args(["/resync", "/force"]).output()?;
    if out.status.success() {
        return Ok(Ok(()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let last = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| t!("tweaks.action.unknownError").into_owned());
    Ok(Err(last))
}

fn sync_time(progress: &mut Reporter) -> AppResult<ActionResult> {
    require_admin()?;
    Ok(match resync(progress)? {
        Ok(()) => ActionResult::ok(t!("tweaks.action.timeSynced")),
        Err(detail) => ActionResult::fail(t!("tweaks.action.timeSyncFailed", detail = detail)),
    })
}

/// Usado depois de ligar/desligar "Corrigir Hora no Dual Boot": melhor esforço, sem erro.
pub(super) fn resync_quiet() {
    let _ = resync(&mut Reporter::new("resync_quiet", None));
}

// ---------------------------------------------------------------------------
// Liberar memória em espera (mesmo método do ISLC: NtSetSystemInformation)
// ---------------------------------------------------------------------------

windows::core::link!("ntdll.dll" "system" fn NtSetSystemInformation(class: i32, info: *const core::ffi::c_void, len: u32) -> i32);

const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
const MEMORY_PURGE_STANDBY_LIST: i32 = 4;

/// Habilita um privilégio no token do processo atual.
fn enable_privilege(name: windows::core::PCWSTR) -> AppResult<()> {
    use windows::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::Owned;

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)
            .map_err(|e| AppError::Msg(t!("tweaks.action.tokenFailed", error = e).into_owned()))?;
        let token = Owned::new(token);
        let mut luid = LUID::default();
        let res = LookupPrivilegeValueW(None, name, &mut luid).and_then(|_| {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            AdjustTokenPrivileges(*token, false, Some(&tp), 0, None, None)
        });
        let not_all = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        res.map_err(|e| AppError::Msg(t!("tweaks.action.privilegeFailed", error = e).into_owned()))?;
        if not_all {
            return Err(AppError::NeedsAdmin);
        }
    }
    Ok(())
}

pub(crate) fn purge_standby() -> AppResult<ActionResult> {
    require_admin()?;
    enable_privilege(windows::Win32::Security::SE_PROF_SINGLE_PROCESS_NAME)?;
    let command: i32 = MEMORY_PURGE_STANDBY_LIST;
    let status = unsafe {
        NtSetSystemInformation(
            SYSTEM_MEMORY_LIST_INFORMATION,
            &command as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    if status >= 0 {
        Ok(ActionResult::ok(t!("tweaks.action.standbyPurged")))
    } else {
        Err(AppError::Msg(
            t!(
                "tweaks.action.standbyRefused",
                status = format!("0x{:08X}", status as u32)
            )
            .into_owned(),
        ))
    }
}

// ---------------------------------------------------------------------------
// TRIM do SSD
// ---------------------------------------------------------------------------

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

fn ssd_trim(progress: &mut Reporter) -> AppResult<ActionResult> {
    require_admin()?;
    let drive = system_drive();
    let result = stream(hidden_command("defrag.exe").args([&drive, "/L"]), |line, overwrite| {
        // Ignore percentages in the final disk statistics, which include a label.
        // Some Windows versions print no unambiguous completion number for /L.
        let bare = line
            .trim()
            .chars()
            .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ',' | '%' | '％' | ' '));
        if bare && let Some(value) = percent(line) {
            progress.percent(value);
            return if overwrite { Line::Overwrite } else { Line::Keep };
        }
        Line::Keep
    });
    match result {
        Ok(output) if output.status.success() => Ok(ActionResult::ok(t!("tweaks.action.trimDone", drive = drive))),
        _ => Err(AppError::Msg(
            t!("tweaks.action.trimFailed", drive = drive).into_owned(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Redefinir rede
// ---------------------------------------------------------------------------

fn network_reset(progress: &mut Reporter) -> AppResult<ActionResult> {
    require_admin()?;
    progress.stage(1, 2, "winsock");
    run_cmd("netsh.exe", &["winsock", "reset"])?;
    progress.stage(2, 2, "tcpIp");
    // `int ip reset` costuma reportar "acesso negado" em algumas subchaves mesmo funcionando.
    let ip_ok = hidden_command("netsh.exe")
        .args(["int", "ip", "reset"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let msg = if ip_ok {
        t!("tweaks.action.networkReset")
    } else {
        t!("tweaks.action.networkResetPartial")
    };
    Ok(ActionResult::ok(msg))
}

// ---------------------------------------------------------------------------
// Remover OneDrive
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetupSource {
    User,
    ProgramFiles,
    Windows,
}

fn setup_allowed(source: SetupSource, elevated: bool) -> bool {
    match source {
        SetupSource::User => !elevated,
        SetupSource::ProgramFiles => elevated,
        SetupSource::Windows => true,
    }
}

fn onedrive_dirs() -> impl Iterator<Item = (SetupSource, PathBuf)> {
    use crate::cleanup::sources::known_folder;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86};

    [
        (SetupSource::User, FOLDERID_LocalAppData, r"Microsoft\OneDrive"),
        (SetupSource::ProgramFiles, FOLDERID_ProgramFiles, "Microsoft OneDrive"),
        (
            SetupSource::ProgramFiles,
            FOLDERID_ProgramFilesX86,
            "Microsoft OneDrive",
        ),
    ]
    .into_iter()
    .filter_map(|(source, id, sub)| Some((source, known_folder(&id)?.join(sub))))
}

pub(super) fn onedrive_installed() -> bool {
    onedrive_dirs().any(|(_, dir)| dir.join("OneDrive.exe").is_file())
}

fn onedrive_setups(elevated: bool) -> Vec<(String, bool)> {
    use crate::cleanup::sources::known_folder;
    use windows::Win32::UI::Shell::{FOLDERID_System, FOLDERID_SystemX86};

    let mut out = Vec::new();
    let dirs = onedrive_dirs().chain(
        [FOLDERID_System, FOLDERID_SystemX86]
            .into_iter()
            .filter_map(|id| Some((SetupSource::Windows, known_folder(&id)?))),
    );
    // Não seguir junções nem links em lugar da pasta, versão ou instalador.
    let real = |p: &std::path::Path| {
        p.symlink_metadata()
            .is_ok_and(|m| !crate::cleanup::fsutil::is_reparse(&m))
    };
    for (source, base) in dirs {
        if !setup_allowed(source, elevated) || !real(&base) {
            continue;
        }
        let mut add = |dir: PathBuf| {
            let p = dir.join("OneDriveSetup.exe");
            if real(&p)
                && p.is_file()
                && let Ok(path) = p.into_os_string().into_string()
            {
                out.push((path, source == SetupSource::ProgramFiles));
            }
        };
        if source == SetupSource::Windows {
            add(base);
        } else if let Ok(entries) = std::fs::read_dir(base) {
            for entry in entries.flatten() {
                if real(&entry.path()) {
                    add(entry.path());
                }
            }
        }
    }
    out
}

fn remove_onedrive() -> AppResult<ActionResult> {
    if !onedrive_installed() {
        return Ok(ActionResult::ok(t!("tweaks.action.oneDriveNotInstalled")));
    }
    let setups = crate::util::elevation().map(onedrive_setups).unwrap_or_default();
    if setups.is_empty() {
        return Err(AppError::Msg(t!("tweaks.action.oneDriveSetupMissing").into_owned()));
    }
    for (setup, _) in &setups {
        crate::safety::ensure_path_allowed(setup)?;
    }
    if let Some(system) = crate::cleanup::sources::known_folder(&windows::Win32::UI::Shell::FOLDERID_System) {
        let _ = hidden_command(&system.join("taskkill.exe").to_string_lossy())
            .args(["/f", "/im", "OneDrive.exe"])
            .output();
    }
    for (setup, all_users) in &setups {
        let mut cmd = hidden_command(setup);
        cmd.arg("/uninstall");
        if *all_users {
            cmd.arg("/allusers");
        }
        let _ = cmd.output();
        if !onedrive_installed() {
            return Ok(ActionResult::ok(t!("tweaks.action.oneDriveRemoved")));
        }
    }
    Err(AppError::Msg(t!("tweaks.action.oneDriveRemoveFailed").into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardening_onedrive_setup_sources() {
        use SetupSource::*;
        assert!(!setup_allowed(User, true));
        assert!(setup_allowed(User, false));
        assert!(setup_allowed(ProgramFiles, true));
        assert!(!setup_allowed(ProgramFiles, false));
        assert!(setup_allowed(Windows, true) && setup_allowed(Windows, false));
    }

    /// "Sincronizar relógio" e o pós-aplicação do "Corrigir Hora no Dual Boot" não podem ser barrados
    /// pela proteção do W32Time (que continua impedindo parar/desativar o serviço).
    #[test]
    fn time_service_can_be_started_but_not_changed() {
        assert!(crate::safety::ensure_service_start_allowed(TIME_SERVICE).is_ok());
        assert!(crate::safety::ensure_service_allowed(TIME_SERVICE).is_err());
    }
}
