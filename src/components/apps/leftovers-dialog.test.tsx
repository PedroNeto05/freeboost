import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { formatBytes } from "@/lib/format";
import i18n from "@/lib/i18n";
import type { LeftoverResult, LeftoverReview } from "@/lib/types";
import { useLeftoversStore } from "@/stores/leftovers";
import { leftover, leftoverReview } from "@/test/fixtures";
import { deferred } from "@/test/promises";
import { renderWithProviders, TEST_LANGUAGES } from "@/test/render";
import { mockTauri, rejectWith } from "@/test/tauri";
import { LeftoversDialog } from "./leftovers-dialog";

const program = { id: "id:old", name: "Old Tool" };
const folder = leftover({ id: "0", path: "C:\\Data\\Old Tool", sizeBytes: 3000 });
const personal = leftover({ id: "1", path: "C:\\Saves\\Old Tool", sizeBytes: 9000, selected: false, personal: true });
const registry = leftover({ id: "2", path: "HKCU\\Software\\Old Tool", kind: "registry", sizeBytes: null });
const admin = leftover({ id: "3", path: "C:\\PF\\Old Tool", selected: false, needsAdmin: true });
const review = leftoverReview({ id: "7", program: "Old Tool", items: [folder, personal, registry, admin] });
const done = (overrides: Partial<LeftoverResult> = {}): LeftoverResult => ({
  removed: [folder.path, registry.path],
  recycledBytes: 3000,
  kept: [],
  ...overrides,
});

const checkbox = (path: string) => screen.getByRole("checkbox", { name: i18n.t("apps:leftovers.select", { path }) });
const removeButton = (count: number) =>
  screen.getByRole("button", { name: i18n.t("apps:leftovers.remove", { count, items: String(count) }) });

const total = (bytes: number) => i18n.t("apps:leftovers.total", { size: formatBytes(bytes) });

