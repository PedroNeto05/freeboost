//! One-shot snapshots from the installed user-mode driver APIs, and apply/revert for AMD.
mod amd;
mod apply;
pub(crate) mod benchmark;
mod nvidia;
mod nvml;
mod system;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::util::{ActionResult, blocking};
use apply::{BackupInfo, Failure, GpuPlan};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Vendor {
    Amd,
    Nvidia,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Ok,
    MissingLibrary,
    OldDriver,
    Unsupported,
    ApiError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Scope {
    Global,
    Cs2,
    Display,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", content = "raw", rename_all = "camelCase")]
enum Reading {
    Value(u32),
    Unsupported,
    ApiError,
}

impl From<Result<u32, State>> for Reading {
    fn from(result: Result<u32, State>) -> Self {
        match result {
            Ok(raw) => Self::Value(raw),
            Err(State::Unsupported) => Self::Unsupported,
            Err(_) => Self::ApiError,
        }
    }
}

#[derive(Debug, Serialize)]
struct Group {
    scope: Scope,
    name: Option<String>,
    readings: BTreeMap<&'static str, Reading>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VendorReport {
    vendor: Vendor,
    adapters: Vec<String>,
    state: State,
    profile_state: Option<State>,
    groups: Vec<Group>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    detection_failed: bool,
    hybrid: bool,
    vendors: Vec<VendorReport>,
}

trait DriverSettingsReader {
    fn adapters(&self) -> Result<Vec<(u32, String)>, State>;
    fn read(&self, vendor: Vendor, report: &mut VendorReport) -> Result<(), State>;
}

fn snapshot(reader: &impl DriverSettingsReader) -> Report {
    let Ok(adapters) = reader.adapters() else {
        return Report {
            detection_failed: true,
            ..Report::default()
        };
    };
    let hybrid = adapters
        .first()
        .is_some_and(|(first, _)| adapters.iter().any(|(id, _)| id != first));
    let vendors = [(0x1002, Vendor::Amd), (0x10de, Vendor::Nvidia)]
        .into_iter()
        .filter_map(|(id, vendor)| {
            let names: Vec<_> = adapters
                .iter()
                .filter(|(pci, _)| *pci == id)
                .map(|(_, name)| name.clone())
                .collect();
            if names.is_empty() {
                return None;
            }
            let mut report = VendorReport {
                vendor,
                adapters: names,
                state: State::Ok,
                profile_state: None,
                groups: Vec::new(),
            };
            if let Err(state) = reader.read(vendor, &mut report) {
                report.state = state;
            }
            Some(report)
        })
        .collect();
    Report {
        detection_failed: false,
        hybrid,
        vendors,
    }
}

/// Serializes every ADLX initialization/termination and the backup file.
static DRIVER: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    DRIVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn diagnostic_gpu(allowed: impl Fn() -> bool) -> Vec<crate::hardware::diagnostics::GpuReading> {
    use crate::hardware::diagnostics::GpuReading;

    let _driver = lock();
    if !allowed() {
        return Vec::new();
    }
    let adapters = system::WindowsReader.adapters().unwrap_or_default();
    let mut readings = Vec::new();
    for (vendor, name) in &adapters {
        if !matches!(vendor, 0x1002 | 0x10de) {
            readings.push(GpuReading {
                name: name.clone(),
                ..GpuReading::default()
            });
        }
    }
    for (vendor, read) in [
        (0x1002, amd::telemetry::read as fn(&dyn Fn() -> bool) -> _),
        (0x10de, nvml::read),
    ] {
        if !allowed() {
            return Vec::new();
        }
        let card_names = adapters.iter().filter(|(id, _)| *id == vendor).map(|(_, name)| name);
        if card_names.clone().next().is_none() {
            continue;
        }
        let before = readings.len();
        readings.extend(read(&allowed).unwrap_or_default());
        let missing = card_names.clone().count().saturating_sub(readings.len() - before);
        // Only reconcile by name when the driver omitted an adapter; its naming may differ from DXGI.
        let mut reported: Vec<_> = readings[before..].iter().map(|reading| reading.name.clone()).collect();
        let fallback = card_names.filter(|name| {
            if let Some(index) = reported.iter().position(|read| read.eq_ignore_ascii_case(name)) {
                reported.swap_remove(index);
                false
            } else {
                true
            }
        });
        readings.extend(fallback.take(missing).map(|name| GpuReading {
            name: name.clone(),
            ..GpuReading::default()
        }));
    }
    readings
}

fn backup_path() -> PathBuf {
    crate::util::data_dir().join("gpu-backup.json")
}

/// An empty process list means we couldn't look, which counts as running.
fn cs2_open(processes: &[crate::util::processes::ProcessEntry]) -> bool {
    processes.is_empty() || processes.iter().any(|p| p.name.eq_ignore_ascii_case("cs2.exe"))
}

fn game_running() -> bool {
    cs2_open(&crate::util::processes::list())
}

fn session() -> Result<amd::Session, Failure> {
    amd::Session::open().map_err(|_| Failure::Driver)
}

#[tauri::command]
pub(crate) async fn read_gpu_settings() -> Report {
    tauri::async_runtime::spawn_blocking(|| {
        let _guard = lock();
        snapshot(&system::WindowsReader)
    })
    .await
    .unwrap_or_else(|_| Report {
        detection_failed: true,
        ..Report::default()
    })
}

/// What "Apply recommended" would change on the AMD cards. Read only.
#[tauri::command]
pub(crate) async fn gpu_settings_plan() -> AppResult<Vec<GpuPlan>> {
    blocking(|| {
        let _guard = lock();
        Ok(apply::plan(&session()?)?)
    })
    .await
}

/// Only called from the confirmation button, with the plan the person saw.
#[tauri::command]
pub(crate) async fn apply_gpu_settings(plan: Vec<GpuPlan>) -> AppResult<ActionResult> {
    blocking(move || {
        let _guard = lock();
        // Before loading the driver library at all.
        if game_running() {
            return Err(AppError::from(Failure::Game));
        }
        apply::apply(&session()?, &backup_path(), &plan, &game_running)?;
        Ok(ActionResult::ok(rust_i18n::t!("gpuSettings.applied")))
    })
    .await
}

fn revert_blocking() -> Result<ActionResult, Failure> {
    let _guard = lock();
    if game_running() {
        return Err(Failure::Game);
    }
    apply::revert(&session()?, &backup_path(), &game_running)
}

#[tauri::command]
pub(crate) async fn revert_gpu_settings() -> AppResult<ActionResult> {
    blocking(|| Ok(revert_blocking()?)).await
}

#[tauri::command]
pub(crate) async fn gpu_backups() -> AppResult<Vec<BackupInfo>> {
    blocking(|| {
        let _guard = lock();
        Ok(apply::backup_list(&backup_path())?)
    })
    .await
}

/// The driver part of "Revert all". `None` when there is no backup, without touching the driver.
pub(crate) fn revert_for_revert_all() -> Option<ActionResult> {
    if !apply::has_backup(&backup_path()) {
        return None;
    }
    Some(revert_blocking().unwrap_or_else(|failure| ActionResult::fail(failure.message())))
}
#[cfg(test)]
mod tests;
