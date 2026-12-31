import { useTranslation } from "react-i18next";

import { StatusMessage } from "@/components/layout/status-message";
import { Button } from "@/components/ui/button";
import { OperationTrack } from "@/components/layout/operation-progress";
import { Spinner } from "@/components/ui/spinner";
import { useCs2BenchStore } from "@/stores/cs2bench";

/** Andamento do benchmark, com o botão de cancelar. */
export function Running() {
  const { t } = useTranslation(["cs2bench", "common"]);
  const progress = useCs2BenchStore((s) => s.progress);
  const percent = useCs2BenchStore((s) => s.percent);
  const cancelling = useCs2BenchStore((s) => s.cancelling);
  const cancel = useCs2BenchStore((s) => s.cancel);
  const step =
    progress?.stage && progress.round > 0
      ? t("running.step", {
          stage: t(`running.stage.${progress.stage}`),
          round: progress.round,
          total: progress.totalRounds,
        })
      : null;
  return (
    <div className="flex flex-col gap-3 px-4 py-4">
      <div className="flex items-center gap-3">
        <Spinner className="text-primary" />
        <div className="min-w-0 flex-1" role="status" aria-live="polite">
          {progress?.phase === "closeManually" ? (
            <StatusMessage tone="warning">{progress.message}</StatusMessage>
          ) : (
            <p className="text-sm font-medium">{progress?.message ?? t("running.starting")}</p>
          )}
          {step ? <p className="text-xs text-muted-foreground">{step}</p> : null}
          {progress?.needsFocus && <StatusMessage tone="warning">{t("running.needsFocus")}</StatusMessage>}
        </div>
        <Button variant="outline" disabled={cancelling} onClick={cancel}>
          {cancelling ? t("running.cancelling") : t("common:actions.cancel")}
        </Button>
      </div>
      <OperationTrack name={t("running.progress")} percent={percent} />
      {!progress?.needsFocus && <p className="text-sm text-muted-foreground">{t("running.hint")}</p>}
    </div>
  );
}
