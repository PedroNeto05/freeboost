import type { Impact } from "./types";

/**
 * Selo de ganho (Hardware e dicas de jogo). "none" é neutro: a dica é conforto/organização, não FPS.
 * Chaves do namespace `hardware`: traduza no render, ex. `t(IMPACT_KEY[impact])` com `useTranslation("hardware")`
 * (ou `t(IMPACT_KEY[impact], { ns: "hardware" })` em outro namespace).
 */
export const IMPACT_KEY = {
  high: "impact.high",
  medium: "impact.medium",
  low: "impact.low",
  none: "impact.none",
} as const satisfies Record<Impact, string>;
