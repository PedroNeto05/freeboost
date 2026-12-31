import { isTauri } from "@tauri-apps/api/core";
import { create } from "zustand";
import { api } from "@/lib/api";
import type { AntiCheatGate } from "@/lib/types";

export const CLEAR_GATE: AntiCheatGate = { faceit: false, gamersClub: false, vanguard: false };

export function isGateBlocked(gate: AntiCheatGate): boolean {
  return gate.faceit || gate.gamersClub;
}

interface AntiCheatGateState {
  gate: AntiCheatGate;
  vanguardDismissed: boolean;
  setGate: (gate: AntiCheatGate) => void;
  dismissVanguard: () => void;
}

export const useAntiCheatGate = create<AntiCheatGateState>((set) => ({
  gate: CLEAR_GATE,
  vanguardDismissed: false,
  setGate: (gate) => set({ gate }),
  dismissVanguard: () => set({ vanguardDismissed: true }),
}));

/**
 * Lê o estado inicial do bloqueio antes de pré-carregar ou montar o app.
 * Fora do Tauri ou em caso de erro de leitura, segue como liberado.
 */
export async function readInitialAntiCheatGate(): Promise<AntiCheatGate> {
  if (!isTauri()) {
    useAntiCheatGate.getState().setGate(CLEAR_GATE);
    return CLEAR_GATE;
  }
  try {
    const gate = await api.anticheatGate();
    useAntiCheatGate.getState().setGate(gate);
    return gate;
  } catch (error) {
    console.warn("Falha ao verificar FACEIT/Gamers Club na abertura:", error);
    useAntiCheatGate.getState().setGate(CLEAR_GATE);
    return CLEAR_GATE;
  }
}
