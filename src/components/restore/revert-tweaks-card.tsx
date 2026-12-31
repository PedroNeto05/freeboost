import { useIsMutating, useMutation, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";

import { errorMessage } from "@/lib/format";
import { Section } from "@/components/layout/section";
import { SettingsRow } from "@/components/layout/settings-row";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { GPU_SETTINGS_KEY, invalidate, REVERT_ALL_MUTATION_KEY } from "@/lib/queries";

const revertFilter = { mutationKey: REVERT_ALL_MUTATION_KEY, exact: true };

/** Linha "Reverter todas as otimizações" com confirmação (usada em Restauração e Configurações). */
export function RevertAllRow() {
  const { t } = useTranslation("restore");
  const queryClient = useQueryClient();
  const reverting = useIsMutating(revertFilter) > 0;
  const revert = useMutation({
    mutationKey: REVERT_ALL_MUTATION_KEY,
    mutationFn: () => api.revertAllTweaks(),
    onSuccess: (result) => {
      if (!result.ok) toast.error(t("revert.toast.failedAll"), { description: result.message });
      else if (result.pending > 0) toast.warning(t("revert.toast.pendingStep"), { description: result.message });
      else if (result.reverted === 0)
        toast.info(t("revert.toast.nothing"), { description: result.message || undefined });
      else toast.success(t("revert.toast.done"), { description: result.message });
    },
    onError: (error) => toast.error(t("revert.toast.failed"), { description: errorMessage(error) }),
    // Reverter pode mudar o HVCI (aviso de Integridade de Memória do FACEIT/Vanguard e item da tela Hardware).
    onSettled: () => {
      // "Revert all" also restores the AMD driver settings: forget the old readings.
      void queryClient.resetQueries({ queryKey: GPU_SETTINGS_KEY });
      return invalidate("tweaks", "anticheat", "hardware", "gpuBackups");
    },
  });

  return (
    <SettingsRow
      title={t("revert.title")}
      description={t("revert.description")}
      control={
        <ConfirmDialog
          trigger={
            <Button variant="destructive" disabled={reverting}>
              {reverting ? <Spinner aria-label={t("revert.revertingLabel")} /> : null}
              {reverting ? t("revert.reverting") : t("revert.button")}
            </Button>
          }
          title={t("revert.dialog.title")}
          description={t("revert.dialog.description")}
          confirmLabel={t("revert.button")}
          variant="destructive"
          disabled={reverting}
          onConfirm={() => {
            if (queryClient.isMutating(revertFilter) === 0) revert.mutate();
          }}
        />
      }
    />
  );
}

export function RevertTweaksCard() {
  const { t } = useTranslation("restore");
  return (
    <Section title={t("revert.sectionTitle")}>
      <RevertAllRow />
    </Section>
  );
}
