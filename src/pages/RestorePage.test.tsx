import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { formatBytes, formatUnixDateTime } from "@/lib/format";
import type { BackupFile, GameBackupFile, RestorePoint, RestorePointResult } from "@/lib/types";
import {
  actionResult,
  BACKUP_TIME,
  backupFile,
  gameBackupFile,
  hardwareReport,
  protectionOffResult,
  restorePoint,
  restorePointResult,
  revertAllReport,
} from "@/test/fixtures";
import { pending, deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES, type QuerySeed } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import RestorePage from "./RestorePage";

const DAY = 86_400;

/** Out of order on purpose: the screen sorts points by sequence and backups by date (newest first). */
const POINTS: RestorePoint[] = [
  restorePoint({ sequence: 3, description: "Before the Competitive profile", createdAt: "12/19/2026 9:15 AM" }),
  restorePoint({ sequence: 7, description: "Manual point", createdAt: "12/20/2026 12:00 PM" }),
];
const OLD_BACKUP = backupFile({
  name: "deepscan-20261210-080000.reg",
  createdAt: BACKUP_TIME - 10 * DAY,
  sizeBytes: 512,
});
const NEW_BACKUP = backupFile({
  name: "deepscan-20261220-120000.reg",
  createdAt: BACKUP_TIME,
  sizeBytes: 3 * 1024 * 1024,
});
const GAME_BACKUPS: GameBackupFile[] = [
  gameBackupFile({ name: "cs2_video-20261220-120000.txt", kind: "cs2Video", usedByRevert: true }),
  gameBackupFile({ name: "cs2_machine_convars-20261220-120000.vcfg", kind: "cs2FpsMax", sizeBytes: 900 }),
];

const BOOT_DATA = {
  restorePoints: POINTS,
  isAdmin: true,
  backups: [OLD_BACKUP, NEW_BACKUP],
  gameBackups: GAME_BACKUPS,
  hardware: hardwareReport({ checks: [] }),
} satisfies QuerySeed;

type Language = (typeof TEST_LANGUAGES)[number];

function renderPage(language: Language, data: QuerySeed = BOOT_DATA) {
  return renderWithProviders(<RestorePage />, { language, queryData: data });
}

/** A screen section (`<section>` with its h2 title). */
function section(title: string) {
  const el = screen.getByRole("heading", { level: 2, name: title }).closest("section");
  if (!el) throw new Error(`section "${title}" not found`);
  return within(el);
}

const pointsSection = () => section(i18n.t("restore:points.title"));
const registrySection = () => section(i18n.t("restore:backups.registry.title"));
const gameSection = () => section(i18n.t("restore:backups.game.title"));

/** Titles of the rows of a list, in order (SettingsRow titles). */
function rowTitles(container: HTMLElement) {
  return [...container.querySelectorAll('[data-slot="item-title"]')].map((el) => el.textContent);
}

type User = ReturnType<typeof renderPage>["user"];

async function openCreateDialog(user: User) {
  await user.click(screen.getByRole("button", { name: i18n.t("restore:create.trigger") }));
  return screen.findByRole("dialog", { name: i18n.t("restore:create.title") });
}
const descriptionInput = (dialog: HTMLElement) =>
  within(dialog).getByRole("textbox", { name: i18n.t("restore:create.label") });
const submitButton = (dialog: HTMLElement) =>
  within(dialog).getByRole("button", { name: i18n.t("restore:create.submit") });

/** Clicks "Revert all" and confirms in the dialog. */
async function confirmRevert(user: User) {
  await user.click(screen.getByRole("button", { name: i18n.t("restore:revert.button") }));
  const dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:revert.dialog.title") });
  await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:revert.button") }));
}

/** "Restore" button of one registry backup row. */
function restoreButtonOf(name: string) {
  const item = registrySection().getByText(name).closest<HTMLElement>('[data-slot="item"]');
  if (!item) throw new Error(`backup row "${name}" not found`);
  return within(item).getByRole("button", { name: i18n.t("restore:backups.restoreFile", { name }) });
}

