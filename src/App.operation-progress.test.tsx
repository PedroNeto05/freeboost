import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import App from "@/App";
import { bootWithAntiCheatGate } from "@/components/layout/app-gate";
import { api } from "@/lib/api";
import i18n from "@/lib/i18n";
import { withOperation, type OperationLabel } from "@/lib/operation-progress";
import { queries, queryClient } from "@/lib/queries";
import { toast } from "@/lib/toast";
import { startTaskbarProgress } from "@/lib/taskbar-progress";
import { useNavigation, type PageId } from "@/stores/navigation";
import { beginOperation } from "@/stores/operation-progress";
import { useUninstallBatch } from "@/stores/uninstall-batch";
import { bootMocks } from "@/test/boot";
import {
  actionResult,
  actionTweak,
  hardwareReport,
  installedGame,
  programsReport,
  uninstallFinished,
} from "@/test/fixtures";
import { deferred, pending } from "@/test/promises";
import { renderWithProviders, setTestLanguage, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, type TauriMocks } from "@/test/tauri";
import {
  DEEPSCAN_PROGRESS_EVENT,
  UNINSTALL_FINISHED_EVENT,
  type DeepScanResult,
  type HardwareReport,
  type ProgramsReport,
  type RefreshPreview,
} from "@/lib/types";

const progressName = (label: OperationLabel) => i18n.t(`common:progress.operations.${label}`);
const sidebarProgress = () => screen.queryByRole("region", { name: i18n.t("layout:operationProgress.title") });

describe("Operations in the sidebar", () => {
  it.each([
    [
      "cleanup",
      "cleanupScan",
      {
        cleanup_scan: ({ progress }) => {
          progress.onmessage({ stageIndex: 1, stageTotal: 1, itemsDone: 2, itemsTotal: 4, filesDone: 12 });
          return pending();
        },
      },
      "50",
    ],
    ["hardware", "hardwareScan", { hardware_scan: pending }, null],
    ["games", "games", { games_list: pending }, null],
  ] satisfies [PageId, OperationLabel, TauriMocks, string | null][])(
    "shows %s in the sidebar on its own page and on another page, once",
    async (page, label, mock, value) => {
      mockTauri({ ...bootMocks(), ...mock });
      useNavigation.getState().setPage(page);
      const { user } = renderWithProviders(<App />);
      const name = progressName(label);
      expect(screen.queryByRole("progressbar", { name })).toBeNull();
      const bar = await screen.findByRole("progressbar", { name }, { timeout: 2_000 });
      expect(bar.getAttribute("aria-valuenow")).toBe(value);
      expect(sidebarProgress()).toContainElement(bar);
      expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);

      act(() => useNavigation.getState().setPage("repair"));
      expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toBeVisible();
      expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);

      await user.click(within(sidebarProgress()!).getByRole("button", { name: new RegExp(name) }));
      expect(useNavigation.getState().page).toBe(page);
      expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toBeVisible();
      expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);
    },
  );

  it("updates actual uninstall batch counts across pages and clears on Stop", async () => {
    const opened = deferred<ReturnType<typeof actionResult>>();
    const tauri = mockTauri({
      ...bootMocks(),
      programs_uninstall: ({ id }) => (id === "a" ? actionResult() : opened.promise),
    });
    useNavigation.getState().setPage("apps");
    renderWithProviders(<App />);
    act(() =>
      useUninstallBatch.getState().start([
        { id: "a", name: "A", complete: false },
        { id: "b", name: "B", complete: false },
      ]),
    );
    const name = progressName("batchUninstall");
    const sidebarBar = await waitFor(() => within(sidebarProgress()!).getByRole("progressbar", { name }), {
      timeout: 2_000,
    });
    expect(sidebarBar).toHaveAttribute("aria-valuenow", "0");
    await tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id: "a", name: "A", removed: true }));
    await waitFor(() => expect(sidebarBar).toHaveAttribute("aria-valuenow", "50"));
    act(() => useNavigation.getState().setPage("restore"));
    expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toHaveAttribute("aria-valuenow", "50");
    act(() => useUninstallBatch.getState().stop());
    expect(screen.queryByRole("progressbar", { name })).toBeNull();
    expect(sidebarProgress()).toBeNull();
    await act(async () => opened.resolve(actionResult()));
  });
});

