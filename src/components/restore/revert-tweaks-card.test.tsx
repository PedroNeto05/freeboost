import { screen, waitFor, within } from "@testing-library/react";
import { expect, it } from "vitest";
import i18n from "@/lib/i18n";
import type { RevertAllReport } from "@/lib/types";
import { deferred } from "@/test/promises";
import { revertAllReport } from "@/test/fixtures";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { RevertAllRow } from "./revert-tweaks-card";

it("keeps Revert all locked when switching screens during a request", async () => {
  const finish = deferred<RevertAllReport>();
  const tauri = mockTauri({ revert_all_tweaks: () => finish.promise });
  const { user, rerender } = renderWithProviders(<RevertAllRow key="restore" />);
  const name = i18n.t("restore:revert.button");
  await user.click(screen.getByRole("button", { name }));
  await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name }));

  rerender(<RevertAllRow key="settings" />);
  const busy = await screen.findByRole("button", { name: /Reverting…/ });
  expect(busy).toBeDisabled();
  await user.click(busy);
  expect(tauri.callsTo("revert_all_tweaks")).toHaveLength(1);

  finish.resolve(revertAllReport());
  await waitFor(() => expect(screen.getByRole("button", { name })).toBeEnabled());
});
