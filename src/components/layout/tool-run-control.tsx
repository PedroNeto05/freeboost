import { type ReactNode, useEffect, useReducer } from "react";
import { useTranslation } from "react-i18next";

import { formatToolRun } from "@/lib/format";
import { useToolRuns } from "@/stores/tool-runs";

export function ToolRunControl({ id, children }: { id: string; children: ReactNode }) {
  useTranslation("common");
  const run = useToolRuns((s) => s.runs[id]);
  const timestamp = run ? formatToolRun(run) : null;
  const [, refresh] = useReducer((version: number) => version + 1, 0);

  // A label visible across midnight needs its date even if nothing else on the page changes.
  useEffect(() => {
    const today = new Date();
    if (!run || new Date(run.endedAt).toDateString() !== today.toDateString()) return;
    const midnight = new Date(today);
    midnight.setHours(24, 0, 0, 0);
    const timer = window.setTimeout(refresh, midnight.getTime() - today.getTime());
    return () => window.clearTimeout(timer);
  }, [run]);

  return (
    <div className="flex min-w-0 flex-col items-end">
      {children}
      <div
        aria-live="polite"
        className="flex max-w-44 flex-wrap justify-end gap-x-1 text-end text-xs text-muted-foreground tabular-nums not-empty:mt-1"
      >
        {timestamp ? (
          <>
            <span className="min-w-0">{timestamp.label}</span>
            {timestamp.duration ? <span className="whitespace-nowrap">{` ${timestamp.duration}`}</span> : null}
          </>
        ) : null}
      </div>
    </div>
  );
}
