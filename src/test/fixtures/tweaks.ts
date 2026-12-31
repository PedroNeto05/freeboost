// Fixtures of Optimizations and Profiles (src/lib/types.ts > Otimizações / Perfis).
import type { ApplyReport, RevertAllReport, TweakConflict, TweakInfo, TweakProfile } from "@/lib/types";

/** A program on this PC that a tweak may affect (detected by the backend, message already translated). */
export function conflict(overrides: Partial<TweakConflict> = {}): TweakConflict {
  return {
    program: "WhatsApp",
    message: "Notifications may arrive late.",
    trigger: "enable",
    severity: "info",
    ...overrides,
  };
}

export function tweak(overrides: Partial<TweakInfo> = {}): TweakInfo {
  return {
    id: "game_mode",
    name: "Game Mode",
    description: "Lets Windows prioritize the game.",
    details: "Windows gives the game more CPU time and pauses background maintenance while you play.",
    categories: ["gaming"],
    kind: "toggle",
    risk: "safe",
    anticheatWarning: null,
    requiresRestart: false,
    requiresAdmin: true,
    recommended: true,
    applied: false,
    alreadyDone: null,
    locked: null,
    conflicts: [],
    ...overrides,
  };
}

/** A dangerous toggle with an anti-cheat warning (rule 1: only with `risk: "dangerous"` + warning). */
export function dangerousTweak(overrides: Partial<TweakInfo> = {}): TweakInfo {
  return tweak({
    id: "disable_hvci",
    name: "Turn off Memory Integrity",
    description: "Turns off Core Isolation.",
    categories: ["performance"],
    risk: "dangerous",
    anticheatWarning: "FACEIT AC and Vanguard require Memory Integrity.",
    requiresRestart: true,
    recommended: false,
    ...overrides,
  });
}

export function actionTweak(overrides: Partial<TweakInfo> = {}): TweakInfo {
  return tweak({
    id: "flush_dns",
    name: "Flush DNS cache",
    description: "Clears the DNS cache.",
    categories: ["network"],
    kind: "action",
    applied: null,
    requiresAdmin: false,
    ...overrides,
  });
}

export function profile(overrides: Partial<TweakProfile> = {}): TweakProfile {
  return {
    id: "competitive",
    name: "Competitive",
    description: "Lowest latency for competitive games.",
    category: "general",
    icon: "crosshair",
    enable: ["game_mode"],
    actions: ["flush_dns"],
    ...overrides,
  };
}

export function applyReport(overrides: Partial<ApplyReport> = {}): ApplyReport {
  return { applied: [], actionsRun: [], failed: [], restartRequired: false, ...overrides };
}

export function revertAllReport(overrides: Partial<RevertAllReport> = {}): RevertAllReport {
  return { ok: true, message: "Reverted.", reverted: 1, restartRequired: false, pending: 0, ...overrides };
}
