import { screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { cs2benchStatus, cs2Profile, cs2VideoSetting, systemInfo } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { InGameSettingsSection } from "./input-latency-section";

describe.each(TEST_LANGUAGES)("CS2 latency recommendations (%s)", (language) => {
  it.each([
    { names: ["AMD Radeon", "NVIDIA GeForce"], vendor: null, reflex: true, antiLag: true },
    { names: ["AMD Radeon", "NVIDIA GeForce"], vendor: "nvidia", reflex: true, antiLag: false },
    { names: ["AMD Radeon", "NVIDIA GeForce"], vendor: "amd", reflex: false, antiLag: true },
    { names: ["Intel Arc", "NVIDIA GeForce"], vendor: "other", reflex: false, antiLag: false },
    { names: ["AMD Radeon"], vendor: null, reflex: false, antiLag: true },
    { names: ["Intel Arc", "Unknown adapter"], vendor: null, reflex: false, antiLag: false },
  ] as const)("uses the CS2 adapter $vendor or detected cards $names", ({ names, vendor, reflex, antiLag }) => {
    const status = cs2benchStatus({ gpuVendor: vendor });
    renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: { cs2bench: status, systemInfo: systemInfo({ gpuNames: [...names] }) },
    });

    expect(Boolean(screen.queryByText(i18n.t("games:latency.reflex.title")))).toBe(reflex);
    expect(Boolean(screen.queryByText(i18n.t("games:cs2.latency.antiLag.title")))).toBe(antiLag);
    expect(screen.getByText(i18n.t("games:cs2.latency.vsync"))).toBeInTheDocument();
  });
  // Regression: an RX 580 was told to turn on Anti-Lag 2.0, and GTX 700 cards to turn on Reflex.
  it.each([
    { name: "AMD Radeon RX 580", vendor: "amd", title: "cs2.latency.antiLag.title", line: "antiLag.missing" },
    { name: "AMD Radeon RX 580", vendor: null, title: "cs2.latency.antiLag.title", line: "antiLag.missing" },
    { name: "NVIDIA GeForce GTX 770", vendor: "nvidia", title: "latency.reflex.title", line: "reflexMissing" },
    { name: "NVIDIA GeForce GTX 560 Ti", vendor: null, title: "latency.reflex.title", line: "reflexMissing" },
  ] as const)("says $name ($vendor) does not have the option", ({ name, vendor, title, line }) => {
    renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: { cs2bench: cs2benchStatus({ gpuVendor: vendor }), systemInfo: systemInfo({ gpuNames: [name] }) },
    });

    expect(screen.getByText(i18n.t(`games:${title}`))).toBeInTheDocument();
    expect(screen.getByText(i18n.t(`games:cs2.latency.${line}`))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:cs2.latency.antiLag.description"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:cs2.latency.reflex"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:cs2.latency.gpuLimit"))).not.toBeInTheDocument();
  });

  it.each(["AMD Radeon RX 6600", "AMD Radeon(TM) Graphics"])("still offers Anti-Lag 2.0 on %s", (name) => {
    renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: { cs2bench: cs2benchStatus({ gpuVendor: "amd" }), systemInfo: systemInfo({ gpuNames: [name] }) },
    });

    expect(screen.getByText(i18n.t("games:cs2.latency.antiLag.description"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cs2.latency.gpuLimit"))).toBeInTheDocument();
  });

  // Regression: the note had no padding and looked like an item of the list. jsdom cannot check the look.
  it("keeps the GPU limit note padded and grouped with the rows it refers to", () => {
    renderWithProviders(<InGameSettingsSection game="cs2" />, {
      language,
      queryData: {
        cs2bench: cs2benchStatus({ gpuVendor: null }),
        systemInfo: systemInfo({ gpuNames: ["AMD Radeon"] }),
      },
    });

    const note = screen.getByRole("note");
    expect(note).toHaveTextContent(i18n.t("games:cs2.latency.gpuLimit"));
    expect(note).toHaveClass("px-4");
    const group = within(note.parentElement!);
    expect(group.getByText(i18n.t("games:cs2.latency.antiLag.title"))).toBeInTheDocument();
    expect(group.queryByText(i18n.t("games:latency.vsync.title"))).not.toBeInTheDocument();
  });

  it("shows the saved Reflex value for the CS2 NVIDIA adapter", () => {
    const setting = cs2VideoSetting({
      key: "setting.r_low_latency",
      nvidiaOnly: true,
      currentValueLabel: "Saved value",
    });
    const status = cs2benchStatus({ gpuVendor: "nvidia", profiles: [cs2Profile({ settings: [setting] })] });
    renderWithProviders(<InGameSettingsSection game="cs2" />, { language, queryData: { cs2bench: status } });
    expect(screen.getByText("Saved value")).toBeInTheDocument();
  });
});
