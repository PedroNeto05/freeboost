import { screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import type { Cs2AutoexecStatus } from "@/lib/types";
import { mockTauri, rejectWith } from "@/test/tauri";
import { renderWithProviders, TEST_LANGUAGES, type QueryData } from "@/test/render";
import { LAUNCH_GROUPS, LAUNCH_OPTIONS, type LaunchOptionId } from "@/lib/cs2-launch-options";
import { Cs2LaunchOptionsSection } from "./cs2-launch-options-section";

const autoexecStatus = (overrides: Partial<Cs2AutoexecStatus> = {}): Cs2AutoexecStatus => ({
  installed: true,
  cfgFound: true,
  cfgRunsAutoexec: false,
  cfgHasUnbindall: false,
  file: "missing",
  runsCfg: false,
  block: null,
  blockDamaged: false,
  createdByApp: false,
  ...overrides,
});
const created = autoexecStatus({ file: "exists", runsCfg: true, block: "minhacfg", createdByApp: true });

const autoexecText = (key: "create" | "createButton" | "addButton" | "updateButton" | "undoButton" | "checkAgain") =>
  i18n.t(`games:launchOptions.autoexec.${key}`);
const button = (key: Parameters<typeof autoexecText>[0]) => screen.getByRole("button", { name: autoexecText(key) });
const queryButton = (key: Parameters<typeof autoexecText>[0]) =>
  screen.queryByRole("button", { name: autoexecText(key) });

/** Ticks +exec, types the name and, if asked, ticks "Create autoexec.cfg". */
async function typeCfg(language: "en" | "pt-BR", name: string, create: boolean) {
  const view = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
  await view.user.click(optionCheckbox("+exec"));
  await view.user.type(
    screen.getByRole("textbox", { name: i18n.t("games:launchOptions.items.exec.valueLabel") }),
    name,
  );
  if (create) await view.user.click(optionCheckbox(autoexecText("create")));
  return view;
}

const outputBox = () =>
  screen.getByRole<HTMLInputElement>("textbox", { name: i18n.t("games:launchOptions.outputLabel") });
const copyButton = () => screen.getByRole("button", { name: i18n.t("games:launchOptions.copyButton") });
const optionCheckbox = (token: string) => screen.getByRole("checkbox", { name: token });
const lineCopy = (token: string) =>
  screen.getByRole("button", { name: i18n.t("games:launchOptions.copyOption", { name: token }) });
const queryInfo = (token: string) =>
  screen.queryByRole("button", { name: i18n.t("games:launchOptions.infoButton", { name: token }) });
const noteText = (id: "fpsMax" | "insecure" | "high") => i18n.t(`games:launchOptions.items.${id}.note`);
const valueLabel = (id: LaunchOptionId) => i18n.t(`games:launchOptions.items.${id as "exec"}.valueLabel`);
const field = (id: LaunchOptionId) => screen.getByLabelText<HTMLInputElement>(valueLabel(id));

const hintText = (key: "pair" | "noborder") => i18n.t(`games:launchOptions.hints.${key}`);
const errorText = (key: "required" | "invalidNumber" | "invalidAddress") =>
  i18n.t(`games:launchOptions.validation.${key}`);
const suggested = (id: LaunchOptionId) => [...field(id).list!.querySelectorAll("option")].map((o) => o.value);

const SAMPLES: Partial<Record<LaunchOptionId, string>> = {
  fpsMax: "400",
  exec: "practice",
  width: "1280",
  height: "960",
  x: "0",
  y: "10",
  freq: "240",
  refresh: "144",
  displayIndex: "1",
  threads: "8",
  mainThreadPriority: "2",
  language: "brazilian",
  map: "de_dust2",
  connect: "192.168.0.10:27015",
};

describe.each(TEST_LANGUAGES)("Cs2LaunchOptionsSection (%s)", (language) => {
  it("explains every option in both languages", () => {
    for (const lng of ["en", "pt-BR"] as const) {
      for (const item of LAUNCH_OPTIONS) {
        const keys = ["description", ...(item.note ? ["note"] : []), ...(item.param ? ["valueLabel"] : [])];
        for (const key of keys) {
          const text = i18n.getResource(lng, "games", `launchOptions.items.${item.id}.${key}`);
          expect(typeof text, `${lng} ${item.id}.${key}`).toBe("string");
          expect((text as string).trim().length, `${lng} ${item.id}.${key}`).toBeGreaterThan(0);
        }
      }
    }
  });

  it("shows every option at once, with only +fps_max 999 ticked and nothing collapsed", () => {
    const { container } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });

    expect(screen.getByRole("heading", { level: 2, name: i18n.t("games:launchOptions.title") })).toBeInTheDocument();
    for (const item of LAUNCH_OPTIONS) {
      expect(optionCheckbox(item.token)).toBeVisible();
      expect(lineCopy(item.token)).toBeInTheDocument();
      expect(queryInfo(item.token) !== null).toBe(Boolean(item.note));
    }
    expect(screen.getAllByRole("checkbox")).toHaveLength(LAUNCH_OPTIONS.length);
    expect(screen.getAllByRole("checkbox", { checked: true })).toEqual([optionCheckbox("+fps_max")]);
    expect(container.querySelector('[data-slot="collapsible"]')).toBeNull();
    for (const group of LAUNCH_GROUPS) {
      expect(screen.getByRole("group", { name: i18n.t(`games:launchOptions.groups.${group}`) })).toBeInTheDocument();
    }
    expect(screen.getAllByText(i18n.t("games:launchOptions.screenPriority"))).toHaveLength(1);
    expect(outputBox()).toHaveAttribute("readonly");
    expect(outputBox()).toHaveValue("+fps_max 999");
    // The explanation of the ticked default stays behind (i).
    expect(screen.queryByText(noteText("fpsMax"))).not.toBeInTheDocument();
    for (const step of ["one", "two", "three", "four"] as const) {
      expect(screen.getByText(i18n.t(`games:launchOptions.steps.${step}`))).toBeInTheDocument();
    }
  });

  it("lets every option be ticked, go into the line and be copied on its own", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgFound: false }) });
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    await user.click(optionCheckbox("+fps_max"));

    for (const item of LAUNCH_OPTIONS) {
      await user.click(optionCheckbox(item.token));
      expect(optionCheckbox(item.token)).toBeChecked();
      const value = SAMPLES[item.id];
      if (item.id === "language") {
        await user.click(screen.getByRole("combobox", { name: valueLabel("language") }));
        const brazilian = new Intl.DisplayNames([language], { type: "language" }).of("pt-BR")!;
        await user.click(screen.getByRole("option", { name: brazilian }));
      } else if (value !== undefined) {
        await user.clear(field(item.id));
        await user.type(field(item.id), value);
      }
      const expected = value === undefined ? item.token : `${item.token} ${value}`;
      expect(outputBox()).toHaveValue(expected);
      await user.click(lineCopy(item.token));
      await expect(navigator.clipboard.readText()).resolves.toBe(expected);
      await user.click(copyButton());
      await expect(navigator.clipboard.readText()).resolves.toBe(expected);
      await user.click(optionCheckbox(item.token));
    }
    expect(outputBox()).toHaveValue("");
  }, 120_000);

  it("keeps risky option warnings in the info popover without duplicating them on the line", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    expect(screen.queryByText(noteText("insecure"))).not.toBeInTheDocument();
    await user.click(optionCheckbox("-insecure"));
    expect(screen.queryByText(noteText("insecure"))).not.toBeInTheDocument();
    await user.click(queryInfo("-insecure")!);
    expect(await screen.findByRole("dialog")).toHaveTextContent(noteText("insecure"));
  });

  it("opens and closes (i) with the keyboard", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    const info = queryInfo("-high")!;
    info.focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByRole("dialog")).toHaveTextContent(noteText("high"));
    expect(optionCheckbox("-high")).not.toBeChecked();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(info).toHaveFocus();
  });

  it("unticks the rival of a conflicting option and warns about lone -w and -noborder", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    for (const [first, second] of [
      ["-fullscreen", "-windowed"],
      ["-vulkan", "-dx11"],
      ["-freq", "-refresh"],
      ["-worldwide", "-perfectworld"],
    ]) {
      await user.click(optionCheckbox(first));
      await user.click(optionCheckbox(second));
      expect(optionCheckbox(first)).not.toBeChecked();
      expect(optionCheckbox(second)).toBeChecked();
    }

    await user.click(optionCheckbox("-windowed"));
    await user.click(optionCheckbox("-w"));
    expect(screen.getByText(hintText("pair"))).toBeVisible();
    await user.click(optionCheckbox("-h"));
    expect(screen.queryByText(hintText("pair"))).not.toBeInTheDocument();

    await user.click(optionCheckbox("-noborder"));
    expect(screen.getByText(hintText("noborder"))).toBeVisible();
    await user.click(optionCheckbox("-windowed"));
    expect(screen.queryByText(hintText("noborder"))).not.toBeInTheDocument();
  });

  it("accepts 0 with a warning and keeps other limits silent", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    await user.clear(field("fpsMax"));
    await user.type(field("fpsMax"), "0");
    expect(field("fpsMax")).toHaveAttribute("aria-invalid", "false");
    // The explanation is only about 0, not a repeat of the description.
    expect(noteText("fpsMax")).toContain("0");
    expect(noteText("fpsMax")).not.toContain(i18n.t("games:launchOptions.items.fpsMax.description"));
    expect(screen.getByText(noteText("fpsMax"))).toBeVisible();
    expect(outputBox()).toHaveValue("+fps_max 0");
    expect(copyButton()).toBeEnabled();
    await user.clear(field("fpsMax"));
    await user.type(field("fpsMax"), "390");
    expect(screen.queryByText(noteText("fpsMax"))).not.toBeInTheDocument();
    expect(outputBox()).toHaveValue("+fps_max 390");
  });

  it("keeps one output bar, stuck to the bottom of the options card", () => {
    renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    const outputs = screen.getAllByRole("textbox", { name: i18n.t("games:launchOptions.outputLabel") });
    expect(outputs).toHaveLength(1);
    const bar = outputs[0].closest<HTMLElement>("[data-launch-output]")!;
    expect(bar).toContainElement(copyButton());
    expect(bar).toHaveClass("sticky", "bottom-0", "bg-card");
    const card = bar.parentElement!;
    expect(card).toContainElement(screen.getByRole("group", { name: i18n.t("games:launchOptions.optionsGroupLabel") }));
    // An overflow-hidden card would silently stop the bar from sticking.
    expect(card).not.toHaveClass("overflow-hidden");
  });

  it("asks for a value without an error while the field is empty, and names it next to Copy", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgFound: false }) });
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    await user.click(optionCheckbox("+exec"));
    await user.click(optionCheckbox("-threads"));

    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    for (const id of ["exec", "threads"] as const) {
      expect(field(id)).toHaveAttribute("aria-invalid", "false");
      expect(field(id)).toHaveAccessibleDescription(errorText("required"));
    }
    expect(copyButton()).toBeDisabled();
    const names = "+exec, -threads";
    expect(copyButton()).toHaveAccessibleDescription(i18n.t("games:launchOptions.missingValues", { names }));

    await user.type(field("threads"), "abc");
    expect(screen.getByRole("alert")).toHaveTextContent(errorText("invalidNumber"));
    expect(field("threads")).toHaveAttribute("aria-invalid", "true");
    expect(copyButton()).toHaveAccessibleDescription(
      `${i18n.t("games:launchOptions.missingValues", { names: "+exec" })} · ${i18n.t("games:launchOptions.invalidValues", { names: "-threads" })}`,
    );
  });

  it("marks the text in empty fields as an example", () => {
    renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    const prefix = language === "en" ? "e.g. " : "ex.: ";
    for (const item of LAUNCH_OPTIONS) {
      if (!item.param || item.param.kind === "language") continue;
      const example = item.id === "exec" ? i18n.t("games:launchOptions.cfgExample") : item.param.example;
      expect(field(item.id)).toHaveAttribute("placeholder", prefix + example);
    }
    expect(outputBox()).toHaveValue("+fps_max 999");
  });

  it("blocks copying an empty, out of range or injected value", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });

    await user.click(optionCheckbox("-threads"));
    expect(field("threads")).toHaveAccessibleDescription(errorText("required"));
    expect(outputBox()).toHaveValue("+fps_max 999");
    expect(copyButton()).toBeDisabled();
    expect(lineCopy("-threads")).toBeDisabled();

    await user.type(field("threads"), "200");
    expect(field("threads")).toHaveAccessibleDescription(
      i18n.t("games:launchOptions.validation.outOfRange", { min: 1, max: 128 }),
    );
    await user.clear(field("threads"));
    await user.type(field("threads"), "8 -insecure");
    expect(field("threads")).toHaveAccessibleDescription(errorText("invalidNumber"));
    expect(outputBox()).toHaveValue("+fps_max 999");

    await user.click(optionCheckbox("-threads"));
    await user.click(optionCheckbox("+connect"));
    await user.type(field("connect"), "host +quit");
    expect(field("connect")).toHaveAccessibleDescription(errorText("invalidAddress"));
    expect(outputBox()).toHaveValue("+fps_max 999");
    expect(copyButton()).toBeDisabled();
  });

  it("keeps an injected CFG name out of the line", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgFound: false }) });
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    await user.click(optionCheckbox("+exec"));
    await user.type(field("exec"), "user.cfg +exec second.cfg");
    expect(field("exec")).toHaveAccessibleDescription(i18n.t("games:launchOptions.validation.invalidCfgName"));
    expect(outputBox()).toHaveValue("+fps_max 999");
    expect(copyButton()).toBeDisabled();
  });

  it("suggests the monitor's modes from the data read when the app opened", () => {
    // Nothing is mocked: asking the backend again would fail the test.
    const rates = [
      { value: "240000/1000", hz: 240 },
      { value: "59940/1000", hz: 59.94 },
    ];
    const screenInfo = { resolutions: [{ width: 1280, height: 960, aspect: 0, rates }] };
    renderWithProviders(<Cs2LaunchOptionsSection />, {
      language,
      queryData: { cs2bench: { screen: screenInfo } as unknown as QueryData<"cs2bench"> },
    });
    expect(suggested("freq")).toEqual(["240", "60"]);
    expect(suggested("refresh")).toEqual(["240", "60"]);
    expect(suggested("width")).toEqual(["1280"]);
    expect(suggested("height")).toEqual(["960"]);
  });

  it("works with the keyboard and copies the exact preview", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgFound: false }) });
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });

    await user.tab();
    expect(optionCheckbox("+fps_max")).toHaveFocus();
    expect(optionCheckbox("+fps_max")).toHaveAccessibleDescription(
      i18n.t("games:launchOptions.items.fpsMax.description"),
    );
    await user.tab();
    expect(field("fpsMax")).toHaveFocus();
    await user.tab();
    expect(queryInfo("+fps_max")).toHaveFocus();
    await user.tab();
    expect(lineCopy("+fps_max")).toHaveFocus();
    await user.tab();
    expect(optionCheckbox("-console")).toHaveFocus();
    await user.keyboard(" ");
    await user.tab();
    await user.tab();
    expect(optionCheckbox("+exec")).toHaveFocus();
    await user.keyboard(" ");
    await user.tab();
    expect(field("exec")).toHaveFocus();
    await user.keyboard("practice.cfg");
    await user.tab();
    expect(lineCopy("+exec")).toHaveFocus();
    await user.tab();
    expect(optionCheckbox(i18n.t("games:launchOptions.autoexec.create"))).toHaveFocus();
    copyButton().focus();
    await user.keyboard("{Enter}");

    const expected = "+fps_max 999 -console +exec practice.cfg";
    expect(outputBox()).toHaveValue(expected);
    await expect(navigator.clipboard.readText()).resolves.toBe(expected);
    expect(await screen.findByText(i18n.t("games:launchOptions.copied"))).toBeInTheDocument();
  });

  it("shows an error when copying fails", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValueOnce(new Error("denied"));
    await user.click(copyButton());
    expect(await screen.findByText(i18n.t("games:launchOptions.copyFailed"))).toBeInTheDocument();
  });

  it("disables Copy when nothing is selected", async () => {
    const { user } = renderWithProviders(<Cs2LaunchOptionsSection />, { language });
    await user.click(optionCheckbox("+fps_max"));
    expect(outputBox()).toHaveValue("");
    expect(copyButton()).toBeDisabled();
  });

  it("only gives the command when the autoexec box is not ticked, and never writes", async () => {
    const tauri = mockTauri({ cs2_autoexec_status: autoexecStatus() });
    const { user } = await typeCfg(language, "minhacfg", false);

    expect(
      await screen.findByText(i18n.t("games:launchOptions.autoexec.cfgFound", { name: "minhacfg" })),
    ).toBeVisible();
    expect(outputBox()).toHaveValue("+fps_max 999 +exec minhacfg");
    expect(queryButton("createButton")).not.toBeInTheDocument();

    // Ticking the box and copying write nothing either.
    await user.click(optionCheckbox(autoexecText("create")));
    await user.click(copyButton());
    await expect(navigator.clipboard.readText()).resolves.toBe("+fps_max 999 +exec minhacfg");
    expect(tauri.callsTo("cs2_autoexec_save")).toEqual([]);
    expect(tauri.callsTo("cs2_autoexec_undo")).toEqual([]);
  });

  it("creates autoexec.cfg on the button, switches the line to +exec autoexec and undoes it", async () => {
    const tauri = mockTauri({
      cs2_autoexec_status: autoexecStatus(),
      cs2_autoexec_save: created,
      cs2_autoexec_undo: autoexecStatus(),
    });
    const { user } = await typeCfg(language, "minhacfg", true);
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.missing"))).toBeInTheDocument();

    button("createButton").focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.createdByApp"))).toBeInTheDocument();
    expect(tauri.callsTo("cs2_autoexec_save")).toEqual([{ name: "minhacfg" }]);
    expect(queryButton("createButton")).not.toBeInTheDocument();
    await user.click(copyButton());
    await expect(navigator.clipboard.readText()).resolves.toBe("+fps_max 999 +exec autoexec");

    // Unticked: back to the CFG itself, and the undo stays reachable.
    await user.click(optionCheckbox(autoexecText("create")));
    expect(outputBox()).toHaveValue("+fps_max 999 +exec minhacfg");
    await user.click(button("undoButton"));
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.undone"))).toBeInTheDocument();
    expect(tauri.callsTo("cs2_autoexec_undo")).toEqual([{ name: "minhacfg" }]);
    expect(queryButton("undoButton")).not.toBeInTheDocument();
  });

  it("shows the closed-game error next to the button and lets the user try again", async () => {
    const closeGame = language === "en" ? "Close CS2 to continue." : "Feche o CS2 para continuar.";
    const existing = autoexecStatus({ file: "exists", block: "outra" });
    const tauri = mockTauri({
      cs2_autoexec_status: existing,
      cs2_autoexec_save: rejectWith(closeGame),
      cs2_autoexec_undo: rejectWith(closeGame),
    });
    const { user } = await typeCfg(language, "minhacfg", true);
    expect(
      await screen.findByText(i18n.t("games:launchOptions.autoexec.blockRuns", { name: "outra" })),
    ).toBeInTheDocument();

    for (const key of ["updateButton", "undoButton"] as const) {
      await user.click(button(key));
      expect(await screen.findByText(closeGame)).toHaveAttribute("role", "alert");
      expect(button(key)).toBeEnabled();
    }
    // Nothing changed: the line still runs the CFG itself.
    expect(outputBox()).toHaveValue("+fps_max 999 +exec minhacfg");

    tauri.on("cs2_autoexec_save", created);
    await user.click(button("updateButton"));
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.createdByApp"))).toBeInTheDocument();
    expect(screen.queryByText(closeGame)).not.toBeInTheDocument();
    expect(outputBox()).toHaveValue("+fps_max 999 +exec autoexec");
  });

  it("says when the CFG is missing, keeps Create disabled and reads again only on request", async () => {
    const tauri = mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgFound: false, file: "exists" }) });
    const { user } = await typeCfg(language, "h", true);

    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.cfgNotFound", { name: "h" }))).toBeVisible();
    expect(screen.getByText(i18n.t("games:launchOptions.autoexec.exists"))).toBeInTheDocument();
    expect(button("addButton")).toBeDisabled();
    expect(tauri.callsTo("cs2_autoexec_status")).toHaveLength(1);

    tauri.on("cs2_autoexec_status", autoexecStatus({ file: "exists" }));
    await user.click(button("checkAgain"));
    await vi.waitFor(() => expect(button("addButton")).toBeEnabled());
    expect(tauri.callsTo("cs2_autoexec_status")).toHaveLength(2);
  });

  it.each([
    ["damaged", { file: "exists", blockDamaged: true }, "addButton"],
    ["unsupported", { file: "unsupported" }, "createButton"],
    ["loop", { cfgRunsAutoexec: true }, "createButton"],
  ] as const)("explains why nothing can be written (%s)", async (reason, overrides, action) => {
    mockTauri({ cs2_autoexec_status: autoexecStatus(overrides) });
    await typeCfg(language, "h", true);
    expect(await screen.findByText(i18n.t(`games:launchOptions.autoexec.${reason}`, { name: "h" }))).toHaveAttribute(
      "role",
      "alert",
    );
    expect(button(action)).toBeDisabled();
  });

  it("shows both the existing exec and the different FreeBoost block", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ file: "exists", block: "treino", runsCfg: true }) });
    await typeCfg(language, "minhacfg", true);
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.runs", { name: "minhacfg" }))).toBeVisible();
    expect(screen.getByText(i18n.t("games:launchOptions.autoexec.blockRuns", { name: "treino" }))).toBeVisible();
    expect(queryButton("updateButton")).not.toBeInTheDocument();
  });

  it("refuses autoexec as the CFG and warns about unbindall", async () => {
    mockTauri({ cs2_autoexec_status: autoexecStatus({ cfgHasUnbindall: true }) });
    const { user } = await typeCfg(language, "autoexec", true);
    expect(await screen.findByText(i18n.t("games:launchOptions.autoexec.selfName"))).toHaveAttribute("role", "alert");
    expect(screen.getByText(i18n.t("games:launchOptions.autoexec.unbindall"))).toBeInTheDocument();
    expect(button("createButton")).toBeDisabled();
    await user.click(copyButton());
    await expect(navigator.clipboard.readText()).resolves.toBe("+fps_max 999 +exec autoexec");
  });
});
