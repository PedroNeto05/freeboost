import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { GpuBackups } from "@/components/restore/gpu-backups";
import { SidebarOperationProgress } from "@/components/layout/sidebar-operation-progress";
import i18n from "@/lib/i18n";
import type { GpuBackup, GpuPlan, GpuSettingsReport } from "@/lib/types";
import { actionResult } from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { GraphicsDriverSection } from "./graphics-driver-section";

const report = (vendor: "amd" | "nvidia"): GpuSettingsReport => ({
  detectionFailed: false,
  hybrid: false,
  vendors: [{ vendor, adapters: ["AMD Radeon RX 6600"], state: "ok", profileState: null, groups: [] }],
});
const PLAN: GpuPlan[] = [{ id: "a", name: "RX 6600", changes: [{ setting: "chill", from: 1, to: 0 }] }];
const BACKUPS: GpuBackup[] = [{ name: "RX 6600", changes: [{ setting: "chill", from: 0, to: 1 }] }];

describe.each(TEST_LANGUAGES)("Apply AMD driver settings (%s)", (language) => {
  const t = i18n.getFixedT(language, "graphicsDriver");
  const change = (from: "on" | "off", to: "on" | "off") =>
    t("apply.change", { setting: t("setting.chill.title"), from: t(`value.${from}`), to: t(`value.${to}`) });

  async function read() {
    const rendered = renderWithProviders(
      <>
        <GraphicsDriverSection />
        <SidebarOperationProgress />
      </>,
      { language, sidebar: true },
    );
    await rendered.user.click(screen.getByRole("button", { name: t("read") }));
    return rendered;
  }

  it("shows the exact changes, applies only after confirming and then offers Revert", async () => {
    let backups: GpuBackup[] = [];
    const applying = deferred<ReturnType<typeof actionResult>>();
    const tauri = mockTauri({
      read_gpu_settings: report("amd"),
      gpu_settings_plan: PLAN,
      gpu_backups: () => backups,
      apply_gpu_settings: () => {
        backups = BACKUPS;
        return applying.promise;
      },
    });
    const { user } = await read();
    await user.click(await screen.findByRole("button", { name: t("apply.button") }));
    const dialog = screen.getByRole("alertdialog");
    expect(within(dialog).getByText(change("on", "off"))).toBeInTheDocument();
    expect(tauri.callsTo("apply_gpu_settings")).toHaveLength(0);
    await user.click(within(dialog).getByRole("button", { name: t("apply.confirm") }));
    expect(
      await screen.findByRole(
        "progressbar",
        {
          name: i18n.t("common:progress.operations.gpuApply"),
        },
        { timeout: 3_000 },
      ),
    ).not.toHaveAttribute("aria-valuenow");
    applying.resolve(actionResult({ message: "applied" }));
    expect(await screen.findByRole("button", { name: t("apply.revert") })).toBeInTheDocument();
    expect(tauri.callsTo("apply_gpu_settings")).toEqual([{ plan: PLAN }]);
    await waitFor(() => expect(tauri.callsTo("read_gpu_settings")).toHaveLength(2));
    expect(tauri.callsTo("revert_gpu_settings")).toHaveLength(0);
  });

  it("has no Apply button when nothing needs changing", async () => {
    mockTauri({ read_gpu_settings: report("amd") });
    await read();
    expect(await screen.findByText(t("apply.nothing"))).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t("apply.button") })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t("apply.revert") })).not.toBeInTheDocument();
  });

  it("never plans or applies on NVIDIA", async () => {
    const tauri = mockTauri({ read_gpu_settings: report("nvidia") });
    await read();
    expect(await screen.findByText(t("vendor.nvidia"))).toBeInTheDocument();
    expect(screen.queryByText(t("apply.nothing"))).not.toBeInTheDocument();
    expect(tauri.callsTo("gpu_settings_plan")).toHaveLength(0);
  });

  it("shows why the plan could not be read", async () => {
    mockTauri({ read_gpu_settings: report("amd"), gpu_settings_plan: rejectWith("backend reason") });
    await read();
    expect(await screen.findByText("backend reason")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t("apply.button") })).not.toBeInTheDocument();
  });

  it("lists the backup on the Restore page and reverts it on click", async () => {
    let backups = BACKUPS;
    const tauri = mockTauri({
      gpu_backups: () => backups,
      revert_gpu_settings: () => {
        backups = [];
        return actionResult({ message: "reverted" });
      },
    });
    const { user } = renderWithProviders(<GpuBackups />, { language });
    expect(await screen.findByText(change("off", "on"))).toBeInTheDocument();
    expect(tauri.callsTo("revert_gpu_settings")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: t("apply.revert") }));
    await waitFor(() => expect(screen.queryByText(t("apply.backups"))).not.toBeInTheDocument());
    expect(tauri.callsTo("revert_gpu_settings")).toHaveLength(1);
  });
});
