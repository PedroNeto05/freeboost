import type { DownloadEvent, Update } from "@tauri-apps/plugin-updater";
import { describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { startTaskbarProgress } from "@/lib/taskbar-progress";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { deferred } from "@/test/promises";
import { cs2benchStatus } from "@/test/fixtures";
import { seedQueries } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { useUpdater } from "./updater";

type OnEvent = (event: DownloadEvent) => void;

/** An `Update` whose download runs `script` (no plugin involved): only `downloadAndInstall` is used by the store. */
function fakeUpdate(script: (onEvent: OnEvent) => Promise<void> | void) {
  let calls = 0;
  const update = {
    downloadAndInstall: async (onEvent: OnEvent) => {
      calls++;
      await script(onEvent);
    },
  } as unknown as Update;
  return { update, calls: () => calls };
}

describe("useUpdater", () => {
  it("opens the automatic dialog only once per app start", () => {
    useUpdater.getState().promptOnce();
    expect(useUpdater.getState()).toMatchObject({ dialogOpen: true, prompted: true });

    useUpdater.getState().setDialogOpen(false);
    useUpdater.getState().promptOnce();
    expect(useUpdater.getState().dialogOpen).toBe(false);
  });

  it("does not prompt while a CS2 benchmark runs or is pending", () => {
    useCs2BenchStore.setState({ phase: "running" });
    useUpdater.getState().promptOnce();
    expect(useUpdater.getState()).toMatchObject({ dialogOpen: false, prompted: false });

    useCs2BenchStore.setState({ phase: "idle" });
    seedQueries({
      cs2bench: cs2benchStatus({
        pending: { profileId: "p", profileName: "P", stage: "after", startedAt: 0, restartDone: true },
      }),
    });
    useUpdater.getState().promptOnce();
    expect(useUpdater.getState().dialogOpen).toBe(false);

    // Benchmark over: the prompt still comes (it was deferred, not dropped).
    seedQueries({ cs2bench: cs2benchStatus() });
    useUpdater.getState().promptOnce();
    expect(useUpdater.getState().dialogOpen).toBe(true);
  });

  it("refuses to install during a CS2 benchmark without downloading anything", async () => {
    useCs2BenchStore.setState({ phase: "awaitingRestart" });
    const { update, calls } = fakeUpdate(() => {});

    await useUpdater.getState().install(update);

    expect(calls()).toBe(0);
    expect(useUpdater.getState()).toMatchObject({ phase: "error", error: i18n.t("layout:update.blockedByBench") });
  });

  it("tracks the download percentage, then installs and relaunches", async () => {
    const tauri = mockTauri({ "plugin:process|restart": undefined });
    const seen: (number | null)[] = [];
    const { update } = fakeUpdate((onEvent) => {
      onEvent({ event: "Started", data: { contentLength: 1000 } });
      seen.push(useUpdater.getState().progress);
      onEvent({ event: "Progress", data: { chunkLength: 333 } });
      seen.push(useUpdater.getState().progress);
      onEvent({ event: "Progress", data: { chunkLength: 900 } }); // more than announced: capped at 100
      seen.push(useUpdater.getState().progress);
      onEvent({ event: "Finished" });
      expect(useUpdater.getState().phase).toBe("installing");
    });

    await useUpdater.getState().install(update);

    expect(seen).toEqual([0, 33, 100]);
    expect(tauri.callsTo("plugin:process|restart")).toHaveLength(1);
  });

  it("keeps the progress unknown when the download size is not announced", async () => {
    const seen: (number | null)[] = [];
    const { update } = fakeUpdate((onEvent) => {
      onEvent({ event: "Started", data: {} });
      onEvent({ event: "Progress", data: { chunkLength: 500 } });
      seen.push(useUpdater.getState().progress);
      throw new Error("Network down");
    });

    await useUpdater.getState().install(update);

    expect(seen).toEqual([null]);
    expect(useUpdater.getState()).toMatchObject({ phase: "error", error: "Network down" });
  });

  it("shows download and install on the taskbar and clears after relaunch", async () => {
    vi.useFakeTimers();
    const command = "plugin:window|set_progress_bar";
    const tauri = mockTauri({ [command]: undefined, "plugin:process|restart": undefined });
    const finish = deferred();
    let send!: OnEvent;
    const { update } = fakeUpdate((onEvent) => {
      send = onEvent;
      return finish.promise;
    });
    const stopTaskbar = startTaskbarProgress();
    try {
      const installing = useUpdater.getState().install(update);
      send({ event: "Started", data: { contentLength: 1000 } });
      send({ event: "Progress", data: { chunkLength: 400 } });
      await vi.advanceTimersByTimeAsync(300);
      send({ event: "Finished" });
      await vi.advanceTimersByTimeAsync(0);
      finish.resolve();
      await installing;
      expect(tauri.callsTo(command)).toEqual([
        { label: "main", value: { status: "none" } },
        { label: "main", value: { status: "normal", progress: 40 } },
        { label: "main", value: { status: "indeterminate" } },
        { label: "main", value: { status: "none" } },
      ]);
    } finally {
      stopTaskbar();
      vi.useRealTimers();
    }
  });

  it("cannot be closed or started twice while downloading", async () => {
    const finish = deferred();
    const { update, calls } = fakeUpdate(() => finish.promise);
    mockTauri({ "plugin:process|restart": undefined });
    useUpdater.getState().setDialogOpen(true);

    const first = useUpdater.getState().install(update);
    expect(useUpdater.getState().phase).toBe("downloading");
    useUpdater.getState().setDialogOpen(false);
    expect(useUpdater.getState().dialogOpen).toBe(true);
    await useUpdater.getState().install(update);
    expect(calls()).toBe(1);

    finish.resolve();
    await first;
  });
});
