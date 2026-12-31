import { describe, expect, it } from "vitest";
import { daysAgo, installedProgram } from "@/test/fixtures";
import { setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import i18n from "./i18n";
import { daysSince, isRemovalCandidate, lastUsedLabel, programUsageLabel, STALE_DAYS, usageRank } from "./usage";

/** Fixed "now" (2026-12-26 12:00 UTC): every date below is relative to it. */
const NOW = Date.UTC(2026, 11, 26, 12);
const ago = (days: number) => daysAgo(days, NOW);

/**
 * Expected text read from the exact plural form (`_zero` / `_one` / `_other`): checks which form was picked
 * without depending on the wording.
 */
const usage = (key: string, days?: string) => i18n.t(`apps:usage.${key}` as never, { days });
const label = (overrides: Parameters<typeof installedProgram>[0]) =>
  programUsageLabel(installedProgram(overrides), NOW);
const installed = (days: number) => label({ lastUsed: null, installedAt: ago(days) }).text;
const candidate = (overrides: Parameters<typeof installedProgram>[0]) =>
  isRemovalCandidate(installedProgram(overrides), NOW);

describe("daysSince", () => {
  it("counts whole days and never goes negative (clock skew)", () => {
    expect(daysSince(ago(0), NOW)).toBe(0);
    expect(daysSince(ago(12), NOW)).toBe(12);
    expect(daysSince(NOW / 1000 - 86_399, NOW)).toBe(0);
    expect(daysSince(NOW / 1000 + 3600, NOW)).toBe(0);
  });
});

describe.each(TEST_LANGUAGES)("usage labels (%s)", (language) => {
  const n = (value: number) => new Intl.NumberFormat(language === "en" ? "en-US" : "pt-BR").format(value);

  it("describes the last use: today, yesterday, N days ago, not used in N days", () => {
    setTestLanguage(language);

    expect(lastUsedLabel(null, NOW)).toBeNull();
    expect(lastUsedLabel(ago(0), NOW)).toEqual({ text: usage("today"), tone: "recent" });
    expect(lastUsedLabel(ago(1), NOW)).toEqual({ text: usage("yesterday"), tone: "recent" });
    expect(lastUsedLabel(ago(2), NOW)).toEqual({ text: usage("daysAgo_other", "2"), tone: "recent" });
    // Up to a week is "recent"; after that, neutral until it becomes stale.
    expect(lastUsedLabel(ago(7), NOW)?.tone).toBe("recent");
    expect(lastUsedLabel(ago(8), NOW)).toEqual({ text: usage("daysAgo_other", "8"), tone: "neutral" });
    expect(lastUsedLabel(ago(STALE_DAYS - 1), NOW)?.tone).toBe("neutral");
    expect(lastUsedLabel(ago(STALE_DAYS), NOW)).toEqual({
      text: usage("notUsedFor_other", n(STALE_DAYS)),
      tone: "stale",
    });
  });

  it("formats the number of days in the interface language", () => {
    setTestLanguage(language);
    expect(lastUsedLabel(ago(1234), NOW)?.text).toBe(usage("notUsedFor_other", n(1234)));
    expect(lastUsedLabel(ago(1234), NOW)?.text).toContain(language === "en" ? "1,234" : "1.234");
  });

  it("labels programs without a usable record (protected, runtime, driver, new install, no record)", () => {
    setTestLanguage(language);

    // Protection and kind win over the last use.
    expect(label({ protected: true, lastUsed: ago(500) })).toEqual({ text: usage("protected"), tone: "neutral" });
    expect(label({ kind: "runtime", lastUsed: null })).toEqual({ text: usage("runtime"), tone: "neutral" });
    expect(label({ kind: "driver", lastUsed: null })).toEqual({ text: usage("driver"), tone: "neutral" });
    expect(label({ lastUsed: ago(3) })).toEqual({ text: usage("daysAgo_other", "3"), tone: "recent" });
    // No use recorded: too early to judge a fresh install, stale otherwise.
    expect(label({ lastUsed: null, installedAt: ago(20) })).toEqual({ text: usage("noRecord"), tone: "stale" });
    expect(label({ lastUsed: null, installedAt: null })).toEqual({ text: usage("noRecord"), tone: "stale" });
    expect(label({ lastUsed: null, installedAt: ago(5) })).toEqual({
      text: usage("installedAgo_other", "5"),
      tone: "neutral",
    });
  });

  it("says 'installed today' for 0 days and uses the singular for 1 day (pt-BR treats 0 as singular)", () => {
    setTestLanguage(language);

    expect(installed(0)).toBe(usage("installedAgo_zero"));
    expect(installed(0)).not.toContain("0");
    expect(installed(1)).toBe(usage("installedAgo_one", "1"));
    expect(installed(1)).not.toBe(usage("installedAgo_other", "1"));
  });
});

describe("isRemovalCandidate", () => {
  it("is a common program not opened in STALE_DAYS days, or never opened", () => {
    expect(candidate({ lastUsed: ago(STALE_DAYS) })).toBe(true);
    expect(candidate({ lastUsed: null, installedAt: ago(100) })).toBe(true);
    expect(candidate({ lastUsed: ago(STALE_DAYS - 1) })).toBe(false);
    expect(candidate({ lastUsed: null, installedAt: ago(2) })).toBe(false);
  });

  it("never suggests protected programs, runtimes, drivers or programs that block removal", () => {
    expect(candidate({ lastUsed: null, protected: true })).toBe(false);
    expect(candidate({ lastUsed: null, kind: "runtime" })).toBe(false);
    expect(candidate({ lastUsed: null, kind: "driver" })).toBe(false);
    expect(candidate({ lastUsed: null, canUninstall: false })).toBe(false);
  });
});

describe("usageRank", () => {
  it("puts forgotten programs first, then the oldest use, then new installs, then what can't be removed", () => {
    const programs = [
      installedProgram({ id: "protected", protected: true, lastUsed: null }),
      installedProgram({ id: "recent", lastUsed: daysAgo(1) }),
      installedProgram({ id: "fresh-install", lastUsed: null, installedAt: daysAgo(2) }),
      installedProgram({ id: "runtime", kind: "runtime", lastUsed: null }),
      installedProgram({ id: "old", lastUsed: daysAgo(300) }),
      installedProgram({ id: "never-used", lastUsed: null, installedAt: daysAgo(400) }),
      installedProgram({ id: "no-remove", canUninstall: false, lastUsed: null }),
      installedProgram({ id: "month", lastUsed: daysAgo(30) }),
    ];
    const order = [...programs].sort((a, b) => usageRank(a) - usageRank(b)).map((p) => p.id);

    expect(order.slice(0, 5)).toEqual(["never-used", "old", "month", "recent", "fresh-install"]);
    expect(order.slice(5).sort()).toEqual(["no-remove", "protected", "runtime"]);
  });
});
