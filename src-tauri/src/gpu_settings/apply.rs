//! Apply and revert of the recommended AMD driver settings. Everything goes through [`Driver`], so the
//! flows are tested with a fake. NVIDIA has no write path.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use super::State;
use crate::util::ActionResult;

/// Settings kept in the backup. The last one is only watched: it has no setter.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Key {
    AntiLag,
    Chill,
    ChillMin,
    ChillMax,
    Boost,
    EnhancedSync,
    FrameRateTarget,
    FrameRateTargetFps,
    Sharpening,
    Sharpness,
    WaitForRefresh,
}

impl Key {
    /// On/off switches. A supported one that disappears counts as changed.
    pub(super) fn is_switch(self) -> bool {
        matches!(
            self,
            Self::AntiLag | Self::Chill | Self::Boost | Self::EnhancedSync | Self::FrameRateTarget | Self::Sharpening
        )
    }

    /// Name shown in Adrenalin, as in `graphicsDriver.json`.
    fn title(self) -> String {
        match self {
            Self::AntiLag => "Radeon Anti-Lag".into(),
            Self::Chill => "Radeon Chill".into(),
            Self::ChillMin => "Radeon Chill (min FPS)".into(),
            Self::ChillMax => "Radeon Chill (max FPS)".into(),
            Self::Boost => "Radeon Boost".into(),
            Self::EnhancedSync => t!("gpuSettings.setting.enhancedSync").into_owned(),
            Self::FrameRateTarget => t!("gpuSettings.setting.frameRateTarget").into_owned(),
            Self::FrameRateTargetFps => t!("gpuSettings.setting.frameRateTargetFps").into_owned(),
            Self::Sharpening => "Radeon Image Sharpening".into(),
            Self::Sharpness => t!("gpuSettings.setting.sharpness").into_owned(),
            Self::WaitForRefresh => t!("gpuSettings.setting.waitForRefresh").into_owned(),
        }
    }
}

pub(super) type Values = BTreeMap<Key, i32>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gpu {
    /// Windows PnP string: stays with the card when the list order changes.
    pub id: String,
    pub name: String,
}

