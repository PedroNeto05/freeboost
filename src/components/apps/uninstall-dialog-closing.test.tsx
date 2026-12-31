import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/lib/i18n";
import { useUninstallBatch } from "@/stores/uninstall-batch";
import { actionResult, installedProgram, programsReport } from "@/test/fixtures";
import { pending } from "@/test/promises";
import { renderWithProviders } from "@/test/render";
import { mockTauri } from "@/test/tauri";
import { ProgramsTab } from "./programs-tab";

const alpha = installedProgram({ id: "id:a", name: "Alpha" });
const beta = installedProgram({ id: "id:b", name: "Beta", completeBlocked: "windows" });

const radio = (dialog: HTMLElement, mode: "normal" | "complete" | "automatic") =>
  within(dialog).getByRole("radio", { name: i18n.t(`apps:programs.confirm.${mode}`) });

const options = (dialog: HTMLElement) => ({
  leftovers: within(dialog).getByRole("checkbox", { name: i18n.t("apps:programs.automatic.removeLeftovers.label") }),
  data: within(dialog).getByRole("checkbox", { name: i18n.t("apps:programs.automatic.removeData.label") }),
});

// jsdom runs no animations, so Radix would unmount at once. Reporting one keeps the closing dialog on screen.
beforeEach(() => {
  const real = window.getComputedStyle.bind(window);
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const style = real(element, pseudo);
    Object.defineProperty(style, "animationName", {
      configurable: true,
      get: () => (element.getAttribute("data-state") === "closed" ? "exit" : "enter"),
    });
    return style;
  });
});
afterEach(() => {
  vi.restoreAllMocks();
});

function render() {
  const tauri = mockTauri({ programs_uninstall: actionResult(), programs_list: pending, is_admin: false });
  const rendered = renderWithProviders(<ProgramsTab />, {
    pageScroll: true,
    queryData: { programs: programsReport({ programs: [alpha, beta] }) },
  });
  return { tauri, ...rendered };
}

/** The row's button of the first program; a closing dialog still hides the page from assistive tech. */
const rowUninstall = () => screen.getAllByRole("button", { name: i18n.t("apps:programs.uninstall"), hidden: true })[0];

function markBoth() {
  for (const { name } of [alpha, beta]) {
    fireEvent.click(
      screen.getByRole("checkbox", { name: i18n.t("apps:programs.batch.select", { name }), hidden: true }),
    );
  }
  act(() => useUninstallBatch.setState({ confirming: true }));
}

describe.each(["cancel", "confirm"] as const)("uninstall dialogs while closing (%s)", (action) => {
  it("keeps the single program dialog unchanged and reopens in Normal", async () => {
    const { tauri, user } = render();
    await user.click(rowUninstall());
    const dialog = await screen.findByRole("alertdialog");
    await user.click(radio(dialog, "complete"));
    const label = action === "cancel" ? "common:actions.cancel" : "apps:programs.confirm.open";
    await user.click(within(dialog).getByRole("button", { name: i18n.t(label) }));

    expect(dialog).toHaveAttribute("data-state", "closed");
    expect(dialog).toHaveTextContent(i18n.t("apps:programs.confirm.title", { name: "Alpha" }));
    expect(radio(dialog, "complete")).toBeChecked();
    const sent = action === "confirm" ? [{ id: alpha.id, complete: true }] : [];
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual(sent));
    act(() => useUninstallBatch.getState().closeSingle(alpha.id));
    await waitFor(() => expect(rowUninstall()).toBeEnabled());
    fireEvent.click(rowUninstall());
    const reopened = await screen.findByRole("alertdialog");
    await waitFor(() => expect(radio(reopened, "normal")).toBeChecked());
  });

  it("keeps the batch dialog unchanged and reopens in Normal", async () => {
    const { tauri, user } = render();
    markBoth();
    const dialog = await screen.findByRole("alertdialog");
    await user.click(radio(dialog, "complete"));
    const label = action === "cancel" ? "common:actions.cancel" : "apps:programs.uninstall";
    await user.click(within(dialog).getByRole("button", { name: i18n.t(label) }));

    expect(dialog).toHaveAttribute("data-state", "closed");
    expect(radio(dialog, "complete")).toBeChecked();
    expect(dialog).toHaveTextContent(i18n.t("apps:programs.batch.confirm.normalFallback", { names: "Beta" }));
    const confirmed = action === "confirm";
    expect(useUninstallBatch.getState().run?.items.map((item) => item.complete)).toEqual(
      confirmed ? [true, false] : undefined,
    );
    const sent = confirmed ? [{ id: alpha.id, complete: true }] : [];
    await waitFor(() => expect(tauri.callsTo("programs_uninstall")).toEqual(sent));
    // Back to nothing running or marked, so marking again works.
    act(() => {
      useUninstallBatch.setState({ run: null });
      useUninstallBatch.getState().clearSelection();
    });

    markBoth();
    await waitFor(() => expect(radio(screen.getByRole("alertdialog"), "normal")).toBeChecked());
  });
});

describe.each(["single", "batch"] as const)("automatic %s confirmation", (scope) => {
  it("lists the fallbacks by name, preserves closing controls, and resets the options", async () => {
    const { tauri, user } = render();
    const dialog = await openAutomaticConfirmation(scope);
    expect(radio(dialog, "normal")).toBeChecked();
    await user.click(radio(dialog, "automatic"));
    const { leftovers, data } = options(dialog);
    expect(leftovers).toBeChecked();
    expect(data).not.toBeChecked();
    expect(data).toBeEnabled();
    const blocked = i18n.t("apps:programs.automatic.blocked", { names: "Beta" });
    expect(within(dialog).queryAllByText(blocked)).toHaveLength(scope === "batch" ? 1 : 0);
    expect(within(dialog).queryByRole("button", { name: i18n.t("layout:admin.relaunch") })).not.toBeInTheDocument();
    await user.click(data);
    await user.click(leftovers);
    expect(data).toBeDisabled();
    expect(data).not.toBeChecked();
    await user.click(leftovers);
    expect(data).toBeEnabled();
    await user.click(data);
    await user.click(within(dialog).getByRole("button", { name: i18n.t("apps:programs.uninstall") }));

    expect(dialog).toHaveAttribute("data-state", "closed");
    expect(radio(dialog, "automatic")).toBeChecked();
    expect(leftovers).toBeChecked();
    expect(data).toBeChecked();
    await waitFor(() =>
      expect(tauri.callsTo("programs_uninstall")).toEqual([
        { id: alpha.id, complete: false, automatic: { removeLeftovers: true, removeData: true } },
      ]),
    );
    act(() => useUninstallBatch.setState({ run: null }));
    const reopened = await openAutomaticConfirmation(scope);
    expect(radio(reopened, "normal")).toBeChecked();
    await user.click(radio(reopened, "automatic"));
    expect(options(reopened).leftovers).toBeChecked();
    expect(options(reopened).data).not.toBeChecked();
  });
});

function openAutomaticConfirmation(scope: "single" | "batch") {
  if (scope === "batch") markBoth();
  else fireEvent.click(rowUninstall());
  return screen.findByRole("alertdialog");
}
