import { Lock, ShieldCheck } from "lucide-react";
import { memo } from "react";
import { useTranslation } from "react-i18next";

import { formatBytes } from "@/lib/format";
import { SettingsRow } from "@/components/layout/settings-row";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import type { InstalledProgram } from "@/lib/types";
import { programUsageLabel, type UsageTone } from "@/lib/usage";
import { cn } from "@/lib/utils";
import { isSelectable } from "@/stores/uninstall-batch";

const TONE: Record<UsageTone, string> = {
  stale: "font-medium text-warning",
  recent: "font-medium text-success",
  neutral: "text-muted-foreground",
};

interface ProgramRowProps {
  program: InstalledProgram;
  checked: boolean;
  disabled: boolean;
  /** O desinstalador deste programa ainda está aberto. */
  uninstalling: boolean;
  onToggle: (id: string) => void;
  onUninstall: (program: InstalledProgram) => void;
}

export const ProgramRow = memo(function ProgramRow(props: ProgramRowProps) {
  const { program, checked, disabled, uninstalling, onToggle, onUninstall } = props;
  // useTranslation também re-renderiza a linha (memo) quando o idioma muda, refazendo o rótulo de uso.
  const { t } = useTranslation("apps");
  const usage = programUsageLabel(program);
  const details = [
    program.publisher || t("unknownPublisher"),
    program.version,
    program.sizeBytes ? formatBytes(program.sizeBytes) : null,
  ].filter(Boolean);

  return (
    <SettingsRow
      className="min-h-14 py-2.5"
      muted={program.protected || program.kind !== "app"}
      leading={
        <Checkbox
          checked={checked}
          disabled={disabled || !isSelectable(program)}
          onCheckedChange={() => onToggle(program.id)}
          aria-label={t("programs.batch.select", { name: program.name })}
        />
      }
      title={program.name}
      description={details.join(" · ")}
      meta={<span className={cn(TONE[usage.tone])}>{usage.text}</span>}
      control={
        program.protected ? (
          <span className="inline-flex w-24 items-center justify-center gap-1 text-xs text-muted-foreground">
            <ShieldCheck className="size-3.5" />
            {t("programs.protected")}
          </span>
        ) : !program.canUninstall ? (
          <span
            className="inline-flex w-24 items-center justify-center gap-1 text-xs text-muted-foreground"
            title={t("programs.notRemovableHint")}
          >
            <Lock className="size-3.5" />
            {t("programs.notRemovable")}
          </span>
        ) : (
          <Button
            variant="outline"
            className="w-24"
            disabled={disabled || uninstalling}
            onClick={() => onUninstall(program)}
          >
            {t("programs.uninstall")}
          </Button>
        )
      }
    />
  );
});
