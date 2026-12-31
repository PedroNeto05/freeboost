import { ProgressBarStatus, type ProgressBarState } from "@tauri-apps/api/window";
import { expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import { queries, queryClient } from "@/lib/queries";
import { beginOperation } from "@/stores/operation-progress";
import { programsReport } from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { mockTauri } from "@/test/tauri";
import type { ProgramsReport, RepairResult } from "./types";
import { startTaskbarProgress } from "./taskbar-progress";

const COMMAND = "plugin:window|set_progress_bar";
const RESULT: RepairResult = { output: "", exitCode: 0, restartRequired: false };
const NONE = { status: ProgressBarStatus.None };
const INDETERMINATE = { status: ProgressBarStatus.Indeterminate };

it("uses the oldest visible operation's real progress and clears when both operations finish", async () => {
  vi.useFakeTimers();
  const result = deferred<RepairResult>();
  let send!: (percent: number) => void;
  const tauri = mockTauri({
    [COMMAND]: undefined,
    repair_run: ({ progress }) => {
      send = (percent) => progress.onmessage({ stageIndex: 1, stageTotal: 1, percent });
      return result.promise;
    },
  });
  const statuses = () => tauri.callsTo(COMMAND).map((call) => (call as { value: ProgressBarState }).value);
  const stop = startTaskbarProgress();
  try {
    const repair = api.repairRun("sfcRepair");
    expect(statuses()).toEqual([NONE]);
    await vi.advanceTimersByTimeAsync(299);
    expect(statuses()).toEqual([NONE]);
    await vi.advanceTimersByTimeAsync(1);
    expect(statuses()).toEqual([NONE, INDETERMINATE]);

    const concurrent = beginOperation("cleanupRun");
    concurrent.report({ stageIndex: 1, stageTotal: 1, itemsDone: 2, itemsTotal: 4 });
    await vi.advanceTimersByTimeAsync(300);
    expect(statuses()).toEqual([NONE, INDETERMINATE]);

    send(27.6);
    await vi.advanceTimersByTimeAsync(0);
    send(27.9);
    await vi.advanceTimersByTimeAsync(0);
    expect(statuses()).toEqual([NONE, INDETERMINATE, { status: ProgressBarStatus.Normal, progress: 27 }]);

    result.resolve(RESULT);
    await expect(repair).resolves.toEqual(RESULT);
    const expected = [
      NONE,
      INDETERMINATE,
      { status: ProgressBarStatus.Normal, progress: 27 },
      { status: ProgressBarStatus.Normal, progress: 50 },
    ];
    expect(statuses()).toEqual(expected);

    concurrent.finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(statuses()).toEqual([...expected, NONE]);
  } finally {
    stop();
    vi.useRealTimers();
  }
});

it("follows a plain query refresh and clears when it finishes", async () => {
  vi.useFakeTimers();
  const report = deferred<ProgramsReport>();
  const tauri = mockTauri({
    [COMMAND]: undefined,
    programs_list: () => report.promise,
  });
  const statuses = () => tauri.callsTo(COMMAND).map((call) => (call as { value: ProgressBarState }).value);
  const stop = startTaskbarProgress();
  try {
    const refresh = queryClient.fetchQuery({ ...queries.programs, staleTime: 0 });
    await vi.advanceTimersByTimeAsync(299);
    expect(statuses()).toEqual([NONE]);

    await vi.advanceTimersByTimeAsync(1);
    expect(statuses()).toEqual([NONE, INDETERMINATE]);

    report.resolve(programsReport());
    await refresh;
    await vi.advanceTimersByTimeAsync(0);
    expect(statuses()).toEqual([NONE, INDETERMINATE, NONE]);
  } finally {
    stop();
    vi.useRealTimers();
  }
});

it.each([false, true])(
  "preserves the result and clears after a rejected taskbar call (operation failed %s)",
  async (failed) => {
    vi.useFakeTimers();
    const result = deferred<RepairResult>();
    const tauri = mockTauri({
      [COMMAND]: ({ value }: { value: ProgressBarState }) => {
        if (value.status === ProgressBarStatus.Indeterminate) return Promise.reject(new Error("Taskbar unavailable"));
      },
      repair_run: () => result.promise,
    });
    const stop = startTaskbarProgress();
    try {
      const running = api.repairRun("dismScan").catch((error: unknown) => error);
      await vi.advanceTimersByTimeAsync(300);
      if (failed) result.reject("Repair failed");
      else result.resolve(RESULT);
      expect(await running).toEqual(failed ? "Repair failed" : RESULT);
      expect(tauri.callsTo(COMMAND).map((call) => (call as { value: ProgressBarState }).value)).toEqual([
        NONE,
        INDETERMINATE,
        NONE,
      ]);
    } finally {
      stop();
      vi.useRealTimers();
    }
  },
);
