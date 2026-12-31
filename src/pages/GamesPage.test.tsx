import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import type { InstalledGame } from "@/lib/types";
import { useNavigation } from "@/stores/navigation";
import {
  cs2benchStatus,
  cs2WindowsProfile,
  gameTweaks,
  genericGameProfile,
  hardwareReport,
  installedGame,
  profile,
  tweak,
} from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES, type QuerySeed } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import GamesPage from "./GamesPage";

const GENERIC = genericGameProfile();
const CS2_WINDOWS = cs2WindowsProfile();
const VALORANT_WINDOWS = profile({
  id: "valorant",
  name: "Valorant",
  description: "Competitive settings compatible with Riot Vanguard.",
  category: "game",
  enable: ["game-mode", "network-optimization"],
  actions: [],
});
const BATTLE_ROYALE = profile({
  id: "battle-royale",
  name: "Battle Royale",
  description: "More FPS on large maps.",
  category: "game",
  enable: ["hags", "network-optimization"],
  actions: [],
});

const CS2 = installedGame();
const VALORANT = installedGame({ id: "valorant", name: "VALORANT", launcher: "riot", profileId: "valorant" });
const APEX = installedGame({ id: "apex", name: "Apex Legends", launcher: "steam", profileId: "battle-royale" });
/** A detected game whose recommended profile does not exist: it falls back to the generic one. */
const LOL = installedGame({ id: "lol", name: "League of Legends", launcher: "riot", profileId: "lol-pro" });

/** What the boot prefetch leaves in the cache (CS2 benchmark off by default: enabled per test when needed). */
function bootData(overrides: QuerySeed = {}): QuerySeed {
  return {
    games: [CS2, VALORANT, APEX, LOL],
    profiles: [GENERIC, CS2_WINDOWS, VALORANT_WINDOWS, BATTLE_ROYALE],
    tweaks: gameTweaks(),
    hardware: hardwareReport({ checks: [] }),
    cs2bench: cs2benchStatus(),
    cs2benchResults: [],
    ...overrides,
  };
}

const allGamesTab = () => screen.getByRole("tab", { name: i18n.t("games:tabs.all") });
const valorantTab = () => screen.getByRole("tab", { name: "VALORANT" });

function gameRow(name: string): HTMLElement {
  const row = screen.getByRole("heading", { level: 3, name }).closest<HTMLElement>('[data-slot="game-row"]');
  if (!row) throw new Error(`No row for ${name}`);
  return row;
}

function sectionOf(title: string): HTMLElement {
  const section = screen.getByRole("heading", { level: 2, name: title }).closest("section");
  if (!section) throw new Error(`No section for ${title}`);
  return section;
}

