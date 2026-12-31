import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import type { CheckStatus, HardwareCategory, Impact } from "@/lib/types";
import { CATEGORIES, impactKey, STATUS_META } from "./hardware-meta";

const IMPACTS: Impact[] = ["high", "medium", "low", "none"];

describe("hardware-meta", () => {
  it("labels security items by anti-cheat, whatever their FPS impact", () => {
    for (const impact of IMPACTS) expect(impactKey({ category: "security", impact })).toBe("impact.antiCheat");
  });

  it("labels the other items by their FPS gain", () => {
    expect(impactKey({ category: "memory", impact: "high" })).toBe("impact.high");
    expect(impactKey({ category: "gpu", impact: "medium" })).toBe("impact.medium");
    expect(impactKey({ category: "storage", impact: "low" })).toBe("impact.low");
    expect(impactKey({ category: "bios", impact: "none" })).toBe("impact.none");
  });

  it("has a translated label for every status, category, location and gain in both languages", () => {
    const statuses = Object.keys(STATUS_META) as CheckStatus[];
    expect(statuses.sort()).toEqual(["improve", "ok", "tip", "unknown"]);
    const categories: HardwareCategory[] = ["memory", "cpu", "gpu", "display", "storage", "bios", "security"];
    expect([...CATEGORIES].sort()).toEqual(categories.sort());

    const keys = [
      ...statuses.map((s) => `status.${s}`),
      ...CATEGORIES.map((c) => `category.${c}`),
      ...["bios", "windows", "hardware", "driver"].map((l) => `location.${l}`),
      ...IMPACTS.map((impact) => impactKey({ category: "memory", impact })),
      impactKey({ category: "security", impact: "none" }),
    ];
    // Read each language's own resources (i18n.exists would fall back to English).
    for (const lng of ["en", "pt-BR"]) {
      for (const key of keys) expect(i18n.getResource(lng, "hardware", key), `${lng} hardware:${key}`).toBeTruthy();
    }
  });
});
