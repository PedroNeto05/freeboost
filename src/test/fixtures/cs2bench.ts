// Fixtures of the CS2 benchmark (src/lib/types.ts > Benchmark do CS2).
import type {
  Cs2BenchOutcome,
  Cs2BenchProgress,
  Cs2BenchResult,
  Cs2BenchStatus,
  Cs2BenchStop,
  Cs2Blocker,
  Cs2ConvarSetting,
  Cs2FpsRestoreProblem,
  Cs2FullBenchPlan,
  Cs2PendingBench,
  Cs2Profile,
  Cs2Resolution,
  Cs2Screen,
  Cs2VideoSetting,
  Cs2WindowsSummary,
} from "@/lib/types";

/**
 * Nothing pending, nothing running, CS2 not installed. Several screens read this status (update button in
 * Settings, the "continue the benchmark?" dialog in App), so most tests need it even off the Games screen.
 */
export function cs2FullPlan(overrides: Partial<Cs2FullBenchPlan> = {}): Cs2FullBenchPlan {
  return {
    quick: { configs: 3, rounds: 6 },
    detailed: { configs: 6, rounds: 12 },
    maximum: { configs: 13, rounds: 26 },
    ...overrides,
  };
}

export function cs2benchStatus(overrides: Partial<Cs2BenchStatus> = {}): Cs2BenchStatus {
  return {
    fullRestorePending: false,
    fullPlan: null,
    fullReport: null,
    installed: false,
    steamLoggedIn: false,
    gpuVendor: null,
    blockers: [],
    videoBlockers: [],
    videoTarget: null,
    screen: null,
    videoSettings: [],
    convars: [],
    pending: null,
    fpsRestorePending: false,
    fpsRestoreProblems: [],
    openedWithoutRestart: false,
    running: false,
    videoBackupAt: null,
    profiles: [],
    rounds: 2,
    ...overrides,
  };
}

const RESOLUTIONS: Cs2Resolution[] = [
  {
    width: 1920,
    height: 1080,
    aspect: 1,
    rates: [
      { value: "144001/1000", hz: 144.001 },
      { value: "60/1", hz: 60 },
      { value: "60000/1001", hz: 60_000 / 1001 },
    ],
  },
  { width: 1680, height: 1050, aspect: 2, rates: [{ value: "60/1", hz: 60 }] },
  { width: 1280, height: 1024, aspect: 0, rates: [{ value: "75/1", hz: 75 }] },
  {
    width: 1280,
    height: 960,
    aspect: 0,
    rates: [
      { value: "143981/1000", hz: 143.981 },
      { value: "60/1", hz: 60 },
    ],
  },
  { width: 1024, height: 768, aspect: 0, rates: [{ value: "60/1", hz: 60 }] },
];

/** 1280x960 at 144 Hz in fullscreen, on a 144 Hz Full HD monitor. */
export function cs2Screen(overrides: Partial<Cs2Screen> = {}): Cs2Screen {
  return {
    displayMode: "fullscreen",
    width: 1280,
    height: 960,
    aspect: 0,
    refreshRate: { value: "144/1", hz: 144 },
    resolutions: RESOLUTIONS,
    ...overrides,
  };
}

/** 60 FPS in the menus (the in-game limit comes with the profile). */
export function cs2Convars(): Cs2ConvarSetting[] {
  const limits = [
    { value: "0", label: "No limit" },
    { value: "60", label: "60 FPS" },
    { value: "240", label: "240 FPS" },
  ];
  return [{ key: "fps_max_ui$2", label: "Max FPS In Menus", currentValueLabel: "60 FPS", options: limits }];
}

export function cs2VideoSetting(overrides: Partial<Cs2VideoSetting> = {}): Cs2VideoSetting {
  return {
    key: "setting.mat_vsync",
    label: "Wait for Vertical Sync",
    value: "0",
    valueLabel: "Disabled",
    currentValueLabel: null,
    options: [
      { value: "0", label: "Disabled" },
      { value: "1", label: "Enabled" },
    ],
    nvidiaOnly: false,
    ...overrides,
  };
}

/** A CS2 video profile paired with the Windows profile `cs2-competitive` (see `cs2WindowsProfile`). */
export function cs2Profile(overrides: Partial<Cs2Profile> = {}): Cs2Profile {
  return {
    id: "competitive",
    name: "Competitive",
    description: "Built for competition: clean image and high FPS.",
    windowsProfileId: "cs2-competitive",
    provisional: false,
    screen: { displayMode: "fullscreen", resolution: { width: 1280, height: 960 } },
    settings: [
      cs2VideoSetting(),
      cs2VideoSetting({
        key: "setting.r_low_latency",
        label: "NVIDIA Reflex Low Latency",
        value: "1",
        valueLabel: "Enabled",
        options: [
          { value: "0", label: "Disabled" },
          { value: "1", label: "Enabled" },
          { value: "2", label: "Enabled + Boost" },
        ],
        nvidiaOnly: true,
      }),
      cs2VideoSetting({
        key: "fps_max",
        label: "Max FPS In Game",
        value: "999",
        valueLabel: "999 FPS",
        currentValueLabel: "No limit",
        options: [
          { value: "0", label: "No limit" },
          { value: "240", label: "240 FPS" },
          { value: "999", label: "999 FPS" },
        ],
      }),
      cs2VideoSetting({
        key: "r_player_visibility_mode",
        label: "Boost Player Contrast",
        value: "1",
        valueLabel: "Enabled",
        currentValueLabel: "Disabled",
        options: [
          { value: "1", label: "Enabled" },
          { value: "0", label: "Disabled" },
        ],
      }),
    ],
    ...overrides,
  };
}

