import { toast } from "@/lib/toast";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/format";
import i18n from "@/lib/i18n";

/** Abre a tela do Windows onde se liga a Proteção do Sistema. */
export async function openProtectionSettings() {
  try {
    await api.restoreOpenProtectionSettings();
  } catch (error) {
    toast.error(i18n.t("restore:protection.openFailed"), { description: errorMessage(error) });
  }
}
