// Query options compartilhadas (TanStack Query). Todas as telas usam estas chaves,
// e o main.tsx faz prefetch delas na inicialização -> troca de tela instantânea, sem loading.
//
// Regra: detecções rodam UMA vez, quando o app abre (prefetchAll). Depois só são refeitas quando o
// usuário muda algo (as mutações invalidam a query) ou clica em "Atualizar"/"Reanalisar".
// A única coisa ao vivo é o uso de CPU/RAM, e só enquanto o Painel está visível.
import { QueryClient, queryOptions, useIsMutating, type FetchQueryOptions, type QueryKey } from "@tanstack/react-query";
import { getVersion } from "@tauri-apps/api/app";
import { isTauri } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { version as packageVersion } from "../../package.json";
import { beginOperation, withoutOperationProgress } from "@/stores/operation-progress";
import { api } from "./api";
import { withOperation } from "./operation-progress";

/** Versão usada fora do Tauri (vite puro no navegador). O package.json é a fonte única da versão. */
export const FALLBACK_VERSION = packageVersion;

/** Native Windows maintenance must finish before the app window can close. */
export const REPAIR_RUN_MUTATION_KEY = ["repair", "run"] as const;
export const REVERT_ALL_MUTATION_KEY = ["tweaks", "revertAll"] as const;

export function useRepairRunning(): boolean {
  return useIsMutating({ mutationKey: REPAIR_RUN_MUTATION_KEY }) > 0;
}

/**
 * Procura uma Release nova no GitHub (latest.json). Roda UMA vez por abertura do app.
 * Qualquer falha (repo privado, sem Release ainda, offline) vira "sem atualização": só log, sem toast.
 */
async function checkForUpdate(): Promise<Update | null> {
  if (!isTauri()) return null;
  try {
    return await withOperation("updateCheck", () => check({ timeout: 15_000 }), { destination: { page: "settings" } });
  } catch (error) {
    console.warn("Checagem de atualização falhou (ignorada):", error);
    return null;
  }
}

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      // As consultas locais dependem do IPC, não da internet. O updater tem seu próprio timeout.
      networkMode: "always",
      // Detectado na abertura do app e mantido: nada é refeito sozinho por tempo, foco ou reconexão.
      staleTime: Infinity,
      gcTime: Infinity,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
      retry: 1,
    },
    mutations: {
      networkMode: "always",
    },
  },
});

/** Chaves de mutações que outra parte da tela precisa enxergar (`useIsMutating`). */
export const mutationKeys = {
  /** Abrir o CS2 pelo botão flutuante. */
  cs2Launch: ["cs2", "launch"],
  /** Aplicar/Reverter gravando os arquivos do CS2. */
  cs2Files: ["cs2bench", "files"],
} as const;

/** Leitura do driver de vídeo: fora do `queries` e do prefetch, só lê quando a pessoa pede. */
export const GPU_SETTINGS_KEY = ["gpuSettings"] as const;

export const queries = {
  tweaks: queryOptions({ queryKey: ["tweaks"], queryFn: api.listTweaks }),
  profiles: queryOptions({ queryKey: ["profiles"], queryFn: api.listProfiles }),
  cleanupTargets: queryOptions({ queryKey: ["cleanup", "targets"], queryFn: api.cleanupScan }),
  // Limpeza > Memória RAM: fora do prefetch de propósito. Mede cada vez que a aba fica à vista (`staleTime: 0`),
  // no "Verificar" e depois de fechar um app; nunca por tempo.
  memory: queryOptions({ queryKey: ["memory"], queryFn: api.memoryScan, staleTime: 0 }),
  systemInfo: queryOptions({ queryKey: ["system", "info"], queryFn: api.systemInfo }),
  // Sem polling por padrão: só o Painel liga o refetchInterval, e só enquanto está visível.
  systemUsage: queryOptions({ queryKey: ["system", "usage"], queryFn: api.systemUsage, staleTime: 0 }),
  isAdmin: queryOptions({ queryKey: ["system", "admin"], queryFn: api.isAdmin }),
  hardware: queryOptions({ queryKey: ["hardware"], queryFn: api.hardwareScan }),
  dualboot: queryOptions({ queryKey: ["system", "dualboot"], queryFn: () => api.dualbootInfo() }),
  anticheat: queryOptions({ queryKey: ["system", "anticheat"], queryFn: api.anticheatStatus }),
  games: queryOptions({ queryKey: ["games"], queryFn: api.gamesList }),
  // Lê só o arquivo de backup dos ajustes AMD (refeito depois de aplicar ou reverter).
  // `retryOnMount: false`: o botão Reverter, que só aparece com o erro, também assina esta consulta; refazê-la ao
  // montar apagava o erro, desmontava o botão e recomeçava sem parar.
  gpuBackups: queryOptions({ queryKey: ["restore", "gpuBackups"], queryFn: api.gpuBackups, retryOnMount: false }),
  // Lido na abertura (detecta benchmark pendente para continuar) e no "Verificar de novo".
  cs2bench: queryOptions({ queryKey: ["cs2bench", "status"], queryFn: api.cs2benchStatus }),
  cs2benchResults: queryOptions({ queryKey: ["cs2bench", "results"], queryFn: api.cs2benchResults }),
  restorePoints: queryOptions({ queryKey: ["restore", "points"], queryFn: api.restoreListPoints }),
  backups: queryOptions({ queryKey: ["restore", "backups"], queryFn: api.restoreListBackups }),
  // Cópias dos arquivos do CS2 feitas pelo benchmark (refeito quando o benchmark termina ou o vídeo é revertido).
  gameBackups: queryOptions({ queryKey: ["restore", "gameBackups"], queryFn: api.restoreListGameBackups }),
  apps: queryOptions({ queryKey: ["apps", "appx"], queryFn: api.appsList }),
  programs: queryOptions({ queryKey: ["apps", "programs"], queryFn: api.programsList }),
  startup: queryOptions({ queryKey: ["apps", "startup"], queryFn: api.startupList }),
  appVersion: queryOptions({
    queryKey: ["app", "version"],
    queryFn: () => (isTauri() ? getVersion() : Promise.resolve(FALLBACK_VERSION)),
  }),
  /** `Update` (recurso do plugin, com os métodos de download) ou null. Nunca falha. */
  update: queryOptions({ queryKey: ["app", "update"], queryFn: checkForUpdate, retry: false }),
};

