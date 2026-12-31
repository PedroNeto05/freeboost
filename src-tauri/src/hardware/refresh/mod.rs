use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rust_i18n::t;
use serde::{Deserialize, Serialize};

pub(crate) mod session;
pub(super) mod win32;

pub use session::{close_preview, run_worker};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Shape {
    width: u32,
    height: u32,
    bits: u32,
    orientation: u32,
    fixed_output: u32,
    flags: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Mode {
    shape: Shape,
    position: (i32, i32),
    scaling: i32,
    rotation: i32,
    color: (u32, i32, u32),
    nominal: u32,
    signal: (u32, u32),
    signal_size: (u32, u32),
}

impl Mode {
    fn hz(&self) -> f64 {
        f64::from(self.signal.0) / f64::from(self.signal.1)
    }
}

#[derive(Clone, Debug)]
struct Monitor {
    id: String,
    source: String,
    mode: Mode,
    cloned: bool,
    dynamic: bool,
    progressive: bool,
    saved: Option<(Shape, u32, (i32, i32))>,
}

impl Monitor {
    fn eligible(&self) -> bool {
        !self.cloned
            && !self.dynamic
            && self.progressive
            && self.mode.signal.0 != 0
            && self.mode.signal.1 != 0
            && self.mode.nominal > 1
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Failure {
    Game,
    Busy,
    Changed,
    Rejected,
    Backup,
    Worker,
    Restore,
}

impl From<Failure> for crate::error::AppError {
    fn from(error: Failure) -> Self {
        let message = match error {
            Failure::Game => t!("hardware.refresh.game"),
            Failure::Busy => t!("hardware.refresh.busy"),
            Failure::Changed => t!("hardware.refresh.changed"),
            Failure::Rejected => t!("hardware.refresh.rejected"),
            Failure::Backup => t!("hardware.refresh.backup"),
            Failure::Worker => t!("hardware.refresh.worker"),
            Failure::Restore => t!("hardware.refresh.restoreFailed"),
        };
        Self::Msg(message.into_owned())
    }
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Test,
    /// Preview: not saved, and flagged as temporary for Windows.
    Temporary,
    /// Undo: back to the previous mode, not saved.
    Restore,
    Save,
}

trait DisplayApi {
    fn active(&self) -> Result<Vec<Monitor>>;
    fn modes(&self, monitor: &Monitor) -> Vec<(Shape, u32)>;
    fn change(&self, monitor: &Monitor, to: u32, operation: Operation) -> Result<()>;
    /// Aplica o modo salvo no Windows após revalidar que o monitor é o único dono da fonte
    /// ou, se permitido, que a fonte ficou vaga.
    fn reset(&self, monitor: &Monitor, allow_vacant: bool) -> Result<()>;
    fn game_running(&self) -> bool;
}

fn rates(api: &impl DisplayApi, monitor: &Monitor) -> impl Iterator<Item = u32> {
    api.modes(monitor)
        .into_iter()
        .filter(|(shape, _)| *shape == monitor.mode.shape)
        .map(|(_, rate)| rate)
}

// GDI enumerates nominal integer rates. Use the measured rational too so
// 143.98 Hz and a nominal 144 Hz aren't presented as an upgrade.
fn highest(api: &impl DisplayApi, monitor: &Monitor) -> Option<u32> {
    if !monitor.eligible() {
        return None;
    }
    let available: Vec<_> = rates(api, monitor).collect();
    if !available.contains(&monitor.mode.nominal) {
        return None;
    }
    available
        .into_iter()
        // 0.5% covers the 1000/1001 timings (119.88 is 120 Hz, 143.86 is 144 Hz).
        .filter(|&rate| rate > monitor.mode.nominal && f64::from(rate) > monitor.mode.hz() * 1.005)
        .max()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Request {
    id: String,
    before: Mode,
    rate: u32,
    restore: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct RefreshAction {
    token: String,
    pub(super) rate: u32,
    pub(super) restore: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Backup {
    original: Mode,
    applied: Mode,
}

#[derive(Default, Deserialize, Serialize)]
struct Backups {
    monitors: BTreeMap<String, Backup>,
}

fn backup_path() -> PathBuf {
    crate::util::data_dir().join("display-backup.json")
}

impl Backups {
    fn load(path: &Path) -> Result<Self> {
        crate::safety::ensure_path_allowed(&path.to_string_lossy()).map_err(|_| Failure::Backup)?;
        match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| Failure::Backup),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(Failure::Backup),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        let tmp = crate::util::json_tmp(path);
        for file in [path, &tmp] {
            crate::safety::ensure_path_allowed(&file.to_string_lossy()).map_err(|_| Failure::Backup)?;
        }
        let write = || -> std::result::Result<(), Box<dyn std::error::Error>> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            crate::util::write_atomic(path, &serde_json::to_vec_pretty(self)?)?;
            Ok(())
        };
        write().map_err(|_| Failure::Backup)
    }

    fn restorable(&self, monitor: &Monitor) -> Option<&Backup> {
        self.monitors
            .get(&monitor.id)
            .filter(|backup| backup.applied == monitor.mode)
    }
}

pub(super) fn actions() -> BTreeMap<String, Vec<RefreshAction>> {
    let api = win32::WindowsDisplay;
    let backups = Backups::load(&backup_path()).unwrap_or_default();
    api.active()
        .unwrap_or_default()
        .into_iter()
        .filter(Monitor::eligible)
        .map(|monitor| {
            let restore = backups
                .restorable(&monitor)
                .map(|backup| backup.original.nominal)
                .filter(|rate| rates(&api, &monitor).any(|candidate| candidate == *rate));
            let actions = [(highest(&api, &monitor), false), (restore, true)]
                .into_iter()
                .filter_map(|(rate, restore)| {
                    let rate = rate?;
                    let token = serde_json::to_string(&Request {
                        id: monitor.id.clone(),
                        before: monitor.mode.clone(),
                        rate,
                        restore,
                    })
                    .ok()?;
                    Some(RefreshAction { token, rate, restore })
                })
                .collect();
            (monitor.source, actions)
        })
        .collect()
}

fn find(api: &impl DisplayApi, id: &str) -> Result<Option<Monitor>> {
    let active = api.active()?;
    let mut matching = active.into_iter().filter(|monitor| monitor.id == id);
    let monitor = matching.next();
    if matching.next().is_some() {
        return Err(Failure::Changed);
    }
    Ok(monitor)
}

const RESTORE_ATTEMPTS: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 700 });

/// Tenta restaurar a taxa anterior enquanto a prévia ainda estiver ativa. O modo salvo
/// no Windows é a última tentativa e pode ter outra taxa.
fn roll_back(api: &impl DisplayApi, before: &Monitor, ours: impl Fn(&Monitor) -> bool) -> Result<()> {
    let same_source = |current: &Monitor| current.source == before.source && !current.cloned;
    let restored = |current: &Monitor| {
        same_source(current) && current.mode.signal == before.mode.signal && current.mode.nominal == before.mode.nominal
    };
    let mut attempted = false;
    let externally_changed = |attempted| if attempted { Err(Failure::Restore) } else { Ok(()) };
    for attempt in 0..RESTORE_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_WAIT);
        }
        let Ok(Some(current)) = find(api, &before.id) else {
            continue;
        };
        if restored(&current) {
            return Ok(());
        }
        if !same_source(&current) {
            return Err(Failure::Restore);
        }
        if !ours(&current) {
            return externally_changed(attempted);
        }
        attempted = true;
        let _ = api.change(&current, before.mode.nominal, Operation::Restore);
        if find(api, &before.id).is_ok_and(|found| found.as_ref().is_some_and(restored)) {
            return Ok(());
        }
    }
    // A consulta completa pode falhar mesmo com a topologia disponível. O reset
    // confere os donos da fonte de novo antes de aplicar o modo salvo.
    if let Ok(Some(current)) = find(api, &before.id) {
        if restored(&current) {
            return Ok(());
        }
        if !same_source(&current) {
            return Err(Failure::Restore);
        }
        if !ours(&current) {
            return externally_changed(attempted);
        }
    }
    let reset = api.reset(before, true);
    match find(api, &before.id) {
        Ok(Some(current)) if restored(&current) => Ok(()),
        Ok(None) if reset.is_ok() => Ok(()),
        _ => Err(Failure::Restore),
    }
}

