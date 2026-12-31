import { useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "@/lib/toast";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { REPAIR_RUN_MUTATION_KEY, useRepairRunning } from "@/lib/queries";

/** Reabre o app como administrador; `failedTitle` é o título do aviso se não der. */
export function useRelaunchAsAdmin(failedTitle: string) {
  const queryClient = useQueryClient();
  const blocked = useRepairRunning();
  const mutation = useMutation({
    mutationFn: () => {
      if (queryClient.isMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) > 0) {
        throw new Error(i18n.t("repair:result.restartBlocked"));
      }
      return api.relaunchAsAdmin();
    },
    onError: (error) => toast.error(failedTitle, { description: errorMessage(error) }),
  });
  return { ...mutation, blocked };
}
