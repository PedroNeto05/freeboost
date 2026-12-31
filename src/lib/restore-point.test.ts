import { describe, expect, it } from "vitest";
import { queries, queryClient } from "@/lib/queries";
import { protectionOffResult, restorePoint, restorePointResult } from "@/test/fixtures";
import { mockTauri, rejectWith } from "@/test/tauri";
import { createRestorePoint, ProtectionOffError } from "./restore-point";

const isPointsStale = () => queryClient.getQueryState(queries.restorePoints.queryKey)?.isInvalidated;

describe("createRestorePoint", () => {
  it("creates the point with the given description and refreshes the list of points", async () => {
    queryClient.setQueryData(queries.restorePoints.queryKey, [restorePoint()]);
    const tauri = mockTauri({ restore_create_point: restorePointResult({ message: "Created." }) });

    await expect(createRestorePoint("Before the Competitive profile")).resolves.toMatchObject({ ok: true });
    expect(tauri.callsTo("restore_create_point")).toEqual([{ description: "Before the Competitive profile" }]);
    expect(isPointsStale()).toBe(true);
  });

  it("throws ProtectionOffError with the backend message when System Protection is off", async () => {
    queryClient.setQueryData(queries.restorePoints.queryKey, [restorePoint()]);
    mockTauri({ restore_create_point: protectionOffResult("Protection is off (backend message)") });

    const error = await createRestorePoint("x").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ProtectionOffError);
    expect((error as Error).message).toBe("Protection is off (backend message)");
    expect(isPointsStale()).toBe(false);
  });

  it("throws a plain Error when Windows fails to create the point", async () => {
    mockTauri({ restore_create_point: restorePointResult({ ok: false, message: "VSS error (backend message)" }) });

    const error = await createRestorePoint("x").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(Error);
    expect(error).not.toBeInstanceOf(ProtectionOffError);
    expect((error as Error).message).toBe("VSS error (backend message)");
  });

  it("passes the backend rejection through", async () => {
    mockTauri({ restore_create_point: rejectWith("Access denied (backend message)") });

    await expect(createRestorePoint("x")).rejects.toBe("Access denied (backend message)");
  });
});
