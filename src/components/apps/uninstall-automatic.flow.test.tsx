import { act, screen, waitFor, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { formatBytes, formatNumber } from "@/lib/format";
import i18n from "@/lib/i18n";
import { UNINSTALL_FINISHED_EVENT, UNINSTALL_MANUAL_EVENT } from "@/lib/types";
import { useUninstallBatch } from "@/stores/uninstall-batch";
import { actionResult, leftover, leftoverReview, uninstallFinished } from "@/test/fixtures";
import { pending } from "@/test/promises";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { LeftoversDialog } from "./leftovers-dialog";
import { UninstallBatchBar } from "./uninstall-batch-bar";

it("stops the automatic queue, updates the summary when the active program finishes and opens its review", async () => {
  const path = "HKCU\\Software\\Classes\\ExampleTool";
  const tauri = mockTauri({
    programs_uninstall: actionResult(),
    programs_stop_assistant: undefined,
    programs_list: pending,
    leftovers_scan: leftoverReview({
      program: "Example Tool",
      items: [leftover({ path, kind: "registry", selected: false, needsAdmin: true })],
    }),
  });
  const { user } = renderWithProviders(
    <>
      <UninstallBatchBar />
      <LeftoversDialog />
    </>,
  );
  const options = { removeLeftovers: true, removeData: false };
  act(() =>
    useUninstallBatch.getState().start([
      { id: "first", name: "Example Tool", complete: false, automatic: options },
      { id: "second", name: "Other Tool", complete: false, automatic: options },
    ]),
  );
  await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(1));
  expect(screen.getByRole("status")).toHaveTextContent(
    i18n.t("apps:programs.automatic.progress", {
      position: formatNumber(1),
      total: formatNumber(2),
      name: "Example Tool",
    }),
  );
  await tauri.emit(UNINSTALL_MANUAL_EVENT, { id: "second", required: true });
  expect(screen.getByRole("status")).not.toHaveTextContent(
    i18n.t("apps:programs.automatic.continueInUninstaller", { name: "Example Tool" }),
  );
  const notice = i18n.t("apps:programs.automatic.continueInUninstaller", { name: "Example Tool" });
  await tauri.emit(UNINSTALL_MANUAL_EVENT, { id: "first", required: true });
  expect(screen.getByRole("status")).toHaveTextContent(notice);
  await tauri.emit(UNINSTALL_MANUAL_EVENT, { id: "second", required: false });
  expect(screen.getByRole("status")).toHaveTextContent(notice);
  await tauri.emit(UNINSTALL_MANUAL_EVENT, { id: "first", required: false });
  expect(screen.getByRole("status")).not.toHaveTextContent(notice);
  await tauri.emit(UNINSTALL_MANUAL_EVENT, { id: "first", required: true });
  expect(screen.getByRole("status")).toHaveTextContent(notice);
  expect(tauri.callsTo("programs_uninstall")).toHaveLength(1);
  await user.click(screen.getByRole("button", { name: i18n.t("apps:programs.batch.stop") }));
  expect(tauri.callsTo("programs_stop_assistant")).toEqual([{ id: "first" }]);
  expect(screen.getByText(i18n.t("apps:programs.batch.reason.stillOpen"), { exact: false })).toBeInTheDocument();
  expect(screen.getByText(i18n.t("apps:programs.batch.reason.notStarted"), { exact: false })).toBeInTheDocument();
  expect(tauri.callsTo("leftovers_scan")).toEqual([]);
  await tauri.emit(
    UNINSTALL_FINISHED_EVENT,
    uninstallFinished({
      id: "first",
      name: "Example Tool",
      removed: true,
      automatic: {
        restartRequired: true,
        cleanup: {
          status: "finished",
          reviewAvailable: true,
          result: { removed: ["C:\\Example"], recycledBytes: 1024, kept: [{ path, reason: "needsAdmin" }] },
        },
      },
    }),
  );
  expect(screen.getByRole("status")).toHaveTextContent(
    i18n.t("apps:leftovers.done.recycled", { size: formatBytes(1024) }),
  );
  const results = screen.getByRole("list", { name: i18n.t("apps:programs.automatic.results") });
  expect(within(results).getByText(i18n.t("apps:programs.automatic.restart"), { exact: false })).toBeInTheDocument();
  expect(within(results).getByText(i18n.t("apps:leftovers.reason.needsAdmin"), { exact: false })).toHaveTextContent(
    path,
  );
  const review = within(results).getByRole("button", {
    name: i18n.t("apps:programs.automatic.review", { name: "Example Tool" }),
  });
  await user.click(review);
  const dialog = await screen.findByRole("dialog", { name: i18n.t("apps:leftovers.title", { name: "Example Tool" }) });
  expect(within(dialog).getByRole("checkbox", { name: i18n.t("apps:leftovers.select", { path }) })).toBeDisabled();
  expect(tauri.callsTo("programs_uninstall")).toHaveLength(1);
  expect(tauri.callsTo("leftovers_scan")).toEqual([{ program: "first" }]);
});

