import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n, { type Language } from "@/lib/i18n";
import { setLanguage } from "@/lib/language";
import { appxApp, daysAgo, installedProgram, programsReport, startupItem } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import AppsPage from "./AppsPage";

const oldTool = installedProgram({ id: "id:old", name: "Old Tool", lastUsed: daysAgo(300) });
const dailyApp = installedProgram({ id: "id:daily", name: "Daily App", lastUsed: daysAgo(1) });
const news = appxApp({ id: "Microsoft.BingNews", name: "News" });
const weather = appxApp({ id: "Microsoft.BingWeather", name: "Weather" });
const teams = appxApp({ id: "MSTeams", name: "Microsoft Teams", recommendedRemove: false });
const discord = startupItem();

/** What the boot prefetch leaves in the cache for this screen. */
const BOOT_DATA = {
  programs: programsReport({ programs: [oldTool, dailyApp] }),
  apps: [news, weather, teams],
  startup: [discord],
};

const tab = (key: "programs" | "bloatware" | "startup") =>
  screen.getByRole("tab", { name: new RegExp(`^${i18n.t(`apps:tabs.${key}`)}`) });
const removeButton = (count: number) =>
  screen.getByRole("button", { name: i18n.t("apps:bloatware.removeCount", { count }) });

describe.each(TEST_LANGUAGES)("AppsPage (%s)", (language) => {
  const render = () => renderWithProviders(<AppsPage />, { language, queryData: BOOT_DATA, pageScroll: true });

  it("renders the title and the three tabs with their counts, starting on Programs", () => {
    render();

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("apps:page.title") })).toBeInTheDocument();
    expect(tab("programs")).toHaveTextContent(`${i18n.t("apps:tabs.programs")}2`);
    expect(tab("bloatware")).toHaveTextContent(`${i18n.t("apps:tabs.bloatware")}3`);
    expect(tab("startup")).toHaveTextContent(`${i18n.t("apps:tabs.startup")}1`);
    expect(tab("programs")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") })).toBeInTheDocument();
  });

  it("switches between the tabs instantly, with the footer only on Store apps", async () => {
    const { user } = render();
    expect(screen.queryByRole("button", { name: /\d/ })).not.toBeInTheDocument();

    await user.click(tab("bloatware"));
    expect(screen.getByRole("list", { name: i18n.t("apps:bloatware.listLabel") })).toBeInTheDocument();
    expect(removeButton(2)).toBeEnabled();

    await user.click(tab("startup"));
    expect(screen.getByRole("switch", { name: "Discord" })).toBeChecked();
    expect(screen.queryByRole("button", { name: i18n.t("apps:bloatware.removeCount", { count: 2 }) })).toBeNull();

    await user.click(tab("programs"));
    expect(screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") })).toBeInTheDocument();
  });

  it("keeps the Store apps selection when the user leaves the tab and comes back", async () => {
    const { user } = render();

    await user.click(tab("bloatware"));
    await user.click(screen.getByRole("checkbox", { name: /^Microsoft Teams/ }));
    expect(removeButton(3)).toBeInTheDocument();

    await user.click(tab("startup"));
    await user.click(tab("bloatware"));

    expect(screen.getByRole("checkbox", { name: /^Microsoft Teams/ })).toBeChecked();
    expect(removeButton(3)).toBeInTheDocument();
  });

  it("keeps the program search and its rows ready when switching tabs", async () => {
    const tauri = mockTauri();
    const { user } = render();
    await user.type(screen.getByRole("searchbox", { name: i18n.t("apps:programs.searchLabel") }), "Old");
    expect(screen.getByText("Old Tool")).toBeVisible();
    expect(screen.queryByText("Daily App")).not.toBeInTheDocument();

    await user.click(tab("startup"));
    expect(screen.getByRole("switch", { name: "Discord" })).toBeChecked();
    expect(screen.queryByRole("searchbox")).not.toBeInTheDocument();

    await user.click(tab("programs"));
    expect(screen.getByRole("searchbox", { name: i18n.t("apps:programs.searchLabel") })).toHaveValue("Old");
    expect(screen.getByText("Old Tool")).toBeVisible();
    expect(tauri.callsTo("programs_list")).toEqual([]);
    expect(tauri.callsTo("apps_list")).toEqual([]);
    expect(tauri.callsTo("startup_list")).toEqual([]);
  });
});

describe("AppsPage language switch", () => {
  it.each(TEST_LANGUAGES)("from %s: texts switch at once and the backend lists are read again", async (language) => {
    const other: Language = language === "en" ? "pt-BR" : "en";
    // The backend answers in the new language (Rust translates names and startup origins).
    const tauri = mockTauri({
      programs_list: BOOT_DATA.programs,
      apps_list: BOOT_DATA.apps,
      startup_list: [startupItem({ location: other === "en" ? "Startup folder" : "Pasta Inicializar" })],
    });
    const { user } = renderWithProviders(<AppsPage />, { language, queryData: BOOT_DATA, pageScroll: true });

    await act(() => setLanguage(other));

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("apps:page.title") })).toBeInTheDocument();
    // Last-use labels are built on the frontend: memoized rows redo them in the new language.
    const list = screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") });
    expect(within(list).getByText(i18n.t("apps:usage.yesterday"))).toBeInTheDocument();
    await waitFor(() => expect(tauri.callsTo("set_locale")).toEqual([{ locale: other }]));
    await waitFor(() => expect(tauri.callsTo("startup_list")).toHaveLength(1));
    expect(tauri.callsTo("programs_list")).toHaveLength(1);
    expect(tauri.callsTo("apps_list")).toHaveLength(1);

    await user.click(tab("startup"));
    expect(screen.getByText(other === "en" ? "Startup folder" : "Pasta Inicializar")).toBeInTheDocument();
  });
});
