// Fake Tauri backend for frontend tests, built on the official `mockIPC` / `mockWindows` / `clearMocks`
// from `@tauri-apps/api/mocks` (no hand-written `invoke` mock). Guide: docs/testing.md.
//
// - src/test/setup.ts installs it before every test (`installTauriMocks`) and checks it after (`resetTauriMocks`).
// - A test describes the backend with `mockTauri({ command: response | (args) => response })`.
// - Any command the test did not mock rejects with a clear error AND fails the test in `afterEach`.
// - Events (`listen` from @tauri-apps/api/event) are mocked too: fire them with `tauri.emit(EVENT, payload)`.
import { emit as tauriEmit } from "@tauri-apps/api/event";
import { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { act } from "@testing-library/react";
import { FALLBACK_VERSION } from "@/lib/queries";
import type { ProgressUpdate } from "@/lib/operation-progress";
import type {
  ActionResult,
  AntiCheatGate,
  AntiCheatStatus,
  ApplyReport,
  AppxApp,
  BackupFile,
  BackupFolder,
  CleanupReport,
  CleanupTarget,
  MemoryCloseResult,
  MemoryReport,
  Cs2AutoexecStatus,
  Cs2BenchDone,
  Cs2BenchOutcome,
  Cs2BenchProgress,
  Cs2BenchRequest,
  Cs2BenchResult,
  Cs2BenchStatus,
  Cs2FullBenchLevel,
  Cs2FullBenchProgress,
  Cs2FullBenchReport,
  Cs2FullBenchSetting,
  Cs2FullBenchSettingLabel,
  Cs2RoundVideoRequest,
  Cs2VideoRequest,
  DeepScanProgress,
  DeepScanResult,
  DeepScanSelection,
  DiagnosticReport,
  DualBootInfo,
  GameBackupFile,
  GpuBackup,
  GpuPlan,
  GpuSettingsReport,
  HardwareReport,
  InstalledGame,
  LeftoverResult,
  LeftoverReview,
  ProgramsReport,
  RefreshPreview,
  RepairAction,
  RepairPathReport,
  RepairResult,
  RestorePoint,
  RestorePointResult,
  RevertAllReport,
  StartupItem,
  SystemInfo,
  SystemUsage,
  TweakChange,
  TweakInfo,
  TweakProfile,
  UninstallFinished,
  UninstallManual,
} from "@/lib/types";
import {
  ANTICHEAT_BLOCKED_EVENT,
  CS2BENCH_DONE_EVENT,
  CS2BENCH_FULL_PROGRESS_EVENT,
  CS2BENCH_FULL_RESTORED_EVENT,
  CS2BENCH_PROGRESS_EVENT,
  CS2BENCH_RESUME_REQUESTED_EVENT,
  DEEPSCAN_PROGRESS_EVENT,
  UNINSTALL_FINISHED_EVENT,
  UNINSTALL_MANUAL_EVENT,
} from "@/lib/types";

/** Phantom entry: only carries the argument and result types of one command. */
type Command<Args, Result> = { readonly args: Args; readonly result: Result };
type WithProgress<Args = object> = Args & { progress: Channel<ProgressUpdate> };
const command = <Args = void, Result = void>() => ({}) as Command<Args, Result>;

/**
 * Every `#[tauri::command]` the frontend calls (src/lib/api.ts), with its arguments and result.
 * `src/test/tauri.test.ts` fails if api.ts calls a command missing here: add it in the same change.
 */
export const TAURI_COMMANDS = {
  set_locale: command<{ locale: "en" | "pt-BR" }>(),
  sync_window_background: command<{ color: string; reveal: boolean }>(),

  list_tweaks: command<void, TweakInfo[]>(),
  set_tweak: command<{ id: string; enabled: boolean }, TweakInfo>(),
  run_action: command<{ id: string; progress?: Channel<ProgressUpdate> }, ActionResult>(),
  revert_all_tweaks: command<WithProgress, RevertAllReport>(),

  list_profiles: command<void, TweakProfile[]>(),
  apply_tweaks: command<WithProgress<{ changes: TweakChange[]; actions: string[] }>, ApplyReport>(),

  cleanup_scan: command<WithProgress, CleanupTarget[]>(),
  cleanup_run: command<WithProgress<{ ids: string[] }>, CleanupReport>(),

  memory_scan: command<void, MemoryReport>(),
  memory_close: command<{ ids: string[] }, MemoryCloseResult>(),
  memory_force_close: command<{ ids: string[]; confirmed: boolean }, MemoryCloseResult>(),
  memory_empty_cache: command<void, ActionResult>(),

  deepscan_prepare: command(),
  deepscan_start: command<void, DeepScanResult>(),
  deepscan_cancel: command(),
  deepscan_clean: command<WithProgress<{ selection: DeepScanSelection }>, CleanupReport>(),

  repair_run: command<WithProgress<{ action: RepairAction }>, RepairResult>(),
  repair_scan_paths: command<void, RepairPathReport>(),
  repair_open_environment_settings: command(),

  system_info: command<void, SystemInfo>(),
  system_usage: command<void, SystemUsage>(),
  is_admin: command<void, boolean>(),
  relaunch_as_admin: command(),
  dualboot_info: command<{ refresh: boolean }, DualBootInfo>(),
  anticheat_status: command<void, AntiCheatStatus>(),
  anticheat_gate: command<void, AntiCheatGate>(),
  open_core_isolation_settings: command(),

  hardware_scan: command<void, HardwareReport>(),
  hardware_diagnose: command<WithProgress, DiagnosticReport>(),
  hardware_diagnose_cancel: command(),
  refresh_preview_start: command<{ token: string }, RefreshPreview>(),
  refresh_preview_wait: command<{ id: number }>(),
  refresh_preview_decide: command<{ id: number; keep: boolean }>(),

  games_list: command<void, InstalledGame[]>(),

  cs2_cfg_save: command<{ suggestedName: string; contents: number[]; original: number[] | null }, string | null>(),
  cs2_launch: command(),
  cs2_autoexec_status: command<{ name: string }, Cs2AutoexecStatus>(),
  cs2_autoexec_save: command<{ name: string }, Cs2AutoexecStatus>(),
  cs2_autoexec_undo: command<{ name: string }, Cs2AutoexecStatus>(),
  read_gpu_settings: command<void, GpuSettingsReport>(),
  gpu_settings_plan: command<void, GpuPlan[]>(),
  apply_gpu_settings: command<{ plan: GpuPlan[] }, ActionResult>(),
  revert_gpu_settings: command<void, ActionResult>(),
  gpu_backups: command<void, GpuBackup[]>(),
  cs2bench_status: command<void, Cs2BenchStatus>(),
  cs2bench_apply_video: command<{ request: Cs2VideoRequest | Cs2RoundVideoRequest }, ActionResult>(),
  cs2bench_run: command<{ request: Cs2BenchRequest }, Cs2BenchOutcome>(),
  cs2bench_full_run: command<{ videoTarget: string; level: Cs2FullBenchLevel }, Cs2FullBenchReport>(),
  cs2bench_full_cancel: command(),
  cs2bench_full_restore: command(),
  cs2bench_full_labels: command<{ rounds: Cs2FullBenchSetting[][] }, Cs2FullBenchSettingLabel[][]>(),
  cs2bench_resume: command<void, Cs2BenchOutcome>(),
  cs2bench_cancel: command(),
  cs2bench_discard: command<void, ActionResult>(),
  cs2bench_results: command<void, Cs2BenchResult[]>(),
  cs2bench_revert_video: command<void, ActionResult>(),
  cs2bench_open_map_page: command(),
  cs2bench_restart_now: command(),
  cs2bench_running: command<void, boolean>(),
  cs2bench_restore_point_check: command<void, string | null>(),
  cs2bench_discard_fps_restore: command<void, ActionResult>(),

  restore_create_point: command<{ description: string }, RestorePointResult>(),
  restore_open_protection_settings: command(),
  restore_list_points: command<void, RestorePoint[]>(),
  restore_open_system_ui: command(),
  restore_list_backups: command<void, BackupFile[]>(),
  restore_import_backup: command<{ name: string }, ActionResult>(),
  restore_list_game_backups: command<void, GameBackupFile[]>(),
  restore_open_backups_folder: command<{ folder: BackupFolder }>(),
  restore_delete_backups: command<{ folder: BackupFolder; names: string[] }, CleanupReport>(),

  apps_list: command<void, AppxApp[]>(),
  apps_remove: command<WithProgress<{ ids: string[] }>, ActionResult>(),
  programs_list: command<void, ProgramsReport>(),
  programs_uninstall: command<{ id: string; complete: boolean }, ActionResult>(),
  programs_stop_assistant: command<{ id: string }>(),
  leftovers_scan: command<{ program: string }, LeftoverReview>(),
  leftovers_remove: command<{ review: string; items: string[] }, LeftoverResult>(),
  leftovers_discard: command<{ program: string }>(),
  startup_list: command<void, StartupItem[]>(),
  startup_set_enabled: command<{ id: string; enabled: boolean }, StartupItem>(),
};

export type TauriCommands = typeof TAURI_COMMANDS;
export type CommandName = keyof TauriCommands;
export type CommandArgs<C extends CommandName> = TauriCommands[C]["args"];
export type CommandResult<C extends CommandName> = TauriCommands[C]["result"];

/** A fixed response, or a function of the arguments (throw / reject to simulate a backend error). */
export type CommandHandler<C extends CommandName> =
  | CommandResult<C>
  | ((args: CommandArgs<C>) => CommandResult<C> | Promise<CommandResult<C>>);

/** Plugin commands (`plugin:<name>|<command>`, e.g. `plugin:process|restart`) are untyped. */
type PluginCommand = `plugin:${string}`;
type PluginHandler = unknown;

export type TauriMocks = { [C in CommandName]?: CommandHandler<C> } & { [P in PluginCommand]?: PluginHandler };

/** Events the backend emits, with their payloads. Other event names are accepted untyped. */
export interface TauriEvents {
  [ANTICHEAT_BLOCKED_EVENT]: AntiCheatGate;
  [CS2BENCH_FULL_PROGRESS_EVENT]: Cs2FullBenchProgress;
  [CS2BENCH_FULL_RESTORED_EVENT]: null;
  [DEEPSCAN_PROGRESS_EVENT]: DeepScanProgress;
  [CS2BENCH_PROGRESS_EVENT]: Cs2BenchProgress;
  [CS2BENCH_DONE_EVENT]: Cs2BenchDone;
  [CS2BENCH_RESUME_REQUESTED_EVENT]: unknown;
  [UNINSTALL_FINISHED_EVENT]: UninstallFinished;
  [UNINSTALL_MANUAL_EVENT]: UninstallManual;
}

export interface TauriCall {
  cmd: string;
  args: unknown;
}

/**
 * What the app calls during boot / in every screen, answered by default so a test only mocks what it is about.
 * A test can still override any of them.
 */
const DEFAULT_MOCKS: TauriMocks = {
  set_locale: undefined,
  "plugin:app|version": FALLBACK_VERSION,
  // No update available (`check()` from @tauri-apps/plugin-updater resolves to null).
  "plugin:updater|check": null,
  // Nothing applied on the graphics driver.
  gpu_settings_plan: [],
  gpu_backups: [],
};

const handlers = new Map<string, unknown>();
const calls: TauriCall[] = [];
const unmocked: string[] = [];

async function dispatch(cmd: string, args: unknown): Promise<unknown> {
  // Keep business argument assertions independent of the per-invocation callback object.
  if (typeof args === "object" && args !== null && "progress" in args && args.progress instanceof Channel) {
    const { progress: _channel, ...businessArgs } = args;
    calls.push({ cmd, args: Object.keys(businessArgs).length ? businessArgs : undefined });
  } else {
    calls.push({ cmd, args });
  }
  if (!handlers.has(cmd)) {
    unmocked.push(cmd);
    throw new Error(
      `Unmocked Tauri command "${cmd}". Mock it with mockTauri({ ${JSON.stringify(cmd)}: ... }) (see docs/testing.md).`,
    );
  }
  const handler = handlers.get(cmd);
  return typeof handler === "function" ? (handler as (args: unknown) => unknown)(args) : handler;
}

/** Called by src/test/setup.ts before every test: fresh fake backend, running "inside Tauri". */
export function installTauriMocks(): void {
  handlers.clear();
  calls.length = 0;
  unmocked.length = 0;
  for (const [cmd, handler] of Object.entries(DEFAULT_MOCKS)) handlers.set(cmd, handler);
  mockWindows("main");
  mockIPC((cmd, args) => dispatch(cmd, args), { shouldMockEvents: true });
  setInTauri(true);
}

/** Called by src/test/setup.ts after every test. Returns the commands that were called without a mock. */
export function resetTauriMocks(): string[] {
  clearMocks();
  setInTauri(false);
  return [...new Set(unmocked)];
}

/** `isTauri()` from @tauri-apps/api/core reads `globalThis.isTauri`. Default in tests: true. */
function setInTauri(value: boolean): void {
  const g = globalThis as { isTauri?: boolean };
  if (value) g.isTauri = true;
  else delete g.isTauri;
}

export interface TauriMock {
  /** Every call made so far (commands, plugins and `plugin:event|*`), in order. */
  readonly calls: readonly TauriCall[];
  /** Arguments of each call to `cmd`, in order (empty = never called). */
  callsTo<C extends CommandName>(cmd: C): CommandArgs<C>[];
  callsTo(cmd: PluginCommand): unknown[];
  /** Adds or replaces the response of one command (e.g. make the second call fail). */
  on<C extends CommandName>(cmd: C, handler: CommandHandler<C>): void;
  on(cmd: PluginCommand, handler: PluginHandler): void;
  /** Fires a backend event to every `listen()` subscriber, inside `act()`. */
  emit<E extends keyof TauriEvents>(event: E, payload: TauriEvents[E]): Promise<void>;
  emit(event: string, payload?: unknown): Promise<void>;
  /** Forgets the calls recorded so far (e.g. the ones made while rendering). */
  clearCalls(): void;
}

const controller: TauriMock = {
  get calls() {
    return calls;
  },
  callsTo: (cmd: string) => calls.filter((c) => c.cmd === cmd).map((c) => c.args as never),
  on: (cmd: string, handler: unknown) => {
    handlers.set(cmd, handler);
  },
  emit: async (event: string, payload?: unknown) => {
    await act(() => tauriEmit(event, payload));
  },
  clearCalls: () => {
    calls.length = 0;
  },
};

/**
 * Describes the fake backend of this test: `{ list_tweaks: [tweak()], set_tweak: ({ id, enabled }) => ... }`.
 * Can be called more than once (later calls add/replace commands). Call it before rendering.
 * Simulate a backend error the way Rust sends it (a translated string): `rejectWith("message")`.
 */
export function mockTauri(mocks: TauriMocks = {}): TauriMock {
  for (const [cmd, handler] of Object.entries(mocks)) handlers.set(cmd, handler);
  return controller;
}

/** Handler that rejects like the Rust backend does (`Err(AppError)` arrives as a plain string). */
export function rejectWith(message: string): () => Promise<never> {
  return () => Promise.reject(message);
}

/** Next message index of each `Channel` (the frontend delivers channel messages in index order). */
const channelIndexes = new WeakMap<object, number>();

/**
 * Sends messages, in order, through a `Channel` the frontend passed as a command argument (e.g. the `onEvent`
 * of `plugin:updater|download_and_install`), the way Rust does, inside `act()`. Can be called several times
 * for the same channel (e.g. some progress, check the screen, then the rest).
 */
export async function sendToChannel(channel: unknown, ...messages: unknown[]): Promise<void> {
  const target = channel as { id: number };
  const internals = Reflect.get(window, "__TAURI_INTERNALS__") as { runCallback: (id: number, data: unknown) => void };
  await act(async () => {
    for (const message of messages) {
      const index = channelIndexes.get(target) ?? 0;
      channelIndexes.set(target, index + 1);
      internals.runCallback(target.id, { message, index });
    }
  });
}

/** Simulates the app opened outside Tauri (plain `vite` in a browser): `isTauri()` returns false. */
export function runOutsideTauri(): void {
  setInTauri(false);
}
