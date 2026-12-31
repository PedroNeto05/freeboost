import { describe, expect, it } from "vitest";
import { setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import i18n from "./i18n";
import { IMPACT_KEY } from "./impact";
import type { Impact } from "./types";

const IMPACTS: readonly Impact[] = ["high", "medium", "low", "none"];

describe.each(TEST_LANGUAGES)("IMPACT_KEY (%s)", (language) => {
  it("has a gain badge written in this language for every impact level", () => {
    expect(Object.keys(IMPACT_KEY).sort()).toEqual([...IMPACTS].sort());
    for (const impact of IMPACTS) {
      // Straight from this language's resources: a key missing here would silently fall back to English.
      expect(typeof i18n.getResource(language, "hardware", IMPACT_KEY[impact])).toBe("string");
    }
  });

  it("gives each level its own label", () => {
    setTestLanguage(language);
    const labels = IMPACTS.map((impact) => i18n.t(IMPACT_KEY[impact], { ns: "hardware" }));
    expect(new Set(labels).size).toBe(IMPACTS.length);
    for (const label of labels) expect(label).not.toMatch(/^impact\./);
  });
});
