import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import { formatBytes, formatDateTime } from "@/lib/format";
import { queries, queryClient } from "@/lib/queries";
import type { CleanupReport, CleanupTarget, ProgramsReport } from "@/lib/types";
import { useCleanupStore } from "@/stores/cleanup";
import { pending, deferred } from "@/test/promises";
import { cleanupReport, cleanupTarget, dangerousCleanupTarget, MIB, prefetchTarget } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import CleanupPage from "./CleanupPage";

/** Boot list: Temp (checked by default), Prefetch (unchecked) and the Recycle Bin (irreversible, unchecked). */
const TARGETS = () => [cleanupTarget(), prefetchTarget(), dangerousCleanupTarget()];

/** What the boot prefetch leaves in the cache for this screen (+ Apps > Programs, refreshed by the Prefetch). */
const PROGRAMS: ProgramsReport = { programs: [], prefetchRead: true, trackingEnabled: true };

const includes = (text: string) => (name: string) => name.includes(text);
/** The checkbox of a target row: the whole row is its label (name, description and size). */
const checkboxOf = (target: CleanupTarget) => screen.getByRole("checkbox", { name: includes(target.name) });
/** The whole row of a target (the `<label>` of its checkbox). */
const rowOf = (target: CleanupTarget) => checkboxOf(target).closest("label")!;
const cleanButton = () => screen.getByRole("button", { name: i18n.t("cleanup:footer.clean") });
const rescanButton = () => screen.getByRole("button", { name: i18n.t("cleanup:rescan") });

/** Text of a `<Trans>` string without its tags (what the user reads). */
const plainText = (text: string) => text.replace(/<\/?\w+>/g, "");

/** The footer total: "<size> in <n> selected items" (a `<Trans>` with the size in bold). */
function expectFooter(count: number, bytes: number) {
  const expected = plainText(i18n.t("cleanup:footer.selected", { count, size: formatBytes(bytes) }));
  expect(screen.getByText((_, el) => el?.tagName === "P" && el.textContent === expected)).toBeInTheDocument();
}

/** The success toast built from the report (same parts, in the current language). */
function reportSummary(report: CleanupReport) {
  const parts = [
    i18n.t("cleanup:report.freed", { size: formatBytes(report.freedBytes) }),
    i18n.t("cleanup:report.deleted", { count: report.deletedFiles }),
  ];
  if (report.skippedFiles > 0) parts.push(i18n.t("cleanup:report.skipped", { count: report.skippedFiles }));
  return parts.join(" · ");
}

const make = (id: string, name: string, mib: number, defaultSelected = false) =>
  cleanupTarget({ id, name, sizeBytes: mib * MIB, fileCount: mib, defaultSelected });

