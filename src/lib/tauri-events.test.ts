import { describe, expect, it, vi } from "vitest";
import { deferred } from "@/test/promises";
import { subscribeWhileMounted } from "./tauri-events";

describe("subscribeWhileMounted", () => {
  it("removes the listener on cleanup", async () => {
    const unlisten = vi.fn<() => void>();
    const cleanup = subscribeWhileMounted(() => Promise.resolve(unlisten));
    await Promise.resolve();
    expect(unlisten).not.toHaveBeenCalled();
    cleanup();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it("removes a listener that arrives after the cleanup", async () => {
    const unlisten = vi.fn<() => void>();
    const pending = deferred<() => void>();
    subscribeWhileMounted(() => pending.promise)();
    pending.resolve(unlisten);
    await pending.promise;
    expect(unlisten).toHaveBeenCalledOnce();
  });
});
