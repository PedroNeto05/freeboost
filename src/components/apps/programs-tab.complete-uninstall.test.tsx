// Same reason as programs-tab.uninstall-event.test.tsx: the listener is registered once per module, so this event
// flow lives in its own file and in a single test.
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
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { LeftoversDialog } from "./leftovers-dialog";
import { ProgramsTab } from "./programs-tab";

const program = installedProgram({ id: "id:old", name: "Old Tool" });

/** Like App: the screen goes away, the dialog does not. */
function Screens() {
  const page = useNavigation((s) => s.page);
  return (
    <>
      {page === "apps" ? <ProgramsTab /> : null}
      <LeftoversDialog />
    </>
  );
}

describe("complete uninstall flow", () => {
  it("looks for leftovers only after the program is really gone, on any screen", async () => {
    act(() => useNavigation.setState({ page: "apps" }));
    const tauri = mockTauri({
      programs_uninstall: actionResult(),
      programs_list: programsReport({ programs: [] }),
      leftovers_scan: leftoverReview({ program: "Old Tool", items: [leftover()] }),
    });
    const { user } = renderWithProviders(<Screens />, {
      pageScroll: true,
      queryData: { programs: programsReport({ programs: [program] }) },
    });
    await user.click(screen.getByRole("button", { name: i18n.t("apps:programs.uninstall") }));
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.complete") }));
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.confirm.open") }));
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: program.id, complete: true }]));

    // Leaves the screen while the uninstaller runs.
    act(() => useNavigation.setState({ page: "dashboard" }));
    const finish = (removed: boolean, complete: boolean) =>
      tauri.emit(UNINSTALL_FINISHED_EVENT, uninstallFinished({ id: program.id, name: "Old Tool", removed, complete }));

    // Cancelled or failed, and a normal uninstall: nothing is searched.
    await finish(false, false);
    await finish(false, true);
    await finish(true, false);
    expect(tauri.callsTo("leftovers_scan")).toEqual([]);

    await finish(true, true);
    expect(
      await screen.findByRole("dialog", { name: i18n.t("apps:leftovers.title", { name: "Old Tool" }) }),
    ).toBeInTheDocument();
    expect(tauri.callsTo("leftovers_scan")).toEqual([{ program: program.id }]);
  });
});