describe.each(TEST_LANGUAGES)("CleanupPage (%s)", (language) => {
  it("renders the targets with their size and file count in the current language", () => {
    const temp = cleanupTarget({ sizeBytes: 1.5 * 1024 * MIB, fileCount: 1234 });
    const empty = cleanupTarget({ id: "old_logs", name: "Old logs", sizeBytes: 0, fileCount: 0 });
    renderWithProviders(<CleanupPage />, {
      language,
      queryData: { cleanupTargets: [temp, prefetchTarget(), dangerousCleanupTarget(), empty] },
    });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("cleanup:title") })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: i18n.t("cleanup:targets.title") })).toBeInTheDocument();
    expect(screen.getByText(includes(i18n.t("cleanup:neverCleaned")))).toBeInTheDocument();

    // Size with the decimal separator of the language, file count with its thousands separator.
    expect(formatBytes(temp.sizeBytes)).toBe(language === "en" ? "1.5 GB" : "1,5 GB");
    expect(within(rowOf(temp)).getByText(formatBytes(temp.sizeBytes))).toBeInTheDocument();
    expect(within(rowOf(temp)).getByText(i18n.t("cleanup:row.files", { count: 1234 }))).toBeInTheDocument();
    expect(i18n.t("cleanup:row.files", { count: 1234 })).toContain(language === "en" ? "1,234" : "1.234");

    // A target with nothing in it says so instead of "0 B".
    expect(within(rowOf(empty)).getByText(i18n.t("cleanup:row.empty"))).toBeInTheDocument();

    // Only the irreversible target has the badge.
    expect(screen.getAllByText(i18n.t("cleanup:row.irreversible"))).toHaveLength(1);
    expect(checkboxOf(dangerousCleanupTarget())).toHaveAccessibleName(
      expect.stringContaining(i18n.t("cleanup:row.irreversible")),
    );

    // Default selection comes from the backend (`defaultSelected`).
    expect(checkboxOf(temp)).toBeChecked();
    expect(checkboxOf(prefetchTarget())).not.toBeChecked();
    expect(checkboxOf(dangerousCleanupTarget())).not.toBeChecked();
  });

  it("shows the size per vendor of the shader cache, only for the vendors the backend found", () => {
    const shaders = cleanupTarget({
      id: "shader_cache",
      name: "Shaders",
      parts: [
        { label: "DirectX", sizeBytes: 1.5 * MIB },
        { label: "AMD", sizeBytes: 800 * MIB },
      ],
    });
    renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: [shaders, prefetchTarget()] } });

    const line = `DirectX ${formatBytes(1.5 * MIB)} · AMD ${formatBytes(800 * MIB)}`;
    expect(within(rowOf(shaders)).getByText(line)).toBeInTheDocument();
    expect(rowOf(shaders)).not.toHaveTextContent("NVIDIA");
    expect(rowOf(prefetchTarget())).not.toHaveTextContent("DirectX");
  });

  it("shows the date of the last cleanup, formatted in the current language", () => {
    const lastCleanedAt = new Date(2026, 11, 20, 1, 30).getTime();
    useCleanupStore.setState({ lastCleanedAt });
    renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    const text = i18n.t("cleanup:lastCleaned", { date: formatDateTime(lastCleanedAt) });
    expect(text).toContain(language === "en" ? "12/20/26" : "20/12/2026");
    expect(screen.getByText(includes(text))).toBeInTheDocument();
    expect(screen.queryByText(includes(i18n.t("cleanup:neverCleaned")))).not.toBeInTheDocument();
  });

  // Regression: the targets came in catalog order. Sorting must not change what is checked nor what is cleaned.
  it("lists the targets from the largest to the smallest without changing what gets cleaned", async () => {
    // Catalog order: nothing about it follows the sizes.
    const catalog = [
      make("empty_b", "Empty B", 0),
      make("small", "Small", 1, true),
      make("tie_b", "Beta", 50),
      make("huge", "Huge", 900),
      make("empty_a", "Empty A", 0),
      make("tie_a", "Alpha", 50, true),
    ];
    const bySize = ["Huge", "Alpha", "Beta", "Small", "Empty A", "Empty B"];
    const rescanned = catalog.map((target) => (target.id === "small" ? { ...target, sizeBytes: 999 * MIB } : target));
    const tauri = mockTauri({ cleanup_run: cleanupReport(), cleanup_scan: rescanned });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: catalog } });
    const shown = () =>
      screen.getAllByRole("checkbox").map((box) => catalog.find((target) => box.id.endsWith(`-${target.id}`))!.name);

    expect(shown()).toEqual(bySize);
    expect(checkboxOf(catalog[1])).toBeChecked();
    expect(checkboxOf(catalog[5])).toBeChecked();
    expectFooter(2, 51 * MIB);

    await user.click(checkboxOf(catalog[3]));
    await user.click(checkboxOf(catalog[5]));
    expect(shown()).toEqual(bySize);
    expectFooter(2, 901 * MIB);

    await user.click(cleanButton());
    await waitFor(() => expect(tauri.callsTo("cleanup_run")).toHaveLength(1));
    const [{ ids }] = tauri.callsTo("cleanup_run") as { ids: string[] }[];
    expect([...ids].sort()).toEqual(["huge", "small"]);
    // Only the new scan reorders the list, and the choice stays with the same targets.
    await waitFor(() => expect(shown()).toEqual(["Small", "Huge", "Alpha", "Beta", "Empty A", "Empty B"]));
    expect(checkboxOf(catalog[1])).toBeChecked();
    expect(checkboxOf(catalog[3])).toBeChecked();
    expect(checkboxOf(catalog[5])).not.toBeChecked();
  });

  it("asks before deleting FreeBoost's backups and says they can't be restored afterwards", async () => {
    const backups = cleanupTarget({
      id: "freeboost_backups",
      name: "FreeBoost backups",
      dangerous: true,
      defaultSelected: false,
      sizeBytes: 3 * MIB,
      fileCount: 2,
    });
    const report = cleanupReport({ freedBytes: 0, recycledBytes: 3 * MIB, deletedFiles: 2 });
    const tauri = mockTauri({ cleanup_run: report, cleanup_scan: [], restore_list_backups: [] });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: [backups] } });

    expect(checkboxOf(backups)).not.toBeChecked();
    expect(within(rowOf(backups)).getByText(i18n.t("cleanup:row.noRestore"))).toBeInTheDocument();
    await user.click(checkboxOf(backups));
    await user.click(cleanButton());
    const dialog = within(screen.getByRole("alertdialog", { name: i18n.t("cleanup:confirm.backupsTitle") }));
    expect(dialog.getByText(i18n.t("cleanup:confirm.backups"))).toBeInTheDocument();
    expect(tauri.callsTo("cleanup_run")).toEqual([]);
    await user.click(dialog.getByRole("button", { name: i18n.t("cleanup:confirm.backupsAction") }));

    await waitFor(() => expect(tauri.callsTo("cleanup_run")).toEqual([{ ids: ["freeboost_backups"] }]));
    const summary = [
      i18n.t("cleanup:report.recycled", { size: formatBytes(3 * MIB) }),
      i18n.t("cleanup:report.deleted", { count: 2 }),
    ].join(" · ");
    expect(await screen.findByText(summary)).toBeInTheDocument();
  });

  it("updates the selected total as targets are checked and unchecked", async () => {
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });
    const [temp, prefetch] = TARGETS();

    expectFooter(1, temp.sizeBytes);

    await user.click(checkboxOf(prefetch));
    expect(checkboxOf(prefetch)).toBeChecked();
    expectFooter(2, temp.sizeBytes + prefetch.sizeBytes);

    // Clicking anywhere on the row toggles it too (the row is the checkbox label).
    await user.click(screen.getByText(temp.description));
    expect(checkboxOf(temp)).not.toBeChecked();
    expectFooter(1, prefetch.sizeBytes);

    // Nothing selected: the total uses the zero form ("0 itens selecionados" in Portuguese) and the button is off.
    await user.click(checkboxOf(prefetch));
    expectFooter(0, 0);
    expect(cleanButton()).toBeDisabled();
  });

  it("cleans only the checked targets and reports what was freed", async () => {
    const report = cleanupReport({ freedBytes: 300 * MIB, deletedFiles: 1500 });
    const tauri = mockTauri({ cleanup_run: report, cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    await user.click(cleanButton());

    await waitFor(() => expect(tauri.callsTo("cleanup_run")).toEqual([{ ids: ["temp"] }]));
    expect(await screen.findByText(reportSummary(report))).toBeInTheDocument();
    // The list is scanned again and the date of the cleanup is kept.
    await waitFor(() => expect(tauri.callsTo("cleanup_scan")).toHaveLength(1));
    const lastCleanedAt = useCleanupStore.getState().lastCleanedAt;
    expect(lastCleanedAt).not.toBeNull();
    expect(
      screen.getByText(includes(i18n.t("cleanup:lastCleaned", { date: formatDateTime(lastCleanedAt!) }))),
    ).toBeInTheDocument();
  });

  it("reports skipped files and the backend warnings (at most three, then a count)", async () => {
    const report = cleanupReport({
      deletedFiles: 10,
      skippedFiles: 3,
      errors: ["C:\\a.tmp in use", "C:\\b.tmp in use", "C:\\c.tmp needs admin", "C:\\d.tmp", "C:\\e.tmp"],
    });
    mockTauri({ cleanup_run: report, cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    await user.click(cleanButton());

    expect(await screen.findByText(reportSummary(report))).toBeInTheDocument();
    expect(reportSummary(report)).toContain(i18n.t("cleanup:report.skipped", { count: 3 }));
    const warnings = `${report.errors.slice(0, 3).join(" · ")} · ${i18n.t("deepscan:done.moreWarnings", { count: 2 })}`;
    expect(screen.getByText(warnings)).toBeInTheDocument();
  });

  it("uses the zero form when no file could be removed", async () => {
    const report = cleanupReport({ freedBytes: 0, deletedFiles: 0, skippedFiles: 1 });
    mockTauri({ cleanup_run: report, cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    await user.click(cleanButton());

    expect(await screen.findByText(reportSummary(report))).toBeInTheDocument();
  });

  it("refreshes Apps > Programs after cleaning the Prefetch (it feeds the 'last used' column)", async () => {
    const tauri = mockTauri({ cleanup_run: cleanupReport(), cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, {
      language,
      queryData: { cleanupTargets: TARGETS(), programs: PROGRAMS },
    });

    await user.click(checkboxOf(prefetchTarget()));
    await user.click(cleanButton());

    await waitFor(() => expect(tauri.callsTo("cleanup_run")).toEqual([{ ids: ["temp", "prefetch"] }]));
    await waitFor(() => expect(queryClient.getQueryState(queries.programs.queryKey)?.isInvalidated).toBe(true));
  });

  it("leaves Apps > Programs alone when the Prefetch is not cleaned", async () => {
    const tauri = mockTauri({ cleanup_run: cleanupReport(), cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, {
      language,
      queryData: { cleanupTargets: TARGETS(), programs: PROGRAMS },
    });

    await user.click(cleanButton());

    await waitFor(() => expect(tauri.callsTo("cleanup_scan")).toHaveLength(1));
    expect(tauri.callsTo("cleanup_run")).toEqual([{ ids: ["temp"] }]);
    expect(queryClient.getQueryState(queries.programs.queryKey)?.isInvalidated).toBe(false);
  });

  it("asks before deleting targets that can't be recovered", async () => {
    const tauri = mockTauri({ cleanup_run: cleanupReport(), cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });
    const recycle = dangerousCleanupTarget();

    await user.click(checkboxOf(recycle));

    // Cancel: nothing is deleted.
    await user.click(cleanButton());
    let dialog = await screen.findByRole("alertdialog", { name: i18n.t("cleanup:confirm.title") });
    expect(
      within(dialog).getByText(i18n.t("cleanup:confirm.description", { items: recycle.name })),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("cleanup_run")).toEqual([]);

    // Confirm: every checked target is cleaned, in the order of the list.
    await user.click(cleanButton());
    dialog = await screen.findByRole("alertdialog", { name: i18n.t("cleanup:confirm.title") });
    await user.click(within(dialog).getByRole("button", { name: i18n.t("cleanup:confirm.action") }));
    await waitFor(() => expect(tauri.callsTo("cleanup_run")).toEqual([{ ids: ["temp", "recycle"] }]));
  });

  it("disables the list while cleaning and shows processed targets and files", async () => {
    const finish = deferred<CleanupReport>();
    mockTauri({
      cleanup_run: ({ progress }) => {
        progress.onmessage({ stageIndex: 1, stageTotal: 1, itemsDone: 1, itemsTotal: 2, filesDone: 12 });
        return finish.promise;
      },
      cleanup_scan: TARGETS(),
    });
    const { user } = renderWithProviders(
      <>
        <CleanupPage />
        <SidebarOperationProgress />
      </>,
      { language, sidebar: true, queryData: { cleanupTargets: TARGETS() } },
    );

    await user.click(cleanButton());

    const busyButton = await screen.findByRole("button", { name: includes(i18n.t("cleanup:footer.cleaning")) });
    expect(busyButton).toBeDisabled();
    expect(
      within(busyButton).getByRole("status", { name: i18n.t("cleanup:footer.cleaningLabel") }),
    ).toBeInTheDocument();
    for (const target of TARGETS()) expect(checkboxOf(target)).toBeDisabled();
    expect(rescanButton()).toBeDisabled();
    const name = i18n.t("common:progress.operations.cleanupRun");
    expect(await screen.findByRole("progressbar", { name }, { timeout: 3_000 })).toHaveAttribute("aria-valuenow", "50");
    expect(screen.getByText(i18n.t("common:progress.files", { count: 12, value: "12" }))).toBeVisible();

    finish.resolve(cleanupReport());
    await waitFor(() => expect(cleanButton()).toBeEnabled());
    expect(screen.queryByRole("progressbar", { name })).toBeNull();
    for (const target of TARGETS()) expect(checkboxOf(target)).toBeEnabled();
  });

  it("shows the backend error when the cleanup fails and lets the user try again", async () => {
    mockTauri({ cleanup_run: rejectWith("Access denied (backend message)"), cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    await user.click(cleanButton());

    expect(await screen.findByText(i18n.t("cleanup:report.failed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
    await waitFor(() => expect(cleanButton()).toBeEnabled());
    expect(useCleanupStore.getState().lastCleanedAt).toBeNull();
  });

  it("scans again on 'Scan again'", async () => {
    const fresh = cleanupTarget({ id: "thumbnails", name: "Thumbnail cache", defaultSelected: true });
    const tauri = mockTauri({ cleanup_scan: [fresh] });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: TARGETS() } });

    await user.click(rescanButton());

    await waitFor(() => expect(tauri.callsTo("cleanup_scan")).toHaveLength(1));
    expect(await screen.findByRole("checkbox", { name: includes(fresh.name) })).toBeChecked();
    expect(screen.queryByRole("checkbox", { name: includes(prefetchTarget().name) })).not.toBeInTheDocument();
  });

  it("shows the empty state when there is nothing to clean", () => {
    renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: [] } });

    expect(screen.getByText(i18n.t("cleanup:empty.title"))).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("cleanup:footer.clean") })).not.toBeInTheDocument();
  });

  it("shows the page immediately while the boot scan is still running", () => {
    mockTauri({ cleanup_scan: pending });
    renderWithProviders(<CleanupPage />, { language });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("cleanup:title") })).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cleanup:empty.title"))).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("cleanup:footer.clean") })).not.toBeInTheDocument();
    // The structure of the screen is already there.
    expect(screen.getByRole("heading", { level: 2, name: i18n.t("cleanup:targets.title") })).toBeInTheDocument();
  });

  it("shows the scan error and retries it", async () => {
    const tauri = mockTauri({ cleanup_scan: rejectWith("Couldn't read the Temp folder") });
    const { user } = renderWithProviders(<CleanupPage />, { language });

    expect(await screen.findByText(i18n.t("cleanup:queryStates.loadFailed"))).toBeInTheDocument();
    expect(screen.getByText("Couldn't read the Temp folder")).toBeInTheDocument();

    tauri.on("cleanup_scan", TARGETS());
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));

    expect(await screen.findByRole("checkbox", { name: includes(cleanupTarget().name) })).toBeChecked();
    expect(tauri.callsTo("cleanup_scan")).toHaveLength(2);
  });
});

