// Texto de "último uso" de programas e apps (datas vêm do backend em segundos Unix).
// O texto sai de `apps:usage.*` no idioma atual: o componente que mostra precisa chamar `useTranslation()`
// para re-renderizar quando o idioma muda.
import { formatNumber } from "./format";
import i18n from "./i18n";
import type { InstalledProgram } from "./types";

/** A partir de quantos dias sem abrir o programa vale a pena considerar remover. */
export const STALE_DAYS = 60;
/** Instalado há menos que isto e sem uso registrado: ainda é cedo para julgar. */
const NEW_INSTALL_DAYS = 14;

export function daysSince(secs: number, now = Date.now()): number {
  return Math.max(0, Math.floor((now / 1000 - secs) / 86_400));
}

export type UsageTone = "stale" | "recent" | "neutral";

interface UsageLabel {
  text: string;
  tone: UsageTone;
}

/** Situação de uso sem texto (chave em `apps:usage.*`): barato para ordenar/filtrar listas grandes. */
type UsageInfo =
  | { key: "today" | "yesterday" | "protected" | "runtime" | "driver" | "noRecord"; tone: UsageTone }
  | { key: "daysAgo" | "notUsedFor" | "installedAgo"; days: number; tone: UsageTone };

function lastUsedInfo(lastUsed: number | null, now: number): UsageInfo | null {
  if (lastUsed == null) return null;
  const d = daysSince(lastUsed, now);
  if (d === 0) return { key: "today", tone: "recent" };
  if (d === 1) return { key: "yesterday", tone: "recent" };
  if (d < STALE_DAYS) return { key: "daysAgo", days: d, tone: d <= 7 ? "recent" : "neutral" };
  return { key: "notUsedFor", days: d, tone: "stale" };
}

function programUsage(p: InstalledProgram, now: number): UsageInfo {
  if (p.protected) return { key: "protected", tone: "neutral" };
  if (p.kind === "runtime") return { key: "runtime", tone: "neutral" };
  if (p.kind === "driver") return { key: "driver", tone: "neutral" };
  const used = lastUsedInfo(p.lastUsed, now);
  if (used) return used;
  if (p.installedAt != null && daysSince(p.installedAt, now) < NEW_INSTALL_DAYS) {
    return { key: "installedAgo", days: daysSince(p.installedAt, now), tone: "neutral" };
  }
  return { key: "noRecord", tone: "stale" };
}

function toLabel(info: UsageInfo): UsageLabel {
  const text =
    "days" in info
      ? i18n.t(`apps:usage.${info.key}`, { count: info.days, days: formatNumber(info.days) })
      : i18n.t(`apps:usage.${info.key}`);
  return { text, tone: info.tone };
}

/** "Usado hoje" · "Usado há 12 dias" · "Não usado há 214 dias" · null se não houver registro. */
export function lastUsedLabel(lastUsed: number | null, now = Date.now()): UsageLabel | null {
  const info = lastUsedInfo(lastUsed, now);
  return info ? toLabel(info) : null;
}

/** Rótulo completo de um programa instalado, incluindo os casos sem registro de uso. */
export function programUsageLabel(p: InstalledProgram, now = Date.now()): UsageLabel {
  return toLabel(programUsage(p, now));
}

/** Candidato a remoção: programa comum, sem proteção, parado há muito tempo (ou sem registro). */
export function isRemovalCandidate(p: InstalledProgram, now = Date.now()): boolean {
  return p.kind === "app" && !p.protected && p.canUninstall && programUsage(p, now).tone === "stale";
}

/**
 * Ordem "menos usados primeiro": candidatos sem registro, depois os parados há mais tempo,
 * depois os recentes; runtimes, drivers, protegidos e os que não podem ser desinstalados por último.
 */
export function usageRank(p: InstalledProgram): number {
  if (p.protected || p.kind !== "app" || !p.canUninstall) return Number.MAX_SAFE_INTEGER;
  if (p.lastUsed == null) return p.installedAt != null && daysSince(p.installedAt) < NEW_INSTALL_DAYS ? 1e15 : 0;
  return p.lastUsed;
}
