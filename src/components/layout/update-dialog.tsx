import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Trans, useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { OperationTrack } from "@/components/layout/operation-progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import { SCROLLBAR_HIDE_DELAY } from "@/lib/scrollbars";
import { Spinner } from "@/components/ui/spinner";
import { useLanguage } from "@/lib/language";
import { queries } from "@/lib/queries";
import { localizedNotes } from "@/lib/release-notes";
import { useUpdateBlockReason, useUpdater } from "@/stores/updater";
import { StatusMessage } from "@/components/layout/status-message";

/**
 * Diálogo de atualização. Abre sozinho uma vez, quando a checagem da abertura encontra uma Release
 * nova; depois disso só pelo botão "Atualizar" (sidebar / Configurações). Com benchmark do CS2 rodando
 * ou pendente, ou durante reparo do Windows, o diálogo automático espera e a instalação fica bloqueada.
 */
export function UpdateDialog() {
  const { t } = useTranslation(["layout", "common"]);
  const language = useLanguage();
  const { data: update } = useQuery(queries.update);
  const { data: isAdmin } = useQuery(queries.isAdmin);
  const { dialogOpen, phase, progress, error, promptOnce, setDialogOpen, install } = useUpdater();
  const blocked = useUpdateBlockReason();
  const busy = phase === "downloading" || phase === "installing";

  useEffect(() => {
    if (update && !blocked) promptOnce();
  }, [update, blocked, promptOnce]);

  if (!update) return null;

  const downloading = phase === "downloading";
  const downloadPercent = downloading ? progress : null;
  const progressLabel = t(downloading ? "update.dialog.downloading" : "update.dialog.installing");
  // As notas trazem inglês e português (CHANGELOG.md); mostra só a metade do idioma atual.
  const notes = localizedNotes(update.body, language);

  return (
    <Dialog open={dialogOpen} onOpenChange={setDialogOpen}>
      <DialogContent showCloseButton={!busy} className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{t("update.dialog.title")}</DialogTitle>
          <DialogDescription>
            <Trans
              t={t}
              i18nKey="update.dialog.description"
              values={{ version: update.version, current: update.currentVersion }}
              components={{ version: <span className="text-foreground" /> }}
            />
          </DialogDescription>
        </DialogHeader>

        {notes ? (
          <div className="grid gap-1.5">
            <p className="text-xs font-medium text-muted-foreground">{t("update.dialog.whatsNew")}</p>
            {/* max-h no viewport (no Root a altura fica indefinida e a rolagem não ativa). */}
            <ScrollArea
              type="scroll"
              scrollHideDelay={SCROLLBAR_HIDE_DELAY}
              className="rounded-lg border bg-muted/30 [&>[data-slot=scroll-area-viewport]]:max-h-48"
            >
              <p className="px-3 py-2 text-xs leading-relaxed break-words whitespace-pre-wrap text-muted-foreground">
                {notes}
              </p>
            </ScrollArea>
          </div>
        ) : null}

        {busy ? (
          <div className="grid gap-2">
            <OperationTrack name={progressLabel} percent={downloadPercent} />
            <p className="flex items-center gap-2 text-xs text-muted-foreground tabular-nums">
              {downloadPercent == null ? <Spinner aria-hidden="true" /> : null}
              <span role="status" className={downloadPercent == null ? undefined : "sr-only"}>
                {progressLabel}
              </span>
              {downloadPercent == null ? null : t("update.dialog.downloadingProgress", { progress: downloadPercent })}
            </p>
          </div>
        ) : null}

        {phase === "error" ? (
          <StatusMessage role="alert" tone="error">
            {t("update.dialog.failed", { error: error ?? "" })}
          </StatusMessage>
        ) : null}

        {!busy && blocked ? <StatusMessage tone="warning">{t(`update.${blocked}`)}.</StatusMessage> : null}

        {!busy && isAdmin === false ? (
          <p className="text-xs text-muted-foreground">{t("update.dialog.adminHint")}</p>
        ) : null}

        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={() => setDialogOpen(false)}>
            {t("common:actions.notNow")}
          </Button>
          <Button disabled={busy || blocked !== null} onClick={() => void install(update)}>
            {phase === "error" ? t("common:actions.retry") : t("update.dialog.updateNow")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
