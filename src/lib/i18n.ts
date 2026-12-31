// Internacionalização da interface (i18next + react-i18next). Convenções em docs/i18n.md.
//
// - Traduções em src/locales/<idioma>/<namespace>.json, empacotadas no bundle (nada de HTTP): o glob do Vite
//   abaixo pega qualquer namespace novo sozinho, e o init é síncrono -> o primeiro render já sai traduzido.
// - Tipos das chaves: src/i18next.d.ts (o inglês é a referência).
// - Trocar de idioma: `setLanguage` (src/lib/language.ts), nunca `i18n.changeLanguage` direto.
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { initLanguage, type Language } from "@/stores/settings";

export type { Language };

/** Idiomas oferecidos, com o nome no próprio idioma (não se traduz) e a sigla do seletor rápido. */
export const LANGUAGES: readonly { code: Language; nativeName: string; short: string }[] = [
  { code: "pt-BR", nativeName: "Português (Brasil)", short: "PT" },
  { code: "en", nativeName: "English", short: "EN" },
];

/** Locale do `Intl` (números, datas, tamanhos) para cada idioma da interface. */
export const INTL_LOCALE: Record<Language, string> = { en: "en-US", "pt-BR": "pt-BR" };

export const DEFAULT_NS = "common";

const files = import.meta.glob<Record<string, unknown>>("../locales/*/*.json", { eager: true, import: "default" });

const resources: Record<string, Record<string, Record<string, unknown>>> = {};
for (const [path, messages] of Object.entries(files)) {
  const match = /\/locales\/([^/]+)\/([^/]+)\.json$/.exec(path);
  if (!match) continue;
  const [, lang, ns] = match;
  (resources[lang] ??= {})[ns] = messages;
}

const language = initLanguage();

void i18n.use(initReactI18next).init({
  resources,
  lng: language,
  fallbackLng: "en",
  supportedLngs: LANGUAGES.map((l) => l.code),
  ns: Object.keys(resources.en ?? {}),
  defaultNS: DEFAULT_NS,
  // Recursos já estão em memória: inicializa na hora, sem esperar um tick.
  initAsync: false,
  // O React já escapa o texto; escapar de novo mostraria "&amp;" na tela.
  interpolation: { escapeValue: false },
});

document.documentElement.lang = language;

/** Idioma atual da interface (fora de componentes; dentro deles use `useTranslation`/`useLanguage`). */
export function currentLanguage(): Language {
  return i18n.language === "pt-BR" ? "pt-BR" : "en";
}

export default i18n;
