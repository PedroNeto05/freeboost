import { createEvent, fireEvent, screen, within } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { Cs2CfgExport } from "@/components/games/cs2-cfg-export";
import { Cs2CfgImport, type LoadedCfg } from "@/components/games/cs2-cfg-import";
import { Button } from "@/components/ui/button";
import { CFG_MAX_BYTES, type CfgSetting, type CfgValues, defaultValues } from "@/lib/cs2-cfg";
import i18n from "@/lib/i18n";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";

const SETTINGS: CfgSetting[] = [
  { name: "cl_crosshair_length", type: "number", default: 8, min: 0, max: 30, legacy: "cl_crosshairsize" },
  { name: "cl_crosshairdot", type: "boolean", default: false },
];

/** A screen with one control per kind of change, wired the way the configurator will. */
function Screen({ active = true }: { active?: boolean }) {
  const [file, setFile] = useState<LoadedCfg | null>(null);
  const [values, setValues] = useState<CfgValues>(defaultValues(SETTINGS));
  return (
    <>
      <Cs2CfgImport
        settings={SETTINGS}
        file={file}
        changed={file !== null && values.cl_crosshair_length === 12}
        active={active}
        onChange={(next) => {
          setFile(next);
          setValues(next?.values ?? defaultValues(SETTINGS));
        }}
      />
      <Button onClick={() => setValues((v) => ({ ...v, cl_crosshair_length: 12, cl_crosshairdot: true }))}>
        change
      </Button>
      <output>{JSON.stringify(values)}</output>
      <Cs2CfgExport settings={SETTINGS} file={file} values={values} />
    </>
  );
}

const cfg = (content: string, name = "mine.cfg") => new File([content], name);
const input = () => screen.getByTestId("cfg-input");
const button = (key: "games:cfgFile.export.button" | "games:cfgFile.export.save") =>
  screen.getByRole("button", { name: i18n.t(key) });
/** The dashed area, which is one button. */
const area = () => within(screen.getByTestId("cfg-zone")).getAllByRole("button")[0];
const layer = () => screen.queryByTestId("drop-layer");
const dragged = (...files: File[]) => ({ dataTransfer: { types: ["Files"], files } });
/** jsdom has no DragEvent: `relatedTarget` has to be put on the event by hand. */
function dragLeave(element: Element, to: Node | null) {
  const event = createEvent.dragLeave(element, dragged());
  Object.defineProperty(event, "relatedTarget", { value: to });
  fireEvent(element, event);
}
const CONTENT = 'cl_crosshair_length "2" // x\nsensitivity 1\nexec other\n';

