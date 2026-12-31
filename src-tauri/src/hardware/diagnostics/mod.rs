//! One-shot, read-only hardware diagnostics. Only the latency section creates a trace session.
mod disks;
mod etw;
mod findings;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::sync::{Condvar, Mutex, MutexGuard};

use rust_i18n::t;
use serde::Serialize;
use tauri::ipc::Channel;

use crate::error::{AppError, AppResult};
use crate::progress::{Reporter, Update};
use disks::DiskReading;
use etw::DriverTiming;
use findings::Finding;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GpuReading {
    pub name: String,
    pub temperature_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub power_w: Option<f64>,
    pub usage_percent: Option<f64>,
    pub clock_mhz: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_percent: Option<u32>,
    pub memory_used_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Block {
    GameOpen,
    ProcessListUnavailable,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum TraceState {
    Measured,
    Unavailable,
    AdminRequired,
    AntiCheat,
    AntiCheatUnknown,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TraceReading {
    state: TraceState,
    drivers: Vec<DriverTiming>,
    incomplete: bool,
}

impl TraceReading {
    fn skipped(state: TraceState) -> Self {
        Self {
            state,
            drivers: Vec::new(),
            incomplete: false,
        }
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiagnosticReport {
    block: Option<Block>,
    gpus: Vec<GpuReading>,
    disks: Vec<DiskReading>,
    latency: Option<TraceReading>,
    findings: Vec<Finding>,
}

impl DiagnosticReport {
    fn blocked(block: Block) -> Self {
        Self {
            block: Some(block),
            ..Self::default()
        }
    }
}

fn game_gate(processes: &[String]) -> Result<(), Block> {
    if processes.is_empty()
        || processes
            .iter()
            .any(|name| name.is_empty() || name.contains(char::REPLACEMENT_CHARACTER))
    {
        return Err(Block::ProcessListUnavailable);
    }
    if processes.iter().any(|name| {
        matches!(
            crate::safety::diagnostic_process_block(name),
            Some(crate::safety::ProcessBlock::Game)
        )
    }) {
        return Err(Block::GameOpen);
    }
    Ok(())
}

fn trace_gate(
    processes: &[String],
    admin: bool,
    active_services: impl FnOnce() -> Option<bool>,
) -> Result<(), TraceState> {
    if !admin {
        return Err(TraceState::AdminRequired);
    }
    if crate::anticheat::diagnostic_process_active(processes) {
        return Err(TraceState::AntiCheat);
    }
    match active_services() {
        Some(false) => Ok(()),
        Some(true) => Err(TraceState::AntiCheat),
        None => Err(TraceState::AntiCheatUnknown),
    }
}

#[derive(Default)]
struct Control {
    running: bool,
    cancelled: bool,
    exiting: bool,
    tracing: bool,
}

static CONTROL: Mutex<Control> = Mutex::new(Control {
    running: false,
    cancelled: false,
    exiting: false,
    tracing: false,
});
static TRACE_FINISHED: Condvar = Condvar::new();

fn control() -> MutexGuard<'static, Control> {
    CONTROL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Scan;

impl Scan {
    fn begin() -> AppResult<Self> {
        let mut control = control();
        if control.running || control.exiting {
            return Err(AppError::Msg(t!("hardware.diagnostic.busy").into_owned()));
        }
        control.running = true;
        control.cancelled = false;
        Ok(Self)
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        control().running = false;
    }
}

struct TracePermit;

impl TracePermit {
    fn begin() -> Result<Self, Block> {
        let mut control = control();
        if control.cancelled || control.exiting {
            return Err(Block::Cancelled);
        }
        control.tracing = true;
        Ok(Self)
    }
}

impl Drop for TracePermit {
    fn drop(&mut self) {
        control().tracing = false;
        TRACE_FINISHED.notify_all();
    }
}

fn safe_processes(cancelled: bool, processes: impl FnOnce() -> Vec<String>) -> Result<Vec<String>, Block> {
    if cancelled {
        return Err(Block::Cancelled);
    }
    let processes = processes();
    game_gate(&processes)?;
    Ok(processes)
}

fn current_processes() -> Result<Vec<String>, Block> {
    let cancelled = control().cancelled;
    safe_processes(cancelled, crate::util::processes::names_lowercase)
}

fn measure(progress: &mut Reporter) -> Result<DiagnosticReport, Block> {
    current_processes()?;
    progress.stage(1, 3, "gpuSensors");
    let blocked = Cell::new(None);
    let gpus = crate::gpu_settings::diagnostic_gpu(|| {
        if let Err(reason) = current_processes() {
            blocked.set(Some(reason));
        }
        blocked.get().is_none()
    });
    if let Some(reason) = blocked.get() {
        return Err(reason);
    }
    current_processes()?;
    progress.stage(2, 3, "diskHealth");
    let disks = disks::read();
    let processes = current_processes()?;
    progress.stage(3, 3, "driverLatency");
    let latency = match trace_gate(
        &processes,
        crate::util::is_elevated(),
        crate::anticheat::diagnostic_services_active,
    ) {
        Ok(()) => {
            let _permit = TracePermit::begin()?;
            etw::capture(trace_safety).or_else(|stop| match stop {
                etw::Stop::Blocked(block) => Err(block),
                etw::Stop::Skipped(state) => Ok(TraceReading::skipped(state)),
            })?
        }
        Err(state) => TraceReading::skipped(state),
    };
    current_processes()?;
    let findings = findings::recommend(&gpus, &disks, &latency);
    Ok(DiagnosticReport {
        block: None,
        gpus,
        disks,
        latency: Some(latency),
        findings,
    })
}

fn trace_safety() -> Result<(), etw::Stop> {
    let processes = current_processes().map_err(etw::Stop::Blocked)?;
    trace_gate(&processes, true, crate::anticheat::diagnostic_services_active).map_err(etw::Stop::Skipped)
}

#[tauri::command]
pub(crate) async fn hardware_diagnose(progress: Channel<Update>) -> AppResult<DiagnosticReport> {
    let scan = Scan::begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _scan = scan;
        measure(&mut Reporter::new("hardware_diagnose", Some(progress))).unwrap_or_else(DiagnosticReport::blocked)
    })
    .await
    .map_err(|_| AppError::Msg(t!("hardware.diagnostic.failed").into_owned()))
}

#[tauri::command]
pub(crate) fn hardware_diagnose_cancel() {
    let mut control = control();
    if control.running {
        control.cancelled = true;
    }
}

pub(crate) fn cancel_on_exit() {
    let mut control = control();
    control.exiting = true;
    control.cancelled = true;
    // Prevent process exit from racing the ETW controller's Stop, even on cancellation or unwind.
    drop(
        TRACE_FINISHED
            .wait_while(control, |control| control.tracing)
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
}

pub(crate) fn cleanup_orphan() {
    etw::cleanup_orphan();
}