describe.each(TEST_LANGUAGES)("GamesPage (%s)", (language) => {
  it("shows the games list as the first section", () => {
    renderWithProviders(<GamesPage />, { language, queryData: bootData() });
    const [first] = screen.getAllByRole("heading", { level: 2 });
    expect(first).toHaveTextContent(i18n.t("games:list.title"));
  });

  it("has no Counter-Strike 2 tab, and no tab bar when only All games would be left", () => {
    renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [CS2, APEX] }) });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("games:title") })).toBeInTheDocument();
    expect(screen.queryByRole("tablist")).not.toBeInTheDocument();
    expect(screen.queryByRole("tab")).not.toBeInTheDocument();
    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual([
      i18n.t("games:list.title"),
      i18n.t("games:base.title"),
      i18n.t("games:latency.title"),
      i18n.t("games:inGame.title"),
    ]);
  });

  it("opens the Counter-Strike 2 screen from its row in the list", async () => {
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData() });

    await user.click(within(gameRow(CS2.name)).getByRole("button", { name: i18n.t("common:actions.open") }));
    expect(useNavigation.getState().page).toBe("cs2");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("shows the VALORANT tab only when detected, with its profile and in-game latency advice", async () => {
    const { unmount } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [CS2] }) });
    expect(screen.queryByRole("tab", { name: "VALORANT" })).not.toBeInTheDocument();
    unmount();

    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [CS2, VALORANT] }) });
    expect(screen.getAllByRole("tab")).toHaveLength(2);

    await user.click(valorantTab());
    expect(valorantTab()).toHaveAttribute("aria-selected", "true");

    const panel = screen.getByRole("tabpanel");
    expect(
      within(panel)
        .getAllByRole("heading", { level: 2 })
        .map((h) => h.textContent),
    ).toEqual([i18n.t("games:valorant.windowsTitle"), i18n.t("games:inGame.title")]);

    const windowsSection = sectionOf(i18n.t("games:valorant.windowsTitle"));
    const rowTitle = i18n.t("games:row.profile", { profile: "Valorant" });
    expect(within(windowsSection).getByRole("heading", { level: 3, name: rowTitle })).toBeInTheDocument();
    expect(within(windowsSection).getByText(VALORANT_WINDOWS.description)).toBeInTheDocument();

    const inGameSection = sectionOf(i18n.t("games:inGame.title"));
    expect(within(inGameSection).getByText(i18n.t("games:latency.reflex.description"))).toBeInTheDocument();
    expect(within(inGameSection).getByText(i18n.t("games:latency.vsync.description"))).toBeInTheDocument();

    await user.click(within(windowsSection).getByRole("button", { name: i18n.t("games:row.optimize") }));
    expect(await screen.findByRole("dialog", { name: "Valorant" })).toBeInTheDocument();
  });

  it("lists every game but VALORANT, which has its own tab, in All games", () => {
    renderWithProviders(<GamesPage />, { language, queryData: bootData() });
    expect(allGamesTab()).toHaveAttribute("aria-selected", "true");

    const listSection = sectionOf(i18n.t("games:list.title"));
    expect(within(listSection).queryByText(i18n.t("games:list.none"))).not.toBeInTheDocument();
    expect(
      within(listSection)
        .getAllByRole("heading", { level: 3 })
        .map((h) => h.textContent),
    ).toEqual(["Counter-Strike 2", "Apex Legends", "League of Legends", i18n.t("games:list.anyGame")]);

    expect(
      within(gameRow("Apex Legends")).getByText(
        i18n.t("games:list.subtitle", { launcher: "Steam", profile: "Battle Royale" }),
      ),
    ).toBeInTheDocument();
    // Unknown profile: falls back to the generic one.
    expect(
      within(gameRow("League of Legends")).getByText(
        i18n.t("games:list.subtitle", { launcher: "Riot", profile: "Performance" }),
      ),
    ).toBeInTheDocument();
    expect(
      within(gameRow(i18n.t("games:list.anyGame"))).getByText(i18n.t("games:row.profile", { profile: "Performance" })),
    ).toBeInTheDocument();
  });

  it("keeps the chosen tab after a refetch and falls back to All games if VALORANT disappears", async () => {
    const tauri = mockTauri({ games_list: [CS2, VALORANT] });
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [CS2, VALORANT] }) });

    expect(allGamesTab()).toHaveAttribute("aria-selected", "true");
    await user.click(valorantTab());

    await act(() => queryClient.invalidateQueries({ queryKey: queries.games.queryKey }));
    await waitFor(() => expect(tauri.callsTo("games_list")).toHaveLength(1));
    expect(valorantTab()).toHaveAttribute("aria-selected", "true");

    tauri.on("games_list", [CS2]);
    await act(() => queryClient.invalidateQueries({ queryKey: queries.games.queryKey }));
    await waitFor(() => expect(screen.queryByRole("tab")).not.toBeInTheDocument());
    expect(screen.getByRole("heading", { level: 2, name: i18n.t("games:list.title") })).toBeInTheDocument();

    // Reinstalled: the tab comes back without being chosen.
    tauri.on("games_list", [CS2, VALORANT]);
    await act(() => queryClient.invalidateQueries({ queryKey: queries.games.queryKey }));
    await waitFor(() => expect(valorantTab()).toBeInTheDocument());
    expect(allGamesTab()).toHaveAttribute("aria-selected", "true");
  });

  it("lists the power and priority tweaks with their state", () => {
    renderWithProviders(<GamesPage />, {
      language,
      queryData: bootData({ games: [], tweaks: gameTweaks({ "ultimate-power": true }) }),
    });

    expect(screen.getByText("Ultimate Performance")).toBeInTheDocument();
    expect(screen.getByText("Foreground priority")).toBeInTheDocument();
    expect(screen.getAllByText(i18n.t("common:status.enabled"))).toHaveLength(1);
    expect(screen.getAllByText(i18n.t("common:status.disabled"))).toHaveLength(3);
    // The tweak of the CS2 profile is not a base tweak.
    expect(screen.queryByText("Hardware-accelerated GPU scheduling")).not.toBeInTheDocument();
  });

  it("offers to enable power and priority, and to review it once everything is on", () => {
    const { unmount } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [] }) });
    expect(screen.getByRole("button", { name: i18n.t("games:base.activate") })).toBeInTheDocument();
    unmount();

    const allOn = { "ultimate-power": true, "game-priority": true, "win32-priority": true, "game-mode": true };
    renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [], tweaks: gameTweaks(allOn) }) });
    expect(screen.getByRole("button", { name: i18n.t("games:base.review") })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("games:base.activate") })).not.toBeInTheDocument();
  });

  it("counts a tweak that is unavailable on this PC (locked) as done", () => {
    const tweaks = gameTweaks({ "ultimate-power": true, "game-priority": true, "win32-priority": true }).map((t) =>
      t.id === "game-mode" ? { ...t, locked: "Not available on this Windows" } : t,
    );
    renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [], tweaks }) });
    expect(screen.getByRole("button", { name: i18n.t("games:base.review") })).toBeInTheDocument();
  });

  it("hides power and priority when none of its tweaks exist", () => {
    renderWithProviders(<GamesPage />, {
      language,
      queryData: bootData({ games: [], tweaks: [tweak({ id: "other" })] }),
    });
    expect(screen.queryByRole("heading", { name: i18n.t("games:base.title") })).not.toBeInTheDocument();
  });

  it("waits for detection before reporting that there are no installed games", async () => {
    const finish = deferred<InstalledGame[]>();
    const tauri = mockTauri({ games_list: () => finish.promise });
    renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: undefined }) });

    expect(screen.getByRole("heading", { name: i18n.t("games:list.title") })).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:list.none"))).not.toBeInTheDocument();

    finish.resolve([]);
    expect(await screen.findByText(i18n.t("games:list.none"))).toBeInTheDocument();
    expect(tauri.callsTo("games_list")).toHaveLength(1);
  });

  it("keeps the generic profile available if detection fails and retries on request", async () => {
    const tauri = mockTauri({ games_list: rejectWith("Game library unavailable") });
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: undefined }) });

    expect(await screen.findByText("Game library unavailable")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:list.none"))).not.toBeInTheDocument();
    expect(gameRow(i18n.t("games:list.anyGame"))).toBeInTheDocument();

    tauri.on("games_list", [APEX]);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await screen.findByRole("heading", { level: 3, name: "Apex Legends" })).toBeInTheDocument();
    expect(gameRow("Apex Legends")).toBeInTheDocument();
  });

  // Regression: with the profiles failing to load, the profile sections must show ErrorState with retry in every tab.
  it("shows the profiles error in VALORANT and All games, and retries on request", async () => {
    const tauri = mockTauri({ list_profiles: rejectWith("Profiles unavailable") });
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ profiles: undefined }) });

    expect(await within(sectionOf(i18n.t("games:list.title"))).findByText("Profiles unavailable")).toBeVisible();
    // The CS2 row only opens its screen: it does not need the profiles.
    expect(gameRow(CS2.name)).toBeInTheDocument();

    await user.click(valorantTab());
    expect(within(sectionOf(i18n.t("games:valorant.windowsTitle"))).getByText("Profiles unavailable")).toBeVisible();

    tauri.on("list_profiles", [GENERIC, CS2_WINDOWS, VALORANT_WINDOWS, BATTLE_ROYALE]);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    await user.click(allGamesTab());
    expect(await screen.findByRole("heading", { level: 3, name: APEX.name })).toBeInTheDocument();
  });

  it("marks a game as optimized when its whole profile is on", async () => {
    const { user } = renderWithProviders(<GamesPage />, {
      language,
      queryData: bootData({ tweaks: gameTweaks({ "game-mode": true, hags: true }) }),
    });

    expect(within(gameRow(CS2.name)).getByText(i18n.t("games:row.optimized"))).toBeInTheDocument();
    expect(within(gameRow("Apex Legends")).queryByText(i18n.t("games:row.optimized"))).not.toBeInTheDocument();

    await user.click(valorantTab());
    const valorantRow = gameRow(i18n.t("games:row.profile", { profile: "Valorant" }));
    expect(within(valorantRow).queryByText(i18n.t("games:row.optimized"))).not.toBeInTheDocument();
  });

  it("says no game was found when none is listed and still offers the generic profile", () => {
    renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [VALORANT] }) });

    const listSection = sectionOf(i18n.t("games:list.title"));
    expect(within(listSection).getByText(i18n.t("games:list.none"))).toBeInTheDocument();
    expect(
      within(listSection)
        .getAllByRole("heading", { level: 3 })
        .map((h) => h.textContent),
    ).toEqual([i18n.t("games:list.anyGame")]);
  });

  it("offers no profile action while the profiles are unavailable", async () => {
    const tauri = mockTauri({ list_profiles: rejectWith("boom") });
    const { profiles: _profiles, ...data } = bootData();
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: data });

    await waitFor(() => expect(tauri.callsTo("list_profiles")).toHaveLength(1));
    expect(screen.queryByRole("button", { name: i18n.t("games:row.optimize") })).not.toBeInTheDocument();
    // The base section does not depend on the profiles.
    expect(screen.getByRole("heading", { level: 2, name: i18n.t("games:base.title") })).toBeInTheDocument();

    await user.click(valorantTab());
    expect(screen.queryByRole("button", { name: i18n.t("games:row.optimize") })).not.toBeInTheDocument();
  });

  it("opens the recommended profile of a game", async () => {
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData() });

    await user.click(within(gameRow("Apex Legends")).getByRole("button", { name: i18n.t("games:row.optimize") }));
    expect(await screen.findByRole("dialog", { name: "Battle Royale" })).toBeInTheDocument();
  });

  it("opens the generic profile for any other game", async () => {
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [] }) });

    const row = gameRow(i18n.t("games:list.anyGame"));
    await user.click(within(row).getByRole("button", { name: i18n.t("games:row.optimize") }));
    expect(await screen.findByRole("dialog", { name: "Performance" })).toBeInTheDocument();
  });

  it("opens the power and priority profile with its translated name", async () => {
    const { user } = renderWithProviders(<GamesPage />, { language, queryData: bootData({ games: [] }) });

    await user.click(screen.getByRole("button", { name: i18n.t("games:base.activate") }));
    const sheet = await screen.findByRole("dialog", { name: i18n.t("games:base.profileName") });
    expect(sheet.querySelector("[data-slot='sheet-description']")).toBeNull();
    // The four base tweaks are listed to be enabled.
    expect(within(sheet).getByText("Ultimate Performance")).toBeInTheDocument();
    expect(within(sheet).getByText("Game Mode")).toBeInTheDocument();
  });
});
