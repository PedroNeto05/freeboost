import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Cs2SetupControls } from "@/components/games/cs2-setup-controls";
import i18n from "@/lib/i18n";
import { SETTINGS } from "@/previa/config";
import { useCs2Setup } from "@/stores/cs2-setup";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";

type Style = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;
const STYLES = SETTINGS.cl_crosshairstyle.options as readonly Style[];

const select = (option: "cl_crosshairstyle" | "cl_crosshair_drawoutline") =>
  screen.getByRole("combobox", { name: i18n.t(`games:setup.option.${option}`) });
const styleName = (style: Style) => i18n.t(`games:setup.style.${style}`);
const icon = (element: HTMLElement) => element.querySelector("svg[data-crosshair]");
const drawing = (element: HTMLElement) => within(element).getByTestId("crosshair-shape").innerHTML;

describe.each(TEST_LANGUAGES)("crosshair style previews (%s)", (language) => {
  async function open() {
    const rendered = renderWithProviders(<Cs2SetupControls />, { language });
    await rendered.user.click(select("cl_crosshairstyle"));
    return rendered;
  }

  it("shows a decorative preview for each of the 10 styles, keeping the accessible names", async () => {
    await open();
    expect(screen.getAllByRole("option")).toHaveLength(10);
    for (const style of STYLES) {
      const item = screen.getByRole("option", { name: styleName(style) });
      expect(item.textContent).toBe(styleName(style));
      expect(icon(item)).toHaveAttribute("data-crosshair", String(style));
      expect(icon(item)).toHaveAttribute("aria-hidden", "true");
    }
  });

  it("draws each geometry differently, and the four static-looking crosses alike", async () => {
    await open();
    const shapes = new Map(
      STYLES.map((style) => [style, drawing(screen.getByRole("option", { name: styleName(style) }))]),
    );
    for (const style of [2, 4, 5] as const) expect(shapes.get(style)).toBe(shapes.get(0));
    expect(new Set([0, 1, 3, 6, 7, 8, 9].map((style) => shapes.get(style as Style))).size).toBe(7);
  });

  it("shows the chosen style in the closed field, in the chosen color", async () => {
    const { user } = await open();
    await user.click(screen.getByRole("option", { name: styleName(8) }));
    const field = select("cl_crosshairstyle");
    expect(field).toHaveTextContent(styleName(8));
    expect(icon(field)).toHaveAttribute("data-crosshair", "8");

    act(() => {
      useCs2Setup.getState().setValue("cl_crosshaircolor_r", 12);
      useCs2Setup.getState().setValue("cl_crosshaircolor_g", 34);
      useCs2Setup.getState().setValue("cl_crosshaircolor_b", 56);
    });
    expect(within(field).getByTestId("crosshair-shape")).toHaveAttribute("fill", "rgb(12, 34, 56)");
  });

  it("leaves the other lists without previews", async () => {
    const { user } = renderWithProviders(<Cs2SetupControls />, { language });
    const field = select("cl_crosshair_drawoutline");
    expect(icon(field)).toBeNull();
    await user.click(field);
    for (const item of screen.getAllByRole("option")) expect(icon(item)).toBeNull();
  });
});
