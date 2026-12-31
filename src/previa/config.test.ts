import { describe, expect, it } from "vitest";
import { exportCfg, readCfg } from "@/lib/cs2-cfg";
import { authoredScreenHeight, cfgSettings, GROUPS, NOT_IN_PREVIEW, SETTINGS } from "./config";

const bytes = (text: string) => new TextEncoder().encode(text);

describe("configurator settings", () => {
  const keys = Object.keys(SETTINGS);

  it("puts every setting in exactly one group", () => {
    const grouped = Object.values(GROUPS).flatMap((group) => [...group.main, ...group.more]);
    expect([...grouped].sort()).toEqual([...keys].sort());
    expect(cfgSettings().map((s) => s.name)).toEqual(keys);
    for (const key of NOT_IN_PREVIEW) expect(keys).toContain(key);
  });

  it("offers no cheat or development command, and never adds the authored screen height", () => {
    expect(keys).not.toContain("cl_drawhud");
    expect(keys).not.toContain("cl_crosshair_screen_height");
    expect(keys.filter((key) => key.startsWith("sv_"))).toEqual([]);
  });

  it("accepts the command's range where it is wider than the menu's", () => {
    const gap = cfgSettings().find((s) => s.name === "cl_crosshair_gap");
    expect(gap).toMatchObject({ min: -3840, max: 3840 });
  });

  it("reads the authored screen height without listing it as a setting", () => {
    expect(authoredScreenHeight(bytes('cl_crosshair_screen_height "720"\n'))).toBe(720);
    expect(authoredScreenHeight(bytes("sensitivity 1\n"))).toBeUndefined();
  });

  it("uses CFG command order for presets and preserves unknown preset IDs", () => {
    const settings = cfgSettings();
    const cfg = 'viewmodel_presetpos 1; "VIEWMODEL_PRESETPOS" "2"; viewmodel_offset_z -0.5\nviewmodel_presetpos 3\n';
    const file = readCfg(bytes(cfg), settings);
    expect(file.values).toMatchObject({
      viewmodel_fov: 68,
      viewmodel_offset_x: 2.5,
      viewmodel_offset_y: 0,
      viewmodel_offset_z: -0.5,
    });
    const result = exportCfg(file, settings, { ...file.values, viewmodel_offset_y: 1, viewmodel_offset_z: -1 });
    expect(new TextDecoder().decode(result.bytes)).toBe(
      cfg.replace('"2"; viewmodel_offset_z -0.5', '"2"; viewmodel_offset_y "1"; viewmodel_offset_z -1'),
    );
  });
});

const notices = (cfg: string) => readCfg(bytes(cfg), cfgSettings()).notices;

describe("old crosshair names", () => {
  it("pairs each one with the command read today", () => {
    const old = "cl_crosshairsize 2\ncl_crosshairthickness 1\ncl_crosshairgap -3\ncl_crosshaircolor 5\n";
    expect(notices(old)).toEqual([
      { kind: "legacy", names: ["cl_crosshaircolor", "cl_crosshairthickness", "cl_crosshairsize", "cl_crosshairgap"] },
    ]);
    const current = "cl_crosshair_length 2\ncl_crosshair_thickness 1\ncl_crosshair_gap 3\ncl_crosshaircolor_b 5\n";
    expect(notices(old + current)).toEqual([]);
  });
});