pub(super) trait Driver {
    fn gpus(&self) -> Result<Vec<Gpu>, State>;
    /// Supported settings only.
    fn read(&self, id: &str) -> Result<Values, State>;
    fn write(&self, id: &str, key: Key, value: i32) -> Result<(), State>;
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Change {
    setting: Key,
    from: i32,
    to: i32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct GpuPlan {
    id: String,
    name: String,
    changes: Vec<Change>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Entry {
    name: String,
    /// Values before FreeBoost touched the card.
    before: Values,
    /// What we left there. Only keys that differ from `before` are ever restored.
    after: Values,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct Backups {
    gpus: BTreeMap<String, Entry>,
}

#[derive(Debug, Serialize)]
pub(crate) struct BackupInfo {
    name: String,
    /// `from` is what FreeBoost applied and `to` is the saved value.
    changes: Vec<Change>,
}

/// An item the person has to fix by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stuck {
    gpu: String,
    key: Key,
    value: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Game,
    Backup,
    Changed,
    Driver,
    Ambiguous,
    Rejected,
    Stuck(Vec<Stuck>),
    NoBackup,
}

fn value_text(key: Key, value: i32) -> String {
    match (key.is_switch(), value) {
        (true, 0) => t!("gpuSettings.off").into_owned(),
        (true, _) => t!("gpuSettings.on").into_owned(),
        _ => value.to_string(),
    }
}

fn stuck_text(items: &[Stuck]) -> String {
    let items: Vec<_> = items
        .iter()
        .map(|item| {
            format!(
                "{} → {} ({})",
                item.key.title(),
                value_text(item.key, item.value),
                item.gpu
            )
        })
        .collect();
    t!("gpuSettings.stuck", items = items.join("; ")).into_owned()
}

impl From<Failure> for crate::error::AppError {
    fn from(failure: Failure) -> Self {
        Self::Msg(failure.message())
    }
}

impl Failure {
    pub(super) fn message(&self) -> String {
        match self {
            Self::Game => t!("gpuSettings.game").into_owned(),
            Self::Backup => t!("gpuSettings.backup").into_owned(),
            Self::Changed => t!("gpuSettings.changed").into_owned(),
            Self::Driver => t!("gpuSettings.driver").into_owned(),
            Self::Ambiguous => t!("gpuSettings.ambiguous").into_owned(),
            Self::Rejected => t!("gpuSettings.rejected").into_owned(),
            Self::Stuck(items) => stuck_text(items),
            Self::NoBackup => t!("gpuSettings.noBackup").into_owned(),
        }
    }
}

/// Same rule as `gpuFamily` in `graphics-driver-settings.ts`: the card has Anti-Lag 2 (RDNA).
pub(super) fn has_anti_lag_2(name: &str) -> bool {
    [
        r"(?i)\bRX\s*[5679]\d{3}(?:\D|$)",
        r"(?i)\bRadeon\b.*\b(610M|660M|680M|740M|760M|780M|840M|860M|880M|890M|80[56]0S)\b",
    ]
    .iter()
    .any(|pattern| Regex::new(pattern).is_ok_and(|regex| regex.is_match(name)))
}

/// Only rows with a single recommendation: Chill off, and driver Anti-Lag off where Anti-Lag 2 exists.
fn recommended(name: &str, values: &Values) -> Vec<Change> {
    let anti_lag = has_anti_lag_2(name).then_some(Key::AntiLag);
    anti_lag
        .into_iter()
        .chain([Key::Chill])
        .filter(|key| values.get(key) == Some(&1))
        .map(|setting| Change {
            setting,
            from: 1,
            to: 0,
        })
        .collect()
}

fn gpus(driver: &impl Driver) -> Result<Vec<Gpu>, Failure> {
    let gpus = driver.gpus().map_err(|_| Failure::Driver)?;
    let ids: BTreeSet<_> = gpus.iter().map(|gpu| gpu.id.as_str()).collect();
    if ids.len() != gpus.len() {
        return Err(Failure::Ambiguous);
    }
    Ok(gpus)
}

/// Read only. A card that can't be read is left out, unless that would look like "nothing to change".
pub(super) fn plan(driver: &impl Driver) -> Result<Vec<GpuPlan>, Failure> {
    let mut plans = Vec::new();
    let mut unreadable = false;
    for gpu in gpus(driver)? {
        let Ok(values) = driver.read(&gpu.id) else {
            unreadable = true;
            continue;
        };
        let changes = recommended(&gpu.name, &values);
        if !changes.is_empty() {
            plans.push(GpuPlan {
                id: gpu.id,
                name: gpu.name,
                changes,
            });
        }
    }
    if plans.is_empty() && unreadable {
        return Err(Failure::Driver);
    }
    Ok(plans)
}

impl Backups {
    fn load(path: &Path) -> Result<Self, Failure> {
        crate::safety::ensure_path_allowed(&path.to_string_lossy()).map_err(|_| Failure::Backup)?;
        let backups: Self = match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| Failure::Backup)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err(Failure::Backup),
        };
        let valid = backups.gpus.values().all(|entry| {
            !entry.before.is_empty()
                && [&entry.before, &entry.after]
                    .into_iter()
                    .flatten()
                    .all(|(key, value)| !key.is_switch() || (0..=1).contains(value))
        });
        valid.then_some(backups).ok_or(Failure::Backup)
    }

    fn save(&self, path: &Path) -> Result<(), Failure> {
        let tmp = crate::util::json_tmp(path);
        for file in [path, &tmp] {
            crate::safety::ensure_path_allowed(&file.to_string_lossy()).map_err(|_| Failure::Backup)?;
        }
        let write = || -> Result<(), Box<dyn std::error::Error>> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            crate::util::write_atomic(path, &serde_json::to_vec_pretty(self)?)?;
            Ok(())
        };
        write().map_err(|_| Failure::Backup)
    }
}

/// Keys of `wanted` that `now` doesn't match.
fn differences(wanted: &Values, now: &Values) -> Vec<Key> {
    wanted
        .iter()
        .filter(|(key, value)| match now.get(key) {
            Some(current) => current != *value,
            None => key.is_switch(),
        })
        .map(|(key, _)| *key)
        .collect()
}

/// Writes until the card matches `wanted`: switches off, then on, then values. Two passes, because the
/// driver turns mutually exclusive features off on its own. Returns what still differs.
fn put_back(driver: &impl Driver, id: &str, wanted: &Values) -> Vec<Key> {
    for _ in 0..2 {
        let Ok(now) = driver.read(id) else { break };
        let mut keys = differences(wanted, &now);
        if keys.is_empty() {
            return keys;
        }
        keys.sort_by_key(|key| (!key.is_switch(), wanted[key]));
        for key in keys {
            // The read below is what decides whether it worked.
            let _ = driver.write(id, key, wanted[&key]);
        }
    }
    driver
        .read(id)
        .map_or_else(|_| wanted.keys().copied().collect(), |now| differences(wanted, &now))
}

