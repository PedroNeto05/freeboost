import { useId, useState } from "react";
import { useTranslation } from "react-i18next";

import { RadioGroupItem } from "@/components/ui/radio-group";
import { Checkbox } from "@/components/ui/checkbox";
import type { AutomaticUninstallOptions, InstalledProgram } from "@/lib/types";
import { cn } from "@/lib/utils";

export type UninstallMode = "normal" | "complete" | "automatic";

const DEFAULT_OPTIONS: AutomaticUninstallOptions = { removeLeftovers: true, removeData: false };

export function useUninstallMode(open: boolean) {
  const [mode, setMode] = useState<UninstallMode>("normal");
  const [options, setOptions] = useState(DEFAULT_OPTIONS);
  const [wasOpen, setWasOpen] = useState(open);
  if (wasOpen !== open) {
    setWasOpen(open);
    if (open) {
      setMode("normal");
      setOptions(DEFAULT_OPTIONS);
    }
  }
  return { mode, setMode, options, setOptions };
}

function CleanupOption({
  name,
  checked,
  disabled,
  onChange,
}: {
  name: keyof AutomaticUninstallOptions;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}) {
  const { t } = useTranslation("apps");
  const description = useId();
  return (
    <label className="flex items-start gap-3 text-sm has-disabled:opacity-65">
      <Checkbox
        className="mt-0.5"
        checked={checked}
        disabled={disabled}
        aria-label={t(`programs.automatic.${name}.label`)}
        aria-describedby={description}
        onCheckedChange={(value) => onChange(value === true)}
      />
      <span>
        <span className="block font-medium">{t(`programs.automatic.${name}.label`)}</span>
        <span id={description} className="block text-muted-foreground">
          {t(`programs.automatic.${name}.hint`)}
        </span>
      </span>
    </label>
  );
}

export function AutomaticOptions({
  programs,
  options,
  onChange,
}: {
  programs: readonly InstalledProgram[];
  options: AutomaticUninstallOptions;
  onChange: (options: AutomaticUninstallOptions) => void;
}) {
  const { t } = useTranslation("apps");
  const blocked = programs.filter((p) => p.completeBlocked != null).map((p) => p.name);
  return (
    <div className="grid gap-3 text-sm text-muted-foreground">
      <div className="grid gap-2 px-3 text-foreground">
        <CleanupOption
          name="removeLeftovers"
          checked={options.removeLeftovers}
          onChange={(removeLeftovers) =>
            onChange({ removeLeftovers, removeData: removeLeftovers && options.removeData })
          }
        />
        <CleanupOption
          name="removeData"
          checked={options.removeData}
          disabled={!options.removeLeftovers}
          onChange={(removeData) => onChange({ ...options, removeData })}
        />
      </div>
      <div className="grid gap-1 break-words">
        {blocked.length ? <p>{t("programs.automatic.blocked", { names: blocked.join(", ") })}</p> : null}
        <p>{t("programs.automatic.recovery")}</p>
      </div>
    </div>
  );
}

/** Uma escolha do diálogo de desinstalação: título e uma frase curta opcional. */
export function ModeOption({ mode, hint, disabled }: { mode: UninstallMode; hint?: string; disabled?: boolean }) {
  const { t } = useTranslation("apps");
  const id = useId();
  return (
    <label
      htmlFor={id}
      className={cn(
        "flex items-start gap-3 rounded-lg border p-3 text-left text-sm has-data-checked:border-primary",
        disabled ? "cursor-not-allowed" : "cursor-pointer hover:bg-muted/40",
      )}
    >
      <RadioGroupItem
        id={id}
        value={mode}
        disabled={disabled}
        aria-labelledby={`${id}-title`}
        aria-describedby={hint ? `${id}-hint` : undefined}
      />
      <span className="min-w-0">
        <span id={`${id}-title`} className="block font-medium">
          {t(`programs.confirm.${mode}`)}
        </span>
        {hint ? (
          <span id={`${id}-hint`} className="block text-muted-foreground">
            {hint}
          </span>
        ) : null}
      </span>
    </label>
  );
}
