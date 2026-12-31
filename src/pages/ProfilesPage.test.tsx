import { act, screen, waitFor, within } from "@testing-library/react";
import type { UserEvent } from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import type { ApplyReport, RestorePointResult, TweakConflict, TweakInfo, TweakProfile } from "@/lib/types";
import { useSettings } from "@/stores/settings";
import { pending, deferred } from "@/test/promises";
import { actionTweak, applyReport, profile, protectionOffResult, restorePointResult, tweak } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import ProfilesPage from "./ProfilesPage";

// ---- What this PC looks like: one item of each kind the preview sorts into ----
const gameMode = tweak({ id: "game_mode", name: "Game Mode" });
const hags = tweak({ id: "hags", name: "HAGS", description: "GPU scheduling.", requiresRestart: true });
const timer = tweak({ id: "timer", name: "Timer resolution", applied: true });
const mpo = tweak({ id: "mpo", name: "Disable MPO", locked: "Your GPU doesn't support it." });
const flushDns = actionTweak({ id: "flush_dns", name: "Flush DNS cache" });
const oneDrive = actionTweak({ id: "remove_onedrive", name: "Remove OneDrive", alreadyDone: "OneDrive is gone." });
const TWEAKS = [gameMode, hags, timer, mpo, flushDns, oneDrive];

const competitive = profile({
  id: "competitive",
  name: "Competitive",
  description: "Lowest latency for competitive games.",
  enable: ["game_mode", "hags", "timer", "mpo", "absent"],
  actions: ["flush_dns", "remove_onedrive"],
});
/** Every applicable toggle is already on. */
const light = profile({
  id: "light",
  name: "Light",
  description: "Only the basics.",
  icon: "scale",
  enable: ["timer", "mpo"],
  actions: [],
});
const cs2 = profile({
  id: "cs2",
  name: "Counter-Strike 2",
  description: "Tuned for CS2.",
  category: "game",
  icon: "target",
  enable: ["game_mode"],
  actions: [],
});
const PROFILES = [competitive, light, cs2];

const BOOT_DATA = { profiles: PROFILES, tweaks: TWEAKS };

/** Changes and actions the "Competitive" preview selects by default (the pending items). */
const DEFAULT_APPLY = {
  changes: [
    { id: "game_mode", enabled: true },
    { id: "hags", enabled: true },
  ],
  actions: ["flush_dns"],
};

function conflict(overrides: Partial<TweakConflict> = {}): TweakConflict {
  return {
    program: "WhatsApp",
    message: "Notifications may be late.",
    trigger: "enable",
    severity: "info",
    ...overrides,
  };
}

/** Backend for an apply: restore point created, apply succeeds, tweaks refetched after the apply. */
function mockApplyBackend(overrides: Parameters<typeof mockTauri>[0] = {}) {
  return mockTauri({
    list_tweaks: TWEAKS,
    restore_create_point: restorePointResult(),
    apply_tweaks: applyReport({ applied: ["game_mode", "hags"], actionsRun: ["flush_dns"] }),
    ...overrides,
  });
}

function renderPage(
  language: (typeof TEST_LANGUAGES)[number],
  data: { profiles?: TweakProfile[]; tweaks?: TweakInfo[] } = BOOT_DATA,
) {
  return renderWithProviders(<ProfilesPage />, { language, queryData: data });
}

/** Clicks a profile card and returns its preview panel (a dialog named after the profile). */
async function openPreview(user: UserEvent, name: string) {
  await user.click(screen.getByRole("button", { name: new RegExp(name) }));
  return screen.findByRole("dialog", { name });
}

/** A preview section (`<section>` with its h2 title). */
function previewSection(panel: HTMLElement, title: string) {
  const section = within(panel).getByRole("heading", { level: 2, name: title }).closest("section");
  if (!section) throw new Error(`section "${title}" not found`);
  return within(section);
}

/** Checkbox of one preview row (the whole row is its label, starting with the item name). */
function itemCheckbox(panel: HTMLElement, name: string) {
  return within(panel).getByRole("checkbox", { name: new RegExp(`^${name}`) });
}

const applyButton = (panel: HTMLElement, count: number) =>
  within(panel).getByRole("button", { name: i18n.t("profiles:preview.apply", { count }) });

