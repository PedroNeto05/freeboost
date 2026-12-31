import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { ProtectionOffDialog } from "./protection-off-dialog";

function renderDialog(language: (typeof TEST_LANGUAGES)[number]) {
  const onContinue = vi.fn<() => void>();
  const onOpenChange = vi.fn<(open: boolean) => void>();
  const view = renderWithProviders(
    <ProtectionOffDialog
      open
      onOpenChange={onOpenChange}
      message="System Protection is off on C: (backend message)"
      continueLabel={i18n.t("profiles:preview.applyWithoutPoint", { lng: language })}
      onContinue={onContinue}
    />,
    { language },
  );
  const dialog = screen.getByRole("alertdialog", { name: i18n.t("restore:protection.offTitle") });
  return { ...view, dialog, onContinue, onOpenChange };
}

describe.each(TEST_LANGUAGES)("ProtectionOffDialog (%s)", (language) => {
  it("explains why there is no restore point, with the backend message and the hint", () => {
    const { dialog } = renderDialog(language);

    expect(within(dialog).getByText("System Protection is off on C: (backend message)")).toBeInTheDocument();
    expect(within(dialog).getByText(i18n.t("restore:protection.offHint"))).toBeInTheDocument();
  });

  it("goes on without a restore point only when the user asks", async () => {
    const { user, dialog, onContinue, onOpenChange } = renderDialog(language);

    await user.click(within(dialog).getByRole("button", { name: i18n.t("profiles:preview.applyWithoutPoint") }));
    expect(onContinue).toHaveBeenCalledTimes(1);
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("cancels without going on", async () => {
    const { user, dialog, onContinue, onOpenChange } = renderDialog(language);

    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onContinue).not.toHaveBeenCalled();
  });

  it("opens the Windows System Protection settings and stays open", async () => {
    const tauri = mockTauri({ restore_open_protection_settings: undefined });
    const { user, dialog, onContinue, onOpenChange } = renderDialog(language);

    await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:protection.open") }));
    await waitFor(() => expect(tauri.callsTo("restore_open_protection_settings")).toHaveLength(1));
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(onContinue).not.toHaveBeenCalled();
  });

  it("shows the backend error when the settings can't be opened", async () => {
    mockTauri({ restore_open_protection_settings: rejectWith("Explorer failed (backend message)") });
    const { user, dialog } = renderDialog(language);

    await user.click(within(dialog).getByRole("button", { name: i18n.t("restore:protection.open") }));
    expect(await screen.findByText(i18n.t("restore:protection.openFailed"))).toBeInTheDocument();
    expect(screen.getByText("Explorer failed (backend message)")).toBeInTheDocument();
  });
});