describe.each(TEST_LANGUAGES)("LeftoversDialog (%s)", (language) => {
  const open = async () => {
    const view = renderWithProviders(<LeftoversDialog />, { language });
    useLeftoversStore.getState().enqueue(program);
    await screen.findByRole("dialog");
    return view;
  };

  it("lists what was found with type, size and total, and leaves personal and admin items unchecked", async () => {
    const tauri = mockTauri({ leftovers_scan: review });
    const { user } = await open();

    expect(tauri.callsTo("leftovers_scan")).toEqual([{ program: program.id }]);
    expect(checkbox(folder.path)).toBeChecked();
    expect(checkbox(registry.path)).toBeChecked();
    expect(checkbox(personal.path)).not.toBeChecked();
    expect(checkbox(admin.path)).toBeDisabled();
    const list = screen.getByRole("list", { name: i18n.t("apps:leftovers.listLabel") });
    expect(within(list).getAllByRole("listitem")).toHaveLength(4);
    expect(list).toHaveTextContent(i18n.t("apps:leftovers.personal"));
    expect(list).toHaveTextContent(i18n.t("apps:leftovers.needsAdmin"));
    expect(list).toHaveTextContent(i18n.t("apps:leftovers.kind.registry"));
    expect(screen.getByText(total(3000))).toBeInTheDocument();

    await user.click(checkbox(personal.path));
    expect(screen.getByText(total(12_000))).toBeInTheDocument();
    // Nothing is removed without the final click.
    expect(tauri.callsTo("leftovers_remove")).toEqual([]);
  });

  it("sends only the checked ids and shows what left and what stayed", async () => {
    const tauri = mockTauri({
      leftovers_scan: review,
      leftovers_remove: done({
        removed: [registry.path],
        recycledBytes: 0,
        kept: [{ path: folder.path, reason: "inUse" }],
      }),
      leftovers_discard: undefined,
    });
    const { user } = await open();

    await user.click(removeButton(2));

    expect(tauri.callsTo("leftovers_remove")).toEqual([{ review: "7", items: ["0", "2"] }]);
    const kept = await screen.findByRole("region", { name: i18n.t("apps:leftovers.done.keptTitle") });
    expect(kept).toHaveTextContent(folder.path);
    expect(kept).toHaveTextContent(i18n.t("apps:leftovers.reason.inUse"));
    expect(screen.getByRole("region", { name: i18n.t("apps:leftovers.done.removedTitle") })).toHaveTextContent(
      registry.path,
    );
    expect(screen.getByRole("dialog")).toHaveTextContent(i18n.t("apps:leftovers.done.backup"));
    expect(screen.getByRole("dialog")).not.toHaveTextContent(
      i18n.t("apps:leftovers.done.recycled", { size: formatBytes(0) }),
    );

    await user.click(screen.getAllByRole("button", { name: i18n.t("common:actions.close") })[0]);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("only shows a toast when no leftovers were found", async () => {
    mockTauri({ leftovers_scan: leftoverReview({ items: [] }) });
    renderWithProviders(<LeftoversDialog />, { language });
    useLeftoversStore.getState().enqueue(program);

    expect(await screen.findByText(i18n.t("apps:leftovers.toast.none", { name: "Old Tool" }))).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(useLeftoversStore.getState().phase).toBe("idle");
  });

  it("removes nothing when closed, and forgets the review in the backend", async () => {
    const tauri = mockTauri({ leftovers_scan: review, leftovers_discard: undefined });
    const { user } = await open();

    await user.click(screen.getByRole("button", { name: i18n.t("apps:leftovers.keepAll") }));

    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(tauri.callsTo("leftovers_discard")).toEqual([{ program: program.id }]);
    expect(tauri.callsTo("leftovers_remove")).toEqual([]);
  });

  it("can't be confirmed with nothing checked, nor closed while removing", async () => {
    const removal = deferred<LeftoverResult>();
    mockTauri({ leftovers_scan: review, leftovers_remove: () => removal.promise });
    const { user } = await open();
    await user.click(checkbox(folder.path));
    await user.click(checkbox(registry.path));
    expect(removeButton(0)).toBeDisabled();

    await user.click(checkbox(folder.path));
    await user.click(removeButton(1));
    expect(screen.getByRole("button", { name: i18n.t("apps:leftovers.removing") })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    removal.resolve(done());
    expect(await screen.findByRole("region", { name: i18n.t("apps:leftovers.done.removedTitle") })).toBeInTheDocument();
  });

  it("shows backend errors of the search and of the removal", async () => {
    const tauri = mockTauri({ leftovers_scan: rejectWith("No access"), leftovers_discard: undefined });
    renderWithProviders(<LeftoversDialog />, { language });
    useLeftoversStore.getState().enqueue(program);
    expect(await screen.findByText("No access")).toBeInTheDocument();

    tauri.on("leftovers_scan", review);
    tauri.on("leftovers_remove", rejectWith("Expired"));
    useLeftoversStore.getState().enqueue(program);
    await screen.findByRole("dialog");
    useLeftoversStore.getState().toggle(personal.id);
    await useLeftoversStore.getState().remove();
    expect(await screen.findByText("Expired")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
});

describe("useLeftoversStore", () => {
  it("reviews one program at a time", async () => {
    const tauri = mockTauri({ leftovers_scan: review, leftovers_discard: undefined });
    const store = useLeftoversStore.getState();
    store.enqueue(program);
    store.enqueue({ id: "id:other", name: "Other" });
    await waitFor(() => expect(useLeftoversStore.getState().phase).toBe("review"));
    expect(tauri.callsTo("leftovers_scan")).toHaveLength(1);

    store.close();
    await waitFor(() =>
      expect(tauri.callsTo("leftovers_scan")).toEqual([{ program: "id:old" }, { program: "id:other" }]),
    );
  });

  it("ignores the answer of a cancelled search", async () => {
    const search = deferred<LeftoverReview>();
    const tauri = mockTauri({
      leftovers_scan: () => search.promise,
      leftovers_discard: undefined,
    });
    useLeftoversStore.getState().enqueue(program);
    await waitFor(() => expect(tauri.callsTo("leftovers_scan")).toHaveLength(1));
    useLeftoversStore.getState().close();
    search.resolve(review);
    await waitFor(() => expect(tauri.callsTo("leftovers_discard")).toHaveLength(1));
    expect(useLeftoversStore.getState()).toMatchObject({ phase: "idle", review: null });
  });
});
