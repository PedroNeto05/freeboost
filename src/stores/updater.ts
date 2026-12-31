// Estado da atualização do app. A checagem em si é a query `queries.update` (uma vez por abertura);
// aqui fica só o que é de interface: diálogo aberto e o andamento do download/instalação.
import { useQuery } from "@tanstack/react-query";
import { create } from "zustand";
import { relaunch } from "@tauri-apps/plugin-process";
import type { Update } from "@tauri-apps/plugin-updater";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { queries, queryClient, REPAIR_RUN_MUTATION_KEY, useRepairRunning } from "@/lib/queries";
import type { Cs2BenchStatus } from "@/lib/types";
import { useCs2BenchStore, type Cs2BenchUiPhase } from "@/stores/cs2bench";
import { beginOperation } from "@/stores/operation-progress";

const UPDATE_DOWNLOAD_TIMEOUT_MS = 15 * 60_000;

/**
 * Benchmark do CS2 rodando ou pendente (perfil aplicado esperando reinício, ou interrompido): o
 * instalador fecharia o app no meio e o comparativo/restauração do fps_max se perderia.
 * Enquanto o status ainda não chegou (abertura do app), conta como ocupado para o diálogo
 * automático não aparecer por cima do "Continuar o benchmark?".
 */
function isBenchBusy(phase: Cs2BenchUiPhase, status: Cs2BenchStatus | undefined, statusLoading: boolean) {
  return phase === "running" || phase === "awaitingRestart" || statusLoading || (status?.pending ?? null) !== null;
}

/** Quando presente, explica por que o instalador não pode fechar o FreeBoost agora. */
export function useUpdateBlockReason() {
  const phase = useCs2BenchStore((s) => s.phase);
  const { data: status, isPending } = useQuery(queries.cs2bench);
  const repairRunning = useRepairRunning();
  if (repairRunning) return "blockedByRepair";
  return isBenchBusy(phase, status, isPending) ? "blockedByBench" : null;
}

function updateBlockReasonNow() {
  if (queryClient.isMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) > 0) return "blockedByRepair";
  const state = queryClient.getQueryState<Cs2BenchStatus>(queries.cs2bench.queryKey);
  return isBenchBusy(useCs2BenchStore.getState().phase, state?.data, state?.status === "pending")
    ? "blockedByBench"
    : null;
}

export type UpdatePhase = "idle" | "downloading" | "installing" | "error";

interface UpdaterState {
  dialogOpen: boolean;
  /** O diálogo automático já apareceu nesta abertura (não reabre sozinho depois de "Agora não"). */
  prompted: boolean;
  phase: UpdatePhase;
  /** 0–100; null enquanto o tamanho do download é desconhecido. */
  progress: number | null;
  error: string | null;
  /** Abre o diálogo automaticamente, só na primeira vez. */
  promptOnce: () => void;
  setDialogOpen: (open: boolean) => void;
  install: (update: Update) => Promise<void>;
}

export const useUpdater = create<UpdaterState>()((set, get) => ({
  dialogOpen: false,
  prompted: false,
  phase: "idle",
  progress: null,
  error: null,

  promptOnce: () => {
    if (!get().prompted && !updateBlockReasonNow()) set({ prompted: true, dialogOpen: true });
  },

  setDialogOpen: (open) => {
    const { phase } = get();
    // Durante o download/instalação o diálogo não fecha.
    if (!open && (phase === "downloading" || phase === "installing")) return;
    set({ dialogOpen: open, prompted: true });
  },

  install: async (update) => {
    const { phase } = get();
    if (phase === "downloading" || phase === "installing") return;
    const blocked = updateBlockReasonNow();
    if (blocked) {
      set({ phase: "error", error: i18n.t(`layout:update.${blocked}`) });
      return;
    }
    set({ phase: "downloading", progress: null, error: null });
    const operation = beginOperation("update");

    let total = 0;
    let received = 0;
    try {
      await update.downloadAndInstall(
        (event) => {
          switch (event.event) {
            case "Started":
              total = event.data.contentLength ?? 0;
              set({ progress: total > 0 ? 0 : null });
              operation.report({ stage: "updateDownload", stageIndex: 1, stageTotal: 2, percent: get().progress });
              break;
            case "Progress": {
              received += event.data.chunkLength;
              if (total <= 0) break;
              // Só re-renderiza quando o percentual inteiro muda (os chunks chegam aos milhares).
              const pct = Math.min(100, Math.floor((received * 100) / total));
              if (pct !== get().progress) {
                set({ progress: pct });
                operation.report({ stage: "updateDownload", stageIndex: 1, stageTotal: 2, percent: pct });
              }
              break;
            }
            case "Finished":
              set({ phase: "installing", progress: 100 });
              operation.report({ stage: "updateInstall", stageIndex: 2, stageTotal: 2 });
              break;
          }
        },
        { timeout: UPDATE_DOWNLOAD_TIMEOUT_MS },
      );
      // No Windows o instalador (NSIS) já fecha o app e o reabre na versão nova; isto só cobre
      // o caso de a chamada retornar sem o processo ter sido encerrado.
      await relaunch();
    } catch (error) {
      console.error("Falha ao atualizar:", error);
      set({ phase: "error", error: errorMessage(error) });
    } finally {
      operation.finish();
    }
  },
}));
