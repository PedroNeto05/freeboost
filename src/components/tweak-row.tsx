import { memo } from "react";
import { useTranslation } from "react-i18next";
import { Lock, ShieldAlert, TriangleAlert } from "lucide-react";
import { InfoPopover } from "@/components/layout/info-popover";
import { SettingsRow } from "@/components/layout/settings-row";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { relevantConflicts } from "@/lib/tweak-meta";
import type { TweakConflict, TweakInfo } from "@/lib/types";
import { cn } from "@/lib/utils";
import { StatusMessage } from "@/components/layout/status-message";
import { ToolRunControl } from "@/components/layout/tool-run-control";

interface TweakRowProps {
  tweak: TweakInfo;
  /** Operação em andamento (aplicando toggle ou executando ação). */
  busy: boolean;
  blocked?: boolean;
  onToggle: (tweak: TweakInfo, enabled: boolean) => void;
  onRun: (tweak: TweakInfo) => void;
}

/** Lista de programas que podem ser afetados (usada no popover, no diálogo de confirmação e em Perfis). */
export function ConflictList({
  conflicts,
  showTrigger = false,
}: {
  conflicts: TweakConflict[];
  showTrigger?: boolean;
}) {
  const { t } = useTranslation("optimizations");
  return (
    <ul className="flex flex-col gap-1.5">
      {conflicts.map((c, i) => (
        <li key={`${c.program}-${c.trigger}-${i}`} className="text-muted-foreground">
          <strong
            className={cn("font-medium", c.severity === "warning" ? "font-medium text-warning" : "text-foreground")}
          >
            {c.program}
          </strong>
          {showTrigger ? (
            <span className="text-muted-foreground">
              {" · "}
              {c.trigger === "enable" ? t("conflicts.onEnable") : t("conflicts.onDisable")}
            </span>
          ) : null}
          {" — "}
          {c.message}
        </li>
      ))}
    </ul>
  );
}

/** "Pode afetar: A, B +N" em texto compacto (âmbar se algum for aviso). */
export function ConflictHint({ conflicts }: { conflicts: TweakConflict[] }) {
  const { t } = useTranslation("optimizations");
  if (conflicts.length === 0) return null;
  const warning = conflicts.some((c) => c.severity === "warning");
  const names = [...new Set(conflicts.map((c) => c.program))];
  const extra = names.length - 2;
  const shown = names.slice(0, 2).join(", ") + (extra > 0 ? ` +${extra}` : "");
  return (
    <span
      title={t("conflicts.mayAffect", { names: names.join(", ") })}
      className={cn(
        "inline-flex min-w-0 items-start gap-1.5",
        warning ? "text-sm text-foreground" : "text-muted-foreground",
      )}
    >
      <TriangleAlert className={cn("mt-0.5 size-3.5 shrink-0", warning && "size-3.5 text-warning")} />
      <span className="min-w-0">{t("conflicts.mayAffect", { names: shown })}</span>
    </span>
  );
}

function DetailsPopover({ tweak }: { tweak: TweakInfo }) {
  const { t } = useTranslation("optimizations");
  return (
    <InfoPopover label={t("row.whatItDoes", { name: tweak.name })}>
      <p className="text-sm font-medium">{tweak.name}</p>
      <p className="leading-relaxed text-muted-foreground">{tweak.details || tweak.description}</p>
      {tweak.requiresRestart || tweak.locked || tweak.anticheatWarning ? (
        <>
          <Separator />
          <div className="flex flex-col gap-1.5 text-muted-foreground">
            {tweak.requiresRestart ? <p>{t("row.needsRestart")}</p> : null}
            {tweak.locked ? (
              <p className="flex gap-2 text-sm text-foreground">
                <Lock className="mt-0.5 size-3.5 shrink-0 text-warning" />
                <span>{t("row.lockedOnThisPc", { reason: tweak.locked })}</span>
              </p>
            ) : null}
            {tweak.anticheatWarning ? (
              <p className="flex gap-2 text-sm text-foreground">
                <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-warning" />
                <span>{tweak.anticheatWarning}</span>
              </p>
            ) : null}
          </div>
        </>
      ) : null}
      {tweak.conflicts?.length ? (
        <>
          <Separator />
          <p className="font-medium">{t("row.mayAffectHere")}</p>
          <ConflictList conflicts={tweak.conflicts} showTrigger={tweak.kind === "toggle"} />
        </>
      ) : null}
    </InfoPopover>
  );
}

