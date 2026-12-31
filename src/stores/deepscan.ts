// Estado do Deep Scan fora dos componentes: sair da tela e voltar mantém progresso/resultados.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toast } from "@/lib/toast";
import { create } from "zustand";

import { errorMessage } from "@/lib/format";
import { api } from "@/lib/api";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import { errorsSummary, reportSummary } from "@/lib/report";
import { stopListening } from "@/lib/tauri-events";
import { beginOperation } from "@/stores/operation-progress";
import {
  DEEPSCAN_PROGRESS_EVENT,
  type CleanupReport,
  type DeepScanGroup,
  type DeepScanProgress,
  type DeepScanResult,
  type DeepScanSelection,
} from "@/lib/types";

export type DeepScanPhase = "idle" | "scanning" | "results" | "cleaning" | "done";

interface DeepScanState {
  phase: DeepScanPhase;
  progress: DeepScanProgress | null;
  scanStartedAt: number | null;
  cancelling: boolean;
  result: DeepScanResult | null;
  report: CleanupReport | null;
  /** Grupos marcados inteiros (inclui itens além da prévia). */
  checkedGroups: ReadonlySet<string>;
  /** Itens avulsos marcados (nunca de um grupo que está em checkedGroups). */
  checkedItems: ReadonlySet<string>;

  start: () => Promise<void>;
  cancel: () => void;
  clean: () => Promise<void>;
  toggleGroup: (group: DeepScanGroup) => void;
  toggleItem: (group: DeepScanGroup, itemId: string) => void;
}

let unlisten: UnlistenFn | null = null;
let scanStarted = false;
let cancelRequest: Promise<void> | undefined;
function stopProgress() {
  stopListening(unlisten);
  unlisten = null;
}

/**
 * Só os grupos que o backend marca como pré-selecionados (seguros e sem custo depois). Registro, grupos
 * para revisar, shaders e downloads do Windows Update ficam para o usuário decidir, como na Limpeza.
 */
const defaultGroups = (result: DeepScanResult) =>
  new Set(result.groups.filter((g) => g.defaultSelected && g.kind === "files").map((g) => g.id));

function buildSelection(checkedGroups: ReadonlySet<string>, checkedItems: ReadonlySet<string>): DeepScanSelection {
  return { groupIds: [...checkedGroups], itemIds: [...checkedItems] };
}

