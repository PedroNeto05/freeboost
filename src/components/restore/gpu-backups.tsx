import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { GpuRevertButton, useChangeText } from "@/components/games/graphics-driver-apply";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { errorMessage } from "@/lib/format";
import { GPU_SETTINGS_KEY, queries } from "@/lib/queries";

export function GpuBackups() {
  const { t } = useTranslation("graphicsDriver");
  const queryClient = useQueryClient();
  const changeText = useChangeText();
  const { data, error } = useQuery(queries.gpuBackups);
  if (!error && !data?.length) return null;

  return (
    <Section title={t("apply.backups")}>
      <SettingsRow
        title={data?.map((card) => card.name).join(" · ") ?? t("apply.readFailed")}
        description={error ? errorMessage(error) : data?.flatMap((card) => card.changes.map(changeText)).join(" · ")}
        control={<GpuRevertButton after={() => void queryClient.resetQueries({ queryKey: GPU_SETTINGS_KEY })} />}
      />
    </Section>
  );
}
