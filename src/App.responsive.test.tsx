// Narrow window: the sidebar turns into a menu over the content. jsdom does no layout, so these tests cover what is
// mounted, focus, state and names, never whether something overflows or looks dimmed.
import { act, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { MOBILE_BREAKPOINT } from "@/hooks/use-mobile";
import i18n, { type Language } from "@/lib/i18n";
import { prefetchAll, queryClient } from "@/lib/queries";
import { useNavigation, type PageId } from "@/stores/navigation";
import { bootMocks } from "@/test/boot";
import { profile } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import tauriConfig from "../src-tauri/tauri.conf.json";
import App from "./App";

const WIDE = 1200;
const NARROW = 700;

let width = WIDE;
const listeners = new Set<() => void>();

/** Fake window width: `matchMedia` and `innerWidth` follow it, and listeners hear the changes. */
function setWidth(next: number) {
  width = next;
  vi.stubGlobal("innerWidth", next);
  act(() => listeners.forEach((listener) => listener()));
}

const addListener = (_: unknown, listener: unknown) => listeners.add(listener as () => void);
const removeListener = (_: unknown, listener: unknown) => listeners.delete(listener as () => void);

beforeEach(() => {
  listeners.clear();
  setWidth(WIDE);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => {
    const below = /\(width < (\d+)px\)/.exec(query);
    return {
      get matches() {
        return below ? width < Number(below[1]) : false;
      },
      media: query,
      onchange: null,
      addEventListener: addListener,
      removeEventListener: removeListener,
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    } as unknown as MediaQueryList;
  });
});

async function renderApp(language: Language = "en") {
  const tauri = mockTauri({ ...bootMocks(), list_profiles: [profile()] });
  prefetchAll();
  await waitFor(() => expect(queryClient.isFetching()).toBe(0));
  return { tauri, ...renderWithProviders(<App />, { language }) };
}

const openButton = () => screen.getByRole("button", { name: i18n.t("layout:sidebar.openMenu") });
const queryOpenButton = () => screen.queryByRole("button", { name: i18n.t("layout:sidebar.openMenu"), hidden: true });
const menu = () => screen.getByRole("dialog", { name: i18n.t("layout:sidebar.menuTitle") });
const queryMenu = () => screen.queryByRole("dialog");
const overlay = () => document.querySelector<HTMLElement>('[data-slot="sheet-overlay"]');
/** The space the wide sidebar reserves beside the content; only it can push the content. */
const sidebarGap = () => document.querySelector('[data-slot="sidebar-gap"]');
const wideSidebar = () => sidebarGap()?.parentElement ?? null;
const titleBar = () => document.querySelector<HTMLElement>("header[data-tauri-drag-region]")!;
const navButton = (root: HTMLElement, page: PageId) =>
  within(root).getByRole("button", { name: i18n.t(`layout:nav.${page}`) });

describe.each(TEST_LANGUAGES)("narrow window (%s)", (language) => {
  it("has the open button only when narrow, with its label", async () => {
    await renderApp(language);
    expect(queryOpenButton()).toBeNull();
    expect(wideSidebar()).not.toBeNull();

    setWidth(NARROW);
    expect(openButton()).toHaveAccessibleName(language === "en" ? "Open menu" : "Abrir menu");
    expect(openButton()).toHaveAttribute("aria-expanded", "false");
    expect(sidebarGap()).toBeNull();
    expect(queryMenu()).toBeNull();
    expect(within(titleBar()).getByText("FreeBoost")).toBeInTheDocument();

    setWidth(WIDE);
    expect(queryOpenButton()).toBeNull();
  });

  it("opens over the content without pushing it, takes the focus and gives it back on Esc", async () => {
    const { container, user } = await renderApp(language);
    setWidth(NARROW);
    const button = openButton();

    await user.click(button);
    expect(menu()).toContainElement(document.activeElement as HTMLElement);
    expect(menu()).toHaveAccessibleDescription(i18n.t("layout:sidebar.menuDescription"));
    expect(button).toHaveAttribute("aria-expanded", "true");
    expect(overlay()).not.toBeNull();
    expect(sidebarGap()).toBeNull();
    expect(container).not.toContainElement(menu());

    await user.keyboard("{Escape}");
    await waitFor(() => expect(button).toHaveFocus());
    expect(queryMenu()).toBeNull();
    expect(overlay()).toBeNull();
  });
});