export const useDeepScanStore = create<DeepScanState>()((set, get) => ({
  phase: "idle",
  progress: null,
  scanStartedAt: null,
  cancelling: false,
  result: null,
  report: null,
  checkedGroups: new Set(),
  checkedItems: new Set(),

  start: async () => {
    const { phase } = get();
    if (phase === "scanning" || phase === "cleaning") return;
    const operation = beginOperation("deepScan", { destination: { page: "deepscan" } });
    set({
      phase: "scanning",
      progress: null,
      scanStartedAt: performance.now(),
      cancelling: false,
      result: null,
      report: null,
      checkedGroups: new Set(),
      checkedItems: new Set(),
    });
    try {
      stopProgress();
      // O backend já limita a frequência dos eventos; um set() por evento.
      unlisten = await listen<DeepScanProgress>(DEEPSCAN_PROGRESS_EVENT, (event) => {
        if (get().phase !== "scanning") return;
        const progress = event.payload;
        set({ progress });
        const total = progress.groupsTotal ?? 1;
        operation.report({
          deepScanPhase: progress.phase,
          stageIndex: Math.min((progress.groupsDone ?? 0) + 1, total),
          stageTotal: total,
          percent: progress.percent,
          filesDone: progress.filesScanned,
        });
      });
      // Aguarda um cancelamento anterior antes de preparar a próxima varredura.
      if (cancelRequest) {
        await cancelRequest;
        cancelRequest = undefined;
      }
      if (!get().cancelling) await api.deepscanPrepare();
      if (get().cancelling) {
        set({ phase: "idle", progress: null });
        return;
      }
      scanStarted = true;
      const result = await api.deepscanStart();
      if (get().cancelling) {
        set({ phase: "idle", progress: null });
        return;
      }
      set({
        phase: "results",
        result,
        checkedGroups: defaultGroups(result),
        checkedItems: new Set(),
      });
    } catch (error) {
      // Cancelada pelo usuário: o erro (`AppError::Cancelled`) não vira aviso. Decide pelo estado, nunca
      // pelo texto do erro (que muda com o idioma).
      const cancelled = get().cancelling;
      set({ phase: "idle", progress: null });
      if (!cancelled) {
        toast.error(i18n.t("deepscan:toast.scanFailed"), { description: errorMessage(error) });
      }
    } finally {
      operation.finish();
      scanStarted = false;
      stopProgress();
      set({ cancelling: false, progress: null, scanStartedAt: null });
    }
  },

  cancel: () => {
    if (get().phase !== "scanning" || get().cancelling) return;
    set({ cancelling: true });
    if (!scanStarted) return;
    cancelRequest = api.deepscanCancel().catch((error: unknown) => {
      if (!scanStarted) return;
      set({ cancelling: false });
      toast.error(i18n.t("deepscan:toast.cancelFailed"), { description: errorMessage(error) });
    });
  },

  clean: async () => {
    const { result, checkedGroups, checkedItems, phase } = get();
    if (!result || phase !== "results") return;
    set({ phase: "cleaning" });
    try {
      const report = await api.deepscanClean(buildSelection(checkedGroups, checkedItems));
      set({ phase: "done", report });
      const summary = reportSummary(report, {
        freed: (size) => i18n.t("deepscan:toast.freed", { size }),
        recycled: (size) => i18n.t("deepscan:toast.recycled", { size }),
        deleted: (count) => i18n.t("deepscan:done.removed", { count }),
        // Pulados podem estar em uso, exigir administrador ou ter mudado desde a varredura.
        skipped: (count) => i18n.t("deepscan:done.skipped", { count }),
      });
      toast.success(summary, { description: errorsSummary(report.errors), persistent: true });
    } catch (error) {
      set({ phase: "results" });
      toast.error(i18n.t("deepscan:toast.cleanFailed"), { description: errorMessage(error) });
    } finally {
      // Mesmo com falha parte pode ter sido apagada. A limpeza mexe em arquivos temporários (Limpeza),
      // grava backups .reg (Restauração) e remove entradas órfãs de Run/Uninstall (Apps).
      void invalidate("cleanupTargets", "backups", "startup", "programs");
    }
  },

  toggleGroup: (group) => {
    const groups = new Set(get().checkedGroups);
    const items = new Set(get().checkedItems);
    if (groups.has(group.id)) groups.delete(group.id);
    else groups.add(group.id);
    // Marcar/desmarcar o grupo substitui qualquer seleção avulsa dentro dele.
    for (const item of group.items) items.delete(item.id);
    set({ checkedGroups: groups, checkedItems: items });
  },

  toggleItem: (group, itemId) => {
    const groups = new Set(get().checkedGroups);
    const items = new Set(get().checkedItems);
    if (groups.has(group.id)) {
      // Desmarcar um item de um grupo inteiro: passa a selecionar a prévia, menos este item.
      groups.delete(group.id);
      for (const item of group.items) if (item.id !== itemId) items.add(item.id);
      const hidden = group.itemCount - group.items.length;
      if (hidden > 0) {
        toast.warning(i18n.t("deepscan:toast.onlyListed.title"), {
          description: i18n.t("deepscan:toast.onlyListed.description", { count: hidden }),
        });
      }
    } else if (items.has(itemId)) {
      items.delete(itemId);
    } else {
      items.add(itemId);
    }
    set({ checkedGroups: groups, checkedItems: items });
  },
}));
