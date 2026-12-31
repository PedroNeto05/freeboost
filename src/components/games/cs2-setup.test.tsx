import { act, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "@/App";
import i18n from "@/lib/i18n";
import { prefetchAll, queryClient } from "@/lib/queries";
import Cs2Page from "@/pages/Cs2Page";
import { DEFAULTS, type Key, SETTINGS } from "@/previa/config";
import { useCs2Setup } from "@/stores/cs2-setup";
import { type Cs2Tab, useNavigation } from "@/stores/navigation";
import { bootMocks } from "@/test/boot";
import {
  cs2ReadyStatus,
  cs2WindowsProfile,
  gameTweaks,
  genericGameProfile,
  hardwareReport,
  installedGame,
} from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES, type QuerySeed } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import tauriConfig from "../../../src-tauri/tauri.conf.json";

/** A CFG as players keep it: binds, comments, lines the screen doesn't know, values outside the menu. */
const CFG = [
  "// my config",
  "unbindall",
  'bind "w" "+forward"',
  'sensitivity "1.2"',
  'cl_crosshairstyle "4"',
  'cl_crosshair_length "2"',
  'cl_crosshair_thickness "2"',
  'cl_crosshair_gap "-3" // tight',
  'cl_crosshair_drawoutline "0"',
  'cl_crosshair_screen_height "720"',
  'cl_radar_scale "1.132763"',
  'viewmodel_fov "68"',
  'viewmodel_offset_x "2"',
  "host_writeconfig",
  "",
].join("\r\n");
const IMPORTED = CFG.replace('"1.132763"', '"0.432763"');

const PAGE: QuerySeed = {
  games: [installedGame()],
  profiles: [genericGameProfile(), cs2WindowsProfile()],
  tweaks: gameTweaks(),
  cs2bench: cs2ReadyStatus(),
  cs2benchResults: [],
  isAdmin: false,
};

