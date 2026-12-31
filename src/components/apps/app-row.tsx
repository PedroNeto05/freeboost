import { memo } from "react";
import { useTranslation } from "react-i18next";

import { SettingsRow } from "@/components/layout/settings-row";
import { Checkbox } from "@/components/ui/checkbox";
import type { AppxApp } from "@/lib/types";
import { lastUsedLabel } from "@/lib/usage";

interface AppRowProps {
  app: AppxApp;
  checked: boolean;
  disabled: boolean;
  onToggle: (id: string) => void;
}

export const AppRow = memo(function AppRow({ app, checked, disabled, onToggle }: AppRowProps) {
  const id = `app-${app.id}`;
  // useTranslation também re-renderiza a linha (memo) quando o idioma muda, refazendo o rótulo de uso.
  const { t } = useTranslation("apps");
  const used = lastUsedLabel(app.lastUsed);
  return (
    <SettingsRow
      clickable
      htmlFor={id}
      className="min-h-14 py-2.5"
      leading={<Checkbox id={id} checked={checked} disabled={disabled} onCheckedChange={() => onToggle(app.id)} />}
      title={app.name}
      description={
        used ? (
          <>
            {app.publisher || t("unknownPublisher")} ·{" "}
            <span className={used.tone === "stale" ? "font-medium text-warning" : undefined}>{used.text}</span>
          </>
        ) : (
          app.publisher || t("unknownPublisher")
        )
      }
      meta={app.recommendedRemove ? t("bloatware.suggested") : undefined}
    />
  );
});
