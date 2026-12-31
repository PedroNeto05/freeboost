//! Full CS2 benchmark with Quick, Detailed, and Maximum levels.
//! Shares the classic benchmark's launch, VProf and safety gates.
mod analysis;
mod frames;
mod recovery;
mod telemetry;

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

pub(crate) use analysis::Report;

use super::{
    CANCEL, Cs2BenchStop, Ordering, Phase, ROUNDS, RunGuard, Runner, StopKind, StopResult, blockers, blocking,
    capturable_fps, ensure_unblocked, kv, launch, locate, present_benchmark_end, probe, procs, read_config, screen,
    settle_pending_fps, state, verify_video_target, video, write_config_checked,
};
use crate::error::{AppError, AppResult};

const PROGRESS: &str = "cs2bench://full-progress";
const RESTORED: &str = "cs2bench://full-restored";
const CORE_CONFIGS: usize = 3;
const SAVED_REPORT_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Quick,
    Detailed,
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Normal,
    Light,
    Heavy,
    NativeLow,
    LowHigh,
    MediumLow,
    MediumHigh,
    HeavyNoMsaa,
    HeavyLowShadows,
    HeavyLowShaders,
    HeavyLowTextures,
    HeavyLowParticles,
    HeavyLowAo,
}

/// Configs 8..=13 of Maximum: Heavy with one graphics setting group lowered to Light at a time.
pub(super) const SETTING_GROUPS: &[(Stage, &[&str])] = &[
    (Stage::HeavyNoMsaa, &["setting.msaa_samples"]),
    (
        Stage::HeavyLowShadows,
        &["setting.videocfg_shadow_quality", "setting.videocfg_dynamic_shadows"],
    ),
    (Stage::HeavyLowShaders, &["setting.shaderquality"]),
    (Stage::HeavyLowTextures, &["setting.videocfg_texture_detail"]),
    (Stage::HeavyLowParticles, &["setting.videocfg_particle_detail"]),
    (Stage::HeavyLowAo, &["setting.videocfg_ao_detail"]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanLevelSummary {
    pub configs: u32,
    pub rounds: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSummary {
    pub quick: PlanLevelSummary,
    pub detailed: PlanLevelSummary,
    pub maximum: PlanLevelSummary,
}

#[derive(Default)]
struct Control {
    running: bool,
    exiting: bool,
}

static CONTROL: Mutex<Control> = Mutex::new(Control {
    running: false,
    exiting: false,
});
static FINISHED: Condvar = Condvar::new();

fn control() -> MutexGuard<'static, Control> {
    CONTROL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn running() -> bool {
    control().running
}

struct ActiveRun(Option<RunGuard>);

impl ActiveRun {
    fn start() -> AppResult<Self> {
        let mut control = control();
        if control.exiting {
            return Err(AppError::Cancelled);
        }
        let guard = RunGuard::acquire()?;
        control.running = true;
        Ok(Self(Some(guard)))
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        let mut control = control();
        self.0.take();
        control.running = false;
        FINISHED.notify_all();
    }
}

/// Prevents the display from turning off or Windows from sleeping while the benchmark runs.
/// Per-thread Win32 state: acquired and dropped on the benchmark worker thread.
struct KeepAwake(PhantomData<*const ()>);

impl KeepAwake {
    fn acquire() -> Self {
        use windows::Win32::System::Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        // SAFETY: per-thread Win32 power execution flags; cleared on drop on the same thread.
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
        Self(PhantomData)
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        use windows::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
        // SAFETY: restores normal sleep/display-off behavior for the calling thread.
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

pub(crate) fn cancel_on_exit() {
    let mut control = control();
    control.exiting = true;
    if control.running {
        CANCEL.store(true, Ordering::SeqCst);
        drop(
            FINISHED
                .wait_while(control, |c| c.running)
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    stage: Stage,
    /// Current round number across the whole plan (1..=total_rounds).
    round: u32,
    /// Total rounds in the plan (grows by 1 whenever an extra round runs).
    total_rounds: u32,
    phase: Phase,
    elapsed_seconds: u64,
    needs_focus: bool,
}

pub(super) struct ProgressContext {
    app: AppHandle,
    started: Instant,
    stage: Stage,
    round: u32,
    total_rounds: u32,
    last_emit: Cell<Option<Instant>>,
}

impl ProgressContext {
    pub(super) fn emit_waiting(&self, phase: Phase) {
        if self
            .last_emit
            .get()
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            self.emit(phase);
        }
    }

    pub(super) fn emit(&self, phase: Phase) {
        self.emit_with_focus(phase, false);
    }

    pub(super) fn emit_with_focus(&self, phase: Phase, needs_focus: bool) {
        self.last_emit.set(Some(Instant::now()));
        let _ = self.app.emit(
            PROGRESS,
            Progress {
                stage: self.stage,
                round: self.round,
                total_rounds: self.total_rounds,
                phase,
                elapsed_seconds: self.started.elapsed().as_secs(),
                needs_focus,
            },
        );
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedReport {
    version: u32,
    report: analysis::Report,
}

impl SavedReport {
    fn into_report(self) -> Option<analysis::Report> {
        if self.version != SAVED_REPORT_VERSION {
            return None;
        }
        let mut report = self.report;
        report.monitor = analysis::assess_monitor(&report.stages, report.monitor_hz);
        Some(report)
    }
}

pub(super) fn load_saved_report() -> Option<analysis::Report> {
    state::load_full_report::<SavedReport>()?.into_report()
}

fn save_saved_report(report: &analysis::Report) {
    let saved = SavedReport {
        version: SAVED_REPORT_VERSION,
        report: report.clone(),
    };
    if let Err(e) = state::save_full_report(&saved) {
        eprintln!("cs2bench full: couldn't save report: {e}");
    }
}

pub(super) fn pending() -> bool {
    recovery::path().try_exists().unwrap_or(true)
}

pub(super) fn ensure_restored() -> AppResult<()> {
    if pending() {
        return Err(AppError::Msg(t!("cs2bench.full.restorePending").into_owned()));
    }
    Ok(())
}

pub(crate) fn recover_on_startup(app: &AppHandle) {
    while pending() {
        if control().exiting {
            return;
        }
        if let Some(_guard) = RunGuard::acquire_quiet() {
            match recovery::when_closed() {
                Ok(true) => {
                    let _ = app.emit(RESTORED, ());
                    return;
                }
                Ok(false) => {}
                Err(e) => {
                    eprintln!("cs2bench full: {e}");
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[tauri::command]
pub(crate) async fn cs2bench_full_restore(app: AppHandle) -> AppResult<()> {
    blocking(move || {
        let _guard = RunGuard::acquire()?;
        recovery::recover(false)?;
        let _ = app.emit(RESTORED, ());
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) fn cs2bench_full_cancel() {
    let control = control();
    if control.running {
        CANCEL.store(true, Ordering::SeqCst);
    }
}

#[derive(Serialize)]
pub(crate) struct FullBenchStop {
    #[serde(flatten)]
    stop: Cs2BenchStop,
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<Box<analysis::Report>>,
}

#[tauri::command]
pub(crate) async fn cs2bench_full_run(
    app: AppHandle,
    video_target: String,
    level: Option<Level>,
) -> Result<analysis::Report, FullBenchStop> {
    let guard = ActiveRun::start().map_err(|e| FullBenchStop {
        stop: e.into(),
        report: None,
    })?;
    let level = level.unwrap_or(Level::Quick);
    let handle = app.clone();
    let outcome = blocking(move || {
        let _guard = guard;
        run(handle, &video_target, level)
    })
    .await;
    let outcome = outcome.unwrap_or_else(|stop| PlanOutcome {
        report: None,
        error: Some(stop),
    });
    if outcome.error.as_ref().is_none_or(Cs2BenchStop::should_announce) {
        present_benchmark_end(&app);
    }
    match (outcome.report, outcome.error) {
        (report, Some(stop)) => Err(FullBenchStop {
            stop,
            report: report.map(Box::new),
        }),
        (Some(report), None) => Ok(report),
        (None, None) => unreachable!("completed plan always produces a report"),
    }
}

fn unavailable_mode() -> AppError {
    AppError::Msg(t!("cs2bench.full.displayUnavailable").into_owned())
}

type Edits = Vec<(&'static str, String)>;

fn preset(display: &screen::Screen, size: screen::Size, high: bool) -> AppResult<Edits> {
    use screen::{DisplayMode, ScreenEdit};

    let changing_size = (display.width, display.height) != (size.width, size.height);
    let edit = if changing_size {
        // Windowed fullscreen may ignore a requested size. Use exclusive fullscreen when necessary.
        let mode = display
            .resolutions
            .iter()
            .find(|r| (r.width, r.height) == (size.width, size.height))
            .ok_or_else(unavailable_mode)?;
        let current_rate = display.refresh_rate.as_ref();
        let rate = mode
            .rates
            .iter()
            .find(|r| current_rate.is_some_and(|c| (c.hz - r.hz).abs() < screen::SAME_RATE))
            .or_else(|| mode.rates.first())
            .ok_or_else(unavailable_mode)?;
        ScreenEdit {
            display_mode: (display.display_mode != DisplayMode::Fullscreen).then_some(DisplayMode::Fullscreen),
            resolution: Some(size),
            refresh_rate: Some(rate.value.clone()),
        }
    } else {
        ScreenEdit::default()
    };
    let mut edits = screen::edits_for(display, &edit).ok_or_else(unavailable_mode)?;
    edits.extend(video::benchmark_quality(high).map(|(k, v)| (k, v.to_owned())));
    Ok(edits)
}

fn base_resolutions(display: &screen::Screen) -> AppResult<(screen::Size, screen::Size)> {
    let native = display.native_resolution.ok_or_else(unavailable_mode)?;
    let light = if display.width <= 1280 && display.height <= 768 {
        screen::Size {
            width: display.width,
            height: display.height,
        }
    } else {
        display
            .resolutions
            .iter()
            .filter(|r| r.width <= native.width && r.height <= native.height && r.width <= 1280 && r.height <= 768)
            .max_by_key(|r| ((r.width, r.height) == (1024, 768), r.width * r.height))
            .map(|r| screen::Size {
                width: r.width,
                height: r.height,
            })
            .ok_or_else(unavailable_mode)?
    };
    Ok((light, native))
}

fn pixels(size: screen::Size) -> u64 {
    u64::from(size.width) * u64::from(size.height)
}

/// 1280x960 if supported and strictly between low and native; otherwise the supported mode
/// strictly between low and native whose pixel count is closest to 1280x960.
fn intermediate_resolution(
    display: &screen::Screen,
    light: screen::Size,
    native: screen::Size,
) -> Option<screen::Size> {
    const TARGET_W: u32 = 1280;
    const TARGET_H: u32 = 960;
    const TARGET_PX: u64 = TARGET_W as u64 * TARGET_H as u64;

    let low_px = pixels(light);
    let native_px = pixels(native);
    if low_px >= native_px {
        return None;
    }
    display
        .resolutions
        .iter()
        .filter(|r| {
            let px = u64::from(r.width) * u64::from(r.height);
            r.width <= native.width && r.height <= native.height && px > low_px && px < native_px
        })
        .min_by_key(|r| {
            let px = u64::from(r.width) * u64::from(r.height);
            (
                (r.width, r.height) != (TARGET_W, TARGET_H),
                px.abs_diff(TARGET_PX),
                std::cmp::Reverse(px),
                std::cmp::Reverse(r.width),
            )
        })
        .map(|r| screen::Size {
            width: r.width,
            height: r.height,
        })
}

fn heavy_minus(heavy: &Edits, keys: &[&str]) -> Edits {
    let low: Vec<(&'static str, &'static str)> = video::benchmark_quality(false).collect();
    heavy
        .iter()
        .map(|(k, v)| {
            if keys.contains(k)
                && let Some((_, low_val)) = low.iter().find(|(lk, _)| lk == k)
            {
                (*k, (*low_val).to_owned())
            } else {
                (*k, v.clone())
            }
        })
        .collect()
}

struct PlanStep {
    stage: Stage,
    edits: Edits,
}

struct Plan {
    steps: Vec<PlanStep>,
    /// Extra configs whose resulting video file matched an earlier config in `steps`.
    aliases: Vec<(Stage, Stage)>,
    normal_is_light: bool,
}

impl Plan {
    fn watched_video_keys(&self) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = vec![
            "VendorID",
            "DeviceID",
            "setting.mat_vsync",
            "setting.r_low_latency",
            "setting.monitor_index",
        ];
        for step in &self.steps {
            for &(key, _) in &step.edits {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        keys
    }
}

fn build_plan(video_text: &str, display: &screen::Screen, level: Level) -> AppResult<Plan> {
    let (light_size, native_size) = base_resolutions(display)?;
    let normal_edits = Vec::new();
    let light_edits = preset(display, light_size, false)?;
    let heavy_edits = preset(display, native_size, true)?;

    let normal_video = temporary_video(video_text, &normal_edits)?;
    let light_video = temporary_video(video_text, &light_edits)?;
    let heavy_video = temporary_video(video_text, &heavy_edits)?;
    let normal_is_light = light_video == video_text;

    let mut steps = vec![
        PlanStep {
            stage: Stage::Normal,
            edits: normal_edits,
        },
        PlanStep {
            stage: Stage::Light,
            edits: light_edits,
        },
        PlanStep {
            stage: Stage::Heavy,
            edits: heavy_edits.clone(),
        },
    ];
    let mut seen = vec![
        (Stage::Normal, normal_video),
        (Stage::Light, light_video),
        (Stage::Heavy, heavy_video),
    ];
    let mut aliases = Vec::new();

    let mut add_if_unique = |stage: Stage, edits: Edits| -> AppResult<()> {
        let rendered = temporary_video(video_text, &edits)?;
        if let Some((existing, _)) = seen.iter().find(|(_, text)| *text == rendered) {
            aliases.push((stage, *existing));
        } else {
            seen.push((stage, rendered));
            steps.push(PlanStep { stage, edits });
        }
        Ok(())
    };

    let medium_size = if matches!(level, Level::Detailed | Level::Maximum) {
        add_if_unique(Stage::NativeLow, preset(display, native_size, false)?)?;
        add_if_unique(Stage::LowHigh, preset(display, light_size, true)?)?;
        let medium = intermediate_resolution(display, light_size, native_size);
        if let Some(med) = medium {
            add_if_unique(Stage::MediumLow, preset(display, med, false)?)?;
        }
        medium
    } else {
        None
    };

    if level == Level::Maximum {
        if let Some(med) = medium_size {
            add_if_unique(Stage::MediumHigh, preset(display, med, true)?)?;
        }
        for &(stage, keys) in SETTING_GROUPS {
            add_if_unique(stage, heavy_minus(&heavy_edits, keys))?;
        }
    }

    Ok(Plan {
        steps,
        aliases,
        normal_is_light,
    })
}

pub(super) fn plan_summary(video_text: &str, display: &screen::Screen) -> Option<PlanSummary> {
    let count = |level| {
        let plan = build_plan(video_text, display, level).ok()?;
        let configs = plan.steps.len() as u32;
        Some(PlanLevelSummary {
            configs,
            rounds: configs * ROUNDS,
        })
    };
    Some(PlanSummary {
        quick: count(Level::Quick)?,
        detailed: count(Level::Detailed)?,
        maximum: count(Level::Maximum)?,
    })
}

fn temporary_video(current: &str, edits: &Edits) -> AppResult<String> {
    for &(key, _) in edits {
        if kv::values(current, key).count() > 1 {
            return Err(AppError::Msg(t!("cs2bench.full.ambiguousConfig").into_owned()));
        }
    }
    let edits: Vec<_> = edits.iter().map(|(key, value)| (*key, value.as_str())).collect();
    Ok(kv::set_values(current, &edits, true))
}

fn config_changed(
    initial_video: &str,
    current_video: &str,
    initial_convars: &str,
    current_convars: &str,
    watched_keys: &[&str],
) -> bool {
    watched_keys
        .iter()
        .any(|key| !kv::values(initial_video, key).eq(kv::values(current_video, key)))
        || !kv::values(initial_convars, super::convars::FPS_MAX)
            .eq(kv::values(current_convars, super::convars::FPS_MAX))
}

/// O vídeo gravado para a rodada (`journal.temporary_video`), para o relatório.
fn round_config(text: &str) -> analysis::Config {
    analysis::Config {
        screen: crate::safety::CS2_SCREEN_KEYS
            .iter()
            .all(|key| kv::values(text, key).count() == 1)
            .then(|| screen::read(text, |_| Default::default()))
            .flatten(),
        settings: video::recorded_settings(text)
            .into_iter()
            .map(|setting| analysis::Setting {
                key: setting.key,
                value: setting.value,
            })
            .collect(),
    }
}

#[derive(Serialize)]
pub(crate) struct SettingLabel {
    key: String,
    label: String,
    value: Option<String>,
}

/// Rótulos no idioma atual para as configurações de cada rodada do relatório.
#[tauri::command]
pub(crate) fn cs2bench_full_labels(rounds: Vec<Vec<analysis::Setting>>) -> Vec<Vec<SettingLabel>> {
    let label = |setting: analysis::Setting| {
        let shown = video::VideoChange {
            key: setting.key,
            label: String::new(),
            from: None,
            to: setting.value.clone().unwrap_or_default(),
        }
        .localized();
        SettingLabel {
            key: shown.key,
            label: shown.label,
            value: setting.value.map(|_| shown.to),
        }
    };
    rounds
        .into_iter()
        .map(|settings| settings.into_iter().map(label).collect())
        .collect()
}

fn round(
    runner: &Runner,
    paths: &locate::Paths,
    round: u32,
    adapter: Option<(u32, u32)>,
) -> AppResult<launch::Attempt<analysis::Round>> {
    let mut readings = Vec::new();
    let mut sampler = None;
    let mut capture = None;
    let mut capture_start_attempted = false;
    let attempt = launch::run_round_observed(
        runner,
        &paths.steam_exe,
        &paths.console_log,
        state::Stage::Before,
        round,
        frames::qpc,
        |map, pid, tick, stamp| {
            let waiting = tick == launch::Tick::Wait;
            runner.check_cancel()?;
            if let Some(pid) = pid {
                if !capture_start_attempted && waiting && map.vprof_start.is_none() {
                    capture = frames::Frames::start(pid);
                }
                capture_start_attempted = true;
            } else {
                capture = None;
            }
            let active = waiting && map.vprof_active;
            if matches!(tick, launch::Tick::Failed(_))
                || capture
                    .as_mut()
                    .is_some_and(|capture| capture.observe(stamp, active, map.vprof_start).is_none())
            {
                capture = None;
            }
            if active {
                let Some(pid) = pid else {
                    return Err(AppError::Msg(t!("cs2bench.round.gameChanged").into_owned()));
                };
                // Recheck processes at each driver call.
                let blocked = Cell::new(false);
                let allowed = || {
                    let safe = runner.check_cancel().is_ok()
                        && frames::Frames::allow_sample(capture.as_ref(), &procs::snapshot(), pid);
                    blocked.set(blocked.get() || !safe);
                    safe && !blocked.get()
                };
                let sample = sampler
                    .get_or_insert_with(|| telemetry::Sampler::open(adapter, &allowed))
                    .sample(&allowed);
                runner.check_cancel()?;
                if blocked.get() {
                    return Err(AppError::Msg(t!("cs2bench.round.gameChanged").into_owned()));
                }
                readings.push(sample);
            } else {
                sampler = None;
            }
            Ok(())
        },
    )?;
    let fps = match attempt {
        launch::Attempt::Done(fps) => fps,
        launch::Attempt::Interrupted(why) => return Ok(launch::Attempt::Interrupted(why)),
    };
    // ETW starts draining as soon as measurement ends, while the game settles and closes.
    let extrema = capture.and_then(|capture| capture.finish(runner.game_pid.get()?, fps.avg_fps));
    let mut summary = analysis::summarize(fps, &readings);
    summary.set_extrema(extrema);
    Ok(launch::Attempt::Done(summary))
}

fn restore_round<T>(runner: &Runner, result: AppResult<T>) -> StopResult<T> {
    finish_round(
        result,
        || {
            recovery::mark_round_finished()?;
            if launch::close_game_for_cleanup(runner) == launch::CleanupClose::Closed {
                Ok(())
            } else {
                Err(AppError::Msg(t!("cs2bench.round.stillOpen").into_owned()))
            }
        },
        || {
            runner.full_progress.as_ref().unwrap().emit(Phase::Finishing);
            recovery::recover(true)
        },
    )
}

fn finish_round<T>(
    result: AppResult<T>,
    close: impl FnOnce() -> AppResult<()>,
    restore: impl FnOnce() -> AppResult<()>,
) -> StopResult<T> {
    let cleanup = if result.is_ok() {
        restore()
    } else {
        close().and_then(|()| restore())
    };
    if let Err(e) = cleanup {
        let note = t!("cs2bench.full.restorePending");
        return Err(match result {
            Err(AppError::Cancelled) => Cs2BenchStop::new(StopKind::CancelledPending, format!("{note} {e}")),
            Err(other) => Cs2BenchStop::new(StopKind::Failed, format!("{other} {note} {e}")),
            Ok(_) => Cs2BenchStop::new(StopKind::Failed, format!("{note} {e}")),
        });
    }
    result.map_err(Into::into)
}

struct PlanOutcome {
    report: Option<analysis::Report>,
    error: Option<Cs2BenchStop>,
}

fn execute_plan(
    level: Level,
    plan: &Plan,
    monitor_hz: Option<f64>,
    finished_at: impl FnOnce() -> u64,
    mut run_one: impl FnMut(&PlanStep, u32, u32, u32) -> StopResult<analysis::Round>,
) -> PlanOutcome {
    let planned_configs = plan.steps.len();
    let mut total_rounds = plan.steps.len() as u32 * ROUNDS;
    let mut global_round = 0u32;
    let mut results = Vec::new();
    let mut stopped: Option<Cs2BenchStop> = None;

    'plan: for step in &plan.steps {
        let mut rounds = Vec::new();
        let mut target_rounds = ROUNDS;
        let mut stage_round = 1u32;
        while stage_round <= target_rounds {
            global_round += 1;
            match run_one(step, stage_round, global_round, total_rounds) {
                Ok(done) => {
                    rounds.push(done);
                    if rounds.len() == ROUNDS as usize && !analysis::pair_consistent(&rounds[0], &rounds[1]) {
                        target_rounds += 1;
                        total_rounds += 1;
                    }
                    stage_round += 1;
                }
                Err(stop) => {
                    stopped = Some(stop);
                    break 'plan;
                }
            }
        }
        results.push(analysis::stage(step.stage, rounds));
    }

    match stopped {
        None => PlanOutcome {
            report: Some(analysis::report(analysis::ReportInput {
                level,
                stages: results,
                aliases: &plan.aliases,
                normal_is_light: plan.normal_is_light,
                partial: false,
                planned_configs,
                monitor_hz,
                finished_at: finished_at(),
            })),
            error: None,
        },
        Some(stop) if results.len() < CORE_CONFIGS => PlanOutcome {
            report: None,
            error: Some(stop),
        },
        Some(stop) => {
            eprintln!("cs2bench full: stopped early: {stop:?}");
            let partial_report = analysis::report(analysis::ReportInput {
                level,
                stages: results,
                aliases: &plan.aliases,
                normal_is_light: plan.normal_is_light,
                partial: true,
                planned_configs,
                monitor_hz,
                finished_at: finished_at(),
            });
            PlanOutcome {
                report: Some(partial_report),
                error: Some(stop),
            }
        }
    }
}

struct RunContext<'a> {
    app: &'a AppHandle,
    paths: &'a locate::Paths,
    video_path: &'a str,
    convars_path: &'a str,
    initial_video: &'a str,
    initial_convars: &'a str,
    watched_keys: &'a [&'static str],
    version: Option<u64>,
    adapter: Option<(u32, u32)>,
    started: Instant,
}

impl RunContext<'_> {
    fn execute_round(
        &self,
        step: &PlanStep,
        stage_round: u32,
        global_round: u32,
        total_rounds: u32,
    ) -> StopResult<analysis::Round> {
        launch::retry_round(
            || self.execute_attempt(step, stage_round, global_round, total_rounds),
            |why| Cs2BenchStop::new(StopKind::RoundInterrupted, why.message()),
        )
    }

    fn execute_attempt(
        &self,
        step: &PlanStep,
        stage_round: u32,
        global_round: u32,
        total_rounds: u32,
    ) -> StopResult<launch::Attempt<analysis::Round>> {
        let runner = Runner::new_full(ProgressContext {
            app: self.app.clone(),
            started: self.started,
            stage: step.stage,
            round: global_round,
            total_rounds,
            last_emit: Cell::new(None),
        });
        let progress = runner.full_progress.as_ref().unwrap();
        progress.emit(Phase::Preparing);
        runner.check_cancel()?;
        let snap = procs::snapshot();
        procs::anti_cheat_clear(&snap)?;
        if let Some(why) = launch::round_blocker(&snap, locate::steam_pid().is_some()) {
            return Err(AppError::Msg(why).into());
        }
        let check_account = || {
            if self.paths.active_user.is_some() && self.paths.active_user == locate::active_user() {
                Ok(())
            } else {
                Err(AppError::Msg(t!("cs2bench.videoApply.accountChanged").into_owned()))
            }
        };
        check_account()?;
        if locate::map_dir(&self.paths.workshop_dirs).is_none()
            || locate::map_version(&self.paths.workshop_dirs) != self.version
        {
            return Err(AppError::Msg(t!("cs2bench.full.mapChanged").into_owned()).into());
        }
        let before_video = read_config(self.video_path)?;
        let before_convars = read_config(self.convars_path)?;
        if config_changed(
            self.initial_video,
            &before_video,
            self.initial_convars,
            &before_convars,
            self.watched_keys,
        ) {
            return Err(AppError::Msg(t!("cs2bench.full.configChanged").into_owned()).into());
        }
        let fps = capturable_fps(&before_convars)?;
        if kv::values(&before_convars, super::convars::FPS_MAX).count() > 1 {
            return Err(AppError::Msg(t!("cs2bench.full.ambiguousConfig").into_owned()).into());
        }
        let temporary = temporary_video(&before_video, &step.edits)?;
        let journal = recovery::Journal::new(
            self.video_path.to_owned(),
            self.convars_path.to_owned(),
            before_video,
            temporary,
            before_convars,
            fps,
        );
        journal.save(&recovery::path())?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write_config_checked(self.video_path, &journal.before_video, &journal.temporary_video, || {
                runner.check_cancel()?;
                check_account()?;
                procs::anti_cheat_clear(&procs::snapshot())
            })?;
            check_account()?;
            round(&runner, self.paths, stage_round, self.adapter)
        }))
        .unwrap_or_else(|_| Err(AppError::Msg(t!("cs2bench.full.interrupted").into_owned())));
        let mut attempt = restore_round(&runner, result)?;
        if let launch::Attempt::Done(done) = &mut attempt {
            done.config = round_config(&journal.temporary_video);
        } else {
            runner.check_cancel()?;
        }
        Ok(attempt)
    }
}

fn run(app: AppHandle, target: &str, level: Level) -> StopResult<PlanOutcome> {
    ensure_restored()?;
    if state::load_state().is_some() {
        return Err(AppError::Msg(t!("cs2bench.alreadyPending").into_owned()).into());
    }
    let paths = locate::locate().ok_or_else(|| AppError::Msg(t!("cs2bench.cs2NotFound").into_owned()))?;
    ensure_unblocked(&blockers(&probe(Some(&paths))))?;
    procs::anti_cheat_clear(&procs::snapshot())?;
    let (Some(video_path), Some(convars_path)) = (paths.video(), paths.machine_convars()) else {
        return Err(AppError::Msg(t!("cs2bench.configNotFound").into_owned()).into());
    };
    verify_video_target(&video_path, Some(target))?;
    settle_pending_fps(Some(&paths), &video_path)?;
    let video_path = video_path.to_string_lossy().into_owned();
    let convars_path = convars_path.to_string_lossy().into_owned();
    let video = read_config(&video_path)?;
    let display = screen::read(&video, screen::monitor_modes).ok_or_else(unavailable_mode)?;
    let monitor_hz = display.effective_refresh_hz();
    let adapter = kv::get_value(&video, "VendorID")
        .and_then(|v| v.parse().ok())
        .zip(kv::get_value(&video, "DeviceID").and_then(|v| v.parse().ok()));
    let plan = build_plan(&video, &display, level)?;
    let watched_keys = plan.watched_video_keys();
    let version = locate::map_version(&paths.workshop_dirs);
    let original_convars = read_config(&convars_path)?;
    let _keep_awake = KeepAwake::acquire();
    let ctx = RunContext {
        app: &app,
        paths: &paths,
        video_path: &video_path,
        convars_path: &convars_path,
        initial_video: &video,
        initial_convars: &original_convars,
        watched_keys: &watched_keys,
        version,
        adapter,
        started: Instant::now(),
    };
    let outcome = execute_plan(
        level,
        &plan,
        monitor_hz,
        state::now_secs,
        |step, stage_round, global_round, total_rounds| {
            ctx.execute_round(step, stage_round, global_round, total_rounds)
        },
    );
    if let Some(ref rep) = outcome.report {
        save_saved_report(rep);
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::cs2bench::parse::VProfResult;
    use crate::safety::{CS2_SCREEN_KEYS, only_keys_changed};

    fn load_saved_report_at(path: &Path) -> Option<analysis::Report> {
        state::load_full_report_at::<SavedReport>(path)?.into_report()
    }

    fn save_saved_report_at(path: &Path, report: &analysis::Report) -> AppResult<()> {
        state::save_full_report_at(
            path,
            &SavedReport {
                version: SAVED_REPORT_VERSION,
                report: report.clone(),
            },
        )
    }

    fn video_with_size(width: u32, height: u32) -> String {
        let w = width.to_string();
        let h = height.to_string();
        kv::set_values(
            screen::tests::FILE,
            &[
                ("setting.defaultres", w.as_str()),
                ("setting.defaultresheight", h.as_str()),
            ],
            false,
        )
    }

    fn fake_round(avg: f64, p1: f64, gpu: f64, video_text: &str) -> analysis::Round {
        analysis::Round {
            config: round_config(video_text),
            fps: VProfResult {
                avg_fps: avg,
                p1_fps: p1,
                frames: Some(10_000),
            },
            max_fps: None,
            min_fps: None,
            discarded: false,
            reading: analysis::Reading {
                gpu_percent: Some(gpu),
                cpu_percent: Some(30.0),
                cpu_threads: vec![80.0, 20.0],
                ram_free: Some(2.0 * analysis::LOW_FREE_BYTES),
                committed: Some(16.0 * analysis::LOW_FREE_BYTES),
                page_reads: Some(0.0),
                vram_percent: Some(60.0),
                gpu_clock: Some(2000.0),
                gpu_temperature: Some(70.0),
                ..Default::default()
            },
            samples: 120,
            paging_with_low_ram: false,
            hot_clock_drop: false,
            peak_thread: Some(80.0),
        }
    }

    #[test]
    fn full_gates_fail_closed_for_missing_information_and_active_anti_cheats() {
        crate::anticheat::DIAGNOSTIC_SERVICE_QUERY_FORBIDDEN.with(|forbidden| forbidden.set(true));
        let steam = (1, "steam.exe".to_owned());
        assert!(procs::anti_cheat_clear(std::slice::from_ref(&steam)).is_ok());
        assert!(procs::anti_cheat_clear(&[]).is_err());
        for ac in [
            "faceitservice.exe",
            "GCAC.exe",
            "vgc.exe",
            "EasyAntiCheat.exe",
            "BEService.exe",
        ] {
            assert!(
                procs::anti_cheat_clear(&[steam.clone(), (2, ac.to_owned())]).is_err(),
                "{ac}"
            );
        }
        crate::anticheat::DIAGNOSTIC_SERVICE_QUERY_FORBIDDEN.with(|forbidden| forbidden.set(false));
    }

    #[test]
    fn each_round_reports_the_video_written_for_it() {
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Quick).unwrap();
        let report = |step: &PlanStep| round_config(&temporary_video(initial, &step.edits).unwrap());
        let [normal, light, heavy] = [report(&plan.steps[0]), report(&plan.steps[1]), report(&plan.steps[2])];
        let size = |c: &analysis::Config| c.screen.as_ref().map(|s| (s.width, s.height));
        assert_eq!(size(&normal), Some((1280, 960)));
        assert_eq!(size(&light), Some((1024, 768)));
        assert_eq!(size(&heavy), Some((1920, 1080)));
        let msaa = |c: &analysis::Config| {
            let found = c.settings.iter().find(|s| s.key == "setting.msaa_samples").unwrap();
            found.value.clone()
        };
        assert_eq!(msaa(&normal), None, "ausente no arquivo: nada é inventado");
        assert_eq!(msaa(&light).as_deref(), Some("0"));
        assert_eq!(msaa(&heavy).as_deref(), Some("8"));
        let labels = cs2bench_full_labels(vec![normal.settings, heavy.settings]);
        let shown = |round: usize| {
            let found = labels[round].iter().find(|s| s.key == "setting.msaa_samples").unwrap();
            (found.label.as_str(), found.value.as_deref())
        };
        assert_eq!(shown(0), ("Anti-Aliasing Mode (MSAA)", None));
        assert_eq!(shown(1), ("Anti-Aliasing Mode (MSAA)", Some("8x MSAA")));
    }

    #[test]
    fn every_maximum_stage_records_settings_that_can_be_applied() {
        let user_video = kv::set_values(
            &screen::tests::windowed_file(),
            &[
                ("VendorID", "4318"),
                ("setting.mat_vsync", "1"),
                ("setting.r_low_latency", "2"),
                ("setting.msaa_samples", "0"),
                ("setting.r_csgo_cmaa_enable", "1"),
                ("setting.videocfg_shadow_quality", "2"),
                ("setting.videocfg_dynamic_shadows", "1"),
                ("setting.videocfg_texture_detail", "1"),
                ("setting.r_texturefilteringquality", "4"),
                ("setting.shaderquality", "1"),
                ("setting.videocfg_particle_detail", "2"),
                ("setting.videocfg_ao_detail", "2"),
                ("setting.videocfg_hdr_detail", "-1"),
                ("setting.videocfg_fsr_detail", "2"),
                ("setting.videocfg_parallax_detail", "1"),
            ],
            true,
        );
        for (name, initial) in [("example", screen::tests::FILE), ("user", user_video.as_str())] {
            let display = screen::read(initial, screen::tests::modes).unwrap();
            let plan = build_plan(initial, &display, Level::Maximum).unwrap();
            assert_eq!(plan.steps.len(), 13, "{name}");
            for step in &plan.steps {
                let text = temporary_video(initial, &step.edits).unwrap();
                let config = round_config(&text);
                let saved = config.screen.unwrap();
                let round: crate::cs2bench::RoundVideo = serde_json::from_value(serde_json::json!({
                    "screen": {
                        "displayMode": saved.display_mode,
                        "width": saved.width,
                        "height": saved.height,
                        "aspect": saved.aspect,
                        "refreshRate": saved.refresh_rate.map_or_else(|| "0/0".into(), |rate| rate.value),
                    },
                    "settings": config.settings,
                }))
                .unwrap();
                assert!(
                    video::round_edits(initial, &round.settings).is_some(),
                    "{name}: {:?} graphics",
                    step.stage
                );
                assert!(
                    screen::round_edits(&display, &round.screen).is_some(),
                    "{name}: {:?} screen",
                    step.stage
                );
            }
        }
    }

    #[test]
    fn stages_use_only_the_expected_graphics_and_screen_keys() {
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Maximum).unwrap();
        let keys: Vec<_> = video::benchmark_quality(false)
            .map(|(k, _)| k)
            .chain(CS2_SCREEN_KEYS.iter().copied())
            .collect();
        assert_eq!(temporary_video(initial, &plan.steps[0].edits).unwrap(), initial);
        for step in &plan.steps {
            let rendered = temporary_video(initial, &step.edits).unwrap();
            assert!(only_keys_changed(initial, &rendered, &keys), "{:?}", step.stage);
        }
        let l = temporary_video(initial, &plan.steps[1].edits).unwrap();
        let h = temporary_video(initial, &plan.steps[2].edits).unwrap();
        assert_eq!(kv::get_value(&l, "setting.defaultres").as_deref(), Some("1024"));
        assert_eq!(kv::get_value(&h, "setting.defaultres").as_deref(), Some("1920"));
        assert_eq!(kv::get_value(&l, "setting.msaa_samples").as_deref(), Some("0"));
        assert_eq!(kv::get_value(&h, "setting.msaa_samples").as_deref(), Some("8"));
        let display = screen::read(&l, screen::tests::modes).unwrap();
        let light_plan = build_plan(&l, &display, Level::Quick).unwrap();
        assert!(light_plan.normal_is_light);
        assert_eq!(light_plan.steps.len(), 3, "normal_is_light keeps the 3 quick stages");
        assert_eq!(temporary_video(&l, &light_plan.steps[1].edits).unwrap(), l);
    }

    #[test]
    fn plan_levels_order_counts_and_deduplication_across_monitors() {
        // 1920x1080 with 1280x960 and 1024x768 -> full 3 / 6 / 13 configs.
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let summary = plan_summary(initial, &display).unwrap();
        assert_eq!(summary.quick, PlanLevelSummary { configs: 3, rounds: 6 });
        assert_eq!(summary.detailed, PlanLevelSummary { configs: 6, rounds: 12 });
        assert_eq!(
            summary.maximum,
            PlanLevelSummary {
                configs: 13,
                rounds: 26
            }
        );

        let max = build_plan(initial, &display, Level::Maximum).unwrap();
        let stages: Vec<_> = max.steps.iter().map(|s| s.stage).collect();
        assert_eq!(
            stages,
            vec![
                Stage::Normal,
                Stage::Light,
                Stage::Heavy,
                Stage::NativeLow,
                Stage::LowHigh,
                Stage::MediumLow,
                Stage::MediumHigh,
                Stage::HeavyNoMsaa,
                Stage::HeavyLowShadows,
                Stage::HeavyLowShaders,
                Stage::HeavyLowTextures,
                Stage::HeavyLowParticles,
                Stage::HeavyLowAo,
            ]
        );
        // No duplicate video files among configs 4..13 or against earlier configs.
        let rendered: Vec<_> = max
            .steps
            .iter()
            .map(|s| temporary_video(initial, &s.edits).unwrap())
            .collect();
        for i in 0..rendered.len() {
            for j in (i + 1)..rendered.len() {
                assert_ne!(rendered[i], rendered[j], "duplicate between {i} and {j}");
            }
        }

        // 1366x768 laptop with 1280x720 and 1024x768 -> intermediate picks 1280x720.
        let laptop_video = video_with_size(1366, 768);
        let laptop = screen::read(&laptop_video, |_| {
            screen::tests::mode_list(&[(1366, 768), (1280, 720), (1024, 768)], Some((1366, 768)))
        })
        .unwrap();
        let laptop_plan = build_plan(&laptop_video, &laptop, Level::Detailed).unwrap();
        assert_eq!(laptop_plan.steps.len(), 6);
        let med = temporary_video(&laptop_video, &laptop_plan.steps[5].edits).unwrap();
        assert_eq!(kv::get_value(&med, "setting.defaultres").as_deref(), Some("1280"));
        assert_eq!(kv::get_value(&med, "setting.defaultresheight").as_deref(), Some("720"));

        // 1366x768 laptop with NO intermediate resolution (only 1366x768 and 1024x768).
        let no_mid = screen::read(&laptop_video, |_| {
            screen::tests::mode_list(&[(1366, 768), (1024, 768)], Some((1366, 768)))
        })
        .unwrap();
        let no_mid_summary = plan_summary(&laptop_video, &no_mid).unwrap();
        assert_eq!(no_mid_summary.quick, PlanLevelSummary { configs: 3, rounds: 6 });
        assert_eq!(no_mid_summary.detailed, PlanLevelSummary { configs: 5, rounds: 10 });
        assert_eq!(
            no_mid_summary.maximum,
            PlanLevelSummary {
                configs: 11,
                rounds: 22
            }
        );

        // 1024x768 monitor (low == native): NativeLow == Light, LowHigh == Heavy, no medium -> 3 / 3 / 9.
        let small_video = video_with_size(1024, 768);
        let small = screen::read(&small_video, |_| {
            screen::tests::mode_list(&[(1024, 768)], Some((1024, 768)))
        })
        .unwrap();
        let small_summary = plan_summary(&small_video, &small).unwrap();
        assert_eq!(small_summary.quick, PlanLevelSummary { configs: 3, rounds: 6 });
        assert_eq!(small_summary.detailed, PlanLevelSummary { configs: 3, rounds: 6 });
        assert_eq!(small_summary.maximum, PlanLevelSummary { configs: 9, rounds: 18 });

        // 1280x960 native monitor with 1152x864 and 1024x768 -> 1280x960 is native, so intermediate picks 1152x864.
        let crt_video = video_with_size(1280, 960);
        let crt = screen::read(&crt_video, |_| {
            screen::tests::mode_list(&[(1280, 960), (1152, 864), (1024, 768)], Some((1280, 960)))
        })
        .unwrap();
        let crt_plan = build_plan(&crt_video, &crt, Level::Detailed).unwrap();
        let crt_med = temporary_video(&crt_video, &crt_plan.steps[5].edits).unwrap();
        assert_eq!(kv::get_value(&crt_med, "setting.defaultres").as_deref(), Some("1152"));
        assert_eq!(
            kv::get_value(&crt_med, "setting.defaultresheight").as_deref(),
            Some("864")
        );

        // 2560x1440 monitor without 1280x960 -> picks mode closest in pixels to 1280x960 (1280x1024).
        let qhd_video = video_with_size(2560, 1440);
        let qhd = screen::read(&qhd_video, |_| {
            screen::tests::mode_list(
                &[(2560, 1440), (1920, 1080), (1600, 900), (1280, 1024), (1024, 768)],
                Some((2560, 1440)),
            )
        })
        .unwrap();
        let qhd_plan = build_plan(&qhd_video, &qhd, Level::Detailed).unwrap();
        let qhd_med = temporary_video(&qhd_video, &qhd_plan.steps[5].edits).unwrap();
        assert_eq!(kv::get_value(&qhd_med, "setting.defaultres").as_deref(), Some("1280"));
        assert_eq!(
            kv::get_value(&qhd_med, "setting.defaultresheight").as_deref(),
            Some("1024")
        );

        // 3440x1440 ultrawide with 1280x960 -> prefers 1280x960.
        let uw_video = video_with_size(3440, 1440);
        let uw = screen::read(&uw_video, |_| {
            screen::tests::mode_list(
                &[(3440, 1440), (2560, 1080), (1920, 1080), (1280, 960), (1024, 768)],
                Some((3440, 1440)),
            )
        })
        .unwrap();
        let uw_plan = build_plan(&uw_video, &uw, Level::Maximum).unwrap();
        assert_eq!(uw_plan.steps.len(), 13);
        let uw_med = temporary_video(&uw_video, &uw_plan.steps[5].edits).unwrap();
        assert_eq!(kv::get_value(&uw_med, "setting.defaultres").as_deref(), Some("1280"));
        assert_eq!(
            kv::get_value(&uw_med, "setting.defaultresheight").as_deref(),
            Some("960")
        );

        // Normal identical to NativeLow -> NativeLow is removed from steps and aliased to Normal.
        let native_low_video = temporary_video(initial, &max.steps[3].edits).unwrap();
        let nl_display = screen::read(&native_low_video, screen::tests::modes).unwrap();
        let nl_plan = build_plan(&native_low_video, &nl_display, Level::Detailed).unwrap();
        assert!(!nl_plan.steps.iter().any(|s| s.stage == Stage::NativeLow));
        assert!(nl_plan.aliases.contains(&(Stage::NativeLow, Stage::Normal)));
    }

    #[test]
    fn configs_8_to_13_differ_from_heavy_only_in_their_own_setting() {
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Maximum).unwrap();
        let heavy_step = plan.steps.iter().find(|s| s.stage == Stage::Heavy).unwrap();
        let heavy_text = temporary_video(initial, &heavy_step.edits).unwrap();
        let low_map: Vec<_> = video::benchmark_quality(false).collect();
        let high_map: Vec<_> = video::benchmark_quality(true).collect();

        for &(stage, group_keys) in SETTING_GROUPS {
            let step = plan.steps.iter().find(|s| s.stage == stage).unwrap();
            let text = temporary_video(initial, &step.edits).unwrap();
            assert_ne!(text, heavy_text, "{stage:?} must differ from Heavy");
            assert!(
                only_keys_changed(&heavy_text, &text, group_keys),
                "{stage:?} altered keys outside {group_keys:?}"
            );
            for &key in group_keys {
                let expected = low_map.iter().find(|(k, _)| *k == key).unwrap().1;
                assert_eq!(kv::get_value(&text, key).as_deref(), Some(expected), "{stage:?}:{key}");
            }
            for &(key, high_val) in &high_map {
                if !group_keys.contains(&key) {
                    assert_eq!(kv::get_value(&text, key).as_deref(), Some(high_val), "{stage:?}:{key}");
                }
            }
        }
    }

    #[test]
    fn config_change_check_covers_every_key_in_the_plan_and_fps_max() {
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Maximum).unwrap();
        let watched = plan.watched_video_keys();
        let convars = super::super::convars::tests::FILE;

        assert!(!config_changed(initial, initial, convars, convars, &watched));
        for step in &plan.steps {
            for &(key, _) in &step.edits {
                assert!(watched.contains(&key), "missing watched key {key}");
                let mutated = kv::set_values(initial, &[(key, "99")], true);
                assert!(
                    config_changed(initial, &mutated, convars, convars, &watched),
                    "undetected change on {key}"
                );
            }
        }
        let mutated_fps = kv::set_values(convars, &[("fps_max", "240")], false);
        assert!(config_changed(initial, initial, convars, &mutated_fps, &watched));
    }

    #[test]
    fn execute_plan_runs_extra_round_adjusts_total_and_delivers_partial_report_after_core() {
        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Detailed).unwrap();

        // 1) Normal varies on round 1 vs 2 -> triggers 3rd round, total_rounds grows 12 -> 13,
        //    then cancels on config 5 (LowHigh) -> partial report with 4 completed configs!
        let mut observed_totals = Vec::new();
        let outcome = execute_plan(
            Level::Detailed,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_000_000,
            |step, stage_round, global_round, total_rounds| {
                observed_totals.push((step.stage, stage_round, global_round, total_rounds));
                if step.stage == Stage::LowHigh {
                    return Err(AppError::Cancelled.into());
                }
                let text = temporary_video(initial, &step.edits).unwrap();
                let (avg, p1, gpu) = match (step.stage, stage_round) {
                    (Stage::Normal, 1) => (100.0, 40.0, 96.0),
                    (Stage::Normal, 2) => (140.0, 70.0, 97.0),
                    (Stage::Normal, 3) => (142.0, 71.0, 97.0),
                    (Stage::Light, _) => (210.0, 120.0, 65.0),
                    (Stage::Heavy, _) => (110.0, 55.0, 99.0),
                    (Stage::NativeLow, _) => (185.0, 148.0, 82.0),
                    _ => unreachable!(),
                };
                Ok(fake_round(avg, p1, gpu, &text))
            },
        );
        let stop = outcome.error.unwrap();
        assert_eq!(stop.kind, StopKind::Cancelled);
        assert!(!stop.should_announce());
        let rep = outcome.report.unwrap();
        assert!(rep.partial);
        assert_eq!(rep.planned_configs, 6);
        assert_eq!(rep.stages.len(), 4);
        assert_eq!(rep.stages[0].rounds.len(), 3);
        assert!(rep.stages[0].rounds[0].discarded);
        assert_eq!(rep.conclusion, analysis::Conclusion::Gpu);
        assert_eq!(rep.monitor.as_ref().unwrap().recommended_stage, Some(Stage::NativeLow));
        assert!(rep.crossover.as_ref().unwrap().graphics_tested);
        assert!(!rep.crossover.as_ref().unwrap().resolution_tested);
        // Round 3 of Normal saw total_rounds = 13 (adjusted immediately).
        assert_eq!(observed_totals[2], (Stage::Normal, 3, 3, 13));
        assert_eq!(observed_totals[3], (Stage::Light, 1, 4, 13));

        // 2) Cancel during first 3 configs (Light) -> no report, returns Cancelled error.
        let early = execute_plan(
            Level::Detailed,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_000_000,
            |step, _, _, _| {
                if step.stage == Stage::Light {
                    return Err(AppError::Cancelled.into());
                }
                let text = temporary_video(initial, &step.edits).unwrap();
                Ok(fake_round(140.0, 70.0, 97.0, &text))
            },
        );
        assert!(early.report.is_none());
        assert_eq!(early.error.unwrap().kind, StopKind::Cancelled);

        // 3) Failure after first 3 configs with pending restore -> returns BOTH saved partial report AND error.
        let pending_err = execute_plan(
            Level::Detailed,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_000_000,
            |step, _, _, _| {
                if step.stage == Stage::NativeLow {
                    return Err(Cs2BenchStop::new(StopKind::CancelledPending, "restore pending"));
                }
                let text = temporary_video(initial, &step.edits).unwrap();
                Ok(fake_round(140.0, 70.0, 97.0, &text))
            },
        );
        assert!(pending_err.report.as_ref().unwrap().partial);
        assert_eq!(pending_err.error.unwrap().kind, StopKind::CancelledPending);

        let interrupted = execute_plan(
            Level::Detailed,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_000_000,
            |step, _, _, _| {
                if step.stage == Stage::NativeLow {
                    return Err(Cs2BenchStop::new(
                        StopKind::RoundInterrupted,
                        launch::Interruption::LostFocus.message(),
                    ));
                }
                let text = temporary_video(initial, &step.edits).unwrap();
                Ok(fake_round(140.0, 70.0, 97.0, &text))
            },
        );
        assert!(interrupted.report.unwrap().partial);
        assert_eq!(interrupted.error.unwrap().kind, StopKind::RoundInterrupted);
    }

    #[test]
    fn saved_report_persists_atomically_and_ignores_corrupt_or_old_versions() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("full-report-save");
        let path = dir.join("full-report.json");
        assert_eq!(load_saved_report_at(&path), None);

        let initial = screen::tests::FILE;
        let display = screen::read(initial, screen::tests::modes).unwrap();
        let plan = build_plan(initial, &display, Level::Quick).unwrap();
        let rep = execute_plan(
            Level::Quick,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_123_456,
            |step, stage_round, _, _| {
                let text = temporary_video(initial, &step.edits).unwrap();
                let (avg, p1, gpu) = match (step.stage, stage_round) {
                    (Stage::Normal, 1) => (295.9, 140.8, 96.0),
                    (Stage::Normal, 2) => (240.0, 180.0, 96.0),
                    (Stage::Normal, 3) => (298.4, 143.5, 96.0),
                    (Stage::Light, _) => (260.0, 180.0, 65.0),
                    _ => (120.0, 80.0, 99.0),
                };
                let mut round = fake_round(avg, p1, gpu, &text);
                if step.stage == Stage::Normal && stage_round > 1 {
                    round.set_extrema(Some(frames::Fps {
                        max_fps: 300 + stage_round,
                        min_fps: 120 + stage_round,
                    }));
                }
                Ok(round)
            },
        )
        .report
        .unwrap();
        save_saved_report_at(&path, &rep).unwrap();
        let loaded = load_saved_report_at(&path).unwrap();
        // Working fields only used by the verdict are not saved: compare what the screen receives.
        let report_json = serde_json::to_value(&rep).unwrap();
        assert_eq!(serde_json::to_value(&loaded).unwrap(), report_json);
        // Exact Cs2FullBenchMonitorAssessment shape consumed by the frontend.
        assert_eq!(
            report_json["monitor"],
            serde_json::json!({
                "rating": "headroom", "hz": 144.0, "targetAvg": 180.0, "targetP1": 144.0, "recommendedStage": null
            })
        );
        let mut legacy = serde_json::json!({ "version": 2, "report": report_json });
        legacy["report"]["monitor"] = serde_json::json!({ "rating": "dips", "hz": 144.0, "recommendedStage": "light" });
        std::fs::write(&path, legacy.to_string()).unwrap();
        assert_eq!(load_saved_report_at(&path), Some(loaded.clone()));
        let normal = &loaded.stages[0].rounds;
        assert_eq!((normal[0].max_fps, normal[0].min_fps), (None, None));
        assert!(normal[1].discarded);
        assert_eq!((normal[1].max_fps, normal[1].min_fps), (Some(302.0), Some(122.0)));
        assert_eq!((normal[2].max_fps, normal[2].min_fps), (Some(303.0), Some(123.0)));
        assert_eq!(loaded.finished_at, 1_760_123_456);
        assert!(!crate::util::json_tmp(&path).exists());

        // An early-cancelled run produces no report, so the previously saved report stays untouched.
        let cancelled = execute_plan(
            Level::Quick,
            &plan,
            display.effective_refresh_hz(),
            || 1_760_999_999,
            |_, _, _, _| Err(AppError::Cancelled.into()),
        );
        if let Some(ref newer) = cancelled.report {
            save_saved_report_at(&path, newer).unwrap();
        }
        assert_eq!(load_saved_report_at(&path), Some(loaded));

        // Partial report replaces the saved report once generated.
        let partial = analysis::Report {
            partial: true,
            planned_configs: 6,
            finished_at: 1_760_200_000,
            ..rep.clone()
        };
        save_saved_report_at(&path, &partial).unwrap();
        let loaded_partial = load_saved_report_at(&path).unwrap();
        assert!(loaded_partial.partial);
        assert_eq!(loaded_partial.finished_at, 1_760_200_000);

        // Old version is ignored without error.
        let old = serde_json::json!({ "version": 1, "report": rep }).to_string();
        std::fs::write(&path, old).unwrap();
        assert_eq!(load_saved_report_at(&path), None);

        // Corrupt JSON is ignored without error.
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(load_saved_report_at(&path), None);
    }

    #[test]
    fn effective_refresh_rate_follows_display_mode_and_never_guesses() {
        // Exclusive fullscreen uses video file rate (144 Hz), ignoring Windows rate.
        let fs = screen::read(screen::tests::FILE, |_| screen::MonitorModes {
            current_refresh_hz: Some(60.0),
            ..screen::tests::modes(0)
        })
        .unwrap();
        assert_eq!(fs.effective_refresh_hz(), Some(144.0));

        // Windowed and borderless use Windows rate on the game's monitor.
        let windowed_text = screen::tests::windowed_file();
        let windowed = screen::read(&windowed_text, |_| screen::MonitorModes {
            current_refresh_hz: Some(240.0),
            ..screen::tests::modes(0)
        })
        .unwrap();
        assert_eq!(windowed.effective_refresh_hz(), Some(240.0));

        let borderless_text = kv::set_values(
            &windowed_text,
            &[("setting.coop_fullscreen", "1"), ("setting.nowindowborder", "1")],
            false,
        );
        let borderless = screen::read(&borderless_text, |_| screen::MonitorModes {
            current_refresh_hz: Some(360.0),
            ..screen::tests::modes(0)
        })
        .unwrap();
        assert_eq!(borderless.effective_refresh_hz(), Some(360.0));

        // Unknown Windows rate in windowed mode -> None, never guesses 60.
        let unknown = screen::read(&windowed_text, |_| screen::MonitorModes {
            current_refresh_hz: None,
            ..screen::tests::modes(0)
        })
        .unwrap();
        assert_eq!(unknown.effective_refresh_hz(), None);
    }
}
