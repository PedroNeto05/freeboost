use serde::{Deserialize, Serialize};

use super::{Level, SETTING_GROUPS, Stage};
use crate::cs2bench::parse::{VProfResult, average, delta_pct};
use crate::cs2bench::screen::Screen;

// Estimates for CS2's workshop map. These are heuristics, not hardware specifications.
const GPU_BUSY: f64 = 95.0;
const GPU_HAS_HEADROOM: f64 = 85.0;
const CLEAR_FPS_GAIN: f64 = 12.0;
const FPS_NOISE_PCT: f64 = 5.0;
const MAX_ROUND_SPREAD: f64 = 10.0;
const MAX_LOW_SPREAD: f64 = 20.0;
const CAP_SPREAD: f64 = 2.0;
const CAP_CPU_TOTAL: f64 = 70.0;
const CAP_CPU_THREAD: f64 = 85.0;
pub(super) const LOW_FREE_BYTES: f64 = 1024.0 * 1024.0 * 1024.0;
pub(super) const PAGE_READS_PER_SEC: f64 = 5.0;
const PRESSURE_SHARE: f64 = 0.10;
const VRAM_FULL: f64 = 95.0;
const LOW_RATIO_DROP: f64 = 20.0;
const HOT_EDGE_C: f64 = 85.0;
const HOT_SPOT_C: f64 = 100.0;
const CLOCK_DROP: f64 = 10.0;
pub(super) const MIN_SAMPLES: usize = 15;