// Regression: one program showed "programs" in the plural and stayed at 0% until the end.
it("shows a single automatic uninstall without a percentage", async () => {
  mockTauri({ ...bootMocks(), programs_uninstall: actionResult() });
  useNavigation.getState().setPage("apps");
  renderWithProviders(<App />);
  act(() =>
    useUninstallBatch
      .getState()
      .start([{ id: "a", name: "A", complete: true, automatic: { removeLeftovers: true, removeData: false } }]),
  );
  const name = progressName("programUninstall");
  const sidebarBar = await waitFor(() => within(sidebarProgress()!).getByRole("progressbar", { name }), {
    timeout: 2_000,
  });
  expect(sidebarBar).not.toHaveAttribute("aria-valuenow");
  for (const bar of screen.getAllByRole("progressbar", { name })) {
    expect(bar).not.toHaveAttribute("aria-valuenow");
  }
});

// Regression: notices covered the progress in the footer.
it("raises the notices above whatever the footer shows", async () => {
  const observed = new Map<Element, ResizeObserverCallback>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private callback: ResizeObserverCallback) {}
      observe(element: Element) {
        observed.set(element, this.callback);
      }
      unobserve() {}
      disconnect() {}
    },
  );
  mockTauri({ ...bootMocks(), programs_uninstall: actionResult() });
  useNavigation.getState().setPage("apps");
  renderWithProviders(<App />);
  act(() => {
    toast("Notice", { persistent: true });
    useUninstallBatch.getState().start([{ id: "a", name: "A", complete: false }]);
  });
  const bars = await screen.findAllByRole("progressbar", { name: progressName("programUninstall") });
  const [footer] = [...observed.keys()].filter((element) => bars.some((bar) => element.contains(bar)));
  Object.defineProperty(footer, "offsetHeight", { value: 100 });
  act(() => observed.get(footer)!([], null!));
  await screen.findAllByText("Notice");
  const toaster = document.querySelector<HTMLElement>("[data-sonner-toaster]")!;
  expect(toaster.style.getPropertyValue("--offset-bottom")).toBe("112px");
});

it("returns a shared tool to the Games tab where it was started", async () => {
  const result = deferred<RefreshPreview>();
  mockTauri({
    ...bootMocks(),
    games_list: [installedGame({ id: "valorant", name: "VALORANT" })],
    refresh_preview_start: () => result.promise,
  });
  useNavigation.getState().setPage("games");
  const { user } = renderWithProviders(<App />);
  const valorant = await screen.findByRole("tab", { name: "VALORANT" });
  let preview!: Promise<RefreshPreview>;
  act(() => {
    preview = api.refreshPreviewStart("mock");
  });
  const name = progressName("refreshPreview");
  try {
    const bar = await screen.findByRole("progressbar", { name }, { timeout: 2_000 });
    expect(sidebarProgress()).toContainElement(bar);
    expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);
    await user.click(valorant);
    await user.click(within(sidebarProgress()!).getByRole("button", { name: new RegExp(name) }));
    expect(screen.getByRole("tab", { name: i18n.t("games:tabs.all") })).toHaveAttribute("aria-selected", "true");
    expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toBeVisible();
  } finally {
    await act(async () => {
      result.resolve({ id: 1, deadlineMs: 15_000 });
      await preview;
    });
  }
  expect(sidebarProgress()).toBeNull();
});

