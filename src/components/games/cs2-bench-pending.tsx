import { Trans, useTranslation } from "react-i18next";

import { useDiscardBench, useRestartNow } from "@/components/games/cs2-bench-actions";
import { StatusMessage } from "@/components/layout/status-message";
import { Button } from "@/components/ui/button";
import { useRepairRunning } from "@/lib/queries";
import type { Cs2BenchStatus } from "@/lib/types";

/** Benchmark parado no meio: continuar, reiniciar o PC ou cancelar. */
export function PendingBench({
  pending,
  onContinue,
}: {
  pending: NonNullable<Cs2BenchStatus["pending"]>;
  onContinue: () => void;
}) {
  const { t } = useTranslation(["cs2bench", "common", "repair"]);
  const repairRunning = useRepairRunning();
  const restart = useRestartNow();
  const discard = useDiscardBench();
  // O backend compara o boot atual com o do pedido de reinício: o PC ainda não reiniciou.
  const needsRestart = pending.stage === "awaitingRestart" && !pending.restartDone;
  // Interrompido no meio (antes ou aplicando): não há "depois" para medir, só cancelar.
  const interrupted = pending.stage === "before" || pending.stage === "applying";

  return (
    <div className="flex flex-col gap-3 px-4 py-4">
      <p className="text-sm">
        <Trans
          t={t}
          i18nKey={
            interrupted
              ? pending.stage === "applying"
                ? "pending.interruptedApplying"
                : "pending.interrupted"
              : needsRestart
                ? "pending.waitingRestart"
                : "pending.waiting"
          }
          values={{ profile: pending.profileName }}
          components={{ name: <span className="font-medium" /> }}
        />
      </p>
      {needsRestart && repairRunning ? (
        <StatusMessage tone="warning">{t("repair:result.restartBlocked")}</StatusMessage>
      ) : null}
      <div className="flex gap-2">
        {needsRestart ? (
          <Button disabled={restart.isPending || repairRunning} onClick={() => restart.mutate()}>
            {t("pending.restartNow")}
          </Button>
        ) : interrupted ? null : (
          <Button onClick={onContinue}>{t("common:actions.continue")}</Button>
        )}
        <Button variant="outline" disabled={discard.isPending} onClick={() => discard.mutate()}>
          {t("pending.cancelBench")}
        </Button>
      </div>
    </div>
  );
}
