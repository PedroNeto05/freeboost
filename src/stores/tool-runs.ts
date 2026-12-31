import { create } from "zustand";
import { persist } from "zustand/middleware";

export interface ToolRun {
  outcome: "finished" | "failed" | "opened";
  endedAt: number;
  durationMs: number;
}

interface ToolRunsState {
  runs: Record<string, ToolRun>;
  record: (id: string, run: ToolRun) => void;
}

function isToolRun(value: unknown): value is ToolRun {
  if (!value || typeof value !== "object") return false;
  const { outcome, endedAt, durationMs } = value as Partial<ToolRun>;
  return (
    (outcome === "finished" || outcome === "failed" || outcome === "opened") &&
    typeof endedAt === "number" &&
    endedAt >= 0 &&
    endedAt <= 8.64e15 &&
    typeof durationMs === "number" &&
    Number.isFinite(durationMs) &&
    durationMs >= 0
  );
}

export const useToolRuns = create<ToolRunsState>()(
  persist(
    (set) => ({
      runs: {},
      record: (id, run) => set(({ runs }) => ({ runs: { ...runs, [id]: run } })),
    }),
    {
      name: "freeboost-tool-runs",
      partialize: ({ runs }) => ({ runs }),
      merge: (stored, state) => {
        const runs = (stored as Partial<ToolRunsState> | null)?.runs;
        if (!runs || typeof runs !== "object" || Array.isArray(runs)) return state;
        return { ...state, runs: Object.fromEntries(Object.entries(runs).filter(([, run]) => isToolRun(run))) };
      },
    },
  ),
);

export async function trackToolRun<T>(
  id: string,
  invoke: () => Promise<T>,
  outcomeOf: (result: T) => ToolRun["outcome"] = () => "finished",
): Promise<T> {
  const startedAt = performance.now();
  let outcome: ToolRun["outcome"] = "failed";
  try {
    const result = await invoke();
    outcome = outcomeOf(result);
    return result;
  } finally {
    try {
      useToolRuns.getState().record(id, { outcome, endedAt: Date.now(), durationMs: performance.now() - startedAt });
    } catch {
      // The result still belongs to the Windows tool if local storage can't be written.
    }
  }
}
