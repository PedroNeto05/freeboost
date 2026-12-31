import { useMutation, useQuery } from "@tanstack/react-query";
import { type ReactNode, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage } from "@/lib/format";
import { ErrorState } from "@/components/layout/query-states";
import { Section, SettingsGroup } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { Button } from "@/components/ui/button";
import { useRelaunchAsAdmin } from "@/hooks/use-relaunch-as-admin";
import { api } from "@/lib/api";
import { queries } from "@/lib/queries";
import { CreateRestorePointDialog } from "./create-restore-point-dialog";

const ROW = "min-h-12 py-2.5";

export function RestorePointsCard() {
  const { t } = useTranslation("restore");
  const pointsQuery = useQuery(queries.restorePoints);
  const adminQuery = useQuery(queries.isAdmin);

  const points = useMemo(
    () => (pointsQuery.data ? [...pointsQuery.data].sort((a, b) => b.sequence - a.sequence) : undefined),
    [pointsQuery.data],
  );

  const openUi = useMutation({
    mutationFn: () => api.restoreOpenSystemUi(),
    onError: (error) =>
      toast.error(t("points.openUiFailed"), {
        description: errorMessage(error),
      }),
  });

  const relaunch = useRelaunchAsAdmin(t("points.relaunchFailed"));

  let list: ReactNode = null;
  if (points && points.length > 0) {
    list = (
      <SettingsGroup className="max-h-80 overflow-y-auto">
        {points.map((p) => (
          <SettingsRow key={p.sequence} className={ROW} title={p.description} meta={p.createdAt} />
        ))}
      </SettingsGroup>
    );
  } else if (points && adminQuery.data === false) {
    list = (
      <SettingsGroup>
        <SettingsRow
          title={t("points.needsAdmin.title")}
          description={t("points.needsAdmin.description")}
          control={
            <Button
              variant="outline"
              onClick={() => relaunch.mutate()}
              disabled={relaunch.isPending || relaunch.blocked}
            >
              {t("points.needsAdmin.relaunch")}
            </Button>
          }
        />
      </SettingsGroup>
    );
  } else if (points && !adminQuery.isPending) {
    // Sem saber se é admin, "nenhum ponto" poderia ser falso (o Windows só lista para administrador).
    list = (
      <SettingsGroup>
        <SettingsRow muted title={t("points.empty.title")} description={t("points.empty.description")} />
      </SettingsGroup>
    );
  } else if (pointsQuery.isError) {
    list = (
      <SettingsGroup>
        <ErrorState error={pointsQuery.error} onRetry={() => void pointsQuery.refetch()} />
      </SettingsGroup>
    );
  }

  return (
    <Section grouped={false} title={t("points.title")} actions={<CreateRestorePointDialog />}>
      {list}
      <SettingsGroup>
        <SettingsRow
          title={t("points.goBack.title")}
          control={
            <Button variant="outline" onClick={() => openUi.mutate()} disabled={openUi.isPending}>
              {t("points.goBack.button")}
            </Button>
          }
        />
      </SettingsGroup>
    </Section>
  );
}
