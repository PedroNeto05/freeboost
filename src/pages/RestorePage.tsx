import { useTranslation } from "react-i18next";
import { PageShell } from "@/components/layout/page-shell";
import { RefreshRateBackups } from "@/components/restore/refresh-rate-backups";
import { GpuBackups } from "@/components/restore/gpu-backups";
import { BackupsCard } from "@/components/restore/backups-card";
import { RestorePointsCard } from "@/components/restore/restore-points-card";
import { RevertTweaksCard } from "@/components/restore/revert-tweaks-card";

export default function RestorePage() {
  const { t } = useTranslation("restore");
  return (
    <PageShell title={t("title")}>
      <RevertTweaksCard />
      <RestorePointsCard />
      <BackupsCard />
      <RefreshRateBackups />
      <GpuBackups />
    </PageShell>
  );
}
