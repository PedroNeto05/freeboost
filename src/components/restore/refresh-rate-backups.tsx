import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { RefreshRateButtons } from "@/components/hardware/refresh-rate";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { queries } from "@/lib/queries";

export function RefreshRateBackups() {
  const { t } = useTranslation("hardware");
  const { data } = useQuery(queries.hardware);
  const backups = (data?.checks ?? []).flatMap((check) => {
    const actions = check.refreshActions?.filter((action) => action.restore);
    return actions?.length ? [{ check, actions }] : [];
  });
  if (backups.length === 0) return null;

  return (
    <Section title={t("refresh.backups")}>
      {backups.map(({ check, actions }) => (
        <SettingsRow
          key={check.id}
          title={check.title}
          description={check.current ?? undefined}
          control={<RefreshRateButtons actions={actions} />}
        />
      ))}
    </Section>
  );
}
