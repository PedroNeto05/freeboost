import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { Update } from "@tauri-apps/plugin-updater";
import changelog from "../../CHANGELOG.md?raw";
import readmeEn from "../../README.md?raw";
import readmePt from "../../README.pt-BR.md?raw";
import i18n, { type Language } from "@/lib/i18n";
import { Cs2CloseGuard } from "@/components/games/cs2-bench-dialogs";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import { formatToolRun } from "@/lib/format";
import { localizedNotes } from "@/lib/release-notes";
import type { ActionResult, AntiCheatStatus, DualBootInfo, RestorePointResult, TweakInfo } from "@/lib/types";
import { useSettings } from "@/stores/settings";
import { useToolRuns } from "@/stores/tool-runs";
import { useUpdater } from "@/stores/updater";
import { useNavigation } from "@/stores/navigation";
import {
  actionResult,
  actionTweak,
  antiCheatStatus,
  conflict,
  dangerousTweak,
  dualBootInfo,
  tweak,
} from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith, type TauriMocks } from "@/test/tauri";
import OptimizationsPage from "./OptimizationsPage";
import RepairPage from "./RepairPage";

it.each([
  [
    "en",
    "You can undo the tweaks you turn on or off.",
    "revert supported changes from Restore",
    readmeEn,
    "Each tweak you turn on or off",
  ],
  [
    "pt-BR",
    "Você pode desfazer os ajustes que liga ou desliga.",
    "reverta as alterações compatíveis em Restauração",
    readmePt,
    "Cada ajuste que você liga ou desliga",
  ],
] as const)("limits the undo promise to switchable tweaks in %s", (language, undo, limited, readme, scope) => {
  // O subtítulo não promete mais desfazer; se voltar a prometer, só pode ser a frase limitada.
  const subtitle = i18n
    .getFixedT(language, "optimizations")("subtitle.withCount", { active: 0, total: 1 })
    .replace(undo, "");
  expect.soft(subtitle).not.toMatch(/undo|desfaz/i);
  const firstRelease = changelog.split(/^## /m).find((section) => section.startsWith("[0.1.0]"));
  const notes = localizedNotes(firstRelease, language);
  expect.soft(notes).toContain(limited);
  expect(readme.split("\n").find((line) => /^- .*"Revert(er)? (all|tudo)"/.test(line))).toContain(scope);
});

/** `t` of the `optimizations` namespace in the current language (read after rendering). */
const opt = i18n.getFixedT(null, "optimizations");

// Names and descriptions come translated from Rust: in fixtures any text works.
const gameMode = tweak({ id: "game-mode", name: "Game Mode", categories: ["gaming"], applied: true });
const nagle = tweak({
  id: "nagle",
  name: "Disable Nagle",
  description: "Lower ping in online games.",
  categories: ["network"],
  requiresRestart: true,
});
const delivery = tweak({
  id: "delivery-opt",
  name: "Otimização de entrega",
  description: "Peer-to-peer Windows Update.",
  categories: ["privacy"],
  recommended: false,
});
const hvci = dangerousTweak({ id: "core-isolation", name: "Turn off Memory Integrity" });
const flushDns = actionTweak({ id: "flush-dns", name: "Flush DNS cache" });

const CATALOG = [gameMode, nagle, delivery, hvci, flushDns];

/** Restore point result as the backend sends it. */
const restorePoint = (overrides: Partial<RestorePointResult> = {}): RestorePointResult => ({
  ok: true,
  message: "Restore point created.",
  protectionOff: false,
  ...overrides,
});

/**
 * Fake backend with a mutable tweak list: `set_tweak` changes it and `list_tweaks` (refetched after every
 * change) returns it, like the real one. Anti-cheat status is refetched after touching Memory Integrity.
 */
function mockBackend(tweaks: TweakInfo[], mocks: TauriMocks = {}) {
  let list = tweaks.map((item) => ({ ...item }));
  return mockTauri({
    list_tweaks: () => list,
    set_tweak: ({ id, enabled }) => {
      list = list.map((item) => (item.id === id ? { ...item, applied: enabled } : item));
      return list.find((item) => item.id === id)!;
    },
    run_action: actionResult({ message: "DNS cache flushed." }),
    restore_create_point: restorePoint(),
    anticheat_status: antiCheatStatus(),
    ...mocks,
  });
}

interface PageOptions {
  language?: Language;
  tweaks?: TweakInfo[];
  dualboot?: DualBootInfo;
  anticheat?: AntiCheatStatus;
}

/** Renders the screen with what the boot prefetch leaves in the cache (tweaks, dual boot, anti-cheats). */
function renderPage({ language = "en", tweaks = CATALOG, dualboot, anticheat }: PageOptions = {}) {
  return renderWithProviders(<OptimizationsPage />, {
    language,
    queryData: { tweaks, dualboot: dualboot ?? dualBootInfo(), anticheat: anticheat ?? antiCheatStatus() },
  });
}

const tab = (key: "toggle" | "action") =>
  screen.getByRole("tab", { name: (name) => name.startsWith(opt(`tabs.${key}`)) });
const sectionHeadings = () => screen.queryAllByRole("heading", { level: 2 }).map((h) => h.textContent);
const sectionOf = (label: string) => screen.getByRole("heading", { level: 2, name: label }).closest("section")!;
const confirmDialog = () => screen.findByRole("alertdialog");
const searchBox = () => screen.getByRole("searchbox", { name: opt("search.label") });

describe.each(TEST_LANGUAGES)("OptimizationsPage (%s)", (language) => {
  it("filters disabled toggles alongside the search and keeps tools available", async () => {
    mockBackend(CATALOG);
    const { user } = renderPage({ language });
    const disabledOnly = () => screen.getByRole("switch", { name: opt("filter.disabledOnly") });

    expect(screen.getByText(gameMode.name)).toBeVisible();
    await user.click(disabledOnly());
    expect(screen.queryByText(gameMode.name)).not.toBeInTheDocument();
    expect(screen.getByText(nagle.name)).toBeVisible();

    await user.type(searchBox(), "Nagle");
    await waitFor(() => expect(screen.queryByText(delivery.name)).not.toBeInTheDocument());
    expect(screen.getByText(nagle.name)).toBeVisible();
    await user.clear(searchBox());
    await user.click(tab("action"));
    expect(screen.queryByRole("switch", { name: opt("filter.disabledOnly") })).not.toBeInTheDocument();
    expect(screen.getByText(flushDns.name)).toBeVisible();
    await user.click(tab("toggle"));
    expect(disabledOnly()).toBeChecked();
    await user.click(disabledOnly());
    expect(screen.getByText(gameMode.name)).toBeVisible();
  });

  describe("rendering", () => {
    it("shows the tweaks grouped by section with the count of active ones", () => {
      renderPage({ language });

      expect(screen.getByRole("heading", { level: 1, name: opt("title") })).toBeInTheDocument();
      expect(screen.getByText(opt("subtitle.withCount", { active: 1, total: 4 }))).toBeInTheDocument();
      expect(tab("toggle")).toHaveAttribute("aria-selected", "true");
      expect(tab("toggle")).toHaveTextContent("4");
      expect(tab("action")).toHaveTextContent("1");

      // Sections in the order of TWEAK_SECTIONS, only the ones with tweaks.
      expect(sectionHeadings()).toEqual([
        opt("sections.gaming.label"),
        opt("sections.performance.label"),
        opt("sections.network.label"),
        opt("sections.privacy.label"),
      ]);
      expect(within(sectionOf(opt("sections.gaming.label"))).getByRole("switch", { name: "Game Mode" })).toBeChecked();
      expect(
        within(sectionOf(opt("sections.network.label"))).getByRole("switch", { name: "Disable Nagle" }),
      ).not.toBeChecked();
      // Tools are in the other tab.
      expect(screen.queryByText("Flush DNS cache")).not.toBeInTheDocument();
    });

    // Regression: going back to Adjustments mounted every row again (~90 ms with 60 tweaks).
    it("keeps the rows of an opened tab mounted", async () => {
      const { user } = renderPage({ language });
      const toggle = screen.getByRole("switch", { name: "Game Mode" });

      await user.click(tab("action"));
      expect(screen.queryByRole("switch", { name: "Game Mode" })).not.toBeInTheDocument();
      await user.click(tab("toggle"));

      expect(screen.getByRole("switch", { name: "Game Mode" })).toBe(toggle);
    });

    it("switches to the Tools tab", async () => {
      const { user } = renderPage({ language });

      await user.click(tab("action"));

      expect(tab("action")).toHaveAttribute("aria-selected", "true");
      expect(screen.queryByText(opt("subtitle.withCount", { active: 1, total: 4 }))).not.toBeInTheDocument();
      expect(sectionHeadings()).toEqual([opt("sections.network.label")]);
      expect(screen.getByRole("button", { name: opt("row.run") })).toBeInTheDocument();
      expect(screen.queryByRole("switch")).not.toBeInTheDocument();
    });

    it("puts the partition tweaks in a Dual boot section that says what was found", () => {
      const fastStartup = tweak({ id: "fast-startup", name: "Turn off Fast Startup", categories: ["performance"] });
      const dualboot = dualBootInfo({
        detected: true,
        systems: [{ kind: "linux", name: "Ubuntu", locations: ["Disk 1"] }],
      });
      renderPage({ language, tweaks: [fastStartup, gameMode], dualboot });

      expect(sectionHeadings()).toEqual([opt("sections.dualboot.label"), opt("sections.gaming.label")]);
      const section = sectionOf(opt("sections.dualboot.label"));
      expect(
        within(section).getByText(opt("dualBoot.foundIn", { name: "Ubuntu", locations: "Disk 1" })),
      ).toBeInTheDocument();
      expect(within(section).getByRole("switch", { name: "Turn off Fast Startup" })).toBeInTheDocument();
    });
  });

  describe("search", () => {
    it("ignores accents and letter case", async () => {
      const { user } = renderPage({ language });

      await user.type(searchBox(), "OTIMIZACAO");

      await waitFor(() => expect(screen.queryByRole("switch", { name: "Game Mode" })).not.toBeInTheDocument());
      expect(screen.getByRole("switch", { name: "Otimização de entrega" })).toBeInTheDocument();
      expect(sectionHeadings()).toEqual([opt("sections.privacy.label")]);
    });

    it("also searches the description", async () => {
      const { user } = renderPage({ language });

      await user.type(searchBox(), "ping");

      await waitFor(() => expect(within(screen.getByRole("tabpanel")).getAllByRole("switch")).toHaveLength(1));
      expect(screen.getByRole("switch", { name: "Disable Nagle" })).toBeInTheDocument();
    });

    it("shows an empty state with the query and clears the search", async () => {
      const { user } = renderPage({ language });

      await user.type(searchBox(), "  xyz  ");

      expect(await screen.findByText(opt("empty.noMatch", { query: "xyz" }))).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: opt("empty.clearSearch") }));
      expect(searchBox()).toHaveValue("");
      expect(await screen.findByRole("switch", { name: "Game Mode" })).toBeInTheDocument();
    });
  });

  describe("query states", () => {
    it("says the tab is empty when it has no tweaks", async () => {
      const { user } = renderPage({ language, tweaks: [gameMode] });

      await user.click(tab("action"));

      expect(screen.getByText(opt("empty.noneInTab"))).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: opt("empty.clearSearch") })).not.toBeInTheDocument();
    });

    it("shows the backend error and retries", async () => {
      const tauri = mockTauri({ list_tweaks: rejectWith("Access denied (backend message)") });
      const { user } = renderWithProviders(<OptimizationsPage />, {
        language,
        queryData: { dualboot: dualBootInfo(), anticheat: antiCheatStatus() },
      });

      expect(await screen.findByText(opt("empty.loadFailed"))).toBeInTheDocument();
      expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();

      tauri.on("list_tweaks", [gameMode]);
      await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));

      expect(await screen.findByRole("switch", { name: "Game Mode" })).toBeChecked();
      expect(screen.queryByText(opt("empty.loadFailed"))).not.toBeInTheDocument();
    });

    it("shows neither rows nor an empty state while the list is loading", async () => {
      const finish = deferred<TweakInfo[]>();
      mockTauri({ list_tweaks: () => finish.promise });
      renderWithProviders(<OptimizationsPage />, {
        language,
        queryData: { dualboot: dualBootInfo(), anticheat: antiCheatStatus() },
      });

      expect(screen.queryByRole("switch")).not.toBeInTheDocument();
      expect(screen.queryByText(opt("empty.noneInTab"))).not.toBeInTheDocument();
      expect(screen.queryByText(opt("empty.loadFailed"))).not.toBeInTheDocument();

      finish.resolve([gameMode]);
      expect(await screen.findByRole("switch", { name: "Game Mode" })).toBeInTheDocument();
    });
  });

  describe("toggles", () => {
    it("turns a tweak on, shows it busy meanwhile and asks for a restart when needed", async () => {
      let finish!: () => void;
      const tauri = mockBackend(CATALOG);
      tauri.on(
        "set_tweak",
        ({ id, enabled }) =>
          new Promise<TweakInfo>((resolve) => (finish = () => resolve({ ...nagle, id, applied: enabled }))),
      );
      tauri.on(
        "list_tweaks",
        CATALOG.map((item) => (item.id === "nagle" ? { ...item, applied: true } : item)),
      );
      const { user } = renderPage({ language });
      const toggle = screen.getByRole("switch", { name: "Disable Nagle" });

      await user.click(toggle);

      expect(tauri.callsTo("set_tweak")).toEqual([{ id: "nagle", enabled: true }]);
      // Optimistic: on right away, and locked until the backend answers.
      expect(toggle).toBeChecked();
      expect(toggle).toBeDisabled();
      finish();
      await waitFor(() => expect(toggle).toBeEnabled());
      expect(toggle).toBeChecked();
      expect(await screen.findByText(opt("toast.turnedOn", { name: "Disable Nagle" }))).toBeInTheDocument();
      expect(screen.getByText(opt("toast.restartToApply"))).toBeInTheDocument();
      // Other rows depend on this one: the list is read again. Safe tweaks need no restore point.
      await waitFor(() => expect(tauri.callsTo("list_tweaks")).toHaveLength(1));
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
      expect(screen.getByText(opt("subtitle.withCount", { active: 2, total: 4 }))).toBeInTheDocument();
    });

    it("turns a tweak off without asking", async () => {
      const tauri = mockBackend(CATALOG);
      const { user } = renderPage({ language });

      await user.click(screen.getByRole("switch", { name: "Game Mode" }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "game-mode", enabled: false }]));
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
      await waitFor(() => expect(screen.getByRole("switch", { name: "Game Mode" })).not.toBeChecked());
    });

    it("rolls the switch back and shows the backend error when it fails", async () => {
      const tauri = mockBackend(CATALOG, { set_tweak: rejectWith("Access denied (backend message)") });
      const { user } = renderPage({ language });
      const toggle = screen.getByRole("switch", { name: "Disable Nagle" });

      await user.click(toggle);

      expect(await screen.findByText(opt("toast.failed", { name: "Disable Nagle" }))).toBeInTheDocument();
      expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
      await waitFor(() => expect(toggle).not.toBeChecked());
      expect(toggle).toBeEnabled();
      // The backend may have changed part of the system: the real state is read again.
      await waitFor(() => expect(tauri.callsTo("list_tweaks")).toHaveLength(1));
    });

    it("asks before turning on a tweak that affects programs on this PC", async () => {
      const obs = conflict({ program: "OBS Studio", message: "Recording may stutter.", trigger: "enable" });
      const risky = tweak({ id: "timer", name: "Timer resolution", categories: ["gaming"], conflicts: [obs] });
      const tauri = mockBackend([risky]);
      const { user } = renderPage({ language, tweaks: [risky] });

      await user.click(screen.getByRole("switch", { name: "Timer resolution" }));
      let dialog = await confirmDialog();
      expect(dialog).toHaveAccessibleName(opt("confirm.conflictsTitle"));
      expect(within(dialog).getByText(opt("confirm.whenEnabling", { name: "Timer resolution" }))).toBeInTheDocument();
      expect(within(dialog).getByText("OBS Studio")).toBeInTheDocument();
      expect(within(dialog).getByText("Recording may stutter.", { exact: false })).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("set_tweak")).toEqual([]);
      expect(screen.getByRole("switch", { name: "Timer resolution" })).not.toBeChecked();

      await user.click(screen.getByRole("switch", { name: "Timer resolution" }));
      dialog = await confirmDialog();
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.proceedAnyway") }));
      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "timer", enabled: true }]));
    });

    it("shows a locked tweak disabled with the reason (Memory Integrity with FACEIT AC)", () => {
      const locked = { ...hvci, locked: "FACEIT AC needs Memory Integrity on." };
      renderPage({ language, tweaks: [locked], anticheat: antiCheatStatus({ faceit: true, hvciRunning: true }) });

      expect(screen.getByRole("switch", { name: hvci.name })).toBeDisabled();
      expect(screen.getByText("FACEIT AC needs Memory Integrity on.")).toBeInTheDocument();
      expect(screen.getByText(opt("row.statusLocked"))).toBeInTheDocument();
    });
  });

  describe("dangerous tweaks", () => {
    it("warns about anti-cheats, then creates a restore point before turning on", async () => {
      const tauri = mockBackend(CATALOG);
      const { user } = renderPage({ language });
      const toggle = screen.getByRole("switch", { name: hvci.name });

      // Cancel: nothing runs.
      await user.click(toggle);
      let dialog = await confirmDialog();
      expect(dialog).toHaveAccessibleName(opt("confirm.enableTitle", { name: hvci.name }));
      expect(within(dialog).getByText(hvci.anticheatWarning!, { exact: false })).toHaveTextContent(
        opt("confirm.restorePointNote"),
      );
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("set_tweak")).toEqual([]);
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
      expect(toggle).not.toBeChecked();

      // Confirm: restore point first, then the tweak.
      await user.click(toggle);
      dialog = await confirmDialog();
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.understandEnable") }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "core-isolation", enabled: true }]));
      expect(tauri.callsTo("restore_create_point")).toEqual([
        { description: opt("restorePoint.description", { name: hvci.name }) },
      ]);
      const order = tauri.calls
        .map((c) => c.cmd)
        .filter((cmd) => cmd === "restore_create_point" || cmd === "set_tweak");
      expect(order).toEqual(["restore_create_point", "set_tweak"]);
      expect(await screen.findByText(opt("restorePoint.created"))).toBeInTheDocument();
    });

    it("skips the warning when confirming dangerous tweaks is off, but still creates the restore point", async () => {
      useSettings.setState({ confirmDangerous: false });
      const tauri = mockBackend(CATALOG);
      const { user } = renderPage({ language });

      await user.click(screen.getByRole("switch", { name: hvci.name }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "core-isolation", enabled: true }]));
      expect(tauri.callsTo("restore_create_point")).toHaveLength(1);
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    });

    it("creates no restore point when that option is off", async () => {
      useSettings.setState({ autoRestorePoint: false });
      const tauri = mockBackend(CATALOG);
      const { user } = renderPage({ language });

      await user.click(screen.getByRole("switch", { name: hvci.name }));
      const dialog = await confirmDialog();
      expect(within(dialog).queryByText(opt("confirm.restorePointNote"), { exact: false })).not.toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.understandEnable") }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toHaveLength(1));
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
    });

    it("changes nothing when the restore point fails", async () => {
      useSettings.setState({ confirmDangerous: false });
      const tauri = mockBackend(CATALOG, {
        restore_create_point: restorePoint({ ok: false, message: "VSS error (backend message)" }),
      });
      const { user } = renderPage({ language });
      const toggle = screen.getByRole("switch", { name: hvci.name });

      await user.click(toggle);

      expect(await screen.findByText(opt("toast.failed", { name: hvci.name }))).toBeInTheDocument();
      expect(
        screen.getByText(opt("restorePoint.failed", { error: "VSS error (backend message)" })),
      ).toBeInTheDocument();
      expect(tauri.callsTo("set_tweak")).toEqual([]);
      await waitFor(() => expect(toggle).not.toBeChecked());
    });

    it("offers to go on without a restore point when System Protection is off", async () => {
      useSettings.setState({ confirmDangerous: false });
      const tauri = mockBackend(CATALOG, {
        restore_create_point: restorePoint({ ok: false, protectionOff: true, message: "Protection is off on C:." }),
      });
      const { user } = renderPage({ language });

      await user.click(screen.getByRole("switch", { name: hvci.name }));

      const dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
      expect(within(dialog).getByText("Protection is off on C:.")).toBeInTheDocument();
      expect(tauri.callsTo("set_tweak")).toEqual([]);
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.enableWithoutPoint") }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "core-isolation", enabled: true }]));
      expect(tauri.callsTo("restore_create_point")).toHaveLength(1);
    });

    it("hides dangerous tweaks when the setting says so, unless they are on", () => {
      useSettings.setState({ showDangerous: false });
      const other = dangerousTweak({ id: "defender-realtime", name: "Turn off Defender", applied: true });
      renderPage({ language, tweaks: [gameMode, hvci, other] });

      expect(screen.queryByRole("switch", { name: hvci.name })).not.toBeInTheDocument();
      // On: still listed so it can be turned off.
      expect(screen.getByRole("switch", { name: "Turn off Defender" })).toBeChecked();
      expect(screen.getByText(opt("risk.dangerous"))).toBeInTheDocument();
    });

    it("turns a dangerous tweak off without warning or restore point", async () => {
      const on = dangerousTweak({ id: "defender-realtime", name: "Turn off Defender", applied: true });
      const tauri = mockBackend([on]);
      const { user } = renderPage({ language, tweaks: [on] });

      await user.click(screen.getByRole("switch", { name: "Turn off Defender" }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "defender-realtime", enabled: false }]));
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    });
  });

  describe("Memory Integrity (HVCI)", () => {
    it("turning off 'Turn off Memory Integrity' sends the user to Windows Security", async () => {
      const on = { ...hvci, applied: true };
      // The backend only opens the Core isolation page: the tweak stays on until the user turns HVCI back on.
      const tauri = mockBackend([on], { set_tweak: ({ id }) => ({ ...on, id, applied: true }) });
      const { user } = renderPage({ language, tweaks: [on] });

      await user.click(screen.getByRole("switch", { name: hvci.name }));
      const dialog = await confirmDialog();
      expect(dialog).toHaveAccessibleName(opt("confirm.hvciTitle"));
      expect(within(dialog).getByText(opt("confirm.hvciBody"))).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.openWindowsSecurity") }));

      await waitFor(() => expect(tauri.callsTo("set_tweak")).toEqual([{ id: "core-isolation", enabled: false }]));
      expect(await screen.findByText(opt("hvci.toastTitle"))).toBeInTheDocument();
      expect(screen.getByText(opt("hvci.toastDescription"))).toBeInTheDocument();
      expect(screen.getByRole("switch", { name: hvci.name })).toBeChecked();
      // The HVCI warning depends on it: anti-cheat status is read again.
      await waitFor(() => expect(tauri.callsTo("anticheat_status")).toHaveLength(1));
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
    });

    it.each([
      ["faceit", { faceit: true }],
      ["vanguard", { vanguard: true }],
      ["both", { faceit: true, vanguard: true }],
    ] as const)("warns that HVCI is off with %s installed and opens Core isolation", async (who, ac) => {
      const tauri = mockTauri({ open_core_isolation_settings: undefined });
      const { user } = renderPage({ language, anticheat: antiCheatStatus({ ...ac, hvciRunning: false }) });

      const notice = screen.getByRole("alert");
      expect(notice).toHaveTextContent(opt(`hvci.off.${who}`));
      await user.click(within(notice).getByRole("button", { name: opt("hvci.openCoreIsolation") }));
      expect(tauri.callsTo("open_core_isolation_settings")).toHaveLength(1);
    });

    it("shows an error when Windows Security cannot be opened", async () => {
      mockTauri({ open_core_isolation_settings: rejectWith("Not found (backend message)") });
      const { user } = renderPage({ language, anticheat: antiCheatStatus({ faceit: true, hvciRunning: false }) });

      await user.click(screen.getByRole("button", { name: opt("hvci.openCoreIsolation") }));

      expect(await screen.findByText(opt("hvci.openFailed"))).toBeInTheDocument();
      expect(screen.getByText("Not found (backend message)")).toBeInTheDocument();
    });

    it("asks for a restart when HVCI is already on but not running yet", () => {
      renderPage({ language, anticheat: antiCheatStatus({ faceit: true, hvciRunning: false, hvciEnabled: true }) });

      expect(screen.getByRole("alert")).toHaveTextContent(opt("hvci.pendingRestart.faceit"));
      expect(screen.queryByRole("button", { name: opt("hvci.openCoreIsolation") })).not.toBeInTheDocument();
    });

    it.each([
      ["no anti-cheat that needs it", antiCheatStatus({ hvciRunning: false })],
      ["HVCI running", antiCheatStatus({ faceit: true, hvciRunning: true })],
      ["HVCI state unknown", antiCheatStatus({ faceit: true, hvciRunning: null })],
    ])("shows no HVCI warning with %s", (_case, anticheat) => {
      renderPage({ language, anticheat });
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    });
  });

  describe("tools", () => {
    it("runs a tool and shows the backend's message", async () => {
      const tauri = mockBackend(CATALOG);
      const { user } = renderPage({ language });
      await user.click(tab("action"));

      await user.click(screen.getByRole("button", { name: opt("row.run") }));

      expect(tauri.callsTo("run_action")).toEqual([{ id: "flush-dns" }]);
      // Success toast: the tool's name with the backend's message.
      expect(await screen.findByText("DNS cache flushed.")).toBeInTheDocument();
      expect(screen.getAllByText("Flush DNS cache")).toHaveLength(2);
      // Tools can make other items "already done": the list is read again.
      await waitFor(() => expect(tauri.callsTo("list_tweaks")).toHaveLength(1));
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
    });

    it("shows a failed result and a backend error", async () => {
      const tauri = mockBackend(CATALOG, { run_action: actionResult({ ok: false, message: "DNS client is off." }) });
      const { user } = renderPage({ language });
      await user.click(tab("action"));

      await user.click(screen.getByRole("button", { name: opt("row.run") }));
      expect(await screen.findByText("DNS client is off.")).toBeInTheDocument();
      expect(useToolRuns.getState().runs["flush-dns"]?.outcome).toBe("failed");

      tauri.on("run_action", rejectWith("Access denied (backend message)"));
      await user.click(await screen.findByRole("button", { name: opt("row.run") }));
      expect(await screen.findByText(opt("toast.failed", { name: "Flush DNS cache" }))).toBeInTheDocument();
      expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
      expect(await screen.findByRole("button", { name: opt("row.run") })).toBeEnabled();
    });

    it("shows Disk Cleanup's opening time with a stable button footprint while pending", async () => {
      const finish = deferred<ActionResult>();
      const cleanup = actionTweak({ id: "disk-cleanup", name: "Disk Cleanup" });
      mockBackend([cleanup], { run_action: () => finish.promise });
      const { user } = renderPage({ language, tweaks: [cleanup] });
      await user.click(tab("action"));
      const button = screen.getByRole("button", { name: opt("row.run") });
      const running = within(button).getByText(opt("row.running"));
      expect(running).toHaveClass("invisible", "col-start-1", "row-start-1");
      expect(button).toHaveClass("grid");
      expect(button).not.toHaveClass("w-24");

      await user.click(button);
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(await screen.findByRole("button", { name: opt("row.running") })).toBe(button);
      expect(button).toBeDisabled();
      expect(running).not.toHaveClass("invisible");
      expect(within(button).getByText(opt("row.run"))).toHaveClass("invisible", "col-start-1", "row-start-1");
      expect(useToolRuns.getState().runs["disk-cleanup"]).toBeUndefined();

      finish.resolve(actionResult({ message: "Disk Cleanup opened." }));
      await screen.findByText("Disk Cleanup opened.");
      const run = useToolRuns.getState().runs["disk-cleanup"];
      expect(run.outcome).toBe("opened");
      expect(within(button.parentElement!).getByText(formatToolRun(run).label)).toBeVisible();
      await user.click(tab("toggle"));
      await user.click(tab("action"));
      expect(screen.getByText(formatToolRun(run).label)).toBeVisible();
    });

    it("always confirms a 'use with caution' tool and explains what it does", async () => {
      const reset = actionTweak({
        id: "network-reset",
        name: "Reset network",
        risk: "caution",
        details: "Removes every network adapter and reinstalls it.",
      });
      const tauri = mockBackend([reset]);
      const { user } = renderPage({ language, tweaks: [reset] });
      await user.click(tab("action"));

      await user.click(screen.getByRole("button", { name: opt("row.run") }));
      let dialog = await confirmDialog();
      expect(dialog).toHaveAccessibleName(opt("confirm.runTitle", { name: "Reset network" }));
      expect(within(dialog).getByText(opt("confirm.cautionLabel"))).toBeInTheDocument();
      expect(within(dialog).getByText(reset.details, { exact: false })).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("run_action")).toEqual([]);

      await user.click(screen.getByRole("button", { name: opt("row.run") }));
      dialog = await confirmDialog();
      await user.click(within(dialog).getByRole("button", { name: opt("confirm.understandRun") }));
      await waitFor(() => expect(tauri.callsTo("run_action")).toEqual([{ id: "network-reset" }]));
    });
  });
});

