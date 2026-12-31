// Desinstalação de programas: seleção em lote, a fila "um desinstalador por vez" e o ouvinte do fim de cada um.
// Fica fora dos componentes: o desinstalador roda com o usuário em outra aba ou tela.
import { listen } from "@tauri-apps/api/event";
import { toast } from "@/lib/toast";
import { create } from "zustand";

import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import {
  type AutomaticUninstallFinished,
  type AutomaticUninstallOptions,
  type InstalledProgram,
  UNINSTALL_FINISHED_EVENT,
  UNINSTALL_MANUAL_EVENT,
  type UninstallFinished,
  type UninstallManual,
} from "@/lib/types";
import { useLeftoversStore } from "@/stores/leftovers";
import { beginOperation } from "@/stores/operation-progress";

export interface BatchItem {
  id: string;
  name: string;
  complete: boolean;
  automatic?: AutomaticUninstallOptions;
}

export type BatchOutcome =
  | { kind: "removed"; automatic?: AutomaticUninstallFinished; reviewed?: boolean }
  | { kind: "restartPending" }
  /** O desinstalador fechou (cancelado ou falhou) e o programa continua lá. */
  | { kind: "kept"; message?: string }
  /** O lote parou sem confirmação de que o desinstalador fechou. */
  | { kind: "stillOpen" | "untracked"; removed?: boolean; automatic?: AutomaticUninstallFinished }
  | { kind: "openFailed"; message: string }
  /** O lote parou antes da vez dele. */
  | { kind: "notStarted" };

export interface BatchRun {
  items: readonly BatchItem[];
  index: number;
  /** `waiting`: desinstalador aberto (ou abrindo). `paused`: o programa atual continua instalado. */
  phase: "waiting" | "paused";
  /** O comando que abre o desinstalador do item atual já saiu. */
  opened: boolean;
  manual: boolean;
  outcomes: ReadonlyMap<string, BatchOutcome>;
}

export interface BatchSummary {
  items: readonly BatchItem[];
  outcomes: ReadonlyMap<string, BatchOutcome>;
}

interface UninstallBatchState {
  /** Programas marcados, na ordem em que foram marcados (é a ordem do lote). */
  selected: ReadonlySet<string>;
  /** Confirmação pedida pelo rodapé. */
  confirming: boolean;
  /** Desinstaladores abertos fora da fila (avulsos ou deixados por "Parar") que ainda não responderam. */
  single: ReadonlySet<string>;
  automaticSingle: string | null;
  /** Desinstalações completas que terminaram: as revisões esperam não haver desinstalador aberto. */
  reviews: readonly { id: string; name: string }[];
  run: BatchRun | null;
  summary: BatchSummary | null;

  toggle: (id: string) => void;
  clearSelection: () => void;
  /** Tira da seleção o que sumiu da lista ou deixou de poder ser desinstalado. */
  prune: (programs: readonly InstalledProgram[]) => void;
  openSingle: (id: string) => void;
  closeSingle: (id: string) => void;
  start: (items: readonly BatchItem[]) => void;
  /** Depois de um programa que continua instalado: segue para o próximo. */
  resume: () => void;
  /** Encerra o lote na hora. O desinstalador aberto continua aberto. */
  stop: () => void;
  dismissSummary: () => void;
  reviewKept: (id: string) => void;
  finished: (payload: UninstallFinished) => void;
}

export const isSelectable = (p: InstalledProgram) => !p.protected && p.canUninstall;

/** Um por vez: nada de lote com outro lote, um desinstalador avulso aberto ou uma revisão de restos em curso. */
export const canStartBatch = (state: UninstallBatchState, leftoversIdle: boolean) =>
  !state.run && state.single.size === 0 && leftoversIdle;

let finishedListener: Promise<unknown> | null = null;
/** Escuta, uma vez por sessão, o fim dos desinstaladores abertos pelo FreeBoost. */
export function listenUninstallFinished() {
  if (!finishedListener) {
    finishedListener = listen<UninstallManual>(UNINSTALL_MANUAL_EVENT, ({ payload: { id, required } }) => {
      const { run } = useUninstallBatch.getState();
      if (run?.phase === "waiting" && run.opened && run.items[run.index].id === id && run.items[run.index].automatic) {
        useUninstallBatch.setState({ run: { ...run, manual: required } });
      }
    })
      .then(async (unlistenManual) => {
        try {
          return await listen<UninstallFinished>(UNINSTALL_FINISHED_EVENT, ({ payload }) => {
            // Também pode mudar a inicialização e o "Já feito" em Otimizações (ex.: OneDrive).
            void invalidate("programs", "startup", "tweaks");
            if (payload.automatic?.cleanup?.status === "finished") void invalidate("backups");
            useUninstallBatch.getState().finished(payload);
          });
        } catch (error) {
          unlistenManual();
          throw error;
        }
      })
      .catch((error: unknown) => {
        finishedListener = null;
        throw error;
      });
  }
  return finishedListener;
}

