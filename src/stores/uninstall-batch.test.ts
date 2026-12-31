// The batch queue: one uninstaller at a time. Events are fed straight into the store (`finished`); the real
// event is covered in components/apps/uninstall-batch.flow.test.tsx.
import { waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { actionResult, installedProgram, leftoverReview, uninstallFinished } from "@/test/fixtures";
import { deferred, pending } from "@/test/promises";
import { mockTauri, rejectWith } from "@/test/tauri";
import { useLeftoversStore } from "./leftovers";
import { type BatchItem, useUninstallBatch } from "./uninstall-batch";

const item = (id: string, complete = false): BatchItem => ({ id, name: id.toUpperCase(), complete });
const ITEMS = [item("a"), item("b"), item("c")];
const AUTO = { removeLeftovers: true, removeData: false };

const state = () => useUninstallBatch.getState();
const end = (id: string, removed = true, complete = false) =>
  state().finished(uninstallFinished({ id, name: id.toUpperCase(), removed, complete }));
const outcomes = () => ITEMS.map((i) => state().summary?.outcomes.get(i.id)?.kind);

function backend(overrides: Parameters<typeof mockTauri>[0] = {}) {
  const tauri = mockTauri({ programs_uninstall: actionResult(), programs_list: pending, ...overrides });
  const opened = () => tauri.callsTo("programs_uninstall").map((c) => (c as { id: string }).id);
  const waitOpened = (...ids: string[]) => waitFor(() => expect(opened()).toEqual(ids));
  return { tauri, opened, waitOpened };
}

describe("uninstall batch", () => {
  it("opens the next uninstaller only after the current program is really gone", async () => {
    const { opened, waitOpened } = backend();
    state().start(ITEMS);
    await waitOpened("a");

    // Another program, and a late event of one that isn't current yet, open nothing.
    end("other");
    end("c", false);
    expect(opened()).toEqual(["a"]);

    end("a");
    await waitOpened("a", "b");
    // Repeated: "b" is not skipped and nothing opens twice.
    end("a");
    end("a", false);
    expect(state().run).toMatchObject({ index: 1, phase: "waiting" });

    end("b");
    await waitOpened("a", "b", "c");
    end("c");
    expect(state().run).toBeNull();
    expect(outcomes()).toEqual(["removed", "removed", "removed"]);
  });

  it("waits for the user when the program is still installed, and goes on by itself if it leaves", async () => {
    const { opened, waitOpened } = backend();
    state().start(ITEMS);
    await waitOpened("a");

    end("a", false);
    expect(state().run?.phase).toBe("paused");
    end("a", false);
    expect(opened()).toEqual(["a"]);

    end("a");
    await waitOpened("a", "b");
  });

  it.each([false, true])("pauses on cancellation when complete is %s", async (complete) => {
    const { opened, waitOpened } = backend();
    state().start([item("a", complete), item("b", complete)]);
    await waitOpened("a");
    end("a", false);
    expect(state().run?.phase).toBe("paused");
    expect(opened()).toEqual(["a"]);
    state().resume();
    await waitOpened("a", "b");
  });

  it("records denied elevation with its message and advances on automatic cancellation", async () => {
    let calls = 0;
    const denied = "Administrator permission was denied.";
    const { tauri, waitOpened } = backend({
      programs_uninstall: () => (calls++ === 0 ? rejectWith(denied)() : actionResult()),
    });
    state().start(ITEMS.map((program) => ({ ...program, automatic: AUTO })));
    await waitOpened("a", "b");
    expect(state().run?.outcomes.get("a")).toEqual({ kind: "kept", message: denied });
    expect(tauri.callsTo("programs_uninstall")).toEqual([
      { id: "a", complete: false, automatic: AUTO },
      { id: "b", complete: false, automatic: AUTO },
    ]);
    state().finished(
      uninstallFinished({
        id: "b",
        removed: false,
        automatic: { restartRequired: false, cleanup: null },
      }),
    );
    await waitOpened("a", "b", "c");
    expect(state().run?.phase).toBe("waiting");
    end("c");
    expect(outcomes()).toEqual(["kept", "kept", "removed"]);
  });

  it.each([
    { mode: "normal", complete: false, removed: false, closeStatus: "stillOpen" },
    { mode: "complete", complete: true, removed: true, closeStatus: "stillOpen" },
    { mode: "complete with unknown status", complete: true, removed: true, closeStatus: "untracked" },
  ] as const)(
    "ends the $mode batch without opening the next uninstaller or a review",
    async ({ complete, removed, closeStatus }) => {
      const { opened, waitOpened, tauri } = backend({ leftovers_scan: leftoverReview() });
      state().start([item("a", complete), item("b", complete)]);
      await waitOpened("a");

      state().finished(uninstallFinished({ id: "a", removed, closeStatus }));

      expect(state().run).toBeNull();
      expect(state().summary?.outcomes.get("a")).toMatchObject({ kind: closeStatus, removed });
      expect(state().summary?.outcomes.get("b")?.kind).toBe("notStarted");
      expect(opened()).toEqual(["a"]);
      expect(tauri.callsTo("leftovers_scan")).toEqual([]);
    },
  );

  it("continues on request, and a later removal of the skipped one only fixes the summary", async () => {
    const { waitOpened } = backend();
    state().start(ITEMS);
    await waitOpened("a");
    end("a", false);
    state().resume();
    await waitOpened("a", "b");

    end("a");
    expect(state().run).toMatchObject({ index: 1, phase: "waiting" });

    end("b", false);
    state().stop();
    // Already answered: nothing left open.
    expect(state().single.size).toBe(0);
    expect(state().run).toBeNull();
    expect(outcomes()).toEqual(["removed", "kept", "notStarted"]);
    end("b");
    expect(outcomes()).toEqual(["removed", "removed", "notStarted"]);
  });

  it("stops at once with an uninstaller open, locking batches until it answers", async () => {
    const { opened, waitOpened } = backend();
    state().start(ITEMS);
    await waitOpened("a");

    state().stop();
    expect(state().run).toBeNull();
    expect(outcomes()).toEqual(["stillOpen", "notStarted", "notStarted"]);
    expect([...state().single]).toEqual(["a"]);
    state().start([item("x"), item("y")]);
    expect(state().run).toBeNull();

    end("a", false);
    expect(outcomes()).toEqual(["kept", "notStarted", "notStarted"]);
    expect(state().single.size).toBe(0);
    end("a");
    expect(outcomes()).toEqual(["removed", "notStarted", "notStarted"]);
    expect(opened()).toEqual(["a"]);
  });

  it("releases the lock if the command fails after Stop", async () => {
    const answer = deferred<ReturnType<typeof actionResult>>();
    const { waitOpened } = backend({ programs_uninstall: () => answer.promise });
    state().start(ITEMS);
    await waitOpened("a");
    state().stop();

    answer.resolve(actionResult({ ok: false, message: "Access denied" }));
    await waitFor(() => expect(state().single.size).toBe(0));
    expect(outcomes()).toEqual(["openFailed", "notStarted", "notStarted"]);
  });

  it("opens nothing when stopped before the command was sent", () => {
    const { opened } = backend();
    state().start(ITEMS);
    state().stop();

    expect(outcomes()).toEqual(["notStarted", "notStarted", "notStarted"]);
    expect(state().single.size).toBe(0);
    expect(opened()).toEqual([]);
  });

  it("holds reviews while any uninstaller is open, single ones included", async () => {
    backend({ leftovers_scan: leftoverReview() });
    state().openSingle("x");
    state().openSingle("y");

    end("x", true, true);
    expect(useLeftoversStore.getState().phase).toBe("idle");

    end("y", false);
    await waitFor(() => expect(useLeftoversStore.getState().program?.id).toBe("x"));
  });
  it.each([
    ["an error", rejectWith("Access denied")],
    ["ok: false", () => actionResult({ ok: false, message: "Access denied" })],
  ])("records an uninstaller that fails to open with %s and goes to the next", async (_, failure) => {
    let calls = 0;
    const { waitOpened } = backend({
      programs_uninstall: () => (calls++ === 0 ? failure() : actionResult()),
    });
    state().start(ITEMS);
    await waitOpened("a", "b");

    expect(state().run?.outcomes.get("a")).toEqual({ kind: "openFailed", message: "Access denied" });
  });

  it("ignores the answer of a command whose program already finished", async () => {
    const answer = deferred<ReturnType<typeof actionResult>>();
    let calls = 0;
    const { opened, waitOpened } = backend({
      programs_uninstall: () => (calls++ === 0 ? answer.promise : actionResult()),
    });
    state().start(ITEMS);
    await waitOpened("a");
    end("a");
    await waitOpened("a", "b");

    answer.resolve(actionResult({ ok: false }));
    await answer.promise;
    expect(state().run).toMatchObject({ index: 1, phase: "waiting" });
    expect(opened()).toEqual(["a", "b"]);
  });

  it("does not start while a single uninstaller is open", async () => {
    const { opened, waitOpened } = backend();
    state().openSingle("z");
    state().start(ITEMS);
    expect(state().run).toBeNull();
    expect(opened()).toEqual([]);

    end("z", false);
    state().start(ITEMS);
    await waitOpened("a");
  });

  it("holds the leftover reviews until the batch ends, then queues one per program", async () => {
    const { tauri, waitOpened } = backend({ leftovers_scan: leftoverReview() });
    state().start([item("a", true), item("b", true)]);
    await waitOpened("a");
    expect(tauri.callsTo("programs_uninstall")).toEqual([{ id: "a", complete: true }]);

    end("a", true, true);
    await waitOpened("a", "b");
    // A single complete uninstall that ends in the middle also waits.
    end("old", true, true);
    expect(useLeftoversStore.getState().phase).toBe("idle");

    end("b", true, true);
    await waitFor(() => expect(useLeftoversStore.getState().phase).toBe("review"));
    expect(useLeftoversStore.getState().program?.id).toBe("a");
    expect(useLeftoversStore.getState().queue.map((p) => p.id)).toEqual(["old", "b"]);
  });

  it("keeps blocked programs out of the selection and drops what leaves the list", () => {
    const programs = [
      installedProgram({ id: "a" }),
      installedProgram({ id: "b" }),
      installedProgram({ id: "locked", canUninstall: false }),
      installedProgram({ id: "steam", protected: true }),
    ];
    for (const { id } of programs) state().toggle(id);
    state().prune(programs);
    expect([...state().selected]).toEqual(["a", "b"]);

    state().prune(programs.slice(1));
    expect([...state().selected]).toEqual(["b"]);
  });
});
