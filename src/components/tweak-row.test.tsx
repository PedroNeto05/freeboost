import { screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import i18n, { type Language } from "@/lib/i18n";
import type { TweakInfo } from "@/lib/types";
import { actionTweak, conflict, dangerousTweak, tweak } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { ConflictHint, ConflictList, TweakRow } from "./tweak-row";

function renderRow(item: TweakInfo, { busy = false, language = "en" as Language } = {}) {
  const onToggle = vi.fn<(tweak: TweakInfo, enabled: boolean) => void>();
  const onRun = vi.fn<(tweak: TweakInfo) => void>();
  const result = renderWithProviders(<TweakRow tweak={item} busy={busy} onToggle={onToggle} onRun={onRun} />, {
    language,
  });
  return { ...result, onToggle, onRun };
}

/** `t` of the `optimizations` namespace in the current language (read after rendering). */
const opt = i18n.getFixedT(null, "optimizations");

describe.each(TEST_LANGUAGES)("TweakRow (%s)", (language) => {
  it("renders a toggle that is off and turns it on", async () => {
    const item = tweak({ name: "Game Mode", recommended: true });
    const { user, onToggle } = renderRow(item, { language });

    const toggle = screen.getByRole("switch", { name: "Game Mode" });
    expect(toggle).not.toBeChecked();
    expect(toggle).toBeEnabled();
    expect(screen.getByText(i18n.t("common:status.disabled"))).toBeInTheDocument();
    expect(screen.getByText(opt("row.recommended"))).toBeInTheDocument();
    expect(screen.getByText(item.description)).toBeInTheDocument();

    await user.click(toggle);
    expect(onToggle).toHaveBeenCalledExactlyOnceWith(item, true);
  });

  it("turns a toggle that is on off", async () => {
    const item = tweak({ applied: true, recommended: false });
    const { user, onToggle } = renderRow(item, { language });

    const toggle = screen.getByRole("switch", { name: item.name });
    expect(toggle).toBeChecked();
    expect(screen.getByText(i18n.t("common:status.enabled"))).toBeInTheDocument();
    expect(screen.queryByText(opt("row.recommended"))).not.toBeInTheDocument();

    await user.click(toggle);
    expect(onToggle).toHaveBeenCalledExactlyOnceWith(item, false);
  });

  it("disables the switch while the change is being applied", async () => {
    const { user, onToggle } = renderRow(tweak(), { language, busy: true });
    const toggle = screen.getByRole("switch", { name: tweak().name });
    expect(toggle).toBeDisabled();
    await user.click(toggle);
    expect(onToggle).not.toHaveBeenCalled();
  });

  it("shows the risk badge and the restart note", () => {
    renderRow(dangerousTweak({ id: "a", name: "A" }), { language });
    expect(screen.getByText(opt("risk.dangerous"))).toBeInTheDocument();
    expect(screen.getByText(opt("row.restartRequired"))).toBeInTheDocument();
  });

  it("marks caution tweaks and shows no badge for safe ones", () => {
    const { unmount } = renderRow(tweak({ risk: "caution" }), { language });
    expect(screen.getByText(opt("risk.caution"))).toBeInTheDocument();
    unmount();

    renderRow(tweak({ risk: "safe" }), { language });
    expect(screen.queryByText(opt("risk.caution"))).not.toBeInTheDocument();
    expect(screen.queryByText(opt("risk.dangerous"))).not.toBeInTheDocument();
    expect(screen.queryByText(opt("row.restartRequired"))).not.toBeInTheDocument();
  });

  it("hints at the programs affected by the next operation only", () => {
    renderRow(
      tweak({
        applied: false,
        conflicts: [
          conflict({ program: "Discord", trigger: "enable" }),
          conflict({ program: "OBS", trigger: "enable" }),
          conflict({ program: "Steam", trigger: "enable" }),
          conflict({ program: "Battery", trigger: "disable" }),
        ],
      }),
      { language },
    );
    const hint = screen.getByText(opt("conflicts.mayAffect", { names: "Discord, OBS +1" }));
    expect(hint.parentElement).toHaveAttribute("title", opt("conflicts.mayAffect", { names: "Discord, OBS, Steam" }));
    expect(screen.queryByText(/Battery/)).not.toBeInTheDocument();
  });

  it("shows 'already done' without risk or conflict warnings", () => {
    const item = dangerousTweak({
      applied: true,
      alreadyDone: "OneDrive is not installed",
      conflicts: [conflict({ trigger: "disable" }), conflict({ trigger: "enable" })],
    });
    renderRow(item, { language });

    expect(screen.getByText("OneDrive is not installed")).toBeInTheDocument();
    expect(screen.getByText(opt("row.statusDone"))).toBeInTheDocument();
    const toggle = screen.getByRole("switch", { name: item.name });
    expect(toggle).toBeChecked();
    expect(toggle).toBeDisabled();
    expect(screen.queryByText(opt("risk.dangerous"))).not.toBeInTheDocument();
    expect(screen.queryByText(opt("row.restartRequired"))).not.toBeInTheDocument();
    expect(screen.queryByText(/WhatsApp/)).not.toBeInTheDocument();
  });

  it.each([
    ["core-isolation", "FACEIT AC requires Memory Integrity on."],
    ["hags", "Your GPU or driver doesn't support HAGS."],
    ["end-task", "Needs Windows 11 23H2 or newer."],
  ])("disables a locked toggle (%s) and shows why", async (id, reason) => {
    const item = dangerousTweak({ id, locked: reason, conflicts: [conflict()] });
    const { user, onToggle } = renderRow(item, { language });

    expect(screen.getByText(reason)).toBeInTheDocument();
    expect(screen.getByText(opt("row.statusLocked"))).toBeInTheDocument();
    const toggle = screen.getByRole("switch", { name: item.name });
    expect(toggle).toBeDisabled();
    expect(screen.queryByText(opt("risk.dangerous"))).not.toBeInTheDocument();
    expect(screen.queryByText(/WhatsApp/)).not.toBeInTheDocument();
    await user.click(toggle);
    expect(onToggle).not.toHaveBeenCalled();
  });

  it("still lets a locked toggle that is on be turned off", async () => {
    const item = dangerousTweak({ id: "core-isolation", applied: true, locked: "FACEIT AC requires it." });
    const { user, onToggle } = renderRow(item, { language });

    expect(screen.queryByText("FACEIT AC requires it.")).not.toBeInTheDocument();
    const toggle = screen.getByRole("switch", { name: item.name });
    expect(toggle).toBeEnabled();
    await user.click(toggle);
    expect(onToggle).toHaveBeenCalledExactlyOnceWith(item, false);
  });

  it("runs a tool", async () => {
    const item = actionTweak();
    const { user, onRun } = renderRow(item, { language });

    expect(screen.queryByRole("switch")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: opt("row.run") }));
    expect(onRun).toHaveBeenCalledExactlyOnceWith(item);
  });

  it("shows a running tool as busy", () => {
    renderRow(actionTweak(), { language, busy: true });
    // The button's accessible name also carries the spinner's label, so find it by its text.
    expect(screen.getByText(opt("row.running")).closest("button")).toBeDisabled();
    expect(screen.queryByRole("button", { name: opt("row.run") })).not.toBeInTheDocument();
  });

  it("disables a tool that is already done", () => {
    renderRow(actionTweak({ alreadyDone: "OneDrive is not installed" }), { language });
    expect(screen.getByRole("button", { name: opt("row.alreadyDone") })).toBeDisabled();
    expect(screen.getByText("OneDrive is not installed")).toBeInTheDocument();
  });

  it("explains what the tweak does in the details popover", async () => {
    const item = dangerousTweak({
      details: "Long explanation.",
      locked: "FACEIT AC requires it.",
      conflicts: [conflict({ program: "Valorant", trigger: "enable", message: "Vanguard may ask for it." })],
    });
    const { user } = renderRow(item, { language });

    await user.click(screen.getByRole("button", { name: opt("row.whatItDoes", { name: item.name }) }));
    const popover = await screen.findByRole("dialog");
    expect(within(popover).getByText("Long explanation.")).toBeInTheDocument();
    expect(within(popover).getByText(opt("row.needsRestart"))).toBeInTheDocument();
    expect(
      within(popover).getByText(opt("row.lockedOnThisPc", { reason: "FACEIT AC requires it." })),
    ).toBeInTheDocument();
    expect(within(popover).getByText(item.anticheatWarning!)).toBeInTheDocument();
    expect(within(popover).getByText(opt("row.mayAffectHere"))).toBeInTheDocument();
    expect(within(popover).getByText("Valorant")).toBeInTheDocument();
    expect(within(popover).getByText(opt("conflicts.onEnable"), { exact: false })).toBeInTheDocument();
  });

  it("omits the inline description when empty and still shows details in the popover", async () => {
    const item = tweak({ description: "", details: "Hides the Copilot button and panel." });
    const { user, container } = renderRow(item, { language });

    expect(container.querySelector("[data-slot='item-description']")).toBeNull();
    await user.click(screen.getByRole("button", { name: opt("row.whatItDoes", { name: item.name }) }));
    expect(await screen.findByText("Hides the Copilot button and panel.")).toBeInTheDocument();
  });

  it("shows the short description when the tweak has no details", async () => {
    const item = tweak({ details: "" });
    const { user } = renderRow(item, { language });

    await user.click(screen.getByRole("button", { name: opt("row.whatItDoes", { name: item.name }) }));
    const popover = await screen.findByRole("dialog");
    // Without details, the short description is shown.
    expect(within(popover).getByText(item.description)).toBeInTheDocument();
    expect(within(popover).queryByRole("separator")).not.toBeInTheDocument();
    expect(popover).not.toHaveTextContent(/anti-cheat/i);
  });
});

