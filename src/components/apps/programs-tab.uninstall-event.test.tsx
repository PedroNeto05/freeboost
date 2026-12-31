// The end of an uninstall (`programs://uninstall-finished`) is heard by a listener the Programs tab registers
// ONCE per session, at module level, so it keeps working after the user leaves the tab or the screen. The fake
// backend is rebuilt before every test, so a listener registered by an earlier test in the same file would be
// deaf: this flow lives in its own file and in a single test (each test file gets fresh modules).
import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import { UNINSTALL_FINISHED_EVENT } from "@/lib/types";
import AppsPage from "@/pages/AppsPage";
import {
  actionResult,
  appxApp,
  daysAgo,
  installedProgram,
  programsReport,
  startupItem,
  tweak,
  uninstallFinished,
} from "@/test/fixtures";
import { renderWithProviders, setTestLanguage } from "@/test/render";
import { mockTauri } from "@/test/tauri";

const oldTool = installedProgram({ id: "id:old", name: "Old Tool", lastUsed: daysAgo(300) });
const dailyApp = installedProgram({ id: "id:daily", name: "Daily App", lastUsed: daysAgo(1) });
const discord = startupItem();

const isInvalidated = (name: "tweaks" | "startup" | "programs") =>
  queryClient.getQueryState(queries[name].queryKey)?.isInvalidated;
const programsTab = () => screen.getByRole("tab", { name: new RegExp(i18n.t("apps:tabs.programs")) });

describe("ProgramsTab uninstall flow", () => {
  it("updates the list and the related screens when the official uninstaller finishes", async () => {
    const tauri = mockTauri({
      programs_uninstall: actionResult({ message: "Uninstaller opened" }),
      programs_list: programsReport({ programs: [oldTool, dailyApp] }),
      startup_list: [discord],
      list_tweaks: [tweak()],
    });
    const { user } = renderWithProviders(<AppsPage />, {
      pageScroll: true,
      queryData: {
        programs: programsReport({ programs: [oldTool, dailyApp] }),
        startup: [discord],
        apps: [appxApp()],
        tweaks: [tweak()],
      },
    });
    // Open the uninstaller of Old Tool.
    const programsList = screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") });
    const oldRow = within(programsList)
      .getAllByRole("listitem")
      .find((r) => r.textContent?.startsWith("Old Tool"));
    await user.click(within(oldRow!).getByRole("button", { name: i18n.t("apps:programs.uninstall") }));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: i18n.t("apps:programs.confirm.open"),
      }),
    );
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: oldTool.id, complete: false }]));
    expect(await screen.findByText("Uninstaller opened")).toBeInTheDocument();
    tauri.clearCalls();

    // The user moves to another tab while the uninstaller runs: the listener keeps working.
    await user.click(screen.getByRole("tab", { name: new RegExp(i18n.t("apps:tabs.startup")) }));
    expect(screen.queryByRole("list", { name: i18n.t("apps:programs.listLabel") })).not.toBeInTheDocument();

    // Uninstaller closed but the program is still installed (cancelled, or still finishing in %TEMP%):
    // the lists are read again, without the "uninstalled" toast.
    await tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id: oldTool.id, name: "Old Tool", removed: false }));
    await waitFor(() => expect(tauri.callsTo("programs_list")).toHaveLength(1));
    await waitFor(() => expect(tauri.callsTo("startup_list")).toHaveLength(1));
    // Optimizations are not on screen: marked stale, read again when opened (e.g. OneDrive "Already done").
    expect(isInvalidated("tweaks")).toBe(true);
    expect(screen.queryByText(i18n.t("apps:programs.toast.uninstalled", { name: "Old Tool" }))).not.toBeInTheDocument();
    expect(programsTab()).toHaveTextContent("2");

    // It is gone now: the list loses the program and a toast confirms it.
    tauri.on("programs_list", programsReport({ programs: [dailyApp] }));
    await tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id: oldTool.id, name: "Old Tool", removed: true }));
    expect(
      await screen.findByText(i18n.t("apps:programs.toast.uninstalled", { name: "Old Tool" })),
    ).toBeInTheDocument();
    await waitFor(() => expect(programsTab()).toHaveTextContent("1"));
    await user.click(programsTab());
    const list = screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") });
    expect(
      within(list)
        .getAllByRole("listitem")
        .map((r) => r.textContent?.startsWith("Daily App")),
    ).toEqual([true]);

    // The toast follows the interface language at the time the event arrives.
    act(() => setTestLanguage("pt-BR"));
    await tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id: "id:x", name: "Zoom", removed: true }));
    expect(await screen.findByText(i18n.t("apps:programs.toast.uninstalled", { name: "Zoom" }))).toBeInTheDocument();

    // Backup for a missed event: the lists are read again once, when the user comes back to FreeBoost.
    queryClient.setQueryData(queries.tweaks.queryKey, [tweak()]);
    tauri.clearCalls();
    act(() => void window.dispatchEvent(new Event("focus")));
    await waitFor(() => expect(tauri.callsTo("programs_list")).toHaveLength(1));
    await waitFor(() => expect(tauri.callsTo("startup_list")).toHaveLength(1));
    expect(isInvalidated("tweaks")).toBe(true);
    // Only once.
    act(() => void window.dispatchEvent(new Event("focus")));
    expect(tauri.callsTo("programs_list")).toHaveLength(1);
  });
});
