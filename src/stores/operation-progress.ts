import { create } from "zustand";
import { currentLocation, type NavigationLocation } from "./navigation";
import type { OperationLabel, ProgressUpdate } from "@/lib/operation-progress";

export interface ActiveOperation {
  id: number;
  label: OperationLabel;
  destination: NavigationLocation;
  startedAt: number;
  visible: boolean;
  update?: ProgressUpdate;
}

export interface OperationScope {
  destination?: NavigationLocation;
}

export const useOperationProgress = create<{
  active: ReadonlyMap<number, ActiveOperation>;
}>(() => ({
  active: new Map(),
}));

/** A count of one item says nothing until it ends: 0% would look stuck. */
export function operationPercent(update: ProgressUpdate | undefined): number | null {
  const { percent, itemsDone, itemsTotal } = update ?? {};
  const value =
    percent ?? (itemsDone != null && itemsTotal != null && itemsTotal > 1 ? (itemsDone / itemsTotal) * 100 : null);
  return value != null && Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : null;
}

const NOOP_OPERATION: { report: (progress: ProgressUpdate) => void; finish: () => void } = {
  report: () => {},
  finish: () => {},
};

let suppressDepth = 0;

/** Suppresses individual progress bars for reads started inside a grouped operation (e.g. startup prefetch). */
export function withoutOperationProgress<T>(run: () => T): T {
  suppressDepth += 1;
  try {
    return run();
  } finally {
    suppressDepth -= 1;
  }
}

let nextId = 0;

export function beginOperation(label: OperationLabel, scope?: OperationScope) {
  if (suppressDepth > 0) return NOOP_OPERATION;
  const id = ++nextId;
  const destination = scope?.destination ?? currentLocation();
  const operation: ActiveOperation = { id, label, destination, startedAt: performance.now(), visible: false };
  const edit = (change: (active: Map<number, ActiveOperation>) => void) =>
    useOperationProgress.setState(({ active }) => {
      const next = new Map(active);
      change(next);
      return { active: next };
    });

  const update = (change: Partial<ActiveOperation>) => {
    const current = useOperationProgress.getState().active.get(id);
    if (current) edit((active) => active.set(id, { ...current, ...change }));
  };

  edit((active) => active.set(id, operation));
  const delay = setTimeout(() => update({ visible: true }), 300);
  return {
    report: (progress: ProgressUpdate) => update({ update: progress }),
    finish: () => {
      clearTimeout(delay);
      if (useOperationProgress.getState().active.has(id)) edit((active) => active.delete(id));
    },
  };
}
