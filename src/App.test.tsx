import { onlineManager } from "@tanstack/react-query";
import { act, screen, waitFor, within } from "@testing-library/react";
import { toast } from "@/lib/toast";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { syncBackendLocale } from "@/lib/language";
import { prefetchAll, queries, queryClient } from "@/lib/queries";
import { startTheme } from "@/lib/theme";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useNavigation } from "@/stores/navigation";
import { cs2BenchOutcome, cs2BenchResult } from "@/test/fixtures";
import { pending } from "@/test/promises";
import { bootMocks } from "@/test/boot";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, runOutsideTauri } from "@/test/tauri";
import App from "./App";

const PAGES = {
  dashboard: "dashboard:page.title",
  profiles: "profiles:title",
  optimizations: "optimizations:title",
  cleanup: "cleanup:title",
  deepscan: "deepscan:title",
  games: "games:title",
  cs2: "layout:nav.cs2",
  hardware: "hardware:title",
  apps: "apps:page.title",
  repair: "repair:title",
  restore: "restore:title",
  settings: "settings:title",
} as const;
const PAGE_IDS = Object.keys(PAGES) as (keyof typeof PAGES)[];

/** Texts that say "there is nothing here" (or that this PC lacks something): only true once the data arrives. */
const EMPTY_CLAIMS = [
  "optimizations:empty.noneInTab",
  "cleanup:empty.title",
  "apps:programs.noneFound",
  "apps:bloatware.empty.title",
  "apps:startup.empty.title",
  "restore:points.empty.title",
  "restore:backups.empty.title",
  "games:list.none",
  "games:cs2.notInstalled.title",
  "games:latency.windowed.requiresVersion",
  "dashboard:storage.empty",
  "dashboard:quick.allDone",
  "dashboard:shortcuts.allGood",
  "hardware:filter.emptyTitle",
] as const;

/** Every backend answer stays pending, as right after the window opens. */
function pendingMocks() {
  const names = Object.keys(bootMocks()) as (keyof ReturnType<typeof bootMocks>)[];
  return Object.fromEntries(names.map((name) => [name, pending]));
}

function sidebarLink(container: HTMLElement, page: keyof typeof PAGES) {
  const sidebar = container.querySelector<HTMLElement>('[data-slot="sidebar-inner"]');
  if (!sidebar) throw new Error("Missing app sidebar");
  return within(sidebar).getByRole("button", { name: i18n.t(`layout:nav.${page}`) });
}

const heading = (page: keyof typeof PAGES) => screen.getByRole("heading", { level: 1, name: i18n.t(PAGES[page]) });

describe("FreeBoost offline", () => {
  it("loads local data at boot with the network disconnected", async () => {
    const tauri = mockTauri({ ...bootMocks(), games_list: [] });
    onlineManager.setOnline(false);
    try {
      prefetchAll();
      await waitFor(() => expect(tauri.callsTo("system_info")).toHaveLength(1));
      await waitFor(() => expect(queryClient.getQueryData(queries.games.queryKey)).toEqual([]));
    } finally {
      onlineManager.setOnline(true);
    }
  });

  it("runs local maintenance with the network disconnected", async () => {
    const tauri = mockTauri({
      ...bootMocks(),
      repair_run: { exitCode: 0, output: "Finished", restartRequired: false },
    });
    onlineManager.setOnline(false);
    try {
      useNavigation.getState().setPage("repair");
      const { user } = renderWithProviders(<App />);
      await user.click(screen.getByRole("button", { name: i18n.t("repair:actions.sfcVerify.button") }));
      await user.click(
        within(screen.getByRole("alertdialog")).getByRole("button", { name: i18n.t("common:actions.confirm") }),
      );
      await waitFor(() => expect(tauri.callsTo("repair_run")).toHaveLength(1));
    } finally {
      onlineManager.setOnline(true);
    }
  });
});