// Single source of truth for monitor target thresholds.
pub(super) const MONITOR_AVG_MULTIPLIER: f64 = 1.25;
pub(super) const MONITOR_LOW_MULTIPLIER: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conclusion {
    Gpu,
    Cpu,
    Balanced,
    FpsCap,
    GpuUnderLoad,
    MissingTelemetry,
    Inconsistent,
    NoContrast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MonitorRating {
    /// Meets 1.25 x Hz average and 1.0 x Hz 1% low within the FPS noise tolerance.
    Headroom,
    /// Average reaches Hz within tolerance, but 1% low falls outside it.
    Dips,
    /// Average and 1% low reach Hz within tolerance, but average misses the headroom target.
    Tight,
    /// Average is below Hz by more than the FPS noise tolerance.
    Below,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorAssessment {
    pub rating: MonitorRating,
    pub hz: f64,
    pub target_avg: f64,
    pub target_p1: f64,
    pub recommended_stage: Option<Stage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crossover {
    pub resolution_tested: bool,
    pub resolution_delta_pct: Option<f64>,
    pub graphics_tested: bool,
    pub graphics_delta_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingImpact {
    pub stage: Stage,
    pub avg_delta_pct: Option<f64>,
    pub p1_delta_pct: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub gpu_percent: Option<f64>,
    pub gpu_temperature: Option<f64>,
    pub gpu_hotspot: Option<f64>,
    pub gpu_clock: Option<f64>,
    pub gpu_power: Option<f64>,
    pub vram_percent: Option<f64>,
    pub vram_used_bytes: Option<f64>,
    pub vram_total_bytes: Option<f64>,
    pub cpu_percent: Option<f64>,
    pub cpu_threads: Vec<f64>,
    pub ram_free: Option<f64>,
    pub committed: Option<f64>,
    pub page_reads: Option<f64>,
}

/// Uma linha do vídeo usado na rodada, em código: os rótulos são traduzidos só na hora de mostrar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    /// `None` = ausente ou repetida no arquivo.
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// `None` = a tela do arquivo não pôde ser lida.
    pub screen: Option<Screen>,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    #[serde(flatten)]
    pub config: Config,
    pub fps: VProfResult,
    /// Highest present count in a retained second, if the ETW capture is valid.
    #[serde(default)]
    pub max_fps: Option<f64>,
    /// Lowest present count in a retained second, if the ETW capture is valid.
    #[serde(default)]
    pub min_fps: Option<f64>,
    /// Excluded from stage averages after a 3rd round formed a more consistent pair.
    #[serde(default)]
    pub discarded: bool,
    pub reading: Reading,
    pub samples: usize,
    #[serde(skip)]
    pub paging_with_low_ram: bool,
    #[serde(skip)]
    pub hot_clock_drop: bool,
    #[serde(skip)]
    pub peak_thread: Option<f64>,
}

impl Round {
    pub(super) fn set_extrema(&mut self, extrema: Option<super::frames::Fps>) {
        self.max_fps = extrema.map(|fps| f64::from(fps.max_fps));
        self.min_fps = extrema.map(|fps| f64::from(fps.min_fps));
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageResult {
    pub stage: Stage,
    pub fps: VProfResult,
    pub rounds: Vec<Round>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub level: Level,
    pub finished_at: u64,
    pub partial: bool,
    pub planned_configs: usize,
    pub conclusion: Conclusion,
    pub inconsistent_stages: Vec<Stage>,
    pub monitor_hz: Option<f64>,
    // Derived from the saved stages and rate, including in reports with older thresholds.
    #[serde(skip_deserializing)]
    pub monitor: Option<MonitorAssessment>,
    pub stages: Vec<StageResult>,
    pub normal_is_light: bool,
    pub heavy_below_gpu_limit: Option<bool>,
    pub low_ram: Option<bool>,
    pub vram_full: Option<bool>,
    pub hot_gpu: Option<bool>,
    pub crossover: Option<Crossover>,
    pub setting_impacts: Vec<SettingImpact>,
}

pub(super) struct ReportInput<'a> {
    pub level: Level,
    pub stages: Vec<StageResult>,
    pub aliases: &'a [(Stage, Stage)],
    pub normal_is_light: bool,
    pub partial: bool,
    pub planned_configs: usize,
    pub monitor_hz: Option<f64>,
    pub finished_at: u64,
}

fn used_rounds(data: &StageResult) -> Vec<&Round> {
    data.rounds.iter().filter(|r| !r.discarded).collect()
}

fn metric(data: &StageResult, read: impl Fn(&Round) -> Option<f64>) -> Option<f64> {
    let used = used_rounds(data);
    let [first, second] = used.as_slice() else {
        return None;
    };
    Some((read(first)? + read(second)?) / 2.0)
}

fn gpu(data: &StageResult) -> Option<f64> {
    metric(data, |r| r.reading.gpu_percent)
}

fn spread(a: f64, b: f64) -> f64 {
    let hi = a.max(b);
    if !hi.is_finite() || hi <= 0.0 {
        return f64::INFINITY;
    }
    (a - b).abs() / hi * 100.0
}

fn change(before: f64, after: f64) -> f64 {
    (after - before) / before * 100.0
}

pub(super) fn pair_consistent(a: &Round, b: &Round) -> bool {
    a.fps.avg_fps.is_finite()
        && b.fps.avg_fps.is_finite()
        && a.fps.p1_fps.is_finite()
        && b.fps.p1_fps.is_finite()
        && a.fps.avg_fps > 0.0
        && b.fps.avg_fps > 0.0
        && a.fps.p1_fps > 0.0
        && b.fps.p1_fps > 0.0
        && spread(a.fps.avg_fps, b.fps.avg_fps) <= MAX_ROUND_SPREAD
        && spread(a.fps.p1_fps, b.fps.p1_fps) <= MAX_LOW_SPREAD
}

pub(super) fn consistent(data: &StageResult) -> bool {
    let used = used_rounds(data);
    let [a, b] = used.as_slice() else { return false };
    pair_consistent(a, b)
}

fn usable(data: &StageResult) -> bool {
    let used = used_rounds(data);
    !used.is_empty()
        && used.iter().all(|r| {
            let m = &r.reading;
            r.samples >= MIN_SAMPLES
                && r.fps.avg_fps > 0.0
                && r.fps.p1_fps > 0.0
                && m.gpu_percent.is_some()
                && m.cpu_percent.is_some()
                && r.peak_thread.is_some()
                && m.ram_free.is_some()
                && m.committed.is_some()
                && m.page_reads.is_some()
        })
}

fn cap(stages: &[&StageResult; 3]) -> bool {
    let rounds: Vec<&Round> = stages.iter().flat_map(|stage| used_rounds(stage)).collect();
    if rounds.is_empty() {
        return false;
    }
    let (min, max) = rounds.iter().fold((f64::INFINITY, 0_f64), |(min, max), r| {
        (min.min(r.fps.avg_fps), max.max(r.fps.avg_fps))
    });
    spread(min, max) <= CAP_SPREAD
        && rounds.iter().all(|r| {
            r.reading.gpu_percent.is_some_and(|x| x < GPU_HAS_HEADROOM)
                && r.reading.cpu_percent.is_some_and(|x| x < CAP_CPU_TOTAL)
                && r.peak_thread.is_some_and(|x| x < CAP_CPU_THREAD)
        })
}

fn conclusion(stages: &[&StageResult; 3], normal_is_light: bool) -> Conclusion {
    use Conclusion::*;
    if !stages.iter().all(|s| usable(s)) {
        return MissingTelemetry;
    }
    if !stages.iter().all(|s| consistent(s)) {
        return Inconsistent;
    }
    if cap(stages) {
        return FpsCap;
    }
    let [normal, light, heavy] = *stages;
    let (Some(a_gpu), Some(c_gpu)) = (gpu(normal), gpu(heavy)) else {
        return MissingTelemetry;
    };
    let gain = change(normal.fps.avg_fps, light.fps.avg_fps);
    if normal_is_light {
        if c_gpu >= GPU_BUSY && change(heavy.fps.avg_fps, normal.fps.avg_fps) >= CLEAR_FPS_GAIN {
            return GpuUnderLoad;
        }
        return NoContrast;
    }
    // Lighter graphics raising the FPS already points to the graphics card: it only must not have had headroom.
    if gain >= CLEAR_FPS_GAIN && a_gpu >= GPU_HAS_HEADROOM {
        Gpu
    } else if gain.abs() <= FPS_NOISE_PCT && a_gpu < GPU_HAS_HEADROOM {
        Cpu
    } else if (-FPS_NOISE_PCT..CLEAR_FPS_GAIN).contains(&gain) && a_gpu >= GPU_BUSY {
        Balanced
    } else {
        NoContrast
    }
}

fn clear_delta_pct(baseline: &StageResult, candidate: &StageResult, pick: impl Fn(&Round) -> f64) -> Option<f64> {
    if !consistent(baseline) || !consistent(candidate) {
        return None;
    }
    let base_used = used_rounds(baseline);
    let cand_used = used_rounds(candidate);
    let ([a1, a2], [b1, b2]) = (base_used.as_slice(), cand_used.as_slice()) else {
        return None;
    };
    let (av1, av2) = (pick(a1), pick(a2));
    let (bv1, bv2) = (pick(b1), pick(b2));
    if !av1.is_finite() || !av2.is_finite() || !bv1.is_finite() || !bv2.is_finite() {
        return None;
    }
    if av1 <= 0.0 || av2 <= 0.0 || bv1 <= 0.0 || bv2 <= 0.0 {
        return None;
    }
    let mean_a = (av1 + av2) / 2.0;
    let mean_b = (bv1 + bv2) / 2.0;
    if mean_a <= 0.0 {
        return None;
    }
    let (min_a, max_a) = (av1.min(av2), av1.max(av2));
    let (min_b, max_b) = (bv1.min(bv2), bv1.max(bv2));
    if !(min_b > max_a || max_b < min_a) {
        return None;
    }
    let noise = spread(av1, av2).max(spread(bv1, bv2));
    let raw_pct = change(mean_a, mean_b);
    if raw_pct.abs() <= noise {
        return None;
    }
    let pct = delta_pct(mean_a, mean_b);
    (pct != 0.0).then_some(pct)
}

fn setting_quality_fraction(key: &str, value: &str) -> Option<f64> {
    let v = value.trim();
    match key {
        "setting.msaa_samples" => match v {
            "0" => Some(0.0),
            "2" => Some(1.0 / 3.0),
            "4" => Some(2.0 / 3.0),
            "8" => Some(1.0),
            _ => None,
        },
        "setting.videocfg_shadow_quality" | "setting.videocfg_particle_detail" | "setting.videocfg_ao_detail" => {
            match v {
                "0" => Some(0.0),
                "1" => Some(1.0 / 3.0),
                "2" => Some(2.0 / 3.0),
                "3" => Some(1.0),
                _ => None,
            }
        }
        "setting.videocfg_dynamic_shadows" | "setting.shaderquality" | "setting.videocfg_parallax_detail" => match v {
            "0" => Some(0.0),
            "1" => Some(1.0),
            _ => None,
        },
        "setting.videocfg_texture_detail" => match v {
            "0" => Some(0.0),
            "1" => Some(0.5),
            "2" => Some(1.0),
            _ => None,
        },
        "setting.r_texturefilteringquality" => v.parse::<u8>().ok().filter(|&n| n <= 5).map(|n| f64::from(n) / 5.0),
        "setting.videocfg_hdr_detail" => match v {
            "3" => Some(0.0),
            "-1" => Some(1.0),
            _ => None,
        },
        _ => None,
    }
}

/// Quality rank derived purely from the tested configuration data: resolution pixels first,
/// then graphics quality score, breaking ties by higher measured FPS.
fn stage_quality_key(stage: &StageResult) -> (u64, f64, f64, f64) {
    let first = used_rounds(stage).into_iter().next();
    let pixels = first
        .and_then(|r| r.config.screen.as_ref())
        .map_or(0, |s| u64::from(s.width) * u64::from(s.height));
    let graphics: f64 = first.map_or(0.0, |r| {
        r.config
            .settings
            .iter()
            .filter_map(|s| setting_quality_fraction(&s.key, s.value.as_deref()?))
            .sum()
    });
    (pixels, graphics, stage.fps.avg_fps, stage.fps.p1_fps)
}

fn meets_target(fps: f64, target: f64) -> bool {
    fps >= target * (1.0 - FPS_NOISE_PCT / 100.0)
}

pub(super) fn assess_monitor(stages: &[StageResult], monitor_hz: Option<f64>) -> Option<MonitorAssessment> {
    let hz = monitor_hz.filter(|hz| hz.is_finite() && (10.0..=2000.0).contains(hz))?;
    let normal = stages.iter().find(|s| s.stage == Stage::Normal)?;
    if !consistent(normal) || normal.fps.avg_fps <= 0.0 || normal.fps.p1_fps <= 0.0 {
        return None;
    }
    let target_avg = MONITOR_AVG_MULTIPLIER * hz;
    let target_p1 = MONITOR_LOW_MULTIPLIER * hz;
    let meets_headroom =
        |fps: VProfResult| meets_target(fps.avg_fps, target_avg) && meets_target(fps.p1_fps, target_p1);
    let rating = if meets_headroom(normal.fps) {
        MonitorRating::Headroom
    } else if !meets_target(normal.fps.avg_fps, hz) {
        MonitorRating::Below
    } else if !meets_target(normal.fps.p1_fps, target_p1) {
        MonitorRating::Dips
    } else {
        MonitorRating::Tight
    };
    let recommended_stage = (rating != MonitorRating::Headroom)
        .then(|| {
            stages
                .iter()
                .filter(|s| consistent(s) && meets_headroom(s.fps))
                .max_by(|a, b| {
                    let (ap, ag, aa, al) = stage_quality_key(a);
                    let (bp, bg, ba, bl) = stage_quality_key(b);
                    ap.cmp(&bp)
                        .then_with(|| ag.total_cmp(&bg))
                        .then_with(|| aa.total_cmp(&ba))
                        .then_with(|| al.total_cmp(&bl))
                })
                .map(|s| s.stage)
        })
        .flatten();
    Some(MonitorAssessment {
        rating,
        hz,
        target_avg,
        target_p1,
        recommended_stage,
    })
}

fn resolve_stage<'a>(stages: &'a [StageResult], aliases: &[(Stage, Stage)], target: Stage) -> Option<&'a StageResult> {
    let effective = aliases
        .iter()
        .find(|(from, _)| *from == target)
        .map_or(target, |(_, to)| *to);
    stages.iter().find(|s| s.stage == effective)
}

pub(super) fn report(input: ReportInput<'_>) -> Report {
    let ReportInput {
        level,
        stages,
        aliases,
        normal_is_light,
        partial,
        planned_configs,
        monitor_hz,
        finished_at,
    } = input;
    let normal = stages
        .iter()
        .find(|s| s.stage == Stage::Normal)
        .expect("normal stage completed");
    let light = stages
        .iter()
        .find(|s| s.stage == Stage::Light)
        .expect("light stage completed");
    let heavy = stages
        .iter()
        .find(|s| s.stage == Stage::Heavy)
        .expect("heavy stage completed");
    let core = [normal, light, heavy];
    let verdict = conclusion(&core, normal_is_light);
    let inconsistent_stages = if verdict == Conclusion::Inconsistent {
        core.into_iter().filter(|s| !consistent(s)).map(|s| s.stage).collect()
    } else {
        Vec::new()
    };
    let stable = core.iter().all(|s| consistent(s));
    let heavy_below_gpu_limit = consistent(heavy).then(|| gpu(heavy).map(|x| x < GPU_BUSY)).flatten();
    let low_ram = (stable
        && core
            .iter()
            .flat_map(|s| used_rounds(s))
            .all(|r| r.reading.ram_free.is_some() && r.reading.page_reads.is_some()))
    .then(|| {
        core.iter()
            .any(|s| used_rounds(s).iter().all(|r| r.paging_with_low_ram))
    });
    let vram_full = (stable
        && [normal, heavy]
            .iter()
            .all(|s| metric(s, |r| r.reading.vram_percent).is_some()))
    .then(|| {
        let ratio = |s: &StageResult| s.fps.p1_fps / s.fps.avg_fps;
        [normal, heavy].iter().any(|s| {
            metric(s, |r| r.reading.vram_percent).is_some_and(|x| x >= VRAM_FULL)
                && change(ratio(light), ratio(s)) <= -LOW_RATIO_DROP
                && change(light.fps.p1_fps, s.fps.p1_fps) <= -LOW_RATIO_DROP
        })
    });
    let hot_gpu = (stable
        && core.iter().flat_map(|s| used_rounds(s)).all(|r| {
            r.reading.gpu_clock.is_some() && (r.reading.gpu_temperature.is_some() || r.reading.gpu_hotspot.is_some())
        }))
    .then(|| core.iter().any(|s| used_rounds(s).iter().all(|r| r.hot_clock_drop)));

    let monitor_hz = monitor_hz.filter(|hz| hz.is_finite() && (10.0..=2000.0).contains(hz));
    let monitor = assess_monitor(&stages, monitor_hz);

    let crossover = if level != Level::Quick {
        let res_stage = resolve_stage(&stages, aliases, Stage::LowHigh).filter(|s| s.stage != Stage::Heavy);
        let gfx_stage = resolve_stage(&stages, aliases, Stage::NativeLow).filter(|s| s.stage != Stage::Heavy);
        let resolution_tested = res_stage.is_some();
        let graphics_tested = gfx_stage.is_some();
        (resolution_tested || graphics_tested).then(|| Crossover {
            resolution_tested,
            resolution_delta_pct: res_stage.and_then(|s| clear_delta_pct(heavy, s, |r| r.fps.avg_fps)),
            graphics_tested,
            graphics_delta_pct: gfx_stage.and_then(|s| clear_delta_pct(heavy, s, |r| r.fps.avg_fps)),
        })
    } else {
        None
    };

    let mut setting_impacts = Vec::new();
    if level == Level::Maximum {
        for &(target, _) in SETTING_GROUPS {
            if let Some(cand) = resolve_stage(&stages, aliases, target).filter(|s| s.stage != Stage::Heavy) {
                setting_impacts.push(SettingImpact {
                    stage: target,
                    avg_delta_pct: clear_delta_pct(heavy, cand, |r| r.fps.avg_fps),
                    p1_delta_pct: clear_delta_pct(heavy, cand, |r| r.fps.p1_fps),
                });
            }
        }
        setting_impacts.sort_by(|a, b| {
            let rank = |s: &SettingImpact| match (s.avg_delta_pct, s.p1_delta_pct) {
                (Some(avg), p1) => (0u8, avg, p1.unwrap_or(f64::NEG_INFINITY)),
                (None, Some(p1)) => (1u8, p1, f64::NEG_INFINITY),
                (None, None) => (2u8, f64::NEG_INFINITY, f64::NEG_INFINITY),
            };
            let (ar, a1, a2) = rank(a);
            let (br, b1, b2) = rank(b);
            ar.cmp(&br)
                .then_with(|| b1.total_cmp(&a1))
                .then_with(|| b2.total_cmp(&a2))
        });
    }

    Report {
        level,
        finished_at,
        partial,
        planned_configs,
        conclusion: verdict,
        inconsistent_stages,
        monitor_hz,
        monitor,
        stages,
        normal_is_light,
        heavy_below_gpu_limit,
        low_ram,
        vram_full,
        hot_gpu,
        crossover,
        setting_impacts,
    }
}

pub(super) fn stage(stage: Stage, mut rounds: Vec<Round>) -> StageResult {
    for round in &mut rounds {
        round.discarded = false;
    }
    if rounds.len() == 3 {
        let best = [(0usize, 1usize), (0, 2), (1, 2)]
            .into_iter()
            .filter(|&(i, j)| pair_consistent(&rounds[i], &rounds[j]))
            .min_by(|&(i1, j1), &(i2, j2)| {
                let key = |i: usize, j: usize| {
                    (
                        spread(rounds[i].fps.avg_fps, rounds[j].fps.avg_fps),
                        spread(rounds[i].fps.p1_fps, rounds[j].fps.p1_fps),
                    )
                };
                let (a1, p1) = key(i1, j1);
                let (a2, p2) = key(i2, j2);
                a1.total_cmp(&a2).then_with(|| p1.total_cmp(&p2))
            });
        if let Some((i, j)) = best {
            let excluded = 3 - i - j;
            rounds[excluded].discarded = true;
        }
    }
    let used_fps: Vec<VProfResult> = rounds.iter().filter(|r| !r.discarded).map(|r| r.fps).collect();
    let fps = average(&used_fps).expect("at least one round completed");
    StageResult { stage, fps, rounds }
}

fn coverage(samples: &[Reading], read: impl Fn(&Reading) -> Option<f64>) -> Option<f64> {
    let (sum, n) = samples
        .iter()
        .filter_map(read)
        .fold((0.0, 0_usize), |(sum, n), x| (sum + x, n + 1));
    (n >= MIN_SAMPLES && n >= samples.len().div_ceil(2)).then_some(sum / n as f64)
}

fn loaded_clock(readings: &[Reading], hot: bool) -> Option<f64> {
    coverage(readings, |m| {
        (m.gpu_percent? >= GPU_BUSY
            && (!hot
                || m.gpu_temperature.is_some_and(|x| x >= HOT_EDGE_C)
                || m.gpu_hotspot.is_some_and(|x| x >= HOT_SPOT_C)))
        .then_some(m.gpu_clock?)
    })
}

pub(super) fn summarize(fps: VProfResult, samples: &[Reading]) -> Round {
    let mean_of = |read: fn(&Reading) -> Option<f64>| coverage(samples, read);
    let threads = samples.iter().map(|r| r.cpu_threads.len()).max().unwrap_or(0);
    let cpu_threads = (0..threads)
        .map(|i| coverage(samples, |r| r.cpu_threads.get(i).copied()))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    let peak_thread = coverage(samples, |r| r.cpu_threads.iter().copied().reduce(f64::max));
    let paging = samples
        .iter()
        .filter(|r| {
            r.ram_free.is_some_and(|x| x < LOW_FREE_BYTES) && r.page_reads.is_some_and(|x| x >= PAGE_READS_PER_SEC)
        })
        .count();
    let third = samples.len() / 3;
    let early = loaded_clock(&samples[..third], false);
    let late = loaded_clock(&samples[samples.len() - third..], true);
    Round {
        config: Config::default(),
        fps,
        max_fps: None,
        min_fps: None,
        discarded: false,
        reading: Reading {
            gpu_percent: mean_of(|r| r.gpu_percent),
            gpu_temperature: mean_of(|r| r.gpu_temperature),
            gpu_hotspot: mean_of(|r| r.gpu_hotspot),
            gpu_clock: mean_of(|r| r.gpu_clock),
            gpu_power: mean_of(|r| r.gpu_power),
            vram_percent: mean_of(|r| r.vram_percent),
            vram_used_bytes: mean_of(|r| r.vram_used_bytes),
            vram_total_bytes: mean_of(|r| r.vram_total_bytes),
            cpu_percent: mean_of(|r| r.cpu_percent),
            cpu_threads,
            ram_free: samples
                .iter()
                .filter_map(|r| r.ram_free)
                .min_by(f64::total_cmp)
                .filter(|_| mean_of(|r| r.ram_free).is_some()),
            committed: mean_of(|r| r.committed),
            page_reads: mean_of(|r| r.page_reads),
        },
        samples: samples.len(),
        paging_with_low_ram: samples.len() >= MIN_SAMPLES && paging as f64 / samples.len() as f64 >= PRESSURE_SHARE,
        hot_clock_drop: early
            .zip(late)
            .is_some_and(|(a, b)| a > 0.0 && change(a, b) <= -CLOCK_DROP),
        peak_thread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cs2bench::{kv, screen, video};

    fn make_round(avg: f64, low: f64, gpu: f64) -> Round {
        Round {
            config: Config::default(),
            fps: VProfResult {
                avg_fps: avg,
                p1_fps: low,
                frames: None,
            },
            max_fps: None,
            min_fps: None,
            discarded: false,
            reading: Reading {
                gpu_percent: Some(gpu),
                cpu_percent: Some(25.0),
                cpu_threads: vec![90.0, 10.0],
                ram_free: Some(2.0 * LOW_FREE_BYTES),
                committed: Some(16.0 * LOW_FREE_BYTES),
                page_reads: Some(0.0),
                vram_percent: Some(60.0),
                gpu_clock: Some(2000.0),
                gpu_temperature: Some(70.0),
                ..Default::default()
            },
            samples: 120,
            peak_thread: Some(90.0),
            paging_with_low_ram: false,
            hot_clock_drop: false,
        }
    }

    fn make(stage_id: Stage, avg: f64, low: f64, gpu: f64) -> StageResult {
        super::stage(stage_id, vec![make_round(avg, low, gpu), make_round(avg, low, gpu)])
    }

    fn make_pair(stage_id: Stage, first: (f64, f64), second: (f64, f64), gpu: f64) -> StageResult {
        super::stage(
            stage_id,
            vec![make_round(first.0, first.1, gpu), make_round(second.0, second.1, gpu)],
        )
    }

    fn with_config(mut s: StageResult, width: u32, height: u32, high: bool, lowered: &[&str]) -> StageResult {
        let low_map: Vec<_> = video::benchmark_quality(false).collect();
        let settings: Vec<Setting> = video::benchmark_quality(high)
            .map(|(k, v)| {
                let value = if lowered.contains(&k) {
                    low_map.iter().find(|(lk, _)| lk == &k).map_or(v, |(_, lv)| *lv)
                } else {
                    v
                };
                Setting {
                    key: k.into(),
                    value: Some(value.into()),
                }
            })
            .collect();
        let width_str = width.to_string();
        let height_str = height.to_string();
        let video_text = kv::set_values(
            screen::tests::FILE,
            &[
                ("setting.defaultres", width_str.as_str()),
                ("setting.defaultresheight", height_str.as_str()),
            ],
            false,
        );
        let cfg = Config {
            screen: screen::read(&video_text, |_| Default::default()),
            settings,
        };
        for round in &mut s.rounds {
            round.config = cfg.clone();
        }
        s
    }

    fn scenarios(a: f64, b: f64, c: f64, gpu: [f64; 3]) -> [StageResult; 3] {
        [
            make(Stage::Normal, a, a / 2.0, gpu[0]),
            make(Stage::Light, b, b / 2.0, gpu[1]),
            make(Stage::Heavy, c, c / 2.0, gpu[2]),
        ]
    }

    fn refs(stages: &[StageResult; 3]) -> [&StageResult; 3] {
        [&stages[0], &stages[1], &stages[2]]
    }

    fn quick_report(stages: [StageResult; 3], normal_is_light: bool) -> Report {
        report(ReportInput {
            level: Level::Quick,
            stages: stages.into(),
            aliases: &[],
            normal_is_light,
            partial: false,
            planned_configs: 3,
            monitor_hz: None,
            finished_at: 1_760_000_000,
        })
    }

    #[test]
    fn missing_extrema_do_not_change_vprof_averages_or_the_verdict() {
        let stages = scenarios(100.0, 120.0, 75.0, [98.0, 79.0, 100.0]);
        let with_capture = quick_report(
            stages.clone().map(|result| {
                let mut rounds = result.rounds;
                for round in &mut rounds {
                    round.set_extrema(Some(super::super::frames::Fps {
                        max_fps: 300,
                        min_fps: 10,
                    }));
                }
                stage(result.stage, rounds)
            }),
            false,
        );
        let without_capture = quick_report(
            stages.map(|result| {
                let mut rounds = result.rounds;
                for round in &mut rounds {
                    round.set_extrema(None);
                }
                stage(result.stage, rounds)
            }),
            false,
        );
        assert_eq!(without_capture.conclusion, Conclusion::Gpu);
        assert_eq!(without_capture.conclusion, with_capture.conclusion);
        for (without, with) in without_capture.stages.iter().zip(&with_capture.stages) {
            assert_eq!(without.fps, with.fps);
            for (without, with) in without.rounds.iter().zip(&with.rounds) {
                assert_eq!(without.fps, with.fps);
                assert_eq!((without.max_fps, without.min_fps), (None, None));
            }
        }
    }

    #[test]
    fn gpu_needs_fps_gain_and_high_load_in_normal() {
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 112.0, 75.0, [95.0, 69.0, 100.0])), false),
            Conclusion::Gpu
        );
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 111.0, 75.0, [95.0, 69.0, 100.0])), false),
            Conclusion::Balanced
        );
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 100.0, 75.0, [99.0, 40.0, 100.0])), false),
            Conclusion::Balanced
        );
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 120.0, 75.0, [84.9, 69.0, 100.0])), false),
            Conclusion::NoContrast
        );
    }

    // Regression: a real Detailed run (299 to 405 FPS, card at 94.1%) ended as "no clear pattern".
    #[test]
    fn clear_fps_gain_points_to_the_gpu_just_below_full_load() {
        assert_eq!(
            conclusion(&refs(&scenarios(298.8, 405.3, 99.9, [94.1, 85.2, 98.9])), false),
            Conclusion::Gpu
        );
    }

    #[test]
    fn cpu_can_limit_with_low_total_usage() {
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 105.0, 75.0, [84.9, 84.0, 98.0])), false),
            Conclusion::Cpu
        );
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 105.1, 75.0, [84.9, 84.0, 98.0])), false),
            Conclusion::NoContrast
        );
        assert_eq!(
            conclusion(&refs(&scenarios(100.0, 105.0, 75.0, [85.0, 84.0, 98.0])), false),
            Conclusion::NoContrast
        );
    }

    #[test]
    fn a_fixed_fps_with_headroom_takes_precedence_over_cpu() {
        let mut stages = scenarios(144.0, 145.0, 144.0, [75.0, 40.0, 84.9]);
        for round in stages.iter_mut().flat_map(|s| &mut s.rounds) {
            round.peak_thread = Some(84.9);
        }
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::FpsCap);
        stages[0].rounds[0].peak_thread = Some(85.0);
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::Cpu);
        stages[0].rounds[0].peak_thread = Some(84.9);
        stages[2].rounds[0].fps.avg_fps = 148.0;
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::Cpu);
    }

    #[test]
    fn identical_normal_and_light_use_heavy_and_report_headroom() {
        let stages = scenarios(100.0, 100.0, 80.0, [65.0, 65.0, 95.0]);
        let result = quick_report(stages, true);
        assert_eq!(result.conclusion, Conclusion::GpuUnderLoad);
        assert_eq!(result.heavy_below_gpu_limit, Some(false));
        let result = quick_report(scenarios(100.0, 100.0, 79.0, [65.0, 65.0, 94.9]), true);
        assert_eq!(result.conclusion, Conclusion::NoContrast);
        assert_eq!(result.heavy_below_gpu_limit, Some(true));
    }

    #[test]
    fn missing_readings_and_unstable_rounds_are_distinct() {
        let mut stages = scenarios(100.0, 120.0, 75.0, [98.0, 79.0, 100.0]);
        stages[0].rounds[0].fps.avg_fps = 90.0;
        assert_eq!(
            conclusion(&refs(&stages), false),
            Conclusion::Gpu,
            "10% spread is accepted"
        );
        stages[0].rounds[0].fps.avg_fps = 89.0;
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::Inconsistent);
        stages[0].rounds[0].fps.avg_fps = 90.0;
        stages[0].rounds[0].fps.p1_fps = 39.9;
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::Inconsistent);
        stages[0].rounds[0].reading.gpu_percent = None;
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::MissingTelemetry);
        stages[0].rounds[0].reading.gpu_percent = Some(98.0);
        stages[0].rounds[0].samples = MIN_SAMPLES - 1;
        assert_eq!(conclusion(&refs(&stages), false), Conclusion::MissingTelemetry);
    }

    fn samples(page_reads: f64, free_ram: f64, hot: bool, drop: bool) -> Vec<Reading> {
        (0..60)
            .map(|i| {
                let late = i >= 40;
                Reading {
                    ram_free: Some(free_ram),
                    page_reads: Some(page_reads),
                    gpu_percent: Some(GPU_BUSY),
                    gpu_temperature: Some(if late && hot { HOT_EDGE_C } else { HOT_EDGE_C - 1.0 }),
                    gpu_clock: Some(if late && drop { 1800.0 } else { 2000.0 }),
                    ..Default::default()
                }
            })
            .collect()
    }

    #[test]
    fn memory_requires_paging_together_with_low_free_ram() {
        let fps = make(Stage::Normal, 120.0, 105.0, 99.0).fps;
        let summary = summarize(fps, &samples(5.0, LOW_FREE_BYTES - 1.0, false, false));
        assert!(summary.paging_with_low_ram);
        assert_eq!((summary.max_fps, summary.min_fps), (None, None));
        assert!(!summarize(fps, &samples(4.9, LOW_FREE_BYTES - 1.0, false, false)).paging_with_low_ram);
        assert!(!summarize(fps, &samples(5.0, LOW_FREE_BYTES, false, false)).paging_with_low_ram);
        let mut separated = samples(5.0, LOW_FREE_BYTES, false, false);
        for sample in &mut separated[..30] {
            sample.ram_free = Some(1.0);
            sample.page_reads = Some(0.0);
        }
        assert!(!summarize(fps, &separated).paging_with_low_ram);
        let mut stages = scenarios(100.0, 120.0, 75.0, [98.0, 79.0, 100.0]);
        for round in &mut stages[0].rounds {
            round.paging_with_low_ram = true;
        }
        let result = quick_report(stages, false);
        assert_eq!(result.low_ram, Some(true));
        assert_eq!(result.conclusion, Conclusion::Gpu);
    }

    #[test]
    fn vram_requires_saturation_and_a_large_relative_low_drop() {
        let run = |p1, used| {
            let mut stages = scenarios(100.0, 120.0, 75.0, [98.0, 79.0, 100.0]);
            stages[2] = make(Stage::Heavy, 75.0, p1, 100.0);
            for round in &mut stages[2].rounds {
                round.reading.vram_percent = used;
            }
            quick_report(stages, false).vram_full
        };
        assert_eq!(run(29.0, Some(95.0)), Some(true));
        assert_eq!(run(29.0, Some(94.9)), Some(false));
        assert_eq!(run(35.0, Some(95.0)), Some(false));
        assert_eq!(run(29.0, None), None);
    }

    #[test]
    fn heat_requires_temperature_and_clock_drop_at_high_load_in_the_same_round() {
        let fps = make(Stage::Normal, 120.0, 105.0, 99.0).fps;
        assert!(summarize(fps, &samples(0.0, LOW_FREE_BYTES, true, true)).hot_clock_drop);
        assert!(!summarize(fps, &samples(0.0, LOW_FREE_BYTES, false, true)).hot_clock_drop);
        assert!(!summarize(fps, &samples(0.0, LOW_FREE_BYTES, true, false)).hot_clock_drop);
        let mut idle = samples(0.0, LOW_FREE_BYTES, true, true);
        for sample in &mut idle[40..] {
            sample.gpu_percent = Some(50.0);
        }
        assert!(!summarize(fps, &idle).hot_clock_drop);
        assert_eq!(summarize(fps, &idle).reading.gpu_hotspot, None);
    }

    // Regression (30/12/2026 live test): variation only in Normal with Light & Heavy stable.
    #[test]
    fn third_round_selects_tightest_consistent_pair_and_marks_outlier_discarded() {
        // First round cold (100/40), next two stable (140/70 and 142/71).
        let normal = super::stage(
            Stage::Normal,
            vec![
                make_round(100.0, 40.0, 50.0),
                make_round(140.0, 70.0, 96.0),
                make_round(142.0, 71.0, 98.0),
            ],
        );
        assert!(consistent(&normal));
        assert_eq!(normal.rounds.len(), 3);
        assert!(normal.rounds[0].discarded);
        assert!(!normal.rounds[1].discarded && !normal.rounds[2].discarded);
        assert_eq!(normal.fps.avg_fps, 141.0);
        assert_eq!(normal.fps.p1_fps, 70.5);
        // Metric averages only the two used rounds (96 and 98 -> 97, ignoring 50).
        assert_eq!(gpu(&normal), Some(97.0));

        // Two consistent pairs (0,2) and (1,2): picks the pair with smaller difference (1,2).
        let closer = super::stage(
            Stage::Normal,
            vec![
                make_round(100.0, 50.0, 90.0),
                make_round(112.0, 56.0, 90.0),
                make_round(108.0, 54.0, 90.0),
            ],
        );
        assert!(consistent(&closer));
        assert!(closer.rounds[0].discarded);
        assert_eq!(closer.fps.avg_fps, 110.0);

        // No pair is consistent: stage stays inconsistent, all 3 rounds stay kept, and report names Normal.
        let unstable = super::stage(
            Stage::Normal,
            vec![
                make_round(100.0, 40.0, 96.0),
                make_round(130.0, 60.0, 96.0),
                make_round(170.0, 80.0, 96.0),
            ],
        );
        assert!(!consistent(&unstable));
        assert!(unstable.rounds.iter().all(|r| !r.discarded));
        let rep = report(ReportInput {
            level: Level::Quick,
            stages: vec![
                unstable,
                make(Stage::Light, 200.0, 100.0, 70.0),
                make(Stage::Heavy, 100.0, 40.0, 99.0),
            ],
            aliases: &[],
            normal_is_light: false,
            partial: false,
            planned_configs: 3,
            monitor_hz: Some(144.0),
            finished_at: 100,
        });
        assert_eq!(rep.conclusion, Conclusion::Inconsistent);
        assert_eq!(rep.inconsistent_stages, vec![Stage::Normal]);
        assert_eq!(rep.monitor, None, "inconsistent Normal is never classified");
        assert_eq!(rep.monitor_hz, Some(144.0));
    }

    #[test]
    fn monitor_targets_use_noise_tolerance_for_rating_and_recommendation() {
        for hz in [60.0, 144.0, 240.0, 360.0] {
            let avg_min = hz * 1.25 * 0.95;
            let hz_min = hz * 0.95;
            let eval = |avg, p1| {
                let stages = [make(Stage::Normal, avg, p1, 95.0)];
                assess_monitor(&stages, Some(hz)).unwrap().rating
            };
            assert_eq!(eval(avg_min, hz_min), MonitorRating::Headroom, "{hz}");
            assert_eq!(eval(avg_min + 0.1, hz_min + 0.1), MonitorRating::Headroom, "{hz}");
            assert_eq!(eval(avg_min - 0.1, hz_min + 0.1), MonitorRating::Tight, "{hz}");
            assert_eq!(eval(avg_min + 0.1, hz_min - 0.1), MonitorRating::Dips, "{hz}");
            assert_eq!(eval(hz_min + 0.1, hz_min + 0.1), MonitorRating::Tight, "{hz}");
            assert_eq!(eval(hz_min - 0.1, hz_min + 0.1), MonitorRating::Below, "{hz}");

            let recommend = |avg, p1| {
                let stages = [
                    make(Stage::Normal, hz_min, hz_min - 1.0, 95.0),
                    make(Stage::Light, avg, p1, 60.0),
                ];
                assess_monitor(&stages, Some(hz)).unwrap().recommended_stage
            };
            assert_eq!(recommend(avg_min + 0.1, hz_min + 0.1), Some(Stage::Light));
            assert_eq!(recommend(avg_min - 0.1, hz_min + 0.1), None);
            assert_eq!(recommend(avg_min + 0.1, hz_min - 0.1), None);
        }
        // No reliable refresh rate -> no assessment (never guesses 60).
        let low = vec![
            make(Stage::Normal, 80.0, 65.0, 95.0),
            make(Stage::Light, 100.0, 80.0, 60.0),
            make(Stage::Heavy, 50.0, 30.0, 99.0),
        ];
        assert_eq!(assess_monitor(&low, None), None);
        assert_eq!(assess_monitor(&low, Some(0.0)), None);
        assert_eq!(assess_monitor(&low, Some(f64::NAN)), None);
    }

    #[test]
    fn monitor_target_keeps_normal_with_a_small_low_fps_shortfall() {
        let stages = [
            make_pair(Stage::Normal, (295.9, 140.8), (298.4, 143.5), 95.0),
            make(Stage::Light, 320.0, 150.0, 60.0),
        ];
        assert_eq!(
            assess_monitor(&stages, Some(144.0)),
            Some(MonitorAssessment {
                rating: MonitorRating::Headroom,
                hz: 144.0,
                target_avg: 180.0,
                target_p1: 144.0,
                recommended_stage: None,
            })
        );
    }

    #[test]
    fn monitor_target_balanced_below_meta_and_best_tested_config() {
        // Balanced bottleneck (Normal 100 -> Light 105, GPU 98%) while below 144 Hz.
        let stages = vec![
            with_config(make(Stage::Normal, 100.0, 70.0, 98.0), 1920, 1080, true, &[]),
            with_config(make(Stage::Light, 105.0, 75.0, 70.0), 1024, 768, false, &[]),
            with_config(make(Stage::Heavy, 90.0, 60.0, 99.0), 1920, 1080, true, &[]),
        ];
        let rep = report(ReportInput {
            level: Level::Quick,
            stages,
            aliases: &[],
            normal_is_light: false,
            partial: false,
            planned_configs: 3,
            monitor_hz: Some(144.0),
            finished_at: 100,
        });
        assert_eq!(rep.conclusion, Conclusion::Balanced);
        let mon = rep.monitor.unwrap();
        assert_eq!(mon.rating, MonitorRating::Below);
        assert_eq!(mon.recommended_stage, None, "none of the tested configs met 180/144");

        // Multiple tested configs meet 144 Hz headroom (180 avg, 144 low):
        // prefers higher resolution first, then higher graphics, and ignores inconsistent configs.
        let stages = vec![
            with_config(make(Stage::Normal, 150.0, 110.0, 98.0), 1920, 1080, true, &[]),
            with_config(make(Stage::Light, 260.0, 190.0, 60.0), 1024, 768, false, &[]),
            with_config(make(Stage::Heavy, 140.0, 100.0, 99.0), 1920, 1080, true, &[]),
            with_config(make(Stage::NativeLow, 210.0, 160.0, 80.0), 1920, 1080, false, &[]),
            with_config(make(Stage::MediumHigh, 200.0, 155.0, 90.0), 1280, 960, true, &[]),
            with_config(
                make(Stage::HeavyNoMsaa, 195.0, 150.0, 95.0),
                1920,
                1080,
                true,
                &["setting.msaa_samples"],
            ),
            // Inconsistent config with higher graphics must be ignored.
            with_config(
                make_pair(Stage::HeavyLowAo, (200.0, 160.0), (260.0, 160.0), 95.0),
                1920,
                1080,
                true,
                &["setting.videocfg_ao_detail"],
            ),
        ];
        // Native 1920x1080 + HeavyNoMsaa (graphics 9/10) beats NativeLow (0/10) and MediumHigh (1280x960).
        let mon = assess_monitor(&stages, Some(144.0)).unwrap();
        assert_eq!(mon.rating, MonitorRating::Dips);
        assert_eq!(mon.recommended_stage, Some(Stage::HeavyNoMsaa));

        // Without HeavyNoMsaa, NativeLow (1920x1080) beats MediumHigh (1280x960) because resolution comes first.
        let without_no_msaa: Vec<_> = stages.into_iter().filter(|s| s.stage != Stage::HeavyNoMsaa).collect();
        let mon = assess_monitor(&without_no_msaa, Some(144.0)).unwrap();
        assert_eq!(mon.recommended_stage, Some(Stage::NativeLow));
    }

    #[test]
    fn crossover_and_setting_impacts_require_consistency_and_exceeding_noise() {
        let heavy = make_pair(Stage::Heavy, (100.0, 50.0), (102.0, 51.0), 99.0); // spread 1.96% / 1.96%
        let native_low = make_pair(Stage::NativeLow, (150.0, 80.0), (152.0, 81.0), 85.0); // clear +49.5%
        let low_high = make_pair(Stage::LowHigh, (120.0, 60.0), (122.0, 61.0), 95.0); // clear +19.8%
        let no_msaa = make_pair(Stage::HeavyNoMsaa, (130.0, 65.0), (132.0, 66.0), 97.0); // clear +29.7% / +29.7%
        let low_shadows = make_pair(Stage::HeavyLowShadows, (115.0, 58.0), (117.0, 59.0), 98.0); // clear +14.9%
        // Within round-to-round spread / overlapping -> no clear difference.
        let low_shaders = make_pair(Stage::HeavyLowShaders, (101.0, 50.5), (103.0, 51.5), 99.0);
        // Inconsistent candidate -> no clear difference.
        let low_textures = make_pair(Stage::HeavyLowTextures, (100.0, 50.0), (140.0, 70.0), 98.0);
        // Zero FPS -> safe None, no NaN/inf.
        let low_particles = make_pair(Stage::HeavyLowParticles, (0.0, 0.0), (0.0, 0.0), 98.0);
        // Clear negative change (e.g. regression) is also reported honestly.
        let low_ao = make_pair(Stage::HeavyLowAo, (90.0, 45.0), (92.0, 46.0), 99.0);

        let rep = report(ReportInput {
            level: Level::Maximum,
            stages: vec![
                make(Stage::Normal, 130.0, 70.0, 96.0),
                make(Stage::Light, 200.0, 110.0, 65.0),
                heavy,
                native_low,
                low_high,
                no_msaa,
                low_shadows,
                low_shaders,
                low_textures,
                low_particles,
                low_ao,
            ],
            aliases: &[],
            normal_is_light: false,
            partial: false,
            planned_configs: 13,
            monitor_hz: None,
            finished_at: 100,
        });
        // Extra inconsistent stage (HeavyLowTextures) must not degrade core verdict!
        assert_eq!(rep.conclusion, Conclusion::Gpu);
        let cross = rep.crossover.unwrap();
        assert!(cross.resolution_tested && cross.graphics_tested);
        assert_eq!(cross.resolution_delta_pct, Some(19.8));
        assert_eq!(cross.graphics_delta_pct, Some(49.5));

        // Sorted descending by avg_delta_pct, with unclear items at the end in original order.
        let order: Vec<_> = rep.setting_impacts.iter().map(|i| i.stage).collect();
        assert_eq!(
            order,
            vec![
                Stage::HeavyNoMsaa,
                Stage::HeavyLowShadows,
                Stage::HeavyLowAo,
                Stage::HeavyLowShaders,
                Stage::HeavyLowTextures,
                Stage::HeavyLowParticles,
            ]
        );
        assert_eq!(rep.setting_impacts[0].avg_delta_pct, Some(29.7));
        assert_eq!(rep.setting_impacts[0].p1_delta_pct, Some(29.7));
        assert_eq!(rep.setting_impacts[1].avg_delta_pct, Some(14.9));
        assert_eq!(rep.setting_impacts[2].avg_delta_pct, Some(-9.9));
        for unclear in &rep.setting_impacts[3..] {
            assert_eq!(unclear.avg_delta_pct, None);
            assert_eq!(unclear.p1_delta_pct, None);
        }

        // Zero baseline -> safe None.
        let zero_heavy = make(Stage::Heavy, 0.0, 0.0, 99.0);
        assert_eq!(clear_delta_pct(&zero_heavy, &rep.stages[5], |r| r.fps.avg_fps), None);
    }
}