it("continues past an MSI pending restart and counts only the removed program", async () => {
  const tauri = mockTauri({ programs_uninstall: actionResult(), programs_list: pending });
  renderWithProviders(<UninstallBatchBar />);
  const automatic = { removeLeftovers: true, removeData: false };
  act(() =>
    useUninstallBatch.getState().start([
      { id: "first", name: "Pending MSI", complete: false, automatic },
      { id: "second", name: "Removed MSI", complete: false, automatic },
    ]),
  );
  await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(1));
  const result = { restartRequired: true, cleanup: null };
  act(() =>
    useUninstallBatch
      .getState()
      .finished(uninstallFinished({ id: "first", name: "Pending MSI", removed: false, automatic: result })),
  );
  await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(2));
  act(() =>
    useUninstallBatch
      .getState()
      .finished(uninstallFinished({ id: "second", name: "Removed MSI", removed: true, automatic: result })),
  );

  expect(screen.getByRole("status")).toHaveTextContent(
    i18n.t("apps:programs.batch.done", { count: 2, removed: formatNumber(1), total: formatNumber(2) }),
  );
  const results = screen.getByRole("list", { name: i18n.t("apps:programs.automatic.results") });
  const [waiting, removed] = within(results).getAllByRole("listitem");
  expect(waiting).toHaveTextContent("Pending MSI · Finishes when you restart your PC");
  expect(waiting).not.toHaveTextContent(i18n.t("apps:programs.batch.reason.kept"));
  expect(removed).toHaveTextContent(i18n.t("apps:programs.automatic.restart"));
  expect(tauri.callsTo("leftovers_scan")).toEqual([]);
});

it.each([false, true])("preserves or updates the summary after review (remove: %s)", async (remove) => {
  const paths = ["C:\\one", "C:\\two", "C:\\three", "C:\\four"];
  mockTauri({
    leftovers_scan: leftoverReview({
      items: paths.map((path, id) => leftover({ id: String(id), path, selected: id !== 3 })),
    }),
    leftovers_remove: { removed: paths.slice(0, 2), recycledBytes: 2048, kept: [{ path: paths[2], reason: "inUse" }] },
    leftovers_discard: undefined,
  });
  const item = {
    id: "first",
    name: "Example",
    complete: false,
    automatic: { removeLeftovers: true, removeData: false },
  };
  const outcome = {
    kind: "removed" as const,
    automatic: {
      restartRequired: false,
      cleanup: {
        status: "finished" as const,
        reviewAvailable: true,
        result: {
          removed: [],
          recycledBytes: 1024,
          kept: paths.map((path) => ({ path, reason: "needsAdmin" as const })),
        },
      },
    },
  };
  act(() => useUninstallBatch.setState({ summary: { items: [item], outcomes: new Map([[item.id, outcome]]) } }));
  const { user } = renderWithProviders(
    <>
      <UninstallBatchBar />
      <LeftoversDialog />
    </>,
  );
  const reviewName = i18n.t("apps:programs.automatic.review", { name: item.name });
  await user.click(screen.getByRole("button", { name: reviewName }));
  await screen.findByRole("dialog");
  expect(screen.queryByRole("button", { name: reviewName })).not.toBeInTheDocument();
  if (remove) {
    await user.click(screen.getByRole("button", { name: i18n.t("apps:leftovers.remove", { count: 3, items: "3" }) }));
    await screen.findByRole("region", { name: i18n.t("apps:leftovers.done.removedTitle") });
    await user.click(
      within(screen.getByRole("dialog")).getAllByRole("button", { name: i18n.t("common:actions.close") })[0],
    );
  } else {
    await user.click(screen.getByRole("button", { name: i18n.t("apps:leftovers.keepAll") }));
  }
  const kept = screen.getByRole("list", { name: i18n.t("apps:programs.automatic.kept") });
  expect(
    within(kept)
      .getAllByRole("listitem")
      .map((entry) => entry.textContent),
  ).toEqual(
    (remove ? paths.slice(2) : paths).map(
      (path, index) =>
        `${path} · ${i18n.t(remove && index === 0 ? "apps:leftovers.reason.inUse" : "apps:leftovers.reason.needsAdmin")}`,
    ),
  );
  expect(screen.getByRole("status")).toHaveTextContent(
    i18n.t("apps:leftovers.done.recycled", { size: formatBytes(remove ? 3072 : 1024) }),
  );
});

