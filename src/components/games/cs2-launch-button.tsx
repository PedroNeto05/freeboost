import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Play } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "@/lib/toast";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";
import { mutationKeys, queries } from "@/lib/queries";
import { useCs2BenchStore } from "@/stores/cs2bench";
import { useCs2FullBench } from "@/stores/cs2-full-bench";

/**
 * Botão flutuante "Abrir CS2" no canto inferior direito. Fica numa área própria, abaixo do contêiner que rola
 * (App.tsx), e não por cima dele: assim nunca cobre a interface, em nenhum tamanho de janela ou rolagem.
 * A altura da área (68px) é a que os avisos pulam em `App.tsx`.
 */
export function Cs2LaunchDock() {
  const { t } = useTranslation("cs2bench");
  const client = useQueryClient();
  const { data: status } = useQuery(queries.cs2bench);
  const benchmarking = useCs2BenchStore((s) => s.phase === "running");
  const fullRunning = useCs2FullBench((s) => s.running);
  const writing = useIsMutating({ mutationKey: mutationKeys.cs2Files }) > 0;
  const opening = useIsMutating({ mutationKey: mutationKeys.cs2Launch }) > 0;
  const launch = useMutation({
    mutationKey: mutationKeys.cs2Launch,
    mutationFn: api.cs2Launch,
    onSuccess: () => toast.success(i18n.t("cs2bench:play.opened")),
    onError: (error) => toast.error(i18n.t("cs2bench:play.failed"), { description: errorMessage(error) }),
  });

  // Sem resposta ou sem o CS2: não mostra o botão nem reserva o espaço.
  if (!status?.installed) return null;

  const open = () => {
    // Consultado na hora: um clique duplo chega antes de a tela desenhar o botão ocupado.
    if (client.isMutating({ mutationKey: mutationKeys.cs2Launch }) === 0) launch.mutate();
  };

  return (
    <div className="flex h-17 shrink-0 items-start justify-end px-4 pt-2">
      <Button
        size="lg"
        className="rounded-full shadow-lg"
        disabled={opening || writing || benchmarking || status.running || fullRunning || status.fullRestorePending}
        aria-busy={opening}
        onClick={open}
      >
        {opening ? <Spinner aria-hidden="true" /> : <Play />}
        {t("play.button")}
      </Button>
    </div>
  );
}