fn stuck(name: &str, wanted: &Values, keys: Vec<Key>) -> impl Iterator<Item = Stuck> {
    keys.into_iter().map(move |key| Stuck {
        gpu: name.into(),
        key,
        value: wanted[&key],
    })
}

struct Job {
    plan: GpuPlan,
    /// The card as it was right before this apply.
    current: Values,
    wanted: Values,
}

fn both_enabled(values: &Values) -> bool {
    values.get(&Key::AntiLag) == Some(&1) && values.get(&Key::Chill) == Some(&1)
}

/// Mantém os valores anteriores que ainda correspondem ao que o FreeBoost aplicou.
fn merge(old: Option<&Entry>, name: &str, current: &Values, wanted: &Values) -> Entry {
    let mut before = current.clone();
    if let Some(old) = old {
        for (key, original) in &old.before {
            let ours = old.after.get(key).is_some_and(|applied| applied != original);
            // Also covers a setting that can't be read right now.
            if ours && current.get(key).is_none_or(|now| old.after.get(key) == Some(now)) {
                before.insert(*key, *original);
            }
        }
        // Quando a mescla cria uma combinação impossível, mantém o par gravado no backup.
        if both_enabled(&before)
            && !both_enabled(&old.before)
            && let (Some(&anti_lag), Some(&chill)) = (old.before.get(&Key::AntiLag), old.before.get(&Key::Chill))
        {
            before.insert(Key::AntiLag, anti_lag);
            before.insert(Key::Chill, chill);
        }
    }
    Entry {
        name: name.into(),
        before,
        after: wanted.clone(),
    }
}

/// `confirmed` is what the person saw. `running` must answer true when unsure.
pub(super) fn apply(
    driver: &impl Driver,
    path: &Path,
    confirmed: &[GpuPlan],
    running: &impl Fn() -> bool,
) -> Result<(), Failure> {
    if running() {
        return Err(Failure::Game);
    }
    let old = Backups::load(path)?;
    let fresh = plan(driver)?;
    if fresh.is_empty() || fresh != confirmed {
        return Err(Failure::Changed);
    }
    let mut jobs = Vec::new();
    let mut backups = old.clone();
    for plan in fresh {
        let current = driver.read(&plan.id).map_err(|_| Failure::Driver)?;
        let mut wanted = current.clone();
        for change in &plan.changes {
            if wanted.insert(change.setting, change.to) != Some(change.from) {
                return Err(Failure::Changed);
            }
        }
        let entry = merge(old.gpus.get(&plan.id), &plan.name, &current, &wanted);
        backups.gpus.insert(plan.id.clone(), entry);
        jobs.push(Job { plan, current, wanted });
    }
    // Saved before the first write, so a crash in the middle can still be reverted.
    backups.save(path)?;

    let mut failure = None;
    let mut touched = 0;
    for job in &jobs {
        if running() {
            failure = Some(Failure::Game);
            break;
        }
        touched += 1;
        let accepted = job
            .plan
            .changes
            .iter()
            .all(|change| driver.write(&job.plan.id, change.setting, change.to).is_ok());
        let confirmed = accepted
            && driver
                .read(&job.plan.id)
                .is_ok_and(|now| differences(&job.wanted, &now).is_empty());
        if !confirmed {
            failure = Some(Failure::Rejected);
            break;
        }
    }
    let Some(failure) = failure else { return Ok(()) };

    let mut left = Vec::new();
    let mut kept = old.clone();
    for job in &jobs[..touched] {
        let keys = put_back(driver, &job.plan.id, &job.current);
        if keys.is_empty() {
            continue;
        }
        left.extend(stuck(&job.plan.name, &job.current, keys));
        // Remember what is there now, so Revert can try again.
        let mut entry = backups.gpus[&job.plan.id].clone();
        if let Ok(now) = driver.read(&job.plan.id) {
            entry.after = now;
        }
        kept.gpus.insert(job.plan.id.clone(), entry);
    }
    let saved = kept.save(path);
    if left.is_empty() {
        saved.and(Err(failure))
    } else {
        Err(Failure::Stuck(left))
    }
}

