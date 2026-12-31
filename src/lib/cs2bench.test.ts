import { describe, expect, it } from "vitest";
import { actionTweak, cs2Profile, cs2Screen, profile, tweak } from "@/test/fixtures";
import { setTestLanguage } from "@/test/render";
import {
  estimateMinutes,
  formatDelta,
  formatFps,
  keepAppliedScreen,
  profileScreenEdit,
  windowsSelection,
} from "./cs2bench";

describe("estimateMinutes", () => {
  it("takes about 3 to 4 minutes per CS2 launch", () => {
    expect(estimateMinutes(1)).toEqual([3, 4]);
    expect(estimateMinutes(4)).toEqual([12, 16]);
  });
});

describe("windowsSelection", () => {
  it("is empty while the profile or the tweaks are unknown", () => {
    const none = { changes: [], actions: [], restart: false };
    expect(windowsSelection(undefined, [tweak()])).toEqual(none);
    expect(windowsSelection(profile(), undefined)).toEqual(none);
  });

  it("picks only the toggles still off, unlocked and without a warning on this PC (like ProfilePreview)", () => {
    const tweaks = [
      tweak({ id: "off" }),
      tweak({ id: "on", applied: true }),
      tweak({ id: "locked", locked: "Not supported by this GPU" }),
      tweak({
        id: "warned",
        conflicts: [{ program: "WhatsApp", message: "Calls may drop.", trigger: "enable", severity: "warning" }],
      }),
      tweak({
        id: "info",
        conflicts: [{ program: "OBS", message: "Nothing changes.", trigger: "enable", severity: "info" }],
      }),
      // A warning that only matters when turning it off does not block turning it on.
      tweak({
        id: "warnedOnDisable",
        conflicts: [{ program: "Discord", message: "x", trigger: "disable", severity: "warning" }],
      }),
      actionTweak({ id: "action-in-enable" }),
    ];
    const p = profile({
      enable: ["off", "on", "locked", "warned", "info", "warnedOnDisable", "action-in-enable", "unknown"],
      actions: [],
    });

    expect(windowsSelection(p, tweaks).changes).toEqual([
      { id: "off", enabled: true },
      { id: "info", enabled: true },
      { id: "warnedOnDisable", enabled: true },
    ]);
  });

  it("runs only the tools that are not done yet", () => {
    const tweaks = [
      actionTweak({ id: "flush_dns" }),
      actionTweak({ id: "remove_onedrive", alreadyDone: "OneDrive is not installed" }),
    ];
    const p = profile({ enable: [], actions: ["flush_dns", "remove_onedrive", "unknown"] });

    expect(windowsSelection(p, tweaks).actions).toEqual(["flush_dns"]);
  });

  it("asks for a restart only when a selected toggle needs one", () => {
    const tweaks = [
      tweak({ id: "hags", requiresRestart: true }),
      tweak({ id: "done", requiresRestart: true, applied: true }),
    ];

    expect(windowsSelection(profile({ enable: ["hags"], actions: [] }), tweaks).restart).toBe(true);
    // The only toggle that needs a restart is already on: nothing to restart for.
    expect(windowsSelection(profile({ enable: ["done"], actions: [] }), tweaks).restart).toBe(false);
  });
});

