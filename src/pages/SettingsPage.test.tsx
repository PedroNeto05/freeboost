import { screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n, { LANGUAGES, type Language } from "@/lib/i18n";
import { useSettings } from "@/stores/settings";
import { useUpdater } from "@/stores/updater";
import { cs2benchStatus, updateMetadata } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import SettingsPage from "./SettingsPage";

/** What the boot prefetch leaves in the cache for this screen: version, no update, no CS2 benchmark. */
const BOOT_DATA = { appVersion: "0.1.0", update: null, cs2bench: cs2benchStatus() };

const nativeName = (code: Language) => LANGUAGES.find((l) => l.code === code)?.nativeName ?? code;

describe.each(TEST_LANGUAGES)("SettingsPage (%s)", (language) => {
  const other: Language = language === "en" ? "pt-BR" : "en";

  it("renders every section in the current language", () => {
    renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("settings:title") })).toBeInTheDocument();
    for (const key of ["general", "safety", "about"] as const) {
      expect(screen.getByRole("heading", { level: 2, name: i18n.t(`settings:${key}.title`) })).toBeInTheDocument();
    }
    expect(screen.getByText("0.1.0")).toBeInTheDocument();
    // No update available: no "Update" button.
    expect(screen.queryByRole("button", { name: i18n.t("common:actions.update") })).not.toBeInTheDocument();
  });

  it("turns a safety preference off and on", async () => {
    const { user } = renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });
    const toggle = screen.getByRole("switch", { name: i18n.t("settings:safety.showDangerous.title") });

    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(useSettings.getState().showDangerous).toBe(false);
    await user.click(toggle);
    expect(useSettings.getState().showDangerous).toBe(true);
  });

  it("shows the four themes in order beside Language and saves the selected theme", async () => {
    const { user } = renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });
    const [label, ...options] =
      language === "en"
        ? ["Theme", "System", "Light", "Dark", "Dark green"]
        : ["Tema", "Seguir o sistema", "Claro", "Escuro", "Verde escuro"];
    const theme = screen.getByRole("combobox", { name: label });
    expect(screen.getAllByRole("combobox")).toEqual([
      screen.getByRole("combobox", { name: i18n.t("settings:language.title") }),
      theme,
    ]);
    expect(theme).toHaveTextContent(options[2]);

    await user.click(theme);
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual(options);
    await user.click(screen.getByRole("option", { name: options[3] }));
    expect(theme).toHaveTextContent(options[3]);
    expect(useSettings.getState().theme).toBe("dark-green");
    expect(JSON.parse(localStorage.getItem("freeboost-settings")!).state.theme).toBe("dark-green");
  });

  it(`switches the language to ${other} and tells the backend`, async () => {
    const tauri = mockTauri({ cs2bench_status: cs2benchStatus() });
    const { user } = renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });

    await user.click(screen.getByRole("combobox", { name: i18n.t("settings:language.title") }));
    await user.click(await screen.findByRole("option", { name: nativeName(other) }));

    await waitFor(() => expect(tauri.callsTo("set_locale")).toEqual([{ locale: other }]));
    expect(i18n.language).toBe(other);
    expect(screen.getByRole("heading", { level: 1, name: i18n.t("settings:title") })).toBeInTheDocument();
    // Backend texts are fetched again in the new language (the CS2 status carries translated blockers).
    await waitFor(() => expect(tauri.callsTo("cs2bench_status")).toHaveLength(1));
  });

  it("keeps Revert all out of Settings", () => {
    renderWithProviders(<SettingsPage />, { language, queryData: BOOT_DATA });
    expect(screen.queryByRole("button", { name: i18n.t("restore:revert.button") })).not.toBeInTheDocument();
  });
});

describe("SettingsPage update row", () => {
  it("offers the update found at boot and opens the update dialog", async () => {
    // Through the real updater plugin call: check() turns the metadata into an `Update`.
    mockTauri({ "plugin:updater|check": updateMetadata({ version: "0.2.0" }), cs2bench_status: cs2benchStatus() });
    const { user } = renderWithProviders(<SettingsPage />);

    expect(await screen.findByText(i18n.t("settings:about.updateAvailable", { version: "0.2.0" }))).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.update") }));
    expect(useUpdater.getState().dialogOpen).toBe(true);
  });

  it("blocks the update while a CS2 benchmark is pending", async () => {
    const pending = {
      profileId: "p",
      profileName: "P",
      stage: "awaitingRestart" as const,
      startedAt: 0,
      restartDone: false,
    };
    mockTauri({ "plugin:updater|check": updateMetadata(), cs2bench_status: cs2benchStatus({ pending }) });
    const { user } = renderWithProviders(<SettingsPage />);

    const button = await screen.findByRole("button", { name: i18n.t("common:actions.update") });
    await waitFor(() => expect(button).toHaveAttribute("aria-disabled", "true"));
    await user.click(button);
    expect(useUpdater.getState().dialogOpen).toBe(false);
  });
});
