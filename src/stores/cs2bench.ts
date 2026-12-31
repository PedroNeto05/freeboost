// Benchmark do CS2 fora dos componentes: o progresso continua ao trocar de tela, e o diálogo de
// "continuar depois de reiniciar" (App) e a seção da tela do CS2 usam o mesmo estado.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/lib/toast";
import { create } from "zustand";

import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import { asCommandError, stopListening } from "@/lib/tauri-events";
import { useCs2BenchNotices } from "@/stores/cs2-bench-notice";
import { beginOperation, type OperationScope } from "@/stores/operation-progress";
import {
  CS2BENCH_DONE_EVENT,
  CS2BENCH_PROGRESS_EVENT,
  type Cs2BenchDone,
  type Cs2BenchOutcome,
  type Cs2BenchProgress,
  type Cs2BenchRequest,
  type Cs2BenchStop,
} from "@/lib/types";

/** idle · running · awaitingRestart (perfil aplicado, falta reiniciar) · done (comparativo pronto). */
export type Cs2BenchUiPhase = "idle" | "running" | "awaitingRestart" | "done";

const OPERATION_SCOPE: OperationScope = {
  destination: { page: "cs2", tab: "video" },
};

// Each stage counts its own rounds: both together make the bar, so it never goes back between Before and After.
export function cs2BenchPercent(progress: Cs2BenchProgress | null, previous: number | null = null): number | null {
  if (!progress?.stage || progress.round <= 0 || progress.totalRounds <= 0) return null;
  if (progress.stage !== "before" && progress.stage !== "after") return null;
  const completed = (progress.stage === "after" ? progress.totalRounds : 0) + progress.round - 1;
  const percent = Math.max(0, Math.min(100, (completed / (progress.totalRounds * 2)) * 100));
  return previous === null ? percent : Math.max(previous, percent);
}

interface Cs2BenchState {
  phase: Cs2BenchUiPhase;
  progress: Cs2BenchProgress | null;
  percent: number | null;
  cancelling: boolean;
  outcome: Cs2BenchOutcome | null;
  run: (request: Cs2BenchRequest) => Promise<void>;
  resume: () => Promise<void>;
  /** O backend está rodando e esta tela não (webview recarregado no meio): volta a acompanhar. */
  attach: () => Promise<void>;
  cancel: () => void;
  dismiss: () => void;
}

let unlisteners: UnlistenFn[] = [];
function stopAll() {
  const fns = unlisteners;
  unlisteners = [];
  fns.forEach(stopListening);
}

export const useCs2BenchStore = create<Cs2BenchState>()((set, get) => {
  let operation: ReturnType<typeof beginOperation> | null = null;
  let highestPercent: number | null = null;

  function finishOperation() {
    operation?.finish();
    operation = null;
    highestPercent = null;
  }

  function startOperation() {
    finishOperation();
    operation = beginOperation("cs2Bench", OPERATION_SCOPE);
  }

  async function listenProgress() {
    unlisteners.push(
      await listen<Cs2BenchProgress>(CS2BENCH_PROGRESS_EVENT, (event) => {
        if (get().phase !== "running") return;
        const percent = cs2BenchPercent(event.payload, highestPercent);
        if (percent !== null) highestPercent = percent;
        set({ progress: event.payload, percent });
        operation?.report({ stageIndex: 1, stageTotal: 1, percent });
      }),
    );
  }

  function finished(outcome: Cs2BenchOutcome) {
    set({ phase: outcome.awaitingRestart ? "awaitingRestart" : "done", outcome });
    if (outcome.result) useCs2BenchNotices.getState().show({ kind: "current", result: outcome.result });
  }

  // Decide pelo `kind` do backend (nunca pelo texto, que muda com o idioma).
  function failed(error: unknown) {
    set({ phase: "idle", progress: null, percent: null });
    // Erro de `cs2bench_run`/`cs2bench_resume`.
    const stop = asCommandError(error) as Cs2BenchStop | null;
    if (stop?.kind === "cancelled")
      toast(i18n.t("cs2bench:toast.cancelled"), {
        description: i18n.t("cs2bench:toast.cancelledDescription"),
        persistent: true,
      });
    // Cancelado com o fps_max pendente: não promete o que não aconteceu.
    else if (stop?.kind === "cancelledPending")
      toast.warning(i18n.t("cs2bench:toast.cancelled"), { description: stop.message });
    // Retomada pausada ou bloqueada: o benchmark continua pendente (nada foi fechado nem descartado).
    else if (stop?.kind === "stillPending")
      toast.warning(i18n.t("cs2bench:toast.stillPending"), { description: stop.message });
    else useCs2BenchNotices.getState().show({ kind: "error", reason: stop?.message ?? errorMessage(error) });
  }

  function settle() {
    stopAll();
    finishOperation();
    set({ cancelling: false });
    // Vídeo, tweaks, ponto de restauração, resultados e backups dos arquivos do CS2 podem ter mudado.
    void invalidate("cs2bench", "cs2benchResults", "tweaks", "restorePoints", "gameBackups");
  }

  async function execute(call: () => Promise<Cs2BenchOutcome>) {
    if (get().phase === "running") return;
    set({ phase: "running", progress: null, percent: null, cancelling: false, outcome: null });
    startOperation();
    try {
      stopAll();
      await listenProgress();
      finished(await call());
    } catch (error) {
      failed(error);
    } finally {
      settle();
    }
  }

  return {
    phase: "idle",
    progress: null,
    percent: null,
    cancelling: false,
    outcome: null,
    run: (request) => execute(() => api.cs2benchRun(request)),
    resume: () => execute(() => api.cs2benchResume()),
    attach: async () => {
      if (get().phase === "running") return;
      set({ phase: "running", progress: null, percent: null, cancelling: false, outcome: null });
      startOperation();
      stopAll();
      try {
        await listenProgress();
        unlisteners.push(
          await listen<Cs2BenchDone>(CS2BENCH_DONE_EVENT, (event) => {
            const { outcome, error } = event.payload;
            if (outcome) finished(outcome);
            else failed(error);
            settle();
          }),
        );
        // Pode ter terminado entre a consulta do status e a inscrição nos eventos.
        const status = await api.cs2benchStatus();
        if (!status.running && get().phase === "running") {
          set({ phase: "idle", progress: null, percent: null });
          settle();
        }
      } catch {
        set({ phase: "idle", progress: null, percent: null });
        settle();
      }
    },
    cancel: () => {
      if (get().phase !== "running" || get().cancelling) return;
      set({ cancelling: true });
      api.cs2benchCancel().catch((error: unknown) => {
        set({ cancelling: false });
        toast.error(i18n.t("cs2bench:toast.cancelFailed"), { description: errorMessage(error) });
      });
    },
    dismiss: () => {
      if (get().phase !== "running") set({ phase: "idle", outcome: null, progress: null, percent: null });
    },
  };
});