/**
 * Pasta cfg do CS2 para a CFG digitada: lida quando o campo está na tela ou o usuário pede (nunca por
 * tempo ou foco), e esquecida ao sair, para a próxima vez ler de novo.
 */
export const cs2AutoexecQuery = (name: string) =>
  queryOptions({
    queryKey: ["cs2", "autoexec", name],
    queryFn: () => api.cs2AutoexecStatus(name),
    staleTime: 0,
    gcTime: 0,
  });

/** Intervalo de atualização do uso de CPU/RAM no Painel (única coisa ao vivo do app). */
export const USAGE_REFRESH_MS = 2000;

/**
 * Refaz as detecções que uma ação do usuário acabou de mudar (nunca por tempo ou foco).
 * Ex.: criar ponto de restauração -> invalidate("restorePoints").
 */
export function invalidate(...keys: (keyof typeof queries)[]) {
  return Promise.all(keys.map((k) => queryClient.invalidateQueries({ queryKey: queries[k].queryKey })));
}

/**
 * Queries que não trazem texto do backend: não precisam ser refeitas quando o idioma muda.
 * Todo o resto (nomes, descrições, mensagens montadas com `t!` no Rust) é refeito pelo `refetchLocalizedQueries`.
 */
const LANGUAGE_INDEPENDENT: readonly (keyof typeof queries)[] = ["isAdmin", "systemUsage", "appVersion", "update"];

/**
 * Depois de trocar o idioma (src/lib/language.ts): refaz em segundo plano as queries com texto do backend.
 * Sem tela de loading: os dados antigos continuam na tela até os novos chegarem. Inclui as que nenhuma tela
 * montou ainda, para a troca de tela continuar instantânea. É uma ação rara (o usuário troca de idioma).
 */
export function refetchLocalizedQueries() {
  const skip = new Set(LANGUAGE_INDEPENDENT.map((k) => JSON.stringify(queries[k].queryKey)));
  // Almost every read runs again: one bar for all of them, as when the app opens.
  return withOperation(
    "startup",
    () =>
      withoutOperationProgress(() =>
        queryClient.invalidateQueries({
          predicate: (query) => !skip.has(JSON.stringify(query.queryKey)),
          refetchType: "all",
        }),
      ),
    { destination: { page: "dashboard" } },
  );
}

function prefetchQuietly<T, Key extends QueryKey>(options: FetchQueryOptions<T, Error, T, Key>) {
  const queryFn = options.queryFn;
  if (typeof queryFn !== "function") return queryClient.prefetchQuery(options);
  // TanStack Query can retain this queryFn for later invalidations: only the startup prefetch suppresses its bar.
  let fromStartup = true;
  return queryClient
    .prefetchQuery({
      ...options,
      queryFn: (context) => (fromStartup ? withoutOperationProgress(() => queryFn(context)) : queryFn(context)),
    })
    .finally(() => {
      fromStartup = false;
    });
}

/** Pré-carrega tudo que as telas usam (chamado uma vez no boot). */
export function prefetchAll() {
  const startupReads = [
    queries.isAdmin,
    queries.systemInfo,
    queries.tweaks,
    queries.profiles,
    queries.cleanupTargets,
    queries.restorePoints,
    queries.backups,
    queries.gameBackups,
    queries.gpuBackups,
    queries.startup,
    queries.apps,
    queries.programs,
    queries.hardware,
    queries.dualboot,
    queries.anticheat,
    queries.games,
    queries.appVersion,
    queries.cs2bench,
    queries.cs2benchResults,
  ] as const;

  const itemsTotal = startupReads.length;
  let itemsDone = 0;
  const startup = beginOperation("startup", { destination: { page: "dashboard" } });
  const report = () => startup.report({ stageIndex: 1, stageTotal: 1, itemsDone, itemsTotal });
  report();

  // Starts after the startup bar, so the taskbar icon shows that one, and never holds it back.
  void queryClient.prefetchQuery(queries.update);

  const tasks = startupReads.map((q) =>
    prefetchQuietly(q as never).finally(() => {
      itemsDone += 1;
      report();
    }),
  );
  void Promise.allSettled(tasks).finally(() => startup.finish());
}