/** A pt-BR `_zero` text (only Portuguese has them, so the key is outside the English-typed keys). */
const zeroForm = (key: string, values: Record<string, unknown>) =>
  i18n.t(`cleanup:${key}_zero` as never, { count: 0, ...values });

// Portuguese treats 0 as singular ("0 arquivo removido", "0 item selecionado"): the `_zero` forms keep it plural.
describe("CleanupPage zero forms (pt-BR)", () => {
  it("says '0 files removed' and '0 items selected' in the plural", async () => {
    const report = cleanupReport({ freedBytes: 0, deletedFiles: 0, skippedFiles: 1 });
    mockTauri({ cleanup_run: report, cleanup_scan: TARGETS() });
    const { user } = renderWithProviders(<CleanupPage />, {
      language: "pt-BR",
      queryData: { cleanupTargets: TARGETS() },
    });

    await user.click(cleanButton());
    expect(await screen.findByText(includes(zeroForm("report.deleted", {})))).toBeInTheDocument();

    await waitFor(() => expect(checkboxOf(cleanupTarget())).toBeEnabled());
    await user.click(checkboxOf(cleanupTarget()));
    const footer = plainText(zeroForm("footer.selected", { size: formatBytes(0) }));
    expect(screen.getByText((_, el) => el?.tagName === "P" && el.textContent === footer)).toBeInTheDocument();
  });
});