/** CS2 installed, Steam open and logged in, map and config found: nothing blocks a run. */
export function cs2ReadyStatus(overrides: Partial<Cs2BenchStatus> = {}): Cs2BenchStatus {
  return cs2benchStatus({
    installed: true,
    steamLoggedIn: true,
    videoTarget: "test-video-target",
    fullPlan: cs2FullPlan(),
    screen: cs2Screen(),
    convars: cs2Convars(),
    profiles: [cs2Profile()],
    ...overrides,
  });
}

export function cs2Blocker(overrides: Partial<Cs2Blocker> = {}): Cs2Blocker {
  return { id: "faceitOpen", message: "Close the FACEIT client before the test.", ...overrides };
}

export function cs2Pending(overrides: Partial<Cs2PendingBench> = {}): Cs2PendingBench {
  return {
    profileId: "competitive",
    profileName: "Competitive",
    stage: "awaitingRestart",
    startedAt: 1_760_000_000,
    restartDone: true,
    ...overrides,
  };
}

export function cs2FpsProblem(overrides: Partial<Cs2FpsRestoreProblem> = {}): Cs2FpsRestoreProblem {
  return {
    reason: "cs2_machine_convars.vcfg is read-only",
    fpsMaxOriginal: "400",
    backupPath: "C:\\FreeBoost\\backups\\cs2\\cs2_machine_convars.vcfg",
    ...overrides,
  };
}

export function cs2Progress(overrides: Partial<Cs2BenchProgress> = {}): Cs2BenchProgress {
  return {
    phase: "benchmarking",
    stage: "before",
    round: 1,
    totalRounds: 2,
    message: "Measuring FPS…",
    needsFocus: false,
    percent: 25,
    ...overrides,
  };
}

export function cs2WindowsSummary(overrides: Partial<Cs2WindowsSummary> = {}): Cs2WindowsSummary {
  return { applied: 3, actionsRun: 0, failed: [], restartRequired: false, ...overrides };
}

export function cs2BenchResult(overrides: Partial<Cs2BenchResult> = {}): Cs2BenchResult {
  return {
    id: "result-1",
    profileId: "competitive",
    profileName: "Competitive",
    startedAt: 1_760_000_000,
    finishedAt: 1_760_001_000,
    before: {
      avgFps: 250.4,
      p1Fps: 120.2,
      rounds: [
        { avgFps: 249.6, p1Fps: 119.8, frames: 30_000 },
        { avgFps: 251.2, p1Fps: 120.6, frames: 30_100 },
      ],
    },
    after: {
      avgFps: 281.3,
      p1Fps: 131.7,
      rounds: [
        { avgFps: 280.9, p1Fps: 131.2, frames: 33_000 },
        { avgFps: 281.7, p1Fps: 132.2, frames: 33_100 },
      ],
    },
    avgDeltaPct: 12.34,
    p1DeltaPct: 9.57,
    mapVersionBefore: 1_760_000_000,
    mapVersionAfter: 1_760_000_000,
    mapChanged: false,
    restarted: false,
    videoChanges: [{ key: "setting.mat_vsync", label: "Wait for Vertical Sync", from: "Enabled", to: "Disabled" }],
    windows: cs2WindowsSummary(),
    ...overrides,
  };
}

/** `cs2bench_run`/`cs2bench_resume` finished with the comparison (no restart needed). */
export function cs2BenchOutcome(overrides: Partial<Cs2BenchOutcome> = {}): Cs2BenchOutcome {
  return {
    awaitingRestart: false,
    autoResume: false,
    windows: cs2WindowsSummary(),
    result: cs2BenchResult(),
    ...overrides,
  };
}

/** The profile was applied and the PC has to restart before the "after" rounds. */
export function cs2AwaitingRestartOutcome(overrides: Partial<Cs2BenchOutcome> = {}): Cs2BenchOutcome {
  return cs2BenchOutcome({ awaitingRestart: true, autoResume: true, result: null, ...overrides });
}

/** How `cs2bench_run`/`cs2bench_resume` reject (and the `error` of CS2BENCH_DONE_EVENT). */
export function cs2BenchStop(overrides: Partial<Cs2BenchStop> = {}): Cs2BenchStop {
  return { kind: "failed", message: "CS2 did not open in time.", ...overrides };
}