pub(super) fn revert(driver: &impl Driver, path: &Path, running: &impl Fn() -> bool) -> Result<ActionResult, Failure> {
    if running() {
        return Err(Failure::Game);
    }
    let mut backups = Backups::load(path)?;
    if backups.gpus.is_empty() {
        return Err(Failure::NoBackup);
    }
    let cards = gpus(driver)?;
    let mut ok = true;
    let mut restored = false;
    let mut notes = Vec::new();
    let mut kept = Vec::new();
    for (id, entry) in backups.gpus.clone() {
        if !cards.iter().any(|card| card.id == id) {
            ok = false;
            notes.push(t!("gpuSettings.missing", gpu = entry.name).into_owned());
            continue;
        }
        let Ok(current) = driver.read(&id) else {
            ok = false;
            notes.push(format!("{}: {}", entry.name, Failure::Driver.message()));
            continue;
        };
        let mut wanted = current.clone();
        for (key, original) in &entry.before {
            let applied = entry.after.get(key);
            if applied == Some(original) {
                continue;
            }
            match current.get(key) {
                Some(now) if Some(now) == applied => {
                    wanted.insert(*key, *original);
                }
                Some(now) if now == original => {}
                _ => kept.push(format!("{} ({})", key.title(), entry.name)),
            }
        }
        // Backups antigos podem pedir os dois recursos ligados. Mantém o que já estiver
        // ligado ou prioriza Anti-Lag quando nenhum deles estiver ativo.
        let incompatible = if both_enabled(&entry.before) && both_enabled(&wanted) {
            let key = if current.get(&Key::Chill) == Some(&1) {
                Key::AntiLag
            } else {
                Key::Chill
            };
            wanted.insert(key, 0);
            Some(key)
        } else {
            None
        };
        if wanted != current {
            if running() {
                return Err(Failure::Game);
            }
            if put_back(driver, &id, &wanted).is_empty() {
                restored |= incompatible.is_none();
            } else {
                ok = false;
                // Never leave a setting the person chose changed: go back to how it was.
                let keys = put_back(driver, &id, &current);
                if keys.is_empty() {
                    notes.push(t!("gpuSettings.revertRejected", gpu = entry.name).into_owned());
                } else {
                    notes.push(stuck_text(&stuck(&entry.name, &current, keys).collect::<Vec<_>>()));
                    if let (Ok(now), Some(saved)) = (driver.read(&id), backups.gpus.get_mut(&id)) {
                        saved.after = now;
                    }
                }
                continue;
            }
        }
        if let Some(key) = incompatible {
            ok = false;
            notes.push(
                t!(
                    "gpuSettings.revertIncompatible",
                    gpu = entry.name,
                    setting = key.title()
                )
                .into_owned(),
            );
        }
        backups.gpus.remove(&id);
    }
    if backups.save(path).is_err() {
        ok = false;
        notes.push(t!("gpuSettings.backupAfterRevert").into_owned());
    }
    if !kept.is_empty() {
        notes.push(t!("gpuSettings.kept", items = kept.join("; ")).into_owned());
    }
    if restored && ok {
        notes.insert(0, t!("gpuSettings.reverted").into_owned());
    } else if notes.is_empty() {
        notes.push(t!("gpuSettings.alreadyReverted").into_owned());
    }
    let message = notes.join(" ");
    Ok(if ok {
        ActionResult::ok(message)
    } else {
        ActionResult::fail(message)
    })
}

/// Whether there is anything saved. A damaged file counts, so it is reported.
pub(super) fn has_backup(path: &Path) -> bool {
    Backups::load(path).map_or(true, |backups| !backups.gpus.is_empty())
}

/// Reads only the backup file.
pub(super) fn backup_list(path: &Path) -> Result<Vec<BackupInfo>, Failure> {
    let infos = Backups::load(path)?.gpus.into_values().map(|entry| {
        let changes = entry
            .before
            .iter()
            .filter(|(key, _)| key.is_switch())
            .filter_map(|(&setting, &to)| {
                let from = *entry.after.get(&setting)?;
                (from != to).then_some(Change { setting, from, to })
            })
            .collect();
        BackupInfo {
            name: entry.name,
            changes,
        }
    });
    Ok(infos.collect())
}

#[cfg(test)]
mod tests;
