import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  AlertDialog,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import i18n from "@/lib/i18n";
import { queryClient } from "@/lib/queries";
import { ANTICHEAT_BLOCKED_EVENT } from "@/lib/types";
import { bootMocks } from "@/test/boot";
import { antiCheatGate } from "@/test/fixtures";
import { renderWithProviders, setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith, runOutsideTauri } from "@/test/tauri";
import { AppGate, bootWithAntiCheatGate } from "./app-gate";

const checkAgainButton = () => screen.getByRole("button", { name: i18n.t("layout:antiCheatGate.checkAgain") });
const dashboardHeading = () => screen.getByRole("heading", { level: 1, name: i18n.t("dashboard:page.title") });

function sidebarLink(container: HTMLElement, page: "optimizations") {
  const sidebar = container.querySelector<HTMLElement>('[data-slot="sidebar-inner"]');
  if (!sidebar) throw new Error("Missing app sidebar");
  return within(sidebar).getByRole("button", { name: i18n.t(`layout:nav.${page}`) });
}

describe.each(TEST_LANGUAGES)("AppGate (%s)", (language) => {
  it("blocks at start without loading anything else and keeps the title bar usable", async () => {
    setTestLanguage(language);
    const tauri = mockTauri({
      anticheat_gate: antiCheatGate({ faceit: true }),
      "plugin:window|is_maximized": false,
      "plugin:window|close": null,
    });

    await bootWithAntiCheatGate();
    const { user } = renderWithProviders(<AppGate />, { language });

    expect(
      screen.getByRole("heading", {
        level: 1,
        name: i18n.t("layout:antiCheatGate.title", { names: "FACEIT" }),
      }),
    ).toBeInTheDocument();
    expect(screen.getByText(i18n.t("layout:antiCheatGate.description"))).toBeInTheDocument();
    expect(checkAgainButton()).toHaveFocus();
    expect(screen.queryByRole("heading", { level: 1, name: i18n.t("dashboard:page.title") })).toBeNull();

    const appCommands = tauri.calls.map((c) => c.cmd).filter((cmd) => !cmd.startsWith("plugin:"));
    expect(appCommands).toEqual(["set_locale", "anticheat_gate"]);

    await user.click(screen.getByRole("button", { name: i18n.t("layout:titleBar.close") }));
    expect(tauri.callsTo("plugin:window|close")).toHaveLength(1);
  });

  it("joins both names with the language's conjunction when both are open", async () => {
    setTestLanguage(language);
    const tauri = mockTauri({
      anticheat_gate: antiCheatGate({ faceit: true, gamersClub: true }),
      "plugin:window|is_maximized": false,
    });

    await bootWithAntiCheatGate();
    renderWithProviders(<AppGate />, { language });

    const names = i18n.t("layout:antiCheatGate.bothNames", { first: "FACEIT", second: "Gamers Club" });
    expect(
      screen.getByRole("heading", { level: 1, name: i18n.t("layout:antiCheatGate.title", { names }) }),
    ).toBeInTheDocument();
    await waitFor(() => expect(tauri.callsTo("plugin:window|is_maximized")).toHaveLength(1));
  });

  it("stays blocked with a status message while still open, then prefetches and mounts the app when clear", async () => {
    setTestLanguage(language);
    const tauri = mockTauri({
      ...bootMocks(),
      anticheat_gate: antiCheatGate({ faceit: true }),
    });

    await bootWithAntiCheatGate();
    const { user } = renderWithProviders(<AppGate />, { language });

    await user.click(checkAgainButton());
    expect(await screen.findByRole("status")).toHaveTextContent(
      i18n.t("layout:antiCheatGate.stillOpen", { names: "FACEIT" }),
    );
    expect(tauri.callsTo("system_info")).toEqual([]);
    expect(screen.queryByRole("heading", { level: 1, name: i18n.t("dashboard:page.title") })).toBeNull();

    tauri.on("anticheat_gate", antiCheatGate());
    await user.click(checkAgainButton());

    await waitFor(() => expect(dashboardHeading()).toBeInTheDocument());
    await waitFor(() => expect(tauri.callsTo("system_info")).toHaveLength(1));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole("button", { name: i18n.t("layout:antiCheatGate.checkAgain") })).toBeNull();
  });

  it("covers a mounted app on the blocked event, keeps its state, and restores focus afterwards", async () => {
    setTestLanguage(language);
    const tauri = mockTauri({
      ...bootMocks(),
      "plugin:window|close": null,
    });

    await bootWithAntiCheatGate();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { container, user } = renderWithProviders(<AppGate />, { language });

    await user.click(sidebarLink(container, "optimizations"));
    const search = screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") });
    await user.type(search, "game");
    expect(search).toHaveFocus();

    await tauri.emit(ANTICHEAT_BLOCKED_EVENT, antiCheatGate({ gamersClub: true }));

    expect(
      screen.getByRole("heading", {
        level: 1,
        name: i18n.t("layout:antiCheatGate.title", { names: "Gamers Club" }),
      }),
    ).toBeInTheDocument();
    expect(checkAgainButton()).toHaveFocus();
    expect(search).toBeInTheDocument();
    expect(search.closest("[aria-hidden='true']")).not.toBeNull();
    expect(search.closest("[inert]")).not.toBeNull();

    const closeButton = screen.getByRole("button", { name: i18n.t("layout:titleBar.close") });
    expect(closeButton.closest("[inert]")).toBeNull();

    await user.click(checkAgainButton());

    await waitFor(() =>
      expect(screen.queryByRole("button", { name: i18n.t("layout:antiCheatGate.checkAgain") })).toBeNull(),
    );
    expect(search).toHaveValue("game");
    expect(search.closest("[aria-hidden='true']")).toBeNull();
    expect(search.closest("[inert]")).toBeNull();
    expect(search).toHaveFocus();
  });

  it("stays clickable above a dialog that was already open", async () => {
    setTestLanguage(language);
    const tauri = mockTauri(bootMocks());
    await bootWithAntiCheatGate();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { user } = renderWithProviders(
      <>
        <AppGate />
        <AlertDialog defaultOpen>
          <AlertDialogContent>
            <AlertDialogTitle>Open dialog</AlertDialogTitle>
            <AlertDialogDescription>Waiting</AlertDialogDescription>
          </AlertDialogContent>
        </AlertDialog>
      </>,
      { language },
    );

    await tauri.emit(ANTICHEAT_BLOCKED_EVENT, antiCheatGate({ faceit: true }));
    expect(checkAgainButton()).toHaveFocus();
    await user.click(checkAgainButton());

    await waitFor(() =>
      expect(screen.queryByRole("button", { name: i18n.t("layout:antiCheatGate.checkAgain") })).toBeNull(),
    );
    expect(screen.getByText("Open dialog")).toBeInTheDocument();
  });

  it("opens the app with a dismissible notice when only Riot Vanguard is open", async () => {
    setTestLanguage(language);
    mockTauri({
      ...bootMocks(),
      anticheat_gate: antiCheatGate({ vanguard: true }),
    });

    await bootWithAntiCheatGate();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { user } = renderWithProviders(<AppGate />, { language });

    expect(dashboardHeading()).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent(i18n.t("layout:vanguard.notice"));

    await user.click(screen.getByRole("button", { name: i18n.t("layout:vanguard.dismiss") }));
    expect(screen.queryByText(i18n.t("layout:vanguard.notice"))).toBeNull();
  });
});

describe("AppGate fallbacks", () => {
  it("opens the app when the initial gate read fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const tauri = mockTauri({
      ...bootMocks(),
      anticheat_gate: rejectWith("Snapshot failed"),
    });
    try {
      await bootWithAntiCheatGate();
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      renderWithProviders(<AppGate />);

      expect(dashboardHeading()).toBeInTheDocument();
      expect(tauri.callsTo("system_info")).toHaveLength(1);
    } finally {
      warn.mockRestore();
    }
  });

  it("opens the app outside Tauri without calling anticheat_gate", async () => {
    runOutsideTauri();
    const tauri = mockTauri(bootMocks());

    await bootWithAntiCheatGate();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    renderWithProviders(<AppGate />);

    expect(dashboardHeading()).toBeInTheDocument();
    expect(tauri.callsTo("anticheat_gate")).toEqual([]);
  });
});
