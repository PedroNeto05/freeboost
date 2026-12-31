import { memo } from "react";
import { useTranslation } from "react-i18next";

import { SettingsRow } from "@/components/layout/settings-row";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { formatBytes } from "@/lib/format";
import type { MemoryApp } from "@/lib/types";

interface MemoryAppRowProps {
  app: MemoryApp;
  selected: boolean;
  disabled: boolean;
  onToggle: (id: string, selected: boolean) => void;
  onForce: (app: MemoryApp) => void;
}

/** Dá para pedir que feche: tem janela, ou já recebeu o pedido (e pode ter ido para a bandeja). */
export const canAsk = (app: MemoryApp) => app.hasWindow || app.stillOpen;

/** Um app aberto: caixa, nome, processos e memória. "Forçar fechamento" só quando o pedido normal não basta. */
export const MemoryAppRow = memo(function MemoryAppRow({
  app,
  selected,
  disabled,
  onToggle,
  onForce,
}: MemoryAppRowProps) {
  const { t } = useTranslation("cleanup");
  const checkboxId = `memory-app-${app.id}`;
  const forceable = app.stillOpen || !app.hasWindow;
  const askable = canAsk(app);

  return (
    <SettingsRow
      // Com o botão na linha, só a caixa e o nome marcam.
      clickable={!forceable}
      htmlFor={checkboxId}
      // A linha do nome tem a altura da caixa e do selo: os três ficam centralizados entre si.
      className="[&_[data-slot=item-title]]:min-h-5"
      leading={
        <Checkbox
          id={checkboxId}
          // Desfaz o respiro de cima que a linha dá ao elemento da esquerda.
          className="-mt-0.5"
          checked={selected && askable}
          disabled={disabled || !askable}
          onCheckedChange={(checked) => onToggle(app.id, checked === true)}
        />
      }
      title={app.name}
      titleAddon={app.stillOpen ? <Badge variant="secondary">{t("memory.apps.stillOpen")}</Badge> : null}
      description={
        <>
          {t("memory.apps.processes", { count: app.processCount })}
          {app.hasWindow ? null : ` · ${t(app.stillOpen ? "memory.apps.background" : "memory.apps.noWindow")}`}
        </>
      }
      meta={<span className="text-foreground">{formatBytes(app.sizeBytes)}</span>}
      control={
        forceable ? (
          <Button variant="outline" disabled={disabled} onClick={() => onForce(app)}>
            {t("memory.apps.force")}
          </Button>
        ) : null
      }
    />
  );
});
