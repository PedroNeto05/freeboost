// Wrappers tipados dos comandos Tauri. Nomes = funções #[tauri::command] em src-tauri/src.
import { invoke as invokeQuick } from "@tauri-apps/api/core";
import { invokeReporting, invokeTracked, type OperationLabel, type ProgressUpdate } from "./operation-progress";
import type { OperationScope } from "@/stores/operation-progress";
import type {
  ActionResult,
  AntiCheatGate,
  AntiCheatStatus,
  ApplyReport,
  AppxApp,
  AutomaticUninstallOptions,
  BackupFile,
  BackupFolder,
  CleanupReport,
  MemoryCloseResult,
  MemoryReport,
  CleanupTarget,
  Cs2AutoexecStatus,
  Cs2BenchOutcome,
  Cs2BenchRequest,
  Cs2BenchResult,
  Cs2BenchStatus,
  Cs2FullBenchLevel,
  Cs2FullBenchReport,
  Cs2FullBenchSetting,
  Cs2FullBenchSettingLabel,
  Cs2RoundVideoRequest,
  Cs2VideoRequest,
  DeepScanResult,
  DeepScanSelection,
  DiagnosticReport,
  DualBootInfo,
  GameBackupFile,
  GpuBackup,
  GpuPlan,
  GpuSettingsReport,
  HardwareReport,
  InstalledGame,
  LeftoverResult,
  LeftoverReview,
  ProgramsReport,
  RefreshPreview,
  RepairAction,
  RepairPathReport,
  RepairResult,
  RestorePoint,
  RestorePointResult,
  RevertAllReport,
  StartupItem,
  SystemInfo,
  SystemUsage,
  TweakChange,
  TweakInfo,
  TweakProfile,
} from "./types";

const actionProgress: Readonly<Partial<Record<string, OperationLabel | false>>> = {
  "flush-dns": "dnsFlush",
  "purge-standby": "standbyPurge",
  "disk-cleanup": false,
  "repair-system": "systemRepair",
  "ssd-trim": "trim",
  "remove-onedrive": "oneDrive",
  "network-reset": "network",
  "sync-time": "clock",
};

const CS2_VIDEO: OperationScope = { destination: { page: "cs2", tab: "video" } };
const CS2_LAUNCH_OPTIONS: OperationScope = { destination: { page: "cs2", tab: "inGame" } };

// Commands whose progress or confirmation is owned by another flow.
const invokeExisting = invokeQuick;

