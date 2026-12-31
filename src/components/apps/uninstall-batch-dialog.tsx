import { useState } from "react";
import { useTranslation } from "react-i18next";

import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { StatusMessage } from "@/components/layout/status-message";
import { RadioGroup } from "@/components/ui/radio-group";
import type { InstalledProgram } from "@/lib/types";
import { useUninstallBatch } from "@/stores/uninstall-batch";
import { AutomaticOptions, ModeOption, type UninstallMode, useUninstallMode } from "./uninstall-mode-option";

const close = () => useUninstallBatch.setState({ confirming: false });

/** Confirmação do lote (dois ou mais marcados). Volta em Normal a cada abertura. */
export function UninstallBatchDialog({ programs }: { programs: readonly InstalledProgram[] }) {
  const { t } = useTranslation("apps");
  const start = useUninstallBatch((s) => s.start);
  const open = useUninstallBatch((s) => s.confirming) && programs.length > 1;
  // Ao fechar, o diálogo ainda está na animação: nada nele muda. A lista fica a última (a seleção já esvaziou)
  // e o modo só volta para Normal na próxima abertura.
  const [shown, setShown] = useState(programs);
  if (open && shown !== programs) setShown(programs);
  const { mode, setMode, options, setOptions } = useUninstallMode(open);
  const blocked = shown.filter((p) => p.completeBlocked != null);
  const allBlocked = blocked.length === shown.length;

  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(value) => !value && close()}
      title={t("programs.batch.confirm.title", { count: shown.length })}
      description={t(mode === "automatic" ? "programs.automatic.closeApps" : "programs.batch.confirm.description")}
      confirmLabel={t("programs.uninstall")}
      variant="destructive"
      className="max-h-[calc(100svh-2rem)] overflow-y-auto"
      onConfirm={() => {
        start(
          shown.map((p) => ({
            id: p.id,
            name: p.name,
            complete: mode === "complete" && p.completeBlocked == null,
            ...(mode === "automatic" && { automatic: options }),
          })),
        );
        close();
      }}
    >
      <ul
        aria-label={t("programs.batch.confirm.listLabel")}
        className="max-h-32 overflow-y-auto rounded-lg border px-3 py-2 text-sm break-words"
      >
        {shown.map((p) => (
          <li key={p.id}>{p.name}</li>
        ))}
      </ul>
      {shown.some((p) => p.kind === "runtime") ? (
        <StatusMessage tone="warning">{t("programs.confirm.runtimeWarning")}</StatusMessage>
      ) : null}
      {shown.some((p) => p.kind === "driver") ? (
        <StatusMessage tone="warning">{t("programs.confirm.driverWarning")}</StatusMessage>
      ) : null}
      <RadioGroup
        value={mode}
        onValueChange={(v) => setMode(v as UninstallMode)}
        aria-label={t("programs.confirm.modeLabel")}
      >
        <ModeOption mode="normal" hint={t("programs.confirm.normalHint")} />
        <ModeOption
          mode="complete"
          hint={allBlocked ? t("programs.batch.confirm.allBlocked") : t("programs.confirm.completeHint")}
          disabled={allBlocked}
        />
        <ModeOption mode="automatic" />
      </RadioGroup>
      {mode === "automatic" ? <AutomaticOptions programs={shown} options={options} onChange={setOptions} /> : null}
      {mode === "complete" && blocked.length > 0 ? (
        <p className="max-h-20 overflow-y-auto text-sm break-words text-muted-foreground">
          {t("programs.batch.confirm.normalFallback", { names: blocked.map((p) => p.name).join(", ") })}
        </p>
      ) : null}
    </ConfirmDialog>
  );
}
