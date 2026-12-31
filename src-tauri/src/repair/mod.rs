pub(crate) mod paths;
pub(crate) mod tool_output;

use std::io;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use windows::Win32::Foundation::{ERROR_SUCCESS_REBOOT_REQUIRED, STATUS_CONTROL_C_EXIT};
use windows::Win32::Storage::FileSystem::GetVolumePathNameW;
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW};
use windows::Win32::UI::WindowsAndMessaging::OemToCharBuffW;
use windows::core::{HSTRING, PCSTR};

use crate::error::{AppError, AppResult};
use crate::progress::{Reporter, Update};
use crate::safety::ensure_path_allowed;
use crate::system::shell_execute;
use crate::util::{ActionResult, hidden_command, require_admin};
use tool_output::{ToolOutput, percent, stream_transcript};

static MAINTENANCE: Mutex<Option<Instant>> = Mutex::new(None);

const DISM_HEALTH_SCRIPT: &str = r#"
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $env:PSModulePath = $PSHOME + '\Modules'
    $null = Microsoft.PowerShell.Core\Import-Module -Name $env:FREEBOOST_DISM_MANIFEST
    $image = Dism\Repair-WindowsImage -Online -CheckHealth -NoRestart
    [Console]::WriteLine([string] $image.ImageHealthState)
"#;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairAction {
    SfcVerify,
    SfcRepair,
    DismScan,
    DismRepair,
    DiskScan,
}

