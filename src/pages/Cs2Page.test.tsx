import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import App from "@/App";
import { Cs2ResumeDialog } from "@/components/games/cs2-bench-dialogs";
import { LAUNCH_OPTIONS } from "@/lib/cs2-launch-options";
import { GAME_TIPS, hasTipWhy } from "@/lib/game-tips";
import i18n from "@/lib/i18n";
import { IMPACT_KEY } from "@/lib/impact";
import { prefetchAll, queryClient } from "@/lib/queries";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useNavigation } from "@/stores/navigation";
import { useSettings } from "@/stores/settings";
import { bootMocks } from "@/test/boot";
import {
  applyReport,
  cs2BenchOutcome,
  cs2benchStatus,
  cs2Pending,
  cs2Progress,
  cs2ReadyStatus,
  cs2WindowsProfile,
  gameTweaks,
  genericGameProfile,
  hardwareCheck,
  hardwareReport,
  installedGame,
  systemInfo,
  tweak,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES, type QuerySeed } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import Cs2Page from "./Cs2Page";

const CS2 = installedGame();
const GENERIC = genericGameProfile();
const CS2_WINDOWS = cs2WindowsProfile();

/** Values of the Competitive profile in `src-tauri/src/cs2bench/video.rs` (labels in `cs2bench.yml` / `cs2bench.json`). */
const COMPETITIVE_TIP_VALUES: Record<(typeof GAME_TIPS.cs2.settings)[number]["id"], { en: string; "pt-BR": string }> = {
  displayMode: { en: "Fullscreen", "pt-BR": "Tela cheia" },
  playerContrast: { en: "Enabled", "pt-BR": "Ativado" },
  vsync: { en: "Off for lowest latency", "pt-BR": "Desativado para menor latência" },
  reflex: { en: "Enabled", "pt-BR": "Ativado" },
  antiAliasing: { en: "4x MSAA", "pt-BR": "MSAA 4x" },
  shadowQuality: { en: "High", "pt-BR": "Alta" },
  dynamicShadows: { en: "All", "pt-BR": "Todas" },
  textureDetail: { en: "Low", "pt-BR": "Baixo" },
  textureFiltering: { en: "Bilinear", "pt-BR": "Bilinear" },
  shaderDetail: { en: "Low", "pt-BR": "Baixo" },
  particleDetail: { en: "Low", "pt-BR": "Baixo" },
  ambientOcclusion: { en: "Medium", "pt-BR": "Média" },
  hdr: { en: "Quality", "pt-BR": "Qualidade" },
  fsr: { en: "Disabled (Highest Quality)", "pt-BR": "Desativado (maior qualidade)" },
};

function pageData(overrides: QuerySeed = {}): QuerySeed {
  return {
    games: [CS2],
    profiles: [GENERIC, CS2_WINDOWS],
    tweaks: gameTweaks(),
    cs2bench: cs2ReadyStatus(),
    cs2benchResults: [],
    ...overrides,
  };
}

const tab = (name: "video" | "windows" | "latency" | "inGame" | "setup") =>
  screen.getByRole("tab", {
    name: name === "setup" ? `${i18n.t("games:cs2.tabs.setup")} Experimental` : i18n.t(`games:cs2.tabs.${name}`),
  });
const sync = () => screen.getByRole("combobox", { name: "Wait for Vertical Sync" });
const queryBench = () => screen.queryByRole("heading", { level: 2, name: i18n.t("cs2bench:section.title") });

function sectionOf(title: string): HTMLElement {
  const section = screen.getByRole("heading", { level: 2, name: title }).closest("section");
  if (!section) throw new Error(`No section for ${title}`);
  return section;
}

const windowsSection = () => sectionOf(i18n.t("games:cs2.windowsTitle"));
const visibleLaunchOptions = () => LAUNCH_OPTIONS.map(({ token }) => screen.getByRole("checkbox", { name: token }));

async function openTips(user: ReturnType<typeof renderWithProviders>["user"]) {
  await user.click(tab("inGame"));
  await user.click(screen.getByRole("button", { name: i18n.t("games:row.tips") }));
  return sectionOf(i18n.t("games:row.tips"));
}