describe.each(TEST_LANGUAGES)("Sidebar progress (%s)", (language) => {
  it("keeps progress in the sidebar on its tab and other pages, with two operations and a link back", async () => {
    const repair = actionTweak({ id: "repair-system", name: "Repair system files" });
    const finished = deferred<ReturnType<typeof actionResult>>();
    const failed = deferred();
    const tauri = mockTauri({
      ...bootMocks(),
      list_tweaks: [repair],
      run_action: ({ progress }) => {
        progress?.onmessage({ stageIndex: 1, stageTotal: 2, stage: "dism", percent: 42 });
        return finished.promise;
      },
    });
    useNavigation.getState().goTo({ page: "optimizations", tab: "action" });
    const { user } = renderWithProviders(<App />, { language });
    const run = await screen.findByRole("button", { name: i18n.t("optimizations:row.run") });
    await user.click(run);
    const dialog = screen.getByRole("alertdialog");
    expect(dialog).toHaveAccessibleDescription(
      `${i18n.t("optimizations:confirm.systemRepairDuration")} ${i18n.t("repair:confirm.scanAdvice")}`,
    );
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("run_action")).toEqual([]);
    await user.click(run);
    await user.click(screen.getByRole("button", { name: i18n.t("optimizations:confirm.understandRun") }));
    expect(tauri.callsTo("run_action")).toEqual([{ id: "repair-system" }]);
    expect(screen.queryByRole("alertdialog")).toBeNull();

    const name = progressName("systemRepair");
    const bar = await screen.findByRole("progressbar", { name }, { timeout: 2_000 });
    expect(bar).toHaveAttribute("aria-valuenow", "42");
    expect(sidebarProgress()).toContainElement(bar);
    expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);
    expect(sidebarProgress()?.closest('[data-slot="sidebar-content"]')).toBeNull();
    expect(sidebarProgress()?.closest('[data-slot="sidebar-inner"]')).toBeInTheDocument();
    expect(
      within(sidebarProgress()!).getByText(i18n.t("common:progress.stage", { index: "1", total: "2", name: "DISM" })),
    ).toBeVisible();

    await user.click(screen.getByRole("tab", { name: new RegExp(i18n.t("optimizations:tabs.toggle")) }));
    expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toHaveAttribute("aria-valuenow", "42");
    expect(screen.getAllByRole("progressbar", { name })).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: i18n.t("layout:nav.dashboard") }));
    expect(sidebarProgress()).toBeVisible();
    let second!: Promise<unknown>;
    act(() => {
      second = withOperation("applyTweaks", () => failed.promise).catch((error: unknown) => error);
    });
    const openRepair = () => within(sidebarProgress()!).getByRole("button", { name: new RegExp(name) });
    await user.click(openRepair());
    expect(screen.getByRole("tab", { name: new RegExp(i18n.t("optimizations:tabs.action")) })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    const dashboardName = progressName("applyTweaks");
    await screen.findByRole("button", { name: new RegExp(dashboardName) }, { timeout: 2_000 });
    expect(within(sidebarProgress()!).getAllByRole("progressbar")).toHaveLength(2);
    expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toBeVisible();

    await user.click(screen.getByRole("button", { name: i18n.t("layout:nav.repair") }));
    expect(within(sidebarProgress()!).getAllByRole("progressbar")).toHaveLength(2);
    expect(within(sidebarProgress()!).getByRole("progressbar", { name: dashboardName })).not.toHaveAttribute(
      "aria-valuenow",
    );
    await user.click(within(sidebarProgress()!).getByRole("button", { name: new RegExp(dashboardName) }));
    expect(useNavigation.getState().page).toBe("dashboard");
    expect(within(sidebarProgress()!).getByRole("progressbar", { name: dashboardName })).toBeVisible();

    await user.click(openRepair());
    await act(async () => {
      failed.reject("Failed");
      expect(await second).toBe("Failed");
    });
    expect(within(sidebarProgress()!).getAllByRole("progressbar")).toHaveLength(1);
    expect(within(sidebarProgress()!).getByRole("progressbar", { name })).toBeVisible();
    await user.click(screen.getByRole("button", { name: i18n.t("layout:nav.dashboard") }));
    expect(sidebarProgress()).toBeVisible();
    await act(async () => finished.resolve(actionResult({ message: "Both tools completed." })));
    expect((await screen.findAllByText("Both tools completed."))[0]).toBeVisible();
    expect(sidebarProgress()).toBeNull();
  });

  it("shows one startup bar without waiting for updates, finishes on failure, and shows later refreshes", async () => {
    vi.useFakeTimers();
    setTestLanguage(language);
    const command = "plugin:window|set_progress_bar";
    const slowHardware = deferred<HardwareReport>();
    const failedPrograms = deferred<ProgramsReport>();
    const laterPrograms = deferred<ProgramsReport>();
    const update = deferred<null>();
    const tauri = mockTauri({
      ...bootMocks(),
      [command]: undefined,
      "plugin:updater|check": () => update.promise,
      hardware_scan: () => slowHardware.promise,
      programs_list: () => failedPrograms.promise,
    });
    const stopTaskbar = startTaskbarProgress();
    try {
      await bootWithAntiCheatGate();
      renderWithProviders(<App />, { language });
      await act(() => vi.advanceTimersByTimeAsync(299));
      expect(sidebarProgress()).toBeNull();
      expect(tauri.callsTo(command)).toEqual([{ label: "main", value: { status: "none" } }]);

      await act(() => vi.advanceTimersByTimeAsync(1));
      const startupName = progressName("startup");
      const bars = within(sidebarProgress()!).getAllByRole("progressbar");
      // The update check depends on the network, so it has its own bar.
      expect(bars).toHaveLength(2);
      const updateName = progressName("updateCheck");
      expect(within(sidebarProgress()!).getByRole("progressbar", { name: updateName })).toBeVisible();
      expect(screen.getAllByRole("progressbar", { name: startupName })).toHaveLength(1);
      expect(
        within(sidebarProgress()!).getByText(i18n.t("common:progress.items", { done: "17", total: "19" })),
      ).toBeVisible();
      expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "normal", progress: 89 } }]);

      await act(async () => {
        failedPrograms.reject("Programs scan failed");
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(
        within(sidebarProgress()!).getByText(i18n.t("common:progress.items", { done: "18", total: "19" })),
      ).toBeVisible();
      expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "normal", progress: 94 } }]);

      await act(async () => {
        slowHardware.resolve(hardwareReport());
        await vi.advanceTimersByTimeAsync(0);
      });
      // Finishes even while the network update check is still pending.
      expect(within(sidebarProgress()!).getAllByRole("progressbar")).toHaveLength(1);
      expect(screen.queryByRole("progressbar", { name: startupName })).toBeNull();
      await act(async () => {
        update.resolve(null);
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(sidebarProgress()).toBeNull();
      expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "none" } }]);

      // A later refresh/invalidation of one of the same reads shows its own bar in the sidebar and taskbar.
      tauri.on("programs_list", () => laterPrograms.promise);
      act(() => {
        void queryClient.invalidateQueries({ queryKey: queries.programs.queryKey, refetchType: "all" });
      });
      await act(() => vi.advanceTimersByTimeAsync(300));
      const programsName = progressName("programsList");
      expect(within(sidebarProgress()!).getByRole("progressbar", { name: programsName })).toBeVisible();
      expect(screen.getAllByRole("progressbar", { name: programsName })).toHaveLength(1);
      expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "indeterminate" } }]);

      await act(async () => {
        laterPrograms.resolve(programsReport());
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(sidebarProgress()).toBeNull();
      expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "none" } }]);
    } finally {
      stopTaskbar();
      vi.useRealTimers();
    }
  });
});

