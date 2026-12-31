// Fixtures of the Games and Counter-Strike 2 screens (src/lib/types.ts > Jogos).
import type { InstalledGame, TweakInfo, TweakProfile } from "@/lib/types";
import { profile, tweak } from "./tweaks";

/** The four "power and priority" tweaks (BASE_TWEAK_IDS) plus the ones used by game profiles. */
export function gameTweaks(applied: Partial<Record<string, boolean>> = {}): TweakInfo[] {
  return [
    ["ultimate-power", "Ultimate Performance"],
    ["game-priority", "Game priority"],
    ["win32-priority", "Foreground priority"],
    ["game-mode", "Game Mode"],
    ["hags", "Hardware-accelerated GPU scheduling"],
    ["network-optimization", "Network optimization"],
  ].map(([id, name]) => tweak({ id, name, applied: applied[id] ?? false }));
}

/** The profile used by games without one of their own. */
export function genericGameProfile(): TweakProfile {
  return profile({
    id: "performance",
    name: "Performance",
    description: "Balanced plus game priority.",
    enable: ["ultimate-power"],
    actions: [],
  });
}

/** The Windows profile of Counter-Strike 2. */
export function cs2WindowsProfile(): TweakProfile {
  return profile({
    id: "cs2-competitive",
    name: "CS2 Competitive",
    description: "Lower latency for FACEIT and Gamers Club.",
    category: "game",
    enable: ["game-mode", "hags"],
    actions: [],
  });
}

/** Counter-Strike 2 on Steam (the only game with in-game tips, `GAME_TIPS.cs2`). */
export function installedGame(overrides: Partial<InstalledGame> = {}): InstalledGame {
  return {
    id: "cs2",
    name: "Counter-Strike 2",
    launcher: "steam",
    profileId: "cs2-competitive",
    installPath: "C:\\Steam\\steamapps\\common\\Counter-Strike Global Offensive",
    ...overrides,
  };
}
