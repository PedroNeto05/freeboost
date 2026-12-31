import { screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import type { HardwareCheck, Impact } from "@/lib/types";
import { hardwareCheck, okCheck, securityCheck, tipCheck, unknownCheck } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { CheckRow } from "./check-row";

/** The small line under the summary: "<status> · <where to fix> · <gain badge>" (badge only when it matters). */
function metaLine(check: HardwareCheck, impact?: Impact | "antiCheat") {
  const parts = [i18n.t(`hardware:status.${check.status}`), i18n.t(`hardware:location.${check.location}`)];
  if (impact) parts.push(i18n.t(`hardware:impact.${impact}`));
  return parts.join(" · ");
}

const howToButton = () => screen.queryByRole("button", { name: i18n.t("hardware:check.howTo") });

describe.each(TEST_LANGUAGES)("CheckRow (%s)", (language) => {
  it("shows a check that can be improved: status, current → recommended value and gain", () => {
    const check = hardwareCheck();
    renderWithProviders(<CheckRow check={check} />, { language });

    expect(screen.getByRole("heading", { level: 3, name: check.title })).toBeInTheDocument();
    expect(screen.getByLabelText(i18n.t("hardware:status.improve"))).toBeInTheDocument();
    expect(screen.getByText(check.current!)).toBeInTheDocument();
    expect(screen.getByLabelText(i18n.t("hardware:check.changesTo"))).toBeInTheDocument();
    expect(screen.getByText(check.recommended!)).toBeInTheDocument();
    expect(screen.getByText(check.summary)).toBeInTheDocument();
    expect(screen.getByText(metaLine(check, "high"))).toBeInTheDocument();
  });

  it("opens the step-by-step for each motherboard brand on 'How to'", async () => {
    const check = hardwareCheck();
    const { user } = renderWithProviders(<CheckRow check={check} />, { language });

    expect(screen.queryByText(check.steps[0])).not.toBeInTheDocument();
    await user.click(howToButton()!);

    const steps = screen.getAllByRole("listitem");
    expect(steps.map((li) => li.textContent)).toEqual(check.steps);
    expect(screen.getByRole("list")).toContainElement(steps[0]);
  });

  it("marks security items as important for anti-cheat (not FPS) and shows their warning", async () => {
    const check = securityCheck();
    const { user } = renderWithProviders(<CheckRow check={check} />, { language });

    expect(screen.getByText(metaLine(check, "antiCheat"))).toBeInTheDocument();
    expect(screen.queryByText(includesText(i18n.t("hardware:impact.none")))).not.toBeInTheDocument();

    await user.click(howToButton()!);
    expect(screen.getByRole("alert")).toHaveTextContent(check.warning!);
    expect(screen.getByRole("listitem")).toHaveTextContent(check.steps[0]);
  });

  it("shows an item that is already right without a gain badge or 'How to'", () => {
    const check = okCheck();
    renderWithProviders(<CheckRow check={check} />, { language });

    expect(screen.getByLabelText(i18n.t("hardware:status.ok"))).toBeInTheDocument();
    expect(screen.getByText(metaLine(check))).toBeInTheDocument();
    // Only the current value: no arrow to a recommended one.
    expect(screen.getByText(check.current!)).toBeInTheDocument();
    expect(screen.queryByLabelText(i18n.t("hardware:check.changesTo"))).not.toBeInTheDocument();
    expect(howToButton()).not.toBeInTheDocument();
  });

  it("shows items to check by hand and tips with their gain badge", () => {
    const manual = unknownCheck();
    const tip = tipCheck();
    renderWithProviders(
      <>
        <CheckRow check={manual} />
        <CheckRow check={tip} />
      </>,
      { language },
    );

    expect(screen.getByLabelText(i18n.t("hardware:status.unknown"))).toBeInTheDocument();
    expect(screen.getByText(metaLine(manual, "medium"))).toBeInTheDocument();
    expect(screen.getByLabelText(i18n.t("hardware:status.tip"))).toBeInTheDocument();
    // A tip that doesn't change FPS says so ("No effect on FPS").
    expect(screen.getByText(metaLine(tip, "none"))).toBeInTheDocument();
    // Only the manual item has steps.
    expect(screen.getAllByRole("button", { name: i18n.t("hardware:check.howTo") })).toHaveLength(1);
  });
});

function includesText(text: string) {
  return (content: string) => content.includes(text);
}
