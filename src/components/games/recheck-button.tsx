import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";

/** "Verificar de novo" das checagens do CS2, ocupado até a releitura terminar. */
export function RecheckButton({ onRecheck }: { onRecheck: () => Promise<unknown> }) {
  const { t } = useTranslation("cs2bench");
  const [checking, setChecking] = useState(false);
  const recheck = async () => {
    setChecking(true);
    await onRecheck();
    setChecking(false);
  };
  return (
    <Button variant="outline" disabled={checking} onClick={() => void recheck()}>
      {checking ? <Spinner /> : <RefreshCw />}
      {t("blockers.recheck")}
    </Button>
  );
}
