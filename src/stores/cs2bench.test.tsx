import { mockIPC } from "@tauri-apps/api/mocks";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Cs2BenchCompletionDialog } from "@/components/games/cs2-bench-dialogs";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import { CS2BENCH_DONE_EVENT, CS2BENCH_PROGRESS_EVENT, type Cs2BenchOutcome, type Cs2BenchRequest } from "@/lib/types";
import { useNavigation } from "@/stores/navigation";
import { operationPercent, useOperationProgress } from "@/stores/operation-progress";
import {
  cs2AwaitingRestartOutcome,
  cs2BenchOutcome,
  cs2BenchResult,
  cs2BenchStop,
  cs2benchStatus,
  cs2Progress,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { cs2BenchPercent, useCs2BenchStore } from "./cs2bench";

const REQUEST: Cs2BenchRequest = {
  profileId: "competitive",
  changes: [{ id: "game_mode", enabled: true }],
  actions: ["flush_dns"],
  createRestorePoint: true,
};

const store = () => useCs2BenchStore.getState();
const CS2_VIDEO = { page: "cs2", tab: "video" } as const;
const activeOperations = () => [...useOperationProgress.getState().active.values()];

function renderNotices(language: "en" | "pt-BR" = "en") {
  return renderWithProviders(<Cs2BenchCompletionDialog />, { language });
}

/** `cs2bench_run` held open until the test calls `finish` / `fail`. */
function heldRun() {
  const held: { finish: (outcome: Cs2BenchOutcome) => void; fail: (error: unknown) => void } = {
    finish: () => {},
    fail: () => {},
  };
  let resolveStarted!: () => void;
  const started = new Promise<void>((resolve) => {
    resolveStarted = resolve;
  });
  const tauri = mockTauri({
    cs2bench_run: () => {
      resolveStarted();
      return new Promise<Cs2BenchOutcome>((resolve, reject) => {
        held.finish = resolve;
        held.fail = reject;
      });
    },
    cs2bench_cancel: undefined,
  });
  let running!: Promise<void>;
  act(() => {
    running = store().run(REQUEST);
  });
  return { tauri, held, started, running: () => act(() => running) };
}

describe.each(TEST_LANGUAGES)("useCs2BenchStore (%s)", (language) => {
  it("runs the benchmark, follows the progress and keeps the comparison", async () => {
    const { user, container, rerender } = renderNotices(language);
    const { tauri, held, running } = heldRun();

    expect(store().phase).toBe("running");
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toEqual([{ request: REQUEST }]));
    const progress = cs2Progress({ percent: 40 });
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, progress);
    expect(store().progress).toEqual(progress);

    const outcome = cs2BenchOutcome({ result: cs2BenchResult({ profileName: "Competitive" }) });
    held.finish(outcome);
    await running();

    expect(store().phase).toBe("done");
    expect(store().outcome).toEqual(outcome);
    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.title") });
    const close = within(dialog).getByRole("button", { name: i18n.t("common:actions.close") });
    expect(within(dialog).getAllByRole("button")).toEqual([close]);
    expect(dialog).toHaveAccessibleDescription(expect.stringContaining(i18n.t("cs2bench:result.avgFps")));
    await user.keyboard("{Escape}");
    fireEvent.pointerDown(container);
    fireEvent.click(container);
    expect(dialog).toBeVisible();
    await user.click(close);
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(store().outcome).toEqual(outcome);
    rerender(<></>);
    rerender(<Cs2BenchCompletionDialog />);
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();

    // The listener is gone: a late progress event does not touch the finished benchmark.
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ percent: 99 }));
    expect(store().progress).toEqual(progress);
  });

  it("waits for a restart when the profile needs one", async () => {
    renderNotices(language);
    mockTauri({ cs2bench_run: cs2AwaitingRestartOutcome() });

    await act(() => store().run(REQUEST));

    expect(store().phase).toBe("awaitingRestart");
    expect(store().outcome?.awaitingRestart).toBe(true);
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("resumes through cs2bench_resume", async () => {
    renderNotices(language);
    const tauri = mockTauri({ cs2bench_resume: cs2BenchOutcome() });

    await act(() => store().resume());

    expect(tauri.callsTo("cs2bench_resume")).toHaveLength(1);
    expect(store().phase).toBe("done");
  });

  it("refreshes the status, results, tweaks and backups when it ends", async () => {
    renderNotices(language);
    mockTauri({ cs2bench_run: cs2BenchOutcome() });
    const keys = ["cs2bench", "cs2benchResults", "tweaks", "restorePoints", "gameBackups"] as const;
    for (const k of keys) queryClient.setQueryData(queries[k].queryKey, [] as never);

    await act(() => store().run(REQUEST));

    for (const k of keys) expect(queryClient.getQueryState(queries[k].queryKey)?.isInvalidated).toBe(true);
  });

  it("ignores a second run while one is running", async () => {
    renderNotices(language);
    const { tauri, held, running } = heldRun();
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    await act(() => store().run(REQUEST));
    await act(() => store().resume());
    expect(tauri.callsTo("cs2bench_run")).toHaveLength(1);

    held.finish(cs2BenchOutcome());
    await running();
  });

  it("shows the cancelled message with its own description", async () => {
    renderNotices(language);
    mockTauri({ cs2bench_run: () => Promise.reject(cs2BenchStop({ kind: "cancelled", message: "backend text" })) });

    await act(() => store().run(REQUEST));

    expect(store().phase).toBe("idle");
    expect(await screen.findByText(i18n.t("cs2bench:toast.cancelled"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cs2bench:toast.cancelledDescription"))).toBeInTheDocument();
    expect(screen.queryByText("backend text")).not.toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("does not promise fps_max was restored when it is still pending (cancelledPending)", async () => {
    renderNotices(language);
    const message = "fps_max will be restored when CS2 closes.";
    mockTauri({ cs2bench_run: () => Promise.reject(cs2BenchStop({ kind: "cancelledPending", message })) });

    await act(() => store().run(REQUEST));

    expect(await screen.findByText(i18n.t("cs2bench:toast.cancelled"))).toBeInTheDocument();
    expect(screen.getByText(message)).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:toast.cancelledDescription"))).not.toBeInTheDocument();
  });

  it("says the benchmark is still pending when the resume is paused or blocked (stillPending)", async () => {
    renderNotices(language);
    const message = "Steam is closed.";
    mockTauri({ cs2bench_resume: () => Promise.reject(cs2BenchStop({ kind: "stillPending", message })) });

    await act(() => store().resume());

    expect(store().phase).toBe("idle");
    expect(await screen.findByText(i18n.t("cs2bench:toast.stillPending"))).toBeInTheDocument();
    expect(screen.getByText(message)).toBeInTheDocument();
  });

  it("shows the backend reason when it fails", async () => {
    renderNotices(language);
    mockTauri({ cs2bench_run: () => Promise.reject(cs2BenchStop({ kind: "failed", message: "CS2 did not open." })) });

    await act(() => store().run(REQUEST));

    expect(await screen.findByText(i18n.t("cs2bench:toast.stopped"))).toBeInTheDocument();
    expect(screen.getByText("CS2 did not open.")).toBeInTheDocument();
  });

  it("shows a plain backend error (not a Cs2BenchStop) as a failure", async () => {
    renderNotices(language);
    mockTauri({ cs2bench_run: rejectWith("Another benchmark is running.") });

    await act(() => store().run(REQUEST));

    expect(await screen.findByText(i18n.t("cs2bench:toast.stopped"))).toBeInTheDocument();
    expect(screen.getByText("Another benchmark is running.")).toBeInTheDocument();
  });

  it("picks the message by kind, never by the (translated) text", async () => {
    renderNotices(language);
    // A failure whose text happens to read like a cancellation is still a failure.
    const message = i18n.t("cs2bench:toast.cancelled");
    mockTauri({ cs2bench_run: () => Promise.reject(cs2BenchStop({ kind: "failed", message })) });

    await act(() => store().run(REQUEST));

    expect(await screen.findByText(i18n.t("cs2bench:toast.stopped"))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:toast.cancelledDescription"))).not.toBeInTheDocument();
  });

  it("cancels once, even when asked twice", async () => {
    renderNotices(language);
    const { tauri, held, running } = heldRun();
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    act(() => store().cancel());
    act(() => store().cancel());
    expect(store().cancelling).toBe(true);
    await waitFor(() => expect(tauri.callsTo("cs2bench_cancel")).toHaveLength(1));

    held.fail(cs2BenchStop({ kind: "cancelled" }));
    await running();
    expect(store().phase).toBe("idle");
    expect(store().cancelling).toBe(false);
  });

  it("does nothing when cancelling with no benchmark running", () => {
    const tauri = mockTauri();
    act(() => store().cancel());
    expect(store().cancelling).toBe(false);
    expect(tauri.callsTo("cs2bench_cancel")).toEqual([]);
  });

  it("lets the user try to cancel again when the cancel fails", async () => {
    renderNotices(language);
    const { tauri, held, running } = heldRun();
    tauri.on("cs2bench_cancel", rejectWith("Access denied"));
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    act(() => store().cancel());

    expect(await screen.findByText(i18n.t("cs2bench:toast.cancelFailed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied")).toBeInTheDocument();
    expect(store().cancelling).toBe(false);
    expect(store().phase).toBe("running");

    held.finish(cs2BenchOutcome());
    await running();
  });

  it("dismisses the result, but never a running benchmark", async () => {
    renderNotices(language);
    const { tauri, held, running } = heldRun();
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    act(() => store().dismiss());
    expect(store().phase).toBe("running");

    held.finish(cs2BenchOutcome());
    await running();
    act(() => store().dismiss());
    expect(store().phase).toBe("idle");
    expect(store().outcome).toBeNull();
  });

  it("reports shared progress in the sidebar, advances, never goes back and clears when finished", async () => {
    vi.useFakeTimers();
    try {
      useNavigation.getState().goTo({ page: "cs2", tab: "video" });
      renderWithProviders(<SidebarOperationProgress />, { language, sidebar: true });
      const { tauri, held, started, running } = heldRun();
      await act(() => started);

      expect(activeOperations()).toHaveLength(1);
      expect(activeOperations()[0]).toMatchObject({
        label: "cs2Bench",
        destination: CS2_VIDEO,
      });
      expect(operationPercent(activeOperations()[0]?.update)).toBeNull();

      act(() => vi.advanceTimersByTime(1_000));
      const bar = screen.getByRole("progressbar", { name: i18n.t("common:progress.operations.cs2Bench") });
      expect(bar).not.toHaveAttribute("aria-valuenow");

      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "before", round: 1, totalRounds: 2 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBe(0);
      expect(bar).toHaveAttribute("aria-valuenow", "0");

      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "before", round: 2, totalRounds: 2 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBe(25);
      expect(bar).toHaveAttribute("aria-valuenow", "25");

      // Extra round raises totalRounds: bar never goes backwards.
      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "before", round: 2, totalRounds: 3 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBe(25);
      expect(bar).toHaveAttribute("aria-valuenow", "25");

      // Outside rounds: unknown percentage becomes a moving bar.
      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ phase: "applyingVideo", stage: null, round: 0 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBeNull();
      expect(bar).not.toHaveAttribute("aria-valuenow");

      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "after", round: 1, totalRounds: 2 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBe(50);
      expect(bar).toHaveAttribute("aria-valuenow", "50");

      await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "after", round: 2, totalRounds: 2 }));
      expect(operationPercent(activeOperations()[0]?.update)).toBe(75);
      expect(bar).toHaveAttribute("aria-valuenow", "75");

      held.finish(cs2BenchOutcome());
      await running();
      expect(activeOperations()).toEqual([]);
      expect(screen.queryByRole("progressbar")).toBeNull();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("useCs2BenchStore.attach (screen reloaded in the middle of a run)", () => {
  it("follows the progress again and finishes with the done event", async () => {
    renderNotices();
    const tauri = mockTauri({ cs2bench_status: cs2benchStatus({ installed: true, running: true }) });

    await act(() => store().attach());
    expect(store().phase).toBe("running");
    expect(tauri.callsTo("cs2bench_status")).toHaveLength(1);

    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ percent: 70 }));
    expect(store().progress?.percent).toBe(70);

    const outcome = cs2BenchOutcome({ result: cs2BenchResult({ profileName: "Competitive" }) });
    await tauri.emit(CS2BENCH_DONE_EVENT, { outcome, error: null });
    expect(store().phase).toBe("done");
    expect(store().outcome).toEqual(outcome);
    expect(await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.title") })).toBeVisible();
  });

  it("shows the stop reason from the done event", async () => {
    renderNotices();
    const tauri = mockTauri({ cs2bench_status: cs2benchStatus({ installed: true, running: true }) });
    await act(() => store().attach());

    await tauri.emit(CS2BENCH_DONE_EVENT, {
      outcome: null,
      error: cs2BenchStop({ kind: "stillPending", message: "Steam is closed." }),
    });

    expect(store().phase).toBe("idle");
    expect(await screen.findByText(i18n.t("cs2bench:toast.stillPending"))).toBeInTheDocument();
    expect(screen.getByText("Steam is closed.")).toBeInTheDocument();
  });

  it("goes back to idle when the benchmark ended before it subscribed", async () => {
    mockTauri({ cs2bench_status: cs2benchStatus({ installed: true, running: false }) });
    await act(() => store().attach());
    expect(store().phase).toBe("idle");
  });

  it("goes back to idle when the status cannot be read", async () => {
    mockTauri({ cs2bench_status: rejectWith("boom") });
    await act(() => store().attach());
    expect(store().phase).toBe("idle");
  });

  it("does nothing while this screen already follows a run", async () => {
    const { tauri, held, running } = heldRun();
    tauri.on("cs2bench_status", cs2benchStatus({ running: true }));
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    await act(() => store().attach());
    expect(tauri.callsTo("cs2bench_status")).toEqual([]);

    held.finish(cs2BenchOutcome());
    await running();
  });
});

describe("useCs2BenchStore shared progress lifecycle", () => {
  it("clears shared progress after failure, cancel and awaiting restart", async () => {
    // Failure
    mockTauri({ cs2bench_run: () => Promise.reject(cs2BenchStop({ kind: "failed", message: "CS2 did not open." })) });
    await act(() => store().run(REQUEST));
    expect(activeOperations()).toEqual([]);

    // Cancel
    const { tauri, held, running } = heldRun();
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(activeOperations()).toHaveLength(1);
    act(() => store().cancel());
    held.fail(cs2BenchStop({ kind: "cancelled" }));
    await running();
    expect(activeOperations()).toEqual([]);

    // Restart pending
    mockTauri({ cs2bench_run: cs2AwaitingRestartOutcome() });
    await act(() => store().run(REQUEST));
    expect(store().phase).toBe("awaitingRestart");
    expect(activeOperations()).toEqual([]);
  });

  it("clears shared progress when subscribing to progress events fails on run", async () => {
    mockIPC(() => Promise.reject("listen failed"));
    await act(() => store().run(REQUEST));
    expect(store().phase).toBe("idle");
    expect(activeOperations()).toEqual([]);
  });

  it("begins, advances and clears shared progress on resume after restart", async () => {
    let finish!: (outcome: Cs2BenchOutcome) => void;
    let fail!: (error: unknown) => void;
    const tauri = mockTauri({
      cs2bench_resume: () =>
        new Promise<Cs2BenchOutcome>((resolve, reject) => {
          finish = resolve;
          fail = reject;
        }),
    });

    let resuming!: Promise<void>;
    act(() => {
      resuming = store().resume();
    });
    await waitFor(() => expect(tauri.callsTo("cs2bench_resume")).toHaveLength(1));
    expect(activeOperations()).toHaveLength(1);
    expect(activeOperations()[0]).toMatchObject({ label: "cs2Bench", destination: CS2_VIDEO });

    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "after", round: 1, totalRounds: 2 }));
    expect(operationPercent(activeOperations()[0]?.update)).toBe(50);

    finish(cs2BenchOutcome());
    await act(() => resuming);
    expect(activeOperations()).toEqual([]);

    // Resume failure also clears the operation.
    act(() => {
      resuming = store().resume();
    });
    await waitFor(() => expect(tauri.callsTo("cs2bench_resume")).toHaveLength(2));
    expect(activeOperations()).toHaveLength(1);
    fail(cs2BenchStop({ kind: "stillPending", message: "Steam is closed." }));
    await act(() => resuming);
    expect(activeOperations()).toEqual([]);
  });

  it("begins, advances and clears shared progress on attach in every ending", async () => {
    const tauri = mockTauri({ cs2bench_status: cs2benchStatus({ installed: true, running: true }) });

    // Done with result
    await act(() => store().attach());
    expect(activeOperations()).toHaveLength(1);
    expect(activeOperations()[0]).toMatchObject({ label: "cs2Bench", destination: CS2_VIDEO });
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "after", round: 1, totalRounds: 2 }));
    expect(operationPercent(activeOperations()[0]?.update)).toBe(50);
    await tauri.emit(CS2BENCH_DONE_EVENT, { outcome: cs2BenchOutcome(), error: null });
    expect(activeOperations()).toEqual([]);

    // Done with awaitingRestart
    await act(() => store().attach());
    expect(activeOperations()).toHaveLength(1);
    await tauri.emit(CS2BENCH_DONE_EVENT, { outcome: cs2AwaitingRestartOutcome(), error: null });
    expect(activeOperations()).toEqual([]);

    // Done with cancel / failure
    await act(() => store().attach());
    expect(activeOperations()).toHaveLength(1);
    await tauri.emit(CS2BENCH_DONE_EVENT, { outcome: null, error: cs2BenchStop({ kind: "cancelled" }) });
    expect(activeOperations()).toEqual([]);

    // Already finished before status check
    tauri.on("cs2bench_status", cs2benchStatus({ installed: true, running: false }));
    await act(() => store().attach());
    expect(activeOperations()).toEqual([]);

    // Status read failure
    tauri.on("cs2bench_status", rejectWith("boom"));
    await act(() => store().attach());
    expect(activeOperations()).toEqual([]);
  });

  it("clears shared progress when subscribing to events fails on attach", async () => {
    mockIPC(() => Promise.reject("listen failed"));
    await act(() => store().attach());
    expect(store().phase).toBe("idle");
    expect(activeOperations()).toEqual([]);
  });

  it("calculates benchmark percentage across stages and never goes backwards", () => {
    expect(cs2BenchPercent(null)).toBeNull();
    expect(cs2BenchPercent(cs2Progress({ stage: null, round: 0 }))).toBeNull();
    expect(cs2BenchPercent(cs2Progress({ stage: "applying", round: 1 }))).toBeNull();
    expect(cs2BenchPercent(cs2Progress({ stage: "before", round: 0, totalRounds: 2 }))).toBeNull();
    expect(cs2BenchPercent(cs2Progress({ stage: "before", round: 1, totalRounds: 0 }))).toBeNull();
    expect(cs2BenchPercent(cs2Progress({ stage: "before", round: 1, totalRounds: 2 }))).toBe(0);
    expect(cs2BenchPercent(cs2Progress({ stage: "before", round: 2, totalRounds: 2 }))).toBe(25);
    expect(cs2BenchPercent(cs2Progress({ stage: "after", round: 1, totalRounds: 2 }))).toBe(50);
    expect(cs2BenchPercent(cs2Progress({ stage: "after", round: 2, totalRounds: 2 }))).toBe(75);
    expect(cs2BenchPercent(cs2Progress({ stage: "before", round: 2, totalRounds: 3 }), 25)).toBe(25);
  });
});
