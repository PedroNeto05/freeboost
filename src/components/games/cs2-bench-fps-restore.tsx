import { useMutation } from "@tanstack/react-query";
import { TriangleAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { StatusMessage } from "@/components/layout/status-message";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";
import type { Cs2BenchStatus } from "@/lib/types";

/** `fps_max` que o mapa zerou e ainda não voltou: o aviso, ou o problema com o valor original. */
export function FpsRestoreNotice({
  status,
}: {
  status: Pick<Cs2BenchStatus, "fpsRestorePending" | "fpsRestoreProblems">;
}) {
  const { t } = useTranslation("cs2bench");
  const discardFps = useMutation({
    mutationFn: api.cs2benchDiscardFpsRestore,
    onSuccess: (r) => toast(r.message),
    onError: (error) => toast.error(i18n.t("cs2bench:toast.discardFpsFailed"), { description: errorMessage(error) }),
    onSettled: () => invalidate("cs2bench"),
  });

  if (status.fpsRestoreProblems.length === 0) {
    return status.fpsRestorePending ? (
      <StatusMessage tone="warning" className="mx-4 my-3">
        {t("fps.pendingNote")}
      </StatusMessage>
    ) : null;
  }
  return (
    <div className="flex flex-col gap-2 px-4 py-4">
      <p className="flex items-center gap-2 text-sm font-medium text-warning">
        <TriangleAlert className="size-4" />
        {t("fps.problemTitle")}
      </p>
      {status.fpsRestoreProblems.map((p) => (
        <div key={p.reason + (p.backupPath ?? "")} className="flex flex-col gap-1 text-xs text-muted-foreground">
          <p>{t("fps.reason", { reason: p.reason })}</p>
          <p>{p.fpsMaxOriginal !== null ? t("fps.originalValue", { value: p.fpsMaxOriginal }) : t("fps.noLine")}</p>
          {p.backupPath ? <p className="break-all select-text">{t("fps.backup", { path: p.backupPath })}</p> : null}
        </div>
      ))}
      <div>
        <Button variant="outline" disabled={discardFps.isPending} onClick={() => discardFps.mutate()}>
          {t("fps.discard")}
        </Button>
      </div>
    </div>
  );
}
