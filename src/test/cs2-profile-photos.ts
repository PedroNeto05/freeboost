// Mock de `@/lib/cs2-profile-photos`: `vi.mock("@/lib/cs2-profile-photos", () => import("@/test/cs2-profile-photos"))`.
import { vi } from "vitest";

export const cs2ProfilePhoto = vi.fn<(profileId: string) => string | undefined>();
