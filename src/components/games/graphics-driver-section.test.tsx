import { screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import type { GpuSettingsReport, GpuVendorSettings } from "@/lib/types";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { GraphicsDriverSection } from "./graphics-driver-section";
import { currentValue, gpuFamily, recommendations, settingStatus } from "./graphics-driver-settings";

function vendor(overrides: Partial<GpuVendorSettings> = {}): GpuVendorSettings {
  return { vendor: "amd", adapters: ["AMD Radeon RX 6600"], state: "ok", profileState: null, groups: [], ...overrides };
}

function snapshot(...vendors: GpuVendorSettings[]): GpuSettingsReport {
  return { vendors, detectionFailed: false, hybrid: vendors.length > 1 };
}

describe.each(TEST_LANGUAGES)("Graphics driver (%s)", (language) => {
  it("reads explicitly and compares AMD global settings and NVIDIA CS2 settings separately", async () => {
    const tauri = mockTauri({
      read_gpu_settings: snapshot(
        vendor({
          groups: [
            {
              scope: "global",
              name: "AMD Radeon RX 6600",
              readings: {
                antiLag: { state: "value", raw: 0 },
                chill: { state: "value", raw: 1 },
                boost: { state: "unsupported" },
                sharpening: { state: "value", raw: 1 },
                anisotropic: { state: "apiError" },
              },
            },
          ],
        }),
        vendor({
          vendor: "nvidia",
          adapters: ["GeForce"],
          groups: [
            { scope: "global", name: null, readings: { vsync: { state: "value", raw: 0x08416747 } } },
            { scope: "cs2", name: null, readings: { vsync: { state: "value", raw: 0x47814940 } } },
          ],
        }),
      ),
    });
    const { user } = renderWithProviders(<GraphicsDriverSection />, { language });
    const t = i18n.getFixedT(language, "graphicsDriver");
    expect(screen.getByRole("heading", { name: t("title") })).toBeInTheDocument();
    expect(screen.queryByText(t("description"))).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: t("info") }));
    expect(await screen.findByText(t("description"))).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(tauri.callsTo("read_gpu_settings")).toHaveLength(0);
    await user.click(screen.getByRole("button", { name: t("read") }));

    expect(await screen.findByText(t("hybrid"))).toBeInTheDocument();
    expect(screen.getByText(t("amdScope"))).toBeInTheDocument();
    const amd = screen.getByRole("table", {
      name: t("namedGroup", { scope: t("scope.global"), name: "AMD Radeon RX 6600" }),
    });
    const nvidia = screen.getByRole("table", { name: t("scope.cs2") });
    expect(within(amd).getAllByText(t("status.matches"))).toHaveLength(1);
    expect(within(amd).getAllByText(t("status.improve"))).toHaveLength(1);
    expect(within(amd).getByRole("cell", { name: t("status.preference") })).toBeInTheDocument();
    expect(within(amd).getByText(t("value.unsupported"))).toBeInTheDocument();
    expect(within(amd).getByText(t("value.apiError"))).toBeInTheDocument();
    expect(within(nvidia).getByText(t("value.on"))).toBeInTheDocument();
    expect(within(nvidia).getByText(t("value.syncChoice"))).toBeInTheDocument();
    expect(within(nvidia).getAllByText(t("status.manual")).length).toBeGreaterThan(0);
    expect(within(amd).queryByText(t("path.amdGlobal"))).not.toBeInTheDocument();
    expect(within(amd).queryByText(t("evidence.documented"))).not.toBeInTheDocument();
    const amdGroupTitle = t("namedGroup", { scope: t("scope.global"), name: "AMD Radeon RX 6600" });
    await user.click(screen.getByRole("button", { name: t("pathInfo", { group: amdGroupTitle }) }));
    expect(await screen.findByText(t("path.amdGlobal"))).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.click(
      within(amd).getByRole("button", { name: t("recommendationInfo", { setting: t("setting.antiLag.title") }) }),
    );
    expect(await screen.findByText(t("evidence.documented"))).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(tauri.callsTo("read_gpu_settings")).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: t("scope.global") }));
    const nvidiaGlobal = screen.getByRole("table", { name: t("scope.global") });
    expect(within(nvidiaGlobal).getByText(t("setting.shaderCache.title"))).toBeInTheDocument();
    // Specific paths stay on their rows even when the group path lives in (i).
    expect(within(nvidiaGlobal).getByText(t("path.nvidiaGsync"))).toBeInTheDocument();
    expect(within(nvidiaGlobal).queryByText(t("path.nvidiaGlobal"))).not.toBeInTheDocument();
    expect(tauri.callsTo("read_gpu_settings")).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: t("reread") }));
    expect(tauri.callsTo("read_gpu_settings")).toHaveLength(2);
  });

  it("moves the FreeSync VRR tip into the FreeSync recommendation popover", async () => {
    mockTauri({ read_gpu_settings: snapshot(vendor()) });
    const t = i18n.getFixedT(language, "graphicsDriver");
    const { user } = renderWithProviders(<GraphicsDriverSection />, { language });
    await user.click(screen.getByRole("button", { name: t("read") }));
    expect(await screen.findByText(t("amdScope"))).toBeInTheDocument();
    expect(screen.queryByText(t("amdVrr"))).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: t("scope.display") }));
    const display = screen.getByRole("table", { name: t("scope.display") });
    await user.click(
      within(display).getByRole("button", { name: t("recommendationInfo", { setting: t("setting.freeSync.title") }) }),
    );
    expect(await screen.findByText(t("evidence.documented"))).toBeInTheDocument();
    expect(screen.getByText(t("amdVrr"))).toBeInTheDocument();
    await user.keyboard("{Escape}");
  });

  it.each(["missingLibrary", "oldDriver", "unsupported", "apiError"] as const)(
    "keeps recommendations when the vendor API reports %s",
    async (state) => {
      mockTauri({ read_gpu_settings: snapshot(vendor({ state })) });
      const t = i18n.getFixedT(language, "graphicsDriver");
      const { user } = renderWithProviders(<GraphicsDriverSection />, { language });
      await user.click(screen.getByRole("button", { name: t("read") }));
      expect(await screen.findByText(t(`state.${state}`))).toBeInTheDocument();
      expect(screen.getByText(t("setting.antiLag.reason"))).toBeInTheDocument();
      expect(screen.getAllByText(t("status.manual"))).toHaveLength(10);
    },
  );

  it("never tells an RX 580 to turn off the driver Anti-Lag it depends on", async () => {
    const name = "Radeon RX 580 Series";
    mockTauri({
      read_gpu_settings: snapshot(
        vendor({
          adapters: [name],
          groups: [{ scope: "global", name, readings: { antiLag: { state: "value", raw: 1 } } }],
        }),
      ),
    });
    const t = i18n.getFixedT(language, "graphicsDriver");
    const { user } = renderWithProviders(<GraphicsDriverSection />, { language });
    await user.click(screen.getByRole("button", { name: t("read") }));
    expect(await screen.findByText(t("setting.antiLag.reasonOlder"))).toBeInTheDocument();
    expect(screen.queryByText(t("setting.antiLag.reason"))).not.toBeInTheDocument();
    expect(screen.queryByText(t("status.improve"))).not.toBeInTheDocument();
  });

  it("distinguishes unsupported hardware, a failed detection and an IPC rejection", async () => {
    const tauri = mockTauri({ read_gpu_settings: snapshot() });
    const t = i18n.getFixedT(language, "graphicsDriver");
    const { user } = renderWithProviders(<GraphicsDriverSection />, { language });
    await user.click(screen.getByRole("button", { name: t("read") }));
    expect(await screen.findByText(t("noCard"))).toBeInTheDocument();
    tauri.on("read_gpu_settings", { ...snapshot(), detectionFailed: true });
    await user.click(screen.getByRole("button", { name: t("reread") }));
    expect(await screen.findByText(t("state.apiError"))).toBeInTheDocument();
    expect(screen.queryByText(t("noCard"))).not.toBeInTheDocument();
    tauri.on("read_gpu_settings", rejectWith("IPC error"));
    await user.click(screen.getByRole("button", { name: t("reread") }));
    expect(await screen.findByText(t("state.apiError"))).toBeInTheDocument();
  });
});

