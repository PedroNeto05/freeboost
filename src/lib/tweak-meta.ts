// Metadados de otimizações para a UI: conflitos, perfis ativos e seções da tela de Otimizações.
// Textos no namespace `optimizations` (src/locales/*/optimizations.json).
import type { TFunction } from "i18next";
import type { DualBootInfo, TweakConflict, TweakInfo, TweakProfile } from "./types";

/** Ids dos toggles que não precisam mais de ação: ligados, ou indisponíveis neste PC (`locked`, como HAGS sem suporte). */
export function doneTweakIds(tweaks: TweakInfo[] | undefined): Set<string> {
  return new Set((tweaks ?? []).filter((t) => t.applied === true || t.locked).map((t) => t.id));
}

/** Perfil com todos os toggles já feitos (ver `doneTweakIds`). */
export function isProfileActive(profile: TweakProfile, done: Set<string>): boolean {
  return profile.enable.length > 0 && profile.enable.every((id) => done.has(id));
}

/**
 * Conflitos relevantes para a próxima operação: ligar (ou executar ação) -> trigger "enable";
 * desligar -> "disable". Sem `enabling`, assume a próxima ação do card (inverter o estado atual).
 */
export function relevantConflicts(tweak: TweakInfo, enabling?: boolean): TweakConflict[] {
  const on = tweak.kind === "action" || (enabling ?? tweak.applied !== true);
  const trigger = on ? "enable" : "disable";
  return tweak.conflicts.filter((c) => c.trigger === trigger);
}

/** Ligar pode atrapalhar um programa deste PC: fora do que se aplica sem a pessoa escolher. */
export const hasWarning = (tweak: TweakInfo) => relevantConflicts(tweak, true).some((c) => c.severity === "warning");

// ---------- Seções da tela de Otimizações (agrupadas pela categoria principal) ----------
export type TweakSectionId = "dualboot" | "gaming" | "performance" | "network" | "privacy" | "appearance" | "general";

/** Ordem das seções; rótulo e descrição em `optimizations:sections.<id>` (traduzidos no render). */
export const TWEAK_SECTIONS: readonly TweakSectionId[] = [
  "dualboot",
  "gaming",
  "performance",
  "network",
  "privacy",
  "appearance",
  "general",
];

/** Ajustes que importam com outro sistema no PC: hora (só Linux/macOS) e partições NTFS travadas (qualquer um). */
const DUALBOOT_CLOCK = new Set(["utc-time", "sync-time"]);
const DUALBOOT_DISK = new Set(["fast-startup", "hibernation"]);

function inDualBootSection(tweak: TweakInfo, dualboot: DualBootInfo | undefined): boolean {
  if (!dualboot?.detected) return false;
  return DUALBOOT_DISK.has(tweak.id) || (dualboot.utcClock && DUALBOOT_CLOCK.has(tweak.id));
}

/** "Linux encontrado em Disco 0 (P3-256) e Disco 1 (SSD)." / "Linux found on Disk 0 (P3-256) and Disk 1 (SSD)." */
export function dualBootSummary(dualboot: DualBootInfo, t: TFunction<"optimizations">): string {
  return dualboot.systems
    .map((s) =>
      s.locations.length
        ? t("dualBoot.foundIn", { name: s.name, locations: joinList(s.locations, t) })
        : t("dualBoot.found", { name: s.name }),
    )
    .join(" ");
}

/** "A, B e C" / "A, B and C". */
function joinList(items: string[], t: TFunction<"optimizations">): string {
  if (items.length <= 1) return items[0] ?? "";
  return t("dualBoot.list", { items: items.slice(0, -1).join(", "), last: items[items.length - 1] });
}

/**
 * Seção de um tweak = categoria principal (a primeira). GPU entra em Jogos.
 * Com dual boot detectado, os ajustes de hora e de partições vão para a seção "Dual boot".
 */
export function tweakSection(tweak: TweakInfo, dualboot?: DualBootInfo): TweakSectionId {
  if (inDualBootSection(tweak, dualboot)) return "dualboot";
  const primary = tweak.categories[0];
  if (!primary || primary === "general") return "general";
  if (primary === "gpu") return "gaming";
  return primary;
}