beforeEach(() => {
  // jsdom has no canvas: a 2D context that accepts the drawing calls; WebGL stays unavailable (still image).
  const context = new Proxy({}, { get: () => () => {}, set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(((kind: string) =>
    kind === "2d" ? context : null) as never);
  vi.spyOn(console, "error").mockImplementation(() => {});
});

const option = (key: Key) => i18n.t(`games:setup.option.${key}`);
const field = (key: Key) => screen.getByTestId<HTMLInputElement>(`value-${key}`);
const slider = (key: Key) => screen.getByRole("slider", { name: option(key) });
const group = (name: "crosshair" | "viewmodel" | "radar" | "hud") =>
  screen.getByRole("tab", { name: i18n.t(`games:setup.group.${name}`) });
const groupPanel = (name: "crosshair" | "viewmodel") =>
  screen.getByRole("tabpanel", { name: i18n.t(`games:setup.group.${name}`) });
const pageTab = (name: Cs2Tab) =>
  screen.getByRole("tab", {
    name: name === "setup" ? `${i18n.t("games:cs2.tabs.setup")} Experimental` : i18n.t(`games:cs2.tabs.${name}`),
  });
const button = (key: "games:setup.restoreDefaults" | "games:setup.restoreImported" | "games:cfgFile.export.button") =>
  screen.getByRole("button", { name: i18n.t(key) });
/** A number the way the language writes it. */
const written = (language: string, value: string) => (language === "pt-BR" ? value.replace(".", ",") : value);
const value = (key: Key) => useCs2Setup.getState().values[key];

describe.each(TEST_LANGUAGES)("CS2 crosshair and HUD screen (%s)", (language) => {
  async function open(content?: string) {
    const rendered = renderWithProviders(<Cs2Page />, { language, queryData: PAGE });
    await rendered.user.click(pageTab("setup"));
    if (content !== undefined) {
      await rendered.user.upload(screen.getByTestId("cfg-input"), new File([content], "player.cfg"));
      await screen.findByText("player.cfg");
    }
    return rendered;
  }
  type User = Awaited<ReturnType<typeof open>>["user"];

  it.each([false, true])("keeps preview and CFG actions in order (imported: %s)", async (imported) => {
    await open(imported ? CFG : undefined);
    const bar = screen.getByTestId("action-bar");
    const previewActions = screen.getByTestId("preview-actions");
    const cfgActions = screen.getByTestId("cfg-actions");
    const fullscreen = screen.getByRole("button", { name: i18n.t("games:setup.preview.fullscreen") });
    const exportButton = button("games:cfgFile.export.button");
    expect([...previewActions.querySelectorAll("button")]).toEqual([
      screen.getByRole("radio", { name: "16:9" }),
      screen.getByRole("radio", { name: "4:3" }),
      screen.getByRole("radio", { name: i18n.t("games:setup.preview.stretched") }),
      fullscreen,
    ]);
    expect([...cfgActions.querySelectorAll("button")]).toEqual([
      button("games:setup.restoreDefaults"),
      ...(imported ? [button("games:setup.restoreImported")] : []),
      exportButton,
    ]);
    expect(previewActions.compareDocumentPosition(cfgActions) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(exportButton).toHaveAttribute("data-slot", "dialog-trigger");
    expect(bar.firstElementChild).toHaveClass("**:data-[slot=dialog-trigger]:h-11", "**:data-[slot=button]:h-11");
  });

  it("shares the localized fullscreen ratio with the setup store and exits when navigating away", async () => {
    useNavigation.getState().setPage("cs2");
    const { user } = await open();
    const frame = screen.getByTestId("preview");
    expect(within(screen.getByTestId("action-bar")).queryByRole("combobox")).toBeNull();
    let current: Element | null = null;
    const changeFullscreen = (element: Element | null) => {
      current = element;
      document.dispatchEvent(new Event("fullscreenchange"));
    };
    const exit = vi.fn<() => Promise<void>>(async () => changeFullscreen(null));
    Object.defineProperties(document, {
      fullscreenElement: { configurable: true, get: () => current },
      exitFullscreen: { configurable: true, value: exit },
    });
    frame.requestFullscreen = async () => changeFullscreen(frame);

    try {
      const enterLabel = i18n.t("games:setup.preview.fullscreen");
      const exitLabel = i18n.t("games:setup.preview.exitFullscreen");
      const enter = screen.getByRole("button", { name: enterLabel });
      expect(enter).toHaveAttribute("title", enterLabel);
      expect(screen.getByTestId("action-bar")).toContainElement(enter);
      await user.click(enter);
      expect(within(frame).queryByRole("combobox")).toBeNull();
      expect(screen.getByRole("button", { name: exitLabel })).toHaveAttribute("title", exitLabel);
      const ratioLabel = i18n.t("games:setup.preview.stretched");
      const fullscreenRatio = within(frame).getByRole("radio", { name: ratioLabel });
      await user.click(fullscreenRatio);
      expect(useCs2Setup.getState().screen).toBe("stretched");
      expect(fullscreenRatio).toBeChecked();
      expect(current).toBe(frame);

      act(() => useNavigation.getState().setPage("games"));
      expect(exit).toHaveBeenCalledOnce();
      expect(screen.queryByRole("button", { name: exitLabel })).toBeNull();
      expect(screen.getByTestId("preview")).toBe(frame);
      expect(within(frame).queryByRole("radio", { name: ratioLabel })).toBeNull();
      expect(within(screen.getByTestId("action-bar")).getByRole("radio", { name: ratioLabel })).toBeChecked();
    } finally {
      Reflect.deleteProperty(document, "fullscreenElement");
      Reflect.deleteProperty(document, "exitFullscreen");
    }
  });

  // Regression: the tab bar was wider than the blocks under it, which give up the scrollbar's width.
  it("keeps the group tabs in the same column as the blocks", async () => {
    await open();
    const tabs = screen.getByTestId("setup-tabs");
    const panel = groupPanel("crosshair");
    expect(tabs).toContainElement(group("crosshair"));
    expect(tabs.parentElement).toBe(panel.parentElement);
    for (const element of [tabs, panel]) expect(element).toHaveClass("px-1", "[scrollbar-gutter:stable]");
    // scrollbar-gutter only reserves room on a box that clips or scrolls.
    expect(tabs).toHaveClass("overflow-hidden");
  });

  // Regression: the import area took a row of its own and the preview shrank.
  it("puts the import area beside the page tabs on a wide window, only once", async () => {
    vi.spyOn(window, "matchMedia").mockImplementation(
      (query) =>
        ({
          matches: query === "(width >= 1200px)",
          addEventListener: () => {},
          removeEventListener: () => {},
        }) as unknown as MediaQueryList,
    );
    const { user } = await open();
    const row = screen.getByTestId("cs2-tab-row");
    expect(screen.getAllByTestId("cfg-zone")).toHaveLength(1);
    expect(row).toContainElement(screen.getByTestId("cfg-zone"));
    expect(row.firstElementChild).toBe(pageTab("setup").parentElement);

    await user.upload(screen.getByTestId("cfg-input"), new File([CFG], "player.cfg"));
    await screen.findByText("player.cfg");
    expect(screen.getAllByTestId("cfg-zone")).toHaveLength(1);
    await user.click(pageTab("video"));
    expect(screen.queryByTestId("cfg-zone")).toBeNull();
  });

  it("keeps the import area under the tabs on a narrow window", async () => {
    await open();
    expect(screen.getByTestId("cs2-tab-row")).not.toContainElement(screen.getByTestId("cfg-zone"));
    expect(screen.getAllByTestId("cfg-zone")).toHaveLength(1);
  });

  async function type(user: User, key: Key, text: string, end = "{Enter}") {
    await user.clear(field(key));
    await user.type(field(key), `${text}${end}`);
  }

  /** Exports and returns the file the person would get. */
  async function exported(user: User) {
    const tauri = mockTauri({ cs2_cfg_save: null });
    await user.click(button("games:cfgFile.export.button"));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("games:cfgFile.export.save") }));
    await user.keyboard("{Escape}");
    const calls = tauri.callsTo("cs2_cfg_save");
    const call = calls[calls.length - 1];
    return String.fromCharCode(...call.contents);
  }

  it("starts from the game's defaults, with a named preview and the four groups", async () => {
    await open();

    const preview = screen.getByRole("img", { name: i18n.t("games:setup.preview.label") });
    expect(preview).toBeVisible();
    expect(screen.getByTestId("magnifier")).toBeInTheDocument();
    for (const name of ["crosshair", "viewmodel", "radar", "hud"] as const) expect(group(name)).toBeInTheDocument();
    expect(field("cl_crosshair_length")).toHaveValue("8");
    expect(screen.getByTestId("action-bar")).toContainElement(button("games:setup.restoreDefaults"));
    expect(screen.queryByRole("button", { name: i18n.t("games:setup.restoreImported") })).not.toBeInTheDocument();
    // jsdom has no WebGL: the weapon is a still picture instead.
    expect(await screen.findByTestId("preview-still")).toBeInTheDocument();
  });

  it("scrolls only the named group panel and starts each group at the top", async () => {
    const { user } = await open();
    const crosshair = groupPanel("crosshair");

    expect(crosshair).toHaveAttribute("tabindex", "0");
    expect(crosshair).toHaveClass("overflow-y-auto", "[scrollbar-gutter:stable]");
    expect(crosshair).toContainElement(field("cl_crosshair_length"));
    expect(crosshair).not.toContainElement(screen.getByTestId("preview"));
    expect(crosshair).not.toContainElement(screen.getByTestId("action-bar"));
    expect(crosshair).not.toContainElement(screen.getByRole("tablist", { name: i18n.t("games:setup.groups") }));

    crosshair.scrollTop = 200;
    await user.click(group("viewmodel"));
    expect(groupPanel("viewmodel").scrollTop).toBe(0);
    expect(groupPanel("viewmodel")).toContainElement(field("viewmodel_fov"));
    await user.click(group("crosshair"));
    expect(groupPanel("crosshair").scrollTop).toBe(0);
  });

  it("scrolls every group panel without notes and leaves the other page tabs to the page scroll", async () => {
    mockTauri({ hardware_scan: hardwareReport() });
    const { user } = await open();
    const setup = within(screen.getByRole("tabpanel", { name: `${i18n.t("games:cs2.tabs.setup")} Experimental` }));

    for (const name of ["crosshair", "viewmodel", "radar", "hud"] as const) {
      await user.click(group(name));
      const controls = setup.getByRole("tabpanel", { name: i18n.t(`games:setup.group.${name}`) });
      expect(controls).toHaveClass("overflow-y-auto");
      expect(setup.queryByRole("note")).not.toBeInTheDocument();
    }

    for (const name of ["video", "windows", "latency", "inGame"] as const) {
      await user.click(pageTab(name));
      expect(screen.queryByRole("tablist", { name: i18n.t("games:setup.groups") })).not.toBeInTheDocument();
      expect(
        screen.getByRole("tabpanel", {
          name: i18n.t(`games:cs2.tabs.${name}`),
        }),
      ).not.toHaveClass("overflow-y-auto");
      expect(screen.queryByRole("note")).not.toBeInTheDocument();
    }
  });

  it("imports, changes and exports only the change, keeping the rest of the file", async () => {
    const { user } = await open(IMPORTED);
    expect(field("cl_crosshair_length")).toHaveValue("2");

    await type(user, "cl_crosshair_length", "3");

    expect(await exported(user)).toBe(IMPORTED.replace('cl_crosshair_length "2"', 'cl_crosshair_length "3"'));
  });

  it("applies both localized viewmodel presets and unmarks them when a slider moves", async () => {
    const { user } = await open();
    await user.click(group("viewmodel"));
    const desktop = screen.getByRole("button", { name: language === "en" ? "Desktop" : "Monitor" });
    const classic = screen.getByRole("button", { name: language === "en" ? "Classic" : "Clássica" });
    await user.click(screen.getByRole("switch", { name: option("cl_prefer_lefthanded") }));

    for (const [preset, other, expected] of [
      [
        classic,
        desktop,
        { viewmodel_fov: 68, viewmodel_offset_x: 2.5, viewmodel_offset_y: 0, viewmodel_offset_z: -1.5 },
      ],
      [desktop, classic, { viewmodel_fov: 60, viewmodel_offset_x: 1, viewmodel_offset_y: 1, viewmodel_offset_z: -1 }],
    ] as const) {
      await user.click(preset);
      expect(preset).toHaveAttribute("aria-pressed", "true");
      expect(other).toHaveAttribute("aria-pressed", "false");
      expect(useCs2Setup.getState().values).toMatchObject({ ...expected, cl_prefer_lefthanded: true });
      const cfg = await exported(user);
      for (const [key, amount] of Object.entries(expected)) expect(cfg).toContain(`${key} "${amount}"`);
      expect(cfg).not.toContain("viewmodel_presetpos");
    }

    slider("viewmodel_fov").focus();
    await user.keyboard("{ArrowRight}");
    expect(desktop).toHaveAttribute("aria-pressed", "false");
    expect(classic).toHaveAttribute("aria-pressed", "false");
  });

  it.each([
    "viewmodel_fov 68\nviewmodel_offset_x 2.5\nviewmodel_offset_y 0\nviewmodel_offset_z -1.5\n",
    'viewmodel_fov 60; VIEWMODEL_PRESETPOS "2" // weapon position\n',
  ])("recognizes a Classic CFG and exports edited offsets after the imported preset", async (cfg) => {
    const { user } = await open(cfg);
    await user.click(group("viewmodel"));
    const classic = screen.getByRole("button", { name: language === "en" ? "Classic" : "Clássica" });
    const desktop = screen.getByRole("button", { name: language === "en" ? "Desktop" : "Monitor" });
    expect(classic).toHaveAttribute("aria-pressed", "true");
    expect(await exported(user)).toBe(cfg);

    slider("viewmodel_fov").focus();
    await user.keyboard("{ArrowLeft}");
    expect(classic).toHaveAttribute("aria-pressed", "false");
    expect(useCs2Setup.getState().touched.has("viewmodel_fov")).toBe(true);
    expect(await exported(user)).toBe(
      cfg.includes("PRESETPOS")
        ? cfg.replace('"2"', '"2"; viewmodel_fov "67"')
        : cfg.replace("viewmodel_fov 68", "viewmodel_fov 67"),
    );

    await user.click(button("games:setup.restoreDefaults"));
    expect(desktop).toHaveAttribute("aria-pressed", "true");
    await user.click(button("games:setup.restoreImported"));
    expect(classic).toHaveAttribute("aria-pressed", "true");
    expect(await exported(user)).toBe(cfg);
  });

  it("exports all four Desktop values when the imported CFG only sets FOV", async () => {
    const { user } = await open("viewmodel_fov 68\n");
    await user.click(group("viewmodel"));
    await user.click(screen.getByRole("button", { name: language === "en" ? "Desktop" : "Monitor" }));
    const cfg = await exported(user);
    expect(cfg).toContain("viewmodel_fov 60\n");
    expect(cfg).toContain('viewmodel_offset_x "1"');
    expect(cfg).toContain('viewmodel_offset_y "1"');
    expect(cfg).toContain('viewmodel_offset_z "-1"');
    expect(cfg).not.toContain("viewmodel_presetpos");
  });

  it("shows values outside the menu without changing them", async () => {
    const { user } = await open(IMPORTED);

    expect(field("cl_crosshair_gap")).toHaveValue("-3");
    expect(slider("cl_crosshair_gap")).toHaveAttribute("aria-valuenow", "0");
    expect(await exported(user)).toBe(IMPORTED);
  });

  it.each([
    [-3, "{ArrowRight}{ArrowLeft}", 0],
    [130, "{ArrowLeft}{ArrowRight}", 128],
  ] as const)("exports a slider endpoint itself when the imported gap is %s", async (initial, keys, end) => {
    const { user } = await open(`cl_crosshairstyle "4"\ncl_crosshair_gap "${initial}"\n`);
    slider("cl_crosshair_gap").focus();
    await user.keyboard(keys);
    expect(value("cl_crosshair_gap")).toBe(end);
    expect(await exported(user)).toContain(`cl_crosshair_gap "${end}"`);
  });

  it.each([true, false])("stores the 0.63 opacity step without an imported value (file: %s)", async (withFile) => {
    const { user } = await open(withFile ? IMPORTED : undefined);
    await user.click(group("radar"));
    await user.click(screen.getByRole("button", { name: i18n.t("games:setup.more") }));
    slider("cl_hud_radar_background_alpha").focus();
    await user.keyboard("{ArrowLeft}{ArrowRight}");
    expect(value("cl_hud_radar_background_alpha")).toBe(0.63);
    expect(await exported(user)).toContain('cl_hud_radar_background_alpha "0.63"');
  });

  it("exports an explicitly entered fallback default and clears the edit when the import changes", async () => {
    const { user } = await open(CFG);
    await user.click(group("radar"));
    expect(await exported(user)).toBe(CFG);
    await type(user, "cl_radar_scale", "0.7", "{Escape}");
    expect(await exported(user)).toBe(CFG);
    await type(user, "cl_radar_scale", "0.7");
    expect(await exported(user)).toBe(CFG.replace('"1.132763"', '"0.7"'));

    await user.click(button("games:setup.restoreImported"));
    expect(await exported(user)).toBe(CFG);
    await type(user, "cl_radar_scale", "0.7");
    await user.upload(screen.getByTestId("cfg-input"), new File([CFG], "second.cfg"));
    // Changes made on the screen: replacing the file asks first.
    await user.click(await screen.findByRole("button", { name: i18n.t("games:cfgFile.import.confirm.action") }));
    await screen.findByText("second.cfg");
    expect(await exported(user)).toBe(CFG);
    await type(user, "cl_radar_scale", "0.7");
    await user.click(screen.getByRole("button", { name: i18n.t("games:cfgFile.import.remove") }));
    // So does removing it.
    await user.click(await screen.findByRole("button", { name: i18n.t("games:cfgFile.import.confirm.removeAction") }));
    await user.upload(screen.getByTestId("cfg-input"), new File([CFG], "player.cfg"));
    await screen.findByText("player.cfg");
    expect(await exported(user)).toBe(CFG);
  });

  it.each(["mouse", "keyboard"])("exports a reselected fallback option using the %s", async (input) => {
    const cfg = 'cl_crosshairstyle "99"\n';
    const { user } = await open(cfg);
    const control = screen.getByRole("combobox", { name: option("cl_crosshairstyle") });
    if (input === "mouse") {
      await user.click(control);
      await user.click(await screen.findByRole("option", { name: i18n.t("games:setup.style.7") }));
    } else {
      control.focus();
      await user.keyboard("{Enter}");
      await screen.findByRole("option", { name: i18n.t("games:setup.style.7") });
      await user.keyboard("{Enter}");
    }
    expect(await exported(user)).toBe('cl_crosshairstyle "7"\n');
  });

  it("writes game defaults over unreadable values and keeps rejected lines intact", async () => {
    const cfg = 'cl_crosshairstyle "99"\ncl_crosshair_length "4.4"\n';
    const { user } = await open(cfg);
    expect(await exported(user)).toBe(cfg);
    await user.click(button("games:setup.restoreDefaults"));
    const text = await exported(user);
    expect(text).toContain('cl_crosshairstyle "7"\ncl_crosshair_length "4.4"\n');
    expect(text).toContain('cl_crosshair_length "8"');
    expect(text).not.toContain('cl_radar_scale "');
  });

  // Regression: an imported value between slider steps must survive the control leaving it and coming back.
  it("keeps the imported text when the slider returns to its position, and writes what is typed", async () => {
    const { user } = await open(IMPORTED);
    await user.click(group("radar"));
    expect(field("cl_radar_scale")).toHaveValue(written(language, "0.432763"));

    slider("cl_radar_scale").focus();
    await user.keyboard("{ArrowRight}");
    expect(value("cl_radar_scale")).toBe(0.44);
    await user.keyboard("{ArrowLeft}");
    expect(value("cl_radar_scale")).toBe(0.432763);
    expect(await exported(user)).toBe(IMPORTED);

    await type(user, "cl_radar_scale", "0,43");
    expect(await exported(user)).toContain('cl_radar_scale "0.43"');
  });

  it.each(["2,4", "2.4"])("accepts %s where the game takes decimals, and exports them", async (text) => {
    const { user } = await open(IMPORTED);
    await user.click(group("viewmodel"));
    await type(user, "viewmodel_offset_x", text);

    expect(field("viewmodel_offset_x")).toHaveValue(written(language, "2.4"));
    expect(await exported(user)).toContain('viewmodel_offset_x "2.4"');
  });

  it.each([
    ["cl_crosshair_length", "2,4"],
    ["cl_crosshair_thickness", "4.4"],
    ["cl_crosshair_gap", "8.0"],
  ] as const)("refuses a fraction where CS2 takes whole numbers only: %s = %s", async (key, text) => {
    const { user } = await open(IMPORTED);
    const before = value(key);
    await type(user, key, text);

    expect(value(key)).toBe(before);
    expect(screen.getByRole("alert")).toHaveTextContent(i18n.t("games:setup.wholeOnly"));
    expect(await exported(user)).toBe(IMPORTED);
  });

  it("says the game ignores an imported fraction on an integer setting", async () => {
    await open('cl_crosshair_length "4.4"\n');

    expect(field("cl_crosshair_length")).toHaveValue("8");
    expect(
      screen.getByText(i18n.t("games:cfgFile.notices.ignoredValue", { name: "cl_crosshair_length", raw: "4.4" })),
    ).toBeInTheDocument();
  });

  it("accepts a typed value the command takes beyond the menu, negative included", async () => {
    const { user } = await open();
    await type(user, "cl_crosshair_gap", "-12");

    expect(value("cl_crosshair_gap")).toBe(-12);
    expect(slider("cl_crosshair_gap")).toHaveAttribute("aria-valuenow", "0");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it.each([
    ["cl_crosshair_length", "999", "games:setup.acceptsInteger", "0", "255"],
    ["cl_crosshair_length", "abc", "games:setup.acceptsInteger", "0", "255"],
    ["cl_radar_scale", "0.1234567", "games:setup.accepts", "0.25", "1"],
    ["cl_crosshaircolor_r", "300", "games:setup.acceptsInteger", "0", "255"],
  ] as const)("keeps the previous value for %s = %s", async (key, text, message, min, max) => {
    const { user } = await open();
    if (key === "cl_radar_scale") await user.click(group("radar"));
    const before = value(key);

    await type(user, key, text);

    expect(value(key)).toBe(before);
    expect(field(key)).toHaveValue(written(language, String(before)));
    const range = { min: written(language, min), max: written(language, max) };
    expect(screen.getByRole("alert")).toHaveTextContent(i18n.t(message, range));
    expect(field(key)).toHaveAttribute("aria-invalid", "true");

    await type(user, key, key === "cl_radar_scale" ? "1" : "4");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("applies while typing, goes back on Escape and steps with the arrow keys", async () => {
    const { user } = await open();
    await user.clear(field("cl_crosshair_length"));
    await user.type(field("cl_crosshair_length"), "12");
    expect(value("cl_crosshair_length")).toBe(12);
    await user.keyboard("{Escape}");
    expect(value("cl_crosshair_length")).toBe(8);
    expect(field("cl_crosshair_length")).toHaveValue("8");

    await type(user, "cl_crosshair_length", "2", "");
    await user.tab();
    expect(value("cl_crosshair_length")).toBe(2);
    field("cl_crosshair_length").focus();
    await user.keyboard("{ArrowUp}{ArrowUp}{ArrowDown}");
    expect(value("cl_crosshair_length")).toBe(3);
    await type(user, "cl_crosshair_length", "255");
    await user.keyboard("{ArrowUp}");
    expect(value("cl_crosshair_length")).toBe(255);
  });

  it("goes back to the game's defaults or to the imported values", async () => {
    const { user } = await open(IMPORTED);
    const actions = within(screen.getByTestId("action-bar"));

    await user.click(actions.getByRole("button", { name: i18n.t("games:setup.restoreDefaults") }));
    expect(value("cl_crosshair_length")).toBe(8);
    await user.click(actions.getByRole("button", { name: i18n.t("games:setup.restoreImported") }));
    expect(value("cl_crosshair_length")).toBe(2);
    await user.click(screen.getByRole("button", { name: i18n.t("games:cfgFile.import.remove") }));
    expect(useCs2Setup.getState().values).toEqual(DEFAULTS);
  });

  it("applies a quick colour to all three channels and keeps the imported opacity", async () => {
    const { user } = await open(
      'cl_crosshaircolor_r "17"\ncl_crosshaircolor_g "23"\ncl_crosshaircolor_b "91"\ncl_crosshaircolor_a "128"\n',
    );
    const cyan = screen.getByRole("button", { name: i18n.t("games:setup.color.cyan") });

    await user.click(cyan);

    expect(useCs2Setup.getState().values).toMatchObject({
      cl_crosshaircolor_r: 0,
      cl_crosshaircolor_g: 255,
      cl_crosshaircolor_b: 255,
      cl_crosshaircolor_a: 128,
    });
    expect(cyan).toHaveAttribute("aria-pressed", "true");
  });

  it("changes HUD options with switches and lists, the less used ones under More options", async () => {
    const { user } = await open();
    await user.click(group("hud"));
    expect(screen.queryByTestId("magnifier")).not.toBeInTheDocument();

    await user.click(screen.getByRole("switch", { name: option("cl_showloadout") }));
    expect(value("cl_showloadout")).toBe(false);
    await user.click(screen.getByRole("combobox", { name: option("cl_hud_telemetry_ping_show") }));
    await user.click(await screen.findByRole("option", { name: i18n.t("games:setup.telemetry.2") }));
    expect(value("cl_hud_telemetry_ping_show")).toBe(2);
    // Regression: only a note said that these did nothing.
    expect(screen.queryByText(i18n.t("games:setup.notInPreview"))).not.toBeInTheDocument();
    expect(screen.getByTestId("telemetry")).toHaveTextContent("19 ping");
    await user.click(screen.getByRole("switch", { name: i18n.t("games:setup.preview.poor") }));
    expect(screen.getByTestId("telemetry")).toHaveTextContent("148 ping");

    const hidden = option("cl_teamcounter_playercount_instead_of_avatars");
    expect(screen.queryByRole("switch", { name: hidden })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("games:setup.more") }));
    await user.click(screen.getByRole("switch", { name: hidden }));
    expect(screen.queryByTestId("avatar")).not.toBeInTheDocument();

    const text = await exported(user);
    expect(text).toContain('cl_showloadout "0"');
    expect(text).toContain('cl_teamcounter_playercount_instead_of_avatars "1"');
    expect(text).toContain('cl_hud_telemetry_ping_show "2"');
    expect(text).not.toContain("cl_crosshair_screen_height");
  });

  // Regression: without WebGL the weapon stays still and these four did nothing, in silence.
  it("says that FOV and position are not shown when the weapon is a still picture", async () => {
    const { user } = await open();
    await screen.findByTestId("preview-still");
    await user.click(group("viewmodel"));
    const note = i18n.t("games:setup.notInPreview");
    expect(screen.getAllByText(note)).toHaveLength(2);
    const position = screen.getByRole("region", { name: i18n.t("games:setup.section.position") });
    expect(within(position).getAllByText(note)).toHaveLength(1);
    expect(field("viewmodel_offset_x")).toHaveAccessibleDescription(note);
    expect(field("viewmodel_offset_y")).toHaveAccessibleDescription(note);
    expect(field("viewmodel_fov")).toHaveAccessibleDescription(note);
    expect(screen.getByRole("switch", { name: option("cl_prefer_lefthanded") })).not.toHaveAccessibleDescription(note);
    await user.click(group("crosshair"));
    expect(screen.getAllByText(note)).toHaveLength(1);
    await user.click(group("radar"));
    await user.click(screen.getByRole("button", { name: i18n.t("games:setup.more") }));
    const shape = screen.getByRole("region", { name: i18n.t("games:setup.section.radarShape") });
    expect(within(shape).getAllByText(note)).toHaveLength(1);
  });

  it("exports every setting without a file", async () => {
    const { user } = await open();
    const text = await exported(user);
    for (const key of Object.keys(SETTINGS)) expect(text).toContain(`${key} "`);
  });

  it("switches the preview's aspect ratio without touching the CFG", async () => {
    const { user } = await open(IMPORTED);
    await user.click(screen.getByRole("radio", { name: i18n.t("games:setup.preview.stretched") }));

    expect(useCs2Setup.getState().screen).toBe("stretched");
    expect(screen.getByTestId("hud")).toHaveAttribute("viewBox", "0 0 1440 1080");
    expect(await exported(user)).toBe(IMPORTED);
  });

  it("keeps the changes across tabs and pages, without writing the CFG to storage", async () => {
    const { user } = await open(IMPORTED);
    await type(user, "cl_crosshair_length", "5");

    await user.click(pageTab("video"));
    expect(screen.queryByTestId("preview")).not.toBeInTheDocument();
    act(() => useNavigation.getState().setPage("games"));
    await user.click(pageTab("setup"));

    expect(screen.getByText("player.cfg")).toBeInTheDocument();
    expect(field("cl_crosshair_length")).toHaveValue("5");
    expect(JSON.stringify({ ...localStorage })).not.toContain("cl_crosshair");
  });

  it("is reachable and usable in the smallest window", async () => {
    vi.stubGlobal("innerWidth", tauriConfig.app.windows[0].minWidth);
    vi.spyOn(window, "matchMedia").mockImplementation(
      (query) =>
        ({
          matches: query.includes("width <"),
          media: query,
          addEventListener: () => {},
          removeEventListener: () => {},
        }) as unknown as MediaQueryList,
    );
    mockTauri({ ...bootMocks(), cs2bench_status: cs2ReadyStatus() });
    prefetchAll();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    act(() => useNavigation.setState({ page: "cs2", cs2Tab: "setup" }));
    const { user } = renderWithProviders(<App />, { language });

    const preview = screen.getByTestId("preview");
    const previewColumn = screen.getByTestId("preview-column");
    const actions = screen.getByTestId("action-bar");
    const dock = screen.getByRole("button", { name: i18n.t("cs2bench:play.button") });
    expect(preview).toBeVisible();
    expect(previewColumn).toContainElement(actions);
    expect(actions.closest("[data-page-scroll]")).not.toBeNull();
    expect(dock.closest("[data-page-scroll]")).toBeNull();
    expect(button("games:cfgFile.export.button")).toBeEnabled();

    await user.click(group("viewmodel"));
    expect(field("viewmodel_fov")).toBeVisible();
    await type(user, "viewmodel_fov", "68");
    expect(value("viewmodel_fov")).toBe(68);
    expect(screen.getByTestId("preview")).toBe(preview);
  });
});