export const api = {
  /** Idioma dos textos que o backend gera (`t!`). Chamado no boot e a cada troca (src/lib/language.ts). */
  setLocale: (locale: "en" | "pt-BR") => invokeQuick<void>("set_locale", { locale }),
  syncWindowBackground: (color: string, reveal: boolean) =>
    invokeQuick<void>("sync_window_background", { color, reveal }),

  // Otimizações
  listTweaks: () =>
    invokeTracked<TweakInfo[]>("list_tweaks", "tweaks", undefined, { destination: { page: "optimizations" } }),
  setTweak: (id: string, enabled: boolean) =>
    invokeTracked<TweakInfo>(
      "set_tweak",
      "tweak",
      { id, enabled },
      { destination: { page: "optimizations", tab: "toggle" } },
    ),
  runAction: (id: string) => {
    const label = actionProgress[id] ?? "action";
    if (!label) return invokeQuick<ActionResult>("run_action", { id });
    return invokeReporting<ActionResult>("run_action", label, { id }, undefined, {
      destination: { page: "optimizations", tab: "action" },
    });
  },
  revertAllTweaks: () =>
    invokeReporting<RevertAllReport>("revert_all_tweaks", "revertAll", undefined, undefined, {
      destination: { page: "restore" },
    }),

  // Perfis
  listProfiles: () => invokeQuick<TweakProfile[]>("list_profiles"),
  /** Aplica várias mudanças de uma vez; nunca para no primeiro erro (ver report.failed). */
  applyTweaks: (changes: TweakChange[], actions: string[], report?: (progress: ProgressUpdate) => void) =>
    invokeReporting<ApplyReport>("apply_tweaks", "applyTweaks", { changes, actions }, report),

  // Limpeza
  cleanupScan: () =>
    invokeReporting<CleanupTarget[]>("cleanup_scan", "cleanupScan", undefined, undefined, {
      destination: { page: "cleanup", tab: "files" },
    }),
  cleanupRun: (ids: string[]) =>
    invokeReporting<CleanupReport>("cleanup_run", "cleanupRun", { ids }, undefined, {
      destination: { page: "cleanup", tab: "files" },
    }),

  // Limpeza > Memória RAM (só ids gerados pelo backend)
  memoryScan: () =>
    invokeTracked<MemoryReport>("memory_scan", "memoryScan", undefined, {
      destination: { page: "cleanup", tab: "memory" },
    }),
  memoryClose: (ids: string[]) =>
    invokeTracked<MemoryCloseResult>(
      "memory_close",
      "memoryClose",
      { ids },
      { destination: { page: "cleanup", tab: "memory" } },
    ),
  memoryForceClose: (ids: string[], confirmed: boolean) =>
    invokeTracked<MemoryCloseResult>(
      "memory_force_close",
      "memoryClose",
      { ids, confirmed },
      { destination: { page: "cleanup", tab: "memory" } },
    ),
  memoryEmptyCache: () =>
    invokeTracked<ActionResult>("memory_empty_cache", "standbyPurge", undefined, {
      destination: { page: "cleanup", tab: "memory" },
    }),

  // Deep Scan (progresso via evento DEEPSCAN_PROGRESS_EVENT)
  deepscanPrepare: () => invokeQuick<void>("deepscan_prepare"),
  deepscanStart: () => invokeExisting<DeepScanResult>("deepscan_start"),
  deepscanCancel: () => invokeQuick<void>("deepscan_cancel"),
  deepscanClean: (selection: DeepScanSelection) =>
    invokeReporting<CleanupReport>("deepscan_clean", "deepClean", { selection }, undefined, {
      destination: { page: "deepscan" },
    }),

  // Windows repairs
  repairRun: (action: RepairAction) =>
    invokeReporting<RepairResult>("repair_run", action, { action }, undefined, {
      destination: { page: "repair" },
    }),
  repairScanPaths: () =>
    invokeTracked<RepairPathReport>("repair_scan_paths", "pathScan", undefined, {
      destination: { page: "repair" },
    }),
  repairOpenEnvironmentSettings: () => invokeQuick<void>("repair_open_environment_settings"),

  // Sistema
  systemInfo: () =>
    invokeTracked<SystemInfo>("system_info", "systemScan", undefined, { destination: { page: "dashboard" } }),
  systemUsage: () => invokeQuick<SystemUsage>("system_usage"),
  isAdmin: () => invokeQuick<boolean>("is_admin"),
  relaunchAsAdmin: () => invokeQuick<void>("relaunch_as_admin"),
  /** Outros sistemas instalados (dual boot). `refresh` ignora o cache do backend. */
  dualbootInfo: (refresh = false) =>
    invokeTracked<DualBootInfo>("dualboot_info", "dualBoot", { refresh }, { destination: { page: "hardware" } }),
  /** FACEIT AC / Vanguard instalados e estado da Integridade de Memória (somente leitura). */
  anticheatStatus: () =>
    invokeTracked<AntiCheatStatus>("anticheat_status", "anticheat", undefined, {
      destination: { page: "optimizations", tab: "toggle" },
    }),
  /** FACEIT, Gamers Club ou Riot Vanguard em execução (somente nomes de processos). */
  anticheatGate: () => invokeQuick<AntiCheatGate>("anticheat_gate"),
  /** Abre Segurança do Windows > Isolamento do núcleo (quem religa o HVCI é a tela da Microsoft). */
  openCoreIsolationSettings: () => invokeQuick<void>("open_core_isolation_settings"),

  // Hardware & BIOS
  hardwareScan: () =>
    invokeTracked<HardwareReport>("hardware_scan", "hardwareScan", undefined, { destination: { page: "hardware" } }),
  hardwareDiagnose: () =>
    invokeReporting<DiagnosticReport>("hardware_diagnose", "diagnostics", undefined, undefined, {
      destination: { page: "hardware" },
    }),
  hardwareDiagnoseCancel: () => invokeQuick<void>("hardware_diagnose_cancel"),
  refreshPreviewStart: (token: string) =>
    invokeTracked<RefreshPreview>("refresh_preview_start", "refreshPreview", { token }),
  refreshPreviewWait: (id: number) => invokeExisting<void>("refresh_preview_wait", { id }),
  refreshPreviewDecide: (id: number, keep: boolean) => invokeQuick<void>("refresh_preview_decide", { id, keep }),

  // Jogos instalados (somente leitura)
  gamesList: () => invokeTracked<InstalledGame[]>("games_list", "games", undefined, { destination: { page: "games" } }),

  // Perfis de vídeo e benchmark do CS2 (progresso via CS2BENCH_PROGRESS_EVENT)
  cs2Launch: () => invokeQuick<void>("cs2_launch"),
  /** Só leitura da pasta cfg do CS2. */
  cs2AutoexecStatus: (name: string) =>
    invokeTracked<Cs2AutoexecStatus>("cs2_autoexec_status", "autoexecCheck", { name }, CS2_LAUNCH_OPTIONS),
  /** Cria o autoexec.cfg (ou o bloco do FreeBoost nele) para executar a CFG `name`. CS2 fechado. */
  cs2AutoexecSave: (name: string) =>
    invokeTracked<Cs2AutoexecStatus>("cs2_autoexec_save", "autoexecSave", { name }, CS2_LAUNCH_OPTIONS),
  /** Tira o bloco do FreeBoost do autoexec.cfg. CS2 fechado. */
  cs2AutoexecUndo: (name: string) =>
    invokeTracked<Cs2AutoexecStatus>("cs2_autoexec_undo", "autoexecSave", { name }, CS2_LAUNCH_OPTIONS),
  /** Abre o "Salvar como" e grava a CFG exportada (fora da Steam/CS2). null = cancelado. */
  cs2CfgSave: (suggestedName: string, contents: number[], original: number[] | null) =>
    invokeExisting<string | null>("cs2_cfg_save", { suggestedName, contents, original }),
  readGpuSettings: () =>
    invokeTracked<GpuSettingsReport>("read_gpu_settings", "gpuRead", undefined, {
      destination: { page: "cs2", tab: "latency" },
    }),
  gpuSettingsPlan: () =>
    invokeTracked<GpuPlan[]>("gpu_settings_plan", "gpuRead", undefined, {
      destination: { page: "cs2", tab: "latency" },
    }),
  applyGpuSettings: (plan: GpuPlan[]) => invokeTracked<ActionResult>("apply_gpu_settings", "gpuApply", { plan }),
  revertGpuSettings: () => invokeTracked<ActionResult>("revert_gpu_settings", "gpuRevert"),
  gpuBackups: () => invokeQuick<GpuBackup[]>("gpu_backups"),
  cs2benchStatus: () => invokeTracked<Cs2BenchStatus>("cs2bench_status", "cs2Check", undefined, CS2_VIDEO),
  cs2benchApplyVideo: (request: Cs2VideoRequest | Cs2RoundVideoRequest) =>
    invokeTracked<ActionResult>("cs2bench_apply_video", "cs2VideoApply", { request }, CS2_VIDEO),
  /** Antes (2 rodadas) → aplica o perfil → depois (2 rodadas). Demora ~12–16 min. */
  cs2benchRun: (request: Cs2BenchRequest) => invokeExisting<Cs2BenchOutcome>("cs2bench_run", { request }),
  cs2benchFullRun: (videoTarget: string, level: Cs2FullBenchLevel) =>
    invokeExisting<Cs2FullBenchReport>("cs2bench_full_run", { videoTarget, level }),
  cs2benchFullCancel: () => invokeQuick<void>("cs2bench_full_cancel"),
  cs2benchFullRestore: () => invokeTracked<void>("cs2bench_full_restore", "cs2VideoRevert", undefined, CS2_VIDEO),
  cs2benchFullLabels: (rounds: Cs2FullBenchSetting[][]) =>
    invokeQuick<Cs2FullBenchSettingLabel[][]>("cs2bench_full_labels", { rounds }),
  /** Continua o "depois" de um benchmark pendente (após reiniciar). */
  cs2benchResume: () => invokeExisting<Cs2BenchOutcome>("cs2bench_resume"),
  cs2benchCancel: () => invokeQuick<void>("cs2bench_cancel"),
  /** Descarta o benchmark pendente (restaura o fps_max; não reverte o perfil). */
  cs2benchDiscard: () => invokeTracked<ActionResult>("cs2bench_discard", "cs2Discard", undefined, CS2_VIDEO),
  cs2benchResults: () => invokeQuick<Cs2BenchResult[]>("cs2bench_results"),
  /** Volta as configurações de vídeo do CS2 ao backup original. */
  cs2benchRevertVideo: (videoTarget: string) =>
    invokeTracked<ActionResult>("cs2bench_revert_video", "cs2VideoRevert", { videoTarget }, CS2_VIDEO),
  /** Abre a página do mapa na Steam (o usuário clica em "Inscrever-se"). */
  cs2benchOpenMapPage: () => invokeQuick<void>("cs2bench_open_map_page"),
  /** Reinicia o PC (só com benchmark esperando reinício). */
  cs2benchRestartNow: () => invokeQuick<void>("cs2bench_restart_now"),
  /** O benchmark está rodando agora (barato; usado ao fechar a janela). */
  cs2benchRunning: () => invokeQuick<boolean>("cs2bench_running"),
  /** Mensagem se a Proteção do Sistema estiver desligada (o ponto de restauração falharia); null = ok. */
  cs2benchRestorePointCheck: () => invokeQuick<string | null>("cs2bench_restore_point_check"),
  /** Descarta os fps_max pendentes que não dá para restaurar sozinho. */
  cs2benchDiscardFpsRestore: () => invokeQuick<ActionResult>("cs2bench_discard_fps_restore"),

  // Restauração
  restoreCreatePoint: (description: string, alreadyTracked = false) =>
    alreadyTracked
      ? invokeExisting<RestorePointResult>("restore_create_point", { description })
      : invokeTracked<RestorePointResult>(
          "restore_create_point",
          "restoreCreate",
          { description },
          { destination: { page: "optimizations", tab: "toggle" } },
        ),
  restoreOpenProtectionSettings: () => invokeQuick<void>("restore_open_protection_settings"),
  restoreListPoints: () =>
    invokeTracked<RestorePoint[]>("restore_list_points", "restoreList", undefined, {
      destination: { page: "restore" },
    }),
  restoreOpenSystemUi: () => invokeQuick<void>("restore_open_system_ui"),
  restoreListBackups: () =>
    invokeTracked<BackupFile[]>("restore_list_backups", "backupsList", undefined, {
      destination: { page: "restore" },
    }),
  restoreImportBackup: (name: string) =>
    invokeTracked<ActionResult>(
      "restore_import_backup",
      "backupImport",
      { name },
      { destination: { page: "restore" } },
    ),
  restoreDeleteBackups: (folder: BackupFolder, names: string[]) =>
    invokeTracked<CleanupReport>(
      "restore_delete_backups",
      "backupDelete",
      { folder, names },
      { destination: { page: "restore" } },
    ),
  /** Backups do benchmark do CS2 (cópias do cs2_video.txt e do cs2_machine_convars.vcfg). Só leitura. */
  restoreListGameBackups: () =>
    invokeTracked<GameBackupFile[]>("restore_list_game_backups", "gameBackupsList", undefined, {
      destination: { page: "restore" },
    }),
  /** Abre a pasta de backups no Explorer. */
  restoreOpenBackupsFolder: (folder: BackupFolder) => invokeQuick<void>("restore_open_backups_folder", { folder }),

  // Apps
  appsList: () =>
    invokeTracked<AppxApp[]>("apps_list", "appsList", undefined, { destination: { page: "apps", tab: "bloatware" } }),
  appsRemove: (ids: string[]) =>
    invokeReporting<ActionResult>("apps_remove", "appsRemove", { ids }, undefined, {
      destination: { page: "apps", tab: "bloatware" },
    }),
  /** Programas instalados com o último uso de cada um (somente leitura). */
  programsList: () =>
    invokeTracked<ProgramsReport>("programs_list", "programsList", undefined, {
      destination: { page: "apps", tab: "programs" },
    }),
  /** Abre o desinstalador oficial do programa (quem remove é ele). */
  programsUninstall: (id: string, complete: boolean, automatic?: AutomaticUninstallOptions) =>
    invokeExisting<ActionResult>("programs_uninstall", { id, complete, ...(automatic && { automatic }) }),
  programsStopAssistant: (id: string) => invokeQuick<void>("programs_stop_assistant", { id }),
  /** Restos de um programa que saiu pela desinstalação completa (só depois do evento com `complete`). */
  leftoversScan: (program: string) => invokeExisting<LeftoverReview>("leftovers_scan", { program }),
  /** Remove itens da última revisão, pelos ids. */
  leftoversRemove: (review: string, items: string[]) =>
    invokeTracked<LeftoverResult>(
      "leftovers_remove",
      "leftoversRemove",
      { review, items },
      { destination: { page: "apps", tab: "programs" } },
    ),
  leftoversDiscard: (program: string) => invokeQuick<void>("leftovers_discard", { program }),
  startupList: () =>
    invokeTracked<StartupItem[]>("startup_list", "startupList", undefined, {
      destination: { page: "apps", tab: "startup" },
    }),
  startupSetEnabled: (id: string, enabled: boolean) =>
    invokeTracked<StartupItem>(
      "startup_set_enabled",
      "startupToggle",
      { id, enabled },
      { destination: { page: "apps", tab: "startup" } },
    ),
};
