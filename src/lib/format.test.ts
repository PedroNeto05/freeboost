import { describe, expect, it } from "vitest";
import { GIB } from "@/test/fixtures";
import { setTestLanguage } from "@/test/render";
import { runOutsideTauri } from "@/test/tauri";
import {
  errorMessage,
  formatBytes,
  formatDuration,
  formatNumber,
  formatPercent,
  formatToolRun,
  formatUptime,
} from "./format";
import i18n from "./i18n";

describe("format (en)", () => {
  it("formats sizes with Windows suffixes (binary base, GB not GiB)", () => {
    expect(formatBytes(16 * GIB)).toBe("16 GB");
    expect(formatBytes(476.94 * GIB)).toBe("476.9 GB");
    expect(formatBytes(-5)).toBe("0 B");
    expect(formatBytes(null)).toBe("—");
  });

  it("formats numbers, percentages, durations and uptime", () => {
    expect(formatNumber(1234567)).toBe("1,234,567");
    expect(formatPercent(41.6)).toBe("42%");
    expect(formatPercent(Number.NaN)).toBe("—");
    expect(formatDuration(12_340)).toBe("12.3 s");
    expect(formatUptime(3 * 86_400 + 4 * 3600 + 12 * 60)).toBe("3d 4h 12m");
  });

  it("rounds 59.96 s up to one minute, never '60 s' or '1 min 60 s'", () => {
    expect(formatDuration(59_960)).toBe("1 min 00 s");
    expect(formatDuration(119_600)).toBe("2 min 00 s");
  });
});

describe("format (pt-BR)", () => {
  it("follows the interface language", () => {
    setTestLanguage("pt-BR");
    expect(formatBytes(476.94 * GIB)).toBe("476,9 GB");
    expect(formatNumber(1234567)).toBe("1.234.567");
    expect(formatDuration(12_340)).toBe("12,3 s");
    expect(formatUptime(3 * 86_400 + 4 * 3600 + 12 * 60)).toBe("3d 4h 12min");
  });
});

describe("errorMessage", () => {
  it("shows the backend message as is (Rust already translated it)", () => {
    expect(errorMessage("Acesso negado")).toBe("Acesso negado");
    expect(errorMessage(new Error("boom"))).toBe("boom");
    expect(errorMessage({ weird: true })).toBe(i18n.t("common:errors.unknown"));
  });

  it("says the action only works in the app when running in a plain browser", () => {
    runOutsideTauri();
    setTestLanguage("pt-BR");
    // Expected text read from the translation itself: the test survives a wording change.
    expect(errorMessage("anything")).toBe(i18n.t("common:errors.onlyInApp"));
  });
});

it("formats completion, failure, and opening in the app language with the local date when needed", () => {
  const endedAt = new Date(2026, 11, 30, 1, 46).getTime();
  const nextDay = new Date(2026, 11, 31).getTime();
  const run = { endedAt, durationMs: 59_999 };
  expect(formatToolRun({ ...run, outcome: "finished" }, endedAt)).toEqual({
    label: "Completed at 1:46 AM",
    duration: null,
  });
  expect(formatToolRun({ ...run, outcome: "opened" }, nextDay).label).toBe("Opened on 12/30/26 at 1:46 AM");

  setTestLanguage("pt-BR");
  expect(formatToolRun({ ...run, outcome: "finished" }, endedAt).label).toBe("Concluído às 01:46");
  expect(formatToolRun({ ...run, outcome: "failed" }, endedAt).label).toBe("Falhou às 01:46");
  expect(formatToolRun({ ...run, outcome: "finished", durationMs: 637_000 }, endedAt)).toEqual({
    label: "Concluído às 01:46",
    duration: "em 10 min 37 s",
  });
  expect(formatToolRun({ ...run, outcome: "finished", durationMs: 8_640_000 }, nextDay)).toEqual({
    label: "Concluído em 30/12/2026 às 01:46",
    duration: "em 2 h 24 min 00 s",
  });
});