describe("profileScreenEdit", () => {
  const preset = cs2Profile().screen;
  const fullHd = { width: 1920, height: 1080 };
  const windowed = cs2Screen({ ...fullHd, aspect: 1, displayMode: "windowed", refreshRate: null });

  it("switches to fullscreen windowed and keeps the user's resolution if Skins has no monitor modes", () => {
    const current = cs2Screen({ resolutions: [] });
    const skins = { displayMode: "fullscreenWindowed", resolution: null } as const;
    expect(profileScreenEdit(current, skins)).toEqual({ displayMode: "fullscreenWindowed" });
    expect(profileScreenEdit(current, skins, { displayMode: null })).toEqual({});
  });

  it("uses the preset for absent fields and keeps the current values for null fields", () => {
    expect(profileScreenEdit(windowed, preset, { displayMode: null })).toEqual({
      resolution: preset.resolution,
    });
    expect(profileScreenEdit(windowed, preset, { resolution: null })).toEqual({
      displayMode: "fullscreen",
      refreshRate: "144001/1000",
    });
    expect(profileScreenEdit(windowed, preset, { displayMode: null, resolution: null })).toEqual({});
  });

  it("keeps a compatible current refresh rate and otherwise picks the highest supported rate", () => {
    const current = cs2Screen();
    expect(profileScreenEdit(current, { ...preset, resolution: fullHd })).toEqual({ resolution: fullHd });
    const resolution = { width: 1680, height: 1050 };
    expect(profileScreenEdit(current, preset, { resolution })).toEqual({ resolution, refreshRate: "60/1" });
  });

  it("drops an unsupported preset size and still applies fullscreen at a supported current size", () => {
    const screen = { ...windowed, resolutions: windowed.resolutions.slice(0, 1) };
    expect(profileScreenEdit(screen, preset)).toEqual({ displayMode: "fullscreen", refreshRate: "144001/1000" });
    expect(profileScreenEdit({ ...screen, width: 1444 }, preset)).toEqual({});
  });

  it("drops fullscreen when keeping the current size leaves no supported refresh rate", () => {
    expect(profileScreenEdit({ ...windowed, width: 1444 }, preset, { resolution: null })).toEqual({});
    expect(
      profileScreenEdit({ ...windowed, width: 1444 }, preset, { displayMode: "fullscreen", resolution: null }),
    ).toEqual({});
  });
});

describe("keepAppliedScreen", () => {
  it("keeps explicit choices, leaves other fields on the preset, and clears the chosen refresh rate", () => {
    expect(keepAppliedScreen({ displayMode: "windowed" })).toEqual({ displayMode: null });
    expect(keepAppliedScreen({ resolution: { width: 1920, height: 1080 }, refreshRate: "60/1" })).toEqual({
      resolution: null,
    });
    expect(keepAppliedScreen({ displayMode: null, resolution: null })).toEqual({ displayMode: null, resolution: null });
    expect(keepAppliedScreen()).toEqual({});
  });

  it("preserves newer choices while clearing the choices submitted for Apply", () => {
    const resolution = { width: 1920, height: 1080 };
    const submitted = { displayMode: "windowed" as const, resolution, refreshRate: "60/1" };
    expect(keepAppliedScreen({ ...submitted, displayMode: "fullscreen", refreshRate: "144/1" }, submitted)).toEqual({
      displayMode: "fullscreen",
      resolution: null,
      refreshRate: "144/1",
    });
  });
});

describe("formatDelta / formatFps (en)", () => {
  it("formats the FPS change with a sign and one decimal", () => {
    expect(formatDelta(12.34)).toBe("+12.3%");
    expect(formatDelta(-4)).toBe("-4%");
    expect(formatDelta(0)).toBe("0%");
    expect(formatDelta(1234.5)).toBe("+1,234.5%");
  });

  it("never shows '-0%' or '+0%' for changes that round to zero", () => {
    expect(formatDelta(-0.04)).toBe("0%");
    expect(formatDelta(-0.05)).toBe("0%");
    expect(formatDelta(0.04)).toBe("0%");
    expect(formatDelta(-0.06)).toBe("-0.1%");
  });

  it("shows FPS without decimals, with the thousands separator", () => {
    expect(formatFps(249.5)).toBe("250");
    expect(formatFps(1234.4)).toBe("1,234");
  });
});

describe("formatDelta / formatFps (pt-BR)", () => {
  it("follows the interface language", () => {
    setTestLanguage("pt-BR");
    expect(formatDelta(12.34)).toBe("+12,3%");
    expect(formatDelta(-0.04)).toBe("0%");
    expect(formatDelta(-2.26)).toBe("-2,3%");
    expect(formatFps(1234.4)).toBe("1.234");
  });
});
