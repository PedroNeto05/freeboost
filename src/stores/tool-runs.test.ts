import { expect, it } from "vitest";
import { deferred } from "@/test/promises";
import { trackToolRun, useToolRuns } from "./tool-runs";

const STORAGE = "freeboost-tool-runs";

it("records settled executions independently and restores them from storage", async () => {
  const cleanup = deferred();
  const running = trackToolRun(
    "disk-cleanup",
    () => cleanup.promise,
    () => "opened",
  );
  expect(useToolRuns.getState().runs).toEqual({});
  await expect(trackToolRun("repair:dismScan", () => Promise.reject(new Error("Failure")))).rejects.toThrow("Failure");
  cleanup.resolve();
  await running;
  const runs = useToolRuns.getState().runs;
  expect(runs).toMatchObject({ "disk-cleanup": { outcome: "opened" }, "repair:dismScan": { outcome: "failed" } });

  const saved = localStorage.getItem(STORAGE)!;
  useToolRuns.setState({ runs: {} });
  localStorage.setItem(STORAGE, saved);
  await useToolRuns.persist.rehydrate();
  expect(useToolRuns.getState().runs).toEqual(runs);
});

it("skips corrupt entries and survives unknown versions or invalid JSON", async () => {
  const good = { outcome: "finished", endedAt: 1, durationMs: 20 };
  localStorage.setItem(
    STORAGE,
    JSON.stringify({
      version: 0,
      state: {
        runs: { good, old: 123, invalidDate: { ...good, endedAt: 1e20 }, negative: { ...good, durationMs: -1 } },
      },
    }),
  );
  await useToolRuns.persist.rehydrate();
  expect(useToolRuns.getState().runs).toEqual({ good });

  useToolRuns.setState({ runs: {} });
  for (const broken of ['{"version":-1,"state":{}}', "{broken"]) {
    localStorage.setItem(STORAGE, broken);
    await useToolRuns.persist.rehydrate();
    expect(useToolRuns.getState().runs).toEqual({});
  }
  await trackToolRun("extant", () => Promise.resolve());
  expect(useToolRuns.getState().runs.extant?.outcome).toBe("finished");
});
