import { act, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { formatBytes, formatPercent, formatUptime } from "@/lib/format";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import i18n from "@/lib/i18n";
import { USAGE_REFRESH_MS } from "@/lib/queries";
import { BACKUPS_TARGET_ID, type ApplyReport, type TweakConflict, type TweakInfo } from "@/lib/types";
import { useCleanupStore } from "@/stores/cleanup";
import { useNavigation, type PageId } from "@/stores/navigation";
import {
  actionTweak,
  applyReport,
  cleanupTarget,
  dangerousTweak,
  dualBootInfo,
  GIB,
  MIB,
  hardwareCheck,
  hardwareReport,
  systemInfo,
  systemUsage,
  tweak,
} from "@/test/fixtures";
import { pending, deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import DashboardPage from "./DashboardPage";

const conflict = (overrides: Partial<TweakConflict> = {}): TweakConflict => ({
  program: "WhatsApp",
  message: "Stops receiving messages in the background.",
  trigger: "enable",
  severity: "warning",
  ...overrides,
});

/**
 * Every case "Optimize now" has to tell apart. Toggles: 9 (1 on). Candidates: game_mode, hags, mouse_accel.
 * Left out and counted as "skipped": background_apps (warning when enabling). The rest never shows up.
 */
function quickTweaks(): TweakInfo[] {
  return [
    tweak({ id: "game_mode", name: "Game Mode" }),
    // Conflict only informative: still applied.
    tweak({ id: "hags", name: "Hardware-accelerated GPU scheduling", conflicts: [conflict({ severity: "info" })] }),
    // Warning only when turning it OFF: turning it on is fine.
    tweak({ id: "mouse_accel", name: "Turn off mouse acceleration", conflicts: [conflict({ trigger: "disable" })] }),
    tweak({ id: "background_apps", name: "Turn off background apps", conflicts: [conflict()] }),
    tweak({ id: "power_plan", name: "Ultimate Performance plan", applied: true }),
    tweak({ id: "nagle", name: "Turn off Nagle's algorithm", recommended: false }),
    tweak({ id: "timer", name: "Timer resolution", risk: "caution" }),
    dangerousTweak({ recommended: true }),
    tweak({ id: "locked_one", name: "Locked tweak", locked: "FACEIT AC is installed" }),
    actionTweak({ recommended: true }),
  ];
}
const CANDIDATES = ["game_mode", "hags", "mouse_accel"];
const NOT_OFFERED = [
  "Turn off background apps",
  "Ultimate Performance plan",
  "Turn off Nagle's algorithm",
  "Timer resolution",
  "Turn off Memory Integrity",
  "Locked tweak",
  "Flush DNS cache",
];

/** What the boot prefetch leaves in the cache for the Dashboard. */
function bootData() {
  return {
    tweaks: quickTweaks(),
    systemInfo: systemInfo(),
    systemUsage: systemUsage(),
    dualboot: dualBootInfo(),
    hardware: hardwareReport(),
  };
}

/**
 * The usage query is always stale (staleTime 0): mounting the Dashboard reads it again, and it polls while
 * the Dashboard is visible. Every test needs `system_usage`.
 */
function mockDashboard(mocks: Parameters<typeof mockTauri>[0] = {}) {
  return mockTauri({ system_usage: systemUsage(), ...mocks });
}

const startsWith = (text: string) => (name: string) => name.startsWith(text);
const containing = (text: string) => (name: string) => name.includes(text);
/** Element whose whole text is `text` (texts split across tags, e.g. `<Trans>` with `<strong>`). */
const exactText = (text: string) => (_: string, el: Element | null) =>
  el?.textContent === text && [...(el?.children ?? [])].every((child) => child.textContent !== text);
const stripTags = (text: string) => text.replace(/<\/?\w+>/g, "");

const optimizeButton = () => screen.getByRole("button", { name: i18n.t("dashboard:quick.optimizeNow") });

async function openConfirm(user: ReturnType<typeof renderWithProviders>["user"]) {
  await user.click(optimizeButton());
  return screen.findByRole("alertdialog", { name: i18n.t("dashboard:quick.confirm.title", { count: 3 }) });
}

describe.each(TEST_LANGUAGES)("DashboardPage (%s)", (language) => {
  it("previews three recommended tweaks and the cached amount the selected cleanup can free", () => {
    const tauri = mockDashboard({ cleanup_scan: pending });
    useCleanupStore.getState().setSelected("custom", true);
    renderWithProviders(<DashboardPage />, {
      language,
      queryData: {
        ...bootData(),
        tweaks: [...quickTweaks(), tweak({ id: "extra", name: "Fourth recommendation" })],
        cleanupTargets: [
          cleanupTarget(),
          cleanupTarget({ id: "custom", sizeBytes: 8 * MIB, defaultSelected: false }),
          cleanupTarget({ id: "unselected", defaultSelected: false }),
          cleanupTarget({ id: BACKUPS_TARGET_ID }),
        ],
      },
    });

    for (const name of ["Game Mode", "Hardware-accelerated GPU scheduling", "Turn off mouse acceleration", "+1"]) {
      expect(screen.getByText(name)).toBeVisible();
    }
    expect(screen.queryByText("Fourth recommendation")).not.toBeInTheDocument();
    expect(screen.queryByText("Turn off background apps")).not.toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:shortcuts.reclaimable", { size: formatBytes(520 * MIB) }))).toBeVisible();
    expect(tauri.callsTo("cleanup_scan")).toEqual([]);
  });

  it("omits the cleanup estimate without cached results and never starts a scan", () => {
    const tauri = mockDashboard({ cleanup_scan: pending });
    renderWithProviders(<DashboardPage />, { language, queryData: bootData() });
    const shortcut = screen.getByRole("button", { name: new RegExp(i18n.t("layout:nav.cleanup")) });
    expect(shortcut).toHaveTextContent(i18n.t("dashboard:shortcuts.cleanup"));
    expect(shortcut.querySelector("[data-slot=item-actions] span")).toBeNull();
    expect(tauri.callsTo("cleanup_scan")).toEqual([]);
  });

  it("renders every section with the boot data", () => {
    mockDashboard();
    renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("dashboard:page.title") })).toBeInTheDocument();
    for (const key of ["usage", "shortcuts", "pc", "storage"] as const) {
      expect(screen.getByRole("heading", { level: 2, name: i18n.t(`dashboard:${key}.title`) })).toBeInTheDocument();
    }
    // Quick optimize: 3 recommended tweaks are off, 1 of the 9 toggles is on.
    expect(
      screen.getByRole("heading", { level: 2, name: i18n.t("dashboard:quick.pending", { count: 3 }) }),
    ).toBeInTheDocument();
    expect(optimizeButton()).toBeEnabled();
    expect(
      screen.getByText(exactText(stripTags(i18n.t("dashboard:quick.activeCount", { active: 1, total: 9 })))),
    ).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: i18n.t("dashboard:quick.active") })).toHaveAttribute(
      "aria-valuenow",
      String((1 / 9) * 100),
    );

    // Your PC.
    expect(screen.getByText("Windows 11 Pro 26100")).toBeInTheDocument();
    expect(screen.getByText("AMD Ryzen 7 5800X3D 8-Core Processor")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:pc.gpu", { count: 1 }))).toBeInTheDocument();
    expect(screen.getByText("NVIDIA GeForce RTX 3070")).toBeInTheDocument();
    expect(screen.getByText(formatBytes(32 * GIB))).toBeInTheDocument();
    expect(screen.getByText("TEST-PC")).toBeInTheDocument();

    // Storage: "C: SSD · System", 400 GB free of 1000 GB, 60% used.
    expect(screen.getByText(`C: ${i18n.t("dashboard:storage.kind.ssd")} · System`)).toBeInTheDocument();
    expect(
      screen.getByText(
        i18n.t("dashboard:storage.free", { free: formatBytes(400 * GIB), total: formatBytes(1000 * GIB) }),
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "60%" })).toBeInTheDocument();
  });

  it("shows the current usage", () => {
    mockDashboard();
    renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    for (const key of ["cpu", "memory", "uptime"] as const) {
      expect(screen.getAllByText(i18n.t(`dashboard:usage.${key}`)).length).toBeGreaterThan(0);
    }
    expect(screen.getByText(formatPercent(12))).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: formatPercent(12) })).toHaveAttribute("aria-valuenow", "12");
    expect(screen.getByText(i18n.t("dashboard:usage.cpuHint", { cores: 8, threads: 16 }))).toBeInTheDocument();
    // 10 of 32 GB = 31%.
    expect(screen.getByText(formatPercent((10 / 32) * 100))).toBeInTheDocument();
    expect(
      screen.getByText(
        i18n.t("dashboard:usage.memoryHint", { used: formatBytes(10 * GIB), total: formatBytes(32 * GIB) }),
      ),
    ).toBeInTheDocument();
    expect(screen.getByText(formatUptime(3 * 3600 + 25 * 60))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:usage.processes", { count: 214 }))).toBeInTheDocument();
  });

  it("shows a dash and an indeterminate bar while the first CPU reading is not in", () => {
    mockDashboard({ system_usage: systemUsage({ cpuPercent: null }) });
    renderWithProviders(<DashboardPage />, {
      language,
      queryData: { ...bootData(), systemUsage: systemUsage({ cpuPercent: null }) },
    });

    const cpuBar = screen.getByRole("progressbar", { name: i18n.t("common:status.measuring") });
    expect(cpuBar).not.toHaveAttribute("aria-valuenow");
    expect(screen.getAllByText("—").length).toBeGreaterThan(0);
  });

  it("applies only the recommended tweaks that are off and safe to turn on", async () => {
    const tauri = mockDashboard({
      apply_tweaks: applyReport({ applied: CANDIDATES }),
      list_tweaks: quickTweaks().map((tw) => (CANDIDATES.includes(tw.id) ? { ...tw, applied: true } : tw)),
    });
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const dialog = await openConfirm(user);
    // Lists exactly the candidates and says how many were left out because of a conflict.
    const items = within(dialog)
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(items).toEqual(["Game Mode", "Hardware-accelerated GPU scheduling", "Turn off mouse acceleration"]);
    for (const name of NOT_OFFERED) expect(within(dialog).queryByText(name)).not.toBeInTheDocument();
    expect(within(dialog).getByText(i18n.t("dashboard:quick.confirm.skipped", { count: 1 }))).toBeInTheDocument();
    expect(within(dialog).getByText(i18n.t("dashboard:quick.confirm.description"))).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.apply") }));

    await waitFor(() =>
      expect(tauri.callsTo("apply_tweaks")).toEqual([
        { changes: CANDIDATES.map((id) => ({ id, enabled: true })), actions: [] },
      ]),
    );
    expect(await screen.findByText(i18n.t("dashboard:quick.toast.success", { count: 3 }))).toBeInTheDocument();
    // After applying the batch, the conflicting tweak still needs review.
    await waitFor(() => expect(tauri.callsTo("list_tweaks")).toHaveLength(1));
    expect(
      await screen.findByRole("heading", { level: 2, name: i18n.t("dashboard:quick.review") }),
    ).toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:quick.confirm.skipped", { count: 1 }))).toBeVisible();
    expect(screen.getByRole("button", { name: i18n.t("dashboard:quick.optimizeNow") })).toBeDisabled();
    expect(
      screen.getByText(exactText(stripTags(i18n.t("dashboard:quick.activeCount", { active: 4, total: 9 })))),
    ).toBeInTheDocument();
  });

  it("does nothing when the confirmation is cancelled", async () => {
    const tauri = mockDashboard();
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const dialog = await openConfirm(user);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    expect(optimizeButton()).toBeEnabled();
  });

  it("asks to restart when an applied tweak needs it", async () => {
    mockDashboard({
      apply_tweaks: applyReport({ applied: CANDIDATES, restartRequired: true }),
      list_tweaks: quickTweaks(),
    });
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const dialog = await openConfirm(user);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.apply") }));

    const text = `${i18n.t("dashboard:quick.toast.success", { count: 3 })} ${i18n.t("dashboard:quick.toast.restart")}`;
    expect(await screen.findByText(text)).toBeInTheDocument();
  });

  it("lists what failed when only part of the tweaks could be applied", async () => {
    const failed: ApplyReport["failed"] = [
      { id: "a", name: "Tweak A", error: "Access denied" },
      { id: "b", name: "Tweak B", error: "Key not found" },
      { id: "c", name: "Tweak C", error: "Timeout" },
      { id: "d", name: "Tweak D", error: "Busy" },
      { id: "e", name: "Tweak E", error: "Busy" },
    ];
    mockDashboard({ apply_tweaks: applyReport({ applied: ["game_mode"], failed }), list_tweaks: quickTweaks() });
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const dialog = await openConfirm(user);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.apply") }));

    const applied = i18n.t("dashboard:quick.toast.applied", { count: 1 });
    expect(
      await screen.findByText(i18n.t("dashboard:quick.toast.partial", { applied, failed: 5 })),
    ).toBeInTheDocument();
    // The first three failures, then "and 2 more".
    expect(screen.getByText("Tweak A: Access denied")).toBeInTheDocument();
    expect(screen.getByText("Tweak C: Timeout")).toBeInTheDocument();
    expect(screen.queryByText("Tweak D: Busy")).not.toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:quick.toast.more", { count: 2 }))).toBeInTheDocument();
  });

  it("shows the backend error when quick optimize fails and lets the user try again", async () => {
    const tauri = mockDashboard({
      apply_tweaks: rejectWith("Access denied (backend message)"),
      list_tweaks: quickTweaks(),
    });
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const dialog = await openConfirm(user);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.apply") }));

    expect(await screen.findByText(i18n.t("dashboard:quick.toast.failed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
    await waitFor(() => expect(optimizeButton()).toBeEnabled());
    expect(tauri.callsTo("apply_tweaks")).toHaveLength(1);
  });

  it("disables the button while applying", async () => {
    const finish = deferred<ApplyReport>();
    mockDashboard({
      apply_tweaks: () => finish.promise,
      list_tweaks: quickTweaks(),
    });
    const { user } = renderWithProviders(
      <>
        <DashboardPage />
        <SidebarOperationProgress />
      </>,
      { language, sidebar: true, queryData: bootData() },
    );

    const dialog = await openConfirm(user);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.apply") }));

    const busy = await screen.findByRole("button", { name: containing(i18n.t("dashboard:quick.applying")) });
    expect(busy).toBeDisabled();
    expect(
      await screen.findByRole(
        "progressbar",
        {
          name: i18n.t("common:progress.operations.applyTweaks"),
        },
        { timeout: 3_000 },
      ),
    ).toBeVisible();
    await act(async () => finish.resolve(applyReport({ applied: CANDIDATES })));
    expect(await screen.findByText(i18n.t("dashboard:quick.toast.success", { count: 3 }))).toBeInTheDocument();
  });

  it("says everything is done when no recommended tweak is left to apply and hides the optimize button", () => {
    mockDashboard();
    const tweaks = [tweak({ applied: true }), tweak({ id: "other", recommended: false })];
    renderWithProviders(<DashboardPage />, { language, queryData: { ...bootData(), tweaks } });

    expect(screen.getByRole("heading", { level: 2, name: i18n.t("dashboard:quick.allDone") })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("dashboard:quick.optimizeNow") })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("dashboard:quick.viewTweaks") })).toBeEnabled();
    expect(
      screen.getByText(exactText(stripTags(i18n.t("dashboard:quick.activeCount", { active: 1, total: 2 })))),
    ).toBeInTheDocument();
  });

  it("shows that the tweaks are still being checked while they load", () => {
    mockDashboard({ list_tweaks: pending });
    const { tweaks: _, ...rest } = bootData();
    renderWithProviders(<DashboardPage />, { language, queryData: rest });

    expect(screen.getByRole("heading", { level: 2, name: i18n.t("dashboard:quick.checking") })).toBeInTheDocument();
    expect(optimizeButton()).toBeDisabled();
    expect(
      screen.getByText(exactText(stripTags(i18n.t("dashboard:quick.activeCount", { active: "—", total: "—" })))),
    ).toBeInTheDocument();
  });

  // Regression: when list_tweaks failed, the Dashboard said "Checking optimizations…" forever.
  it("shows the backend error when the tweaks cannot be read", async () => {
    mockDashboard({ list_tweaks: rejectWith("Registry unavailable (backend message)") });
    const { tweaks: _, ...rest } = bootData();
    renderWithProviders(<DashboardPage />, { language, queryData: rest });

    expect(
      await screen.findByRole("heading", { level: 2, name: i18n.t("dashboard:quick.loadFailed") }),
    ).toBeInTheDocument();
    expect(screen.getByText("Registry unavailable (backend message)")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: i18n.t("dashboard:quick.checking") })).not.toBeInTheDocument();
    expect(optimizeButton()).toBeDisabled();
  });

  it.each<[string, PageId]>([
    ["profiles", "profiles"],
    ["cleanup", "cleanup"],
    ["deepscan", "deepscan"],
    ["hardware", "hardware"],
  ])("opens the %s screen from its shortcut", async (id, page) => {
    mockDashboard();
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    const row = screen.getByRole("button", { name: startsWith(i18n.t(`layout:nav.${id}` as "layout:nav.cleanup")) });
    expect(row).toHaveTextContent(i18n.t(`dashboard:shortcuts.${id}` as "dashboard:shortcuts.cleanup"));
    await user.click(row);
    expect(useNavigation.getState().page).toBe(page);
  });

  it("opens Optimizations from “See tweaks”", async () => {
    mockDashboard();
    const { user } = renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    await user.click(screen.getByRole("button", { name: i18n.t("dashboard:quick.viewTweaks") }));
    expect(useNavigation.getState().page).toBe("optimizations");
  });

  it("counts the hardware improvements on the Hardware shortcut", () => {
    mockDashboard();
    const hardware = hardwareReport({
      checks: [
        hardwareCheck({ id: "xmp", status: "improve" }),
        hardwareCheck({ id: "rebar", status: "improve" }),
        hardwareCheck({ id: "hz", status: "ok" }),
        hardwareCheck({ id: "tip", status: "tip" }),
      ],
    });
    renderWithProviders(<DashboardPage />, { language, queryData: { ...bootData(), hardware } });

    const row = screen.getByRole("button", { name: startsWith(i18n.t("layout:nav.hardware")) });
    expect(within(row).getByText(i18n.t("dashboard:shortcuts.improvements", { count: 2 }))).toBeInTheDocument();
  });

  it("says the hardware is all good when there is nothing to improve", () => {
    mockDashboard();
    const hardware = hardwareReport({ checks: [hardwareCheck({ status: "ok" })] });
    renderWithProviders(<DashboardPage />, { language, queryData: { ...bootData(), hardware } });

    const row = screen.getByRole("button", { name: startsWith(i18n.t("layout:nav.hardware")) });
    expect(within(row).getByText(i18n.t("dashboard:shortcuts.allGood"))).toBeInTheDocument();
  });

  it("makes no hardware claim while the hardware scan is running", () => {
    mockDashboard({ hardware_scan: pending });
    const { hardware: _, ...rest } = bootData();
    renderWithProviders(<DashboardPage />, { language, queryData: rest });

    const row = screen.getByRole("button", { name: startsWith(i18n.t("layout:nav.hardware")) });
    expect(row).toHaveAccessibleName(`${i18n.t("layout:nav.hardware")} ${i18n.t("dashboard:shortcuts.hardware")}`);
  });

  it("lists the other systems found in dual boot", () => {
    mockDashboard();
    const dualboot = dualBootInfo({
      detected: true,
      systems: [
        { kind: "linux", name: "Ubuntu", locations: ["Disk 0"] },
        { kind: "windows", name: "Windows (D:)", locations: ["Disk 1"] },
      ],
    });
    renderWithProviders(<DashboardPage />, { language, queryData: { ...bootData(), dualboot } });

    expect(screen.getByText(i18n.t("dashboard:pc.dualboot"))).toBeInTheDocument();
    expect(screen.getByText("Ubuntu · Windows (D:)")).toBeInTheDocument();
  });

  it("says no other system was found in dual boot", () => {
    mockDashboard();
    renderWithProviders(<DashboardPage />, { language, queryData: bootData() });

    expect(screen.getByText(i18n.t("dashboard:pc.dualboot"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("dashboard:pc.none"))).toBeInTheDocument();
  });

  it("hides the dual boot row when the partitions could not be read", () => {
    mockDashboard();
    renderWithProviders(<DashboardPage />, {
      language,
      queryData: { ...bootData(), dualboot: dualBootInfo({ scanned: false }) },
    });
    expect(screen.queryByText(i18n.t("dashboard:pc.dualboot"))).not.toBeInTheDocument();
  });

  it("names every graphics card and every drive", () => {
    mockDashboard();
    const info = systemInfo({
      gpuNames: ["AMD Radeon(TM) Graphics", "NVIDIA GeForce RTX 4060 Laptop GPU"],
      disks: [
        { name: "", mount: "C:\\", totalBytes: 500 * GIB, availableBytes: 25 * GIB, kind: "hdd" },
        { name: "Games", mount: "D:\\", totalBytes: 2000 * GIB, availableBytes: 1000 * GIB, kind: "unknown" },
      ],
    });
    renderWithProviders(<DashboardPage />, { language, queryData: { ...bootData(), systemInfo: info } });

    expect(screen.getByText(i18n.t("dashboard:pc.gpu", { count: 2 }))).toBeInTheDocument();
    expect(screen.getByText("AMD Radeon(TM) Graphics · NVIDIA GeForce RTX 4060 Laptop GPU")).toBeInTheDocument();
    // No name: no " · ". Unknown kind: no label.
    expect(screen.getByText(`C: ${i18n.t("dashboard:storage.kind.hdd")}`)).toBeInTheDocument();
    expect(screen.getByText("D: · Games")).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "95%" })).toBeInTheDocument();
    expect(screen.getByText(formatPercent(95))).toBeInTheDocument();
  });

  it("says no drive was found when the system lists none", () => {
    mockDashboard();
    renderWithProviders(<DashboardPage />, {
      language,
      queryData: { ...bootData(), systemInfo: systemInfo({ disks: [], gpuNames: [] }) },
    });

    expect(screen.getByText(i18n.t("dashboard:storage.empty"))).toBeInTheDocument();
    // No GPU detected: singular title and a dash.
    expect(screen.getByText(i18n.t("dashboard:pc.gpu", { count: 1 }))).toBeInTheDocument();
  });

  // Regression: a plain space collapses to height 0, so the usage strip jumped when the first reading arrived.
  // Regression: the dual boot row only appeared with the detection, pushing Storage down on the first screen.
  it("keeps the space of the usage hints and of the dual boot row while they load", () => {
    mockDashboard({ system_usage: pending, system_info: pending, dualboot_info: pending });
    const { systemInfo: _i, systemUsage: _u, dualboot: _d, ...rest } = bootData();
    renderWithProviders(<DashboardPage />, { language, queryData: rest });

    for (const key of ["cpu", "memory", "uptime"] as const) {
      const stat = screen.getByText(i18n.t(`dashboard:usage.${key}`), { selector: "span" }).parentElement!;
      expect(stat.lastElementChild!.textContent).toBe("\u00a0");
    }
    expect(screen.getByText(i18n.t("dashboard:pc.dualboot"))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("dashboard:pc.none"))).not.toBeInTheDocument();
  });

  // Regression: while the system info was still loading (first screen at boot), Storage said "No drives found".
  it("does not claim there are no drives while the system info is loading", () => {
    mockDashboard({ system_info: pending });
    const { systemInfo: _, ...rest } = bootData();
    renderWithProviders(<DashboardPage />, { language, queryData: rest });

    expect(screen.queryByText(i18n.t("dashboard:storage.empty"))).not.toBeInTheDocument();
    // Every PC detail is a dash until it arrives.
    expect(screen.queryByText("TEST-PC")).not.toBeInTheDocument();
    expect(screen.getAllByText("—").length).toBeGreaterThanOrEqual(5);
  });
});