it("shows Deep Scan in the sidebar on every page and clears all indicators when cancelled", async () => {
  const scan = deferred<DeepScanResult>();
  const command = "plugin:window|set_progress_bar";
  const tauri = mockTauri({
    ...bootMocks(),
    [command]: undefined,
    deepscan_prepare: undefined,
    deepscan_start: () => scan.promise,
    deepscan_cancel: () => scan.reject("Cancelled"),
  });
  const stopTaskbar = startTaskbarProgress();
  try {
    useNavigation.getState().setPage("deepscan");
    const { user } = renderWithProviders(<App />);
    await user.click(screen.getByRole("button", { name: i18n.t("deepscan:idle.start") }));
    await tauri.emit(DEEPSCAN_PROGRESS_EVENT, {
      phase: "temp",
      percent: 25,
      currentPath: "test",
      groupsDone: 1,
      groupsTotal: 4,
      filesScanned: 16,
      bytesFound: 0,
    });
    await waitFor(
      () => expect(tauri.callsTo(command)).toContainEqual({ label: "main", value: { status: "normal", progress: 25 } }),
      { timeout: 2_000 },
    );
    expect(screen.getByRole("progressbar", { name: i18n.t("deepscan:scanning.progress") })).toBeVisible();
    expect(within(sidebarProgress()!).getByRole("progressbar", { name: progressName("deepScan") })).toHaveAttribute(
      "aria-valuenow",
      "25",
    );
    await user.click(screen.getByRole("button", { name: i18n.t("layout:nav.dashboard") }));
    expect(within(sidebarProgress()!).getByRole("progressbar", { name: progressName("deepScan") })).toHaveAttribute(
      "aria-valuenow",
      "25",
    );
    await user.click(within(sidebarProgress()!).getByRole("button"));
    expect(useNavigation.getState().page).toBe("deepscan");
    expect(within(sidebarProgress()!).getByRole("progressbar", { name: progressName("deepScan") })).toBeVisible();
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(await screen.findByRole("button", { name: i18n.t("deepscan:idle.start") })).toBeVisible();
    expect(sidebarProgress()).toBeNull();
    expect(tauri.callsTo("deepscan_cancel")).toHaveLength(1);
    expect(tauri.callsTo(command).slice(-1)).toEqual([{ label: "main", value: { status: "none" } }]);
  } finally {
    stopTaskbar();
  }
});