describe.each(TEST_LANGUAGES)("CS2 CFG import and export (%s)", (language) => {
  const render = (isAdmin = false) => renderWithProviders(<Screen />, { language, queryData: { isAdmin } });

  it("imports a file, summarizes it and goes back to none", async () => {
    const { user } = render();
    expect(screen.getByText(i18n.t("games:cfgFile.import.none"))).toBeInTheDocument();

    await user.upload(input(), cfg(CONTENT));

    expect(await screen.findByText("mine.cfg")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cfgFile.import.found", { count: 1 }))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cfgFile.import.kept", { count: 2 }))).toBeInTheDocument();
    expect(
      screen.getByText(i18n.t("games:cfgFile.notices.exec", { file: "other", settings: "cl_crosshair_length" })),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("games:cfgFile.import.remove") }));
    expect(screen.getByText(i18n.t("games:cfgFile.import.none"))).toBeInTheDocument();
  });

  it("omits the other-lines count when the CFG has no other lines", async () => {
    const { user } = render();
    await user.upload(input(), cfg('cl_crosshair_length "2"\n'));

    expect(await screen.findByText("mine.cfg")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("games:cfgFile.import.found", { count: 1 }))).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("games:cfgFile.import.kept", { count: 0 }))).not.toBeInTheDocument();
  });

  it("says how many settings of the screen the file doesn't set", async () => {
    const { user } = render();
    await user.upload(input(), cfg("sensitivity 1\n"));
    expect(await screen.findByText(i18n.t("games:cfgFile.import.missing", { count: 2 }))).toBeInTheDocument();
  });

  it("warns that values under old names were not read", async () => {
    const { user } = render();
    await user.upload(input(), cfg("cl_crosshairsize 2\n"));
    const notice = i18n.t("games:cfgFile.notices.legacy", { count: 1, names: "cl_crosshairsize" });
    expect(notice).toContain("cl_crosshairsize");
    expect(await screen.findByText(notice)).toBeInTheDocument();

    await user.upload(input(), cfg("cl_crosshairsize 2\ncl_crosshair_length 2\n", "both.cfg"));
    expect(await screen.findByText("both.cfg")).toBeInTheDocument();
    expect(screen.queryByText(notice)).not.toBeInTheDocument();
  });

  it("lists every setting when exporting without a file, with no before column", async () => {
    const { user } = render();
    await user.click(button("games:cfgFile.export.button"));
    const rows = within(await screen.findByRole("dialog")).getAllByRole("row");
    expect(rows).toHaveLength(SETTINGS.length + 1);
    expect(rows[0]).toHaveTextContent(
      `${i18n.t("games:cfgFile.export.setting")}${i18n.t("games:cfgFile.export.value")}`,
    );
    expect(rows[1]).toHaveTextContent(/^cl_crosshair_length8$/);
  });

  // Regression: a small button inside a dashed box; only the button opened the file picker.
  it("is one button as a whole: click and keyboard open the picker", async () => {
    const { user } = render();
    const open = vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(() => {});
    const zone = area();
    expect(zone).toHaveAccessibleName(i18n.t("games:cfgFile.import.pick"));
    expect(zone).toHaveAccessibleDescription(i18n.t("games:cfgFile.import.none"));
    expect(zone).toHaveClass("min-h-15", "border-dashed");
    expect(within(screen.getByTestId("cfg-zone")).getAllByRole("button")).toHaveLength(1);
    expect(zone.querySelector("button")).toBeNull();

    await user.click(screen.getByText(i18n.t("games:cfgFile.import.none")));
    zone.focus();
    await user.keyboard("{Enter}");
    await user.keyboard(" ");
    expect(open).toHaveBeenCalledTimes(3);
  });

  it("covers the screen while a file is dragged, without flickering", () => {
    render();
    const inside = screen.getByRole("status", { hidden: true });
    const over = createEvent.dragEnter(inside, dragged(cfg(CONTENT)));
    fireEvent(inside, over);
    expect(over.defaultPrevented).toBe(true);
    expect(layer()).toHaveTextContent(i18n.t("games:cfgFile.import.dropHere"));
    expect(layer()).toHaveClass("pointer-events-none");
    expect(area()).toHaveAttribute("data-dragging");
    dragLeave(inside, area());
    expect(layer()).not.toBeNull();
    dragLeave(inside, null);
    expect(layer()).toBeNull();

    fireEvent.dragOver(inside, dragged(cfg(CONTENT)));
    fireEvent.keyDown(inside, { key: "Escape" });
    expect(layer()).toBeNull();
  });

  it("ignores drags that carry no file", () => {
    render();
    fireEvent.dragEnter(area(), { dataTransfer: { types: ["text/plain"], files: [] } });
    fireEvent.dragOver(area(), { dataTransfer: { types: ["text/plain"], files: [] } });
    expect(layer()).toBeNull();
  });

  it.each(["the area", "another part of the screen"])("imports once a file dropped on %s", async (where) => {
    render();
    const reads = vi.spyOn(File.prototype, "arrayBuffer");
    const target = where === "the area" ? area() : screen.getByRole("status", { hidden: true });
    fireEvent.dragOver(target, dragged(cfg(CONTENT)));
    fireEvent.drop(target, dragged(cfg(CONTENT)));
    expect(layer()).toBeNull();
    expect(await screen.findByText("mine.cfg")).toBeInTheDocument();
    expect(reads).toHaveBeenCalledTimes(1);
    expect(area()).toHaveAccessibleName(i18n.t("games:cfgFile.import.replace", { name: "mine.cfg" }));
    expect(area()).not.toContainElement(screen.getByRole("button", { name: i18n.t("games:cfgFile.import.remove") }));
  });

  it("imports nothing when another screen is on display", () => {
    renderWithProviders(<Screen active={false} />, { language, queryData: { isAdmin: false } });
    const reads = vi.spyOn(File.prototype, "arrayBuffer");
    fireEvent.dragOver(area(), dragged(cfg(CONTENT)));
    fireEvent.drop(area(), dragged(cfg(CONTENT)));
    expect(layer()).toBeNull();
    expect(reads).not.toHaveBeenCalled();
  });

  it("asks before a new file discards changes made on the screen", async () => {
    const { user } = render();
    await user.upload(input(), cfg(CONTENT));
    await screen.findByText("mine.cfg");
    await user.click(screen.getByRole("button", { name: "change" }));

    fireEvent.drop(area(), dragged(cfg(CONTENT, "other.cfg")));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("games:cfgFile.import.confirm.cancel") }));
    expect(screen.getByText("mine.cfg")).toBeInTheDocument();

    await user.upload(input(), cfg(CONTENT, "other.cfg"));
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: i18n.t("games:cfgFile.import.confirm.action"),
      }),
    );
    expect(await screen.findByText("other.cfg")).toBeInTheDocument();
  });

  // Regression: the × discarded the changes made on the screen without asking.
  it("asks before removing the file discards changes made on the screen", async () => {
    const { user } = render();
    await user.upload(input(), cfg(CONTENT));
    await screen.findByText("mine.cfg");
    await user.click(screen.getByRole("button", { name: "change" }));
    const remove = () => user.click(screen.getByRole("button", { name: i18n.t("games:cfgFile.import.remove") }));
    const answer = async (key: "cancel" | "removeAction") => {
      const dialog = await screen.findByRole("alertdialog", {
        name: i18n.t("games:cfgFile.import.confirm.removeTitle"),
      });
      expect(dialog).toHaveAccessibleDescription(i18n.t("games:cfgFile.import.confirm.removeDescription"));
      await user.click(within(dialog).getByRole("button", { name: i18n.t(`games:cfgFile.import.confirm.${key}`) }));
    };

    await remove();
    await answer("cancel");
    expect(screen.getByText("mine.cfg")).toBeInTheDocument();
    expect(screen.getByRole("status", { hidden: true })).toHaveTextContent('"cl_crosshair_length":12');

    await remove();
    await answer("removeAction");
    expect(screen.getByText(i18n.t("games:cfgFile.import.none"))).toBeInTheDocument();
    expect(screen.getByRole("status", { hidden: true })).toHaveTextContent('"cl_crosshair_length":8');
  });

  it("doesn't promise drag and drop as administrator", () => {
    render(true);
    expect(area()).toHaveAccessibleName(i18n.t("games:cfgFile.import.pickOnly"));
  });

  it.each([
    ["notCfg", [cfg("a", "a.txt")]],
    ["notCfg", [cfg("a", ".CFG")]],
    ["oneFile", [cfg("a"), cfg("b", "b.cfg")]],
    ["binary", [cfg("a\0")]],
    ["tooLarge", [cfg("a".repeat(CFG_MAX_BYTES + 1))]],
  ] as const)("refuses a bad file: %s", async (error, files) => {
    render();
    fireEvent.drop(area(), dragged(...files));
    expect(await screen.findByRole("alert")).toHaveTextContent(i18n.t(`games:cfgFile.import.errors.${error}`));
    expect(screen.getByText(i18n.t("games:cfgFile.import.none"))).toBeInTheDocument();
  });

  it("quotes a spaced CFG name in the console hint", async () => {
    const path = "C:\\Users\\x\\my crosshair-freeboost.cfg";
    mockTauri({ cs2_cfg_save: path });
    const { user } = render();
    await user.click(button("games:cfgFile.export.button"));
    await user.click(button("games:cfgFile.export.save"));
    expect(
      await screen.findByText(i18n.t("games:cfgFile.export.savedHint", { path, name: '"my crosshair-freeboost"' })),
    ).toBeInTheDocument();
  });

  it("shows what changes and saves a new file, by keyboard", async () => {
    const tauri = mockTauri({ cs2_cfg_save: "C:\\Users\\x\\mine-freeboost.cfg" });
    const { user } = render();
    await user.upload(input(), cfg(CONTENT));
    await screen.findByText("mine.cfg");
    await user.click(screen.getByRole("button", { name: "change" }));

    button("games:cfgFile.export.button").focus();
    await user.keyboard("{Enter}");
    const dialog = await screen.findByRole("dialog");
    const rows = within(dialog).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("cl_crosshair_length212");
    expect(rows[2]).toHaveTextContent(`cl_crosshairdot${i18n.t("games:cfgFile.export.missing")}1`);

    button("games:cfgFile.export.save").focus();
    await user.keyboard("{Enter}");

    expect(await screen.findByText(i18n.t("games:cfgFile.export.saved"))).toBeInTheDocument();
    const [call] = tauri.callsTo("cs2_cfg_save");
    expect(call.suggestedName).toBe("mine-freeboost.cfg");
    expect(String.fromCharCode(...call.contents)).toContain('cl_crosshair_length "12" // x\n');
    expect(String.fromCharCode(...call.original!)).toBe(CONTENT);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("stays open when the Windows dialog is cancelled and shows the backend's error", async () => {
    const tauri = mockTauri({ cs2_cfg_save: null });
    const { user } = render();
    await user.click(screen.getByRole("button", { name: "change" }));
    await user.click(button("games:cfgFile.export.button"));
    expect(screen.getByText(i18n.t("games:cfgFile.export.scratch"))).toBeInTheDocument();

    await user.click(button("games:cfgFile.export.save"));
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(tauri.callsTo("cs2_cfg_save")[0]).toMatchObject({ suggestedName: "freeboost.cfg", original: null });

    tauri.on("cs2_cfg_save", rejectWith("Protected folder"));
    await user.click(button("games:cfgFile.export.save"));
    expect(await screen.findByText("Protected folder")).toBeInTheDocument();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });
});
