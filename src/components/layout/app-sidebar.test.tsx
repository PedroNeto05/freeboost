import { screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { useNavigation } from "@/stores/navigation";
import { useUpdater } from "@/stores/updater";
import { cs2benchStatus, updateMetadata } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { AppSidebar } from "./app-sidebar";
import { NAV_GROUPS, SETTINGS_ITEM } from "./nav-items";

const ALL_ITEMS = [...NAV_GROUPS.flatMap((g) => g.items), SETTINGS_ITEM];
const startsWith = (text: string) => (name: string) => name.startsWith(text);
const navButton = (id: string) =>
  screen.getByRole("button", { name: i18n.t(`layout:nav.${id}` as "layout:nav.dashboard") });
const updateButton = () => screen.findByRole("button", { name: startsWith(i18n.t("layout:update.menuItem")) });

/** What the boot prefetch leaves for the sidebar: version and no CS2 benchmark (the update is fetched). */
const BOOT_DATA = { appVersion: "0.1.0", cs2bench: cs2benchStatus() };

describe.each(TEST_LANGUAGES)("AppSidebar (%s)", (language) => {
  it("shows the app version and every screen, grouped", () => {
    renderWithProviders(<AppSidebar />, { language, sidebar: true, queryData: BOOT_DATA });

    expect(screen.getByText("FreeBoost")).toBeInTheDocument();
    expect(screen.getByText("v0.1.0")).toBeInTheDocument();
    for (const group of NAV_GROUPS) {
      expect(screen.getByText(i18n.t(`layout:nav.groups.${group.id}`))).toBeInTheDocument();
    }
    for (const item of ALL_ITEMS) expect(navButton(item.id)).toBeInTheDocument();
    // Language menu and collapse button in the footer.
    expect(screen.getByRole("button", { name: startsWith(i18n.t("layout:sidebar.language")) })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("layout:sidebar.collapse") })).toBeInTheDocument();
  });

  it("marks only the current screen and switches screens on click", async () => {
    const { user } = renderWithProviders(<AppSidebar />, { language, sidebar: true, queryData: BOOT_DATA });

    expect(navButton("dashboard")).toHaveAttribute("aria-current", "page");
    expect(navButton("cleanup")).not.toHaveAttribute("aria-current");

    await user.click(navButton("cleanup"));
    expect(useNavigation.getState().page).toBe("cleanup");
    expect(navButton("cleanup")).toHaveAttribute("aria-current", "page");
    expect(navButton("dashboard")).not.toHaveAttribute("aria-current");

    await user.click(navButton("repair"));
    expect(useNavigation.getState().page).toBe("repair");
    expect(navButton("repair")).toHaveAttribute("aria-current", "page");

    await user.click(navButton("settings"));
    expect(useNavigation.getState().page).toBe("settings");
    expect(navButton("settings")).toHaveAttribute("aria-current", "page");
  });

  it("collapses and expands the menu", async () => {
    const { user } = renderWithProviders(<AppSidebar />, { language, sidebar: true, queryData: BOOT_DATA });

    await user.click(screen.getByRole("button", { name: i18n.t("layout:sidebar.collapse") }));
    const expand = screen.getByRole("button", { name: i18n.t("layout:sidebar.expand") });
    await user.click(expand);
    expect(screen.getByRole("button", { name: i18n.t("layout:sidebar.collapse") })).toBeInTheDocument();
  });

  it("has no update item when there is no new version", async () => {
    const tauri = mockTauri();
    renderWithProviders(<AppSidebar />, { language, sidebar: true, queryData: BOOT_DATA });

    await waitFor(() => expect(tauri.callsTo("plugin:updater|check")).toHaveLength(1));
    expect(screen.queryByRole("button", { name: startsWith(i18n.t("layout:update.menuItem")) })).toBeNull();
  });

  it("shows the update found at boot and opens the update dialog", async () => {
    mockTauri({ "plugin:updater|check": updateMetadata({ version: "0.2.0" }) });
    const { user } = renderWithProviders(<AppSidebar />, { language, sidebar: true, queryData: BOOT_DATA });

    const button = await updateButton();
    expect(button).toHaveTextContent("v0.2.0");
    expect(button).not.toHaveAttribute("aria-disabled");
    await user.click(button);
    expect(useUpdater.getState().dialogOpen).toBe(true);
  });

  it("blocks the update while a CS2 benchmark is pending and says why", async () => {
    const pending = {
      profileId: "p",
      profileName: "P",
      stage: "awaitingRestart" as const,
      startedAt: 0,
      restartDone: false,
    };
    mockTauri({ "plugin:updater|check": updateMetadata() });
    const { user } = renderWithProviders(<AppSidebar />, {
      language,
      sidebar: true,
      queryData: { ...BOOT_DATA, cs2bench: cs2benchStatus({ pending }) },
    });

    const button = await updateButton();
    expect(button).toHaveAttribute("aria-disabled", "true");
    // The reason shows in the tooltip even with the menu expanded.
    await user.hover(button);
    expect(await screen.findByRole("tooltip")).toHaveTextContent(i18n.t("layout:update.blockedByBench"));
    await user.click(button);
    expect(useUpdater.getState().dialogOpen).toBe(false);
  });
});