impl RepairAction {
    fn executable(self) -> &'static str {
        match self {
            Self::SfcVerify | Self::SfcRepair => "sfc.exe",
            Self::DismScan | Self::DismRepair => "dism.exe",
            Self::DiskScan => "chkdsk.exe",
        }
    }

    fn switches(self) -> &'static [&'static str] {
        match self {
            Self::SfcVerify => &["/verifyonly"],
            Self::SfcRepair => &["/scannow"],
            Self::DismScan => &["/Online", "/NoRestart", "/Cleanup-Image", "/ScanHealth"],
            Self::DismRepair => &["/Online", "/NoRestart", "/Cleanup-Image", "/RestoreHealth"],
            Self::DiskScan => &["/scan"],
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairResult {
    exit_code: Option<i32>,
    output: String,
    restart_required: bool,
    image_health: Option<ImageHealth>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum ImageHealth {
    Healthy,
    Repairable,
    NonRepairable,
}

#[tauri::command]
pub async fn repair_run(action: RepairAction, progress: Channel<Update>) -> AppResult<RepairResult> {
    require_admin()?;
    tauri::async_runtime::spawn_blocking(move || run(action, &mut Reporter::new("repair_run", Some(progress))))
        .await
        .map_err(|error| AppError::Msg(t!("repair.taskFailed", error = error).into_owned()))?
}

#[tauri::command]
pub async fn repair_open_environment_settings() -> AppResult<()> {
    tauri::async_runtime::spawn_blocking(|| {
        let executable = system_tool_path(&system_directory()?, "SystemPropertiesAdvanced.exe")?;
        shell_execute("open", &executable)
            .map_err(|error| error.into_app(|code| t!("repair.openEnvironmentFailed", code = code).into_owned()))
    })
    .await
    .map_err(|error| AppError::Msg(t!("repair.taskFailed", error = error).into_owned()))?
}

fn try_maintenance_lock() -> AppResult<MutexGuard<'static, Option<Instant>>> {
    let operation = MAINTENANCE
        .try_lock()
        .map_err(|_| AppError::Msg(t!("repair.alreadyRunning").into_owned()))?;
    if operation.is_some_and(|until| until > Instant::now()) {
        return Err(AppError::Msg(t!("repair.restartScheduled").into_owned()));
    }
    Ok(operation)
}

pub(crate) fn schedule_restart(delay: Duration, schedule: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    let mut operation = try_maintenance_lock()?;
    schedule()?;
    *operation = Some(Instant::now() + delay);
    Ok(())
}

fn run(action: RepairAction, progress: &mut Reporter) -> AppResult<RepairResult> {
    // Keep the lock in the worker so dropped IPC requests cannot unlock an active command.
    let _operation = try_maintenance_lock()?;

    let system_dir = system_directory()?;
    let mut command = system_tool_command(&system_dir, action.executable())?;
    if matches!(action, RepairAction::DiskScan) {
        command.arg(windows_volume()?);
    }

    if matches!(action, RepairAction::DismScan) {
        progress.stage(1, 2, "dism");
    }
    let output = stream_repair(command.args(action.switches()), action, progress)
        .map_err(|error| launch_error(action.executable(), &error, || crate::anticheat::detect().vanguard))?;
    let mut result = result_from_output(output);
    if matches!(action, RepairAction::DismScan) && result.exit_code == Some(0) {
        progress.stage(2, 2, "dismHealth");
        result.image_health = dism_image_health(&system_dir);
    }
    Ok(result)
}

pub(crate) fn run_system_repair(progress: &mut Reporter) -> AppResult<ActionResult> {
    require_admin()?;
    let _operation = try_maintenance_lock()?;
    let system_dir = system_directory()?;
    system_repair_sequence(progress, |action, progress| {
        let executable = action.executable();
        // Same hidden way as the Repairs screen: in a console window, a live SFC run waited 45 s between
        // blocks and took more than 2 hours, against about 2 minutes here.
        stream_repair(
            system_tool_command(&system_dir, executable)?.args(action.switches()),
            action,
            progress,
        )
        .map(|output| output.status.code())
        .map_err(|error| {
            AppError::Msg(t!("common.errors.commandFailed", program = executable, detail = error).into_owned())
        })
    })
}

fn repair_reading(action: RepairAction, line: &str) -> Option<f32> {
    match action {
        RepairAction::DismScan | RepairAction::DismRepair => {
            let (_, bar) = line.split_once('[')?;
            percent(bar.split_once(']')?.0)
        }
        RepairAction::SfcVerify | RepairAction::SfcRepair => percent(line),
        // /scan resets its numbers by internal stage and can print two percentages
        // in one line. There is no stable denominator for the complete disk scan.
        RepairAction::DiskScan => None,
    }
}

fn stream_repair(command: &mut Command, action: RepairAction, progress: &mut Reporter) -> io::Result<ToolOutput> {
    stream_transcript(
        command,
        |line| {
            if let Some(value) = repair_reading(action, line) {
                progress.percent(value);
            }
        },
        |line| match action {
            RepairAction::DiskScan => percent(line).is_some(),
            _ => repair_reading(action, line).is_some(),
        },
    )
}

fn system_repair_sequence(
    progress: &mut Reporter,
    mut run_step: impl FnMut(RepairAction, &mut Reporter) -> AppResult<Option<i32>>,
) -> AppResult<ActionResult> {
    let mut restart_required = false;
    for (action, index, stage) in [
        (RepairAction::DismRepair, 1, "dism"),
        (RepairAction::SfcRepair, 2, "sfc"),
    ] {
        progress.stage(index, 2, stage);
        let program = action.executable();
        let failure = match run_step(action, progress) {
            Ok(Some(0)) => continue,
            Ok(Some(code)) if code == ERROR_SUCCESS_REBOOT_REQUIRED.0 as i32 => {
                restart_required = true;
                continue;
            }
            Ok(Some(code)) if code == STATUS_CONTROL_C_EXIT.0 => {
                t!("repair.systemInterrupted", program = program).into_owned()
            }
            Ok(Some(code)) => t!("repair.systemExitFailure", program = program, code = code).into_owned(),
            Ok(None) => t!("repair.systemNoExitCode", program = program).into_owned(),
            Err(error) => error.to_string(),
        };
        return Ok(ActionResult {
            restart_required,
            ..ActionResult::fail(failure)
        });
    }

    // SFC's exit code alone does not say whether it found or repaired any files.
    Ok(ActionResult {
        restart_required,
        ..ActionResult::ok(t!("repair.systemCompleted"))
    })
}

/// We are already elevated here, so "access denied" means that something on the PC refused to start the
/// tool. Riot Vanguard is reported to block chkdsk: say so instead of showing only the raw error.
fn launch_error(program: &str, error: &io::Error, vanguard: impl FnOnce() -> bool) -> AppError {
    let message = if error.kind() != io::ErrorKind::PermissionDenied {
        t!("common.errors.commandFailed", program = program, detail = error)
    } else if vanguard() {
        t!("repair.blockedVanguard", program = program)
    } else {
        t!("repair.blocked", program = program)
    };
    AppError::Msg(message.into_owned())
}

fn system_directory() -> AppResult<String> {
    read_windows_directory(|buffer| {
        // SAFETY: the binding passes the writable slice and its length.
        unsafe { GetSystemDirectoryW(Some(buffer)) }
    })
}

fn system_tool_path(system_dir: &str, relative_path: &str) -> AppResult<String> {
    let path = Path::new(system_dir).join(relative_path).to_string_lossy().into_owned();
    ensure_path_allowed(&path)?;
    Ok(path)
}

fn system_tool_command(system_dir: &str, executable: &str) -> AppResult<Command> {
    let path = system_tool_path(system_dir, executable)?;
    let mut command = hidden_command(&path);
    command.current_dir(system_dir).env("PATH", system_dir);
    Ok(command)
}

fn dism_image_health(system_dir: &str) -> Option<ImageHealth> {
    // CheckHealth reads the flags from ScanHealth. The PowerShell object exposes those flags
    // independently of the Windows display language. Keep the original CLI result if unavailable.
    let manifest = system_tool_path(system_dir, r"WindowsPowerShell\v1.0\Modules\Dism\Dism.psd1").ok()?;
    let mut command = system_tool_command(system_dir, r"WindowsPowerShell\v1.0\powershell.exe").ok()?;
    let output = command
        .env("FREEBOOST_DISM_MANIFEST", manifest)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            DISM_HEALTH_SCRIPT,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_image_health(&output.stdout)
}

fn parse_image_health(bytes: &[u8]) -> Option<ImageHealth> {
    match decode_output(bytes).as_str() {
        "Healthy" => Some(ImageHealth::Healthy),
        "Repairable" => Some(ImageHealth::Repairable),
        "NonRepairable" => Some(ImageHealth::NonRepairable),
        _ => None,
    }
}

fn read_windows_directory(query: impl Fn(&mut [u16]) -> u32) -> AppResult<String> {
    let mut buffer = vec![0; 260];
    loop {
        let length = query(&mut buffer) as usize;
        if length == 0 {
            return Err(io::Error::last_os_error().into());
        }
        if length < buffer.len() {
            return String::from_utf16(&buffer[..length])
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error).into());
        }
        buffer.resize(length + 1, 0);
    }
}

