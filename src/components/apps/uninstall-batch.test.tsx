import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { formatBytes } from "@/lib/format";
import i18n from "@/lib/i18n";
import AppsPage from "@/pages/AppsPage";
import { useUninstallBatch } from "@/stores/uninstall-batch";
import { actionResult, installedProgram, programsReport, uninstallFinished } from "@/test/fixtures";
import { pending } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { UninstallBatchBar } from "./uninstall-batch-bar";

const MIB = 1024 ** 2;
const alpha = installedProgram({ id: "id:a", name: "Alpha", sizeBytes: 10 * MIB });
const beta = installedProgram({ id: "id:b", name: "Beta", sizeBytes: 20 * MIB, completeBlocked: "windows" });
const runtime = installedProgram({
  id: "id:r",
  name: "Some Runtime",
  kind: "runtime",
  sizeBytes: null,
  completeBlocked: "runtime",
});
const locked = installedProgram({ id: "id:l", name: "Locked", canUninstall: false });
const steam = installedProgram({ id: "id:s", name: "Steam", protected: true });
const programs = [alpha, beta, runtime, locked, steam];

const box = (name: string) => screen.getByRole("checkbox", { name: i18n.t("apps:programs.batch.select", { name }) });
const button = (
  key: "apps:programs.batch.clear" | "apps:programs.batch.stop" | "apps:programs.batch.resume" | "common:actions.close",
) => screen.queryByRole("button", { name: i18n.t(key) });
const footerUninstall = () =>
  within(button("apps:programs.batch.clear")!.parentElement!).getByRole("button", {
    name: i18n.t("apps:programs.uninstall"),
  });
const status = () => screen.getByRole("status");
/** The footer line: how many are marked and their total size. */
const footerText = (_: string, el: Element | null) =>
  el?.tagName === "P" && el.textContent!.endsWith(formatBytes(30 * MIB));
const finish = (id: string, removed: boolean) =>
  act(() => useUninstallBatch.getState().finished(uninstallFinished({ id, removed })));

