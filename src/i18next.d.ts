// Tipos das traduções: `t()` só aceita chaves que existem no inglês (a referência) e exige as variáveis
// `{{...}}` de cada texto. Um namespace novo precisa de uma linha aqui e do JSON em en/ e pt-BR/.
import "i18next";
import type apps from "./locales/en/apps.json";
import type cleanup from "./locales/en/cleanup.json";
import type common from "./locales/en/common.json";
import type cs2bench from "./locales/en/cs2bench.json";
import type dashboard from "./locales/en/dashboard.json";
import type deepscan from "./locales/en/deepscan.json";
import type games from "./locales/en/games.json";
import type graphicsDriver from "./locales/en/graphicsDriver.json";
import type hardware from "./locales/en/hardware.json";
import type layout from "./locales/en/layout.json";
import type optimizations from "./locales/en/optimizations.json";
import type profiles from "./locales/en/profiles.json";
import type repair from "./locales/en/repair.json";
import type restore from "./locales/en/restore.json";
import type settings from "./locales/en/settings.json";

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "common";
    resources: {
      apps: typeof apps;
      cleanup: typeof cleanup;
      common: typeof common;
      cs2bench: typeof cs2bench;
      dashboard: typeof dashboard;
      deepscan: typeof deepscan;
      games: typeof games;
      graphicsDriver: typeof graphicsDriver;
      hardware: typeof hardware;
      layout: typeof layout;
      optimizations: typeof optimizations;
      profiles: typeof profiles;
      repair: typeof repair;
      restore: typeof restore;
      settings: typeof settings;
    };
  }
}