/** The app with CS2 ready, after the boot prefetch. */
async function renderApp(language: "en" | "pt-BR") {
  mockTauri({ ...bootMocks(), list_profiles: [GENERIC, CS2_WINDOWS], cs2bench_status: cs2ReadyStatus() });
  prefetchAll();
  await waitFor(() => expect(queryClient.isFetching()).toBe(0));
  const rendered = renderWithProviders(<App />, { language });
  const goTo = async (page: "cs2" | "games") => {
    const sidebar = rendered.container.querySelector<HTMLElement>('[data-slot="sidebar-inner"]')!;
    await rendered.user.click(within(sidebar).getByRole("button", { name: i18n.t(`layout:nav.${page}`) }));
  };
  return { goTo, ...rendered };
}

describe.each(TEST_LANGUAGES)("Cs2Page (%s)", (language) => {
  it("opens from the sidebar on the video tab, with one tab per topic", async () => {
    const { goTo } = await renderApp(language);
    await goTo("cs2");

    expect(screen.getByRole("heading", { level: 1, name: "Counter-Strike 2" })).toBeInTheDocument();
    expect(screen.getAllByRole("tab").map((element) => element.textContent)).toEqual(
      (["video", "windows", "latency", "inGame", "setup"] as const).map((name) =>
        name === "setup" ? `${i18n.t("games:cs2.tabs.setup")} Experimental` : i18n.t(`games:cs2.tabs.${name}`),
      ),
    );
    expect(tab("inGame")).toHaveAccessibleName(language === "en" ? "Launch options" : "Opções de arranque");
    expect(within(tab("setup")).getByText("Experimental")).toHaveAttribute("data-variant", "default");
    expect(screen.getAllByText("Experimental")).toHaveLength(1);
    expect(tab("video")).toHaveAttribute("aria-selected", "true");
    expect(queryBench()).toBeInTheDocument();
  });

  it("offers the launch options on the launch options tab and copies them without calling the backend", async () => {
    // No command is mocked here, so any backend call would fail the test.
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData() });
    await user.click(tab("inGame"));
    const section = within(sectionOf(i18n.t("games:launchOptions.title")));

    await user.click(section.getByRole("button", { name: i18n.t("games:launchOptions.copyButton") }));

    await expect(navigator.clipboard.readText()).resolves.toBe("+fps_max 999");
  });

  it("keeps an unsaved video choice across tabs and screens", async () => {
    const { user, goTo } = await renderApp(language);
    await goTo("cs2");
    // The sidebar has a "Settings" entry too: look inside the visible screen.
    const page = within(screen.getByRole("heading", { level: 1 }).closest<HTMLElement>("[data-page-scroll]")!);
    await user.click(page.getByRole("button", { name: i18n.t("cs2bench:profile.settings") }));
    await user.click(sync());
    await user.click(await screen.findByRole("option", { name: "Enabled" }));

    await user.click(tab("windows"));
    expect(screen.queryByRole("combobox", { name: "Wait for Vertical Sync" })).not.toBeInTheDocument();
    await user.click(tab("inGame"));
    await goTo("games");
    await goTo("cs2");
    expect(tab("inGame")).toHaveAttribute("aria-selected", "true");
    await user.click(tab("video"));

    expect(sync()).toHaveTextContent("Enabled");
    expect(screen.getByRole("button", { name: i18n.t("cs2bench:profile.reset") })).toBeEnabled();
  });

  it("remembers page scrolling across screens and restores it after visiting Crosshair & HUD", async () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    const { user, goTo } = await renderApp(language);
    await goTo("cs2");
    const scroller = screen.getByRole("heading", { level: 1 }).closest<HTMLElement>("[data-page-scroll]")!;
    scroller.scrollTop = 120;

    await goTo("games");
    await goTo("cs2");
    expect(scroller.scrollTop).toBe(120);

    await user.click(tab("setup"));
    expect(scroller.scrollTop).toBe(0);
    await user.click(tab("video"));
    expect(scroller.scrollTop).toBe(120);
  });

  it("keeps a running benchmark and its progress across tabs and screens", async () => {
    const { user, goTo } = await renderApp(language);
    await goTo("cs2");
    act(() => useCs2BenchStore.setState({ phase: "running", progress: cs2Progress({ message: "Round one" }) }));

    await user.click(tab("windows"));
    await goTo("games");
    act(() => useCs2BenchStore.setState({ progress: cs2Progress({ message: "Round two", percent: 60 }) }));
    await goTo("cs2");
    await user.click(tab("video"));

    expect(screen.getByText("Round two")).toBeVisible();
    expect(screen.getByRole("button", { name: i18n.t("common:actions.cancel") })).toBeEnabled();
  });

  // The resume dialog used to open the Games screen: it must land on the video tab, where the progress is.
  it("takes a resumed benchmark to the video tab, even if another tab was left open", async () => {
    const tauri = mockTauri({
      cs2bench_resume: cs2BenchOutcome(),
      cs2bench_status: cs2ReadyStatus(),
      cs2bench_results: [],
      list_tweaks: gameTweaks(),
      restore_list_points: [],
      restore_list_game_backups: [],
    });
    useNavigation.setState({ page: "dashboard", cs2Tab: "windows" });
    const { user } = renderWithProviders(<Cs2ResumeDialog />, {
      language,
      queryData: { cs2bench: cs2ReadyStatus({ pending: cs2Pending() }) },
    });

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.continue") }));
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:start.resumeConfirm") }));

    expect(useNavigation.getState()).toMatchObject({ page: "cs2", cs2Tab: "video" });
    await waitFor(() => expect(tauri.callsTo("cs2bench_resume")).toHaveLength(1));
  });

  // Someone who only plays CS2 never needs the Games screen: the shared tools are on both, over the same data.
  it("has the latency and power tools of the Games screen, in sync and without asking the backend again", async () => {
    const windowed = tweak({ id: "windowed-optimizations", name: "Windowed games" });
    const tweaks = [...gameTweaks(), windowed];
    const applied = tweaks.map((tw) => ({ ...tw, applied: true }));
    const display = hardwareCheck({
      id: "display-refresh-0",
      category: "display",
      title: "Primary monitor",
      refreshActions: [{ token: "primary-display", rate: 144, restore: false }],
    });
    const tauri = mockTauri({
      ...bootMocks(),
      list_profiles: [GENERIC, CS2_WINDOWS],
      list_tweaks: tweaks,
      system_info: systemInfo({ osVersion: "24H2 (build 26100.2605)" }),
      hardware_scan: hardwareReport({ checks: [display] }),
      cs2bench_status: cs2ReadyStatus(),
      apply_tweaks: applyReport({ applied: applied.map((tw) => tw.id) }),
    });
    useSettings.setState({ autoRestorePoint: false });
    prefetchAll();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const { container, user } = renderWithProviders(<App />, { language });
    const sidebar = container.querySelector<HTMLElement>('[data-slot="sidebar-inner"]')!;
    const goTo = (page: "cs2" | "games") =>
      user.click(within(sidebar).getByRole("button", { name: i18n.t(`layout:nav.${page}`) }));
    /** Only the visible page: visited pages stay mounted, hidden. */
    const current = () => within(container.querySelector<HTMLElement>("[data-page-scroll]:not([hidden])")!);
    const title = (name: string) => current().getByRole("heading", { level: 2, name });

    await goTo("games");
    expect(title(i18n.t("games:base.title"))).toBeInTheDocument();
    expect(title(i18n.t("games:latency.title"))).toBeInTheDocument();
    expect(title(i18n.t("games:inGame.title"))).toBeInTheDocument();
    tauri.clearCalls();

    await goTo("cs2");
    await user.click(tab("latency"));
    expect(title(i18n.t("games:latency.title"))).toBeInTheDocument();
    expect(current().getByText("Primary monitor")).toBeInTheDocument();
    expect(
      current().getByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) }),
    ).toBeInTheDocument();
    expect(current().getByText(i18n.t("games:cs2.latency.reflex"))).toBeInTheDocument();
    expect(current().getByText(i18n.t("games:cs2.latency.vsync"))).toBeInTheDocument();
    expect(current().getByRole("button", { name: i18n.t("games:latency.windowed.review") })).toBeInTheDocument();
    await user.click(tab("windows"));
    const windows = within(windowsSection());
    const base = windows.getByRole("heading", { level: 3, name: i18n.t("games:base.title") });
    const profile = windows.getByRole("heading", { name: i18n.t("games:row.profile", { profile: CS2_WINDOWS.name }) });
    expect(base.closest(".divide-y")).toBe(profile.closest(".divide-y"));
    expect(tauri.calls).toEqual([]);

    // Applied from the CS2 screen: the Games screen shows the new state.
    tauri.on("list_tweaks", applied);
    await user.click(current().getByRole("button", { name: i18n.t("games:base.activate") }));
    const preview = await screen.findByRole("dialog", { name: i18n.t("games:cs2.base.profileName") });
    await user.click(within(preview).getByRole("button", { name: i18n.t("profiles:preview.apply", { count: 4 }) }));
    await within(preview).findByText(i18n.t("profiles:preview.result.title"));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(current().getByRole("button", { name: i18n.t("games:base.review") })).toBeVisible());
    await goTo("games");
    expect(current().getByRole("button", { name: i18n.t("games:base.review") })).toBeInTheDocument();
    expect(tauri.callsTo("apply_tweaks")).toHaveLength(1);
    expect(tauri.callsTo("hardware_scan")).toEqual([]);

    const ids = Array.from(document.querySelectorAll("[id]"), (element) => element.id);
    expect(ids.filter((id, index) => ids.indexOf(id) !== index)).toEqual([]);
  });

  it("says CS2 is not installed, checks again on request and keeps the other tabs", async () => {
    const tauri = mockTauri({ cs2bench_status: cs2ReadyStatus(), games_list: [CS2] });
    const { user } = renderWithProviders(<Cs2Page />, {
      language,
      queryData: pageData({ games: [], cs2bench: cs2benchStatus() }),
    });

    expect(screen.getByText(i18n.t("games:cs2.notInstalled.title"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cs2.notInstalled.description"))).toBeInTheDocument();
    expect(queryBench()).not.toBeInTheDocument();
    expect(tauri.callsTo("cs2bench_status")).toEqual([]);

    await user.click(tab("windows"));
    expect(windowsSection()).toBeInTheDocument();
    await user.click(tab("inGame"));
    expect(sectionOf(i18n.t("games:row.tips"))).toBeInTheDocument();

    await user.click(tab("video"));
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:blockers.recheck") }));
    await waitFor(() => expect(queryBench()).toBeInTheDocument());
    expect(screen.queryByText(i18n.t("games:cs2.notInstalled.title"))).not.toBeInTheDocument();
  });

  it("shows the benchmark status error with a retry", async () => {
    const tauri = mockTauri({ cs2bench_status: rejectWith("Status unavailable") });
    const { cs2bench: _cs2bench, ...data } = pageData();
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: data });

    expect(await screen.findByText("Status unavailable")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:cs2.notInstalled.title"))).not.toBeInTheDocument();

    tauri.on("cs2bench_status", cs2ReadyStatus());
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    await waitFor(() => expect(queryBench()).toBeInTheDocument());
  });

  it("offers the CS2 Windows profile and marks it once everything is on", async () => {
    const { user } = renderWithProviders(<Cs2Page />, {
      language,
      queryData: pageData({ tweaks: gameTweaks({ "game-mode": true, hags: true }) }),
    });
    await user.click(tab("windows"));

    const rowTitle = i18n.t("games:row.profile", { profile: "CS2 Competitive" });
    expect(within(windowsSection()).getByRole("heading", { level: 3, name: rowTitle })).toBeInTheDocument();
    expect(within(windowsSection()).getByText(CS2_WINDOWS.description)).toBeInTheDocument();
    expect(within(windowsSection()).getByText(i18n.t("games:row.optimized"))).toBeInTheDocument();

    await user.click(within(windowsSection()).getByRole("button", { name: i18n.t("games:row.optimize") }));
    expect(await screen.findByRole("dialog", { name: "CS2 Competitive" })).toBeInTheDocument();
  });

  it("shows the profiles error in the Windows tab and retries on request", async () => {
    const tauri = mockTauri({ list_profiles: rejectWith("Profiles unavailable") });
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData({ profiles: undefined }) });
    await user.click(tab("windows"));

    expect(await within(windowsSection()).findByText("Profiles unavailable")).toBeVisible();
    expect(screen.queryByRole("button", { name: i18n.t("games:row.optimize") })).not.toBeInTheDocument();

    tauri.on("list_profiles", [GENERIC, CS2_WINDOWS]);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await screen.findByRole("button", { name: i18n.t("games:row.optimize") })).toBeInTheDocument();
  });

  it("matches every CS2 tip value to the Competitive video profile", () => {
    renderWithProviders(<Cs2Page />, { language, queryData: pageData() });

    expect(COMPETITIVE_TIP_VALUES.displayMode[language]).toBe(i18n.t("cs2bench:screen.mode.fullscreen"));
    // One object per side: a mismatch shows the tip id and both values in the diff.
    const shown: Record<string, string> = {};
    const expected: Record<string, string> = {};
    for (const s of GAME_TIPS.cs2.settings) {
      shown[s.id] = i18n.t(`games:tips.cs2.settings.${s.id}.value`);
      expected[s.id] = COMPETITIVE_TIP_VALUES[s.id][language];
    }
    expect(shown).toEqual(expected);
  });

  it("collapses only the game tips and keeps every launch option visible", async () => {
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData() });
    await user.click(tab("inGame"));

    const insideSection = sectionOf(i18n.t("games:row.tips"));
    const toggle = within(insideSection).getByRole("button", { name: i18n.t("games:row.tips") });
    const intro = i18n.t("games:row.tipsIntro", { path: i18n.t("games:tips.cs2.settingsPath") });
    const options = visibleLaunchOptions();
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(within(insideSection).queryByText(intro)).not.toBeInTheDocument();
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(within(insideSection).getByText(intro)).toBeVisible();
    // One title only, and it does not repeat the tab's name.
    expect(screen.getAllByText(i18n.t("games:row.tips"))).toHaveLength(1);
    expect(screen.getByRole("heading", { name: i18n.t("games:cs2.tabs.inGame") })).toHaveClass("sr-only");

    for (const s of GAME_TIPS.cs2.settings) {
      const name = i18n.t(`games:tips.cs2.settings.${s.id}.name`);
      expect(within(insideSection).getByText(name)).toBeInTheDocument();
      const why = hasTipWhy(s) ? i18n.t(`games:tips.cs2.settings.${s.id}.why`) : null;
      expect(why === null || within(insideSection).queryByText(why) !== null).toBe(true);
      // The English in-game name shows next to the translated one only when they differ.
      expect(within(insideSection).getAllByText(s.original)).toHaveLength(1);
    }
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(within(insideSection).queryByText(intro)).not.toBeInTheDocument();
    expect(visibleLaunchOptions()).toEqual(options);
    for (const option of options) expect(option).toBeVisible();
  });

  it("shows the gain badge (hardware labels) only on the tips that have one", async () => {
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData() });
    const insideSection = await openTips(user);

    const withImpact = GAME_TIPS.cs2.settings.filter((s) => s.impact);
    expect(withImpact.length).toBeGreaterThan(0);
    for (const s of withImpact) {
      const label = i18n.t(IMPACT_KEY[s.impact!], { ns: "hardware" });
      expect(within(insideSection).getAllByText(label)).toHaveLength(
        withImpact.filter((x) => x.impact === s.impact).length,
      );
    }
  });

  it("copies a console command and confirms it", async () => {
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData() });
    const insideSection = await openTips(user);

    const commands = GAME_TIPS.cs2.commands ?? [];
    expect(within(insideSection).getByText(i18n.t("games:tips.cs2.consoleHint"))).toBeInTheDocument();
    for (const c of commands) {
      expect(within(insideSection).getByText(i18n.t(`games:tips.cs2.commands.${c.id}`))).toBeInTheDocument();
    }

    const copyButtons = within(insideSection).getAllByRole("button", { name: i18n.t("games:row.copy") });
    expect(copyButtons).toHaveLength(commands.length);
    await user.click(copyButtons[0]);

    await expect(navigator.clipboard.readText()).resolves.toBe(commands[0].command);
    expect(await screen.findByText(i18n.t("games:row.copied", { text: commands[0].command }))).toBeInTheDocument();
  });

  it("tells how to copy by hand when the clipboard fails", async () => {
    const { user } = renderWithProviders(<Cs2Page />, { language, queryData: pageData() });
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error("denied"));
    const insideSection = await openTips(user);

    await user.click(within(insideSection).getAllByRole("button", { name: i18n.t("games:row.copy") })[0]);
    expect(await screen.findByText(i18n.t("games:row.copyFailed"))).toBeInTheDocument();
  });
});
