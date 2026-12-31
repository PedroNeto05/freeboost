import { useIsMutating, useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { ConfirmDialog } from "@/components/layout/confirm-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import { GPU_SETTINGS_KEY, invalidate, queries } from "@/lib/queries";
import type { ActionResult, GpuPlan, GpuSettingChange } from "@/lib/types";

const WRITE_KEY = [...GPU_SETTINGS_KEY, "write"] as const;

/** Apply or revert: only on a click, one at a time. `after` runs whatever the outcome. */
function useDriverWrite<T>(run: (input: T) => Promise<ActionResult>, failed: string, after: () => void) {
  const busy = useIsMutating({ mutationKey: WRITE_KEY }) > 0;
  const { mutate, isPending } = useMutation({
    mutationKey: WRITE_KEY,
    mutationFn: run,
    onSuccess: (result) => (result.ok ? toast.success(result.message) : toast.warning(result.message)),
    onError: (error) => toast.error(failed, { description: errorMessage(error) }),
    onSettled: () => {
      void invalidate("gpuBackups");
      after();
    },
  });
  return { mutate, isPending, busy };
}

export function useChangeText() {
  const { t } = useTranslation("graphicsDriver");
  return ({ setting, from, to }: GpuSettingChange) =>
    t("apply.change", {
      setting: t(`setting.${setting}.title`),
      from: t(from ? "value.on" : "value.off"),
      to: t(to ? "value.on" : "value.off"),
    });
}

export function GpuRevertButton({ after }: { after: () => void }) {
  const { t } = useTranslation("graphicsDriver");
  const { data } = useQuery(queries.gpuBackups);
  const revert = useDriverWrite(api.revertGpuSettings, t("apply.revertFailed"), after);
  // A damaged backup file keeps the button, so the click explains what is wrong.
  return (
    <Button variant="outline" disabled={revert.busy || data?.length === 0} onClick={() => revert.mutate()}>
      {revert.isPending && <Spinner aria-label={t("apply.reverting")} />}
      {t(revert.isPending ? "apply.reverting" : "apply.revert")}
    </Button>
  );
}

export function GpuApplyButton({ plan, after }: { plan: GpuPlan[]; after: () => void }) {
  const { t } = useTranslation("graphicsDriver");
  const changeText = useChangeText();
  const apply = useDriverWrite(api.applyGpuSettings, t("apply.failed"), after);
  return (
    <ConfirmDialog
      trigger={
        <Button disabled={apply.busy}>
          {apply.isPending && <Spinner aria-label={t("apply.applying")} />}
          {t(apply.isPending ? "apply.applying" : "apply.button")}
        </Button>
      }
      title={t("apply.title")}
      description={t("apply.description")}
      confirmLabel={t("apply.confirm")}
      onConfirm={() => apply.mutate(plan)}
    >
      {plan.map((card) => (
        <div key={card.id} className="text-sm">
          <p className="font-medium">{card.name}</p>
          <ul className="text-muted-foreground">
            {card.changes.map((change) => (
              <li key={change.setting}>{changeText(change)}</li>
            ))}
          </ul>
        </div>
      ))}
    </ConfirmDialog>
  );
}
