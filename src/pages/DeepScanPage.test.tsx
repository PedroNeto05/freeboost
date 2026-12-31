import { screen, waitFor, within } from "@testing-library/react";
import * as tauriEvent from "@tauri-apps/api/event";
import { describe, expect, it, vi } from "vitest";
import { formatBytes } from "@/lib/format";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import i18n from "@/lib/i18n";
import { DEEPSCAN_PROGRESS_EVENT, type DeepScanGroup, type DeepScanResult } from "@/lib/types";
import { deferred } from "@/test/promises";
import { cleanupReport } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import DeepScanPage from "./DeepScanPage";

vi.mock("@tauri-apps/api/event", { spy: true });

const TEMP: DeepScanGroup = {
  id: "temp",
  kind: "files",
  safe: true,
  defaultSelected: true,
  totalBytes: 2048,
  itemCount: 1,
  truncated: false,
  items: [{ id: "temp:0", path: "C:\\Fixtures\\temp.log", sizeBytes: 2048, lastModified: null }],
};

const ORPHANS: DeepScanGroup = {
  id: "orphan_folders",
  kind: "folders",
  safe: false,
  defaultSelected: false,
  totalBytes: 8192,
  itemCount: 1,
  truncated: false,
  items: [{ id: "orphan_folders:0", path: "C:\\Fixtures\\Old App", sizeBytes: 8192, lastModified: null }],
};

const RESULTS: DeepScanResult = { groups: [TEMP, ORPHANS], totalBytes: 10_240, totalItems: 2, durationMs: 500 };

const group = (id: string, totalBytes: number, itemCount: number, kind: DeepScanGroup["kind"] = "files") => ({
  id,
  kind,
  safe: false,
  defaultSelected: false,
  totalBytes,
  itemCount,
  truncated: false,
  items: Array.from({ length: itemCount }, (_, i) => ({
    id: `${id}:${i}`,
    path: `C:\\Fixtures\\${id}-${i}`,
    sizeBytes: Math.floor(totalBytes / itemCount),
    lastModified: null,
  })),
});
const shown = () => screen.getAllByRole("checkbox").map((box) => box.getAttribute("aria-label"));

