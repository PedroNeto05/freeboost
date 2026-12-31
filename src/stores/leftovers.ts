// Restos da desinstalação completa. Fica fora dos componentes: o desinstalador pode terminar com o usuário em
// outra tela, e a revisão (LeftoversDialog, no App) aparece do mesmo jeito.
import { toast } from "@/lib/toast";
import { create } from "zustand";

import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import type { LeftoverResult, LeftoverReview } from "@/lib/types";
import { beginOperation } from "./operation-progress";

interface Program {
  id: string;
  name: string;
  onRemoved?: (result: LeftoverResult) => void;
}

export type LeftoversPhase = "idle" | "scanning" | "review" | "removing" | "done";

interface LeftoversState {
  phase: LeftoversPhase;
  /** Programa da busca ou revisão atual. */
  program: Program | null;
  /** Outros que terminaram enquanto isso: uma revisão por vez. */
  queue: Program[];
  review: LeftoverReview | null;
  selected: ReadonlySet<string>;
  result: LeftoverResult | null;

  /** A desinstalação completa deste programa terminou. */
  enqueue: (program: Program) => void;
  toggle: (itemId: string) => void;
  /** Apaga os itens marcados (o clique de confirmação da revisão). */
  remove: () => Promise<void>;
  /** Fecha a revisão ou o resultado, ou cancela a busca. */
  close: () => void;
}

const SCAN_TOAST = "leftovers-scan";
const IDLE = { phase: "idle", program: null, review: null, selected: new Set<string>(), result: null } as const;

export const useLeftoversStore = create<LeftoversState>()((set, get) => {
  let cancelScanProgress: (() => void) | undefined;
  const next = async () => {
    const [program, ...queue] = get().queue;
    if (!program) return;
    set({ ...IDLE, phase: "scanning", program, queue });
    const { name } = program;
    toast.loading(i18n.t("apps:leftovers.toast.scanning", { name }), {
      id: SCAN_TOAST,
      action: { label: i18n.t("common:actions.cancel"), onClick: () => get().close() },
    });
    // Cancelada: `close` já soltou este programa (e pode ter começado o próximo).
    const current = () => get().program === program && get().phase === "scanning";
    const { finish } = beginOperation("leftoversScan", { destination: { page: "apps", tab: "programs" } });
    cancelScanProgress = finish;
    try {
      const review = await api.leftoversScan(program.id);
      if (!current()) return;
      toast.dismiss(SCAN_TOAST);
      if (review.items.length > 0) {
        set({ phase: "review", review, selected: new Set(review.items.filter((i) => i.selected).map((i) => i.id)) });
        return;
      }
      toast.success(i18n.t("apps:leftovers.toast.none", { name }), { persistent: true });
    } catch (error) {
      if (!current()) return;
      toast.dismiss(SCAN_TOAST);
      toast.error(i18n.t("apps:leftovers.toast.scanFailed", { name }), { description: errorMessage(error) });
    } finally {
      finish();
      if (cancelScanProgress === finish) cancelScanProgress = undefined;
    }
    set(IDLE);
    void next();
  };

  return {
    ...IDLE,
    queue: [],

    enqueue: (program) => {
      const { queue, phase } = get();
      set({ queue: [...queue.filter((p) => p.id !== program.id), program] });
      if (phase === "idle") void next();
    },

    toggle: (itemId) => {
      const { selected, phase } = get();
      if (phase !== "review") return;
      const items = new Set(selected);
      if (!items.delete(itemId)) items.add(itemId);
      set({ selected: items });
    },

    remove: async () => {
      const { phase, program, review, selected } = get();
      if (phase !== "review" || !review || selected.size === 0) return;
      set({ phase: "removing" });
      try {
        const result = await api.leftoversRemove(review.id, [...selected]);
        program?.onRemoved?.(result);
        set({ phase: "done", result });
      } catch (error) {
        toast.error(i18n.t("apps:leftovers.toast.removeFailed"), { description: errorMessage(error) });
        // A revisão do backend vale uma vez só: não dá para tentar de novo com ela.
        set({ phase: "review" });
        get().close();
      } finally {
        // Saem entradas de Run e de desinstalação, e os backups .reg aparecem na Restauração.
        void invalidate("backups", "startup", "programs");
      }
    },

    close: () => {
      const { phase, program } = get();
      if (!program || phase === "removing" || phase === "idle") return;
      cancelScanProgress?.();
      toast.dismiss(SCAN_TOAST);
      set(IDLE);
      // Espera o backend soltar a revisão antes da próxima busca.
      void api
        .leftoversDiscard(program.id)
        .catch(() => {})
        .then(() => {
          if (get().phase === "idle") return next();
        });
    },
  };
});