describe.each(TEST_LANGUAGES)("ProfilesPage (%s)", (language) => {
  it("shows the remaining applicable tweaks and marks a finished profile complete", () => {
    renderPage(language);

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("profiles:title") })).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { level: 2, name: i18n.t("profiles:groups.general.title") }),
    ).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: i18n.t("profiles:groups.game.title") })).toBeInTheDocument();

    const competitiveCard = screen.getByRole("button", { name: /Competitive/ });
    const summary = `${i18n.t("profiles:card.remaining", { count: 2, missing: "2", total: "3" })} · ${i18n.t("profiles:card.tools", { count: 2 })}`;
    expect(within(competitiveCard).getByText(summary)).toBeInTheDocument();
    expect(within(competitiveCard).queryByText(i18n.t("profiles:card.complete"))).not.toBeInTheDocument();

    const lightCard = screen.getByRole("button", { name: /Light/ });
    expect(within(lightCard).getByText(i18n.t("profiles:card.complete"))).toBeInTheDocument();

    const cs2Card = screen.getByRole("button", { name: /Counter-Strike 2/ });
    expect(
      within(cs2Card).getByText(i18n.t("profiles:card.remaining", { count: 1, missing: "1", total: "1" })),
    ).toBeInTheDocument();
  });

  it("shows the page immediately while the profiles are still loading", () => {
    mockTauri({ list_profiles: pending });
    renderPage(language, { tweaks: TWEAKS });

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("profiles:title") })).toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    for (const group of ["general", "game"] as const) {
      const name = i18n.t(`profiles:groups.${group}.title`);
      expect(screen.getByRole("heading", { level: 2, name })).toBeInTheDocument();
    }
  });

  it("shows the backend error and loads the profiles again on retry", async () => {
    const tauri = mockTauri({ list_profiles: rejectWith("Profiles failed (backend message)") });
    const { user } = renderPage(language, { tweaks: TWEAKS });

    expect(await screen.findByText("Profiles failed (backend message)")).toBeInTheDocument();
    expect(screen.getByText(i18n.t("cleanup:queryStates.loadFailed"))).toBeInTheDocument();

    tauri.on("list_profiles", PROFILES);
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await screen.findByRole("button", { name: /Competitive/ })).toBeInTheDocument();
    expect(tauri.callsTo("list_profiles")).toHaveLength(2);
  });

  it("previews exactly what the profile will change, sorted by what happens to each item", async () => {
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    const section = previewSection(panel, i18n.t("profiles:preview.pending.title"));
    expect(section.getByText("Game Mode")).toBeInTheDocument();
    expect(section.getByText("HAGS")).toBeInTheDocument();
    expect(section.getByText(i18n.t("profiles:preview.row.requiresRestart"))).toBeInTheDocument();

    const actions = previewSection(panel, i18n.t("profiles:preview.actions.title"));
    expect(actions.getByText("Flush DNS cache")).toBeInTheDocument();
    expect(actions.queryByText("Remove OneDrive")).not.toBeInTheDocument();

    const alreadyActive = previewSection(panel, i18n.t("profiles:preview.alreadyActive.title"));
    expect(alreadyActive.getByText("Timer resolution")).toBeInTheDocument();

    const locked = previewSection(panel, i18n.t("profiles:preview.locked.title"));
    expect(locked.getByText("Disable MPO")).toBeInTheDocument();
    expect(locked.getByText("Your GPU doesn't support it.")).toBeInTheDocument();

    // A tool already done on this PC never runs again.
    const doneActions = previewSection(panel, i18n.t("profiles:preview.doneActions.title"));
    expect(doneActions.getByText("Remove OneDrive")).toBeInTheDocument();
    expect(doneActions.getByText("OneDrive is gone.")).toBeInTheDocument();

    // Only pending toggles and tools count, all checked by default.
    for (const name of ["Game Mode", "HAGS", "Flush DNS cache"]) expect(itemCheckbox(panel, name)).toBeChecked();
    expect(within(panel).queryByRole("checkbox", { name: /^Timer resolution/ })).not.toBeInTheDocument();
    expect(applyButton(panel, 3)).toBeEnabled();
  });

  it("creates a restore point first and then applies everything in a single apply_tweaks call", async () => {
    const tauri = mockApplyBackend();
    tauri.on("list_tweaks", [
      tweak({ ...gameMode, applied: true }),
      tweak({ ...hags, applied: true }),
      timer,
      mpo,
      flushDns,
      oneDrive,
    ]);
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    expect(within(panel).getByRole("checkbox", { name: i18n.t("profiles:preview.createRestorePoint") })).toBeChecked();
    await user.click(applyButton(panel, 3));

    // Result summary in the panel, no duplicate toast, and the button turns into "Close".
    expect(await within(panel).findByText(i18n.t("profiles:preview.result.title"))).toBeInTheDocument();
    expect(document.querySelector("[data-sonner-toast]")).toBeNull();
    expect(tauri.callsTo("restore_create_point")).toEqual([
      { description: i18n.t("profiles:preview.restorePointDescription", { name: "Competitive" }) },
    ]);
    expect(tauri.callsTo("apply_tweaks")).toEqual([DEFAULT_APPLY]);
    const order = tauri.calls.map((c) => c.cmd).filter((c) => c === "restore_create_point" || c === "apply_tweaks");
    expect(order).toEqual(["restore_create_point", "apply_tweaks"]);

    const tweaksText = i18n.t("profiles:preview.result.tweaks", { count: 2 });
    const toolsText = i18n.t("profiles:preview.result.tools", { count: 1 });
    expect(
      within(panel).getByText(
        i18n.t("profiles:preview.result.summaryWithTools", { tweaks: tweaksText, tools: toolsText }),
      ),
    ).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: i18n.t("common:actions.close") })).toBeInTheDocument();

    // Tweaks refetched: the toggles now show as already on; the tool that just ran is unchecked (no repeat by accident).
    await waitFor(() =>
      expect(
        previewSection(panel, i18n.t("profiles:preview.alreadyActive.title")).getByText("Game Mode"),
      ).toBeInTheDocument(),
    );
    expect(tauri.callsTo("list_tweaks")).toHaveLength(1);
    expect(itemCheckbox(panel, "Flush DNS cache")).not.toBeChecked();
    expect(within(panel).getByRole("button", { name: i18n.t("profiles:preview.nothingSelected") })).toBeDisabled();
  });

  it("applies only the items left checked", async () => {
    const tauri = mockApplyBackend();
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    await user.click(itemCheckbox(panel, "HAGS"));
    await user.click(itemCheckbox(panel, "Flush DNS cache"));
    expect(within(panel).getAllByText(i18n.t("profiles:preview.pending.unchecked"))).toHaveLength(1);
    expect(within(panel).getByText(i18n.t("profiles:preview.actions.unchecked"))).toBeInTheDocument();

    await user.click(applyButton(panel, 1));
    await waitFor(() =>
      expect(tauri.callsTo("apply_tweaks")).toEqual([{ changes: [{ id: "game_mode", enabled: true }], actions: [] }]),
    );
  });

  it("disables the apply button when nothing is selected", async () => {
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    for (const name of ["Game Mode", "HAGS", "Flush DNS cache"]) await user.click(itemCheckbox(panel, name));
    expect(within(panel).getByRole("button", { name: i18n.t("profiles:preview.nothingSelected") })).toBeDisabled();
  });

  it("skips the restore point when it is off in the settings", async () => {
    useSettings.setState({ autoRestorePoint: false });
    const tauri = mockApplyBackend();
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    expect(
      within(panel).getByRole("checkbox", { name: i18n.t("profiles:preview.createRestorePoint") }),
    ).not.toBeChecked();
    await user.click(applyButton(panel, 3));

    await waitFor(() => expect(tauri.callsTo("apply_tweaks")).toEqual([DEFAULT_APPLY]));
    expect(tauri.callsTo("restore_create_point")).toEqual([]);
  });

  it("skips the restore point when the user unchecks it in the panel", async () => {
    const tauri = mockApplyBackend();
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    await user.click(within(panel).getByRole("checkbox", { name: i18n.t("profiles:preview.createRestorePoint") }));
    await user.click(applyButton(panel, 3));

    await waitFor(() => expect(tauri.callsTo("apply_tweaks")).toHaveLength(1));
    expect(tauri.callsTo("restore_create_point")).toEqual([]);
    // The panel choice does not change the global setting.
    expect(useSettings.getState().autoRestorePoint).toBe(true);
  });

  it("with System Protection off, asks before applying and can go on without a restore point", async () => {
    const tauri = mockApplyBackend({
      restore_create_point: protectionOffResult("Protection is off on C: (backend message)"),
      restore_open_protection_settings: undefined,
    });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
    expect(within(dialog).getByText("Protection is off on C: (backend message)")).toBeInTheDocument();
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    // No error toast: the dialog explains it.
    expect(screen.queryByText(i18n.t("profiles:preview.applyFailed"))).not.toBeInTheDocument();

    // "Open System Protection" opens the Windows settings and keeps the dialog open.
    await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:protection.open") }));
    await waitFor(() => expect(tauri.callsTo("restore_open_protection_settings")).toHaveLength(1));
    expect(dialog).toBeInTheDocument();

    // "Apply without a restore point": applies once, without trying the restore point again.
    await user.click(within(dialog).getByRole("button", { name: i18n.t("profiles:preview.applyWithoutPoint") }));
    await waitFor(() => expect(tauri.callsTo("apply_tweaks")).toEqual([DEFAULT_APPLY]));
    expect(tauri.callsTo("restore_create_point")).toHaveLength(1);
    expect(await within(panel).findByText(i18n.t("profiles:preview.result.title"))).toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("with System Protection off, cancelling applies nothing", async () => {
    const tauri = mockApplyBackend({ restore_create_point: protectionOffResult() });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));

    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    expect(applyButton(panel, 3)).toBeEnabled();
  });

  it("does not apply anything when the restore point fails", async () => {
    const tauri = mockApplyBackend({ restore_create_point: restorePointResult({ ok: false, message: "VSS error" }) });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    expect(await screen.findByText(i18n.t("profiles:preview.applyFailed"))).toBeInTheDocument();
    expect(screen.getByText(i18n.t("profiles:preview.restorePointFailed", { error: "VSS error" }))).toBeInTheDocument();
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    expect(applyButton(panel, 3)).toBeEnabled();
  });

  it("shows the backend error when applying fails and lets the user try again", async () => {
    const tauri = mockApplyBackend({ apply_tweaks: rejectWith("Access denied (backend message)") });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    expect(await screen.findByText(i18n.t("profiles:preview.applyFailed"))).toBeInTheDocument();
    expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
    await waitFor(() => expect(applyButton(panel, 3)).toBeEnabled());
    expect(tauri.callsTo("apply_tweaks")).toHaveLength(1);
  });

  it("reports partial failures and the restart", async () => {
    mockApplyBackend({
      apply_tweaks: applyReport({
        applied: ["game_mode"],
        failed: [{ id: "hags", name: "HAGS", error: "Driver refused (backend message)" }],
        restartRequired: true,
      }),
    });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    expect(await within(panel).findByText(i18n.t("profiles:preview.result.titlePartial"))).toBeInTheDocument();
    expect(document.querySelector("[data-sonner-toast]")).toBeNull();
    expect(within(panel).getByText(/Driver refused \(backend message\)/)).toBeInTheDocument();
    expect(within(panel).getByText(i18n.t("profiles:preview.result.restartRequired"))).toBeInTheDocument();
  });

  it("leaves items that may break a program unchecked and asks before applying items with conflicts", async () => {
    const whatsapp = tweak({ id: "no_bg_apps", name: "Block background apps", conflicts: [conflict()] });
    const discord = tweak({
      id: "no_overlay",
      name: "Disable overlays",
      conflicts: [conflict({ program: "Discord", message: "Overlay stops working.", severity: "warning" })],
    });
    const p = profile({ id: "p", name: "Clean", enable: ["no_bg_apps", "no_overlay"], actions: [] });
    const tauri = mockApplyBackend({ list_tweaks: [whatsapp, discord] });
    const { user } = renderPage(language, { profiles: [p], tweaks: [whatsapp, discord] });
    const panel = await openPreview(user, "Clean");

    // Warning -> unchecked by default, with the reason; info -> checked, conflict still shown.
    expect(itemCheckbox(panel, "Disable overlays")).not.toBeChecked();
    expect(within(panel).getByText(i18n.t("profiles:preview.row.uncheckedByDefault"))).toBeInTheDocument();
    expect(
      within(panel).getByText(
        i18n.t("profiles:preview.row.mayAffect", { program: "Discord", message: "Overlay stops working." }),
      ),
    ).toBeInTheDocument();
    expect(itemCheckbox(panel, "Block background apps")).toBeChecked();

    // Cancel: nothing applied.
    await user.click(applyButton(panel, 1));
    let dialog = await screen.findByRole("alertdialog", { name: i18n.t("profiles:preview.confirm.title") });
    expect(within(dialog).getByText("WhatsApp")).toBeInTheDocument();
    expect(within(dialog).queryByText("Discord")).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    expect(tauri.callsTo("restore_create_point")).toEqual([]);

    // Go ahead: applies only the checked item.
    await user.click(applyButton(panel, 1));
    dialog = await screen.findByRole("alertdialog", { name: i18n.t("profiles:preview.confirm.title") });
    await user.click(within(dialog).getByRole("button", { name: i18n.t("profiles:preview.confirm.proceed") }));
    await waitFor(() =>
      expect(tauri.callsTo("apply_tweaks")).toEqual([{ changes: [{ id: "no_bg_apps", enabled: true }], actions: [] }]),
    );
  });

  it("says there is nothing to do when everything is already on", async () => {
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Light");

    expect(within(panel).getByText(i18n.t("profiles:preview.nothingToDo"))).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: i18n.t("profiles:preview.nothingSelected") })).toBeDisabled();
  });

  it("shows the error when the optimizations can't be loaded, and retries", async () => {
    const tauri = mockTauri({ list_tweaks: rejectWith("Tweaks failed (backend message)") });
    const { user } = renderPage(language, { profiles: PROFILES });
    const panel = await openPreview(user, "Competitive");

    expect(await within(panel).findByText(i18n.t("profiles:preview.loadFailed"))).toBeInTheDocument();
    expect(within(panel).getByText("Tweaks failed (backend message)")).toBeInTheDocument();

    tauri.on("list_tweaks", TWEAKS);
    await user.click(within(panel).getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await within(panel).findByText("Game Mode")).toBeInTheDocument();
    expect(within(panel).queryByText(i18n.t("profiles:preview.loadFailed"))).not.toBeInTheDocument();
  });

  it("closes the panel with Cancel without applying anything", async () => {
    const tauri = mockApplyBackend();
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");

    await user.click(within(panel).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("apply_tweaks")).toEqual([]);
    expect(tauri.callsTo("restore_create_point")).toEqual([]);
  });

  // Regression: the busy button's spinner had no label, so screen readers read the shadcn default
  // ("Loading") in English before the translated text ("Loading Criando ponto de restauração…" in pt-BR).
  it("names the busy button only with the translated step, and can't be closed while busy", async () => {
    const finishPoint = deferred<RestorePointResult>();
    const finishApply = deferred<ApplyReport>();
    const tauri = mockApplyBackend({
      restore_create_point: () => finishPoint.promise,
      apply_tweaks: () => finishApply.promise,
    });
    const { user } = renderPage(language);
    const panel = await openPreview(user, "Competitive");
    await user.click(applyButton(panel, 3));

    const progressName = i18n.t("common:progress.operations.profile");
    const bar = await within(panel).findByRole("progressbar", { name: progressName }, { timeout: 3_000 });
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(
      within(panel).getByText(
        i18n.t("common:progress.stage", {
          index: "1",
          total: "2",
          name: i18n.t("common:progress.stages.restorePoint"),
        }),
      ),
    ).toBeVisible();

    const creating = await within(panel).findByRole("button", {
      name: i18n.t("profiles:preview.creatingRestorePoint"),
    });
    expect(creating).toBeDisabled();
    expect(within(panel).getByRole("checkbox", { name: i18n.t("profiles:preview.createRestorePoint") })).toBeDisabled();
    expect(itemCheckbox(panel, "Game Mode")).toBeDisabled();
    // Escape does not close the panel in the middle of the apply.
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog", { name: "Competitive" })).toBeInTheDocument();

    await act(async () => finishPoint.resolve(restorePointResult()));
    expect(await within(panel).findByRole("button", { name: i18n.t("profiles:preview.applying") })).toBeDisabled();
    expect(tauri.callsTo("apply_tweaks")).toHaveLength(1);
    expect(
      within(panel).getByText(
        i18n.t("common:progress.stage", {
          index: "2",
          total: "2",
          name: i18n.t("common:progress.stages.applyProfile"),
        }),
      ),
    ).toBeVisible();

    await act(async () =>
      finishApply.resolve(applyReport({ applied: ["game_mode", "hags"], actionsRun: ["flush_dns"] })),
    );
    expect(await within(panel).findByText(i18n.t("profiles:preview.result.title"))).toBeInTheDocument();
    expect(within(panel).queryByRole("progressbar", { name: progressName })).not.toBeInTheDocument();
  });
});
