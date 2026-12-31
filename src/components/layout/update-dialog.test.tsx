import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { queries, queryClient } from "@/lib/queries";
import type { RepairResult } from "@/lib/types";
import RepairPage from "@/pages/RepairPage";
import { useUpdater } from "@/stores/updater";
import { pending, deferred } from "@/test/promises";
import { cs2benchStatus, updateMetadata } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith, sendToChannel } from "@/test/tauri";
import { UpdateDialog } from "./update-dialog";

const NOTES = { en: "Faster cleanup.", "pt-BR": "Limpeza mais veloz." } as const;
const BODY = `<!-- lang:en -->\n${NOTES.en}\n<!-- lang:pt-BR -->\n${NOTES["pt-BR"]}`;

/** What the boot prefetch leaves for the dialog: admin and no CS2 benchmark (the update itself is fetched). */
const BOOT_DATA = { isAdmin: true, cs2bench: cs2benchStatus() };

const PENDING_BENCH = {
  profileId: "p",
  profileName: "P",
  stage: "awaitingRestart" as const,
  startedAt: 0,
  restartDone: false,
};

const stripTags = (text: string) => text.replace(/<\/?\w+>/g, "");
const findDialog = () => screen.findByRole("dialog", { name: i18n.t("layout:update.dialog.title") });
const updateNow = () => screen.getByRole("button", { name: i18n.t("layout:update.dialog.updateNow") });

/** Update 0.2.0 found by the check at boot; `download_and_install` as given (default: held open). */
function mockUpdate(downloadAndInstall: unknown = pending) {
  return mockTauri({
    "plugin:updater|check": updateMetadata({ version: "0.2.0", currentVersion: "0.1.0", body: BODY }),
    "plugin:updater|download_and_install": downloadAndInstall,
    "plugin:process|restart": undefined,
  });
}

