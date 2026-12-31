import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { RefreshRateBackups } from "@/components/restore/refresh-rate-backups";
import i18n from "@/lib/i18n";
import { deferred } from "@/test/promises";
import { hardwareCheck, hardwareReport } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { CheckRow } from "./check-row";
import { RefreshRateDialog } from "./refresh-rate";

const offer = { token: "display-offer", rate: 144, restore: false };
const backup = { token: "display-backup", rate: 60, restore: true };
const check = hardwareCheck({ id: "display-refresh-0", refreshActions: [offer] });
const report = hardwareReport({ checks: [check] });
const start = () => ({ id: 7, deadlineMs: Date.now() + 15_000 });

describe.each(TEST_LANGUAGES)("refresh rate preview (%s)", (language) => {
  it.each([false, true])("sends the chosen decision to Rust (keep=%s)", async (keep) => {
    const worker = deferred();
    const tauri = mockTauri({
      refresh_preview_start: start,
      refresh_preview_decide: () => worker.resolve(),
      refresh_preview_wait: () => worker.promise,
      hardware_scan: report,
    });
    const { user } = renderWithProviders(
      <>
        <CheckRow check={check} />
        <RefreshRateDialog />
      </>,
      { language },
    );
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) }));
    const dialog = await screen.findByRole("alertdialog", { name: i18n.t("hardware:refresh.confirm") });
    expect(tauri.callsTo("refresh_preview_start")).toEqual([{ token: offer.token }]);
    expect(tauri.callsTo("refresh_preview_wait")).toEqual([{ id: 7 }]);
    expect(tauri.callsTo("refresh_preview_decide")).toEqual([]);

    await user.click(
      within(dialog).getByRole("button", { name: i18n.t(keep ? "hardware:refresh.keep" : "hardware:refresh.undo") }),
    );
    await waitFor(() => expect(dialog).not.toBeInTheDocument());
    expect(tauri.callsTo("refresh_preview_decide")).toEqual([{ id: 7, keep }]);
  });

  it.each(["{Enter}", "{Escape}"])("starts on Undo, so %s on a blank screen restores the rate", async (key) => {
    const worker = deferred();
    const tauri = mockTauri({
      refresh_preview_start: start,
      refresh_preview_wait: () => worker.promise,
      refresh_preview_decide: () => worker.resolve(),
      hardware_scan: report,
    });
    const { user } = renderWithProviders(
      <>
        <CheckRow check={check} />
        <RefreshRateDialog />
      </>,
      { language },
    );
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveAccessibleDescription(i18n.t("hardware:refresh.countdown", { seconds: "15" }));
    expect(within(dialog).getByRole("button", { name: i18n.t("hardware:refresh.undo") })).toHaveFocus();
    await user.keyboard(key);
    await waitFor(() => expect(dialog).not.toBeInTheDocument());
    expect(tauri.callsTo("refresh_preview_decide")).toEqual([{ id: 7, keep: false }]);
  });

  it("closes when the native timeout completes without sending a decision", async () => {
    const worker = deferred();
    const tauri = mockTauri({
      refresh_preview_start: start,
      refresh_preview_wait: () => worker.promise,
    });
    const { user } = renderWithProviders(
      <>
        <CheckRow check={check} />
        <RefreshRateDialog />
      </>,
      { language },
    );
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) }));
    const dialog = await screen.findByRole("alertdialog");
    await act(async () => worker.resolve());
    expect(dialog).not.toBeInTheDocument();
    expect(tauri.callsTo("refresh_preview_decide")).toEqual([]);
  });

  it("shows the native refusal and leaves the preview button usable", async () => {
    const message = "CS2 is open";
    mockTauri({ refresh_preview_start: rejectWith(message) });
    const { user } = renderWithProviders(<CheckRow check={check} />, { language });
    const button = screen.getByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) });
    await user.click(button);
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    await waitFor(() => expect(button).toBeEnabled());
  });

  it("offers the previous rate in Restore", async () => {
    const worker = deferred();
    const tauri = mockTauri({
      refresh_preview_start: start,
      refresh_preview_wait: () => worker.promise,
      refresh_preview_decide: () => worker.resolve(),
      hardware_scan: hardwareReport({ checks: [] }),
    });
    const { user } = renderWithProviders(
      <>
        <RefreshRateBackups />
        <RefreshRateDialog />
      </>,
      {
        language,
        queryData: { hardware: hardwareReport({ checks: [{ ...check, refreshActions: [offer, backup] }] }) },
      },
    );
    expect(
      screen.queryByRole("button", { name: i18n.t("hardware:refresh.use", { rate: "144" }) }),
    ).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: i18n.t("hardware:refresh.restore", { rate: "60" }) }));
    expect(tauri.callsTo("refresh_preview_start")).toEqual([{ token: backup.token }]);
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("hardware:refresh.keep") }));
    await waitFor(() =>
      expect(screen.queryByRole("heading", { name: i18n.t("hardware:refresh.backups") })).not.toBeInTheDocument(),
    );
  });
});