it("keeps combined system repair guarded through navigation and shows the reported restart requirement", async () => {
  useNavigation.getState().setPage("optimizations");
  const repair = actionTweak({ id: "repair-system", name: "Repair system files" });
  const finish = deferred<ActionResult>();
  const tauri = mockBackend([repair], {
    run_action: ({ progress }) => {
      progress?.onmessage({ stageIndex: 1, stageTotal: 2, stage: "dism" });
      return finish.promise;
    },
    cs2bench_running: false,
    "plugin:window|destroy": undefined,
  });
  const { user, rerender } = renderWithProviders(
    <>
      <OptimizationsPage />
      <SidebarOperationProgress />
      <Cs2CloseGuard />
    </>,
    {
      sidebar: true,
      queryData: { tweaks: [repair], dualboot: dualBootInfo(), anticheat: antiCheatStatus(), isAdmin: true },
    },
  );
  await user.click(tab("action"));
  await user.click(screen.getByRole("button", { name: opt("row.run") }));
  await user.click(within(await confirmDialog()).getByRole("button", { name: opt("confirm.understandRun") }));
  expect(await screen.findByRole("button", { name: opt("row.running") })).toBeDisabled();
  expect(tauri.callsTo("run_action")).toEqual([{ id: "repair-system" }]);
  const label = i18n.t("common:progress.operations.systemRepair");
  expect(await screen.findByRole("progressbar", { name: label }, { timeout: 3_000 })).not.toHaveAttribute(
    "aria-valuenow",
  );

  rerender(
    <>
      <RepairPage />
      <SidebarOperationProgress />
      <Cs2CloseGuard />
    </>,
  );
  expect(screen.getByRole("progressbar", { name: label })).toBeVisible();
  const scan = screen.getByRole("button", { name: i18n.t("repair:actions.dismScan.button") });
  expect(scan).toBeDisabled();
  await tauri.emit("tauri://close-requested", undefined);
  expect(await screen.findByText(i18n.t("repair:result.closeBlocked"))).toBeVisible();
  expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(0);
  let downloadStarted = false;
  await useUpdater.getState().install({
    downloadAndInstall: async () => {
      downloadStarted = true;
    },
  } as unknown as Update);
  expect(downloadStarted).toBe(false);
  expect(useUpdater.getState().error).toBe(i18n.t("layout:update.blockedByRepair"));

  finish.resolve(actionResult({ message: "Both tools completed.", restartRequired: true }));
  const notice = await screen.findByText(`Both tools completed. ${i18n.t("repair:result.restart")}`);
  expect(notice.closest("[data-sonner-toast]")).toHaveAttribute("data-type", "warning");
  expect(useToolRuns.getState().runs["repair-system"]?.outcome).toBe("finished");
  expect(screen.queryByRole("progressbar", { name: label })).not.toBeInTheDocument();
  await waitFor(() => expect(scan).toBeEnabled());
  await tauri.emit("tauri://close-requested", undefined);
  expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(1);
});
