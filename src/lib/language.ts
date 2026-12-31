// Troca de idioma: interface (i18next), <html lang>, backend (`set_locale`) e dados que vieram do backend.
import { isTauri } from "@tauri-apps/api/core";
import { api } from "./api";
import i18n, { type Language } from "./i18n";
import { refetchLocalizedQueries } from "./queries";
import { useSettings } from "@/stores/settings";

/** Idioma atual, reativo (re-renderiza quando muda). */
export function useLanguage(): Language {
  return useSettings((s) => s.language);
}

/** Avisa o backend do idioma dos textos que ele gera. Fora do Tauri (vite no navegador) não faz nada. */
export async function syncBackendLocale(language: Language): Promise<void> {
  if (!isTauri()) return;
  try {
    await api.setLocale(language);
  } catch (error) {
    console.warn("Falha ao definir o idioma do backend:", error);
  }
}

/**
 * Troca o idioma na hora, sem reiniciar: o texto do frontend muda no mesmo frame; o que veio do backend
 * é refeito em segundo plano (os dados antigos ficam na tela até os novos chegarem).
 */
export async function setLanguage(language: Language): Promise<void> {
  if (language === useSettings.getState().language && language === i18n.language) return;
  useSettings.getState().set({ language });
  document.documentElement.lang = language;
  await i18n.changeLanguage(language);
  await syncBackendLocale(language);
  await refetchLocalizedQueries();
}
