// Ações do benchmark pendente, usadas pelos diálogos do App e pela tela do CS2.
import { useMutation } from "@tanstack/react-query";
import { toast } from "@/lib/toast";

import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { invalidate } from "@/lib/queries";

export function useRestartNow() {
  return useMutation({
    mutationFn: () => api.cs2benchRestartNow(),
    onSuccess: () => toast(i18n.t("cs2bench:toast.restarting")),
    onError: (error) => toast.error(i18n.t("cs2bench:toast.restartFailed"), { description: errorMessage(error) }),
  });
}

export function useDiscardBench(onDiscarded?: () => void) {
  return useMutation({
    mutationFn: () => api.cs2benchDiscard(),
    onSuccess: (r) => {
      toast(r.message);
      onDiscarded?.();
    },
    onError: (error) => toast.error(i18n.t("cs2bench:toast.discardFailed"), { description: errorMessage(error) }),
    onSettled: () => invalidate("cs2bench"),
  });
}