describe("DashboardPage usage polling", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("polls the usage only while the Dashboard is visible and reads it again on return", async () => {
    vi.useFakeTimers();
    const tauri = mockDashboard();
    useNavigation.setState({ page: "cleanup" });
    renderWithProviders(<DashboardPage />, { queryData: bootData() });

    // Hidden: only the read on mount, no polling.
    await act(() => vi.advanceTimersByTimeAsync(USAGE_REFRESH_MS * 5));
    expect(tauri.callsTo("system_usage")).toHaveLength(1);

    // Back on the Dashboard: read right away, then every USAGE_REFRESH_MS.
    act(() => useNavigation.getState().setPage("dashboard"));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(tauri.callsTo("system_usage")).toHaveLength(2);
    await act(() => vi.advanceTimersByTimeAsync(USAGE_REFRESH_MS));
    expect(tauri.callsTo("system_usage")).toHaveLength(3);

    // Hidden again: polling stops.
    act(() => useNavigation.getState().setPage("games"));
    await act(() => vi.advanceTimersByTimeAsync(USAGE_REFRESH_MS * 5));
    expect(tauri.callsTo("system_usage")).toHaveLength(3);
  });

  it("reads the CPU again soon when the first reading has no value yet", async () => {
    vi.useFakeTimers();
    const tauri = mockDashboard({ system_usage: systemUsage({ cpuPercent: null }) });
    renderWithProviders(<DashboardPage />, {
      queryData: { ...bootData(), systemUsage: systemUsage({ cpuPercent: null }) },
    });
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(tauri.callsTo("system_usage")).toHaveLength(1);

    // Still no CPU value: next read well before the normal interval.
    tauri.on("system_usage", systemUsage({ cpuPercent: 40 }));
    await act(() => vi.advanceTimersByTimeAsync(300));
    expect(tauri.callsTo("system_usage")).toHaveLength(2);

    // With a value, back to the normal interval (no read in the next second, one by the next interval).
    await act(() => vi.advanceTimersByTimeAsync(1000));
    expect(tauri.callsTo("system_usage")).toHaveLength(2);
    expect(screen.getByText(formatPercent(40))).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(USAGE_REFRESH_MS));
    expect(tauri.callsTo("system_usage")).toHaveLength(3);
  });
});

// Regra do dono: a nota de anti-cheat fica no cartão principal, uma vez, em qualquer estado dele.
describe.each(TEST_LANGUAGES)("nota de anti-cheat do Painel (%s)", (language) => {
  it.each([
    ["com ajustes pendentes", [tweak({ recommended: true, applied: false })]],
    [
      "para revisar",
      [
        tweak({
          recommended: true,
          applied: false,
          conflicts: [{ program: "Xbox", message: "x", severity: "warning", trigger: "enable" }],
        }),
      ],
    ],
    ["em dia", [tweak({ recommended: true, applied: true })]],
    ["ainda verificando", undefined],
  ])("aparece %s", (_, tweaks) => {
    mockTauri({
      list_tweaks: pending,
      system_info: pending,
      system_usage: pending,
      hardware_scan: pending,
      dualboot_info: pending,
    });
    const { container } = renderWithProviders(<DashboardPage />, { language, queryData: tweaks ? { tweaks } : {} });
    const note = screen.getByText(i18n.t("dashboard:quick.antiCheatNote"));

    expect(note.closest("section")).toContainElement(screen.getAllByRole("heading", { level: 2 })[0]);
    expect(container.textContent.match(/anti-cheat/gi)).toHaveLength(1);
  });
});
