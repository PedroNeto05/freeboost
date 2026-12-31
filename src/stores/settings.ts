import { create } from "zustand";
import { persist } from "zustand/middleware";

/** Idiomas da interface (e dos textos do backend). Ver docs/i18n.md. */
export type Language = "en" | "pt-BR";

/**
 * Idioma do Windows: no WebView2 o `navigator.language` segue o idioma de exibição do sistema.
 * Português (qualquer variante) -> pt-BR; qualquer outro -> inglês.
 */
function detectLanguage(): Language {
  const lang = typeof navigator === "undefined" ? "" : navigator.language;
  return lang.toLowerCase().startsWith("pt") ? "pt-BR" : "en";
}

const STORAGE_KEY = "freeboost-settings";
export const THEMES = ["system", "light", "dark", "dark-green"] as const;
export type Theme = (typeof THEMES)[number];
const DEFAULT_THEME: Theme = "dark";

/** Lugar da lupa da mira na prévia, em fração da área livre (0 a 1); `null` é o lugar padrão. */
export type MagnifierAt = { x: number; y: number } | null;

/** Lado da lupa em fração da altura da prévia; `null` é o tamanho padrão. A tela ainda aplica os limites dela. */
export type MagnifierSize = number | null;

const isFraction = (n: unknown) => typeof n === "number" && n >= 0 && n <= 1;

function isMagnifierAt(value: unknown): value is MagnifierAt {
  const at = value as { x?: unknown; y?: unknown } | null | undefined;
  return !!at && isFraction(at.x) && isFraction(at.y);
}

const isMagnifierSize = (value: unknown): value is number => isFraction(value) && value !== 0;

export function isTheme(value: unknown): value is Theme {
  return THEMES.some((theme) => theme === value);
}

interface SettingsState {
  /**
   * Idioma da interface: na primeira abertura, o do Windows (`initLanguage`); depois, o que o usuário escolher.
   * Para trocar use `setLanguage` (src/lib/language.ts), que também avisa o i18next e o backend.
   */
  language: Language;
  theme: Theme;
  /** Cria um ponto de restauração antes de aplicar tweaks perigosos. */
  autoRestorePoint: boolean;
  /** Pede confirmação antes de ativar tweaks perigosos. */
  confirmDangerous: boolean;
  /** Mostra tweaks perigosos na grade de Otimizações. */
  showDangerous: boolean;
  magnifierAt: MagnifierAt;
  magnifierSize: MagnifierSize;
  set: (patch: Partial<Omit<SettingsState, "set">>) => void;
}

export const useSettings = create<SettingsState>()(
  persist(
    (set) => ({
      language: detectLanguage(),
      theme: DEFAULT_THEME,
      autoRestorePoint: true,
      confirmDangerous: true,
      showDangerous: true,
      magnifierAt: null,
      magnifierSize: null,
      set: (patch) => set(patch),
    }),
    {
      name: STORAGE_KEY,
      partialize: ({
        language,
        theme,
        autoRestorePoint,
        confirmDangerous,
        showDangerous,
        magnifierAt,
        magnifierSize,
      }) => ({
        language,
        theme,
        autoRestorePoint,
        confirmDangerous,
        showDangerous,
        magnifierAt,
        magnifierSize,
      }),
      merge: (persisted, current) => {
        const saved = persisted as Partial<SettingsState> | undefined;
        return {
          ...current,
          ...saved,
          theme: isTheme(saved?.theme) ? saved.theme : DEFAULT_THEME,
          magnifierAt: isMagnifierAt(saved?.magnifierAt) ? saved.magnifierAt : null,
          magnifierSize: isMagnifierSize(saved?.magnifierSize) ? saved.magnifierSize : null,
        };
      },
    },
  ),
);

/**
 * Chamado uma vez no boot (src/lib/i18n.ts). Sem idioma salvo (primeira abertura, ou versão antiga do app),
 * grava o idioma do Windows: a partir daí ele só muda pela escolha do usuário. Devolve o idioma atual.
 */
export function initLanguage(): Language {
  let saved: unknown;
  try {
    saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null")?.state?.language;
  } catch {
    saved = undefined;
  }
  if (saved !== "en" && saved !== "pt-BR") useSettings.getState().set({ language: detectLanguage() });
  return useSettings.getState().language;
}