const label = (name: string) => i18n.t("restore:backups.delete.label", { name });

describe.each(TEST_LANGUAGES)("RestorePage (%s)", (language) => {
  // Regression: a failed read of the AMD backup was titled "Couldn't revert", though nothing was reverted.
  it("says the graphics driver backup could not be read, not that reverting failed", async () => {
    const tauri = mockTauri({ gpu_backups: rejectWith("Damaged backup file") });
    renderPage(language);
    expect(await screen.findByText(i18n.t("graphicsDriver:apply.readFailed"))).toBeInTheDocument();
    expect(screen.getByText("Damaged backup file")).toBeInTheDocument();
    expect(screen.queryByText(i18n.t("graphicsDriver:apply.revertFailed"))).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: i18n.t("graphicsDriver:apply.revert") })).toBeEnabled();
    // Regression: the Revert button read the failed query again on mount, which hid it, over and over.
    expect(tauri.callsTo("gpu_backups")).toHaveLength(1);
  });

  it("renders every section with the boot data", () => {
    renderPage(language);

    expect(screen.getByRole("heading", { level: 1, name: i18n.t("restore:title") })).toBeInTheDocument();
    for (const key of [
      "restore:revert.sectionTitle",
      "restore:points.title",
      "restore:backups.registry.title",
      "restore:backups.game.title",
    ] as const) {
      expect(screen.getByRole("heading", { level: 2, name: i18n.t(key) })).toBeInTheDocument();
    }
    expect(screen.getByRole("button", { name: i18n.t("restore:revert.button") })).toBeInTheDocument();
  });

  it("names each restore button with its backup file", () => {
    renderPage(language);
    for (const backup of [OLD_BACKUP, NEW_BACKUP]) {
      expect(restoreButtonOf(backup.name)).toHaveAccessibleName(
        `${language === "en" ? "Restore" : "Restaurar"} ${backup.name}`,
      );
    }
  });

  describe("restore points", () => {
    it("lists the points newest first, with the date the backend formatted in the current language", () => {
      renderPage(language);
      const list = pointsSection().getByText("Manual point").closest<HTMLElement>(".divide-y");

      expect(rowTitles(list!)).toEqual(["Manual point", "Before the Competitive profile"]);
      expect(pointsSection().getByText("12/20/2026 12:00 PM")).toBeInTheDocument();
      expect(pointsSection().getByText("12/19/2026 9:15 AM")).toBeInTheDocument();
    });

    it("shows the restore controls immediately while the points are still loading", () => {
      mockTauri({ restore_list_points: pending });
      renderPage(language, { ...BOOT_DATA, restorePoints: undefined });

      expect(pointsSection().getByRole("button", { name: i18n.t("restore:points.goBack.button") })).toBeInTheDocument();
      expect(pointsSection().queryByRole("status")).not.toBeInTheDocument();
      expect(pointsSection().queryByText(i18n.t("restore:points.empty.title"))).not.toBeInTheDocument();
    });

    it("shows the backend error and loads the points again on retry", async () => {
      const tauri = mockTauri({ restore_list_points: rejectWith("WMI failed (backend message)") });
      const { user } = renderPage(language, { ...BOOT_DATA, restorePoints: undefined });

      expect(await pointsSection().findByText("WMI failed (backend message)")).toBeInTheDocument();
      tauri.on("restore_list_points", POINTS);
      await user.click(pointsSection().getByRole("button", { name: i18n.t("common:actions.retry") }));

      expect(await pointsSection().findByText("Manual point")).toBeInTheDocument();
      expect(tauri.callsTo("restore_list_points")).toHaveLength(2);
    });

    it("shows the empty state when there are no points", () => {
      renderPage(language, { ...BOOT_DATA, restorePoints: [] });

      expect(pointsSection().getByText(i18n.t("restore:points.empty.title"))).toBeInTheDocument();
      expect(pointsSection().getByText(i18n.t("restore:points.empty.description"))).toBeInTheDocument();
    });

    // Regression: before knowing whether the app is elevated, an empty answer claimed there were no points.
    it("makes no empty claim before knowing whether it runs as administrator", () => {
      mockTauri({ is_admin: pending });
      renderPage(language, { ...BOOT_DATA, restorePoints: [], isAdmin: undefined });

      expect(pointsSection().queryByText(i18n.t("restore:points.empty.title"))).not.toBeInTheDocument();
    });

    it("without administrator rights, explains why the list is empty and offers to restart as admin", async () => {
      const tauri = mockTauri({ relaunch_as_admin: undefined });
      const { user } = renderPage(language, { ...BOOT_DATA, restorePoints: [], isAdmin: false });

      expect(pointsSection().getByText(i18n.t("restore:points.needsAdmin.title"))).toBeInTheDocument();
      expect(pointsSection().queryByText(i18n.t("restore:points.empty.title"))).not.toBeInTheDocument();
      await user.click(pointsSection().getByRole("button", { name: i18n.t("restore:points.needsAdmin.relaunch") }));

      await waitFor(() => expect(tauri.callsTo("relaunch_as_admin")).toHaveLength(1));
    });

    it("shows the backend error when restarting as admin fails", async () => {
      mockTauri({ relaunch_as_admin: rejectWith("UAC cancelled (backend message)") });
      const { user } = renderPage(language, { ...BOOT_DATA, restorePoints: [], isAdmin: false });

      await user.click(pointsSection().getByRole("button", { name: i18n.t("restore:points.needsAdmin.relaunch") }));
      expect(await screen.findByText(i18n.t("restore:points.relaunchFailed"))).toBeInTheDocument();
      expect(screen.getByText("UAC cancelled (backend message)")).toBeInTheDocument();
    });

    it("opens System Restore, and shows the backend error when it fails", async () => {
      const tauri = mockTauri({ restore_open_system_ui: undefined });
      const { user } = renderPage(language);
      const button = pointsSection().getByRole("button", { name: i18n.t("restore:points.goBack.button") });

      await user.click(button);
      await waitFor(() => expect(tauri.callsTo("restore_open_system_ui")).toHaveLength(1));
      expect(screen.queryByText(i18n.t("restore:points.openUiFailed"))).not.toBeInTheDocument();

      tauri.on("restore_open_system_ui", rejectWith("rstrui.exe missing (backend message)"));
      await user.click(button);
      expect(await screen.findByText(i18n.t("restore:points.openUiFailed"))).toBeInTheDocument();
      expect(screen.getByText("rstrui.exe missing (backend message)")).toBeInTheDocument();
    });
  });

  describe("create restore point", () => {
    it("suggests a description in the current language and cancelling creates nothing", async () => {
      const tauri = mockTauri({ restore_create_point: restorePointResult() });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);

      expect(descriptionInput(dialog)).toHaveValue(i18n.t("restore:create.defaultDescription"));
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));

      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      expect(tauri.callsTo("restore_create_point")).toEqual([]);
    });

    it("creates the point with the default description, closes and refreshes the list", async () => {
      const tauri = mockTauri({
        restore_create_point: restorePointResult({ message: "Point created (backend message)" }),
        restore_list_points: [...POINTS, restorePoint({ sequence: 8, description: "Brand new point" })],
      });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));

      expect(await screen.findByText(i18n.t("restore:create.created"))).toBeInTheDocument();
      expect(screen.getByText("Point created (backend message)")).toBeInTheDocument();
      expect(tauri.callsTo("restore_create_point")).toEqual([
        { description: i18n.t("restore:create.defaultDescription") },
      ]);
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
      expect(await pointsSection().findByText("Brand new point")).toBeInTheDocument();
      expect(tauri.callsTo("restore_list_points")).toHaveLength(1);
    });

    it("uses the description typed by the user, trimmed, and falls back to the default when blank", async () => {
      const tauri = mockTauri({ restore_create_point: restorePointResult({ ok: false, message: "Busy" }) });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);

      await user.clear(descriptionInput(dialog));
      await user.type(descriptionInput(dialog), "  Before the GPU driver  ");
      await user.click(submitButton(dialog));
      await waitFor(() =>
        expect(tauri.callsTo("restore_create_point")).toEqual([{ description: "Before the GPU driver" }]),
      );

      await user.clear(descriptionInput(dialog));
      await user.type(descriptionInput(dialog), "   ");
      await user.click(submitButton(dialog));
      await waitFor(() => expect(tauri.callsTo("restore_create_point")).toHaveLength(2));
      expect(tauri.callsTo("restore_create_point")[1]).toEqual({
        description: i18n.t("restore:create.defaultDescription"),
      });
    });

    it("resets the description to the default when the dialog opens again", async () => {
      mockTauri({ restore_create_point: restorePointResult() });
      const { user } = renderPage(language);
      let dialog = await openCreateDialog(user);
      await user.clear(descriptionInput(dialog));
      await user.type(descriptionInput(dialog), "Something else");
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

      dialog = await openCreateDialog(user);
      expect(descriptionInput(dialog)).toHaveValue(i18n.t("restore:create.defaultDescription"));
    });

    it("with System Protection off, explains it in the dialog and offers to open the settings", async () => {
      const tauri = mockTauri({
        restore_create_point: protectionOffResult("Protection is off on C: (backend message)"),
        restore_open_protection_settings: undefined,
      });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));

      expect(await within(dialog).findByText(/Protection is off on C: \(backend message\)/)).toBeInTheDocument();
      expect(within(dialog).getByText(new RegExp(i18n.t("restore:create.tryAgainHint")))).toBeInTheDocument();
      // No toast: the dialog stays open with the explanation.
      expect(screen.queryByText(i18n.t("restore:create.created"))).not.toBeInTheDocument();
      expect(screen.queryByText(i18n.t("restore:create.failed"))).not.toBeInTheDocument();

      await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:protection.open") }));
      await waitFor(() => expect(tauri.callsTo("restore_open_protection_settings")).toHaveLength(1));
      expect(screen.getByRole("dialog", { name: i18n.t("restore:create.title") })).toBeInTheDocument();
    });

    it("shows the error when opening the System Protection settings fails", async () => {
      mockTauri({
        restore_create_point: protectionOffResult(),
        restore_open_protection_settings: rejectWith("SystemPropertiesProtection failed (backend message)"),
      });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));
      await user.click(await within(dialog).findByRole("button", { name: i18n.t("restore:protection.open") }));

      expect(await screen.findByText(i18n.t("restore:protection.openFailed"))).toBeInTheDocument();
      expect(screen.getByText("SystemPropertiesProtection failed (backend message)")).toBeInTheDocument();
    });

    it("shows the backend message when Windows fails to create the point, keeping the dialog open", async () => {
      mockTauri({ restore_create_point: restorePointResult({ ok: false, message: "VSS error (backend message)" }) });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));

      expect(await screen.findByText(i18n.t("restore:create.failed"))).toBeInTheDocument();
      expect(screen.getByText("VSS error (backend message)")).toBeInTheDocument();
      expect(screen.getByRole("dialog", { name: i18n.t("restore:create.title") })).toBeInTheDocument();
      expect(submitButton(dialog)).toBeEnabled();
    });

    it("shows the backend error when the command fails", async () => {
      mockTauri({ restore_create_point: rejectWith("Access denied (backend message)") });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));

      expect(await screen.findByText(i18n.t("restore:create.failed"))).toBeInTheDocument();
      expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
    });

    it("can't be closed while the point is being created", async () => {
      const finish = deferred<RestorePointResult>();
      mockTauri({
        restore_create_point: () => finish.promise,
        restore_list_points: POINTS,
      });
      const { user } = renderPage(language);
      const dialog = await openCreateDialog(user);
      await user.click(submitButton(dialog));

      await waitFor(() => expect(descriptionInput(dialog)).toBeDisabled());
      expect(
        await within(dialog).findByRole(
          "progressbar",
          {
            name: i18n.t("common:progress.operations.restoreCreate"),
          },
          { timeout: 3_000 },
        ),
      ).not.toHaveAttribute("aria-valuenow");
      expect(within(dialog).getByRole("status", { name: i18n.t("restore:create.creatingLabel") })).toBeInTheDocument();
      expect(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") })).toBeDisabled();
      await user.keyboard("{Escape}");
      expect(screen.getByRole("dialog", { name: i18n.t("restore:create.title") })).toBeInTheDocument();

      await act(async () => finish.resolve(restorePointResult()));
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    });
  });

  describe("revert all optimizations", () => {
    it("reverts only after confirming", async () => {
      const tauri = mockTauri({
        revert_all_tweaks: revertAllReport({ reverted: 4, message: "4 reverted (backend)" }),
        hardware_scan: hardwareReport({ checks: [] }),
      });
      const { user } = renderPage(language);

      await user.click(screen.getByRole("button", { name: i18n.t("restore:revert.button") }));
      const dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:revert.dialog.title") });
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("revert_all_tweaks")).toEqual([]);

      await confirmRevert(user);
      expect(await screen.findByText(i18n.t("restore:revert.toast.done"))).toBeInTheDocument();
      expect(screen.getByText("4 reverted (backend)")).toBeInTheDocument();
      expect(tauri.callsTo("revert_all_tweaks")).toHaveLength(1);
    });

    it.each([
      ["failedAll", revertAllReport({ ok: false, message: "Backend detail" })],
      ["pendingStep", revertAllReport({ pending: 1, message: "Backend detail" })],
      ["nothing", revertAllReport({ reverted: 0, message: "Backend detail" })],
    ] as const)("shows the %s toast for that report", async (toastKey, report) => {
      mockTauri({ revert_all_tweaks: report, hardware_scan: hardwareReport({ checks: [] }) });
      const { user } = renderPage(language);
      await confirmRevert(user);

      expect(await screen.findByText(i18n.t(`restore:revert.toast.${toastKey}`))).toBeInTheDocument();
      expect(screen.getByText("Backend detail")).toBeInTheDocument();
    });

    it("shows only the title when there are no saved optimizations to revert", async () => {
      mockTauri({
        revert_all_tweaks: revertAllReport({ reverted: 0, message: "" }),
        hardware_scan: hardwareReport({ checks: [] }),
      });
      const { user } = renderPage(language);
      await confirmRevert(user);

      expect(await screen.findByText(i18n.t("restore:revert.toast.nothing"))).toBeInTheDocument();
      expect(document.querySelector("[data-sonner-toast] [data-description]")).toBeNull();
    });

    it("shows the backend error and enables the button again", async () => {
      mockTauri({
        revert_all_tweaks: rejectWith("Access denied (backend message)"),
        hardware_scan: hardwareReport({ checks: [] }),
      });
      const { user } = renderPage(language);
      await confirmRevert(user);

      expect(await screen.findByText(i18n.t("restore:revert.toast.failed"))).toBeInTheDocument();
      expect(screen.getByText("Access denied (backend message)")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: i18n.t("restore:revert.button") })).toBeEnabled();
    });
  });

  describe("registry backups", () => {
    it("lists the backups newest first, with date and size in the current format", () => {
      renderPage(language);
      const list = registrySection().getByText(NEW_BACKUP.name).closest<HTMLElement>(".divide-y");

      expect(rowTitles(list!)).toEqual([NEW_BACKUP.name, OLD_BACKUP.name]);
      for (const b of [NEW_BACKUP, OLD_BACKUP] as BackupFile[]) {
        const text = `${formatUnixDateTime(b.createdAt)} · ${formatBytes(b.sizeBytes)}`;
        expect(registrySection().getByText(text)).toBeInTheDocument();
      }
    });

    it("restores a backup only after confirming", async () => {
      const tauri = mockTauri({ restore_import_backup: actionResult({ message: "Imported (backend message)" }) });
      const { user } = renderPage(language);

      await user.click(restoreButtonOf(OLD_BACKUP.name));
      let dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:backups.confirm.title") });
      expect(within(dialog).getByText(OLD_BACKUP.name)).toBeInTheDocument();
      await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
      expect(tauri.callsTo("restore_import_backup")).toEqual([]);

      await user.click(restoreButtonOf(OLD_BACKUP.name));
      dialog = await screen.findByRole("alertdialog", { name: i18n.t("restore:backups.confirm.title") });
      await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:backups.restore") }));

      expect(await screen.findByText(i18n.t("restore:backups.restored"))).toBeInTheDocument();
      expect(screen.getByText("Imported (backend message)")).toBeInTheDocument();
      expect(tauri.callsTo("restore_import_backup")).toEqual([{ name: OLD_BACKUP.name }]);
    });

    it("shows the backend message when the restore does not work", async () => {
      mockTauri({ restore_import_backup: actionResult({ ok: false, message: "reg.exe failed (backend message)" }) });
      const { user } = renderPage(language);

      await user.click(restoreButtonOf(NEW_BACKUP.name));
      const dialog = await screen.findByRole("alertdialog");
      await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:backups.restore") }));

      expect(await screen.findByText(i18n.t("restore:backups.restoreFailed"))).toBeInTheDocument();
      expect(screen.getByText("reg.exe failed (backend message)")).toBeInTheDocument();
    });

    it("shows the backend error when the command fails and enables the buttons again", async () => {
      mockTauri({ restore_import_backup: rejectWith("Invalid name (backend message)") });
      const { user } = renderPage(language);

      await user.click(restoreButtonOf(NEW_BACKUP.name));
      const dialog = await screen.findByRole("alertdialog");
      await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:backups.restore") }));

      expect(await screen.findByText(i18n.t("restore:backups.restoreFailed"))).toBeInTheDocument();
      expect(screen.getByText("Invalid name (backend message)")).toBeInTheDocument();
      await waitFor(() => expect(restoreButtonOf(NEW_BACKUP.name)).toBeEnabled());
    });

    it("opens the registry backups folder, and shows the backend error when it fails", async () => {
      const tauri = mockTauri({ restore_open_backups_folder: undefined });
      const { user } = renderPage(language);
      const button = registrySection().getByRole("button", { name: i18n.t("restore:backups.openFolder") });

      await user.click(button);
      await waitFor(() => expect(tauri.callsTo("restore_open_backups_folder")).toEqual([{ folder: "registry" }]));

      tauri.on("restore_open_backups_folder", rejectWith("Explorer failed (backend message)"));
      await user.click(button);
      expect(await screen.findByText(i18n.t("restore:backups.openFolderFailed"))).toBeInTheDocument();
      expect(screen.getByText("Explorer failed (backend message)")).toBeInTheDocument();
    });

    it("shows the empty state without the open folder button when there are no backups", () => {
      renderPage(language, { ...BOOT_DATA, backups: [] });

      expect(registrySection().getByText(i18n.t("restore:backups.empty.title"))).toBeInTheDocument();
      expect(
        registrySection().queryByRole("button", { name: i18n.t("restore:backups.openFolder") }),
      ).not.toBeInTheDocument();
    });

    it("shows the backup section immediately while the backups are still loading", () => {
      mockTauri({ restore_list_backups: pending });
      renderPage(language, { ...BOOT_DATA, backups: undefined });

      expect(registrySection().getByText(i18n.t("restore:backups.registry.description"))).toBeInTheDocument();
      expect(registrySection().queryByRole("status")).not.toBeInTheDocument();
      expect(registrySection().queryByText(i18n.t("restore:backups.empty.title"))).not.toBeInTheDocument();
    });

    it("shows the backend error and loads the backups again on retry", async () => {
      const tauri = mockTauri({ restore_list_backups: rejectWith("Folder unreadable (backend message)") });
      const { user } = renderPage(language, { ...BOOT_DATA, backups: undefined });

      expect(await registrySection().findByText("Folder unreadable (backend message)")).toBeInTheDocument();
      tauri.on("restore_list_backups", [NEW_BACKUP]);
      await user.click(registrySection().getByRole("button", { name: i18n.t("common:actions.retry") }));

      expect(await registrySection().findByText(NEW_BACKUP.name)).toBeInTheDocument();
    });
  });

  describe("deleting FreeBoost's backups", () => {
    it("asks first, deletes by name and reads the lists again", async () => {
      const report = { freedBytes: 0, recycledBytes: 512, deletedFiles: 1, skippedFiles: 0, errors: [] };
      const tauri = mockTauri({
        restore_delete_backups: report,
        restore_list_backups: [NEW_BACKUP],
        restore_list_game_backups: GAME_BACKUPS,
        cleanup_scan: [],
      });
      const { user } = renderPage(language);

      await user.click(registrySection().getByRole("button", { name: label(OLD_BACKUP.name) }));
      const dialog = screen.getByRole("alertdialog", { name: i18n.t("restore:backups.delete.oneTitle") });
      expect(dialog).toBeVisible();
      // Regression: the name broke inside its extension. Own line, wider dialog, breaks only when it must.
      expect(within(dialog).getByText(OLD_BACKUP.name)).toHaveClass("block", "break-words");
      expect(within(dialog).getByText(OLD_BACKUP.name)).not.toHaveClass("break-all");
      expect(dialog).toHaveClass("data-[size=default]:sm:max-w-lg");
      expect(tauri.callsTo("restore_delete_backups")).toEqual([]);
      await user.click(confirm());

      await waitFor(() =>
        expect(tauri.callsTo("restore_delete_backups")).toEqual([{ folder: "registry", names: [OLD_BACKUP.name] }]),
      );
      await waitFor(() => expect(registrySection().queryByText(OLD_BACKUP.name)).not.toBeInTheDocument());
    });

    it("deletes all with the count and size in the question, leaving what is in use", async () => {
      const report = { freedBytes: 0, recycledBytes: 900, deletedFiles: 1, skippedFiles: 0, errors: [] };
      const tauri = mockTauri({
        restore_delete_backups: report,
        restore_list_backups: [],
        restore_list_game_backups: GAME_BACKUPS,
        cleanup_scan: [],
      });
      const { user } = renderPage(language);
      const [video, fpsMax] = GAME_BACKUPS;

      expect(gameSection().queryByRole("button", { name: label(video.name) })).not.toBeInTheDocument();
      await user.click(gameSection().getByRole("button", allButton()));
      const dialog = screen.getByRole("alertdialog", {
        name: i18n.t("restore:backups.delete.allTitle", { count: 1 }),
      });
      expect(dialog).toHaveTextContent(formatBytes(fpsMax.sizeBytes));
      await user.click(confirm());

      await waitFor(() =>
        expect(tauri.callsTo("restore_delete_backups")).toEqual([{ folder: "cs2bench", names: [fpsMax.name] }]),
      );
    });

    // Regression: without the bin, "Restore" slid to the right edge, out of line with the other rows.
    it("keeps the bin's place on a registry backup that can't be deleted", () => {
      const foreign: BackupFile = { name: "other.reg", sizeBytes: 10, createdAt: 1, locked: "foreign" };
      renderPage(language, { ...BOOT_DATA, backups: [foreign] });
      const restore = restoreButtonOf(foreign.name);
      expect(restore.nextElementSibling).toHaveAttribute("aria-hidden", "true");
      expect(restore.nextElementSibling).toHaveClass("size-10");
    });

    it("offers no delete for copies the backend locked and says when it can't check", () => {
      const locked = GAME_BACKUPS.map((b) => ({ ...b, usedByRevert: false, locked: "unknown" as const }));
      renderPage(language, { ...BOOT_DATA, gameBackups: locked });

      expect(gameSection().getByText(i18n.t("restore:backups.game.unknown"))).toBeInTheDocument();
      expect(gameSection().queryByRole("button", allButton())).not.toBeInTheDocument();
      for (const b of locked) {
        expect(gameSection().queryByRole("button", { name: label(b.name) })).not.toBeInTheDocument();
      }
    });
  });

  describe("CS2 benchmark backups", () => {
    it("lists each copy with its kind and marks the one used by Revert video", () => {
      renderPage(language);

      const video = gameSection().getByText(GAME_BACKUPS[0].name).closest<HTMLElement>('[data-slot="item"]')!;
      expect(within(video).getByText(i18n.t("restore:backups.game.kind.cs2Video"))).toBeInTheDocument();
      expect(within(video).getByText(i18n.t("restore:backups.game.usedByRevert"))).toBeInTheDocument();

      const fpsMax = gameSection().getByText(GAME_BACKUPS[1].name).closest<HTMLElement>('[data-slot="item"]')!;
      expect(within(fpsMax).getByText(i18n.t("restore:backups.game.kind.cs2FpsMax"))).toBeInTheDocument();
      expect(within(fpsMax).queryByText(i18n.t("restore:backups.game.usedByRevert"))).not.toBeInTheDocument();
      // Game files are never restored from here: no Restore button.
      expect(gameSection().queryByRole("button", { name: i18n.t("restore:backups.restore") })).not.toBeInTheDocument();
    });

    it("opens the CS2 benchmark backups folder", async () => {
      const tauri = mockTauri({ restore_open_backups_folder: undefined });
      const { user } = renderPage(language);

      await user.click(gameSection().getByRole("button", { name: i18n.t("restore:backups.openFolder") }));
      await waitFor(() => expect(tauri.callsTo("restore_open_backups_folder")).toEqual([{ folder: "cs2bench" }]));
    });

    it("is hidden when the benchmark never made a copy, and while loading", async () => {
      mockTauri({ restore_list_game_backups: pending });
      const { unmount } = renderPage(language, { ...BOOT_DATA, gameBackups: [] });
      expect(screen.queryByRole("heading", { name: i18n.t("restore:backups.game.title") })).not.toBeInTheDocument();
      unmount();

      renderPage(language, { ...BOOT_DATA, gameBackups: undefined });
      await waitFor(() => expect(screen.getByRole("heading", { level: 1 })).toBeInTheDocument());
      expect(screen.queryByRole("heading", { name: i18n.t("restore:backups.game.title") })).not.toBeInTheDocument();
    });

    it("shows the backend error and loads the copies again on retry", async () => {
      const tauri = mockTauri({ restore_list_game_backups: rejectWith("CS2 folder unreadable (backend message)") });
      const { user } = renderPage(language, { ...BOOT_DATA, gameBackups: undefined });

      expect(await findInGameSection("CS2 folder unreadable (backend message)")).toBeInTheDocument();
      tauri.on("restore_list_game_backups", GAME_BACKUPS);
      await user.click(gameSection().getByRole("button", { name: i18n.t("common:actions.retry") }));

      expect(await gameSection().findByText(GAME_BACKUPS[0].name)).toBeInTheDocument();
    });
  });
});

const allButton = () => ({ name: i18n.t("restore:backups.delete.all") });
const confirm = () => screen.getByRole("button", { name: i18n.t("restore:backups.delete.action") });

/** The game section only appears after the query settles: wait for its heading, then for the text inside. */
async function findInGameSection(text: string) {
  await screen.findByRole("heading", { level: 2, name: i18n.t("restore:backups.game.title") });
  return gameSection().findByText(text);
}
