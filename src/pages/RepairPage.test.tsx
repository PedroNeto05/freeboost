import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { Cs2CloseGuard } from "@/components/games/cs2-bench-dialogs";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import i18n from "@/lib/i18n";
import { formatToolRun } from "@/lib/format";
import type { RepairResult } from "@/lib/types";
import { useToolRuns } from "@/stores/tool-runs";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import RepairPage from "./RepairPage";

const RESULT: RepairResult = { output: "Windows tool output text", exitCode: 0, restartRequired: false };

function confirmRepair(user: ReturnType<typeof renderWithProviders>["user"]) {
  return user.click(
    within(screen.getByRole("alertdialog")).getByRole("button", { name: i18n.t("common:actions.confirm") }),
  );
}

describe.each(TEST_LANGUAGES)("RepairPage (%s)", (language) => {
  const t = i18n.getFixedT(language, "repair");

  it("separates read-only checks from actions that can modify Windows", async () => {
    const tauri = mockTauri({ repair_run: RESULT });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
    const verify = within(screen.getByRole("heading", { name: t("tools.verify") }).closest("section")!);
    const repair = within(screen.getByRole("heading", { name: t("tools.repair") }).closest("section")!);

    expect(verify.getByText(t("tools.readOnly"))).toBeVisible();
    expect(verify.getByRole("button", { name: t("actions.sfcVerify.button") })).toBeVisible();
    expect(verify.queryByRole("button", { name: t("actions.diskScan.button") })).not.toBeInTheDocument();
    await user.click(verify.getByRole("button", { name: t("actions.dismScan.button") }));
    await confirmRepair(user);
    await waitFor(() => expect(tauri.callsTo("repair_run")).toEqual([{ action: "dismScan" }]));
    await user.click(repair.getByRole("button", { name: t("actions.diskScan.button") }));
    expect(screen.getByRole("alertdialog", { name: t("actions.diskScan.confirmTitle") })).toBeVisible();
    expect(tauri.callsTo("repair_run")).toEqual([{ action: "dismScan" }]);
  });

  it("waits for user input and offers PATH guidance without administrator permissions", async () => {
    const path = "%SystemDrive%\\Removed app";
    const expandedPath = "C:\\Removed app";
    const tauri = mockTauri({
      repair_scan_paths: { entries: [{ scope: "user", path, expandedPath, issue: "missing" }] },
      repair_open_environment_settings: rejectWith("Windows settings unavailable"),
    });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: false } });

    expect(tauri.callsTo("repair_run")).toEqual([]);
    expect(tauri.callsTo("repair_scan_paths")).toEqual([]);
    expect(screen.getByRole("button", { name: t("actions.sfcVerify.button") })).toBeDisabled();
    expect(screen.getByRole("button", { name: t("actions.dismRepair.button") })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: t("paths.check.button") }));
    expect(screen.queryByRole("alertdialog")).toBeNull();

    expect(await screen.findByText(path)).toBeInTheDocument();
    expect(screen.getByText(t("paths.expanded", { path: expandedPath }))).toBeInTheDocument();
    expect(screen.getByText(t("paths.scope.user"))).toBeInTheDocument();
    expect(screen.getByText(t("paths.issue.missing"))).toBeInTheDocument();
    expect(screen.getByText(t("paths.manual.edit"))).toBeInTheDocument();
    expect(tauri.callsTo("repair_open_environment_settings")).toEqual([]);

    await user.click(screen.getByRole("button", { name: t("paths.manual.openSettings") }));
    expect(await screen.findByRole("alert")).toHaveTextContent(t("paths.manual.openFailed"));
    expect(tauri.callsTo("repair_open_environment_settings")).toHaveLength(1);
    expect(tauri.callsTo("repair_run")).toEqual([]);
  });

  it("offers DISM repair after a repairable scan and displays the tool's restart requirement", async () => {
    const tauri = mockTauri({
      repair_run: ({ action }) =>
        action === "dismScan" ? { ...RESULT, imageHealth: "repairable" } : { ...RESULT, restartRequired: true },
    });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
    await user.click(screen.getByRole("button", { name: t("actions.dismScan.button") }));
    await confirmRepair(user);
    const report = within(await screen.findByRole("region", { name: t("result.title") }));
    expect(report.getByText(t("result.imageHealth.repairable"))).toBeInTheDocument();
    expect(report.getByRole("region", { name: t("result.output") })).toHaveTextContent(RESULT.output);

    await user.click(report.getByRole("button", { name: t("actions.dismRepair.button") }));
    const dialog = within(screen.getByRole("alertdialog", { name: t("actions.dismRepair.confirmTitle") }));
    expect(tauri.callsTo("repair_run")).toEqual([{ action: "dismScan" }]);
    await user.click(dialog.getByRole("button", { name: i18n.t("common:actions.confirm") }));

    expect(await screen.findByText(t("result.restart"))).toBeInTheDocument();
    expect(tauri.callsTo("repair_run")).toEqual([{ action: "dismScan" }, { action: "dismRepair" }]);
  });

  it.each([87, null])("reports a failed DISM scan without proposing repair (exit code %s)", async (exitCode) => {
    mockTauri({ repair_run: { ...RESULT, exitCode } });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
    await user.click(screen.getByRole("button", { name: t("actions.dismScan.button") }));
    await confirmRepair(user);

    const report = within(await screen.findByRole("region", { name: t("result.title") }));
    expect(report.queryByRole("button", { name: t("actions.dismRepair.button") })).not.toBeInTheDocument();
    expect(report.getByRole("alert")).toHaveTextContent(t("result.dismScanFailed"));
    const button = screen.getByRole("button", { name: t("actions.dismScan.button") });
    const run = useToolRuns.getState().runs["repair:dismScan"];
    expect(run.outcome).toBe("failed");
    expect(within(button.parentElement!).getByText(formatToolRun(run).label)).toBeVisible();
    expect(report.getByRole("region", { name: t("result.output") })).toHaveTextContent(RESULT.output);
    expect(
      report.getByText(exitCode === null ? t("result.noExitCode") : t("result.exitCode", { code: "87" })),
    ).toBeInTheDocument();
  });

  it("offers repair after a successful DISM scan with unreadable health and no output", async () => {
    mockTauri({ repair_run: { ...RESULT, output: "" } });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
    await user.click(screen.getByRole("button", { name: t("actions.dismScan.button") }));
    await confirmRepair(user);

    const report = within(await screen.findByRole("region", { name: t("result.title") }));
    expect(report.getByRole("button", { name: t("actions.dismRepair.button") })).toBeInTheDocument();
  });

  it.each(["healthy", "nonRepairable"] as const)(
    "explains a %s DISM result without proposing repair",
    async (imageHealth) => {
      mockTauri({ repair_run: { ...RESULT, imageHealth } });
      const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
      await user.click(screen.getByRole("button", { name: t("actions.dismScan.button") }));
      await confirmRepair(user);
      const report = within(await screen.findByRole("region", { name: t("result.title") }));
      expect(report.getByText(t(`result.imageHealth.${imageHealth}`))).toBeInTheDocument();
      expect(report.queryByRole("button", { name: t("actions.dismRepair.button") })).not.toBeInTheDocument();
    },
  );

  it.each(["dismScan", "sfcVerify", "dismRepair", "sfcRepair", "diskScan"] as const)(
    "confirms %s before sending it to Windows",
    async (action) => {
      const tauri = mockTauri({ repair_run: RESULT });
      const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
      const start = screen.getByRole("button", { name: t(`actions.${action}.button`) });
      await user.click(start);
      const notice = screen.getByRole("alertdialog", { name: t(`actions.${action}.confirmTitle`) });
      expect(notice).toHaveAccessibleDescription(`${t("confirm.duration")} ${t("confirm.scanAdvice")}`);
      expect(tauri.callsTo("repair_run")).toEqual([]);
      const dialog = within(notice);
      await user.click(dialog.getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("repair_run")).toEqual([]);

      await user.click(start);
      await confirmRepair(user);
      await screen.findByRole("region", { name: t("result.output") });
      expect(tauri.callsTo("repair_run")).toEqual([{ action }]);
      expect(screen.queryByRole("alertdialog")).toBeNull();
    },
  );

  it("reports CHKDSK exit code 1 as repaired file system errors", async () => {
    mockTauri({ repair_run: { ...RESULT, exitCode: 1 } });
    const { user } = renderWithProviders(<RepairPage />, { language, queryData: { isAdmin: true } });
    await user.click(screen.getByRole("button", { name: t("actions.diskScan.button") }));
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.confirm") }));

    const report = within(await screen.findByRole("region", { name: t("result.title") }));
    expect(report.getByText(t("result.disk.fixed"))).toBeInTheDocument();
    expect(report.queryByText(t("result.disk.clean"))).not.toBeInTheDocument();
  });

  it("keeps the window open and prevents another native tool from starting until the command ends", async () => {
    const repair = deferred<RepairResult>();
    const tauri = mockTauri({
      repair_run: ({ progress }) => {
        progress.onmessage({ operation: "repair_run", stageIndex: 1, stageTotal: 1, percent: 27 });
        return repair.promise;
      },
      cs2bench_running: false,
      "plugin:window|destroy": undefined,
    });
    const { user } = renderWithProviders(
      <>
        <RepairPage />
        <SidebarOperationProgress />
        <Cs2CloseGuard />
      </>,
      { language, sidebar: true, queryData: { isAdmin: true } },
    );
    await user.click(screen.getByRole("button", { name: t("actions.sfcVerify.button") }));
    await confirmRepair(user);
    expect(await screen.findByRole("status")).toHaveTextContent(
      t("result.running", { action: t("actions.sfcVerify.title") }),
    );
    expect(screen.getByRole("button", { name: t("actions.dismScan.button") })).toBeDisabled();
    const progressName = i18n.t("common:progress.operations.sfcVerify");
    expect(await screen.findByRole("progressbar", { name: progressName }, { timeout: 3_000 })).toHaveAttribute(
      "aria-valuenow",
      "27",
    );

    await tauri.emit("tauri://close-requested", undefined);
    expect(await screen.findByText(t("result.closeBlocked"))).toBeInTheDocument();
    expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(0);

    repair.resolve({ ...RESULT, exitCode: 1 });
    await waitFor(() => expect(screen.getByRole("button", { name: t("actions.dismScan.button") })).toBeEnabled());
    expect(screen.getByText(t("result.followUp.sfcVerify"))).toBeInTheDocument();
    expect(screen.queryByRole("progressbar", { name: progressName })).not.toBeInTheDocument();
    await tauri.emit("tauri://close-requested", undefined);
    expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(1);
  });
});
