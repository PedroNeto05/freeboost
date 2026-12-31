import { describe, expect, it } from "vitest";
import {
  LAUNCH_GROUPS,
  LAUNCH_LANGUAGES,
  LAUNCH_OPTIONS,
  buildLaunchOptions,
  formatLaunchOption,
  getDefaultSelectedIds,
  launchOptionHint,
  toggleLaunchOption,
  type LaunchOptionId,
  type LaunchOptionValues,
} from "./cs2-launch-options";

const option = (id: LaunchOptionId) => LAUNCH_OPTIONS.find((item) => item.id === id)!;

describe("CS2 launch options", () => {
  it("preselects only the video profiles' FPS default", () => {
    expect(buildLaunchOptions(getDefaultSelectedIds())).toBe("+fps_max 999");
  });

  it("joins selected options once, in display order", () => {
    expect(
      buildLaunchOptions(["exec", "console", "fpsMax", "console"], { exec: "practice-1.cfg", fpsMax: "0400" }),
    ).toBe("+fps_max 400 -console +exec practice-1.cfg");
  });

  it("offers each option once, in a known group, without CS:GO-only flags", () => {
    const tokens = LAUNCH_OPTIONS.map((item) => item.token);
    expect(new Set(tokens).size).toBe(tokens.length);
    expect(LAUNCH_OPTIONS.every((item) => LAUNCH_GROUPS.includes(item.group))).toBe(true);
    for (const retired of ["-tickrate", "-d3d9ex", "-dxlevel"]) expect(tokens).not.toContain(retired);
  });

  it("writes every option with its value", () => {
    const values: LaunchOptionValues = {
      exec: "practice",
      width: "1280",
      height: "960",
      x: "0",
      y: "10",
      freq: "240",
      refresh: "144",
      displayIndex: "1",
      threads: "8",
      mainThreadPriority: "2",
      language: "brazilian",
      map: "de_dust2",
      connect: "example.host:27015",
    };
    for (const item of LAUNCH_OPTIONS) {
      const value = item.id === "fpsMax" ? "999" : values[item.id];
      expect(formatLaunchOption(item, values)).toBe(value ? `${item.token} ${value}` : item.token);
    }
  });

  it("accepts 0 as no FPS limit", () => {
    expect(buildLaunchOptions(["fpsMax"], { fpsMax: "0" })).toBe("+fps_max 0");
  });

  it.each([
    ["fullscreen", "windowed"],
    ["fullscreen", "sw"],
    ["windowed", "sw"],
    ["freq", "refresh"],
    ["vulkan", "dx11"],
    ["joy", "nojoy"],
    ["map", "connect"],
    ["worldwide", "perfectworld"],
  ] as const)("never keeps %s and %s together", (first, second) => {
    expect(toggleLaunchOption(toggleLaunchOption(["console"], first, true), second, true)).toEqual(["console", second]);
    expect(toggleLaunchOption(toggleLaunchOption(["console"], second, true), first, true)).toEqual(["console", first]);
    expect(toggleLaunchOption(["console", first], first, false)).toEqual(["console"]);
  });

  it("points out a lone width, height or noborder", () => {
    expect(launchOptionHint("width", ["width"])).toBe("pair");
    expect(launchOptionHint("height", ["height"])).toBe("pair");
    expect(launchOptionHint("width", ["width", "height"])).toBeUndefined();
    expect(launchOptionHint("noborder", ["noborder"])).toBe("noborder");
    expect(launchOptionHint("noborder", ["noborder", "windowed"])).toBeUndefined();
    expect(launchOptionHint("noborder", ["noborder", "sw"])).toBeUndefined();
    expect(launchOptionHint("noborder", [])).toBeUndefined();
  });

  it.each(["", "abc", "-50", "999 ", '"999"', "1e3", "1.5", "999\n", "10000", "999 -insecure"])(
    "omits an invalid FPS limit %j",
    (fpsMax) => {
      expect(buildLaunchOptions(["fpsMax", "console"], { fpsMax })).toBe("-console");
    },
  );

  it.each([
    ["exec", ["", "../autoexec", "some/file", "some file", '"file"', ".cfg", "a\n", "a;quit", "a +exec b", "-a"]],
    ["width", ["", "319", "7681", "1280 -insecure", "-1280"]],
    ["x", ["-1", "16385", "0 +quit"]],
    ["freq", ["29", "1001", "240hz"]],
    ["threads", ["0", "129", "8 -high"]],
    ["mainThreadPriority", ["3", "-1"]],
    ["language", ["", "klingon", "english -insecure", "constructor"]],
    ["map", ["", "de dust2", "de_dust2 +quit", "de_dust2;quit", '"x"', "maps/x", "-insecure", "a\n"]],
    ["connect", ["", "a b", "a:0", "a:65536", "host;quit", "-insecure", "+quit", "host:27015 -insecure", '"h"']],
  ] as const)("never lets %s carry anything else into the line", (id, inputs) => {
    for (const input of inputs) {
      expect(formatLaunchOption(option(id), { [id]: input })).toBe("");
    }
  });

  it("writes every Steam language code", () => {
    for (const code of Object.keys(LAUNCH_LANGUAGES)) {
      expect(formatLaunchOption(option("language"), { language: code })).toBe(`-language ${code}`);
    }
  });
});