describe("narrow window", () => {
  it.each([
    [MOBILE_BREAKPOINT - 1, true],
    [MOBILE_BREAKPOINT, false],
  ])("at %ipx the menu is hidden: %s", async (px, narrow) => {
    setWidth(px);
    await renderApp();
    expect(queryOpenButton() !== null).toBe(narrow);
    expect(sidebarGap() === null).toBe(narrow);
  });

  it("closes on a backdrop click", async () => {
    const { user } = await renderApp();
    setWidth(NARROW);
    await user.click(openButton());

    await user.click(overlay()!);
    expect(queryMenu()).toBeNull();
    await waitFor(() => expect(openButton()).toHaveFocus());
  });

  it("closes from its own close button", async () => {
    const { user } = await renderApp();
    setWidth(NARROW);
    await user.click(openButton());

    await user.click(within(menu()).getByRole("button", { name: i18n.t("layout:sidebar.closeMenu") }));
    expect(queryMenu()).toBeNull();
  });

  it.each<PageId>(["cleanup", "dashboard"])("closes after choosing %s, even the current page", async (page) => {
    const { user } = await renderApp();
    setWidth(NARROW);
    await user.click(openButton());

    await user.click(navButton(menu(), page));
    expect(queryMenu()).toBeNull();
    expect(useNavigation.getState().page).toBe(page);
    await waitFor(() => expect(openButton()).toHaveFocus());
  });

  it("leaves no menu or dimming behind when the window gets wide with the menu open", async () => {
    const { user } = await renderApp();
    setWidth(NARROW);
    await user.click(openButton());

    setWidth(WIDE);
    expect(queryMenu()).toBeNull();
    expect(overlay()).toBeNull();
    await waitFor(() => expect(document.body.style.pointerEvents).toBe(""));
    expect(wideSidebar()).toHaveAttribute("data-state", "expanded");
    await user.click(navButton(wideSidebar()!, "cleanup"));
    expect(useNavigation.getState().page).toBe("cleanup");

    setWidth(NARROW);
    expect(queryMenu()).toBeNull();
    expect(openButton()).toHaveAttribute("aria-expanded", "false");
  });

  it.each([
    ["collapsed", true],
    ["expanded", false],
  ])("keeps the %s preference across narrow and wide", async (state, collapse) => {
    const { user } = await renderApp();
    if (collapse) await user.click(screen.getByRole("button", { name: i18n.t("layout:sidebar.collapse") }));

    setWidth(NARROW);
    await user.click(openButton());
    await user.click(within(menu()).getByRole("button", { name: i18n.t("layout:sidebar.closeMenu") }));
    setWidth(WIDE);

    expect(wideSidebar()).toHaveAttribute("data-state", state);
  });

  it("keeps the current page and its state across resizes, without asking the backend again", async () => {
    const { tauri, user } = await renderApp();
    await user.click(navButton(wideSidebar()!, "optimizations"));
    const search = screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") });
    await user.type(search, "game");
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    tauri.clearCalls();

    setWidth(NARROW);
    setWidth(WIDE);
    setWidth(NARROW);

    expect(useNavigation.getState().page).toBe("optimizations");
    expect(screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") })).toBe(search);
    expect(search).toHaveValue("game");
    expect(tauri.calls).toEqual([]);
  });

  it("reaches every page and its main control through the menu", async () => {
    setWidth(tauriConfig.app.windows[0].minWidth);
    const { user } = await renderApp();
    const pages: [PageId, string, () => string | RegExp | ((name: string) => boolean)][] = [
      ["profiles", "button", () => new RegExp(profile().name)],
      ["optimizations", "searchbox", () => i18n.t("optimizations:search.label")],
      ["cleanup", "button", () => i18n.t("cleanup:rescan")],
      ["deepscan", "button", () => i18n.t("deepscan:idle.start")],
      ["games", "button", () => i18n.t("layout:nav.hardware")],
      ["cs2", "tab", () => i18n.t("games:cs2.tabs.video")],
      ["hardware", "button", () => i18n.t("hardware:rescan")],
      ["apps", "tab", () => (name) => name.startsWith(i18n.t("apps:tabs.programs"))],
      ["repair", "button", () => i18n.t("repair:actions.dismScan.button")],
      ["restore", "button", () => i18n.t("restore:points.goBack.button")],
      ["settings", "combobox", () => i18n.t("settings:language.title")],
      ["dashboard", "button", () => i18n.t("dashboard:quick.viewTweaks")],
    ];

    for (const [page, role, name] of pages) {
      await user.click(openButton());
      await user.click(navButton(menu(), page));
      expect(queryMenu()).toBeNull();
      const current = document.querySelector<HTMLElement>("[data-page-scroll]:not([hidden])")!;
      const control = within(current).getAllByRole(role, { name: name() })[0];
      expect(control).toBeVisible();
      expect(control).toBeEnabled();
    }
  });
});

describe("window size in tauri.conf.json", () => {
  const [window] = tauriConfig.app.windows;

  it("lets the window get narrow enough for the menu, and still opens wide", () => {
    expect(window.minWidth).toBeLessThan(MOBILE_BREAKPOINT);
    expect(window.width).toBeGreaterThanOrEqual(MOBILE_BREAKPOINT);
  });
});