describe.each(TEST_LANGUAGES)("UpdateDialog (%s)", (language) => {
  it("opens by itself when the boot check finds a new version, with the notes in the current language", async () => {
    mockUpdate();
    renderWithProviders(<UpdateDialog />, { language, queryData: BOOT_DATA });

    const dialog = await findDialog();
    expect(dialog).toHaveTextContent(
      stripTags(i18n.t("layout:update.dialog.description", { version: "0.2.0", current: "0.1.0" })),
    );
    expect(within(dialog).getByText(i18n.t("layout:update.dialog.whatsNew"))).toBeInTheDocument();
    const other = language === "en" ? "pt-BR" : "en";
    expect(within(dialog).getByText(NOTES[language])).toBeInTheDocument();
    expect(within(dialog).queryByText(NOTES[other])).toBeNull();
    // Admin, no benchmark: no hints, install allowed.
    expect(within(dialog).queryByText(i18n.t("layout:update.dialog.adminHint"))).toBeNull();
    expect(updateNow()).toBeEnabled();
  });

  it("closes on “Not now” and does not open by itself again", async () => {
    mockUpdate();
    const { user } = renderWithProviders(<UpdateDialog />, { language, queryData: BOOT_DATA });

    const dialog = await findDialog();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.notNow") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    useUpdater.getState().promptOnce();
    expect(useUpdater.getState().dialogOpen).toBe(false);
  });

  it("downloads with progress, installs and relaunches the app", async () => {
    let channel: unknown;
    const finish = deferred();
    const tauri = mockUpdate(({ onEvent }: { onEvent: unknown }) => {
      channel = onEvent;
      return finish.promise;
    });
    const { user } = renderWithProviders(<UpdateDialog />, { language, queryData: BOOT_DATA });

    await findDialog();
    await user.click(updateNow());
    await waitFor(() => expect(tauri.callsTo("plugin:updater|download_and_install")).toHaveLength(1));
    expect(tauri.callsTo("plugin:updater|download_and_install")[0]).toMatchObject({ rid: 1, timeout: 900_000 });

    // Size not known yet.
    const downloading = i18n.t("layout:update.dialog.downloading");
    expect(screen.getByText(downloading)).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: downloading })).not.toHaveAttribute("aria-valuenow");

    await sendToChannel(
      channel,
      { event: "Started", data: { contentLength: 200 } },
      { event: "Progress", data: { chunkLength: 50 } },
    );
    expect(screen.getByText(i18n.t("layout:update.dialog.downloadingProgress", { progress: 25 }))).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: downloading })).toHaveAttribute("aria-valuenow", "25");

    // While busy: no way to close the dialog, no second install.
    expect(screen.getByRole("button", { name: i18n.t("common:actions.notNow") })).toBeDisabled();
    expect(updateNow()).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();

    await sendToChannel(channel, { event: "Progress", data: { chunkLength: 150 } }, { event: "Finished" });
    const installing = i18n.t("layout:update.dialog.installing");
    expect(screen.getByText(installing)).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: installing })).not.toHaveAttribute("aria-valuenow");

    await act(async () => finish.resolve());
    await waitFor(() => expect(tauri.callsTo("plugin:process|restart")).toHaveLength(1));
  });

  it("shows the error and lets the user retry when the update fails", async () => {
    const tauri = mockUpdate(rejectWith("Signature mismatch (backend message)"));
    const { user } = renderWithProviders(<UpdateDialog />, { language, queryData: BOOT_DATA });

    await findDialog();
    await user.click(updateNow());

    expect(await screen.findByRole("alert")).toHaveTextContent(
      i18n.t("layout:update.dialog.failed", { error: "Signature mismatch (backend message)" }),
    );
    const retry = screen.getByRole("button", { name: i18n.t("common:actions.retry") });
    expect(retry).toBeEnabled();
    expect(screen.getByRole("button", { name: i18n.t("common:actions.notNow") })).toBeEnabled();

    await user.click(retry);
    await waitFor(() => expect(tauri.callsTo("plugin:updater|download_and_install")).toHaveLength(2));
    expect(tauri.callsTo("plugin:process|restart")).toEqual([]);
  });

  it("warns that Windows may ask for administrator permission", async () => {
    mockUpdate();
    renderWithProviders(<UpdateDialog />, { language, queryData: { ...BOOT_DATA, isAdmin: false } });

    expect(within(await findDialog()).getByText(i18n.t("layout:update.dialog.adminHint"))).toBeInTheDocument();
  });

  it("waits for a pending CS2 benchmark before opening by itself", async () => {
    const tauri = mockUpdate();
    renderWithProviders(<UpdateDialog />, {
      language,
      queryData: { ...BOOT_DATA, cs2bench: cs2benchStatus({ pending: PENDING_BENCH }) },
    });
    await waitFor(() => expect(tauri.callsTo("plugin:updater|check")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();

    // The benchmark finished: now it opens.
    act(() => queryClient.setQueryData(queries.cs2bench.queryKey, cs2benchStatus()));
    expect(await findDialog()).toBeInTheDocument();
  });

  it("blocks the install while a CS2 benchmark is pending, even when opened by hand", async () => {
    mockUpdate();
    renderWithProviders(<UpdateDialog />, {
      language,
      queryData: { ...BOOT_DATA, cs2bench: cs2benchStatus({ pending: PENDING_BENCH }) },
    });
    act(() => useUpdater.getState().setDialogOpen(true));

    const dialog = await findDialog();
    expect(within(dialog).getByText(`${i18n.t("layout:update.blockedByBench")}.`)).toBeInTheDocument();
    expect(updateNow()).toBeDisabled();
  });

  it("defers a newly found update until the Windows repair tool finishes", async () => {
    const tauri = mockUpdate();
    const finish = deferred<RepairResult>();
    tauri.on("repair_run", () => finish.promise);
    const { user } = renderWithProviders(
      <>
        <RepairPage />
        <UpdateDialog />
      </>,
      { language, queryData: { ...BOOT_DATA, update: null } },
    );

    await user.click(screen.getByRole("button", { name: i18n.t("repair:actions.sfcVerify.button") }));
    await user.click(
      within(screen.getByRole("alertdialog")).getByRole("button", { name: i18n.t("common:actions.confirm") }),
    );
    await waitFor(() => expect(tauri.callsTo("repair_run")).toHaveLength(1));
    await act(() => queryClient.invalidateQueries({ queryKey: queries.update.queryKey }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    act(() => useUpdater.getState().setDialogOpen(true));
    await findDialog();
    expect(updateNow()).toBeDisabled();
    expect(tauri.callsTo("plugin:updater|download_and_install")).toHaveLength(0);

    await act(async () => finish.resolve({ exitCode: 0, output: "Finished", restartRequired: false }));
    await waitFor(() => expect(updateNow()).toBeEnabled());
  });
});

describe("UpdateDialog without an update", () => {
  it("renders nothing when the boot check finds no new version", async () => {
    const tauri = mockTauri();
    renderWithProviders(<UpdateDialog />, { queryData: BOOT_DATA });

    await waitFor(() => expect(tauri.callsTo("plugin:updater|check")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useUpdater.getState().dialogOpen).toBe(false);
  });

  it("does not open while the CS2 benchmark status is still loading", async () => {
    const tauri = mockUpdate();
    mockTauri({ cs2bench_status: pending });
    renderWithProviders(<UpdateDialog />, { queryData: { isAdmin: true } });

    await waitFor(() => expect(tauri.callsTo("plugin:updater|check")).toHaveLength(1));
    await waitFor(() => expect(tauri.callsTo("cs2bench_status")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
