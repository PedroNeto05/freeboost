import { create } from "zustand";
import type { LoadedCfg } from "@/components/games/cs2-cfg-import";
import { type Config, DEFAULTS, type Group, type Key } from "@/previa/config";
import type { PreviewScreen } from "@/previa/preview";

/**
 * Estado do configurador de CS2 (Mira e HUD). Fica na memória enquanto o app está aberto: a CFG da pessoa nunca é
 * gravada em disco nem no localStorage por aqui.
 */
interface Cs2SetupState {
  values: Config;
  file: LoadedCfg | null;
  /** Controles que a pessoa confirmou desde a importação. */
  touched: ReadonlySet<string>;
  screen: PreviewScreen;
  /** Só da prévia: para onde o jogador olha e se o placar está aberto. */
  yaw: number;
  scoreboard: boolean;
  /** Só da prévia: desempenho e rede ruins (telemetria). */
  poor: boolean;
  /** A arma da prévia é uma imagem parada (sem WebGL): FOV e posição não aparecem. */
  stillWeapon: boolean;
  group: Group;
  setValue: (key: Key, value: number | boolean, commit?: boolean) => void;
  /** Arquivo novo (a tela mostra os valores dele) ou `null` ao remover (volta aos padrões). */
  load: (file: LoadedCfg | null) => void;
  restoreDefaults: () => void;
  restoreImported: () => void;
  setView: (
    view: Partial<Pick<Cs2SetupState, "screen" | "yaw" | "scoreboard" | "poor" | "stillWeapon" | "group">>,
  ) => void;
}

const fileValues = (file: LoadedCfg | null) => ({ ...DEFAULTS, ...(file?.values as Partial<Config> | undefined) });

export const useCs2Setup = create<Cs2SetupState>((set) => ({
  values: DEFAULTS,
  file: null,
  touched: new Set(),
  screen: "16:9",
  yaw: 0,
  scoreboard: false,
  poor: false,
  stillWeapon: false,
  group: "crosshair",
  setValue: (key, value, commit = true) =>
    set((s) => ({
      values: { ...s.values, [key]: value },
      touched: commit && s.file && !s.touched.has(key) ? new Set([...s.touched, key]) : s.touched,
    })),
  load: (file) => set({ file, values: fileValues(file), touched: new Set() }),
  restoreDefaults: () => set((s) => ({ values: DEFAULTS, touched: new Set(s.file ? Object.keys(DEFAULTS) : []) })),
  restoreImported: () => set((s) => ({ values: fileValues(s.file), touched: new Set() })),
  setView: (view) => set(view),
}));
