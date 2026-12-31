// The real `programs://uninstall-finished` event. The listener is registered once per module, so this flow lives
// in its own file and in a single test (see programs-tab.uninstall-event.test.tsx).
import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import i18n from "@/lib/i18n";
import { UNINSTALL_FINISHED_EVENT } from "@/lib/types";
import { useNavigation } from "@/stores/navigation";
import {
  actionResult,
  installedProgram,
  leftover,
  leftoverReview,
  programsReport,
  uninstallFinished,
} from "@/test/fixtures";
import { pending } from "@/test/promises";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { LeftoversDialog } from "./leftovers-dialog";
import { ProgramsTab } from "./programs-tab";
import { UninstallBatchBar } from "./uninstall-batch-bar";
import { useSelectedPrograms, UninstallBatchFooter } from "./uninstall-batch-footer";

const alpha = installedProgram({ id: "id:a", name: "Alpha" });
const beta = installedProgram({ id: "id:b", name: "Beta" });

function Tab() {
  const selected = useSelectedPrograms();
  return (
    <>
      <ProgramsTab />
      {selected.length > 0 ? <UninstallBatchFooter programs={selected} /> : null}
    </>
  );
}

/** Like App: the screen goes away, the bar and the dialog do not. */
function Screens() {
  const page = useNavigation((s) => s.page);
  return (
    <>
      {page === "apps" ? <Tab /> : null}
      <UninstallBatchBar />
      <LeftoversDialog />
    </>
  );
}

describe("batch uninstall flow", () => {
  it("runs on any screen and reviews the leftovers only after the batch", async () => {
    act(() => useNavigation.setState({ page: "apps" }));
    const tauri = mockTauri({
      programs_uninstall: actionResult(),
      programs_list: pending,
      leftovers_scan: leftoverReview({ program: "Alpha", items: [leftover()] }),
    });
    const { user } = renderWithProviders(<Screens />, {
      pageScroll: true,
      queryData: { programs: programsReport({ programs: [alpha, beta] }) },
    });
    for (const name of ["Alpha", "Beta"]) {
      await user.click(screen.getByRole("checkbox", { name: i18n.t("apps:programs.batch.select", { name }) }));
    }
    const footer = screen.getByRole("button", { name: i18n.t("apps:programs.batch.clear") }).parentElement!;
    await user.click(within(footer).getByRole("button", { name: i18n.t("apps:programs.uninstall") }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.complete") }));
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.uninstall") }));
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: alpha.id, complete: true }]));

    act(() => useNavigation.setState({ page: "dashboard" }));
    const finish = (id: string, name: string) =>
      tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id, name, removed: true, complete: true }));
    await finish(alpha.id, "Alpha");
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(2));
    expect(screen.getByRole("status")).toHaveTextContent(
      i18n.t("apps:programs.batch.progress", { position: "2", total: "2", name: "Beta" }),
    );
    expect(tauri.callsTo("leftovers_scan")).toEqual([]);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    await finish(beta.id, "Beta");
    expect(
      await screen.findByRole("dialog", { name: i18n.t("apps:leftovers.title", { name: "Alpha" }) }),
    ).toBeInTheDocument();
    expect(tauri.callsTo("leftovers_scan")).toEqual([{ program: alpha.id }]);
  });
});
