import { act, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";

import { formatBytes } from "@/lib/format";
import i18n from "@/lib/i18n";
import type { MemoryApp, MemoryCloseResult, MemoryReport } from "@/lib/types";
import CleanupPage from "@/pages/CleanupPage";
import { type PageId, useNavigation } from "@/stores/navigation";
import { deferred } from "@/test/promises";
import { MIB } from "@/test/fixtures";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith, type TauriMocks } from "@/test/tauri";
import { plain } from "@/test/text";

const app = (id: string, name: string, mib: number, extra: Partial<MemoryApp> = {}): MemoryApp => ({
  id,
  name,
  sizeBytes: mib * MIB,
  processCount: 1,
  hasWindow: true,
  stillOpen: false,
  ...extra,
});
const CHROME = app("app-1", "Google Chrome", 1500, { processCount: 20 });
const DISCORD = app("app-2", "Discord", 700);
const SPOTIFY = app("app-3", "Spotify", 300, { hasWindow: false });

const report = (apps: MemoryApp[], freeMib = 2000): MemoryReport => ({
  totalBytes: 16_000 * MIB,
  usedBytes: (16_000 - freeMib) * MIB,
  freeBytes: freeMib * MIB,
  apps,
});
const result = (apps: MemoryApp[], before: number, after: number): MemoryCloseResult => ({
  freeBeforeBytes: before * MIB,
  freeAfterBytes: after * MIB,
  closed: 1,
  stillOpen: apps.filter((a) => a.stillOpen).length,
  report: report(apps, after),
});

const includes = (text: string) => (name: string) => name.includes(text);
const checkboxOf = (a: MemoryApp) => screen.getByRole("checkbox", { name: includes(a.name) });
const forceButton = () => screen.getByRole("button", { name: i18n.t("cleanup:memory.apps.force") });
const forceName = () => i18n.t("cleanup:memory.apps.force");
const cacheButton = () => screen.getByRole("button", { name: i18n.t("cleanup:memory.cache.action") });
const closeButton = () => screen.getByRole("button", { name: i18n.t("cleanup:memory.footer.close") });
function expectFooter(count: number, bytes: number) {
  const expected =
    count === 0
      ? i18n.t("cleanup:memory.footer.none")
      : plain(i18n.t("cleanup:memory.footer.selected", { count, size: formatBytes(bytes) }));
  expect(screen.getByText((_, el) => el?.tagName === "P" && el.textContent === expected)).toBeInTheDocument();
}

async function openTab(language: "en" | "pt-BR", mocks: TauriMocks) {
  const tauri = mockTauri({ is_admin: false, ...mocks });
  const view = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: [] } });
  await view.user.click(screen.getByRole("tab", { name: i18n.t("cleanup:tabs.memory") }));
  return { tauri, ...view };
}

/** O App mantém a tela montada ao sair dela: só a navegação muda. */
const goTo = (page: PageId) => act(() => useNavigation.getState().setPage(page));
function leaveAndReturn() {
  goTo("dashboard");
  goTo("cleanup");
}