describe("Driver value mapping", () => {
  it("uses vendor enum values, rendering unknown codes as manual checks", () => {
    expect(currentValue("waitForRefresh", { state: "value", raw: 1 })).toEqual({ label: "offUnlessApp" });
    expect(currentValue("antiAliasing", { state: "value", raw: 2 })).toEqual({ label: "override" });
    expect(currentValue("tessellation", { state: "value", raw: 0 })).toEqual({ label: "amdOptimized" });
    expect(currentValue("scalingMode", { state: "value", raw: 0 })).toEqual({ label: "aspect" });
    expect(currentValue("textureQuality", { state: "value", raw: 0xfffffff6 })).toEqual({ label: "highQuality" });
    expect(currentValue("maxFrameRate", { state: "value", raw: 144 })).toEqual({ label: "fps", number: 144 });
    expect(currentValue("maxFrameRate", { state: "value", raw: 1024 })).toEqual({ label: "unknown" });
    expect(currentValue("shaderCache", { state: "value", raw: 16384 })).toEqual({ label: "mb", number: 16384 });
    const antiLag = recommendations("amd", "global", "newer").find((row) => row.id === "antiLag")!;
    expect(settingStatus(antiLag, currentValue("antiLag", { state: "value", raw: 3 }).label)).toBe("manual");
  });
});

