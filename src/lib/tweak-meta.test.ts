import { describe, expect, it } from "vitest";
import { actionTweak, conflict, dualBootInfo, profile, tweak } from "@/test/fixtures";
import { setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import i18n from "./i18n";
import {
  doneTweakIds,
  dualBootSummary,
  isProfileActive,
  relevantConflicts,
  TWEAK_SECTIONS,
  tweakSection,
} from "./tweak-meta";

const t = () => i18n.getFixedT(null, "optimizations");

describe("doneTweakIds", () => {
  it("counts toggles that are on or locked on this PC, and nothing else", () => {
    const ids = doneTweakIds([
      tweak({ id: "on", applied: true }),
      tweak({ id: "off", applied: false }),
      tweak({ id: "unknown", applied: null }),
      tweak({ id: "hags", applied: false, locked: "Not supported by this GPU" }),
    ]);
    expect([...ids].sort()).toEqual(["hags", "on"]);
  });

  it("is empty while the tweaks are not loaded", () => {
    expect(doneTweakIds(undefined).size).toBe(0);
  });
});

describe("isProfileActive", () => {
  it("is active only when every toggle of the profile is done", () => {
    const p = profile({ enable: ["a", "b"] });
    expect(isProfileActive(p, new Set(["a", "b", "c"]))).toBe(true);
    expect(isProfileActive(p, new Set(["a"]))).toBe(false);
  });

  it("is never active for a profile without toggles (actions only)", () => {
    expect(isProfileActive(profile({ enable: [] }), new Set(["a"]))).toBe(false);
  });
});

describe("relevantConflicts", () => {
  const onEnable = conflict({ program: "WhatsApp", trigger: "enable" });
  const onDisable = conflict({ program: "Laptop on battery", trigger: "disable" });

  it("uses the next operation of the row when none is given (invert the current state)", () => {
    expect(relevantConflicts(tweak({ applied: false, conflicts: [onEnable, onDisable] }))).toEqual([onEnable]);
    expect(relevantConflicts(tweak({ applied: true, conflicts: [onEnable, onDisable] }))).toEqual([onDisable]);
    // Unknown state (null): the next operation is turning it on.
    expect(relevantConflicts(tweak({ applied: null, conflicts: [onEnable, onDisable] }))).toEqual([onEnable]);
  });

  it("follows the explicit operation", () => {
    const item = tweak({ applied: false, conflicts: [onEnable, onDisable] });
    expect(relevantConflicts(item, true)).toEqual([onEnable]);
    expect(relevantConflicts(item, false)).toEqual([onDisable]);
  });

  it("always uses the enable trigger for tools (running is enabling)", () => {
    expect(relevantConflicts(actionTweak({ conflicts: [onEnable, onDisable] }), false)).toEqual([onEnable]);
  });

  it("returns an empty list when there are no conflicts", () => {
    expect(relevantConflicts(tweak({ conflicts: [] }))).toEqual([]);
  });
});

describe("tweakSection", () => {
  it("groups by the primary category, with GPU under Gaming and empty/general under System", () => {
    expect(tweakSection(tweak({ categories: ["network", "gaming"] }))).toBe("network");
    expect(tweakSection(tweak({ categories: ["gpu", "gaming"] }))).toBe("gaming");
    expect(tweakSection(tweak({ categories: ["general"] }))).toBe("general");
    expect(tweakSection(tweak({ categories: [] }))).toBe("general");
  });

  it("moves partition tweaks to Dual boot when another system is detected", () => {
    const detected = dualBootInfo({ detected: true, utcClock: false });
    expect(tweakSection(tweak({ id: "fast-startup", categories: ["performance"] }), detected)).toBe("dualboot");
    expect(tweakSection(tweak({ id: "hibernation", categories: ["performance"] }), detected)).toBe("dualboot");
    // Without dual boot they stay where their category puts them.
    expect(tweakSection(tweak({ id: "fast-startup", categories: ["performance"] }), dualBootInfo())).toBe(
      "performance",
    );
    expect(tweakSection(tweak({ id: "fast-startup", categories: ["performance"] }))).toBe("performance");
  });

  it("moves the clock tweaks to Dual boot only when the other system keeps the clock in UTC", () => {
    const clock = tweak({ id: "utc-time", categories: ["general"] });
    expect(tweakSection(clock, dualBootInfo({ detected: true, utcClock: true }))).toBe("dualboot");
    expect(tweakSection(clock, dualBootInfo({ detected: true, utcClock: false }))).toBe("general");
    expect(tweakSection(tweak({ id: "sync-time" }), dualBootInfo({ detected: true, utcClock: true }))).toBe("dualboot");
  });

  it("lists Dual boot first and System last", () => {
    expect(TWEAK_SECTIONS[0]).toBe("dualboot");
    expect(TWEAK_SECTIONS[TWEAK_SECTIONS.length - 1]).toBe("general");
  });
});

describe("dualBootSummary", () => {
  const linux = { kind: "linux" as const, name: "Linux", locations: ["Disk 0 (P3-256)", "Disk 1 (SSD)"] };

  it("says what was found and where, in English", () => {
    setTestLanguage("en");
    const info = dualBootInfo({ detected: true, systems: [linux] });
    expect(dualBootSummary(info, t())).toBe("Linux found on Disk 0 (P3-256) and Disk 1 (SSD).");
    const three = dualBootInfo({ detected: true, systems: [{ ...linux, locations: ["A", "B", "C"] }] });
    expect(dualBootSummary(three, t())).toBe("Linux found on A, B and C.");
  });

  it("says what was found and where, in Portuguese", () => {
    setTestLanguage("pt-BR");
    const info = dualBootInfo({ detected: true, systems: [linux] });
    expect(dualBootSummary(info, t())).toBe("Linux encontrado em Disk 0 (P3-256) e Disk 1 (SSD).");
  });

  it.each(TEST_LANGUAGES)("handles one location, no location and several systems (%s)", (language) => {
    setTestLanguage(language);
    const info = dualBootInfo({
      detected: true,
      systems: [
        { kind: "linux", name: "Ubuntu", locations: ["Disk 0"] },
        { kind: "macos", name: "macOS", locations: [] },
      ],
    });
    expect(dualBootSummary(info, t())).toBe(
      `${i18n.t("optimizations:dualBoot.foundIn", { name: "Ubuntu", locations: "Disk 0" })} ` +
        i18n.t("optimizations:dualBoot.found", { name: "macOS" }),
    );
  });
});