it.each([false, true])(
  "keeps a compact link in the collapsed sidebar or narrow title bar on every page (narrow %s)",
  async (narrow) => {
    const originalMatchMedia = window.matchMedia;
    vi.spyOn(window, "matchMedia").mockImplementation((query) => {
      const media = originalMatchMedia.call(window, query);
      Object.defineProperty(media, "matches", { value: narrow && query.includes("980px") });
      return media;
    });
    mockTauri(bootMocks());
    const { user } = renderWithProviders(<App />);
    if (!narrow) await user.click(screen.getByRole("button", { name: i18n.t("layout:sidebar.collapse") }));
    let operation!: ReturnType<typeof beginOperation>;
    act(() => {
      operation = beginOperation("diskScan", { destination: { page: "repair" } });
      operation.report({ stageIndex: 1, stageTotal: 1, percent: 30 });
    });
    try {
      const link = await screen.findByRole("button", { name: /Scanning disk.*Open tool/ }, { timeout: 2_000 });
      expect(link).toHaveTextContent("30%");
      expect(link.closest(narrow ? "header" : '[data-slot="sidebar-inner"]')).toBeInTheDocument();
      expect(
        screen.getByRole("button", { name: i18n.t(narrow ? "layout:sidebar.openMenu" : "layout:sidebar.expand") }),
      ).toBeVisible();
      await user.click(link);
      expect(useNavigation.getState().page).toBe("repair");
      const onOwnPage = within(sidebarProgress()!).getByRole("button", { name: /Scanning disk.*Open tool/ });
      expect(onOwnPage).toHaveTextContent("30%");
      expect(onOwnPage.closest(narrow ? "header" : '[data-slot="sidebar-inner"]')).toBeInTheDocument();
    } finally {
      act(operation.finish);
    }
    expect(sidebarProgress()).toBeNull();
  },
);