it("switches the palette from Settings without remounting a visited page or the toaster", async () => {
  mockTauri(bootMocks());
  runOutsideTauri();
  prefetchAll();
  const stop = startTheme();
  const root = document.documentElement;
  try {
    const { container, user } = renderWithProviders(<App />);
    await user.click(sidebarLink(container, "optimizations"));
    const search = screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") });
    await user.type(search, "game");
    act(() => {
      toast("Theme test", { persistent: true });
    });
    const toaster = (await screen.findByText("Theme test")).closest("[data-sonner-toaster]");
    expect(toaster).toHaveAttribute("data-sonner-theme", "dark");

    await user.click(sidebarLink(container, "settings"));
    await user.click(screen.getByRole("combobox", { name: "Theme" }));
    await user.click(screen.getByRole("option", { name: "Light" }));
    expect(root.dataset.theme).toBe("light");
    expect(toaster).toHaveAttribute("data-sonner-theme", "light");

    await user.click(sidebarLink(container, "optimizations"));
    expect(screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") })).toBe(search);
    expect(search).toHaveValue("game");
  } finally {
    stop();
    delete root.dataset.theme;
    root.classList.remove("dark");
  }
});

describe.each(TEST_LANGUAGES)("FreeBoost app shell (%s)", (language) => {
  it("shows the current benchmark completion on another page only once", async () => {
    mockTauri({ ...bootMocks(), cs2bench_run: cs2BenchOutcome({ result: cs2BenchResult() }) });
    const { user, container } = renderWithProviders(<App />, { language });
    await user.click(sidebarLink(container, "games"));
    expect(heading("games")).toBeVisible();
    await act(() =>
      useCs2BenchStore.getState().run({
        profileId: "competitive",
        changes: [],
        actions: [],
        createRestorePoint: false,
      }),
    );
    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.title") });
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.close") }));
    await user.click(sidebarLink(container, "dashboard"));
    await user.click(sidebarLink(container, "games"));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });
  it("prefetches the app and opens every page through the sidebar", async () => {
    const tauri = mockTauri(bootMocks());

    await syncBackendLocale(language);
    prefetchAll();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { container, user } = renderWithProviders(<App />, { language });

    expect(tauri.calls[0]).toEqual({ cmd: "set_locale", args: { locale: language } });
    for (const page of PAGE_IDS) {
      const link = sidebarLink(container, page);
      await user.click(link);
      expect(link).toHaveAttribute("aria-current", "page");
      expect(heading(page)).toBeInTheDocument();
    }

    expect(tauri.callsTo("hardware_scan")).toHaveLength(1);
    expect(tauri.callsTo("deepscan_start")).toEqual([]);
    expect(tauri.callsTo("repair_run")).toEqual([]);
  });

  it("shows one general anti-cheat note on Dashboard and the details only in Settings", async () => {
    mockTauri(bootMocks());
    prefetchAll();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { container, user } = renderWithProviders(<App />, { language });
    const note = i18n.t("dashboard:quick.antiCheatNote");
    const details = i18n.t("settings:about.anticheatDescription");
    const generalReassurance =
      /(?:leaves?.*alone|(?:doesn't|nothing|no optimization).*\b(?:touch|interfere)|never touched|não (?:mexe|interfere|altera)|nunca são tocados).*(?:anti-cheat|FACEIT)|(?:anti-cheat|FACEIT).*(?:alone|never touched)/i;

    for (const page of PAGE_IDS) {
      await user.click(sidebarLink(container, page));
      const content = within(heading(page).closest<HTMLElement>("[data-page-scroll]")!);
      const check = () => {
        expect(content.queryAllByText(note)).toHaveLength(page === "dashboard" ? 1 : 0);
        expect(content.queryAllByText(details)).toHaveLength(page === "settings" ? 1 : 0);
        expect(content.queryAllByText(generalReassurance).map((element) => element.textContent)).toEqual(
          page === "dashboard" ? [note] : page === "settings" ? [details] : [],
        );
      };
      check();
      if (page === "cs2") {
        for (const tab of ["windows", "latency", "inGame", "setup"] as const) {
          await user.click(
            content.getByRole("tab", {
              name:
                tab === "setup" ? `${i18n.t("games:cs2.tabs.setup")} Experimental` : i18n.t(`games:cs2.tabs.${tab}`),
            }),
          );
          check();
        }
      }
    }
  });

  it("shows every page at once, with no wait indicator or empty claim, while the backend has not answered", () => {
    mockTauri(pendingMocks());
    prefetchAll();
    const { container } = renderWithProviders(<App />, { language });

    for (const page of PAGE_IDS) {
      act(() => useNavigation.getState().setPage(page));

      // Synchronous: no await between the switch and these checks.
      const current = heading(page).closest<HTMLElement>("[data-page-scroll]")!;
      expect(container.querySelector(".animate-spin, .animate-pulse")).toBeNull();
      // The Dashboard has usage meters (bars that are part of the screen), no other page has a progress bar.
      const bars = page === "dashboard" ? [] : within(current).queryAllByRole("progressbar");
      expect(bars).toEqual([]);
      // Hardware & BIOS has a counter labeled with the same words (shown with a dash, no claim).
      const claims = EMPTY_CLAIMS.filter((key) => page !== "hardware" || key !== "dashboard:shortcuts.allGood");
      expect(claims.map((key) => i18n.t(key)).filter((text) => current.textContent.includes(text))).toEqual([]);
    }
  });

  it("keeps the state of the visited screens and asks the backend nothing again", async () => {
    const tauri = mockTauri(bootMocks());
    prefetchAll();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { container, user } = renderWithProviders(<App />, { language });
    for (const page of PAGE_IDS) await user.click(sidebarLink(container, page));

    await user.click(sidebarLink(container, "optimizations"));
    const search = screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") });
    await user.type(search, "game");
    await user.click(sidebarLink(container, "apps"));
    await user.click(screen.getByRole("tab", { name: (n) => n.startsWith(i18n.t("apps:tabs.startup")) }));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    tauri.clearCalls();

    for (const page of PAGE_IDS) {
      if (page !== "dashboard") await user.click(sidebarLink(container, page));
    }
    await user.click(sidebarLink(container, "optimizations"));
    expect(screen.getByRole("searchbox", { name: i18n.t("optimizations:search.label") })).toHaveValue("game");
    await user.click(sidebarLink(container, "apps"));
    expect(screen.getByRole("tab", { name: (n) => n.startsWith(i18n.t("apps:tabs.startup")) })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(tauri.calls).toEqual([]);
  });
});
