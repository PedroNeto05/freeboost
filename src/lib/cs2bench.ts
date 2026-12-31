// Helpers do benchmark do CS2 (puros).
import type { TFunction } from "i18next";
import { formatHz, formatNumber } from "@/lib/format";
import { hasWarning } from "@/lib/tweak-meta";
import type {
  Cs2FullBenchReport,
  Cs2Screen,
  Cs2ScreenDraft,
  Cs2ScreenEdit,
  Cs2ScreenPreset,
  Cs2Size,
  TweakChange,
  TweakInfo,
  TweakProfile,
} from "@/lib/types";

/** Duração estimada (min) para `runs` aberturas do CS2 (~3–4 min cada). */
export function estimateMinutes(runs: number): [number, number] {
  return [runs * 3, runs * 4];
}

export interface WindowsSelection {
  changes: TweakChange[];
  actions: string[];
  /** Algum ajuste selecionado pede reinício. */
  restart: boolean;
}

/**
 * O que o perfil do Windows vai mudar, igual ao padrão do ProfilePreview: só toggles ainda não ativos,
 * sem os que têm aviso de conflito neste PC, e ferramentas que ainda não estão "feitas".
 */
export function windowsSelection(profile: TweakProfile | undefined, tweaks: TweakInfo[] | undefined): WindowsSelection {
  if (!profile || !tweaks) return { changes: [], actions: [], restart: false };
  const byId = new Map(tweaks.map((t) => [t.id, t]));
  const toggles = profile.enable
    .map((id) => byId.get(id))
    .filter((t): t is TweakInfo => t !== undefined && t.kind === "toggle" && t.applied !== true && !t.locked)
    .filter((t) => !hasWarning(t));
  const actions = profile.actions
    .map((id) => byId.get(id))
    .filter((t): t is TweakInfo => t !== undefined && !t.alreadyDone);
  return {
    changes: toggles.map((t) => ({ id: t.id, enabled: true })),
    actions: actions.map((t) => t.id),
    restart: toggles.some((t) => t.requiresRestart),
  };
}

export const sameSize = (a: Cs2Size, b: Cs2Size) => a.width === b.width && a.height === b.height;

/** Mesma margem do backend (screen.rs): 144 e 143,98 são a mesma taxa; 60 e 59,94 não. */
const SAME_RATE_HZ = 0.05;

/**
 * O que muda de verdade com estas escolhas: tira o que já é o valor atual e, em tela cheia, troca a
 * taxa que a resolução não aceita pela maior. Vazio = a tela fica como está.
 */
function effectiveScreenEdit(screen: Cs2Screen, draft: Cs2ScreenEdit): Cs2ScreenEdit {
  const edit: Cs2ScreenEdit = {};
  if (draft.displayMode && draft.displayMode !== screen.displayMode) edit.displayMode = draft.displayMode;
  if (draft.resolution && !sameSize(draft.resolution, screen)) edit.resolution = draft.resolution;
  if ((edit.displayMode ?? screen.displayMode) !== "fullscreen") return edit;

  const size = edit.resolution ?? screen;
  const rates = screen.resolutions.find((r) => sameSize(r, size))?.rates ?? [];
  const { refreshRate: current } = screen;
  const kept = current ? rates.find((r) => Math.abs(r.hz - current.hz) < SAME_RATE_HZ) : undefined;
  const chosen = rates.find((r) => r.value === draft.refreshRate);
  if (chosen) {
    if (chosen !== kept) edit.refreshRate = chosen.value;
  } else if (!kept && rates[0] && (edit.displayMode || edit.resolution)) {
    edit.refreshRate = rates[0].value;
  }
  return edit;
}

/**
 * A tela do perfil com as escolhas do usuário por cima. O que o monitor não aceita no perfil fica como está:
 * o resto do perfil continua valendo.
 */
export function profileScreenSelection(
  screen: Cs2Screen,
  preset: Cs2ScreenPreset,
  draft: Cs2ScreenDraft = {},
): Cs2ScreenEdit {
  const supported = (size: Cs2Size) => screen.resolutions.some((r) => sameSize(r, size));
  const presetSize = preset.resolution && supported(preset.resolution) ? preset.resolution : undefined;
  const resolution = draft.resolution === undefined ? presetSize : (draft.resolution ?? undefined);
  const mode = draft.displayMode === undefined ? preset.displayMode : (draft.displayMode ?? undefined);
  const displayMode = mode === "fullscreen" && !supported(resolution ?? screen) ? undefined : mode;
  return { displayMode, resolution, refreshRate: draft.refreshRate };
}

export function profileScreenEdit(screen: Cs2Screen, preset: Cs2ScreenPreset, draft?: Cs2ScreenDraft): Cs2ScreenEdit {
  return effectiveScreenEdit(screen, profileScreenSelection(screen, preset, draft));
}

/** Só as escolhas enviadas viram "manter". O usuário pode continuar editando enquanto o Aplicar termina. */
export function keepAppliedScreen(draft: Cs2ScreenDraft = {}, submitted: Cs2ScreenDraft = draft): Cs2ScreenDraft {
  const { displayMode, resolution, refreshRate } = draft;
  return {
    ...(displayMode !== undefined ? { displayMode: displayMode === submitted.displayMode ? null : displayMode } : {}),
    ...(resolution !== undefined ? { resolution: resolution === submitted.resolution ? null : resolution } : {}),
    ...(refreshRate !== undefined && refreshRate !== submitted.refreshRate ? { refreshRate } : {}),
  };
}

/** "+12,3%" / "+12.3%" / "-4%" / "0%" (nunca "-0%"), com o separador do idioma atual. */
export function formatDelta(pct: number): string {
  // Arredonda antes (1 casa) e troca -0 por 0: -0,04 viraria "-0%".
  const rounded = Math.round(pct * 10) / 10 || 0;
  const s = formatNumber(rounded);
  return rounded > 0 ? `+${s}%` : `${s}%`;
}

/** FPS sem casas decimais, com o separador de milhar do idioma atual. */
export function formatFps(fps: number): string {
  return formatNumber(Math.round(fps));
}

export function fullBenchSummary(t: TFunction<"cs2bench">, report: Cs2FullBenchReport): string | null {
  const normal = report.stages.find((stage) => stage.stage === "normal");
  if (!normal) return null;
  const fps = { avg: formatFps(normal.fps.avgFps), p1: formatFps(normal.fps.p1Fps) };
  return report.monitorHz === null
    ? t("full.summary", fps)
    : t("full.summaryWithHz", { ...fps, hz: formatHz(report.monitorHz) });
}

export function fullBenchPartialText(t: TFunction<"cs2bench">, report: Cs2FullBenchReport): string {
  return t("full.partial", {
    completed: formatNumber(report.stages.length),
    planned: formatNumber(report.plannedConfigs),
  });
}