describe.each(TEST_LANGUAGES)("Cleanup > RAM (%s)", (language) => {
  beforeEach(() => useNavigation.setState({ page: "cleanup" }));

  it("measures only when the tab opens and lists apps from the largest, nothing checked", async () => {
    const tauri = mockTauri({ memory_scan: report([SPOTIFY, CHROME, DISCORD]), is_admin: false });
    const { user } = renderWithProviders(<CleanupPage />, { language, queryData: { cleanupTargets: [] } });
    expect(tauri.callsTo("memory_scan")).toHaveLength(0);

    await user.click(screen.getByRole("tab", { name: i18n.t("cleanup:tabs.memory") }));
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });

    const boxes = screen.getAllByRole("checkbox");
    expect(boxes.map((box) => box.id)).toEqual(["memory-app-app-1", "memory-app-app-2", "memory-app-app-3"]);
    for (const box of boxes) expect(box).not.toBeChecked();
    expect(screen.getByText(formatBytes(16_000 * MIB))).toBeInTheDocument();
    expect(screen.getByText(formatBytes(2000 * MIB))).toBeInTheDocument();
    expect(screen.getByText(includes(i18n.t("cleanup:memory.apps.processes", { count: 20 })))).toBeInTheDocument();
    expect(closeButton()).toBeDisabled();
    expectFooter(0, 0);
    expect(tauri.callsTo("memory_scan")).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: i18n.t("cleanup:memory.check") }));
    await waitFor(() => expect(tauri.callsTo("memory_scan")).toHaveLength(2));
  });

  it("adds up the checked apps without reordering the list", async () => {
    const { user } = await openTab(language, { memory_scan: report([CHROME, DISCORD, SPOTIFY]) });
    await screen.findByRole("checkbox", { name: includes(SPOTIFY.name) });

    await user.click(checkboxOf(DISCORD));
    await user.click(checkboxOf(CHROME));
    expectFooter(2, CHROME.sizeBytes + DISCORD.sizeBytes);
    // Sem janela, a caixa não marca: "Fechar selecionados" não faria nada.
    expect(checkboxOf(SPOTIFY)).toBeDisabled();
    await user.click(screen.getByText(SPOTIFY.name));
    expect(checkboxOf(SPOTIFY)).not.toBeChecked();
    expectFooter(2, CHROME.sizeBytes + DISCORD.sizeBytes);
    expect(screen.getAllByRole("checkbox").map((box) => box.id)).toEqual([
      "memory-app-app-1",
      "memory-app-app-2",
      "memory-app-app-3",
    ]);
  });

  it("asks to close first, then forces only after the confirmation", async () => {
    const stuck = { ...DISCORD, stillOpen: true };
    const { tauri, user } = await openTab(language, {
      memory_scan: report([CHROME, DISCORD]),
      memory_close: result([stuck], 2000, 3500),
      memory_force_close: result([], 3500, 4200),
    });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    // A windowed app has no force button before being asked to close.
    expect(screen.queryByRole("button", { name: i18n.t("cleanup:memory.apps.force") })).not.toBeInTheDocument();

    await user.click(checkboxOf(CHROME));
    await user.click(checkboxOf(DISCORD));
    await user.click(closeButton());

    await waitFor(() => expect(tauri.callsTo("memory_close")).toEqual([{ ids: ["app-1", "app-2"] }]));
    expect(await screen.findByText(i18n.t("cleanup:memory.apps.stillOpen"))).toBeInTheDocument();
    const gained = i18n.t("cleanup:memory.report.gained", {
      before: formatBytes(2000 * MIB),
      after: formatBytes(3500 * MIB),
      size: formatBytes(1500 * MIB),
    });
    expect(screen.getByRole("status")).toHaveTextContent(gained);
    expect(checkboxOf(DISCORD)).not.toBeChecked();

    await user.click(forceButton());
    let dialog = await screen.findByRole("alertdialog", {
      name: i18n.t("cleanup:memory.confirm.title", { name: DISCORD.name }),
    });
    expect(within(dialog).getByText(i18n.t("cleanup:memory.confirm.description"))).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: i18n.t("common:actions.cancel") }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("memory_force_close")).toEqual([]);

    await user.click(forceButton());
    dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: i18n.t("cleanup:memory.apps.force") }));
    await waitFor(() => expect(tauri.callsTo("memory_force_close")).toEqual([{ ids: ["app-2"], confirmed: true }]));
    expect(await screen.findByText(i18n.t("cleanup:memory.apps.empty"))).toBeInTheDocument();
  });

  it("offers only forcing for an app without a window", async () => {
    const { tauri, user } = await openTab(language, {
      memory_scan: report([SPOTIFY]),
      memory_force_close: { ...result([SPOTIFY], 2000, 2000), closed: 0, stillOpen: 1 },
    });
    await screen.findByRole("checkbox", { name: includes(SPOTIFY.name) });
    expect(screen.getByText(includes(i18n.t("cleanup:memory.apps.noWindow")))).toBeInTheDocument();
    expect(checkboxOf(SPOTIFY)).toBeDisabled();
    expect(closeButton()).toBeDisabled();

    // A force the system refuses (e.g. an app running as administrator) says so.
    await user.click(forceButton());
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: forceName() }));
    expect(await screen.findByText(i18n.t("cleanup:memory.report.failed"))).toBeInTheDocument();
    expect(tauri.callsTo("memory_close")).toEqual([]);
  });

  it("lets an app that went to the tray be asked again or forced", async () => {
    const hidden = { ...DISCORD, hasWindow: false, stillOpen: true };
    const { tauri, user } = await openTab(language, {
      memory_scan: report([DISCORD]),
      memory_close: { ...result([hidden], 2000, 1990), closed: 0, stillOpen: 1 },
    });
    await screen.findByRole("checkbox", { name: includes(DISCORD.name) });
    await user.click(checkboxOf(DISCORD));
    await user.click(closeButton());

    expect(await screen.findByRole("status")).toHaveTextContent(
      i18n.t("cleanup:memory.report.noGain", { before: formatBytes(2000 * MIB), after: formatBytes(1990 * MIB) }),
    );
    expect(screen.getByText(i18n.t("cleanup:memory.apps.stillOpen"))).toBeInTheDocument();
    expect(screen.getByText(includes(i18n.t("cleanup:memory.apps.background")))).toBeInTheDocument();
    expect(forceButton()).toBeEnabled();
    expect(checkboxOf(DISCORD)).toBeEnabled();
    expect(checkboxOf(DISCORD)).not.toBeChecked();
    expectFooter(0, 0);

    await user.click(checkboxOf(DISCORD));
    await user.click(closeButton());
    await waitFor(() => expect(tauri.callsTo("memory_close")).toEqual([{ ids: ["app-2"] }, { ids: ["app-2"] }]));
  });

  // 6452 -> 6458 MiB é a oscilação vista no app; 6452 -> 6600 muda até o valor formatado.
  it.each([6458, 6600])("shows no gain when nothing closed, even if free RAM moved to %i MiB", async (after) => {
    const stuck = { ...DISCORD, stillOpen: true };
    const { user } = await openTab(language, {
      memory_scan: report([DISCORD], 6452),
      memory_close: { ...result([stuck], 6452, after), closed: 0, stillOpen: 1 },
    });
    await screen.findByRole("checkbox", { name: includes(DISCORD.name) });
    await user.click(checkboxOf(DISCORD));
    await user.click(closeButton());

    // Only the screen reader notice, repeating the badge of the row.
    const status = await screen.findByRole("status");
    expect(status.textContent).toBe(i18n.t("cleanup:memory.apps.stillOpen"));
    expect(status).toHaveClass("sr-only");
  });

  it.each([
    ["gained", 6452, 7951],
    ["noGain", 6452, 6458],
  ] as const)("reports %s when an app closed", async (key, before, after) => {
    const { user } = await openTab(language, {
      memory_scan: report([CHROME, DISCORD], before),
      memory_close: result([CHROME], before, after),
    });
    await screen.findByRole("checkbox", { name: includes(DISCORD.name) });
    await user.click(checkboxOf(DISCORD));
    await user.click(closeButton());

    expect((await screen.findByRole("status")).textContent).toBe(
      i18n.t(`cleanup:memory.report.${key}`, {
        before: formatBytes(before * MIB),
        after: formatBytes(after * MIB),
        size: formatBytes((after - before) * MIB),
      }),
    );
  });

  it("shows the error instead of a list, and retries", async () => {
    const { tauri, user } = await openTab(language, { memory_scan: rejectWith("Couldn't list (backend)") });
    expect(await screen.findByText("Couldn't list (backend)", undefined, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: i18n.t("cleanup:memory.footer.close") })).not.toBeInTheDocument();

    tauri.on("memory_scan", report([CHROME]));
    await user.click(screen.getByRole("button", { name: i18n.t("common:actions.retry") }));
    expect(await screen.findByRole("checkbox", { name: includes(CHROME.name) })).not.toBeChecked();
  });

  it("drops the old list when checking again fails", async () => {
    const { tauri, user } = await openTab(language, { memory_scan: report([CHROME]) });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    tauri.on("memory_scan", rejectWith("Gone wrong"));
    await user.click(screen.getByRole("button", { name: i18n.t("cleanup:memory.check") }));
    expect(await screen.findByText("Gone wrong", undefined, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
  });

  it("doesn't offer emptying the Windows cache without administrator", async () => {
    await openTab(language, { memory_scan: report([CHROME]) });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    expect(cacheButton()).toBeDisabled();
    expect(screen.getByText(includes(i18n.t("cleanup:memory.cache.needsAdmin")))).toBeInTheDocument();
  });

  it("moves the apps and cache hints into info popovers", async () => {
    const { user } = await openTab(language, { is_admin: true, memory_scan: report([CHROME]) });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });

    expect(screen.queryByText(i18n.t("cleanup:memory.apps.hint"))).not.toBeInTheDocument();
    expect(screen.queryByText(i18n.t("cleanup:memory.cache.description"))).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("cleanup:memory.apps.infoLabel") }));
    expect(await screen.findByText(i18n.t("cleanup:memory.apps.hint"))).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: i18n.t("cleanup:memory.cache.infoLabel") }));
    expect(await screen.findByText(i18n.t("cleanup:memory.cache.description"))).toBeInTheDocument();
  });

  it("empties the Windows cache as administrator", async () => {
    const { tauri, user } = await openTab(language, {
      is_admin: true,
      memory_scan: report([CHROME]),
      memory_empty_cache: { ok: true, message: "Cache emptied (backend)" },
    });
    await waitFor(() => expect(cacheButton()).toBeEnabled());
    await user.click(cacheButton());
    expect(await screen.findByText("Cache emptied (backend)")).toBeInTheDocument();
    expect(tauri.callsTo("memory_empty_cache")).toHaveLength(1);
  });

  // Regression: the screen stays mounted when left, so the old list came back (an app closed an hour before).
  it("measures again when the screen comes back, keeping the old list until then", async () => {
    const { tauri, user } = await openTab(language, { memory_scan: report([CHROME, DISCORD]) });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });

    goTo("dashboard");
    expect(tauri.callsTo("memory_scan")).toHaveLength(1);
    const next = deferred<MemoryReport>();
    tauri.on("memory_scan", () => next.promise);
    goTo("cleanup");
    await waitFor(() => expect(tauri.callsTo("memory_scan")).toHaveLength(2));
    expect(checkboxOf(CHROME)).toBeInTheDocument();
    await act(async () => next.resolve(report([DISCORD])));
    await waitFor(() => expect(screen.queryByText(CHROME.name)).not.toBeInTheDocument());

    // With the files tab open, coming back measures nothing; opening the RAM tab does, once.
    tauri.on("memory_scan", report([DISCORD]));
    await user.click(screen.getByRole("tab", { name: i18n.t("cleanup:tabs.files") }));
    leaveAndReturn();
    expect(tauri.callsTo("memory_scan")).toHaveLength(2);
    await user.click(screen.getByRole("tab", { name: i18n.t("cleanup:tabs.memory") }));
    await waitFor(() => expect(tauri.callsTo("memory_scan")).toHaveLength(3));
  });

  it("drops the old gain notice and the marks of apps that left the list on reopening", async () => {
    const { tauri, user } = await openTab(language, {
      memory_scan: report([CHROME, DISCORD, SPOTIFY]),
      memory_close: result([DISCORD, SPOTIFY], 2000, 3500),
    });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    await user.click(checkboxOf(CHROME));
    await user.click(closeButton());
    await screen.findByRole("status");
    await user.click(checkboxOf(DISCORD));

    tauri.on("memory_scan", report([SPOTIFY]));
    leaveAndReturn();
    await waitFor(() => expect(screen.queryByText(DISCORD.name)).not.toBeInTheDocument());
    expect(screen.queryByRole("status")).not.toBeInTheDocument();

    tauri.on("memory_scan", report([DISCORD, SPOTIFY]));
    leaveAndReturn();
    expect(await screen.findByRole("checkbox", { name: includes(DISCORD.name) })).not.toBeChecked();
    expectFooter(0, 0);
  });

  it("doesn't measure over a close still running", async () => {
    const closing = deferred<MemoryCloseResult>();
    const { tauri, user } = await openTab(language, {
      memory_scan: report([CHROME, DISCORD]),
      memory_close: () => closing.promise,
    });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    await user.click(checkboxOf(CHROME));
    await user.click(closeButton());

    leaveAndReturn();
    await act(async () => closing.resolve(result([DISCORD], 2000, 3500)));
    expect(await screen.findByRole("status")).toBeInTheDocument();
    expect(screen.queryByText(CHROME.name)).not.toBeInTheDocument();
    expect(tauri.callsTo("memory_scan")).toHaveLength(1);
  });

  it("ignores the scan of a reopening that a close overtook", async () => {
    const { tauri, user } = await openTab(language, {
      memory_scan: report([CHROME, DISCORD]),
      memory_close: result([DISCORD], 2000, 3500),
    });
    await screen.findByRole("checkbox", { name: includes(CHROME.name) });
    const late = deferred<MemoryReport>();
    tauri.on("memory_scan", () => late.promise);
    leaveAndReturn();
    await waitFor(() => expect(tauri.callsTo("memory_scan")).toHaveLength(2));

    await user.click(checkboxOf(CHROME));
    await user.click(closeButton());
    await waitFor(() => expect(screen.queryByText(CHROME.name)).not.toBeInTheDocument());
    await act(async () => late.resolve(report([CHROME, DISCORD])));
    expect(screen.queryByText(CHROME.name)).not.toBeInTheDocument();
  });
});
