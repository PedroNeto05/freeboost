import { LoaderCircle } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { OperationProgress } from "@/components/layout/operation-progress";

import { StatusMessage } from "@/components/layout/status-message";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { formatBytes, formatNumber } from "@/lib/format";
import type { Leftover } from "@/lib/types";
import { useLeftoversStore } from "@/stores/leftovers";
import { useUninstallBatch } from "@/stores/uninstall-batch";

/** Só a lista rola: título e botões ficam sempre à vista. */
const LIST = "-mx-4 min-h-0 overflow-y-auto border-y";

function PathText({ path }: { path: string }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <p className="truncate font-mono text-xs">{path}</p>
      </TooltipTrigger>
      <TooltipContent side="top" align="start" className="max-w-xl font-mono break-all">
        {path}
      </TooltipContent>
    </Tooltip>
  );
}

function LeftoverRow({ item, checked, disabled }: { item: Leftover; checked: boolean; disabled: boolean }) {
  const { t } = useTranslation("apps");
  const toggle = useLeftoversStore((s) => s.toggle);
  return (
    <label className="grid cursor-pointer grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-4 px-4 py-2 transition-colors hover:bg-muted/40">
      <Checkbox
        checked={checked}
        disabled={disabled || item.needsAdmin}
        onCheckedChange={() => toggle(item.id)}
        aria-label={t("leftovers.select", { path: item.path })}
      />
      <div className="min-w-0">
        <PathText path={item.path} />
        <p className="text-[13px] break-words text-muted-foreground">
          {t(`leftovers.kind.${item.kind}`)}
          {item.needsAdmin ? ` · ${t("leftovers.needsAdmin")}` : null}
          {item.personal ? <span className="font-medium text-warning"> · {t("leftovers.personal")}</span> : null}
        </p>
      </div>
      <span className="text-right text-xs tabular-nums">
        {item.sizeBytes == null ? "—" : formatBytes(item.sizeBytes)}
      </span>
    </label>
  );
}

function Review() {
  const { t } = useTranslation(["apps", "common"]);
  const { phase, review, selected, remove, close } = useLeftoversStore();
  if (!review) return null;
  const removing = phase === "removing";
  const total = review.items.reduce((sum, i) => sum + (selected.has(i.id) ? (i.sizeBytes ?? 0) : 0), 0);
  return (
    <>
      <DialogHeader>
        <DialogTitle className="pr-8 leading-snug break-words">
          {t("leftovers.title", { name: review.program })}
        </DialogTitle>
      </DialogHeader>
      <ul aria-label={t("leftovers.listLabel")} className={`${LIST} divide-y`}>
        {review.items.map((item) => (
          <li key={item.id}>
            <LeftoverRow item={item} checked={selected.has(item.id)} disabled={removing} />
          </li>
        ))}
      </ul>
      <div className="min-w-0 space-y-2">
        <OperationProgress only={["leftoversRemove"]} />
        <DialogFooter className="sm:items-center">
          <p className="text-sm text-muted-foreground tabular-nums sm:mr-auto">
            {t("leftovers.total", { size: formatBytes(total) })}
          </p>
          <Button variant="outline" disabled={removing} onClick={close}>
            {t("leftovers.keepAll")}
          </Button>
          <Button variant="destructive" disabled={removing || selected.size === 0} onClick={() => void remove()}>
            {removing ? <LoaderCircle className="animate-spin" /> : null}
            {removing
              ? t("leftovers.removing")
              : t("leftovers.remove", { count: selected.size, items: formatNumber(selected.size) })}
          </Button>
        </DialogFooter>
      </div>
    </>
  );
}

function ResultGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="px-4 py-3">
      <h3 className="mb-1 text-sm font-medium">{title}</h3>
      <ul className="flex flex-col gap-1.5">{children}</ul>
    </section>
  );
}

function Result() {
  const { t } = useTranslation(["apps", "common"]);
  const { program, result, review, close } = useLeftoversStore();
  if (!result) return null;
  const { removed, kept, recycledBytes } = result;
  const registry = new Set(review?.items.filter((i) => i.kind === "registry").map((i) => i.path));
  const notes = [
    recycledBytes > 0 ? t("leftovers.done.recycled", { size: formatBytes(recycledBytes) }) : null,
    removed.some((path) => registry.has(path)) ? t("leftovers.done.backup") : null,
  ].filter(Boolean);
  return (
    <>
      <DialogHeader>
        <DialogTitle className="pr-8 leading-snug break-words">
          {t("leftovers.title", { name: program?.name ?? "" })}
        </DialogTitle>
        <DialogDescription asChild>
          <div>
            <StatusMessage tone={kept.length > 0 ? "warning" : "success"}>
              {t("leftovers.done.removed", { count: removed.length, items: formatNumber(removed.length) })}
              {notes.length > 0 ? ` ${notes.join(" ")}` : null}
            </StatusMessage>
          </div>
        </DialogDescription>
      </DialogHeader>
      <div className={`${LIST} divide-y`}>
        {kept.length > 0 ? (
          <ResultGroup title={t("leftovers.done.keptTitle")}>
            {kept.map((k) => (
              <li key={k.path} className="min-w-0">
                <PathText path={k.path} />
                <p className="text-[13px] text-muted-foreground">{t(`leftovers.reason.${k.reason}`)}</p>
              </li>
            ))}
          </ResultGroup>
        ) : null}
        {removed.length > 0 ? (
          <ResultGroup title={t("leftovers.done.removedTitle")}>
            {removed.map((path) => (
              <li key={path} className="min-w-0">
                <PathText path={path} />
              </li>
            ))}
          </ResultGroup>
        ) : null}
      </div>
      <DialogFooter>
        <Button onClick={close}>{t("common:actions.close")}</Button>
      </DialogFooter>
    </>
  );
}

/** Revisão dos restos da desinstalação completa. Montada no App: aparece em qualquer tela. */
export function LeftoversDialog() {
  const phase = useLeftoversStore((s) => s.phase);
  const close = useLeftoversStore((s) => s.close);
  // Nunca por cima de um desinstalador aberto (a revisão espera).
  const uninstalling = useUninstallBatch((s) => s.run !== null || s.single.size > 0);
  const open = !uninstalling && (phase === "review" || phase === "removing" || phase === "done");
  return (
    <Dialog open={open} onOpenChange={(value) => !value && close()}>
      <DialogContent
        showCloseButton={phase !== "removing"}
        // Um clique fora não descarta a revisão sem querer.
        onInteractOutside={(e) => e.preventDefault()}
        className="max-h-[calc(100svh-4rem)] grid-rows-[auto_minmax(0,1fr)_auto] sm:max-w-2xl"
        {...(phase !== "done" && { "aria-describedby": undefined })}
      >
        {phase === "done" ? <Result /> : <Review />}
      </DialogContent>
    </Dialog>
  );
}
