import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import GamesPage from "@/pages/GamesPage";
import { useNavigation } from "@/stores/navigation";
import { useSettings } from "@/stores/settings";
import {
  applyReport,
  cs2benchStatus,
  cs2Profile,
  cs2ReadyStatus,
  cs2VideoSetting,
  hardwareCheck,
  hardwareReport,
  systemInfo,
  tweak,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES, type QuerySeed } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { InGameSettingsSection } from "./input-latency-section";

const windowedTweak = tweak({ id: "windowed-optimizations", name: "Windowed games" });

function gameQueries(queryData: QuerySeed = {}): QuerySeed {
  return {
    games: [],
    profiles: [],
    tweaks: [windowedTweak],
    cs2bench: cs2benchStatus(),
    cs2benchResults: [],
    hardware: hardwareReport({ checks: [] }),
    systemInfo: systemInfo({ osVersion: "24H2 (build 26100.2605)" }),
    ...queryData,
  };
}

const LABELS = {
  en: {
    title: "Display and latency",
    inGameTitle: "In-game settings",
    review: "Review setting",
    apply: "Apply profile (1 change)",
    refreshRate: "Current: 60 Hz · Recommended: 144 Hz",
    currentRate: "Current: 120 Hz",
    requiresVersion: /Requires Windows 11 22H2 or later/,
    enabled: "On",
  },
  "pt-BR": {
    title: "Tela e latência",
    inGameTitle: "Ajustes no jogo",
    review: "Revisar ajuste",
    apply: "Aplicar perfil (1 mudança)",
    refreshRate: "Atual: 60 Hz · Recomendada: 144 Hz",
    currentRate: "Atual: 120 Hz",
    requiresVersion: /Requer Windows 11 22H2 ou mais recente/,
    enabled: "Ativado",
  },
};

describe.each(TEST_LANGUAGES)("input latency (%s)", (language) => {
  const labels = LABELS[language];

  it("shows each detected refresh rate, the in-game latency advice, and opens Hardware & BIOS", async () => {
    const tauri = mockTauri({});
    const checks = [
      hardwareCheck({
        id: "display-refresh-0",
        category: "display",
        title: "Primary monitor",
        current: "60 Hz",
        recommended: "144 Hz",
      }),
      hardwareCheck({
        id: "display-refresh-1",
        category: "display",
        title: "Second monitor",
        current: "120 Hz",
        recommended: null,
      }),
      hardwareCheck(),
    ];
    const { user } = renderWithProviders(<GamesPage />, {
      language,
      queryData: gameQueries({ hardware: hardwareReport({ checks }) }),
    });

    const displaySection = screen.getByRole("heading", { level: 2, name: labels.title }).closest("section")!;
    expect(within(displaySection).getByText(labels.refreshRate)).toBeInTheDocument();
    expect(within(displaySection).getByText(labels.currentRate)).toBeInTheDocument();
    expect(screen.queryByText(checks[2].title)).not.toBeInTheDocument();
    expect(tauri.callsTo("hardware_scan")).toEqual([]);

    const inGameSection = screen.getByRole("heading", { level: 2, name: labels.inGameTitle }).closest("section")!;
    expect(within(inGameSection).getByText(i18n.t("games:latency.reflex.title"))).toBeInTheDocument();
    expect(within(inGameSection).getByText(i18n.t("games:latency.vsync.title"))).toBeInTheDocument();

    await user.click(within(displaySection).getByRole("button", { name: "Hardware & BIOS" }));
    expect(useNavigation.getState().page).toBe("hardware");
  });

  it("offers Windows 11 graphics optimization through the regular confirmation flow", async () => {
    useSettings.setState({ autoRestorePoint: false });
    const tauri = mockTauri({
      apply_tweaks: applyReport({ applied: [windowedTweak.id] }),
      list_tweaks: [{ ...windowedTweak, applied: true }],
    });
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: gameQueries() });

    await user.click(screen.getByRole("button", { name: labels.review }));
    const preview = screen.getByRole("dialog");
    expect(within(preview).getByText(windowedTweak.name)).toBeInTheDocument();
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);

    await user.click(within(preview).getByRole("button", { name: labels.apply }));
    await waitFor(() =>
      expect(tauri.callsTo("apply_tweaks")).toEqual([
        { changes: [{ id: windowedTweak.id, enabled: true }], actions: [] },
      ]),
    );
    expect(await screen.findByText(labels.enabled)).toBeInTheDocument();
  });

  // Regression: before the system info arrived, the row said this PC needed Windows 11 22H2.
  it("makes no claim about the Windows version before the system info arrives", () => {
    mockTauri({});
    renderWithProviders(<GamesPage />, { language, queryData: gameQueries({ systemInfo: undefined }) });

    expect(screen.queryByText(labels.requiresVersion)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: labels.review })).not.toBeInTheDocument();
  });

  it("keeps the app action unavailable on Windows 10", () => {
    mockTauri({});
    renderWithProviders(<GamesPage />, {
      language,
      queryData: gameQueries({
        systemInfo: systemInfo({ osName: "Windows 10 Pro", osVersion: "22H2 (build 19045.6000)" }),
      }),
    });

    expect(screen.getByText(labels.requiresVersion)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: labels.review })).not.toBeInTheDocument();
  });

  it("shows the current Reflex value in CS2 when known and omits a check-in-game label otherwise", () => {
    const reflexSetting = cs2VideoSetting({
      key: "setting.r_low_latency",
      label: "NVIDIA Reflex Low Latency",
      currentValueLabel: "Enabled",
      nvidiaOnly: true,
    });
    const { unmount } = renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: {
        cs2bench: cs2ReadyStatus({ gpuVendor: "nvidia", profiles: [cs2Profile({ settings: [reflexSetting] })] }),
        systemInfo: systemInfo({ gpuNames: ["NVIDIA GeForce RTX 4070"] }),
      },
    });
    expect(screen.getByText("Enabled")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cs2.latency.reflex"))).toBeInTheDocument();
    unmount();

    const { container } = renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: {
        cs2bench: cs2ReadyStatus({ gpuVendor: "amd" }),
        systemInfo: systemInfo({ gpuNames: ["AMD Radeon RX 6600"] }),
      },
    });
    expect(screen.getByText(i18n.t("games:cs2.latency.antiLag.description"))).toBeInTheDocument();
    expect(container.querySelector('[data-slot="item-actions"]')).toBeNull();
  });
});
