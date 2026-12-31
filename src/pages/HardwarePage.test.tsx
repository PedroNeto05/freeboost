import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import type { DiagnosticReport, HardwareReport } from "@/lib/types";
import {
  dualBootInfo,
  hardwareCheck,
  hardwareReport,
  okCheck,
  securityCheck,
  tipCheck,
  unknownCheck,
} from "@/test/fixtures";
import { pending, deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import HardwarePage from "./HardwarePage";

/** What the boot prefetch leaves in the cache: the hardware report, the dual boot scan and the tweaks. */
const BOOT_DATA = () => ({ hardware: hardwareReport(), dualboot: dualBootInfo(), tweaks: [] });

type FilterKey = "all" | "improve" | "unknown" | "ok" | "tip";

const includes = (text: string) => (name: string) => name.includes(text);
const rescanButton = () => screen.getByRole("button", { name: includes(i18n.t("hardware:rescan")) });
/** A filter of the ToggleGroup (single choice = radio), named "<label> <count>". */
const filter = (key: FilterKey) =>
  screen.getByRole("radio", { name: (name) => name.replace(/\s*\d+$/, "") === i18n.t(`hardware:filter.${key}`) });
const checkTitles = () => screen.queryAllByRole("heading", { level: 3 }).map((h) => h.textContent);

describe.each(TEST_LANGUAGES)("HardwarePage (%s)", (language) => {
  it("shows improvements before other checks and shows counts only in the filters", () => {
    const report = hardwareReport();
    renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("hardware:title") })).toBeInTheDocument();
    expect(
      screen.getByText(`${report.motherboard} · ${i18n.t("hardware:biosVersion", { version: report.bios })}`),
    ).toBeInTheDocument();

    expect(filter("improve")).toHaveTextContent("2");
    expect(filter("unknown")).toHaveTextContent("1");
    expect(filter("ok")).toHaveTextContent("1");
    expect(screen.queryAllByText(/^\d+$/).every((number) => number.closest('[role="radio"]'))).toBe(true);

    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual([
      i18n.t("hardware:improvementsTitle"),
      ...(["gpu", "display", "bios"] as const).map((c) => i18n.t(`hardware:category.${c}`)),
      i18n.t("hardware:diagnostic.title"),
    ]);
    expect(checkTitles()).toEqual([
      hardwareCheck().title,
      securityCheck().title,
      okCheck().title,
      unknownCheck().title,
      tipCheck().title,
    ]);
  });

  it("omits the header description when the motherboard and BIOS are unknown", () => {
    renderWithProviders(<HardwarePage />, {
      language,
      queryData: { ...BOOT_DATA(), hardware: hardwareReport({ motherboard: "", bios: "" }) },
    });

    const heading = screen.getByRole("heading", { level: 1, name: i18n.t("hardware:title") });
    expect(heading.parentElement?.querySelector("p")).toBeNull();
  });

  it("filters the checks by status with the toggle group", async () => {
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    expect(screen.getByRole("radiogroup", { name: i18n.t("hardware:filter.ariaLabel") })).toBeInTheDocument();
    const counts: Record<FilterKey, string> = { all: "5", improve: "2", unknown: "1", ok: "1", tip: "1" };
    for (const [key, count] of Object.entries(counts)) {
      expect(filter(key as FilterKey)).toHaveTextContent(count);
    }
    expect(filter("all")).toBeChecked();

    await user.click(filter("improve"));
    expect(filter("improve")).toBeChecked();
    expect(filter("all")).not.toBeChecked();
    expect(checkTitles()).toEqual([hardwareCheck().title, securityCheck().title]);
    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual([
      i18n.t("hardware:category.memory"),
      i18n.t("hardware:category.security"),
      i18n.t("hardware:diagnostic.title"),
    ]);

    await user.click(filter("ok"));
    expect(checkTitles()).toEqual([okCheck().title]);

    // Clicking the active filter again keeps it (a single-choice group never ends up with nothing selected).
    await user.click(filter("ok"));
    expect(filter("ok")).toBeChecked();
    expect(checkTitles()).toEqual([okCheck().title]);

    await user.click(filter("all"));
    expect(checkTitles()).toHaveLength(5);
  });

  it("measures only on demand and shows localized findings before readings", async () => {
    const report: DiagnosticReport = {
      block: null,
      gpus: [
        {
          name: "Test GPU",
          temperatureC: 85.5,
          hotspotC: null,
          powerW: 27.387,
          usagePercent: 0,
          clockMhz: null,
          fanRpm: 0,
          fanPercent: null,
          memoryUsedBytes: null,
        },
      ],
      disks: [
        {
          number: 1,
          model: "Test disk",
          kind: "ssd",
          health: "warning",
          temperatureC: null,
          wearPercent: null,
          readErrorsTotal: null,
          writeErrorsTotal: null,
          readErrorsUncorrected: null,
          writeErrorsUncorrected: null,
        },
      ],
      findings: [{ kind: "diskHealth", severity: "warning", subject: "Test disk", diskNumber: 1 }],
      latency: { state: "adminRequired", drivers: [], incomplete: false },
    };
    const tauri = mockTauri({ hardware_diagnose: report });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });
    const measure = screen.getByRole("button", { name: i18n.t("hardware:diagnostic.measure") });
    expect(tauri.callsTo("hardware_diagnose")).toHaveLength(0);
    await user.click(measure);

    const advice = await screen.findByText(i18n.t("hardware:diagnostic.advice.diskHealth"));
    const card = screen.getByRole("heading", { level: 4, name: "Test GPU" });
    expect(advice.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText(i18n.t("hardware:diagnostic.trace.adminRequired"))).toBeInTheDocument();
    // Regression: power was shown as "27.387 W".
    expect(screen.getByText(i18n.t("hardware:diagnostic.unit.watts", { value: "27" }))).toBeInTheDocument();
    // Regression: unreported values filled each disk with "not reported" rows.
    expect(screen.queryByText(i18n.t("hardware:diagnostic.hotspot"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("hardware:diagnostic.wear"))).not.toBeInTheDocument();
    expect(screen.getByText(i18n.t("hardware:diagnostic.disksAdmin"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("hardware:diagnostic.unit.rpm", { value: "0" }))).toBeInTheDocument();
    expect(tauri.callsTo("hardware_diagnose")).toHaveLength(1);
  });

  it.each(["gameOpen", "processListUnavailable"] as const)("shows the %s reason without readings", async (block) => {
    mockTauri({ hardware_diagnose: { block, gpus: [], disks: [], findings: [], latency: null } });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });
    expect(screen.getByText(i18n.t("hardware:diagnostic.closeGames"))).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:diagnostic.measure") }));
    expect(await screen.findByText(i18n.t(`hardware:diagnostic.block.${block}`))).toBeInTheDocument();
    // The block already says to close the game.
    expect(screen.queryAllByText(i18n.t("hardware:diagnostic.closeGames"))).toHaveLength(block === "gameOpen" ? 0 : 1);
    expect(screen.queryByText(i18n.t("hardware:diagnostic.findings"))).not.toBeInTheDocument();
  });

  it("cancels an in-flight measurement", async () => {
    const finish = deferred<DiagnosticReport>();
    const tauri = mockTauri({
      hardware_diagnose: () => finish.promise,
      hardware_diagnose_cancel: () =>
        finish.resolve({ block: "cancelled", gpus: [], disks: [], latency: null, findings: [] }),
    });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:diagnostic.measure") }));
    expect(screen.getByRole("button", { name: i18n.t("hardware:diagnostic.running") })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(await screen.findByText(i18n.t("hardware:diagnostic.block.cancelled"))).toBeInTheDocument();
    expect(tauri.callsTo("hardware_diagnose_cancel")).toHaveLength(1);
  });

  it("reports an anti-cheat block for the trace and keeps the disk readings", async () => {
    mockTauri({
      hardware_diagnose: {
        block: null,
        gpus: [],
        disks: [
          {
            number: 1,
            model: "Test disk",
            kind: "hdd",
            health: null,
            temperatureC: null,
            wearPercent: null,
            readErrorsTotal: null,
            writeErrorsTotal: null,
            readErrorsUncorrected: null,
            writeErrorsUncorrected: null,
          },
        ],
        findings: [],
        latency: { state: "antiCheat", drivers: [], incomplete: false },
      },
    });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:diagnostic.measure") }));
    expect(await screen.findByText(i18n.t("hardware:diagnostic.trace.antiCheat"))).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Test disk" })).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("hardware:diagnostic.disksAdmin"))).not.toBeInTheDocument();
  });

  it("shows an empty state for a filter with no checks and goes back to all", async () => {
    const { user } = renderWithProviders(<HardwarePage />, {
      language,
      queryData: { ...BOOT_DATA(), hardware: hardwareReport({ checks: [hardwareCheck(), okCheck()] }) },
    });

    await user.click(filter("tip"));
    expect(screen.getByText(i18n.t("hardware:filter.emptyTitle"))).toBeInTheDocument();
    expect(checkTitles()).toEqual([]);

    await user.click(screen.getByRole("button", { name: i18n.t("hardware:filter.showAll") }));
    expect(filter("all")).toBeChecked();
    expect(checkTitles()).toEqual([hardwareCheck().title, okCheck().title]);
  });

  it("rescans the dual boot first, then the hardware", async () => {
    const updated = hardwareReport({ checks: [okCheck({ id: "ram_xmp", title: "Memory profile (XMP/EXPO)" })] });
    const tauri = mockTauri({ dualboot_info: dualBootInfo(), hardware_scan: updated });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    await user.click(rescanButton());

    await waitFor(() => expect(filter("improve")).toHaveTextContent("0"));
    expect(tauri.callsTo("dualboot_info")).toEqual([{ refresh: true }]);
    expect(tauri.callsTo("hardware_scan")).toHaveLength(1);
    const order = tauri.calls.map((c) => c.cmd).filter((cmd) => cmd === "dualboot_info" || cmd === "hardware_scan");
    expect(order).toEqual(["dualboot_info", "hardware_scan"]);
    expect(filter("ok")).toHaveTextContent("1");
    // Same dual boot result as at boot: the Optimizations don't need to be checked again.
    expect(queryClient.getQueryState(queries.tweaks.queryKey)?.isInvalidated).toBe(false);
  });

  it("updates the dual boot detection and the Optimizations when a rescan finds another system", async () => {
    const linux = dualBootInfo({
      detected: true,
      utcClock: true,
      systems: [{ kind: "linux", name: "Ubuntu", locations: ["Disk 1"] }],
    });
    const tauri = mockTauri({ dualboot_info: linux, hardware_scan: hardwareReport() });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    await user.click(rescanButton());

    await waitFor(() => expect(tauri.callsTo("hardware_scan")).toHaveLength(1));
    expect(queryClient.getQueryData(queries.dualboot.queryKey)).toEqual(linux);
    expect(queryClient.getQueryState(queries.tweaks.queryKey)?.isInvalidated).toBe(true);
  });

  it("still rescans the hardware when the dual boot scan fails or can't read the disks", async () => {
    const tauri = mockTauri({ dualboot_info: rejectWith("Access denied"), hardware_scan: hardwareReport() });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    await user.click(rescanButton());
    await waitFor(() => expect(tauri.callsTo("hardware_scan")).toHaveLength(1));
    await waitFor(() => expect(rescanButton()).toBeEnabled());

    // A scan that couldn't read the partitions doesn't replace the previous result.
    tauri.on("dualboot_info", dualBootInfo({ scanned: false, detected: true }));
    await user.click(rescanButton());
    await waitFor(() => expect(tauri.callsTo("hardware_scan")).toHaveLength(2));

    expect(queryClient.getQueryData(queries.dualboot.queryKey)).toEqual(dualBootInfo());
    expect(queryClient.getQueryState(queries.tweaks.queryKey)?.isInvalidated).toBe(false);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  // Regression: the spinner of "Rescan" had no label, so screen readers read the shadcn default "Loading"
  // (English, hardcoded) inside the button, also in Portuguese.
  it("disables 'Rescan' while it runs and labels its spinner in the current language", async () => {
    const finish = deferred<HardwareReport>();
    mockTauri({
      dualboot_info: dualBootInfo(),
      hardware_scan: () => finish.promise,
    });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    await user.click(rescanButton());

    await waitFor(() => expect(rescanButton()).toBeDisabled());
    expect(within(rescanButton()).getByRole("status")).toHaveAccessibleName(i18n.t("hardware:rescanningLabel"));

    finish.resolve(hardwareReport());
    await waitFor(() => expect(rescanButton()).toBeEnabled());
    expect(within(rescanButton()).queryByRole("status")).not.toBeInTheDocument();
  });

  it("keeps the previous result and warns when a rescan fails", async () => {
    mockTauri({ dualboot_info: dualBootInfo(), hardware_scan: rejectWith("WMI is not responding") });
    const { user } = renderWithProviders(<HardwarePage />, { language, queryData: BOOT_DATA() });

    await user.click(rescanButton());

    expect(await screen.findByRole("alert")).toHaveTextContent(
      i18n.t("hardware:scan.rescanFailed", { error: "WMI is not responding" }),
    );
    expect(checkTitles()).toHaveLength(5);
    expect(rescanButton()).toBeEnabled();
  });

  it("shows the page immediately while the boot scan is still running", () => {
    mockTauri({ hardware_scan: pending });
    renderWithProviders(<HardwarePage />, { language });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("hardware:title") })).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(rescanButton()).toBeDisabled();
    expect(screen.queryByRole("radiogroup")).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: i18n.t("hardware:diagnostic.title") })).toBeVisible();
  });

  it("shows the scan error and retries it", async () => {
    const tauri = mockTauri({ hardware_scan: rejectWith("WMI is not responding") });
    const { user } = renderWithProviders(<HardwarePage />, { language });

    expect(await screen.findByText(i18n.t("hardware:scan.failedTitle"))).toBeInTheDocument();
    expect(screen.getByText("WMI is not responding")).toBeInTheDocument();

    tauri.on("hardware_scan", hardwareReport());
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));

    expect(await screen.findByRole("heading", { level: 3, name: hardwareCheck().title })).toBeInTheDocument();
    expect(tauri.callsTo("hardware_scan")).toHaveLength(2);
  });
});
