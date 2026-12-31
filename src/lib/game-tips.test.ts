import { describe, expect, it } from "vitest";
import { TEST_LANGUAGES } from "@/test/render";
import { BASE_TWEAK_IDS, GAME_TIPS, hasTipWhy, type TipsGameId } from "./game-tips";
import i18n from "./i18n";
import { IMPACT_KEY } from "./impact";

const GAMES = Object.keys(GAME_TIPS) as TipsGameId[];

describe("GAME_TIPS", () => {
  it("has unique settings and commands per game", () => {
    for (const game of GAMES) {
      const tips = GAME_TIPS[game];
      const ids = tips.settings.map((s) => s.id);
      expect(new Set(ids).size).toBe(ids.length);
      const commands = (tips.commands ?? []).map((c) => c.command);
      expect(new Set(commands).size).toBe(commands.length);
    }
  });

  it("uses impact badges that exist in the hardware namespace", () => {
    const impacts = GAMES.flatMap((g) => GAME_TIPS[g].settings.flatMap((s) => (s.impact ? [s.impact] : [])));
    expect(impacts.length).toBeGreaterThan(0);
    for (const impact of impacts) expect(IMPACT_KEY[impact]).toBeDefined();
  });

  it.each(TEST_LANGUAGES)("has every text in %s (name, value, reason, menu path, console hint)", (language) => {
    const t = i18n.getFixedT(language, "games");
    const missing: string[] = [];
    const check = (key: string) => {
      if (!i18n.exists(key, { lng: language, ns: "games" })) missing.push(key);
      else if (t(key as never) === "") missing.push(key);
    };
    for (const game of GAMES) {
      const tips = GAME_TIPS[game];
      check(`tips.${game}.settingsPath`);
      for (const s of tips.settings) {
        const fields = hasTipWhy(s) ? ["name", "value", "why"] : ["name", "value"];
        for (const field of fields) check(`tips.${game}.settings.${String(s.id)}.${field}`);
      }
      if (tips.commands?.length) check(`tips.${game}.consoleHint`);
      for (const c of tips.commands ?? []) check(`tips.${game}.commands.${String(c.id)}`);
    }
    expect(missing).toEqual([]);
  });

  // A dica de vídeo recomenda HDR em Qualidade, como o perfil Skins.
  it("recommends HDR Quality", () => {
    expect(i18n.getFixedT("en", "games")("tips.cs2.settings.hdr.value")).toBe("Quality");
    expect(i18n.getFixedT("pt-BR", "games")("tips.cs2.settings.hdr.value")).toBe("Qualidade");
  });

  it("only suggests console commands that the player types (no cheats, no config files)", () => {
    for (const game of GAMES) {
      for (const { command } of GAME_TIPS[game].commands ?? []) {
        expect(command).not.toMatch(/sv_cheats|exec|autoexec|\.cfg/i);
      }
    }
  });
});

describe("BASE_TWEAK_IDS", () => {
  it("lists the power and priority tweaks that work for any game", () => {
    expect(BASE_TWEAK_IDS).toEqual(["ultimate-power", "game-priority", "win32-priority", "game-mode"]);
  });
});
