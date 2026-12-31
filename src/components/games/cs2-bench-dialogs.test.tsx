import { act, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { useCs2BenchNotices } from "@/stores/cs2-bench-notice";
import { cs2benchStatus, cs2BenchResult } from "@/test/fixtures";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { Cs2BenchDialogs } from "./cs2-bench-dialogs";

it("allows closing the window with a completion notice open and no benchmark running", async () => {
  const tauri = mockTauri({
    cs2bench_status: cs2benchStatus(),
    cs2bench_running: false,
    "plugin:window|destroy": undefined,
  });
  renderWithProviders(<Cs2BenchDialogs />);
  act(() => useCs2BenchNotices.getState().show({ kind: "current", result: cs2BenchResult() }));
  expect(await screen.findByRole("alertdialog", { name: i18n.t("cs2bench:completion.title") })).toBeVisible();
  await tauri.emit("tauri://close-requested");
  await waitFor(() => expect(tauri.callsTo("plugin:window|destroy")).toHaveLength(1));
});