it("omits the recycle message and kept title for an empty result", () => {
  const item = {
    id: "first",
    name: "Example",
    complete: false,
    automatic: { removeLeftovers: true, removeData: false },
  };
  act(() =>
    useUninstallBatch.setState({
      summary: {
        items: [item],
        outcomes: new Map([
          [
            item.id,
            {
              kind: "removed",
              automatic: {
                restartRequired: false,
                cleanup: {
                  status: "finished",
                  reviewAvailable: false,
                  result: { removed: ["registry"], kept: [], recycledBytes: 0 },
                },
              },
            },
          ],
        ]),
      },
    }),
  );
  renderWithProviders(<UninstallBatchBar />);
  expect(screen.getByRole("status")).not.toHaveTextContent(
    i18n.t("apps:leftovers.done.recycled", { size: formatBytes(0) }),
  );
  expect(screen.queryByText(i18n.t("apps:programs.automatic.kept"))).not.toBeInTheDocument();
});

it("hides the kept title after reviewing and removing the last leftover", async () => {
  const path = "C:\\last";
  mockTauri({
    leftovers_scan: leftoverReview({ items: [leftover({ path })] }),
    leftovers_remove: { removed: [path], kept: [], recycledBytes: 512 },
    leftovers_discard: undefined,
  });
  const item = {
    id: "first",
    name: "Example",
    complete: false,
    automatic: { removeLeftovers: true, removeData: false },
  };
  const outcome = {
    kind: "removed" as const,
    automatic: {
      restartRequired: false,
      cleanup: {
        status: "finished" as const,
        reviewAvailable: true,
        result: { removed: [], kept: [{ path, reason: "inUse" as const }], recycledBytes: 0 },
      },
    },
  };
  act(() => useUninstallBatch.setState({ summary: { items: [item], outcomes: new Map([[item.id, outcome]]) } }));
  const { user } = renderWithProviders(
    <>
      <UninstallBatchBar />
      <LeftoversDialog />
    </>,
  );
  await user.click(screen.getByRole("button", { name: i18n.t("apps:programs.automatic.review", { name: item.name }) }));
  await screen.findByRole("dialog");
  await user.click(screen.getByRole("button", { name: i18n.t("apps:leftovers.remove", { count: 1, items: "1" }) }));
  await screen.findByRole("region", { name: i18n.t("apps:leftovers.done.removedTitle") });
  await user.click(
    within(screen.getByRole("dialog")).getAllByRole("button", { name: i18n.t("common:actions.close") })[0],
  );
  expect(screen.queryByText(i18n.t("apps:programs.automatic.kept"))).not.toBeInTheDocument();
});

it.each([true, false])("stops at the wait limit with the uninstaller still open (removed: %s)", async (removed) => {
  const tauri = mockTauri({ programs_uninstall: actionResult(), programs_list: pending });
  renderWithProviders(<UninstallBatchBar />);
  const automatic = { removeLeftovers: true, removeData: false };
  act(() =>
    useUninstallBatch.getState().start([
      { id: "first", name: "Example Tool", complete: false, automatic },
      { id: "second", name: "Other Tool", complete: false, automatic },
    ]),
  );
  await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(1));

  act(() =>
    useUninstallBatch.getState().finished(
      uninstallFinished({
        id: "first",
        name: "Example Tool",
        removed,
        closeStatus: "stillOpen",
        automatic: { restartRequired: false, cleanup: { status: "unverified" } },
      }),
    ),
  );

  expect(useUninstallBatch.getState().run).toBeNull();
  expect(tauri.callsTo("programs_uninstall")).toHaveLength(1);
  expect(screen.getByRole("status")).toHaveTextContent(
    i18n.t("apps:programs.batch.done", { count: 2, removed: formatNumber(Number(removed)), total: formatNumber(2) }),
  );
  expect(screen.getByText(i18n.t("apps:programs.batch.reason.stillOpen"), { exact: false })).toHaveTextContent(
    i18n.t("apps:programs.automatic.cleanup.unverified"),
  );
  expect(screen.getByText(i18n.t("apps:programs.batch.reason.notStarted"), { exact: false })).toBeInTheDocument();
});
