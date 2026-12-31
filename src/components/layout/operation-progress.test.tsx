import { act, screen } from "@testing-library/react";
import type { Channel } from "@tauri-apps/api/core";
import { describe, expect, it, vi } from "vitest";
import { OperationProgress } from "./operation-progress";
import { SidebarOperationProgress } from "./sidebar-operation-progress";
import { api } from "@/lib/api";
import i18n from "@/lib/i18n";
import type { ProgressUpdate } from "@/lib/operation-progress";
import { beginOperation, operationPercent, useOperationProgress } from "@/stores/operation-progress";
import { useNavigation } from "@/stores/navigation";
import { actionResult } from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";

describe.each(TEST_LANGUAGES)("Shared progress (%s)", (language) => {
  it("delays quick operations for 300 ms, renders both states and clears timers when operations settle", async () => {
    vi.useFakeTimers();
    try {
      useNavigation.getState().goTo({ page: "optimizations", tab: "action" });
      const slow = deferred<ReturnType<typeof actionResult>>();
      let nativeProgress: Channel<ProgressUpdate> | undefined;
      const nextStage = () => nativeProgress?.onmessage({ stageIndex: 2, stageTotal: 2, stage: "sfc", percent: 12.3 });
      mockTauri({
        run_action: ({ id, progress }) => {
          if (id !== "repair-system") return actionResult();
          nativeProgress = progress;
          progress?.onmessage({ stageIndex: 1, stageTotal: 2, stage: "dism" });
          return slow.promise;
        },
      });
      renderWithProviders(<SidebarOperationProgress />, { language, sidebar: true });
      await act(async () => {
        await api.runAction("flush-dns");
      });
      const second = beginOperation("cleanupRun");
      await act(async () => {
        await api.runAction("network-reset");
      });
      let repair!: Promise<unknown>;
      act(() => {
        repair = api.runAction("repair-system").catch((error: unknown) => error);
      });
      act(() => vi.advanceTimersByTime(299));
      expect(screen.queryByRole("progressbar")).toBeNull();

      act(() => vi.advanceTimersByTime(1));
      const barName = i18n.t("common:progress.operations.systemRepair");
      const bar = screen.getByRole("progressbar", { name: barName });
      expect(bar).not.toHaveAttribute("aria-valuenow");
      expect(screen.getAllByRole("progressbar")).toHaveLength(2);
      expect(screen.getByText(i18n.t("common:progress.stage", { index: "1", total: "2", name: "DISM" }))).toBeVisible();
      expect(screen.getAllByText(i18n.t("common:progress.elapsed", { duration: "0 s" }))).toHaveLength(2);

      act(() => vi.advanceTimersByTime(1_000));
      expect(screen.getAllByText(i18n.t("common:progress.elapsed", { duration: "1 s" }))).toHaveLength(2);

      act(nextStage);
      expect(bar).toHaveAttribute("aria-valuenow", "12.3");
      expect(screen.getByText(language === "en" ? "12.3%" : "12,3%")).toBeVisible();
      expect(screen.getByText(i18n.t("common:progress.stage", { index: "2", total: "2", name: "SFC" }))).toBeVisible();
      await act(async () => {
        slow.reject("tool failed");
        expect(await repair).toBe("tool failed");
      });
      expect(screen.queryByRole("progressbar", { name: barName })).toBeNull();
      expect(screen.getAllByRole("progressbar")).toHaveLength(1);
      act(second.finish);
      act(nextStage); // A late native update cannot revive a finished operation.
      expect(screen.queryByRole("progressbar")).toBeNull();
      expect(useOperationProgress.getState().active.size).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("renders only the requested operations inside a dialog", () => {
    vi.useFakeTimers();
    try {
      renderWithProviders(<OperationProgress only={["profile"]} />, { language });
      const profile = beginOperation("profile");
      const other = beginOperation("cleanupRun");
      act(() => vi.advanceTimersByTime(300));
      expect(screen.getAllByRole("progressbar")).toHaveLength(1);
      expect(screen.getByRole("progressbar", { name: i18n.t("common:progress.operations.profile") })).toBeVisible();
      act(() => {
        profile.finish();
        other.finish();
      });
      expect(screen.queryByRole("progressbar")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

const counts = (itemsDone: number, itemsTotal: number) => ({ stageIndex: 1, stageTotal: 1, itemsDone, itemsTotal });

// Regression: cleaning a single category stayed at 0% until it ended, which looks stuck.
it("shows no percentage for a count of one item", () => {
  expect(operationPercent(counts(0, 1))).toBeNull();
  expect(operationPercent(counts(1, 4))).toBe(25);
});
