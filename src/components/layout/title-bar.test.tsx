import { screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import i18n from "@/lib/i18n";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, runOutsideTauri } from "@/test/tauri";
import { TitleBar } from "./title-bar";

const WINDOW = { label: "main" };
const button = (key: "minimize" | "maximize" | "restore" | "close") =>
  screen.getByRole("button", { name: i18n.t(`layout:titleBar.${key}`) });

/** The window plugin commands the title bar uses (`getCurrentWindow()` of @tauri-apps/api/window). */
function mockWindow(maximized = false) {
  return mockTauri({
    "plugin:window|is_maximized": maximized,
    "plugin:window|minimize": null,
    "plugin:window|toggle_maximize": null,
    "plugin:window|close": null,
  });
}

describe.each(TEST_LANGUAGES)("TitleBar (%s)", (language) => {
  it("minimizes, maximizes and closes the window", async () => {
    const tauri = mockWindow();
    const { user } = renderWithProviders(<TitleBar />, { language, sidebar: true });
    await waitFor(() => expect(tauri.callsTo("plugin:window|is_maximized")).toHaveLength(1));

    await user.click(button("minimize"));
    expect(tauri.callsTo("plugin:window|minimize")).toEqual([WINDOW]);
    await user.click(button("maximize"));
    expect(tauri.callsTo("plugin:window|toggle_maximize")).toEqual([WINDOW]);
    await user.click(button("close"));
    expect(tauri.callsTo("plugin:window|close")).toEqual([WINDOW]);
  });

  it("offers to restore when the window opens maximized, and follows resizes", async () => {
    const tauri = mockWindow(true);
    renderWithProviders(<TitleBar />, { language, sidebar: true });

    expect(await screen.findByRole("button", { name: i18n.t("layout:titleBar.restore") })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("layout:titleBar.maximize") })).toBeNull();

    // The user restores the window (e.g. double-click on the bar): the label follows the resize event.
    tauri.on("plugin:window|is_maximized", false);
    await tauri.emit("tauri://resize", { width: 1200, height: 800 });
    expect(await screen.findByRole("button", { name: i18n.t("layout:titleBar.maximize") })).toBeInTheDocument();
  });

  it("shows the app name only when the menu is collapsed", async () => {
    mockWindow();
    const { unmount } = renderWithProviders(<TitleBar />, { language, sidebar: true });
    expect(screen.queryByText("FreeBoost")).toBeNull();
    await waitFor(() => expect(button("maximize")).toBeInTheDocument());
    unmount();

    renderWithProviders(
      <SidebarProvider defaultOpen={false}>
        <TitleBar />
      </SidebarProvider>,
      { language },
    );
    expect(screen.getByText("FreeBoost")).toBeInTheDocument();
    await waitFor(() => expect(button("maximize")).toBeInTheDocument());
  });
});

describe("TitleBar outside Tauri", () => {
  it("does nothing in a plain browser (vite dev)", async () => {
    runOutsideTauri();
    const tauri = mockTauri();
    const { user } = renderWithProviders(<TitleBar />, { sidebar: true });

    await user.click(button("minimize"));
    await user.click(button("maximize"));
    await user.click(button("close"));
    expect(tauri.calls.filter((c) => c.cmd.startsWith("plugin:window|"))).toEqual([]);
  });
});
