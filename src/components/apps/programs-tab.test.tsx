import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { formatBytes } from "@/lib/format";
import i18n from "@/lib/i18n";
import type { ActionResult, InstalledProgram, ProgramsReport } from "@/lib/types";
import { actionResult, daysAgo, installedProgram, programsReport } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { ProgramsTab } from "./programs-tab";

const MIB = 1024 ** 2;
const program = (name: string, overrides: Partial<InstalledProgram> = {}) =>
  installedProgram({ id: `id:${name}`, name, ...overrides });

const oldTool = program("Old Tool", { lastUsed: daysAgo(300), sizeBytes: 50 * MIB });
const neverUsed = program("Never Used", { lastUsed: null, installedAt: daysAgo(400), sizeBytes: 900 * MIB });
const dailyApp = program("Daily App", { lastUsed: daysAgo(1), sizeBytes: 10 * MIB, publisher: "Daily Inc." });
const newApp = program("New App", { lastUsed: null, installedAt: daysAgo(2), sizeBytes: 20 * MIB });
const vcRedist = program("Visual C++ Redistributable", { kind: "runtime", lastUsed: null, sizeBytes: 30 * MIB });
const gpuDriver = program("Graphics Driver", { kind: "driver", lastUsed: null, sizeBytes: 600 * MIB });
const steam = program("Steam", { protected: true, lastUsed: null, sizeBytes: 400 * MIB });
const lockedTool = program("Locked Tool", { canUninstall: false, lastUsed: null, sizeBytes: 1 * MIB });

const ALL = [dailyApp, steam, vcRedist, oldTool, lockedTool, newApp, gpuDriver, neverUsed];
const report = (programs: InstalledProgram[] = ALL, overrides: Partial<ProgramsReport> = {}) =>
  programsReport({ programs, ...overrides });