/**
 * Reserva do evento (o backend espera no máximo 15 min a entrada sumir depois que o desinstalador fecha):
 * atualiza a lista uma vez quando o usuário voltar ao FreeBoost.
 */
let refreshOnFocusArmed = false;
export function armRefreshOnFocus() {
  if (refreshOnFocusArmed) return;
  refreshOnFocusArmed = true;
  window.addEventListener(
    "focus",
    () => {
      refreshOnFocusArmed = false;
      // Desinstalar o OneDrive por aqui muda o "Já feito" de Otimizações; o desinstalador também
      // costuma remover a entrada de inicialização do programa.
      void invalidate("programs", "tweaks", "startup");
    },
    { once: true },
  );
}

function without(ids: ReadonlySet<string>, id: string) {
  const next = new Set(ids);
  next.delete(id);
  return next;
}

const record = (run: BatchRun, id: string, outcome: BatchOutcome): BatchRun => ({
  ...run,
  outcomes: new Map(run.outcomes).set(id, outcome),
});

export const useUninstallBatch = create<UninstallBatchState>()((set, get) => {
  let batchProgress: ReturnType<typeof beginOperation> | undefined;
  const singleProgress = new Map<string, ReturnType<typeof beginOperation>>();
  const finishBatchProgress = () => {
    batchProgress?.finish();
    batchProgress = undefined;
  };
  const showBatchProgress = (run: BatchRun) => {
    batchProgress ??= beginOperation(run.items.length === 1 ? "programUninstall" : "batchUninstall", {
      destination: { page: "apps", tab: "programs" },
    });
    batchProgress.report({ stageIndex: 1, stageTotal: 1, itemsDone: run.outcomes.size, itemsTotal: run.items.length });
  };
  const finishSingleProgress = (id: string) => {
    singleProgress.get(id)?.finish();
    singleProgress.delete(id);
  };
  /** Abre as revisões dos restos quando não há lote nem desinstalador aberto. */
  const flushReviews = () => {
    const { run, single, reviews } = get();
    if (run || single.size > 0 || reviews.length === 0) return;
    set({ reviews: [] });
    for (const program of reviews) useLeftoversStore.getState().enqueue(program);
  };

  const end = (run: BatchRun) => {
    finishBatchProgress();
    const outcomes = new Map(run.outcomes);
    for (const { id } of run.items) {
      if (!outcomes.has(id)) outcomes.set(id, { kind: "notStarted" });
    }
    set({ run: null, summary: { items: run.items, outcomes } });
    flushReviews();
  };

  /** O item atual já tem resultado: abre o próximo ou encerra o lote. */
  const advance = (run: BatchRun) => {
    const index = run.items.findIndex((item, i) => i > run.index && !run.outcomes.has(item.id));
    if (index < 0) return end(run);
    const next = { ...run, index, phase: "waiting", opened: false, manual: false } as const;
    showBatchProgress(next);
    set({ run: next });
    void open();
  };

  const setOutcome = (id: string, outcome: BatchOutcome) => {
    const { summary } = get();
    if (summary) set({ summary: { ...summary, outcomes: new Map(summary.outcomes).set(id, outcome) } });
  };

  const open = async () => {
    const run = get().run;
    if (!run) return;
    const { items, index } = run;
    const item = items[index];
    // O evento pode chegar antes da resposta do comando e já ter passado para outro item.
    const current = () => {
      const now = get().run;
      return now?.items === items && now.index === index ? now : null;
    };
    let failure: string;
    try {
      await listenUninstallFinished();
      // "Parar" antes de abrir: não abre.
      const before = current();
      if (!before) return;
      set({ run: { ...before, opened: true } });
      const result = await api.programsUninstall(item.id, item.complete, item.automatic);
      if (result.ok) {
        // Se "Parar" chegou enquanto o comando abria (por exemplo, durante o UAC), confirma o pedido.
        if (item.automatic && get().automaticSingle === item.id) {
          void api.programsStopAssistant(item.id).catch(() => {});
        }
        armRefreshOnFocus();
        return;
      }
      failure = result.message;
    } catch (error) {
      failure = errorMessage(error);
    }
    const outcome: BatchOutcome = { kind: item.automatic ? "kept" : "openFailed", message: failure };
    const now = current();
    if (now) return advance(record(now, item.id, outcome));
    // "Parar" enquanto o comando abria: não há desinstalador para esperar.
    const { summary } = get();
    if (summary?.items === items && summary.outcomes.get(item.id)?.kind === "stillOpen") {
      setOutcome(item.id, outcome);
      get().closeSingle(item.id);
    }
  };

  return {
    selected: new Set(),
    confirming: false,
    single: new Set(),
    automaticSingle: null,
    reviews: [],
    run: null,
    summary: null,

    toggle: (id) => {
      if (get().run) return;
      const next = new Set(get().selected);
      if (!next.delete(id)) next.add(id);
      set({ selected: next });
    },

    clearSelection: () => set({ selected: new Set(), confirming: false }),

    prune: (programs) => {
      const { selected } = get();
      const valid = new Set(programs.filter(isSelectable).map((p) => p.id));
      const next = [...selected].filter((id) => valid.has(id));
      if (next.length !== selected.size) set({ selected: new Set(next) });
    },

    openSingle: (id) => {
      if (!get().single.has(id)) {
        singleProgress.set(id, beginOperation("programUninstall", { destination: { page: "apps", tab: "programs" } }));
      }
      set({ single: new Set(get().single).add(id) });
    },
    closeSingle: (id) => {
      finishSingleProgress(id);
      const { single, automaticSingle } = get();
      set({ single: without(single, id), automaticSingle: automaticSingle === id ? null : automaticSingle });
      flushReviews();
    },

    start: (items) => {
      if (items.length === 0 || !canStartBatch(get(), useLeftoversStore.getState().phase === "idle")) return;
      finishBatchProgress();
      const run: BatchRun = { items, index: 0, phase: "waiting", opened: false, manual: false, outcomes: new Map() };
      showBatchProgress(run);
      set({
        selected: new Set(),
        confirming: false,
        summary: null,
        run,
      });
      void open();
    },

    resume: () => {
      const run = get().run;
      if (run?.phase !== "paused") return;
      advance(run);
    },

    stop: () => {
      const run = get().run;
      if (!run) return;
      const { id, automatic } = run.items[run.index];
      // Pausado, o item já respondeu; antes do comando sair, nada foi aberto.
      if (run.phase === "paused" || !run.opened) return end(run);
      if (automatic) void api.programsStopAssistant(id).catch(() => {});
      set({ single: new Set(get().single).add(id), automaticSingle: automatic ? id : null });
      end(record(run, id, { kind: "stillOpen" }));
    },

    dismissSummary: () => set({ summary: null }),

    reviewKept: (id) => {
      const leftovers = useLeftoversStore.getState();
      const { summary } = get();
      const item = summary?.items.find((candidate) => candidate.id === id);
      const outcome = summary?.outcomes.get(id);
      if (!summary || !item || outcome?.kind !== "removed" || !canStartBatch(get(), leftovers.phase === "idle")) return;
      const initialCleanup = outcome.automatic?.cleanup;
      if (initialCleanup?.status !== "finished" || !initialCleanup.reviewAvailable) return;
      setOutcome(id, { ...outcome, reviewed: true });
      leftovers.enqueue({
        ...item,
        onRemoved: (result) => {
          const current = get().summary;
          const existing = current?.outcomes.get(id);
          if (current?.items !== summary.items || existing?.kind !== "removed") return;
          const automatic = existing.automatic;
          const cleanup = automatic?.cleanup;
          if (!automatic || cleanup?.status !== "finished") return;
          const removed = new Set(result.removed);
          const failures = new Map(result.kept.map((entry) => [entry.path, entry]));
          const kept = cleanup.result.kept
            .filter((entry) => !removed.has(entry.path))
            .map((entry) => failures.get(entry.path) ?? entry);
          setOutcome(id, {
            ...existing,
            automatic: {
              ...automatic,
              cleanup: {
                ...cleanup,
                result: {
                  ...cleanup.result,
                  removed: [...cleanup.result.removed, ...result.removed],
                  recycledBytes: cleanup.result.recycledBytes + result.recycledBytes,
                  kept,
                },
              },
            },
          });
        },
      });
    },

    finished: ({ id, name, removed, closeStatus, complete, automatic }) => {
      finishSingleProgress(id);
      if (removed && complete && closeStatus === "closed") {
        set({ reviews: [...get().reviews.filter((p) => p.id !== id), { id, name }] });
      }
      const { single, automaticSingle } = get();
      set({ single: without(single, id), automaticSingle: automaticSingle === id ? null : automaticSingle });
      const { run, summary } = get();
      const outcome: BatchOutcome =
        closeStatus !== "closed"
          ? { kind: closeStatus, removed, automatic }
          : removed
            ? automatic
              ? { kind: "removed", automatic }
              : { kind: "removed" }
            : { kind: automatic?.restartRequired ? "restartPending" : "kept" };
      if (run?.items.some((item) => item.id === id)) {
        const isCurrent = run.items[run.index].id === id;
        if (isCurrent && closeStatus !== "closed") {
          end(record(run, id, outcome));
        } else if (removed || (isCurrent && run.items[run.index].automatic)) {
          const next = record(run, id, outcome);
          if (isCurrent) advance(next);
          else set({ run: next });
        } else if (isCurrent && run.phase === "waiting") {
          finishBatchProgress();
          set({ run: { ...record(run, id, outcome), phase: "paused" } });
        }
      } else {
        if (removed) toast.success(i18n.t("apps:programs.toast.uninstalled", { name }));
        const before = summary?.outcomes.get(id)?.kind;
        if (before === "stillOpen" || (!automatic && removed && before === "kept")) {
          setOutcome(id, outcome);
        }
      }
      flushReviews();
    },
  };
});
