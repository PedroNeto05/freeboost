import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { formatDelta, formatFps } from "@/lib/cs2bench";
import { formatUnixDateTime } from "@/lib/format";
import i18n from "@/lib/i18n";
import { cs2BenchResult, cs2WindowsSummary } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { Cs2BenchResultCard } from "./cs2-bench-result";

const fps = (value: number) => i18n.t("cs2bench:result.fps", { value: formatFps(value) });

describe.each(TEST_LANGUAGES)("Cs2BenchResultCard (%s)", (language) => {
  it("compares the average FPS and the 1% low before and after, in the interface language", () => {
    const result = cs2BenchResult({
      before: { avgFps: 1234.4, p1Fps: 120.2, rounds: [] },
      after: { avgFps: 1387.6, p1Fps: 131.7, rounds: [] },
      avgDeltaPct: 12.34,
      p1DeltaPct: 9.57,
    });
    renderWithProviders(<Cs2BenchResultCard result={result} />, { language });

    expect(screen.getByText(i18n.t("cs2bench:result.profile", { profile: "Competitive" }))).toBeInTheDocument();
    expect(screen.getByText(formatUnixDateTime(result.finishedAt))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cs2bench:result.avgFps"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cs2bench:result.p1"))).toBeInTheDocument();
    expect(screen.getByText(formatDelta(12.34))).toBeInTheDocument();
    expect(screen.getByText(formatDelta(9.57))).toBeInTheDocument();
    for (const value of [1234.4, 1387.6, 120.2, 131.7]) expect(screen.getByText(fps(value))).toBeInTheDocument();
    expect(screen.getAllByText(i18n.t("cs2bench:result.before"))).toHaveLength(2);
    expect(screen.getAllByText(i18n.t("cs2bench:result.after"))).toHaveLength(2);
  });

  it("uses the language's separators for the numbers", () => {
    const result = cs2BenchResult({
      before: { avgFps: 1234.4, p1Fps: 100, rounds: [] },
      after: { avgFps: 1300, p1Fps: 100, rounds: [] },
      avgDeltaPct: 5.36,
    });
    renderWithProviders(<Cs2BenchResultCard result={result} />, { language });

    const [thousands, decimal] = language === "pt-BR" ? [".", ","] : [",", "."];
    expect(screen.getByText(fps(1234.4))).toHaveTextContent(`1${thousands}234`);
    expect(screen.getByText(`+5${decimal}4%`)).toBeInTheDocument();
  });

  it("shows a loss with a minus sign and a gain rounded to zero as 0%", () => {
    renderWithProviders(<Cs2BenchResultCard result={cs2BenchResult({ avgDeltaPct: -3.2, p1DeltaPct: -0.04 })} />, {
      language,
    });

    expect(screen.getByText(formatDelta(-3.2))).toHaveTextContent(/^-3[.,]2%$/);
    expect(screen.getByText("0%")).toBeInTheDocument();
    expect(screen.queryByText("-0%")).not.toBeInTheDocument();
  });

  it("warns when the map changed between the before and the after", () => {
    const { unmount } = renderWithProviders(<Cs2BenchResultCard result={cs2BenchResult()} />, { language });
    expect(screen.queryByText(i18n.t("cs2bench:result.mapChanged"))).not.toBeInTheDocument();
    unmount();

    renderWithProviders(<Cs2BenchResultCard result={cs2BenchResult({ mapChanged: true })} />, { language });
    expect(screen.getByText(i18n.t("cs2bench:result.mapChanged"))).toBeInTheDocument();
  });

  it("lists the Windows optimizations that failed", () => {
    const windows = cs2WindowsSummary({ failed: ["HAGS — not supported", "Game Mode — access denied"] });
    renderWithProviders(<Cs2BenchResultCard result={cs2BenchResult({ windows })} />, { language });

    expect(screen.getByText(i18n.t("cs2bench:result.windowsFailed"))).toBeInTheDocument();
    expect(screen.getByText("HAGS — not supported")).toBeInTheDocument();
    expect(screen.getByText("Game Mode — access denied")).toBeInTheDocument();
  });

  it("shows the rounds, the Windows summary and the video changes in the details", async () => {
    const result = cs2BenchResult({
      restarted: true,
      windows: cs2WindowsSummary({ applied: 3, actionsRun: 2 }),
      videoChanges: [
        { key: "setting.mat_vsync", label: "Wait for Vertical Sync", from: "Enabled", to: "Disabled" },
        { key: "setting.r_low_latency", label: "NVIDIA Reflex", from: null, to: "Enabled" },
      ],
    });
    const { user } = renderWithProviders(<Cs2BenchResultCard result={result} />, { language });

    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:result.details") }));

    const rounds = (r: typeof result.before) =>
      r.rounds.map((x) => `${formatFps(x.avgFps)}/${formatFps(x.p1Fps)}`).join(" · ");
    expect(
      screen.getByText(
        i18n.t("cs2bench:result.rounds", { before: rounds(result.before), after: rounds(result.after) }),
      ),
    ).toBeInTheDocument();
    const items = [i18n.t("cs2bench:result.tweaks", { count: 3 }), i18n.t("cs2bench:result.tools", { count: 2 })].join(
      ", ",
    );
    expect(
      screen.getByText(
        i18n.t("cs2bench:result.windowsLine", { items: `${items} · ${i18n.t("cs2bench:result.withRestart")}` }),
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("Wait for Vertical Sync")).toBeInTheDocument();
    expect(screen.getByText("Enabled → Disabled")).toBeInTheDocument();
    // No previous value: a dash instead of "null".
    expect(screen.getByText("— → Enabled")).toBeInTheDocument();
  });

  it("says the video settings already matched the profile", async () => {
    const result = cs2BenchResult({ videoChanges: [], windows: cs2WindowsSummary({ applied: 1, actionsRun: 0 }) });
    const { user } = renderWithProviders(<Cs2BenchResultCard result={result} />, { language });

    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:result.details") }));

    expect(screen.getByText(i18n.t("cs2bench:result.videoUnchanged"))).toBeInTheDocument();
    // No tools, no restart: only the tweaks.
    expect(
      screen.getByText(
        i18n.t("cs2bench:result.windowsLine", { items: i18n.t("cs2bench:result.tweaks", { count: 1 }) }),
      ),
    ).toBeInTheDocument();
  });
});