/// Se o worker não responder, tenta aplicar o modo salvo do monitor.
fn recover(api: &impl DisplayApi, id: &str) {
    if let Ok(Some(monitor)) = find(api, id)
        && !monitor.cloned
    {
        let _ = api.reset(&monitor, false);
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Decision {
    Keep,
    Undo,
}

struct Preview {
    before: Monitor,
    applied: Monitor,
    restore: bool,
}

impl Preview {
    fn start(api: &impl DisplayApi, request: Request, backups: &Backups) -> Result<Self> {
        if api.game_running() {
            return Err(Failure::Game);
        }
        let before = find(api, &request.id)?
            .filter(|monitor| monitor.eligible() && monitor.mode == request.before)
            .ok_or(Failure::Changed)?;
        let original = backups.restorable(&before).map(|backup| &backup.original);
        let offered = if request.restore {
            original
                .map(|mode| mode.nominal)
                .filter(|rate| rates(api, &before).any(|candidate| candidate == *rate))
        } else {
            highest(api, &before)
        };
        if offered != Some(request.rate) {
            return Err(Failure::Changed);
        }
        api.change(&before, before.mode.nominal, Operation::Test)?;
        api.change(&before, request.rate, Operation::Test)?;
        if api.game_running() {
            return Err(Failure::Game);
        }
        api.change(&before, request.rate, Operation::Temporary)?;

        // From here on the screen may have changed: every failure has to put it back.
        let undo_now = || {
            roll_back(api, &before, |current| {
                current.source == before.source
                    && current.saved == before.saved
                    && (current.mode.nominal != before.mode.nominal || current.mode.shape != before.mode.shape)
            })
        };
        let Some(applied) = find(api, &before.id).ok().flatten() else {
            undo_now()?;
            return Err(Failure::Changed);
        };
        let mut expected = before.mode.clone();
        expected.signal = applied.mode.signal;
        expected.nominal = applied.mode.nominal;
        let correct_rate = if request.restore {
            original.is_some_and(|mode| mode.signal == applied.mode.signal)
        } else {
            (applied.mode.nominal == request.rate || (applied.mode.hz() - f64::from(request.rate)).abs() <= 0.1)
                && applied.mode.hz() - before.mode.hz() > 0.1
        };
        if applied.mode != expected || !correct_rate || applied.saved != before.saved || applied.source != before.source
        {
            // Windows can pick other timings or another colour depth for the requested rate.
            undo_now()?;
            return Err(Failure::Rejected);
        }
        Ok(Self {
            before,
            applied,
            restore: request.restore,
        })
    }

    fn current(&self, api: &impl DisplayApi) -> Result<Option<Monitor>> {
        Ok(find(api, &self.before.id)?.filter(|monitor| {
            monitor.eligible()
                && monitor.source == self.applied.source
                && monitor.mode == self.applied.mode
                && monitor.saved == self.applied.saved
        }))
    }

    /// Looser than `current`: anything Windows adjusts on its own (colour, signal timing) must not block the
    /// undo. A different rate, resolution, position or saved mode is the user's change and stays.
    fn undo(&self, api: &impl DisplayApi) -> Result<()> {
        let applied = &self.applied;
        roll_back(api, &self.before, |current| {
            !current.cloned
                && current.source == applied.source
                && current.saved == applied.saved
                && current.mode.shape == applied.mode.shape
                && current.mode.position == applied.mode.position
                && current.mode.nominal == applied.mode.nominal
        })
    }
    fn finish(&self, api: &impl DisplayApi, decision: Decision, path: &Path) -> Result<()> {
        if decision == Decision::Undo {
            return self.undo(api);
        }
        let keep = || {
            if api.game_running() {
                return Err(Failure::Game);
            }
            let current = self.current(api)?.ok_or(Failure::Changed)?;
            let mut backups = Backups::load(path)?;
            let previous = backups.monitors.get(&current.id).cloned();
            if !self.restore {
                let original = backups
                    .restorable(&self.before)
                    .map_or_else(|| self.before.mode.clone(), |backup| backup.original.clone());
                backups.monitors.insert(
                    current.id.clone(),
                    Backup {
                        original,
                        applied: current.mode.clone(),
                    },
                );
                backups.save(path)?;
            }
            let saved = if api.game_running() {
                Err(Failure::Game)
            } else {
                api.change(&current, current.mode.nominal, Operation::Save)
            };
            if let Err(error) = saved {
                if !self.restore {
                    if let Some(previous) = previous {
                        backups.monitors.insert(current.id, previous);
                    } else {
                        backups.monitors.remove(&current.id);
                    }
                    backups.save(path)?;
                }
                return Err(error);
            }
            // A restored entry no longer matches the active mode. The next confirmed change
            // replaces it. Keeping it here avoids a second fallible write after persistence.
            Ok(())
        };
        keep().or_else(|error| {
            self.undo(api)?;
            Err(error)
        })
    }
}

#[cfg(test)]
mod tests;