describe.each(TEST_LANGUAGES)("ConflictList and ConflictHint (%s)", (language) => {
  const conflicts = [
    conflict({ program: "Discord", message: "Overlay may stop.", trigger: "enable" }),
    conflict({ program: "Laptop", message: "Battery drains faster.", trigger: "disable", severity: "warning" }),
  ];

  it("lists each program with its message and, on request, when it happens", () => {
    renderWithProviders(<ConflictList conflicts={conflicts} showTrigger />, { language });
    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent("Discord");
    expect(items[0]).toHaveTextContent("Overlay may stop.");
    expect(items[0]).toHaveTextContent(opt("conflicts.onEnable"));
    expect(items[1]).toHaveTextContent(opt("conflicts.onDisable"));
  });

  it("leaves the trigger out by default", () => {
    renderWithProviders(<ConflictList conflicts={conflicts} />, { language });
    expect(screen.getAllByRole("listitem")[0]).not.toHaveTextContent(opt("conflicts.onEnable"));
  });

  it("names up to two programs once each and counts the rest", () => {
    renderWithProviders(
      <ConflictHint
        conflicts={[
          conflict({ program: "A" }),
          conflict({ program: "A", message: "Another reason." }),
          conflict({ program: "B" }),
        ]}
      />,
      { language },
    );
    expect(screen.getByText(opt("conflicts.mayAffect", { names: "A, B" }))).toBeInTheDocument();
  });

  it("renders nothing without conflicts", () => {
    renderWithProviders(
      <div data-testid="hint">
        <ConflictHint conflicts={[]} />
      </div>,
      { language },
    );
    expect(screen.getByTestId("hint")).toBeEmptyDOMElement();
  });
});