fn windows_volume() -> AppResult<String> {
    let windows_dir = read_windows_directory(|buffer| {
        // SAFETY: the binding passes the writable slice and its length.
        unsafe { GetSystemWindowsDirectoryW(Some(buffer)) }
    })?;
    ensure_path_allowed(&windows_dir)?;
    let directory = HSTRING::from(&windows_dir);
    // The mount root is a prefix of the Windows directory, plus a possible trailing backslash.
    let mut buffer = vec![0; directory.len() + 2];
    // SAFETY: Windows receives a NUL-terminated string and a writable buffer of the advertised length.
    unsafe { GetVolumePathNameW(&directory, &mut buffer) }
        .map_err(|error| AppError::Msg(t!("repair.volumeUnavailable", error = error).into_owned()))?;
    let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    let mount =
        String::from_utf16(&buffer[..length]).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    ensure_path_allowed(&mount)?;
    Ok(mount.trim_end_matches('\\').to_owned())
}

fn result_from_output(process: ToolOutput) -> RepairResult {
    let exit_code = process.status.code();
    // Use the process code to present restart requirements independently of Windows' display language.
    let restart_required = exit_code == Some(ERROR_SUCCESS_REBOOT_REQUIRED.0 as i32);
    let output = [process.stdout, process.stderr]
        .into_iter()
        .filter(|stream| !stream.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    RepairResult {
        exit_code,
        output,
        restart_required,
        image_health: None,
    }
}

fn decode_output(bytes: &[u8]) -> String {
    trim_output(&tool_output::decode(bytes))
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

fn trim_output(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ch == '\0')
}

fn has_utf16_le_pattern(bytes: &[u8]) -> bool {
    // Redirected SFC output can omit the BOM. Identify UTF-16 line breaks even when
    // the rest of the text uses code units whose upper bytes are mostly nonzero.
    let (pairs, _) = bytes.as_chunks::<2>();
    if pairs.iter().any(|pair| matches!(pair, [b'\r' | b'\n', 0])) {
        return true;
    }
    let (low_zeros, high_zeros) = pairs.iter().take(256).fold((0, 0), |(low, high), pair| {
        (low + u32::from(pair[0] == 0), high + u32::from(pair[1] == 0))
    });
    high_zeros >= 2 && high_zeros > 2 * low_zeros
}

fn decode_utf16(bytes: &[u8], read_unit: fn([u8; 2]) -> u16) -> String {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<_> = pairs.iter().copied().map(read_unit).collect();
    String::from_utf16_lossy(&units)
}

fn decode_oem(bytes: &[u8]) -> String {
    let mut wide = vec![0; bytes.len()];
    // SAFETY: both buffers contain at least the specified number of bytes/code units.
    let converted = unsafe { OemToCharBuffW(PCSTR(bytes.as_ptr()), &mut wide) };
    match converted {
        Ok(()) => String::from_utf16_lossy(&wide),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::*;

    #[test]
    fn repair_and_scheduled_restart_exclude_each_other() {
        let running = try_maintenance_lock().unwrap();
        let blocked = schedule_restart(Duration::from_secs(5), || panic!("restart attempted during repair"));
        assert!(blocked.is_err());
        drop(running);

        let delay = Duration::from_secs(60);
        schedule_restart(delay, || Ok(())).unwrap();
        let blocked = try_maintenance_lock().is_err();
        *MAINTENANCE.lock().unwrap() = Some(Instant::now());
        assert!(blocked);
        assert!(try_maintenance_lock().is_ok());
    }

    #[test]
    fn repair_actions_are_allowlisted() {
        for (id, executable, switches) in [
            ("sfcVerify", "sfc.exe", ["/verifyonly"].as_slice()),
            ("sfcRepair", "sfc.exe", ["/scannow"].as_slice()),
            (
                "dismScan",
                "dism.exe",
                ["/Online", "/NoRestart", "/Cleanup-Image", "/ScanHealth"].as_slice(),
            ),
            (
                "dismRepair",
                "dism.exe",
                ["/Online", "/NoRestart", "/Cleanup-Image", "/RestoreHealth"].as_slice(),
            ),
            ("diskScan", "chkdsk.exe", ["/scan"].as_slice()),
        ] {
            let action: RepairAction = serde_json::from_value(serde_json::json!(id)).unwrap();
            assert_eq!(action.executable(), executable);
            assert_eq!(action.switches(), switches);
        }
        assert!(serde_json::from_str::<RepairAction>(r#""shutdown""#).is_err());
    }

    #[test]
    fn system_repair_waits_for_dism_before_starting_sfc_and_reports_restart() {
        for (dism, sfc, restart) in [(0, 0, false), (3010, 0, true), (0, 3010, true)] {
            let mut steps = [("dism.exe", dism), ("sfc.exe", sfc)].into_iter();
            let (mut progress, updates) = crate::progress::capture();
            let result = system_repair_sequence(&mut progress, |action, _| {
                let (expected, code) = steps.next().unwrap();
                assert_eq!(action.executable(), expected);
                assert_eq!(
                    action.switches(),
                    if expected == "dism.exe" {
                        ["/Online", "/NoRestart", "/Cleanup-Image", "/RestoreHealth"].as_slice()
                    } else {
                        ["/scannow"].as_slice()
                    },
                );
                Ok(Some(code))
            })
            .unwrap();
            assert_eq!(steps.next(), None);
            let updates = updates.lock().unwrap();
            assert_eq!(updates.len(), 2);
            assert_eq!(updates[0]["stage"], "dism");
            assert_eq!(updates[1]["stage"], "sfc");
            assert_eq!(updates[0]["stageIndex"], 1);
            assert_eq!(updates[1]["stageIndex"], 2);
            assert!(result.ok);
            assert_eq!(result.restart_required, restart);
            assert_eq!(result.message, t!("repair.systemCompleted"));
        }
    }

    #[test]
    fn system_repair_result_reports_completion_without_claiming_files_were_fixed() {
        assert_eq!(
            t!("repair.systemCompleted", locale = "en"),
            "DISM and SFC finished without reporting an error."
        );
        assert_eq!(
            t!("repair.systemCompleted", locale = "pt-BR"),
            "O DISM e o SFC terminaram sem indicar erro."
        );
    }

    #[test]
    fn failed_or_interrupted_steps_cannot_report_success() {
        for code in [Some(87), Some(STATUS_CONTROL_C_EXIT.0), None] {
            let result = system_repair_sequence(&mut Reporter::new("test", None), |action, _| {
                assert!(
                    matches!(action, RepairAction::DismRepair),
                    "SFC started after a failed DISM"
                );
                Ok(code)
            })
            .unwrap();
            assert!(!result.ok);
            assert!(!result.restart_required);
            assert!(result.message.contains("dism.exe"));
        }

        let result = system_repair_sequence(&mut Reporter::new("test", None), |action, _| match action {
            RepairAction::DismRepair => Ok(Some(3010)),
            RepairAction::SfcRepair => Ok(Some(STATUS_CONTROL_C_EXIT.0)),
            _ => panic!("unexpected action"),
        })
        .unwrap();
        assert!(!result.ok);
        assert!(result.restart_required);
        assert!(result.message.contains("sfc.exe"));
    }

    #[test]
    fn decodes_windows_output_in_utf16_and_utf8() {
        let text = "Verificação concluída\r\n修復完了\rDetalhes";
        let utf16_le: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let utf16_be: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let expected = "Verificação concluída\n修復完了\nDetalhes";
        assert_eq!(decode_output(&utf16_le), expected);
        assert_eq!(decode_output(&[&[0xff, 0xfe], utf16_le.as_slice()].concat()), expected);
        assert_eq!(decode_output(&[&[0xfe, 0xff], utf16_be.as_slice()].concat()), expected);
        assert_eq!(decode_output(text.as_bytes()), expected);
        assert_eq!(decode_output(b"\xef\xbb\xbfDone."), "Done.");
        assert_eq!(decode_output(b""), "");
    }

    #[test]
    fn preserves_both_streams_and_windows_exit_code() {
        for (code, restart_required) in [(0, false), (2, false), (3010, true)] {
            let result = result_from_output(ToolOutput {
                status: ExitStatus::from_raw(code),
                stdout: "First stream".into(),
                stderr: "Second stream".into(),
            });
            assert_eq!(
                serde_json::to_value(result).unwrap(),
                serde_json::json!({
                    "exitCode": code,
                    "output": "First stream\n\nSecond stream",
                    "restartRequired": restart_required,
                    "imageHealth": null,
                }),
            );
        }
    }

    #[test]
    fn disk_scan_does_not_publish_resetting_stage_percentages() {
        for line in ["Stage 1: 96%; Total: 10%", "Stage 2: 4%; Total: 11%"] {
            assert_eq!(repair_reading(RepairAction::DiskScan, line), None);
        }
        assert_eq!(repair_reading(RepairAction::DismRepair, "Localized 14% text"), None);
        assert_eq!(repair_reading(RepairAction::DismRepair, "[===  12,3%   ]"), Some(12.3));
    }

    #[test]
    fn structured_dism_health_maps_only_recognized_enum_values() {
        for (value, expected) in [
            ("Healthy", "healthy"),
            ("Repairable", "repairable"),
            ("NonRepairable", "nonRepairable"),
        ] {
            let output = format!("{value}\r\n");
            let health = parse_image_health(output.as_bytes()).unwrap();
            assert_eq!(serde_json::to_value(health).unwrap(), expected);
        }
        assert_eq!(parse_image_health(b"The component store is repairable."), None);
        assert_eq!(parse_image_health(b""), None);
    }

    // Regression: with Vanguard running, chkdsk.exe was refused and the screen only said "access denied".
    #[test]
    fn a_blocked_tool_explains_why_nothing_ran() {
        let denied = io::Error::from_raw_os_error(5);
        let blocked = launch_error("chkdsk.exe", &denied, || false).to_string();
        assert!(
            blocked.contains("chkdsk.exe") && blocked.contains("security program"),
            "{blocked}"
        );
        assert!(!blocked.contains("Vanguard"), "{blocked}");
        let vanguard = launch_error("chkdsk.exe", &denied, || true).to_string();
        assert!(
            vanguard.contains("chkdsk.exe") && vanguard.contains("Vanguard"),
            "{vanguard}"
        );
        // Other failures keep the Windows error and do not look for an anti-cheat.
        let missing = io::Error::from_raw_os_error(2);
        let other = launch_error("chkdsk.exe", &missing, || unreachable!()).to_string();
        assert!(other.contains(&missing.to_string()), "{other}");
        for key in ["repair.blocked", "repair.blockedVanguard"] {
            assert!(
                t!(key, locale = "pt-BR", program = "chkdsk.exe").contains("Nada foi alterado"),
                "{key}"
            );
        }
    }

    /// Roda a ferramenta de verdade e confere o que a tela receberia.
    fn live_run(action: RepairAction) -> RepairResult {
        require_admin().unwrap();
        let started = Instant::now();
        let result = run(action, &mut Reporter::new("test", None)).unwrap();
        println!("=== {action:?} ({} s)\n{result:#?}", started.elapsed().as_secs());
        assert!(result.exit_code.is_some());
        assert!(!result.output.is_empty());
        assert!(
            !result.output.contains(['\0', '\u{fffd}']),
            "saída mal decodificada: {:?}",
            result.output
        );
        result
    }

    /// Só verifica, não repara nada. Precisa de administrador e leva vários minutos:
    /// `cargo test --lib repair::tests::live_checks -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_checks() {
        live_run(RepairAction::SfcVerify);
        let dism = live_run(RepairAction::DismScan);
        assert!(dism.exit_code != Some(0) || dism.image_health.is_some());
    }

    /// Separado: com o Riot Vanguard ativo, o Windows recusa abrir o chkdsk.
    #[test]
    #[ignore]
    fn live_disk_scan() {
        live_run(RepairAction::DiskScan);
    }

    /// Repara os arquivos do Windows deste PC (`sfc /scannow`). Precisa de administrador.
    #[test]
    #[ignore]
    fn live_sfc_repair() {
        live_run(RepairAction::SfcRepair);
    }
}