describe("Card family", () => {
  it.each([
    ["AMD Radeon RX 480", "older"],
    ["Radeon RX 580 Series", "older"],
    ["AMD Radeon RX 580 2048SP", "older"],
    ["Radeon RX 550", "older"],
    ["Radeon RX Vega 56", "older"],
    ["AMD Radeon(TM) Vega 8 Graphics", "older"],
    ["AMD Radeon VII", "older"],
    ["AMD Radeon R9 390", "older"],
    ["AMD Radeon RX 5500", "newer"],
    ["AMD Radeon RX 5700 XT", "newer"],
    ["AMD Radeon RX 6600", "newer"],
    ["AMD Radeon RX 7800 XT", "newer"],
    ["AMD Radeon RX 9070", "newer"],
    ["AMD Radeon 780M Graphics", "newer"],
    ["AMD Radeon(TM) Graphics", "unknown"],
    ["Some future adapter", "unknown"],
  ])("AMD %s is %s", (name, family) => {
    expect(gpuFamily("amd", [name])).toBe(family);
  });

  it.each([
    ["NVIDIA GeForce RTX 4070", "newer"],
    ["NVIDIA GeForce GTX 970", "newer"],
    ["NVIDIA GeForce GTX 1650", "newer"],
    ["NVIDIA GeForce GT 1030", "newer"],
    ["NVIDIA GeForce GTX 770", "older"],
    ["NVIDIA GeForce GTX 560 Ti", "older"],
    ["NVIDIA GeForce GT 710", "older"],
    ["NVIDIA GeForce GTX 750 Ti", "unknown"],
    ["NVIDIA GeForce MX150", "unknown"],
  ])("NVIDIA %s is %s", (name, family) => {
    expect(gpuFamily("nvidia", [name])).toBe(family);
  });

  it("stays unknown for mixed or missing adapters, and never flags unknown cards as improvable", () => {
    expect(gpuFamily("amd", ["AMD Radeon RX 6600", "AMD Radeon RX 580"])).toBe("unknown");
    expect(gpuFamily("amd", [])).toBe("unknown");
    for (const family of ["older", "unknown"] as const) {
      const [antiLag] = recommendations("amd", "global", family);
      expect(settingStatus(antiLag!, "on")).toBe("preference");
      expect(settingStatus(antiLag!, "off")).toBe("preference");
    }
    expect(recommendations("nvidia", "cs2", "older")[0]!.recommended).toBe("onOrUltra");
    expect(recommendations("nvidia", "cs2", "newer")[0]!.recommended).toBe("off");
  });

  it("does not flag driver switches without proven effect or a monitor without VRR", () => {
    const rows = [...recommendations("amd", "global", "newer"), ...recommendations("amd", "display", "newer")];
    for (const id of ["antiAliasing", "anisotropic", "freeSync"]) {
      const row = rows.find((item) => item.id === id)!;
      expect(settingStatus(row, "off")).toBe("preference");
    }
  });
});
