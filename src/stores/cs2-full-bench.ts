import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/lib/toast";
import { create } from "zustand";

import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import { asCommandError, stopListening } from "@/lib/tauri-events";
import {
  CS2BENCH_FULL_PROGRESS_EVENT,
  type Cs2FullBenchLevel,
  type Cs2FullBenchProgress,
  type Cs2FullBenchReport,
  type Cs2FullBenchStop,
} from "@/lib/types";
import { useCs2BenchNotices } from "@/stores/cs2-bench-notice";
import { beginOperation, type OperationScope } from "@/stores/operation-progress";

const OPERATION_SCOPE: OperationScope = {
  destination: { page: "cs2", tab: "video" },
};

/** Completed rounds over the current total; extra or repeated rounds raise the total, so never go backwards. */
export function cs2FullBenchPercent(
  progress: Cs2FullBenchProgress | null,
  previous: number | null = null,
): number | null {
  if (!progress || progress.round <= 0 || progress.totalRounds <= 0) return null;
  const percent = Math.max(0, Math.min(100, ((progress.round - 1) / progress.totalRounds) * 100));
  return previous === null ? percent : Math.max(previous, percent);
}

interface FullBenchmarkState {
  running: boolean;
  cancelling: boolean;
  plannedRounds: number | null;
  progress: Cs2FullBenchProgress | null;
  percent: number | null;
  report: Cs2FullBenchReport | null;
  run: (videoTarget: string, level?: Cs2FullBenchLevel, plannedRounds?: number) => void;
  cancel: () => void;
  cancelAndWait: () => Promise<void>;
}

export const useCs2FullBench = create<FullBenchmarkState>()((set, get) => {
  let task: Promise<void> | undefined;

  function sendCancel() {
    void api.cs2benchFullCancel().catch((error: unknown) => {
      set({ cancelling: false });
      toast.error(i18n.t("cs2bench:toast.cancelFailed"), { description: errorMessage(error) });
    });
  }

  async function execute(videoTarget: string, level: Cs2FullBenchLevel) {
    const operation = beginOperation("cs2FullBench", OPERATION_SCOPE);
    let highestPercent: number | null = null;
    let unlisten: UnlistenFn | undefined;
    try {
      unlisten = await listen<Cs2FullBenchProgress>(CS2BENCH_FULL_PROGRESS_EVENT, ({ payload }) => {
        const { progress, cancelling } = get();
        const percent = cs2FullBenchPercent(payload, highestPercent);
        if (percent !== null) highestPercent = percent;
        set({ progress: payload, percent });
        operation.report({ stageIndex: 1, stageTotal: 1, percent });
        if (!progress && cancelling) sendCancel();
      });
      if (get().cancelling) return;
      // Só substitui o relatório anterior quando o novo teste de fato gera relatório.
      const report = await api.cs2benchFullRun(videoTarget, level);
      set({ report });
      useCs2BenchNotices.getState().show({ kind: "full", report });
    } catch (error) {
      const stop = asCommandError(error) as Cs2FullBenchStop | null;
      const report = stop?.report;
      if (report) set({ report });
      if (stop?.kind === "cancelledPending") {
        toast.warning(i18n.t("cs2bench:full.cancelled"), { description: stop.message });
      } else if (stop?.kind === "cancelled") {
        if (!report) toast(i18n.t("cs2bench:full.cancelled"));
      } else {
        const reason = stop?.message ?? errorMessage(error);
        useCs2BenchNotices.getState().show(report ? { kind: "full", report, reason } : { kind: "error", reason });
      }
    } finally {
      operation.finish();
      stopListening(unlisten);
      set({ running: false, cancelling: false, plannedRounds: null, progress: null, percent: null });
      void invalidate("cs2bench");
    }
  }

  return {
    running: false,
    cancelling: false,
    plannedRounds: null,
    progress: null,
    percent: null,
    report: null,
    run: (videoTarget, level = "quick", plannedRounds) => {
      if (get().running) return;
      set({ running: true, cancelling: false, plannedRounds: plannedRounds ?? null, progress: null, percent: null });
      task = execute(videoTarget, level);
    },
    cancel: () => {
      if (!get().running || get().cancelling) return;
      set({ cancelling: true });
      if (get().progress) sendCancel();
    },
    cancelAndWait: async () => {
      get().cancel();
      await task;
    },
  };
});
