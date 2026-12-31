import { expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import type { OperationLabel } from "@/lib/operation-progress";
import { queries, queryClient, refetchLocalizedQueries } from "@/lib/queries";
import { useOperationProgress } from "@/stores/operation-progress";
import { pending } from "@/test/promises";
import { mockTauri, type TauriMocks } from "@/test/tauri";
import type { Cs2VideoRequest } from "./types";

const visible = () =>
  [...useOperationProgress.getState().active.values()].filter((o) => o.visible).map(({ label }) => label);

// Regression: these checks and actions ran without any progress bar.
it.each<[keyof TauriMocks, OperationLabel, () => Promise<unknown>]>([
  ["run_action", "dnsFlush", () => api.runAction("flush-dns")],
  ["run_action", "standbyPurge", () => api.runAction("purge-standby")],
  ["memory_empty_cache", "standbyPurge", () => api.memoryEmptyCache()],
  ["anticheat_status", "anticheat", () => api.anticheatStatus()],
  ["cs2_autoexec_status", "autoexecCheck", () => api.cs2AutoexecStatus("x")],
  ["cs2_autoexec_save", "autoexecSave", () => api.cs2AutoexecSave("x")],
  ["cs2_autoexec_undo", "autoexecSave", () => api.cs2AutoexecUndo("x")],
  ["cs2bench_status", "cs2Check", () => api.cs2benchStatus()],
  ["cs2bench_apply_video", "cs2VideoApply", () => api.cs2benchApplyVideo({} as Cs2VideoRequest)],
  ["cs2bench_revert_video", "cs2VideoRevert", () => api.cs2benchRevertVideo("x")],
  ["cs2bench_full_restore", "cs2VideoRevert", () => api.cs2benchFullRestore()],
  ["cs2bench_discard", "cs2Discard", () => api.cs2benchDiscard()],
  ["startup_set_enabled", "startupToggle", () => api.startupSetEnabled("x", true)],
])("%s shows the %s bar", async (command, label, run) => {
  vi.useFakeTimers();
  try {
    mockTauri({ [command]: pending });
    void run();
    await vi.advanceTimersByTimeAsync(300);
    expect(visible()).toEqual([label]);
  } finally {
    vi.useRealTimers();
  }
});

it("shows a bar while looking for an update", async () => {
  vi.useFakeTimers();
  try {
    mockTauri({ "plugin:updater|check": pending });
    // The test cleanup cancels the check that never answers.
    queryClient.fetchQuery(queries.update).catch(() => {});
    await vi.advanceTimersByTimeAsync(300);
    expect(visible()).toEqual(["updateCheck"]);
  } finally {
    vi.useRealTimers();
  }
});

// Regression: changing the language repeats almost every read, and each one filled the sidebar.
it("shows one bar while the language change repeats the reads", async () => {
  const reads = [queries.tweaks, queries.games];
  const tauri = mockTauri({ list_tweaks: [], games_list: [] });
  for (const query of reads) await queryClient.prefetchQuery(query as never);
  tauri.on("list_tweaks", pending);
  tauri.on("games_list", pending);
  vi.useFakeTimers();
  try {
    void refetchLocalizedQueries();
    await vi.advanceTimersByTimeAsync(300);
    expect(tauri.callsTo("list_tweaks")).toHaveLength(2);
    expect(tauri.callsTo("games_list")).toHaveLength(2);
    expect(visible()).toEqual(["startup"]);
  } finally {
    vi.useRealTimers();
  }
});