describe.each(TEST_LANGUAGES)("Deep Scan (%s)", (language) => {
  const t = i18n.getFixedT(language, "deepscan");

  it("requires confirmation for mixed cleanup and distinguishes recycled bytes from freed space", async () => {
    const tauri = mockTauri({
      deepscan_prepare: undefined,
      deepscan_start: RESULTS,
      deepscan_clean: cleanupReport({
        freedBytes: TEMP.totalBytes,
        recycledBytes: ORPHANS.totalBytes,
        deletedFiles: 2,
      }),
    });
    const { user } = renderWithProviders(<DeepScanPage />, { language });
    const selected = (key: "temp" | "orphan_folders") =>
      screen.findByRole("checkbox", { name: t("group.selectAll", { name: t(`groups.${key}.name`) }) });
    const clean = () => screen.getByRole("button", { name: t("footer.clean") });

    await user.click(screen.getByRole("button", { name: t("idle.start") }));
    const temp = await selected("temp");
    const orphans = await selected("orphan_folders");
    expect(temp).toBeChecked();
    expect(orphans).not.toBeChecked();

    await user.click(temp);
    await user.click(orphans);
    await user.click(clean());
    const foldersOnly = within(screen.getByRole("alertdialog", { name: t("orphanConfirm.title") }));
    expect(foldersOnly.getByRole("button", { name: t("orphanConfirm.action") })).toBeInTheDocument();
    await user.click(foldersOnly.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("deepscan_clean")).toEqual([]);

    await user.click(temp);
    await user.click(clean());
    const mixed = within(screen.getByRole("alertdialog", { name: t("confirm.title") }));
    expect(mixed.getByText(t("confirm.description"))).toBeInTheDocument();
    expect(mixed.getByText(t("orphanConfirm.description"))).toBeInTheDocument();
    await user.click(
      mixed.getByRole("button", { name: t("confirm.deleteSize", { size: formatBytes(RESULTS.totalBytes) }) }),
    );

    const heading = await screen.findByRole("heading", { name: t("done.title") });
    const result = heading.closest("section");
    if (!result) throw new Error("Missing cleanup summary");
    expect(result).toHaveTextContent(t("toast.freed", { size: formatBytes(TEMP.totalBytes) }));
    expect(result).toHaveTextContent(t("toast.recycled", { size: formatBytes(ORPHANS.totalBytes) }));
    expect(tauri.callsTo("deepscan_clean")).toEqual([
      { selection: { groupIds: ["orphan_folders", "temp"], itemIds: [] } },
    ]);
  });

  // Regression: a cleanup that only moved files to the Recycle Bin said "0 B freed" first.
  it("does not report 0 B freed when everything went to the Recycle Bin", async () => {
    const finished = deferred<ReturnType<typeof cleanupReport>>();
    mockTauri({
      deepscan_prepare: undefined,
      deepscan_start: { ...RESULTS, groups: [TEMP] },
      deepscan_clean: ({ progress }) => {
        progress.onmessage({ stageIndex: 1, stageTotal: 2, stage: "selectedItems", itemsDone: 1, itemsTotal: 2 });
        return finished.promise;
      },
    });
    const { user } = renderWithProviders(
      <>
        <DeepScanPage />
        <SidebarOperationProgress />
      </>,
      { language, sidebar: true },
    );
    await user.click(screen.getByRole("button", { name: t("idle.start") }));
    await user.click(await screen.findByRole("button", { name: t("footer.clean") }));
    expect(
      await screen.findByRole(
        "progressbar",
        {
          name: i18n.t("common:progress.operations.deepClean"),
        },
        { timeout: 3_000 },
      ),
    ).toHaveAttribute("aria-valuenow", "50");
    finished.resolve(cleanupReport({ freedBytes: 0, recycledBytes: TEMP.totalBytes, deletedFiles: 1 }));

    const heading = await screen.findByRole("heading", { name: t("done.title") });
    const freed = t("toast.freed", { size: formatBytes(0) });
    expect(heading.closest("section")).toHaveTextContent(t("toast.recycled", { size: formatBytes(TEMP.totalBytes) }));
    expect(heading.closest("section")).not.toHaveTextContent(freed);
    await waitFor(() => expect(document.querySelector("[data-sonner-toast]")).not.toBeNull());
    expect(document.querySelector("[data-sonner-toast]")).not.toHaveTextContent(freed);
  });

  // Regression: the groups came in scan order. Sorting must not change what is checked nor what is deleted.
  it("lists the groups by size, then by item count, without changing what gets deleted", async () => {
    // Scan order. The two registry groups with one item tie and go by name.
    const groups = [
      group("temp", 1024, 2),
      group("reg_run", 0, 1, "registry"),
      group("reg_muicache", 0, 3, "registry"),
      group("orphan_folders", 8192, 1, "folders"),
      group("reg_app_paths", 0, 1, "registry"),
      group("old_logs", 4096, 1),
    ];
    const name = (id: string) =>
      t(`groups.${id as "temp" | "reg_run" | "reg_muicache" | "orphan_folders" | "reg_app_paths" | "old_logs"}.name`);
    const tied = [name("reg_run"), name("reg_app_paths")].sort((a, b) => a.localeCompare(b, language));
    const expected = [name("orphan_folders"), name("old_logs"), name("temp"), name("reg_muicache"), ...tied];
    const tauri = mockTauri({
      deepscan_prepare: undefined,
      deepscan_start: { groups, totalBytes: 13_312, totalItems: 9, durationMs: 500 },
      deepscan_clean: cleanupReport(),
    });
    const { user } = renderWithProviders(<DeepScanPage />, { language });
    const checkbox = (id: string) => screen.getByRole("checkbox", { name: t("group.selectAll", { name: name(id) }) });
    const labels = expected.map((n) => t("group.selectAll", { name: n }));

    await user.click(screen.getByRole("button", { name: t("idle.start") }));
    await screen.findByRole("button", { name: t("footer.clean") });
    expect(screen.queryByText(t("description"))).not.toBeInTheDocument();
    expect(screen.queryByText(t("group.registry"))).not.toBeInTheDocument();
    expect(shown()).toEqual(labels);

    await user.click(checkbox("temp"));
    await user.click(checkbox("reg_muicache"));
    expect(shown()).toEqual(labels);
    expect(checkbox("temp")).toBeChecked();
    expect(checkbox("old_logs")).not.toBeChecked();
    expect(
      screen.getByText(
        (_, el) =>
          el?.tagName === "P" &&
          el.textContent === t("footer.selected", { count: 5, size: formatBytes(1024) }).replace(/<\/?\w+>/g, ""),
      ),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: t("footer.clean") }));
    const dialog = within(screen.getByRole("alertdialog"));
    await user.click(dialog.getByRole("button", { name: t("confirm.deleteSize", { size: formatBytes(1024) }) }));
    await waitFor(() =>
      expect(tauri.callsTo("deepscan_clean")).toEqual([
        { selection: { groupIds: ["temp", "reg_muicache"], itemIds: [] } },
      ]),
    );
  });

  it("skips the scan and removes the listener when cancelled during setup", async () => {
    const registration = deferred<tauriEvent.UnlistenFn>();
    const unlisten = vi.fn<tauriEvent.UnlistenFn>();
    vi.mocked(tauriEvent.listen).mockReturnValueOnce(registration.promise);
    const tauri = mockTauri({ deepscan_start: RESULTS, deepscan_cancel: undefined });
    const { user } = renderWithProviders(<DeepScanPage />, { language });

    await user.click(screen.getByRole("button", { name: t("idle.start") }));
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    registration.resolve(unlisten);

    await waitFor(() => expect(unlisten).toHaveBeenCalledOnce());
    expect(tauri.callsTo("deepscan_start")).toHaveLength(0);
    expect(tauri.callsTo("deepscan_cancel")).toHaveLength(0);
    expect(await screen.findByRole("button", { name: t("idle.start") })).toBeEnabled();
    expect(screen.queryByText(t("toast.scanFailed"))).not.toBeInTheDocument();
    expect(screen.queryByText(t("toast.cancelFailed"))).not.toBeInTheDocument();
  });

  it("shows native progress and returns to the start without an error after cancellation", async () => {
    const cancelScan = deferred<DeepScanResult>();
    const tauri = mockTauri({
      deepscan_prepare: undefined,
      deepscan_start: () => cancelScan.promise,
      deepscan_cancel: () => cancelScan.reject("Native cancellation"),
    });
    const { user } = renderWithProviders(<DeepScanPage />, { language });

    await user.click(screen.getByRole("button", { name: t("idle.start") }));
    await waitFor(() => expect(tauri.callsTo("deepscan_start")).toHaveLength(1));
    await tauri.emit(DEEPSCAN_PROGRESS_EVENT, {
      phase: "orphan_folders",
      currentPath: ORPHANS.items[0].path,
      filesScanned: 15,
      bytesFound: ORPHANS.totalBytes,
      percent: 64,
    });
    expect(screen.getByRole("progressbar", { name: t("scanning.progress") })).toHaveAttribute("aria-valuenow", "64");
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));

    expect(await screen.findByRole("button", { name: t("idle.start") })).toBeEnabled();
    expect(screen.queryByText(t("toast.scanFailed"))).not.toBeInTheDocument();
    expect(tauri.calls.map(({ cmd }) => cmd).filter((cmd) => cmd.startsWith("deepscan_"))).toEqual([
      "deepscan_prepare",
      "deepscan_start",
      "deepscan_cancel",
    ]);
  });
});
