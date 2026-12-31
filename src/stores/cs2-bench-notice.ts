import { create } from "zustand";
import type { Cs2BenchResult, Cs2FullBenchReport } from "@/lib/types";

type BenchNotice =
  | { kind: "current"; result: Cs2BenchResult }
  | { kind: "full"; report: Cs2FullBenchReport; reason?: string }
  | { kind: "error"; reason: string };

interface BenchNotices {
  notices: BenchNotice[];
  show: (notice: BenchNotice) => void;
  acknowledge: () => void;
}

// Session-only notices originate from completed runs, independent of the saved reports.
export const useCs2BenchNotices = create<BenchNotices>((set) => ({
  notices: [],
  show: (notice) => set(({ notices }) => ({ notices: [...notices, notice] })),
  acknowledge: () => set(({ notices }) => ({ notices: notices.slice(1) })),
}));
