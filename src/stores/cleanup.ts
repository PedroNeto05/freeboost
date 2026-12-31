import { create } from "zustand";
import { persist } from "zustand/middleware";

import type { CleanupTarget } from "@/lib/types";

interface CleanupState {
  /** Escolhas do usuário (id → marcado). Sem entrada = usa `defaultSelected` do alvo. */
  selection: Record<string, boolean>;
  /** Momento da última limpeza (ms). Persistido entre sessões. */
  lastCleanedAt: number | null;
  setSelected: (id: string, selected: boolean) => void;
  markCleaned: () => void;
}

export const useCleanupStore = create<CleanupState>()(
  persist(
    (set) => ({
      selection: {},
      lastCleanedAt: null,
      setSelected: (id, selected) => set((s) => ({ selection: { ...s.selection, [id]: selected } })),
      markCleaned: () => set({ lastCleanedAt: Date.now() }),
    }),
    {
      name: "freeboost-cleanup",
      // Só a data da última limpeza sobrevive a reinícios; a seleção volta ao padrão.
      partialize: (s) => ({ lastCleanedAt: s.lastCleanedAt }),
    },
  ),
);

export function isTargetSelected(selection: Record<string, boolean>, target: CleanupTarget) {
  return selection[target.id] ?? target.defaultSelected;
}