describe.each(TEST_LANGUAGES)("batch uninstall (%s)", (language) => {
  const render = () => {
    const tauri = mockTauri({
      programs_uninstall: actionResult(),
      programs_list: pending,
      startup_list: [],
    });
    const rendered = renderWithProviders(
      <>
        <AppsPage />
        <UninstallBatchBar />
      </>,
      { language, pageScroll: true, queryData: { programs: programsReport({ programs }), startup: [], apps: [] } },
    );
    return { tauri, ...rendered };
  };

  it("marks programs, keeping the choice across search, sorting and tabs", async () => {
    const { user } = render();
    expect(box("Locked")).toBeDisabled();
    expect(box("Steam")).toBeDisabled();
    expect(button("apps:programs.batch.clear")).not.toBeInTheDocument();

    await user.click(box("Alpha"));
    await user.click(box("Beta"));
    expect(screen.getByText(footerText)).toHaveTextContent(/^2 /);

    await user.type(screen.getByRole("searchbox", { name: i18n.t("apps:programs.searchLabel") }), "Alpha");
    await waitFor(() => expect(screen.queryByText("Beta")).not.toBeInTheDocument());
    await user.click(screen.getByRole("radio", { name: i18n.t("apps:programs.sort.name") }));
    await user.click(screen.getByRole("tab", { name: new RegExp(i18n.t("apps:tabs.startup")) }));
    expect(button("apps:programs.batch.clear")).not.toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: new RegExp(i18n.t("apps:tabs.programs")) }));
    expect(screen.getByText(footerText)).toHaveTextContent(/^2 /);

    await user.click(button("apps:programs.batch.clear")!);
    expect(box("Alpha")).not.toBeChecked();
    expect(button("apps:programs.batch.clear")).not.toBeInTheDocument();
  });

  it("uses the usual dialog when only one is marked", async () => {
    const { tauri, user } = render();
    await user.click(box("Alpha"));
    await user.click(footerUninstall());

    const dialog = await screen.findByRole("alertdialog", {
      name: i18n.t("apps:programs.confirm.title", { name: "Alpha" }),
    });
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.confirm.open") }));

    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: alpha.id, complete: false }]));
    expect(useUninstallBatch.getState().run).toBeNull();
    expect(box("Alpha")).not.toBeChecked();
  });

  it("confirms the batch, sends blocked programs through Normal and shows progress and summary", async () => {
    const { tauri, user } = render();
    await user.click(box("Alpha"));
    await user.click(box("Beta"));
    await user.click(box("Some Runtime"));
    await user.click(footerUninstall());

    const dialog = await screen.findByRole("alertdialog", {
      name: i18n.t("apps:programs.batch.confirm.title", { count: 3 }),
    });
    const names = within(dialog).getByRole("list", { name: i18n.t("apps:programs.batch.confirm.listLabel") });
    expect(
      within(names)
        .getAllByRole("listitem")
        .map((li) => li.textContent),
    ).toEqual(["Alpha", "Beta", "Some Runtime"]);
    expect(within(dialog).getByText(i18n.t("apps:programs.confirm.runtimeWarning"))).toBeInTheDocument();
    expect(within(dialog).queryByText(i18n.t("apps:programs.confirm.driverWarning"))).not.toBeInTheDocument();
    expect(within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.normal") })).toBeChecked();
    await user.click(within(dialog).getByRole("radio", { name: i18n.t("apps:programs.confirm.complete") }));
    expect(
      within(dialog).getByText(i18n.t("apps:programs.batch.confirm.normalFallback", { names: "Beta, Some Runtime" })),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.uninstall") }));

    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: alpha.id, complete: true }]));
    expect(status()).toHaveTextContent(
      i18n.t("apps:programs.batch.progress", { position: "1", total: "3", name: "Alpha" }),
    );
    // Nothing else can start in the middle.
    expect(box("Alpha")).toBeDisabled();
    for (const row of screen.getAllByRole("button", { name: i18n.t("apps:programs.uninstall") })) {
      expect(row).toBeDisabled();
    }

    finish(alpha.id, true);
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(2));
    expect(tauri.callsTo("programs_uninstall")[1]).toEqual({ id: beta.id, complete: false });
    finish(beta.id, false);
    expect(status()).toHaveTextContent(
      i18n.t("apps:programs.batch.paused", { position: "2", total: "3", name: "Beta" }),
    );
    expect(button("apps:programs.batch.stop")).toBeInTheDocument();
    await user.click(button("apps:programs.batch.resume")!);
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toHaveLength(3));

    await user.click(button("apps:programs.batch.stop")!);
    expect(status()).toHaveTextContent(i18n.t("apps:programs.batch.done", { count: 3, removed: "1", total: "3" }));
    const reason = (name: string, kind: "stillOpen" | "kept") =>
      within(status()).getByText(`${name}: ${i18n.t(`apps:programs.batch.reason.${kind}`)}`);
    expect(reason("Some Runtime", "stillOpen")).toBeInTheDocument();
    // The other rows work again; only the one with its uninstaller open stays locked.
    const rowButton = (name: string) =>
      within(box(name).closest<HTMLElement>("[role=listitem]")!).getByRole("button", {
        name: i18n.t("apps:programs.uninstall"),
      });
    expect(rowButton("Alpha")).toBeEnabled();
    expect(rowButton("Some Runtime")).toBeDisabled();
    await user.click(box("Some Runtime"));
    expect(footerUninstall()).toBeDisabled();
    await user.click(box("Alpha"));
    expect(footerUninstall()).toBeDisabled();
    expect(screen.getByText(i18n.t("apps:programs.batch.busy"))).toBeInTheDocument();

    finish(runtime.id, false);
    expect(reason("Some Runtime", "kept")).toBeInTheDocument();
    expect(footerUninstall()).toBeEnabled();
    expect(rowButton("Some Runtime")).toBeEnabled();
    expect(within(status()).getByText(`Beta: ${i18n.t("apps:programs.batch.reason.kept")}`)).toBeInTheDocument();
    await user.click(button("common:actions.close")!);
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });
});