/** Rows of the programs list (toasts are list items too, so the search is scoped to the list). */
const rows = () =>
  within(screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") })).getAllByRole("listitem");

/** Names of the rows in the order they are shown. */
function rowNames(): string[] {
  const names = [...ALL, program("Mystery")].map((p) => p.name);
  return rows().map((row) => names.find((n) => row.textContent?.startsWith(n)) ?? `? ${row.textContent}`);
}

function rowOf(name: string): HTMLElement {
  const row = rows().find((r) => r.textContent?.startsWith(name));
  if (!row) throw new Error(`No row for ${name}`);
  return row;
}

const usage = (name: string) => rowOf(name).textContent;

const uninstallButton = (name: string) =>
  within(rowOf(name)).getByRole("button", { name: i18n.t("apps:programs.uninstall") });

/** Paragraph rendered by <Trans> from a translation with tags (`<num>2</num> programs ...`). */
const textOf = (translation: string) => {
  const text = translation.replace(/<\/?\w+>/g, "");
  return screen.getByText((_, el) => el?.tagName === "P" && el.textContent === text);
};

const option = (key: "normal" | "complete") =>
  screen.getByRole("radio", { name: i18n.t(`apps:programs.confirm.${key}`) });

describe.each(TEST_LANGUAGES)("ProgramsTab (%s)", (language) => {
  const render = (data: ProgramsReport = report()) =>
    renderWithProviders(<ProgramsTab />, { language, queryData: { programs: data }, pageScroll: true });

  it("lists forgotten programs first and what can't be removed last", () => {
    render();

    expect(screen.getByRole("list", { name: i18n.t("apps:programs.listLabel") })).toBeInTheDocument();
    expect(rowNames().slice(0, 4)).toEqual(["Never Used", "Old Tool", "Daily App", "New App"]);
    expect(rowNames().slice(4).sort()).toEqual([
      "Graphics Driver",
      "Locked Tool",
      "Steam",
      "Visual C++ Redistributable",
    ]);
  });

  it("shows when each program was last used", () => {
    render();

    expect(usage("Old Tool")).toContain(i18n.t("apps:usage.notUsedFor", { count: 300, days: "300" }));
    expect(usage("Never Used")).toContain(i18n.t("apps:usage.noRecord"));
    expect(usage("Daily App")).toContain(i18n.t("apps:usage.yesterday"));
    expect(usage("New App")).toContain(i18n.t("apps:usage.installedAgo", { count: 2, days: "2" }));
    expect(usage("Visual C++ Redistributable")).toContain(i18n.t("apps:usage.runtime"));
    expect(usage("Graphics Driver")).toContain(i18n.t("apps:usage.driver"));
    expect(usage("Steam")).toContain(i18n.t("apps:usage.protected"));
  });

  it("shows publisher, version and size, with a fallback for an unknown publisher", () => {
    render(report([dailyApp, program("Mystery", { publisher: "", version: null, sizeBytes: null })]));

    expect(within(rowOf("Daily App")).getByText(`Daily Inc. · 24.08 · ${formatBytes(10 * MIB)}`)).toBeInTheDocument();
    expect(within(rowOf("Mystery")).getByText(i18n.t("apps:unknownPublisher"))).toBeInTheDocument();
  });

  it("counts the programs that look forgotten", () => {
    render();
    // Old Tool and Never Used; Locked Tool blocks removal, so it is not suggested.
    expect(textOf(i18n.t("apps:programs.summary.candidates", { count: 2, days: "60" }))).toBeInTheDocument();
  });

  it("only says there are no removal suggestions when a newly installed app has never run", () => {
    render(report([dailyApp, newApp, steam]));
    const summary = language === "en" ? "No programs suggested for removal." : "Nenhum programa sugerido para remoção.";
    expect(screen.getByText(summary)).toBeInTheDocument();
  });

  it("explains where the last use comes from in the info popover", async () => {
    const { user } = render(report([dailyApp], { trackingEnabled: true, prefetchRead: true }));
    expect(screen.queryByText(i18n.t("apps:programs.info.source"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:programs.info.needsAdmin"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:programs.info.trackingOff"))).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("apps:programs.info.label") }));
    expect(await screen.findByText(i18n.t("apps:programs.info.source"))).toBeInTheDocument();
  });

  it.each([
    [{ trackingEnabled: true, prefetchRead: false }, "needsAdmin"],
    [{ trackingEnabled: false, prefetchRead: true }, "trackingOff"],
  ] as const)("warns inline when last use tracking is incomplete (%o)", (flags, key) => {
    render(report([dailyApp], flags));
    expect(screen.getByText(i18n.t(`apps:programs.info.${key}`))).toBeInTheDocument();
  });

  it("sorts by size and by name", async () => {
    const { user } = render();
    const sortGroup = screen.getByRole("radiogroup", { name: i18n.t("apps:programs.sortLabel") });
    expect(within(sortGroup).getByRole("radio", { name: i18n.t("apps:programs.sort.usage") })).toBeChecked();

    await user.click(within(sortGroup).getByRole("radio", { name: i18n.t("apps:programs.sort.size") }));
    expect(rowNames().slice(0, 3)).toEqual(["Never Used", "Graphics Driver", "Steam"]);

    await user.click(within(sortGroup).getByRole("radio", { name: i18n.t("apps:programs.sort.name") }));
    expect(rowNames()).toEqual(ALL.map((p) => p.name).sort((a, b) => a.localeCompare(b)));

    await user.click(within(sortGroup).getByRole("radio", { name: i18n.t("apps:programs.sort.usage") }));
    expect(rowNames()[0]).toBe("Never Used");
  });

  it("searches by name or publisher, ignoring case", async () => {
    const { user } = render();
    const search = screen.getByRole("searchbox", { name: i18n.t("apps:programs.searchLabel") });

    await user.type(search, "old");
    await waitFor(() => expect(rowNames()).toEqual(["Old Tool"]));

    await user.clear(search);
    await user.type(search, "DAILY INC");
    await waitFor(() => expect(rowNames()).toEqual(["Daily App"]));
  });

  it("says nothing matches the search", async () => {
    const { user } = render();

    await user.type(screen.getByRole("searchbox", { name: i18n.t("apps:programs.searchLabel") }), "zzz");

    expect(await screen.findByText(i18n.t("apps:search.noMatch", { query: "zzz" }))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("apps:programs.noneFound"))).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: i18n.t("apps:programs.listLabel") })).not.toBeInTheDocument();
  });

  it("shows the empty state when no program is installed", () => {
    render(report([]));

    expect(screen.getByText(i18n.t("apps:programs.noneFound"))).toBeInTheDocument();
  });

  it("shows the controls without a loading state while the list is read", () => {
    mockTauri({ programs_list: () => new Promise<ProgramsReport>(() => {}) });
    renderWithProviders(<ProgramsTab />, { language, pageScroll: true });

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:programs.noneFound"))).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("common:actions.refresh") })).toBeInTheDocument();
  });

  it("shows the backend error and reads the list again on retry", async () => {
    const tauri = mockTauri({ programs_list: rejectWith("Registry unavailable") });
    const { user } = renderWithProviders(<ProgramsTab />, { language, pageScroll: true });

    expect(await screen.findByText("Registry unavailable")).toBeInTheDocument();
    tauri.on("programs_list", report([oldTool]));
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));

    await waitFor(() => expect(rowNames()).toEqual(["Old Tool"]));
    expect(tauri.callsTo("programs_list")).toHaveLength(2);
  });

  it("refreshes the list on demand", async () => {
    const tauri = mockTauri({ programs_list: report([oldTool, dailyApp]) });
    const { user } = render(report([oldTool]));

    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.refresh") }));

    await waitFor(() => expect(rowNames()).toEqual(["Old Tool", "Daily App"]));
    expect(tauri.callsTo("programs_list")).toHaveLength(1);
  });

  it("opens the official uninstaller only after confirming", async () => {
    const tauri = mockTauri({ programs_uninstall: actionResult({ message: "Uninstaller of Old Tool opened" }) });
    const { user } = render();

    // Cancel: nothing runs.
    await user.click(uninstallButton("Old Tool"));
    let dialog = await screen.findByRole("alertdialog", {
      name: i18n.t("apps:programs.confirm.title", { name: "Old Tool" }),
    });
    expect(
      within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.normal") }),
    ).not.toHaveAccessibleDescription();
    expect(
      within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.automatic") }),
    ).not.toHaveAccessibleDescription();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("programs_uninstall")).toEqual([]);

    // Confirm: the uninstaller is opened and the backend message shows with the hint.
    await user.click(uninstallButton("Old Tool"));
    dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.confirm.open") }));

    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: oldTool.id, complete: false }]));
    expect(await screen.findByText("Uninstaller of Old Tool opened")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("apps:programs.toast.openedHint"))).toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it.each([
    ["Visual C++ Redistributable", "runtimeWarning"],
    ["Graphics Driver", "driverWarning"],
  ] as const)("warns before uninstalling %s", async (name, warning) => {
    mockTauri({});
    const { user } = render();

    await user.click(uninstallButton(name));

    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText(i18n.t(`apps:programs.confirm.${warning}`))).toBeInTheDocument();
  });

  it("shows no extra warning for a regular program", async () => {
    const { user } = render();

    await user.click(uninstallButton("Old Tool"));

    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).queryByText(i18n.t("apps:programs.confirm.runtimeWarning"))).not.toBeInTheDocument();
    expect(within(dialog).queryByText(i18n.t("apps:programs.confirm.driverWarning"))).not.toBeInTheDocument();
  });

  it("offers the complete uninstall as a choice, with Normal as the default every time", async () => {
    const tauri = mockTauri({ programs_uninstall: actionResult() });
    const { user } = render();

    await user.click(uninstallButton("Old Tool"));
    await screen.findByRole("alertdialog");
    expect(option("normal")).toBeChecked();
    expect(option("complete")).toHaveAccessibleDescription(i18n.t("apps:programs.confirm.completeHint"));
    await user.click(option("complete"));
    await user.click(screen.getByRole("button", { name: i18n.t("apps:programs.confirm.open") }));
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: oldTool.id, complete: true }]));

    await waitFor(() => expect(uninstallButton("Daily App")).toBeEnabled());
    await user.click(uninstallButton("Daily App"));
    await screen.findByRole("alertdialog");
    expect(option("normal")).toBeChecked();
  });

  it.each(["runtime", "driver", "windows", "security", "game", "freeBoost", "unsupported"] as const)(
    "says why the complete uninstall is not available (%s)",
    async (completeBlocked) => {
      const { user } = render(report([program("Old Tool", { completeBlocked })]));

      await user.click(uninstallButton("Old Tool"));

      const complete = await screen.findByRole("radio", { name: i18n.t("apps:programs.confirm.complete") });
      expect(complete).toBeDisabled();
      expect(complete).toHaveAccessibleDescription(i18n.t(`apps:programs.confirm.blocked.${completeBlocked}`));
      expect(screen.getByRole("radio", { name: i18n.t("apps:programs.confirm.normal") })).toBeChecked();
    },
  );

  it("never offers to uninstall protected programs or programs that block removal", () => {
    render();

    expect(within(rowOf("Steam")).getByText(i18n.t("apps:programs.protected"))).toBeInTheDocument();
    expect(within(rowOf("Steam")).queryByRole("button")).not.toBeInTheDocument();

    const locked = within(rowOf("Locked Tool")).getByText(i18n.t("apps:programs.notRemovable"));
    expect(locked).toHaveAttribute("title", i18n.t("apps:programs.notRemovableHint"));
    expect(within(rowOf("Locked Tool")).queryByRole("button")).not.toBeInTheDocument();
  });

  it("disables every Uninstall button while the uninstaller is being opened", async () => {
    let finish!: (result: ActionResult) => void;
    mockTauri({ programs_uninstall: () => new Promise((resolve) => (finish = resolve)) });
    const { user } = render();

    await user.click(uninstallButton("Old Tool"));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: i18n.t("apps:programs.confirm.open"),
      }),
    );

    await waitFor(() => expect(uninstallButton("Daily App")).toBeDisabled());
    expect(uninstallButton("Old Tool")).toBeDisabled();

    finish(actionResult());
    await waitFor(() => expect(uninstallButton("Daily App")).toBeEnabled());
  });

  it("shows the backend message when the uninstaller can't be opened", async () => {
    mockTauri({ programs_uninstall: actionResult({ ok: false, message: "Uninstaller not found" }) });
    const { user } = render();

    await user.click(uninstallButton("Old Tool"));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: i18n.t("apps:programs.confirm.open"),
      }),
    );

    expect(await screen.findByText(i18n.t("apps:programs.toast.openFailed"))).toBeInTheDocument();
    expect(screen.getByText("Uninstaller not found")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("apps:programs.toast.openedHint"))).not.toBeInTheDocument();
  });

  it("shows the backend error when uninstalling fails", async () => {
    mockTauri({ programs_uninstall: rejectWith("Access denied") });
    const { user } = render();

    await user.click(uninstallButton("Old Tool"));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: i18n.t("apps:programs.confirm.open"),
      }),
    );

    expect(await screen.findByText(i18n.t("apps:programs.toast.openFailed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied")).toBeInTheDocument();
    await waitFor(() => expect(uninstallButton("Old Tool")).toBeEnabled());
  });
});
