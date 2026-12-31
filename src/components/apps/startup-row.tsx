import { memo } from "react";
import { useTranslation } from "react-i18next";

import { SettingsRow } from "@/components/layout/settings-row";
import { Switch } from "@/components/ui/switch";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import type { StartupItem } from "@/lib/types";

interface StartupRowProps {
  item: StartupItem;
  /** Alteração deste item em andamento. */
  busy: boolean;
  onToggle: (id: string, enabled: boolean) => void;
}

/** Motivo de o switch estar travado (anti-cheat/Steam ou política), se houver: chaves em `apps:startup.lock`. */
function lockReason(
  item: StartupItem,
): { note: "protected" | "policy"; label: "protectedLabel" | "policyLabel" } | undefined {
  if (item.protected) return { note: "protected", label: "protectedLabel" };
  if (item.managedByPolicy) return { note: "policy", label: "policyLabel" };
  return undefined;
}

export const StartupRow = memo(function StartupRow({ item, busy, onToggle }: StartupRowProps) {
  const { t } = useTranslation(["apps", "common"]);
  const id = `startup-${item.id}`;
  const lock = lockReason(item);
  return (
    <SettingsRow
      htmlFor={lock ? undefined : id}
      title={item.name}
      titleAddon={<span className="text-xs font-normal text-muted-foreground">{item.location}</span>}
      description={
        <Tooltip>
          <TooltipTrigger asChild>
            <span className="block truncate font-mono text-xs">{item.command}</span>
          </TooltipTrigger>
          <TooltipContent side="top" align="start" className="max-w-xl font-mono break-all">
            {item.command}
          </TooltipContent>
        </Tooltip>
      }
      extra={lock ? <span className="text-muted-foreground">{t(`startup.lock.${lock.note}`)}</span> : undefined}
      meta={item.enabled ? t("common:status.enabled") : t("common:status.disabled")}
      control={
        <Switch
          id={id}
          checked={item.enabled}
          disabled={lock !== undefined || busy}
          onCheckedChange={(checked) => onToggle(item.id, checked)}
          aria-label={
            lock ? t("startup.lock.ariaLabel", { name: item.name, reason: t(`startup.lock.${lock.label}`) }) : undefined
          }
        />
      }
    />
  );
});
