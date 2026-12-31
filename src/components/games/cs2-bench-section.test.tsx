import { act, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cs2ProfilePhoto } from "@/lib/cs2-profile-photos";
import { formatUnixDateTime } from "@/lib/format";
import i18n from "@/lib/i18n";
import { setLanguage } from "@/lib/language";
import { queries, queryClient, REPAIR_RUN_MUTATION_KEY } from "@/lib/queries";
import {
  CS2BENCH_PROGRESS_EVENT,
  type Cs2BenchOutcome,
  type Cs2BenchStatus,
  type Cs2BlockerId,
  type Cs2BenchResult,
  type Cs2VideoRequest,
  type TweakInfo,
  type TweakProfile,
} from "@/lib/types";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { operationPercent, useOperationProgress } from "@/stores/operation-progress";
import { useSettings } from "@/stores/settings";
import {
  actionTweak,
  cs2AwaitingRestartOutcome,
  cs2Blocker,
  cs2BenchOutcome,
  cs2BenchResult,
  cs2BenchStop,
  cs2benchStatus,
  cs2FpsProblem,
  cs2Pending,
  cs2Profile,
  cs2Progress,
  cs2Convars,
  cs2ReadyStatus,
  cs2Screen,
  cs2VideoSetting,
  profile,
  tweak,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { plain } from "@/test/text";
import { Cs2BenchSection } from "./cs2-bench-section";

vi.mock("@/lib/cs2-profile-photos", () => import("@/test/cs2-profile-photos"));

/** Windows profile applied with the CS2 profile: two toggles (one needs a restart) and one tool. */
const CS2_WINDOWS = profile({
  id: "cs2-competitive",
  name: "CS2 Competitive",
  category: "game",
  enable: ["game_mode", "hags"],
  actions: ["flush_dns"],
});
const TWEAKS = [
  tweak({ id: "game_mode" }),
  tweak({ id: "hags", name: "HAGS", requiresRestart: true }),
  actionTweak({ id: "flush_dns" }),
];

interface SectionOptions {
  language?: "en" | "pt-BR";
  results?: Cs2BenchResult[];
  tweaks?: TweakInfo[];
  profiles?: TweakProfile[];
}

/** The section with the boot data, and the backend answering the refetches with the same data. */
function renderSection(
  status: Cs2BenchStatus,
  { language = "en", results = [], tweaks = TWEAKS, profiles = [CS2_WINDOWS] }: SectionOptions = {},
) {
  const tauri = mockTauri({
    cs2bench_status: status,
    cs2bench_results: results,
    list_tweaks: tweaks,
    list_profiles: profiles,
  });
  const rendered = renderWithProviders(<Cs2BenchSection />, {
    language,
    queryData: { cs2bench: status, cs2benchResults: results, tweaks, profiles },
  });
  return { tauri, ...rendered };
}

const LOCAL_ONLY = {
  en: /only opens CS2 on a local benchmark map: it doesn't join any match or server\. Keep FACEIT and Gamers Club closed/,
  "pt-BR":
    /só abre o CS2 num mapa local de benchmark: não entra em partida nem em servidor\. Deixe a FACEIT e a Gamers Club fechadas/,
};

/** Text of a `<Trans>` key (its `<name>` tags become elements on screen). */
/** The element whose whole text is `text` (texts split by `<Trans>` into several nodes). */
function getByFullText(text: string): HTMLElement {
  return screen.getByText(
    (_, el) => el !== null && el.textContent === text && Array.from(el.children).every((c) => c.textContent !== text),
  );
}

const startButton = () => screen.getByRole("button", { name: i18n.t("cs2bench:profile.start") });
const applyButton = () => screen.getByRole("button", { name: i18n.t("common:actions.apply") });
const settingsButton = () => screen.getByRole("button", { name: i18n.t("cs2bench:profile.settings") });
const syncSelect = () => screen.getByRole("combobox", { name: "Wait for Vertical Sync" });
const resetPresetButton = () => screen.getByRole("button", { name: i18n.t("cs2bench:profile.reset") });
const changeSummary = (count: number) =>
  screen.getByText(i18n.t("cs2bench:profile.changeCount", { count, total: String(count) }));

const field = (name: string) => screen.getByRole("combobox", { name });
const keep = () => i18n.t("cs2bench:profile.keepCurrent");

const pickOption = async (user: ReturnType<typeof renderSection>["user"], name: string, option: string) => {
  await user.click(field(name));
  await user.click(await screen.findByRole("option", { name: option }));
};

/** `cs2bench_run` held open until the test calls `finish` / `fail`. */
function holdRun(tauri: ReturnType<typeof mockTauri>) {
  const held: { finish: (outcome: Cs2BenchOutcome) => void; fail: (error: unknown) => void } = {
    finish: () => {},
    fail: () => {},
  };
  tauri.on(
    "cs2bench_run",
    () =>
      new Promise<Cs2BenchOutcome>((resolve, reject) => {
        held.finish = resolve;
        held.fail = reject;
      }),
  );
  return held;
}

const sentRequest = (tauri: ReturnType<typeof mockTauri>) =>
  tauri.callsTo("cs2bench_apply_video")[0].request as Cs2VideoRequest;

describe.each(TEST_LANGUAGES)("Cs2BenchSection (%s)", (language) => {
  beforeEach(() => {
    vi.mocked(cs2ProfilePhoto).mockReturnValue(undefined);
  });

  it("is hidden when CS2 is not installed", () => {
    renderSection(cs2benchStatus({ installed: false, profiles: [cs2Profile()] }), { language });
    expect(screen.queryByRole("heading", { name: i18n.t("cs2bench:section.title") })).not.toBeInTheDocument();
  });

  it("counts only settings that will change and updates as the user chooses a profile or keeps values", async () => {
    const preset = cs2Profile({
      settings: cs2Profile().settings.map((setting) =>
        setting.key === "setting.mat_vsync" ? { ...setting, currentValueLabel: "Enabled" } : setting,
      ),
    });
    const matching = cs2Profile({
      ...preset,
      id: "balanced",
      name: "Balanced",
      settings: preset.settings.map((setting) => ({ ...setting, currentValueLabel: setting.valueLabel })),
    });
    const { user, tauri } = renderSection(cs2ReadyStatus({ gpuVendor: "amd", profiles: [preset, matching] }), {
      language,
    });
    expect(changeSummary(3)).toBeVisible();
    await user.click(settingsButton());
    await pickOption(user, "Wait for Vertical Sync", keep());
    expect(changeSummary(2)).toBeVisible();
    await pickOption(user, "Max FPS In Menus", "240 FPS");
    expect(changeSummary(3)).toBeVisible();
    await user.click(screen.getByRole("button", { name: /Balanced/ }));
    expect(changeSummary(0)).toBeVisible();
    expect(tauri.callsTo("cs2bench_apply_video")).toEqual([]);
  });

  it("renders the profile cards and one settings accordion apart from the Apply footer", async () => {
    const visibility = cs2Profile({
      id: "visibility",
      name: "Visibility",
      description: "Prioritizes visible shadows.",
      provisional: true,
      settings: [cs2VideoSetting({ key: "setting.videocfg_dynamic_shadows", label: "Dynamic Shadows" })],
    });
    const status = cs2ReadyStatus({
      rounds: 3,
      profiles: [cs2Profile(), visibility],
    });
    const { user } = renderSection(status, { language });

    expect(screen.getByRole("heading", { level: 2, name: i18n.t("cs2bench:section.title") })).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:section.description", { count: 3 }))).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:section.info") }));
    expect(await screen.findByText(i18n.t("cs2bench:section.description", { count: 3 }))).toBeInTheDocument();
    await user.keyboard("{Escape}");
    const profiles = screen.getByRole("group", { name: i18n.t("cs2bench:profile.choose") });
    const competitive = within(profiles).getByRole("button", { name: "Competitive", pressed: true });
    const visibilityCard = within(profiles).getByRole("button", { name: "Visibility", pressed: false });
    expect(within(visibilityCard).getByText(i18n.t("cs2bench:profile.provisional"))).toBeInTheDocument();
    expect(within(competitive).queryByText(i18n.t("cs2bench:profile.provisional"))).not.toBeInTheDocument();
    expect(visibilityCard).toHaveAccessibleDescription(expect.stringContaining(visibility.description));
    expect(startButton()).toBeEnabled();
    expect(applyButton()).toBeEnabled();
    expect(profiles).not.toContainElement(applyButton());
    expect(profiles).not.toContainElement(settingsButton());
    expect(settingsButton()).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("region", { name: i18n.t("cs2bench:profile.settings") })).not.toBeInTheDocument();
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();

    await user.click(settingsButton());
    expect(settingsButton()).toHaveAttribute("aria-expanded", "true");
    expect(screen.queryByText(i18n.t("cs2bench:profile.savedTo"))).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:section.info") }));
    expect(await screen.findByText(i18n.t("cs2bench:profile.savedTo"))).toBeInTheDocument();
    await user.keyboard("{Escape}");
    const settingsRegion = screen.getByRole("region", { name: i18n.t("cs2bench:profile.settings") });
    expect(within(settingsRegion).getByRole("combobox", { name: "Wait for Vertical Sync" })).toHaveTextContent(
      "Disabled",
    );
    expect(within(settingsRegion).getByRole("combobox", { name: "NVIDIA Reflex Low Latency" })).toBeDisabled();
    expect(screen.getByText(i18n.t("cs2bench:profile.nvidiaOnly"))).toBeInTheDocument();

    await user.click(visibilityCard);
    expect(visibilityCard).toHaveAttribute("aria-pressed", "true");
    expect(within(settingsRegion).getByRole("combobox", { name: "Dynamic Shadows" })).toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: "Wait for Vertical Sync" })).not.toBeInTheDocument();
    await user.click(settingsButton());
    expect(settingsButton()).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("scrolls only the settings list while keeping the profile cards, trigger, reset row and Apply fixed", async () => {
    const { user } = renderSection(cs2ReadyStatus(), { language });
    await user.click(settingsButton());

    const section = screen
      .getByRole("heading", { level: 2, name: i18n.t("cs2bench:section.title") })
      .closest("section");
    expect(section).not.toBeNull();
    const card = screen.getByRole("button", { name: "Competitive" });
    for (let node = card.parentElement; node && node !== section; node = node.parentElement) {
      expect(node).not.toHaveClass("overflow-y-auto");
    }

    const settingsRegion = screen.getByRole("region", { name: i18n.t("cs2bench:profile.settings") });
    expect(settingsRegion).toHaveClass("max-h-[min(20rem,40dvh)]", "overflow-y-auto");
    expect(settingsRegion).not.toHaveClass("overscroll-contain");
    expect(settingsRegion).toContainElement(field(i18n.t("cs2bench:screen.displayMode")));
    expect(settingsRegion).toContainElement(syncSelect());
    expect(settingsRegion).toContainElement(field("Max FPS In Game"));

    expect(settingsRegion).not.toContainElement(settingsButton());
    expect(settingsRegion).not.toContainElement(applyButton());
    expect(settingsRegion).not.toContainElement(startButton());
    expect(settingsRegion).not.toContainElement(resetPresetButton());
    expect(settingsRegion).not.toContainElement(screen.getByRole("button", { name: i18n.t("cs2bench:section.info") }));
  });

  it.each([true, false])("applies Skins with its current monitor choices (photo: %s)", async (hasPhoto) => {
    const photos = await vi.importActual<typeof import("@/lib/cs2-profile-photos")>("@/lib/cs2-profile-photos");
    vi.mocked(cs2ProfilePhoto).mockImplementation((id) =>
      id !== "skins" || hasPhoto ? photos.cs2ProfilePhoto(id) : undefined,
    );
    const size = { width: 2560, height: 1440 };
    const monitor = { ...size, aspect: 1, rates: [{ value: "60/1", hz: 60 }] };
    const skins = cs2Profile({
      id: "skins",
      name: "Skins",
      windowsProfileId: "balanced",
      screen: { displayMode: "fullscreenWindowed", resolution: size },
    });
    const { tauri, user } = renderSection(
      cs2ReadyStatus({
        screen: cs2Screen({ resolutions: [monitor, ...cs2Screen().resolutions] }),
        profiles: [
          cs2Profile({ id: "balanced", name: "Balanced" }),
          cs2Profile({ id: "performance", name: "Performance" }),
          cs2Profile(),
          skins,
        ],
      }),
      { language },
    );
    tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });

    const group = screen.getByRole("group", { name: i18n.t("cs2bench:profile.choose") });
    const card = within(group).getByRole("button", { name: "Skins", pressed: false });
    const cards = within(group).getAllByRole("button");
    expect(cards).toHaveLength(4);
    expect(cards[cards.length - 1]).toBe(card);
    expect(within(card).queryByRole("img")?.getAttribute("src") ?? null).toBe(
      hasPhoto ? photos.cs2ProfilePhoto("skins") : null,
    );
    expect(card.querySelector('[aria-hidden="true"] > svg') !== null).toBe(!hasPhoto);

    await user.click(card);
    expect(card).toHaveAttribute("aria-pressed", "true");
    await user.click(settingsButton());
    expect(screen.getByText(i18n.t("cs2bench:profile.skinsDetails"))).toBeInTheDocument();
    expect(field(i18n.t("cs2bench:screen.resolution"))).toHaveTextContent("2560x1440");
    await user.click(applyButton());
    await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
    expect(sentRequest(tauri)).toMatchObject({
      profileId: "skins",
      screen: { displayMode: "fullscreenWindowed", resolution: size },
    });
  });

  it("shows each profile photo with alt text, displays one caption, and selects by clicking the photo", async () => {
    const photos: Record<string, string> = {
      balanced: "/assets/balanced.webp",
      performance: "/assets/performance.webp",
      competitive: "/assets/competitive.webp",
    };
    vi.mocked(cs2ProfilePhoto).mockImplementation((id) => photos[id]);

    const { user } = renderSection(
      cs2ReadyStatus({
        profiles: [
          cs2Profile({ id: "balanced", name: "Balanced" }),
          cs2Profile({ id: "performance", name: "Performance" }),
          cs2Profile({ id: "competitive", name: "Competitive" }),
        ],
      }),
      { language },
    );

    const balancedImg = screen.getByRole("img", {
      name: i18n.t("cs2bench:profile.photoAlt", { profile: "Balanced" }),
    });
    const performanceImg = screen.getByRole("img", {
      name: i18n.t("cs2bench:profile.photoAlt", { profile: "Performance" }),
    });
    const competitiveImg = screen.getByRole("img", {
      name: i18n.t("cs2bench:profile.photoAlt", { profile: "Competitive" }),
    });

    expect(balancedImg).toHaveAttribute("src", "/assets/balanced.webp");
    expect(performanceImg).toHaveAttribute("src", "/assets/performance.webp");
    expect(competitiveImg).toHaveAttribute("src", "/assets/competitive.webp");
    expect(screen.getAllByText(i18n.t("cs2bench:profile.photoCaption"))).toHaveLength(1);

    const balancedCard = screen.getByRole("button", { name: "Balanced" });
    const competitiveCard = screen.getByRole("button", { name: "Competitive" });
    expect(competitiveCard).toHaveAttribute("aria-pressed", "true");
    expect(balancedCard).toHaveAttribute("aria-pressed", "false");

    await user.click(balancedImg);
    expect(balancedCard).toHaveAttribute("aria-pressed", "true");
    expect(competitiveCard).toHaveAttribute("aria-pressed", "false");
  });

  it("applies the selected profile with edits and keep-current values without the benchmark map", async () => {
    const status = cs2ReadyStatus({
      profiles: [cs2Profile(), cs2Profile({ id: "balanced", name: "Balanced" })],
      gpuVendor: "nvidia",
      blockers: [cs2Blocker({ id: "mapMissing", message: "Subscribe to the map." })],
    });
    const { tauri, user } = renderSection(status, { language });
    tauri.on("cs2bench_apply_video", { ok: true, message: "CS2 video settings applied." });
    await user.click(screen.getByRole("button", { name: "Balanced" }));
    await user.click(settingsButton());
    await user.click(screen.getByRole("combobox", { name: "Wait for Vertical Sync" }));
    await user.click(await screen.findByRole("option", { name: "Enabled" }));
    await user.click(screen.getByRole("combobox", { name: "NVIDIA Reflex Low Latency" }));
    await user.click(await screen.findByRole("option", { name: i18n.t("cs2bench:profile.keepCurrent") }));

    expect(startButton()).toBeDisabled();
    await user.click(applyButton());
    expect(await screen.findByText("CS2 video settings applied.")).toBeInTheDocument();
    expect(tauri.callsTo("cs2bench_apply_video")).toEqual([
      {
        request: {
          profileId: "balanced",
          videoTarget: status.videoTarget,
          videoOverrides: [
            { key: "setting.mat_vsync", value: "1" },
            { key: "setting.r_low_latency", value: null },
          ],
        },
      },
    ]);
    expect(tauri.callsTo("cs2bench_run")).toEqual([]);
    await waitFor(() => expect(tauri.callsTo("cs2bench_status")).toHaveLength(1));
  });

  it("keeps drafts separate and resets only the selected profile", async () => {
    const { user } = renderSection(
      cs2ReadyStatus({ profiles: [cs2Profile(), cs2Profile({ id: "balanced", name: "Balanced" })] }),
      { language },
    );
    await user.click(settingsButton());
    await user.click(syncSelect());
    await user.click(await screen.findByRole("option", { name: "Enabled" }));
    expect(syncSelect()).toHaveTextContent("Enabled");
    expect(resetPresetButton()).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "Balanced" }));
    expect(syncSelect()).toHaveTextContent("Disabled");
    expect(resetPresetButton()).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Competitive" }));
    expect(syncSelect()).toHaveTextContent("Enabled");
    await user.click(resetPresetButton());
    expect(syncSelect()).toHaveTextContent("Disabled");
    expect(resetPresetButton()).toBeDisabled();
  });

  it("switches between CMAA2 and MSAA without enabling both in the draft", async () => {
    const { tauri, user } = renderSection(
      cs2ReadyStatus({
        profiles: [
          cs2Profile({
            settings: [
              cs2VideoSetting({
                key: "setting.msaa_samples",
                label: "MSAA",
                value: "0",
                valueLabel: "None",
                options: [
                  { value: "0", label: "None" },
                  { value: "4", label: "4x MSAA" },
                ],
              }),
              cs2VideoSetting({ key: "setting.r_csgo_cmaa_enable", label: "CMAA2" }),
            ],
          }),
        ],
      }),
      { language },
    );
    await user.click(settingsButton());
    tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
    const sentOverrides = () =>
      tauri
        .callsTo("cs2bench_apply_video")
        .map((args) => (args as { request: Cs2VideoRequest }).request.videoOverrides);
    // The game shows MSAA and CMAA2 as one option, so the two file keys share a single field.
    const antiAliasing = screen.getByRole("combobox", { name: i18n.t("cs2bench:profile.antiAliasing") });
    expect(screen.queryByRole("combobox", { name: "CMAA2" })).not.toBeInTheDocument();
    expect(antiAliasing).toHaveTextContent("None");

    await user.click(antiAliasing);
    await user.click(await screen.findByRole("option", { name: "CMAA2" }));
    expect(antiAliasing).toHaveTextContent("CMAA2");
    await user.click(applyButton());
    await waitFor(() => expect(sentOverrides()).toEqual([[{ key: "setting.r_csgo_cmaa_enable", value: "1" }]]));

    await waitFor(() => expect(applyButton()).toBeEnabled());
    await user.click(antiAliasing);
    await user.click(await screen.findByRole("option", { name: "4x MSAA" }));
    expect(antiAliasing).toHaveTextContent("4x MSAA");
    await user.click(applyButton());
    await waitFor(() => expect(sentOverrides()[1]).toEqual([{ key: "setting.msaa_samples", value: "4" }]));
  });

  describe("screen settings", () => {
    const LABELS = {
      en: {
        mode: "Display mode",
        aspect: "Aspect ratio",
        size: "Resolution",
        rate: "Refresh rate",
        windowed: "Windowed",
      },
      "pt-BR": {
        mode: "Modo de exibição",
        aspect: "Proporção da tela",
        size: "Resolução",
        rate: "Taxa de atualização",
        windowed: "Modo janela",
      },
    }[language];
    const balanced = cs2Profile({
      id: "balanced",
      name: "Balanced",
      screen: { displayMode: "fullscreenWindowed", resolution: { width: 1920, height: 1080 } },
    });
    const bothProfiles = () => cs2ReadyStatus({ profiles: [cs2Profile(), balanced] });
    const performance = cs2Profile({
      id: "performance",
      name: "Performance",
      description: "Prioritizes the most FPS possible, above everything else.",
      screen: { displayMode: "fullscreen", resolution: { width: 1024, height: 768 } },
    });
    const windowed = cs2Screen({ displayMode: "windowed", width: 1920, height: 1080, aspect: 1, refreshRate: null });

    async function openWith(status = cs2ReadyStatus()) {
      const rendered = renderSection(status, { language });
      rendered.tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
      await rendered.user.click(settingsButton());
      const pick = async (name: string, option: string) => {
        await rendered.user.click(field(name));
        await rendered.user.click(await screen.findByRole("option", { name: option }));
      };
      const sent = async () => {
        const before = rendered.tauri.callsTo("cs2bench_apply_video").length;
        await rendered.user.click(applyButton());
        await waitFor(() => expect(rendered.tauri.callsTo("cs2bench_apply_video")).toHaveLength(before + 1));
        return (rendered.tauri.callsTo("cs2bench_apply_video")[before] as { request: Cs2VideoRequest }).request;
      };
      return { ...rendered, pick, sent };
    }

    it("shows the preset and current values without rewriting an already matching screen", async () => {
      const { user, sent } = await openWith();
      expect(field(LABELS.mode)).toHaveTextContent(i18n.t("cs2bench:screen.mode.fullscreen"));
      expect(field(LABELS.aspect)).toHaveTextContent("4:3");
      expect(field(LABELS.size)).toHaveTextContent("1280x960");
      expect(field(LABELS.rate)).toHaveTextContent(keep());
      expect(resetPresetButton()).toBeDisabled();
      expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "1280x960" }))).toBeInTheDocument();
      expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "144 Hz" }))).toBeInTheDocument();
      expect(screen.queryByText(i18n.t("cs2bench:screen.hint"))).not.toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:screen.info") }));
      expect(await screen.findByText(i18n.t("cs2bench:screen.hint"))).toBeInTheDocument();
      await user.keyboard("{Escape}");
      expect(await sent()).not.toHaveProperty("screen");
    });

    it("applies Balanced's fullscreen windowed 1920x1080 preset", async () => {
      const { user, sent } = await openWith(bothProfiles());
      await user.click(screen.getByRole("button", { name: "Balanced" }));
      expect(field(LABELS.rate)).toBeDisabled();
      expect(screen.getByText(i18n.t("cs2bench:screen.refreshByWindows"))).toBeInTheDocument();
      expect((await sent()).screen).toEqual({
        displayMode: "fullscreenWindowed",
        resolution: { width: 1920, height: 1080 },
      });
    });

    it.each(["aspect", "size"] as const)("keeps the current screen when selected for mode and %s", async (control) => {
      const { pick, sent } = await openWith(cs2ReadyStatus({ screen: windowed }));
      await pick(LABELS.mode, keep());
      await pick(LABELS[control], keep());
      expect(await sent()).not.toHaveProperty("screen");
    });

    it("filters resolutions by aspect ratio and tests with the current screen", async () => {
      const { user, pick, tauri } = await openWith();
      tauri.on("cs2bench_run", cs2BenchOutcome());
      tauri.on("cs2bench_restore_point_check", null);
      await user.click(field(LABELS.size));
      const listed = (await screen.findAllByRole("option")).map((o) => o.textContent);
      expect(listed).toEqual(["1280x1024", "1280x960", "1024x768", keep()]);
      await user.keyboard("{Escape}");

      await pick(LABELS.aspect, "Widescreen 16:9");
      expect(field(LABELS.size)).toHaveTextContent("1920x1080");
      // 144 Hz and the monitor's 144.001 Hz are the same rate: nothing to change.
      expect(field(LABELS.rate)).toHaveTextContent(keep());
      expect(startButton()).toBeEnabled();
      expect(startButton()).toHaveAccessibleDescription(i18n.t("cs2bench:profile.testKeepsScreen"));
      expect(applyButton()).toBeEnabled();
      expect(resetPresetButton()).toBeEnabled();

      await user.click(startButton());
      await user.click(await screen.findByRole("button", { name: i18n.t("cs2bench:start.confirm") }));
      await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
      expect(tauri.callsTo("cs2bench_run")[0].request).not.toHaveProperty("screen");
    });

    it("moves to a supported refresh rate and back, with exact fractions", async () => {
      const { user, pick, sent } = await openWith();
      await pick(LABELS.aspect, "Widescreen 16:10");
      expect(field(LABELS.rate)).toHaveTextContent("60 Hz");
      await user.click(field(LABELS.rate));
      expect((await screen.findAllByRole("option")).map((o) => o.textContent)).toEqual(["60 Hz"]);
      await user.keyboard("{Escape}");
      // Back to the current resolution: the automatic 60 Hz doesn't stick.
      await pick(LABELS.aspect, keep());
      expect(field(LABELS.rate)).toHaveTextContent(keep());
      expect(startButton()).toBeEnabled();

      await pick(LABELS.aspect, "Widescreen 16:9");
      await pick(LABELS.rate, language === "en" ? "59.94 Hz" : "59,94 Hz");
      expect((await sent()).screen).toEqual({
        resolution: { width: 1920, height: 1080 },
        refreshRate: "60000/1001",
      });
    });

    it("applies Competitive's fullscreen 1280x960 preset with the highest supported rate", async () => {
      const { sent } = await openWith(cs2ReadyStatus({ screen: windowed }));
      expect(field(LABELS.rate)).toBeEnabled();
      expect(field(LABELS.rate)).toHaveTextContent(language === "en" ? "143.98 Hz" : "143,98 Hz");
      expect((await sent()).screen).toEqual({
        displayMode: "fullscreen",
        resolution: { width: 1280, height: 960 },
        refreshRate: "143981/1000",
      });
    });

    it("keeps explicit screen choices after Apply even when the game changes them later", async () => {
      const { pick, sent, tauri } = await openWith();
      await pick(LABELS.mode, LABELS.windowed);
      await pick(LABELS.aspect, "Widescreen 16:9");
      expect((await sent()).screen).toEqual({
        displayMode: "windowed",
        resolution: { width: 1920, height: 1080 },
      });
      await waitFor(() => expect(applyButton()).toBeEnabled());

      const updated = cs2ReadyStatus({ screen: { ...windowed, width: 1680, height: 1050, aspect: 2 } });
      tauri.on("cs2bench_status", updated);
      act(() => queryClient.setQueryData(queries.cs2bench.queryKey, updated));
      expect(field(LABELS.mode)).toHaveTextContent(keep());
      expect(field(LABELS.size)).toHaveTextContent(keep());
      expect(await sent()).not.toHaveProperty("screen");
    });

    it("applies Performance's fullscreen 1024x768 preset when available", async () => {
      const { sent } = await openWith(cs2ReadyStatus({ profiles: [performance], screen: windowed }));
      expect(field(LABELS.size)).toHaveTextContent("1024x768");
      expect(field(LABELS.aspect)).toHaveTextContent("4:3");
      expect((await sent()).screen).toEqual({
        displayMode: "fullscreen",
        resolution: { width: 1024, height: 768 },
        refreshRate: "60/1",
      });
    });

    it("keeps the current resolution when Performance's 1024x768 is unavailable", async () => {
      const supported = windowed.resolutions.filter((r) => r.width !== 1024 || r.height !== 768);
      const { sent } = await openWith(
        cs2ReadyStatus({ profiles: [performance], screen: { ...windowed, resolutions: supported } }),
      );
      expect(field(LABELS.size)).toHaveTextContent(keep());
      expect(field(LABELS.aspect)).toHaveTextContent(keep());
      expect((await sent()).screen).toEqual({ displayMode: "fullscreen", refreshRate: "144001/1000" });
    });

    it("still applies Performance when neither its preset size nor the current size supports fullscreen", async () => {
      const unsupported = { ...windowed, width: 1444, resolutions: windowed.resolutions.slice(0, 1) };
      const { sent } = await openWith(cs2ReadyStatus({ profiles: [performance], screen: unsupported }));
      expect(field(LABELS.mode)).toHaveTextContent(keep());
      expect(field(LABELS.size)).toHaveTextContent(keep());
      expect(await sent()).toEqual({
        profileId: "performance",
        videoTarget: "test-video-target",
        videoOverrides: [],
      });
    });

    it("keeps screen drafts per profile and resets them", async () => {
      const { user, pick } = await openWith(bothProfiles());
      await pick(LABELS.mode, LABELS.windowed);
      expect(field(LABELS.rate)).toBeDisabled();
      await user.click(screen.getByRole("button", { name: "Balanced" }));
      expect(field(LABELS.mode)).toHaveTextContent(i18n.t("cs2bench:screen.mode.fullscreenWindowed"));
      expect(resetPresetButton()).toBeDisabled();
      await user.click(screen.getByRole("button", { name: "Competitive" }));
      expect(field(LABELS.mode)).toHaveTextContent(LABELS.windowed);
      await user.click(resetPresetButton());
      expect(field(LABELS.mode)).toHaveTextContent(i18n.t("cs2bench:screen.mode.fullscreen"));
      expect(resetPresetButton()).toBeDisabled();
    });

    it("keeps video, screen and FPS drafts with the account that chose them", async () => {
      const status = cs2ReadyStatus();
      const { tauri, user, pick, sent } = await openWith(status);
      await pick("Wait for Vertical Sync", "Enabled");
      await pick(LABELS.mode, LABELS.windowed);
      await pick("Max FPS In Menus", "240 FPS");
      const setAccount = (videoTarget: string) =>
        act(() => queryClient.setQueryData(queries.cs2bench.queryKey, { ...status, videoTarget }));

      setAccount("second-account");
      tauri.on("cs2bench_status", cs2ReadyStatus({ videoTarget: "second-account" }));
      const request = await sent();
      expect(request.videoTarget).toBe("second-account");
      expect(request.videoOverrides).toEqual([]);
      expect(request.screen?.displayMode).toBeUndefined();
      expect(request.convarOverrides).toBeUndefined();
      await waitFor(() => expect(applyButton()).toBeEnabled());

      setAccount("test-video-target");
      await waitFor(() => expect(syncSelect()).toHaveTextContent("Enabled"));
      expect(field(LABELS.mode)).toHaveTextContent(LABELS.windowed);
      expect(field("Max FPS In Menus")).toHaveTextContent("240 FPS");
      expect(startButton()).toBeDisabled();
      expect(resetPresetButton()).toBeEnabled();
      await user.click(resetPresetButton());
      expect(field("Max FPS In Menus")).toHaveTextContent(keep());
    });

    it("shows a resolution outside the monitor's list and explains an unknown monitor", async () => {
      const odd = cs2Screen({ width: 1444, height: 1080, resolutions: [] });
      await openWith(cs2ReadyStatus({ screen: odd }));
      expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: "1444x1080" }))).toBeInTheDocument();
      expect(field(LABELS.size)).toBeDisabled();
      expect(screen.getByText(i18n.t("cs2bench:screen.noModes"))).toBeInTheDocument();
    });

    it("hides the group when the file has no readable screen settings", async () => {
      await openWith(cs2ReadyStatus({ screen: null }));
      expect(screen.queryByRole("combobox", { name: LABELS.size })).not.toBeInTheDocument();
    });

    it("warns about crosshair size only when the chosen resolution height differs from current", async () => {
      const current = cs2Screen({
        width: 1440,
        height: 1080,
        aspect: 0,
        resolutions: [
          { width: 1440, height: 1080, aspect: 0, rates: [{ value: "144/1", hz: 144 }] },
          ...cs2Screen().resolutions,
        ],
      });
      const sameHeightProfile = cs2Profile({
        screen: { displayMode: "fullscreen", resolution: { width: 1440, height: 1080 } },
      });
      const { user, pick, unmount } = await openWith(
        cs2ReadyStatus({ screen: current, profiles: [sameHeightProfile, performance] }),
      );
      const warning = i18n.t("cs2bench:screen.crosshairWarning");

      // Matching current resolution: no warning.
      expect(screen.queryByText(warning)).not.toBeInTheDocument();

      // Changing only display mode, width/aspect with same height (1440x1080 -> 1920x1080), refresh rate or graphics:
      // no warning.
      await pick(LABELS.mode, LABELS.windowed);
      expect(screen.queryByText(warning)).not.toBeInTheDocument();
      await pick(LABELS.aspect, i18n.t("cs2bench:screen.aspect.1"));
      expect(field(LABELS.size)).toHaveTextContent("1920x1080");
      expect(screen.queryByText(warning)).not.toBeInTheDocument();
      await pick(LABELS.mode, i18n.t("cs2bench:screen.mode.fullscreen"));
      await pick(LABELS.rate, "60 Hz");
      expect(screen.queryByText(warning)).not.toBeInTheDocument();
      await pick("Wait for Vertical Sync", "Enabled");
      expect(screen.queryByText(warning)).not.toBeInTheDocument();

      // Changing resolution height (1080 -> 960): warning appears, and clears when keeping current.
      await pick(LABELS.aspect, i18n.t("cs2bench:screen.aspect.0"));
      await pick(LABELS.size, "1280x960");
      expect(screen.getByText(warning)).toBeVisible();
      await pick(LABELS.size, keep());
      expect(screen.queryByText(warning)).not.toBeInTheDocument();

      // Switching to a profile whose preset changes height (1080 -> 768): warning appears.
      await user.click(screen.getByRole("button", { name: "Performance" }));
      expect(field(LABELS.size)).toHaveTextContent("1024x768");
      expect(screen.getByText(warning)).toBeVisible();
      unmount();

      // Unknown current screen: no warning.
      const unknown = await openWith(cs2ReadyStatus({ screen: null, profiles: [performance] }));
      expect(screen.queryByText(warning)).not.toBeInTheDocument();
      unknown.unmount();

      // Current screen with unknown height: no warning.
      await openWith(cs2ReadyStatus({ screen: cs2Screen({ height: 0 }), profiles: [performance] }));
      expect(screen.queryByText(warning)).not.toBeInTheDocument();
    });
  });

  describe("player contrast", () => {
    it("is on in the profile, and turning it off survives Apply and goes into the test", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
      tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
      tauri.on("cs2bench_run", cs2BenchOutcome());
      tauri.on("cs2bench_restore_point_check", null);
      await user.click(settingsButton());
      expect(field("Boost Player Contrast")).toHaveTextContent("Enabled");

      await pickOption(user, "Boost Player Contrast", "Disabled");
      const chosen = [{ key: "r_player_visibility_mode", value: "0" }];
      await user.click(applyButton());
      await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
      expect(tauri.callsTo("cs2bench_apply_video")[0].request).toEqual({
        profileId: "competitive",
        videoTarget: "test-video-target",
        videoOverrides: chosen,
      });
      await waitFor(() => expect(startButton()).toBeEnabled());
      expect(field("Boost Player Contrast")).toHaveTextContent("Disabled");

      await user.click(startButton());
      await user.click(await screen.findByRole("button", { name: i18n.t("cs2bench:start.confirm") }));
      await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
      expect(tauri.callsTo("cs2bench_run")[0].request.videoOverrides).toEqual(chosen);
    });

    it("is read-only when the game hasn't saved it yet", async () => {
      const competitive = cs2Profile();
      const settings = competitive.settings.map((s) =>
        s.key === "r_player_visibility_mode" ? { ...s, currentValueLabel: null, options: [] } : s,
      );
      const { user } = renderSection(cs2ReadyStatus({ profiles: [{ ...competitive, settings }] }), { language });
      await user.click(settingsButton());
      expect(field("Boost Player Contrast")).toBeDisabled();
      expect(field("Boost Player Contrast")).toHaveTextContent(keep());
      expect(screen.getByText(i18n.t("cs2bench:convars.unavailable"))).toBeInTheDocument();
    });
  });

  describe("FPS limits", () => {
    const IN_GAME = "Max FPS In Game";
    const MENUS = "Max FPS In Menus";
    it("preselects 999 in the game for every profile and keeps the menus as they are", async () => {
      const { tauri, user } = renderSection(
        cs2ReadyStatus({ profiles: [cs2Profile(), cs2Profile({ id: "balanced", name: "Balanced" })] }),
        { language },
      );
      tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
      tauri.on("cs2bench_run", cs2BenchOutcome());
      tauri.on("cs2bench_restore_point_check", null);
      await user.click(settingsButton());
      for (const name of ["Balanced", "Competitive"]) {
        await user.click(screen.getByRole("button", { name }));
        expect(field(IN_GAME)).toHaveTextContent("999 FPS");
        expect(field(MENUS)).toHaveTextContent(keep());
      }
      expect(screen.getByText(i18n.t("cs2bench:convars.hint"))).toBeInTheDocument();
      expect(resetPresetButton()).toBeDisabled();

      // The default needs no override: the backend writes it.
      await user.click(applyButton());
      await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
      expect(sentRequest(tauri).videoOverrides).toEqual([]);
      expect(sentRequest(tauri).convarOverrides).toBeUndefined();
    });

    it.each([
      { option: "240 FPS", value: "240" },
      { option: null, value: null },
    ])("sends the in-game choice ($value) to Apply and to the test", async ({ option, value }) => {
      const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
      tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
      tauri.on("cs2bench_run", cs2BenchOutcome());
      tauri.on("cs2bench_restore_point_check", null);
      await user.click(settingsButton());
      await pickOption(user, IN_GAME, option ?? keep());
      const chosen = [{ key: "fps_max", value }];
      expect(startButton()).toBeEnabled();

      await user.click(applyButton());
      await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
      expect(sentRequest(tauri).videoOverrides).toEqual(chosen);
      await waitFor(() => expect(startButton()).toBeEnabled());

      await user.click(startButton());
      await user.click(await screen.findByRole("button", { name: i18n.t("cs2bench:start.confirm") }));
      await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
      expect(tauri.callsTo("cs2bench_run")[0].request.videoOverrides).toEqual(chosen);

      await user.click(resetPresetButton());
      expect(field(IN_GAME)).toHaveTextContent("999 FPS");
    });

    it("changes the menu limit only on request and never through the test", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
      tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
      await user.click(settingsButton());

      // Choosing the current value is not a change.
      await pickOption(user, MENUS, "60 FPS");
      expect(startButton()).toBeEnabled();
      await pickOption(user, MENUS, "240 FPS");
      expect(startButton()).toBeDisabled();
      expect(startButton()).toHaveAccessibleDescription(i18n.t("cs2bench:profile.applyFirst"));

      await user.click(applyButton());
      await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
      expect(tauri.callsTo("cs2bench_apply_video")[0].request).toEqual({
        profileId: "competitive",
        videoTarget: "test-video-target",
        videoOverrides: [],
        convarOverrides: [{ key: "fps_max_ui$2", value: "240" }],
      });
      await waitFor(() => expect(startButton()).toBeEnabled());
      expect(field(MENUS)).toHaveTextContent(keep());
    });

    it("resets the choices with the profile", async () => {
      const { user } = renderSection(cs2ReadyStatus(), { language });
      await user.click(settingsButton());
      await pickOption(user, MENUS, "240 FPS");
      await user.click(resetPresetButton());
      expect(field(MENUS)).toHaveTextContent(keep());
      expect(resetPresetButton()).toBeDisabled();
    });

    it("clears submitted menu limits and keeps choices made while Apply is running", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
      let finish!: () => void;
      tauri.on(
        "cs2bench_apply_video",
        () => new Promise((resolve) => (finish = () => resolve({ ok: true, message: "Applied" }))),
      );
      await user.click(settingsButton());
      await pickOption(user, MENUS, "240 FPS");
      await user.click(applyButton());
      await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
      await pickOption(user, MENUS, "No limit");
      await act(async () => finish());
      await waitFor(() => expect(applyButton()).toBeEnabled());
      expect(field(MENUS)).toHaveTextContent("No limit");
      expect(startButton()).toBeDisabled();
    });

    it("shows an option the game hasn't saved yet as read-only", async () => {
      const convars = cs2Convars().map((c) => ({ ...c, currentValueLabel: null, options: [] }));
      const competitive = cs2Profile();
      const settings = competitive.settings.map((s) =>
        s.key === "fps_max" ? { ...s, currentValueLabel: null, options: [] } : s,
      );
      const { user } = renderSection(cs2ReadyStatus({ convars, profiles: [{ ...competitive, settings }] }), {
        language,
      });
      await user.click(settingsButton());
      for (const name of [IN_GAME, MENUS]) {
        expect(field(name)).toBeDisabled();
        expect(field(name)).toHaveTextContent(keep());
      }
      expect(screen.getAllByText(i18n.t("cs2bench:convars.unavailable"))).toHaveLength(2);
    });
  });
  it("shows video-specific blockers and disables Apply", () => {
    const reason = cs2Blocker({ id: "configReadOnly", message: "The video file is read-only." });
    renderSection(cs2ReadyStatus({ videoBlockers: [reason] }), { language });
    expect(applyButton()).toBeDisabled();
    expect(screen.getByRole("listitem")).toHaveTextContent(reason.message);
  });

  it("blocks both actions when there is no valid video preview", () => {
    const reason = cs2Blocker({ id: "invalidVideo", message: "The video file cannot be read." });
    renderSection(cs2ReadyStatus({ videoTarget: null, videoBlockers: [reason] }), { language });
    expect(applyButton()).toBeDisabled();
    expect(startButton()).toBeDisabled();
    expect(screen.getByRole("listitem")).toHaveTextContent(reason.message);
  });

  it("refreshes after an Apply error and uses the new account token on the next explicit click", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_apply_video", rejectWith("The Steam account changed."));
    tauri.on("cs2bench_status", cs2ReadyStatus({ videoTarget: "second-account" }));

    await user.click(applyButton());
    expect(await screen.findByText(i18n.t("cs2bench:toast.applyFailed"))).toBeInTheDocument();
    expect(screen.getByText("The Steam account changed.")).toBeInTheDocument();
    await waitFor(() => expect(applyButton()).toBeEnabled());
    expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1);

    tauri.on("cs2bench_apply_video", { ok: true, message: "CS2 video settings applied." });
    await user.click(applyButton());
    expect(await screen.findByText("CS2 video settings applied.")).toBeInTheDocument();
    expect(tauri.callsTo("cs2bench_apply_video").map(({ request }) => request.videoTarget)).toEqual([
      "test-video-target",
      "second-account",
    ]);
  });

  it("does not show the NVIDIA-only note on an NVIDIA PC", async () => {
    const { user } = renderSection(cs2ReadyStatus({ gpuVendor: "nvidia" }), { language });
    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:profile.settings") }));
    expect(screen.getByText("NVIDIA Reflex Low Latency")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:profile.nvidiaOnly"))).not.toBeInTheDocument();
  });

  it("does not claim the GPU is not NVIDIA while the video file is unknown (Steam closed)", async () => {
    const closed = cs2Blocker({ id: "steamClosed", message: "Open Steam." });
    const { user } = renderSection(cs2ReadyStatus({ gpuVendor: null, videoTarget: null, blockers: [closed] }), {
      language,
    });
    await user.click(settingsButton());
    expect(screen.queryByText(i18n.t("cs2bench:profile.nvidiaOnly"))).not.toBeInTheDocument();
    expect(applyButton()).toBeDisabled();
  });

  it.each([
    { msaa: "4x MSAA", cmaa2: "Enabled", current: "4x MSAA + CMAA2" },
    { msaa: "None", cmaa2: "Enabled", current: "CMAA2" },
    { msaa: null, cmaa2: "Enabled", current: "CMAA2" },
    { msaa: "16", cmaa2: "Disabled", current: "16" },
  ])("shows the current anti-aliasing of the file ($current) and keeps both keys on request", async (file) => {
    const settings = [
      cs2VideoSetting({
        key: "setting.msaa_samples",
        label: "MSAA",
        value: "0",
        valueLabel: "None",
        currentValueLabel: file.msaa,
        options: [
          { value: "0", label: "None" },
          { value: "4", label: "4x MSAA" },
        ],
      }),
      cs2VideoSetting({ key: "setting.r_csgo_cmaa_enable", label: "CMAA2", currentValueLabel: file.cmaa2 }),
    ];
    const { tauri, user } = renderSection(cs2ReadyStatus({ profiles: [cs2Profile({ settings })] }), { language });
    tauri.on("cs2bench_apply_video", { ok: true, message: "ok" });
    await user.click(settingsButton());
    expect(screen.getByText(i18n.t("cs2bench:profile.currentValue", { value: file.current }))).toBeInTheDocument();
    await user.click(screen.getByRole("combobox", { name: i18n.t("cs2bench:profile.antiAliasing") }));
    await user.click(await screen.findByRole("option", { name: i18n.t("cs2bench:profile.keepCurrent") }));
    await user.click(applyButton());
    await waitFor(() => expect(tauri.callsTo("cs2bench_apply_video")).toHaveLength(1));
    expect(sentRequest(tauri).videoOverrides).toEqual([
      { key: "setting.msaa_samples", value: null },
      { key: "setting.r_csgo_cmaa_enable", value: null },
    ]);
  });

  it.each<Cs2BlockerId>([
    "faceitOpen",
    "gamersClubOpen",
    "notAdmin",
    "steamClosed",
    "steamLoggedOut",
    "cs2Open",
    "noConfig",
    "configLinked",
    "configReadOnly",
    "cs2Update",
  ])("blocks the start with the reason (%s)", (id) => {
    const message = `Backend reason for ${id}`;
    renderSection(cs2ReadyStatus({ blockers: [cs2Blocker({ id, message })] }), { language });

    expect(screen.getByText(i18n.t("cs2bench:blockers.title"))).toBeInTheDocument();
    expect(screen.getByRole("listitem")).toHaveTextContent(message);
    expect(startButton()).toBeDisabled();
    expect(screen.queryByRole("button", { name: i18n.t("cs2bench:blockers.openMap") })).not.toBeInTheDocument();
  });

  it("lists every reason when several things block the start", () => {
    const blockers = [
      cs2Blocker({ id: "faceitOpen", message: "Close FACEIT." }),
      cs2Blocker({ id: "gamersClubOpen", message: "Close Gamers Club." }),
      cs2Blocker({ id: "notAdmin", message: "Open FreeBoost as administrator." }),
    ];
    renderSection(cs2ReadyStatus({ blockers }), { language });

    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(blockers.map((b) => b.message));
  });

  it("checks again on request and allows the start once nothing blocks", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus({ blockers: [cs2Blocker()] }), { language });
    tauri.on("cs2bench_status", cs2ReadyStatus());

    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:blockers.recheck") }));

    await waitFor(() => expect(startButton()).toBeEnabled());
    expect(tauri.callsTo("cs2bench_status")).toHaveLength(1);
    expect(screen.queryByText(i18n.t("cs2bench:blockers.title"))).not.toBeInTheDocument();
  });

  it("opens the benchmark map on the Workshop when it is missing", async () => {
    const status = cs2ReadyStatus({ blockers: [cs2Blocker({ id: "mapMissing", message: "Subscribe to the map." })] });
    const { tauri, user } = renderSection(status, { language });
    tauri.on("cs2bench_open_map_page", undefined);

    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:blockers.openMap") }));
    expect(tauri.callsTo("cs2bench_open_map_page")).toHaveLength(1);
  });

  it("explains why the Workshop did not open", async () => {
    const status = cs2ReadyStatus({ blockers: [cs2Blocker({ id: "mapMissing", message: "Subscribe to the map." })] });
    const { tauri, user } = renderSection(status, { language });
    tauri.on("cs2bench_open_map_page", rejectWith("Open Steam first."));

    await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:blockers.openMap") }));
    expect(await screen.findByText(i18n.t("cs2bench:blockers.openMapFailed"))).toBeInTheDocument();
    expect(screen.getByText("Open Steam first.")).toBeInTheDocument();
  });

  it("waits for the tweaks and the Windows profiles before allowing a start", () => {
    mockTauri({ list_tweaks: () => new Promise<TweakInfo[]>(() => {}), list_profiles: [CS2_WINDOWS] });
    renderWithProviders(<Cs2BenchSection />, {
      language,
      queryData: { cs2bench: cs2ReadyStatus(), cs2benchResults: [], profiles: [CS2_WINDOWS] },
    });
    expect(startButton()).toBeDisabled();
  });

  it("asks for confirmation before running: the app opens and closes CS2 on its own", async () => {
    const status = cs2ReadyStatus({ rounds: 2 });
    const { tauri, user } = renderSection(status, { language });

    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:warning.title") });
    // 2 rounds before + 2 after = 4 launches of CS2 (3–4 min each).
    expect(dialog).toHaveTextContent(i18n.t("cs2bench:warning.body", { count: 4, min: 12, max: 16 }));
    // Local map only, no match or server, with the third-party anti-cheats closed.
    expect(dialog).toHaveTextContent(LOCAL_ONLY[language]);
    // HAGS needs a restart: the test may continue after restarting the PC.
    expect(dialog).toHaveTextContent(i18n.t("cs2bench:warning.mayRestart"));
    expect(dialog).toHaveTextContent(
      plain(i18n.t("cs2bench:start.summary", { count: 3, profile: "Competitive", windowsProfile: "CS2 Competitive" })),
    );
    expect(within(dialog).getByRole("checkbox", { name: i18n.t("cs2bench:start.restorePoint") })).toBeChecked();

    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("cs2bench_run")).toEqual([]);
    expect(tauri.callsTo("cs2bench_restore_point_check")).toEqual([]);
  });

  it("runs the chosen profile with the Windows changes and a restore point", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", null);
    const held = holdRun(tauri);

    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }));

    await waitFor(() =>
      expect(tauri.callsTo("cs2bench_run")).toEqual([
        {
          request: {
            profileId: "competitive",
            videoTarget: "test-video-target",
            changes: [
              { id: "game_mode", enabled: true },
              { id: "hags", enabled: true },
            ],
            actions: ["flush_dns"],
            createRestorePoint: true,
          },
        },
      ]),
    );
    expect(tauri.callsTo("cs2bench_restore_point_check")).toHaveLength(1);
    held.finish(cs2BenchOutcome());
    await waitFor(() => expect(useCs2BenchStore.getState().phase).toBe("done"));
  });

  it("passes the edited video settings and the previewed account to the benchmark", async () => {
    const status = cs2ReadyStatus();
    const { tauri, user } = renderSection(status, { language });
    tauri.on("cs2bench_restore_point_check", null);
    holdRun(tauri);
    await user.click(settingsButton());
    await user.click(screen.getByRole("combobox", { name: "Wait for Vertical Sync" }));
    await user.click(await screen.findByRole("option", { name: "Enabled" }));
    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }));

    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(tauri.callsTo("cs2bench_run")[0].request).toMatchObject({
      profileId: "competitive",
      videoTarget: status.videoTarget,
      videoOverrides: [{ key: "setting.mat_vsync", value: "1" }],
    });
    expect(applyButton()).toBeDisabled();
    expect(tauri.callsTo("cs2bench_apply_video")).toEqual([]);
  });

  it("runs without a restore point when the box is unchecked (no System Protection check)", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_run", cs2BenchOutcome());

    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("checkbox", { name: i18n.t("cs2bench:start.restorePoint") }));
    await user.click(within(dialog).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }));

    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(tauri.callsTo("cs2bench_run")[0].request.createRestorePoint).toBe(false);
    expect(tauri.callsTo("cs2bench_restore_point_check")).toEqual([]);
  });

  it("starts with the restore point box as set in Settings", async () => {
    useSettings.setState({ autoRestorePoint: false });
    const { user } = renderSection(cs2ReadyStatus(), { language });

    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByRole("checkbox", { name: i18n.t("cs2bench:start.restorePoint") })).not.toBeChecked();
  });

  it("says nothing new will change in Windows when the profile is already on", async () => {
    const tweaks = [
      tweak({ id: "game_mode", applied: true }),
      tweak({ id: "hags", requiresRestart: true, applied: true }),
      actionTweak({ id: "flush_dns", alreadyDone: "Done" }),
    ];
    const { user } = renderSection(cs2ReadyStatus(), { language, tweaks });

    await user.click(startButton());
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent(plain(i18n.t("cs2bench:start.summaryNone", { profile: "Competitive" })));
    expect(dialog).not.toHaveTextContent(i18n.t("cs2bench:warning.mayRestart"));
  });

  it("asks about System Protection before the rounds, and can test without a restore point", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", "System Protection is off on drive C:.");
    tauri.on("cs2bench_run", cs2BenchOutcome());

    await user.click(startButton());
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }),
    );

    const off = await screen.findByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
    expect(off).toHaveTextContent("System Protection is off on drive C:.");
    expect(tauri.callsTo("cs2bench_run")).toEqual([]);

    await user.click(within(off).getByRole("button", { name: i18n.t("cs2bench:start.withoutPoint") }));
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(tauri.callsTo("cs2bench_run")[0].request.createRestorePoint).toBe(false);
  });

  it("runs nothing when the System Protection question is cancelled", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", "System Protection is off.");

    await user.click(startButton());
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }),
    );
    const off = await screen.findByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
    await user.click(within(off).getByRole("button", { name: i18n.t("common:actions.cancel") }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("cs2bench_run")).toEqual([]);
  });

  it("still runs (with a restore point) when the System Protection check fails", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", rejectWith("WMI unavailable"));
    tauri.on("cs2bench_run", cs2BenchOutcome());

    await user.click(startButton());
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }),
    );

    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(tauri.callsTo("cs2bench_run")[0].request.createRestorePoint).toBe(true);
  });

  it("shows the progress, then the comparison when it finishes", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", null);
    const held = holdRun(tauri);

    await user.click(startButton());
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }),
    );
    expect(await screen.findByText(i18n.t("cs2bench:running.starting"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cs2bench:running.hint"))).toBeInTheDocument();
    expect(startButton()).toBeDisabled();
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));

    const progress = screen.getByRole("progressbar", { name: i18n.t("cs2bench:running.progress") });
    const shared = () => [...useOperationProgress.getState().active.values()][0];
    expect(progress).not.toHaveAttribute("aria-valuenow");
    expect(shared()?.label).toBe("cs2Bench");
    expect(operationPercent(shared()?.update)).toBeNull();

    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ phase: "launching", needsFocus: true }));
    expect(screen.getByText(i18n.t("cs2bench:running.needsFocus"))).toBeInTheDocument();

    await tauri.emit(
      CS2BENCH_PROGRESS_EVENT,
      cs2Progress({ message: "Measuring FPS…", stage: "before", round: 1, percent: 18 }),
    );
    expect(progress).toHaveAttribute("aria-valuenow", "0");
    expect(operationPercent(shared()?.update)).toBe(0);
    expect(screen.queryByText(i18n.t("cs2bench:running.needsFocus"))).not.toBeInTheDocument();
    expect(screen.getByText("Measuring FPS…")).toBeInTheDocument();
    expect(
      screen.getByText(
        i18n.t("cs2bench:running.step", { stage: i18n.t("cs2bench:running.stage.before"), round: 1, total: 2 }),
      ),
    ).toBeInTheDocument();
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "before", round: 2, percent: 30 }));
    expect(progress).toHaveAttribute("aria-valuenow", "25");
    expect(operationPercent(shared()?.update)).toBe(25);
    // Extra round raising totalRounds never moves the bar backwards.
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "before", round: 2, totalRounds: 3, percent: 30 }));
    expect(progress).toHaveAttribute("aria-valuenow", "25");
    expect(operationPercent(shared()?.update)).toBe(25);
    // Regression: After restarted the bar at 0%.
    await tauri.emit(CS2BENCH_PROGRESS_EVENT, cs2Progress({ stage: "after", round: 1, percent: 60 }));
    expect(progress).toHaveAttribute("aria-valuenow", "50");
    expect(operationPercent(shared()?.update)).toBe(50);

    // Outside the rounds (round 0): only the message, and moving bar.
    await tauri.emit(
      CS2BENCH_PROGRESS_EVENT,
      cs2Progress({ phase: "applyingVideo", stage: null, round: 0, message: "Applying the profile…" }),
    );
    expect(progress).not.toHaveAttribute("aria-valuenow");
    expect(operationPercent(shared()?.update)).toBeNull();
    expect(screen.getByText("Applying the profile…")).toBeInTheDocument();
    expect(screen.queryByText(/·/)).not.toBeInTheDocument();

    held.finish(cs2BenchOutcome({ result: cs2BenchResult({ profileName: "Competitive", avgDeltaPct: 12.34 }) }));
    expect(await screen.findByText(i18n.t("cs2bench:result.profile", { profile: "Competitive" }))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:running.hint"))).not.toBeInTheDocument();
    expect(useOperationProgress.getState().active.size).toBe(0);
    await waitFor(() => expect(startButton()).toBeEnabled());
  });

  it("cancels a running benchmark", async () => {
    const { tauri, user } = renderSection(cs2ReadyStatus(), { language });
    tauri.on("cs2bench_restore_point_check", null);
    tauri.on("cs2bench_cancel", undefined);
    const held = holdRun(tauri);

    await user.click(startButton());
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: i18n.t("cs2bench:start.confirm") }),
    );
    await waitFor(() => expect(tauri.callsTo("cs2bench_run")).toHaveLength(1));
    expect(useOperationProgress.getState().active.size).toBe(1);

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("cs2bench_cancel")).toHaveLength(1);
    const cancelling = screen.getByRole("button", { name: i18n.t("cs2bench:running.cancelling") });
    expect(cancelling).toBeDisabled();

    held.fail(cs2BenchStop({ kind: "cancelled", message: "Cancelled." }));
    expect(await screen.findByText(i18n.t("cs2bench:toast.cancelled"))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:running.hint"))).not.toBeInTheDocument();
    expect(useOperationProgress.getState().active.size).toBe(0);
    await waitFor(() => expect(startButton()).toBeEnabled());
  });

  it("follows a benchmark the backend is running (screen reopened) and blocks everything else", () => {
    renderSection(cs2ReadyStatus({ running: true, videoBackupAt: 1_760_000_000 }), { language });

    expect(screen.getByText(i18n.t("cs2bench:running.starting"))).toBeInTheDocument();
    expect(startButton()).toBeDisabled();
    expect(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") })).toBeDisabled();
  });

  it("hides the last result while a benchmark runs", () => {
    renderSection(cs2ReadyStatus({ running: true }), { language, results: [cs2BenchResult()] });
    expect(screen.queryByText(i18n.t("cs2bench:result.profile", { profile: "Competitive" }))).not.toBeInTheDocument();
  });

  it("shows the latest saved result", () => {
    renderSection(cs2ReadyStatus(), {
      language,
      results: [cs2BenchResult({ profileName: "Newest" }), cs2BenchResult({ id: "old", profileName: "Older" })],
    });
    expect(screen.getByText(i18n.t("cs2bench:result.profile", { profile: "Newest" }))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cs2bench:result.profile", { profile: "Older" }))).not.toBeInTheDocument();
  });

  it("uses the translated copy of the finished benchmark after a language switch", async () => {
    const { tauri } = renderSection(cs2ReadyStatus(), { language });
    const finished = cs2BenchResult({ id: "finished", profileName: "Original name" });
    tauri.on("cs2bench_run", cs2BenchOutcome({ result: finished }));
    await act(() =>
      useCs2BenchStore
        .getState()
        .run({ profileId: "competitive", changes: [], actions: [], createRestorePoint: false }),
    );
    expect(screen.getByText(i18n.t("cs2bench:result.profile", { profile: "Original name" }))).toBeInTheDocument();

    const translated = { ...finished, profileName: "Translated name" };
    tauri.on("cs2bench_results", [cs2BenchResult({ id: "other", profileName: "Other benchmark" }), translated]);
    tauri.on("set_locale", undefined);
    await act(() => setLanguage(language === "en" ? "pt-BR" : "en"));
    expect(
      await screen.findByText(i18n.t("cs2bench:result.profile", { profile: translated.profileName })),
    ).toBeInTheDocument();
  });

  describe("pending benchmark", () => {
    it("asks to restart the PC (not shut down) and restarts on request", async () => {
      const pending = cs2Pending({ stage: "awaitingRestart", restartDone: false });
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending }), { language });
      tauri.on("cs2bench_restart_now", undefined);

      expect(
        getByFullText(plain(i18n.t("cs2bench:pending.waitingRestart", { profile: "Competitive" }))),
      ).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: i18n.t("common:actions.continue") })).not.toBeInTheDocument();
      expect(startButton()).toBeDisabled();

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:pending.restartNow") }));
      expect(tauri.callsTo("cs2bench_restart_now")).toHaveLength(1);
      expect(await screen.findByText(i18n.t("cs2bench:toast.restarting"))).toBeInTheDocument();
    });

    it("keeps the benchmark from restarting Windows while a repair tool is running", async () => {
      const pending = cs2Pending({ stage: "awaitingRestart", restartDone: false });
      let finish!: () => void;
      const repair = queryClient.getMutationCache().build(queryClient, {
        mutationKey: REPAIR_RUN_MUTATION_KEY,
        mutationFn: () => new Promise<void>((resolve) => (finish = resolve)),
      });
      const running = repair.execute(undefined);
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending }), { language });
      tauri.on("cs2bench_restart_now", undefined);

      const button = screen.getByRole("button", { name: i18n.t("cs2bench:pending.restartNow") });
      expect(button).toBeDisabled();
      await user.click(button);
      expect(tauri.callsTo("cs2bench_restart_now")).toHaveLength(0);

      await act(async () => {
        finish();
        await running;
      });
      await waitFor(() => expect(button).toBeEnabled());
    });

    it("keeps a single restart reminder even when opened without a real restart", () => {
      const pending = cs2Pending({ stage: "awaitingRestart", restartDone: false });
      renderSection(cs2ReadyStatus({ pending, openedWithoutRestart: true }), { language });
      expect(
        getByFullText(plain(i18n.t("cs2bench:pending.waitingRestart", { profile: "Competitive" }))),
      ).toBeInTheDocument();
      expect(screen.getByRole("button", { name: i18n.t("cs2bench:pending.restartNow") })).toBeEnabled();
    });

    it("shows why the restart failed", async () => {
      const pending = cs2Pending({ stage: "awaitingRestart", restartDone: false });
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending }), { language });
      tauri.on("cs2bench_restart_now", rejectWith("shutdown.exe failed"));

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:pending.restartNow") }));
      expect(await screen.findByText(i18n.t("cs2bench:toast.restartFailed"))).toBeInTheDocument();
      expect(screen.getByText("shutdown.exe failed")).toBeInTheDocument();
    });

    it("continues after the restart, after the don't-touch warning", async () => {
      const pending = cs2Pending({ stage: "awaitingRestart", restartDone: true });
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending, rounds: 2 }), { language });
      tauri.on("cs2bench_resume", cs2BenchOutcome());

      expect(getByFullText(plain(i18n.t("cs2bench:pending.waiting", { profile: "Competitive" })))).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: i18n.t("common:actions.continue") }));

      const dialog = await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:warning.title") });
      // Only the "after" rounds are left.
      expect(dialog).toHaveTextContent(i18n.t("cs2bench:warning.body", { count: 2, min: 6, max: 8 }));
      expect(dialog).toHaveTextContent(LOCAL_ONLY[language]);
      expect(tauri.callsTo("cs2bench_resume")).toEqual([]);

      await user.click(within(dialog).getByRole("button", { name: i18n.t("cs2bench:start.resumeConfirm") }));
      await waitFor(() => expect(tauri.callsTo("cs2bench_resume")).toHaveLength(1));
    });

    it.each([
      ["before", "pending.interrupted"],
      ["applying", "pending.interruptedApplying"],
    ] as const)("only offers to cancel a benchmark interrupted %s", (stage, key) => {
      renderSection(cs2ReadyStatus({ pending: cs2Pending({ stage }) }), { language });

      expect(getByFullText(plain(i18n.t(`cs2bench:${key}`, { profile: "Competitive" })))).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: i18n.t("common:actions.continue") })).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: i18n.t("cs2bench:pending.restartNow") })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: i18n.t("cs2bench:pending.cancelBench") })).toBeEnabled();
    });

    it("cancels the pending benchmark and refreshes the status", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending: cs2Pending() }), { language });
      tauri.on("cs2bench_discard", { ok: true, message: "Benchmark cancelled; fps_max restored." });
      tauri.on("cs2bench_status", cs2ReadyStatus());

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:pending.cancelBench") }));

      expect(await screen.findByText("Benchmark cancelled; fps_max restored.")).toBeInTheDocument();
      await waitFor(() => expect(startButton()).toBeEnabled());
      expect(tauri.callsTo("cs2bench_discard")).toHaveLength(1);
    });

    it("shows why the pending benchmark could not be cancelled", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ pending: cs2Pending() }), { language });
      tauri.on("cs2bench_discard", rejectWith("Another benchmark is running."));

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:pending.cancelBench") }));

      expect(await screen.findByText(i18n.t("cs2bench:toast.discardFailed"))).toBeInTheDocument();
      expect(screen.getByText("Another benchmark is running.")).toBeInTheDocument();
    });

    it("does not show the pending card while the store shows the restart dialog", () => {
      useCs2BenchStore.setState({ phase: "awaitingRestart", outcome: cs2AwaitingRestartOutcome() });
      renderSection(cs2ReadyStatus({ pending: cs2Pending({ restartDone: false }) }), { language });
      expect(screen.queryByRole("button", { name: i18n.t("cs2bench:pending.restartNow") })).not.toBeInTheDocument();
    });
  });

  describe("pending fps_max", () => {
    it("notes that fps_max will be restored the next time the app opens", () => {
      renderSection(cs2ReadyStatus({ fpsRestorePending: true }), { language });
      expect(screen.getByText(i18n.t("cs2bench:fps.pendingNote"))).toBeInTheDocument();
    });

    it("lists what could not be restored, with the original value and the backup", () => {
      const problems = [
        cs2FpsProblem({ reason: "The file is read-only.", fpsMaxOriginal: "400", backupPath: "C:\\FB\\a.vcfg" }),
        cs2FpsProblem({ reason: "Another account is logged in.", fpsMaxOriginal: null, backupPath: null }),
      ];
      renderSection(cs2ReadyStatus({ fpsRestorePending: true, fpsRestoreProblems: problems }), { language });

      expect(screen.getByText(i18n.t("cs2bench:fps.problemTitle"))).toBeInTheDocument();
      expect(screen.getByText(i18n.t("cs2bench:fps.reason", { reason: "The file is read-only." }))).toBeInTheDocument();
      expect(screen.getByText(i18n.t("cs2bench:fps.originalValue", { value: "400" }))).toBeInTheDocument();
      expect(screen.getByText(i18n.t("cs2bench:fps.backup", { path: "C:\\FB\\a.vcfg" }))).toBeInTheDocument();
      expect(
        screen.getByText(i18n.t("cs2bench:fps.reason", { reason: "Another account is logged in." })),
      ).toBeInTheDocument();
      expect(screen.getByText(i18n.t("cs2bench:fps.noLine"))).toBeInTheDocument();
      // The problems replace the "will be restored" note.
      expect(screen.queryByText(i18n.t("cs2bench:fps.pendingNote"))).not.toBeInTheDocument();
    });

    it("dismisses the fps_max problems", async () => {
      const status = cs2ReadyStatus({ fpsRestorePending: true, fpsRestoreProblems: [cs2FpsProblem()] });
      const { tauri, user } = renderSection(status, { language });
      tauri.on("cs2bench_discard_fps_restore", { ok: true, message: "Dismissed." });
      tauri.on("cs2bench_status", cs2ReadyStatus());

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:fps.discard") }));

      expect(await screen.findByText("Dismissed.")).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByText(i18n.t("cs2bench:fps.problemTitle"))).not.toBeInTheDocument());
      expect(tauri.callsTo("cs2bench_discard_fps_restore")).toHaveLength(1);
    });

    it("shows why the fps_max problems could not be dismissed", async () => {
      const status = cs2ReadyStatus({ fpsRestorePending: true, fpsRestoreProblems: [cs2FpsProblem()] });
      const { tauri, user } = renderSection(status, { language });
      tauri.on("cs2bench_discard_fps_restore", rejectWith("Disk full."));

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:fps.discard") }));

      expect(await screen.findByText(i18n.t("cs2bench:toast.discardFpsFailed"))).toBeInTheDocument();
      expect(screen.getByText("Disk full.")).toBeInTheDocument();
    });
  });

  describe("revert CS2 video", () => {
    const BACKUP_AT = 1_760_000_000;

    it("is offered only when there is a backup of the video settings", () => {
      const { unmount } = renderSection(cs2ReadyStatus(), { language });
      expect(screen.queryByRole("button", { name: i18n.t("cs2bench:revert.button") })).not.toBeInTheDocument();
      unmount();

      renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT }), { language });
      expect(screen.getByText(i18n.t("cs2bench:revert.title"))).toBeInTheDocument();
      expect(
        screen.getByText(i18n.t("cs2bench:revert.backupFrom", { date: formatUnixDateTime(BACKUP_AT) })),
      ).toBeInTheDocument();
    });

    it("reverts the video settings and refreshes the status and the backups", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT }), { language });
      tauri.on("cs2bench_revert_video", { ok: true, message: "CS2 video settings restored." });
      tauri.on("cs2bench_status", cs2ReadyStatus());

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") }));

      expect(await screen.findByText("CS2 video settings restored.")).toBeInTheDocument();
      await waitFor(() =>
        expect(screen.queryByRole("button", { name: i18n.t("cs2bench:revert.button") })).not.toBeInTheDocument(),
      );
      expect(tauri.callsTo("cs2bench_revert_video")).toHaveLength(1);
    });

    it("shows the backend message when the revert is refused", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT }), { language });
      tauri.on("cs2bench_revert_video", { ok: false, message: "Close CS2 first." });

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") }));
      expect(await screen.findByText("Close CS2 first.")).toBeInTheDocument();
    });

    it("shows why the revert failed", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT }), { language });
      tauri.on("cs2bench_revert_video", rejectWith("The backup belongs to another Steam account."));

      await user.click(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") }));
      expect(await screen.findByText(i18n.t("cs2bench:toast.revertFailed"))).toBeInTheDocument();
      expect(screen.getByText("The backup belongs to another Steam account.")).toBeInTheDocument();
    });

    it("reverts only the displayed account and refreshes after an account mismatch", async () => {
      const { tauri, user } = renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT }), { language });
      tauri.on("cs2bench_revert_video", rejectWith("The Steam account changed."));
      tauri.on("cs2bench_status", cs2ReadyStatus({ videoBackupAt: BACKUP_AT, videoTarget: "second-account" }));
      const button = screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") });
      await user.click(button);
      expect(await screen.findByText("The Steam account changed.")).toBeInTheDocument();
      await waitFor(() => expect(button).toBeEnabled());
      expect(tauri.callsTo("cs2bench_status")).toHaveLength(1);

      tauri.on("cs2bench_revert_video", { ok: true, message: "Reverted" });
      await user.click(button);
      expect(await screen.findByText("Reverted")).toBeInTheDocument();
      expect(tauri.callsTo("cs2bench_revert_video")).toEqual([
        { videoTarget: "test-video-target" },
        { videoTarget: "second-account" },
      ]);
    });

    it("waits for the pending benchmark to be continued or cancelled first", () => {
      renderSection(cs2ReadyStatus({ videoBackupAt: BACKUP_AT, pending: cs2Pending() }), { language });

      expect(screen.getByText(i18n.t("cs2bench:revert.pendingFirst"))).toBeInTheDocument();
      expect(screen.getByRole("button", { name: i18n.t("cs2bench:revert.button") })).toBeDisabled();
    });
  });
});