/** Uma otimização numa lista agrupada (toggle persistente ou ferramenta). Memoizada. */
export const TweakRow = memo(function TweakRow({ tweak, busy, blocked, onToggle, onRun }: TweakRowProps) {
  const { t } = useTranslation(["optimizations", "common"]);
  const isToggle = tweak.kind === "toggle";
  const on = tweak.applied === true;
  const switchId = `tweak-${tweak.id}`;
  // "Já feito": nada a aplicar neste PC; só o motivo aparece, sem avisos de risco/conflito.
  const done = tweak.alreadyDone;
  // Bloqueado só impede LIGAR: se já estiver ativo, dá para desligar normalmente.
  const locked = isToggle && !on ? tweak.locked : null;
  const conflicts = done || locked ? [] : relevantConflicts(tweak);
  const hasExtra =
    done != null || locked != null || tweak.risk !== "safe" || tweak.requiresRestart || conflicts.length > 0;

  return (
    <SettingsRow
      htmlFor={isToggle ? switchId : undefined}
      title={tweak.name}
      titleAddon={
        <>
          {tweak.recommended ? <Badge variant="recommended">{t("row.recommended")}</Badge> : null}
          <DetailsPopover tweak={tweak} />
        </>
      }
      description={tweak.description}
      extra={
        hasExtra && done ? (
          <StatusMessage tone="success">{done}</StatusMessage>
        ) : locked ? (
          <StatusMessage tone="locked">{locked}</StatusMessage>
        ) : hasExtra ? (
          <>
            {tweak.risk === "dangerous" ? (
              <Badge variant="destructive" className="h-4.5 px-1.5">
                {t("risk.dangerous")}
              </Badge>
            ) : tweak.risk === "caution" ? (
              <span className="text-[13px] font-medium text-warning">{t("risk.caution")}</span>
            ) : null}
            {tweak.requiresRestart ? <span className="text-muted-foreground">{t("row.restartRequired")}</span> : null}
            <ConflictHint conflicts={conflicts} />
          </>
        ) : undefined
      }
      meta={
        isToggle ? (
          <span className="inline-flex w-20 items-center justify-end gap-2">
            {busy ? <Spinner className="size-3.5" /> : null}
            {done
              ? t("row.statusDone")
              : locked
                ? t("row.statusLocked")
                : on
                  ? t("common:status.enabled")
                  : t("common:status.disabled")}
          </span>
        ) : undefined
      }
      control={
        isToggle ? (
          <Switch
            id={switchId}
            checked={on}
            disabled={busy || done != null || locked != null}
            onCheckedChange={(checked) => onToggle(tweak, checked)}
          />
        ) : (
          <ToolRunControl id={tweak.id}>
            <Button
              variant="outline"
              disabled={busy || blocked || done != null}
              onClick={() => onRun(tweak)}
              className="grid"
            >
              <span className={cn("col-start-1 row-start-1", busy && "invisible")} aria-hidden={busy}>
                {t(done ? "row.alreadyDone" : "row.run")}
              </span>
              <span
                className={cn("col-start-1 row-start-1 flex items-center gap-2", !busy && "invisible")}
                aria-hidden={!busy}
              >
                <Spinner aria-hidden="true" />
                {t("row.running")}
              </span>
            </Button>
          </ToolRunControl>
        )
      }
    />
  );
});
