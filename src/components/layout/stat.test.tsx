import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { Stat, StatGrid, UsageBar } from "./stat";

describe("Stat", () => {
  it("shows the label, the value, the hint and extra content", () => {
    renderWithProviders(
      <StatGrid>
        <Stat label="Processor" value="42%" hint="8 cores">
          <span>bar</span>
        </Stat>
        <Stat label="Uptime" value="3h 25m" />
      </StatGrid>,
    );

    for (const text of ["Processor", "42%", "8 cores", "bar", "Uptime", "3h 25m"]) {
      expect(screen.getByText(text)).toBeInTheDocument();
    }
  });
});

describe.each(TEST_LANGUAGES)("UsageBar (%s)", (language) => {
  // Regression: the shadcn Progress dropped `value`, so every bar was announced as indeterminate (no aria-valuenow).
  it("announces the rounded percentage as its value", () => {
    renderWithProviders(<UsageBar value={41.6} />, { language });

    const bar = screen.getByRole("progressbar", { name: "42%" });
    expect(bar).toHaveAttribute("aria-valuenow", "41.6");
    expect(bar).toHaveAttribute("aria-valuemax", "100");
  });

  it("is indeterminate and says it is measuring while there is no value", () => {
    renderWithProviders(<UsageBar value={null} />, { language });

    const bar = screen.getByRole("progressbar", { name: i18n.t("common:status.measuring") });
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(bar).toHaveAttribute("data-state", "indeterminate");
  });
});
