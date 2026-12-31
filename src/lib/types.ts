// Tipos espelhados dos structs Rust (serde camelCase). Fonte da verdade: src-tauri/src/**.
// Se mudar aqui, mude lá (e vice-versa).

export interface ActionResult {
  ok: boolean;
  message: string;
  restartRequired?: boolean;
}

// ---------- Otimizações (src-tauri/src/tweaks) ----------
export type TweakCategory = "performance" | "gaming" | "privacy" | "network" | "appearance" | "general" | "gpu";

export type TweakKind = "toggle" | "action";
export type RiskLevel = "safe" | "caution" | "dangerous";

export interface TweakInfo {
  id: string;
  name: string;
  description: string;
  /** Explicação mais longa: o que muda no sistema e por que ajuda (2–4 frases). */
  details: string;
  categories: TweakCategory[];
  kind: TweakKind;
  risk: RiskLevel;
  /** Aviso sobre anti-cheat (FACEIT/GC). null = seguro. */
  anticheatWarning: string | null;
  requiresRestart: boolean;
  requiresAdmin: boolean;
  recommended: boolean;
  /** Estado atual (só toggles). Toggles "já feitos" vêm como true. */
  applied: boolean | null;
  /** Já feito neste PC sem precisar aplicar (ex.: OneDrive não instalado). Mostra como concluído e bloqueia. */
  alreadyDone: string | null;
  /** Ligar está bloqueado neste PC (motivo). Desligar continua permitido. Ex.: HVCI com FACEIT AC instalado. */
  locked: string | null;
  /** Programas/situações DESTE PC que podem ser afetados (detectados no backend). */
  conflicts: TweakConflict[];
}

/** enable = ao ligar o toggle / executar a ação · disable = ao desligar o toggle */
export type ConflictTrigger = "enable" | "disable";
export type ConflictSeverity = "info" | "warning";

export interface TweakConflict {
  /** Nome do programa/situação detectada (ex.: "WhatsApp", "Notebook na bateria"). */
  program: string;
  /** Por que será afetado (PT-BR, 1–2 frases). */
  message: string;
  trigger: ConflictTrigger;
  severity: ConflictSeverity;
}

// ---------- Perfis (src-tauri/src/tweaks/profiles.rs) ----------
export type ProfileCategory = "general" | "game";

export interface TweakProfile {
  id: string;
  name: string;
  description: string;
  category: ProfileCategory;
  /** Nome de ícone lucide (kebab-case), ex.: "crosshair". */
  icon: string;
  /** Toggles que o perfil liga (nunca inclui tweaks perigosos). */
  enable: string[];
  /** Ações executadas ao aplicar. */
  actions: string[];
}

export interface TweakChange {
  id: string;
  enabled: boolean;
}

export interface ApplyFailure {
  id: string;
  name: string;
  error: string;
}

export interface ApplyReport {
  applied: string[];
  actionsRun: string[];
  failed: ApplyFailure[];
  restartRequired: boolean;
}

/** `revert_all_tweaks`: mesmos campos de ActionResult + contagem e reinício. */
export interface RevertAllReport extends ActionResult {
  /** Quantas otimizações foram desfeitas (0 = não havia nada aplicado pelo FreeBoost). */
  reverted: number;
  restartRequired: boolean;
  /** Quantas dependem de um passo do usuário (explicado em `message`). */
  pending: number;
}

// ---------- Limpeza (src-tauri/src/cleanup) ----------
/** Alvo da Limpeza com os backups do próprio FreeBoost: vão para a Lixeira (cleanup/mod.rs). */
export const BACKUPS_TARGET_ID = "freeboost_backups";

export interface CleanupTarget {
  id: string;
  name: string;
  description: string;
  sizeBytes: number;
  fileCount: number;
  dangerous: boolean;
  defaultSelected: boolean;
  /** Size per GPU vendor (only those with files on this PC). Absent on other targets. */
  parts?: { label: string; sizeBytes: number }[];
}

export interface CleanupReport {
  freedBytes: number;
  recycledBytes?: number;
  deletedFiles: number;
  skippedFiles: number;
  errors: string[];
}

// ---------- Limpeza > Memória RAM (src-tauri/src/memory) ----------
export interface MemoryApp {
  /** Id gerado pelo backend (nunca um PID). */
  id: string;
  name: string;
  sizeBytes: number;
  processCount: number;
  hasWindow: boolean;
  /** Recebeu o pedido de fechamento e continua aberto. */
  stillOpen: boolean;
}

export interface MemoryReport {
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
  /** Do maior para o menor. */
  apps: MemoryApp[];
}

export interface MemoryCloseResult {
  freeBeforeBytes: number;
  freeAfterBytes: number;
  closed: number;
  stillOpen: number;
  report: MemoryReport;
}

// ---------- Deep Scan (src-tauri/src/deepscan) ----------
export const DEEPSCAN_PROGRESS_EVENT = "deepscan://progress";

/** `folders` = pastas inteiras (pastas órfãs de programas), enviadas para a Lixeira. */
export type DeepScanGroupKind = "files" | "registry" | "folders";

export interface DeepScanProgress {
  /** Código da fase: id do grupo de arquivos, "registry" ou "done" (traduzido no frontend). */
  phase: string;
  currentPath: string;
  filesScanned: number;
  bytesFound: number;
  groupsDone?: number;
  groupsTotal?: number;
  percent: number;
}

/** Por que uma entrada de registro ou uma pasta é órfã (texto em `deepscan:reasons.<code>`). */
export type DeepScanReasonCode =
  | "orphanFolder"
  | "orphanFolderNeedsAdmin"
  | "programUninstalled"
  | "missingExecutable"
  | "brokenStartup"
  | "missingSharedFile";

export interface DeepScanReason {
  code: DeepScanReasonCode;
  /** Caminho que não existe mais (pastas órfãs: a própria pasta). */
  path: string;
  /** Nome do programa (só `programUninstalled`). */
  program?: string;
}

export interface DeepScanItem {
  id: string;
  path: string;
  sizeBytes: number;
  lastModified: number | null;
  /** Itens de registro e pastas órfãs; itens de arquivo usam o motivo do grupo (`deepscan:groups.<id>.reason`). */
  reason?: DeepScanReason;
}

/** Nome e descrição vêm de `deepscan:groups.<id>` (traduzidos no frontend). */
export interface DeepScanGroup {
  id: string;
  kind: DeepScanGroupKind;
  /** Seguro para limpar sem revisar. */
  safe: boolean;
  /** Vem marcado na tela de resultados. */
  defaultSelected: boolean;
  totalBytes: number;
  itemCount: number;
  /** A varredura parou no limite de itens do grupo: há mais arquivos do que os listados. */
  truncated: boolean;
  /** Prévia: até 500 maiores itens. */
  items: DeepScanItem[];
}

export interface DeepScanResult {
  groups: DeepScanGroup[];
  totalBytes: number;
  totalItems: number;
  durationMs: number;
}

export interface DeepScanSelection {
  groupIds: string[];
  itemIds: string[];
}

// ---------- Windows repairs (src-tauri/src/repair) ----------
export type RepairAction = "sfcVerify" | "sfcRepair" | "dismScan" | "dismRepair" | "diskScan";

export interface RepairResult {
  exitCode: number | null;
  output: string;
  restartRequired: boolean;
  imageHealth?: "healthy" | "repairable" | "nonRepairable" | null;
}

export interface RepairPathEntry {
  scope: "user" | "system";
  path: string;
  expandedPath: string;
  issue: "missing" | "notDirectory";
}

export interface RepairPathReport {
  entries: RepairPathEntry[];
}

// ---------- Sistema (src-tauri/src/system.rs) ----------
export interface DiskInfo {
  name: string;
  mount: string;
  totalBytes: number;
  availableBytes: number;
  /** unknown = o Windows não informou (o painel não mostra rótulo). */
  kind: DiskType;
}

export type DiskType = "ssd" | "hdd" | "unknown";

export interface SystemInfo {
  osName: string;
  osVersion: string;
  hostname: string;
  cpuName: string;
  cpuCores: number;
  cpuThreads: number;
  gpuNames: string[];
  totalMemoryBytes: number;
  disks: DiskInfo[];
  isAdmin: boolean;
}

export type GpuVendor = "amd" | "nvidia";
export type GpuSettingsState = "ok" | "missingLibrary" | "oldDriver" | "unsupported" | "apiError";
export type GpuSettingsScope = "global" | "cs2" | "display";
export type GpuSettingReading = { state: "value"; raw: number } | { state: "unsupported" | "apiError" };

export interface GpuSettingsGroup {
  scope: GpuSettingsScope;
  name: string | null;
  readings: Partial<Record<string, GpuSettingReading>>;
}

export interface GpuVendorSettings {
  vendor: GpuVendor;
  adapters: string[];
  state: GpuSettingsState;
  profileState: GpuSettingsState | null;
  groups: GpuSettingsGroup[];
}

export interface GpuSettingsReport {
  detectionFailed: boolean;
  hybrid: boolean;
  vendors: GpuVendorSettings[];
}

/** A switch FreeBoost can change or restore on AMD. 0 = off, 1 = on. */
export interface GpuSettingChange {
  setting: "antiLag" | "chill" | "boost" | "enhancedSync" | "frameRateTarget" | "sharpening";
  from: number;
  to: number;
}

export interface GpuPlan {
  /** Windows PnP string of the card. */
  id: string;
  name: string;
  changes: GpuSettingChange[];
}

export interface GpuBackup {
  name: string;
  /** What Revert does: `from` what FreeBoost applied `to` the saved value. */
  changes: GpuSettingChange[];
}

export interface SystemUsage {
  /** null na primeira leitura (sem intervalo para calcular o uso). */
  cpuPercent: number | null;
  memoryUsedBytes: number;
  memoryTotalBytes: number;
  uptimeSecs: number;
  processCount: number;
}

// ---------- Hardware & BIOS (src-tauri/src/hardware.rs) ----------
export type HardwareCategory = "memory" | "cpu" | "gpu" | "display" | "storage" | "bios" | "security";
/** ok = já no ideal · improve = dá pra melhorar · unknown = não detectável · tip = dica manual */
export type CheckStatus = "ok" | "improve" | "unknown" | "tip";
/** none = não muda o FPS (conforto/organização, ex.: Fast Boot): selo neutro "Sem efeito no FPS". */
export type Impact = "high" | "medium" | "low" | "none";
export type FixLocation = "bios" | "windows" | "hardware" | "driver";

export interface RefreshAction {
  token: string;
  rate: number;
  restore: boolean;
}

export interface RefreshPreview {
  id: number;
  deadlineMs: number;
}

export interface HardwareCheck {
  id: string;
  category: HardwareCategory;
  title: string;
  status: CheckStatus;
  impact: Impact;
  location: FixLocation;
  current: string | null;
  recommended: string | null;
  summary: string;
  steps: string[];
  warning: string | null;
  refreshActions?: RefreshAction[];
}

export interface HardwareReport {
  motherboard: string;
  bios: string;
  checks: HardwareCheck[];
}

export interface DiagnosticGpu {
  name: string;
  temperatureC: number | null;
  hotspotC: number | null;
  powerW: number | null;
  usagePercent: number | null;
  clockMhz: number | null;
  fanRpm: number | null;
  fanPercent: number | null;
  memoryUsedBytes: number | null;
}

export interface DiagnosticDisk {
  number: number;
  model: string | null;
  kind: "hdd" | "ssd" | "nvme" | "scm" | null;
  health: "healthy" | "warning" | "unhealthy" | null;
  temperatureC: number | null;
  wearPercent: number | null;
  readErrorsTotal: number | null;
  writeErrorsTotal: number | null;
  readErrorsUncorrected: number | null;
  writeErrorsUncorrected: number | null;
}

interface DiagnosticFinding {
  kind: "gpuTemperature" | "diskHealth" | "diskWear" | "diskErrors" | "diskTemperature" | "driverTime";
  severity: "advisory" | "warning" | "critical";
  subject: string | null;
  diskNumber: number | null;
}

export interface DiagnosticLatency {
  state: "measured" | "unavailable" | "adminRequired" | "antiCheat" | "antiCheatUnknown";
  drivers: { driver: string; maxUs: number; totalUs: number }[];
  incomplete: boolean;
}

export interface DiagnosticReport {
  block: "gameOpen" | "processListUnavailable" | "cancelled" | null;
  gpus: DiagnosticGpu[];
  disks: DiagnosticDisk[];
  latency: DiagnosticLatency | null;
  findings: DiagnosticFinding[];
}

// ---------- Dual boot (src-tauri/src/dualboot.rs) — somente leitura ----------
export type OsKind = "linux" | "macos" | "windows";

export interface OtherSystem {
  kind: OsKind;
  /** "Linux", "Ubuntu", "macOS", "Windows (D:)". */
  name: string;
  /** "Disco 0 (P3-256)". */
  locations: string[];
}

export interface DualBootInfo {
  /** A varredura rodou (false = não deu para ler as partições). */
  scanned: boolean;
  detected: boolean;
  systems: OtherSystem[];
  /** Algum outro sistema usa o relógio da placa-mãe em UTC (Linux/macOS). */
  utcClock: boolean;
  /** Nomes das distros lidos das entradas de boot do firmware (só com admin). */
  firmwareRead: boolean;
}

// ---------- Anti-cheats (src-tauri/src/anticheat.rs) — somente leitura ----------
export const ANTICHEAT_BLOCKED_EVENT = "anticheat-blocked";

export interface AntiCheatGate {
  faceit: boolean;
  gamersClub: boolean;
  vanguard: boolean;
}

export interface AntiCheatStatus {
  /** Joga FACEIT: cliente da FACEIT ou FACEIT AC instalado/aberto (programa instalado, serviço, exe ou processo). */
  faceit: boolean;
  /** Riot Vanguard instalado (serviços vgk / vgc). */
  vanguard: boolean;
  /** Integridade de Memória (HVCI) rodando agora. null = não deu para ler. */
  hvciRunning: boolean | null;
  /** HVCI ligado no registro: passa a valer no próximo boot. */
  hvciEnabled: boolean;
}

// ---------- Jogos (src-tauri/src/games.rs) — detecção somente leitura ----------

export type Launcher = "steam" | "epic" | "riot";

export interface InstalledGame {
  /** Id estável do jogo (ex.: "cs2"). */
  id: string;
  name: string;
  launcher: Launcher;
  /** Perfil de tweaks recomendado (id de TweakProfile). */
  profileId: string;
  /** Pasta do jogo (só para exibir). */
  installPath: string | null;
}

// ---------- Benchmark do CS2 (src-tauri/src/cs2bench) ----------
// Exceção aprovada: só edita cs2_video.txt (gráficos e tela) e, no cs2_machine_convars.vcfg, o contraste dos
// jogadores e os limites de FPS (os perfis põem fps_max em 999), com backup.
export const CS2BENCH_PROGRESS_EVENT = "cs2bench://progress";
/** Fim de cs2bench_run/cs2bench_resume (para reconectar depois de recarregar a tela). */
export const CS2BENCH_DONE_EVENT = "cs2bench://done";
/** A tarefa de retomada abriu o app de novo com ele já aberto (single-instance repassou o pedido). */
export const CS2BENCH_RESUME_REQUESTED_EVENT = "cs2bench://resume-requested";

/** applying = interrompido enquanto aplicava o perfil (parte pode ter sido aplicada). */
export type Cs2BenchStage = "before" | "applying" | "awaitingRestart" | "after";
export type Cs2BenchPhase =
  | "checking"
  | "preparing"
  | "launching"
  | "benchmarking"
  | "closing"
  | "closeManually"
  | "restorePoint"
  | "applyingVideo"
  | "applyingWindows"
  | "waitingSteam"
  | "settling"
  | "finishing";

export interface Cs2BenchProgress {
  phase: Cs2BenchPhase;
  /** Antes/depois (null fora das rodadas). */
  stage: Cs2BenchStage | null;
  round: number;
  totalRounds: number;
  message: string;
  needsFocus: boolean;
  /** 0 a 100 (benchmark inteiro). */
  percent: number;
}

export type Cs2BlockerId =
  | "notInstalled"
  | "noConfig"
  /** A pasta de configurações passa por junção, link simbólico ou subst (o FreeBoost só grava no caminho real). */
  | "configLinked"
  /** cs2_video.txt ou cs2_machine_convars.vcfg marcado como somente leitura. */
  | "configReadOnly"
  | "invalidVideo"
  /** O appmanifest diz que o CS2 precisa atualizar. */
  | "cs2Update"
  | "notAdmin"
  | "steamClosed"
  | "steamLoggedOut"
  | "cs2Open"
  | "faceitOpen"
  | "gamersClubOpen"
  | "mapMissing";

export interface Cs2Blocker {
  id: Cs2BlockerId;
  message: string;
}

export interface Cs2VideoSetting {
  key: string;
  /** Nome no menu do jogo. */
  label: string;
  value: string;
  valueLabel: string;
  options: { value: string; label: string }[];
  currentValueLabel: string | null;
  /** Só gravado com GPU NVIDIA (Reflex). */
  nvidiaOnly: boolean;
}

export interface Cs2VideoOverride {
  key: string;
  /** null = manter o valor atual. */
  value: string | null;
}

export interface Cs2VideoRequest {
  profileId: string;
  videoTarget: string;
  videoOverrides: Cs2VideoOverride[];
  /** O que muda na tela: a do perfil com as escolhas do usuário. O benchmark não aceita. */
  screen?: Cs2ScreenEdit;
  /** Só o limite dos menus, se o usuário mudou (`Cs2BenchStatus.convars`). O benchmark não aceita. */
  convarOverrides?: Cs2VideoOverride[];
}

export interface Cs2RoundVideoRequest {
  videoTarget: string;
  round: {
    screen: Pick<Cs2Screen, "displayMode" | "width" | "height" | "aspect"> & { refreshRate: string };
    settings: Cs2FullBenchSetting[];
  };
}

/** Opção da página Vídeo que fica no cs2_machine_convars.vcfg. */
export interface Cs2ConvarSetting {
  key: string;
  /** Nome no menu do jogo. */
  label: string;
  /** null = o jogo ainda não gravou esta opção: não é editável. */
  currentValueLabel: string | null;
  options: { value: string; label: string }[];
}

export type Cs2DisplayMode = "windowed" | "fullscreen" | "fullscreenWindowed";

export interface Cs2RefreshRate {
  /** Fração exata "numerador/denominador". */
  value: string;
  hz: number;
}

export interface Cs2Size {
  width: number;
  height: number;
}

/** Resolução que o monitor aceita. */
export interface Cs2Resolution extends Cs2Size {
  /** 0 = 4:3, 1 = 16:9, 2 = 16:10. */
  aspect: number;
  /** Da maior para a menor. */
  rates: Cs2RefreshRate[];
}

/** A tela do CS2 no arquivo agora e o que dá para escolher. */
export interface Cs2Screen extends Cs2Size {
  displayMode: Cs2DisplayMode;
  aspect: number;
  /** null = o Windows decide (janela). */
  refreshRate: Cs2RefreshRate | null;
  /** Vazio = não deu para saber os modos do monitor. */
  resolutions: Cs2Resolution[];
}

/** Ausente = manter o valor atual. */
export interface Cs2ScreenEdit {
  displayMode?: Cs2DisplayMode;
  resolution?: Cs2Size;
  refreshRate?: string;
}

/** Escolhas do usuário na tela. Ausente = a do perfil; null = manter o valor atual. */
export interface Cs2ScreenDraft {
  displayMode?: Cs2DisplayMode | null;
  resolution?: Cs2Size | null;
  refreshRate?: string;
}

/** A tela que o perfil usa. */
export interface Cs2ScreenPreset {
  displayMode: Cs2DisplayMode;
  /** null = manter a resolução atual quando não há modos conhecidos. */
  resolution: Cs2Size | null;
}

export interface Cs2Profile {
  id: string;
  name: string;
  description: string;
  /** Perfil de otimizações do Windows aplicado junto (id de TweakProfile). */
  windowsProfileId: string;
  /** Valores ainda não confirmados pelo dono. */
  provisional: boolean;
  screen: Cs2ScreenPreset;
  settings: Cs2VideoSetting[];
}

export interface Cs2PendingBench {
  profileId: string;
  profileName: string;
  stage: Cs2BenchStage;
  startedAt: number;
  /** Com stage "awaitingRestart": o PC já reiniciou (dá para continuar); false = falta reiniciar. */
  restartDone: boolean;
}

/** fps_max pendente que não dá para restaurar sozinho. */
export interface Cs2FpsRestoreProblem {
  /** Por que falhou (só nomes de arquivo, sem SteamID). */
  reason: string;
  /** Valor que deveria voltar (null = a linha não existia). */
  fpsMaxOriginal: string | null;
  /** Backup do cs2_machine_convars.vcfg (ou a pasta de backups) na pasta do FreeBoost. */
  backupPath: string | null;
}

export interface Cs2BenchStatus {
  fullRestorePending: boolean;
  fullPlan: Cs2FullBenchPlan | null;
  fullReport: Cs2FullBenchReport | null;
  installed: boolean;
  steamLoggedIn: boolean;
  gpuVendor: "nvidia" | "amd" | "other" | null;
  /** Vazio = pode começar. */
  blockers: Cs2Blocker[];
  videoBlockers: Cs2Blocker[];
  /** Token opaco da conta Steam da prévia ou do backup exibido. */
  videoTarget: string | null;
  /** null = arquivo não lido ou sem as chaves esperadas. */
  screen: Cs2Screen | null;
  videoSettings: Cs2FullBenchSetting[];
  /** Vazio = arquivo não lido. */
  convars: Cs2ConvarSetting[];
  /** Benchmark esperando o reinício (ou interrompido) para continuar. */
  pending: Cs2PendingBench | null;
  /** O fps_max original ainda não foi restaurado (o CS2 estava aberto); o app tenta de novo. */
  fpsRestorePending: boolean;
  /** Pendentes que falharam por um motivo que não passa sozinho (dá para descartar). */
  fpsRestoreProblems: Cs2FpsRestoreProblem[];
  /** Aberto pela tarefa de retomada sem o PC ter reiniciado de verdade: pedir para reiniciar (não desligar). */
  openedWithoutRestart: boolean;
  running: boolean;
  /** Há backup do cs2_video.txt para reverter (segundos Unix). */
  videoBackupAt: number | null;
  profiles: Cs2Profile[];
  rounds: number;
}

export interface Cs2BenchRequest {
  profileId: string;
  videoTarget?: string;
  videoOverrides?: Cs2VideoOverride[];
  /** Toggles do perfil do Windows escolhidos (o backend aceita só os do perfil). */
  changes: TweakChange[];
  actions: string[];
  createRestorePoint: boolean;
}

export interface VProfResult {
  avgFps: number;
  /** 1% low. */
  p1Fps: number;
  frames: number | null;
}

export interface Cs2BenchSummary {
  avgFps: number;
  p1Fps: number;
  rounds: VProfResult[];
}

export interface Cs2VideoChange {
  /** Chave do cs2_video.txt (ausente em resultados antigos). */
  key?: string;
  /** Nome da configuração no idioma atual. */
  label: string;
  from: string | null;
  to: string;
}

export interface Cs2WindowsSummary {
  applied: number;
  actionsRun: number;
  /** "Nome — erro". */
  failed: string[];
  restartRequired: boolean;
}

export interface Cs2BenchResult {
  id: string;
  profileId: string;
  profileName: string;
  startedAt: number;
  finishedAt: number;
  before: Cs2BenchSummary;
  after: Cs2BenchSummary;
  avgDeltaPct: number;
  p1DeltaPct: number;
  mapVersionBefore: number | null;
  mapVersionAfter: number | null;
  /** O mapa da Workshop mudou entre o antes e o depois. */
  mapChanged: boolean;
  restarted: boolean;
  videoChanges: Cs2VideoChange[];
  windows: Cs2WindowsSummary;
}

export interface Cs2BenchOutcome {
  /** Perfil aplicado; falta reiniciar para o "depois". */
  awaitingRestart: boolean;
  /** A tarefa de retomada foi criada (senão: abrir o app depois de reiniciar). */
  autoResume: boolean;
  windows: Cs2WindowsSummary | null;
  result: Cs2BenchResult | null;
}

/** Como o benchmark parou: a tela escolhe o título pelo kind, nunca pelo texto. */
export type Cs2BenchStopKind = "cancelled" | "cancelledPending" | "stillPending" | "roundInterrupted" | "failed";

/** Erro de cs2bench_run/cs2bench_resume (rejeição do invoke) e do CS2BENCH_DONE_EVENT. */
export interface Cs2BenchStop {
  kind: Cs2BenchStopKind;
  /** No idioma atual. */
  message: string;
}

/** Payload de CS2BENCH_DONE_EVENT. */
export interface Cs2BenchDone {
  outcome: Cs2BenchOutcome | null;
  error: Cs2BenchStop | null;
}

export interface Cs2FullBenchStop extends Cs2BenchStop {
  report?: Cs2FullBenchReport;
}

export const CS2BENCH_FULL_PROGRESS_EVENT = "cs2bench://full-progress";
export const CS2BENCH_FULL_RESTORED_EVENT = "cs2bench://full-restored";
export const CS2BENCH_FULL_LEVELS = ["quick", "detailed", "maximum"] as const;
export type Cs2FullBenchLevel = (typeof CS2BENCH_FULL_LEVELS)[number];

export const CS2BENCH_FULL_STAGES = [
  "normal",
  "light",
  "heavy",
  "nativeLow",
  "lowHigh",
  "mediumLow",
  "mediumHigh",
  "heavyNoMsaa",
  "heavyLowShadows",
  "heavyLowShaders",
  "heavyLowTextures",
  "heavyLowParticles",
  "heavyLowAo",
] as const;
export type Cs2FullBenchStage = (typeof CS2BENCH_FULL_STAGES)[number];

export type Cs2FullBenchSettingStage =
  | "heavyNoMsaa"
  | "heavyLowShadows"
  | "heavyLowShaders"
  | "heavyLowTextures"
  | "heavyLowParticles"
  | "heavyLowAo";

export interface Cs2FullBenchLevelPlan {
  configs: number;
  rounds: number;
}

export interface Cs2FullBenchPlan {
  quick: Cs2FullBenchLevelPlan;
  detailed: Cs2FullBenchLevelPlan;
  maximum: Cs2FullBenchLevelPlan;
}

export interface Cs2FullBenchProgress {
  stage: Cs2FullBenchStage;
  round: number;
  totalRounds: number;
  phase: "preparing" | "launching" | "benchmarking" | "closing" | "closeManually" | "finishing";
  elapsedSeconds: number;
  needsFocus: boolean;
}

export interface Cs2FullBenchReading {
  gpuPercent: number | null;
  gpuTemperature: number | null;
  gpuHotspot: number | null;
  gpuClock: number | null;
  gpuPower: number | null;
  vramPercent: number | null;
  vramUsedBytes: number | null;
  vramTotalBytes: number | null;
  cpuPercent: number | null;
  cpuThreads: number[];
  ramFree: number | null;
  committed: number | null;
  pageReads: number | null;
}

/** Configuração de vídeo em código; `value` nulo = ilegível no arquivo. */
export interface Cs2FullBenchSetting {
  key: string;
  value: string | null;
}

export interface Cs2FullBenchSettingLabel extends Cs2FullBenchSetting {
  label: string;
}

export interface Cs2FullBenchRound {
  /** Tela gravada para a rodada (sem a lista de modos do monitor). */
  screen: Cs2Screen | null;
  settings: Cs2FullBenchSetting[];
  fps: VProfResult;
  /** Maior FPS mantido por 1 segundo (`null` quando não medido). */
  maxFps: number | null;
  /** Menor FPS mantido por 1 segundo (`null` quando não medido). */
  minFps: number | null;
  /** Descartada da média após uma 3ª rodada formar um par mais consistente. */
  discarded: boolean;
  reading: Cs2FullBenchReading;
  samples: number;
}

export type Cs2FullBenchMonitorRating = "headroom" | "dips" | "tight" | "below";

export interface Cs2FullBenchMonitorAssessment {
  rating: Cs2FullBenchMonitorRating;
  hz: number;
  targetAvg: number;
  targetP1: number;
  recommendedStage: Cs2FullBenchStage | null;
}

export interface Cs2FullBenchCrossover {
  resolutionTested: boolean;
  resolutionDeltaPct: number | null;
  graphicsTested: boolean;
  graphicsDeltaPct: number | null;
}

export interface Cs2FullBenchSettingImpact {
  stage: Cs2FullBenchSettingStage;
  avgDeltaPct: number | null;
  p1DeltaPct: number | null;
}

export interface Cs2FullBenchReport {
  level: Cs2FullBenchLevel;
  finishedAt: number;
  partial: boolean;
  plannedConfigs: number;
  conclusion:
    | "gpu"
    | "cpu"
    | "balanced"
    | "fpsCap"
    | "gpuUnderLoad"
    | "missingTelemetry"
    | "inconsistent"
    | "noContrast";
  inconsistentStages: Cs2FullBenchStage[];
  monitorHz: number | null;
  monitor: Cs2FullBenchMonitorAssessment | null;
  stages: { stage: Cs2FullBenchStage; fps: VProfResult; rounds: Cs2FullBenchRound[] }[];
  normalIsLight: boolean;
  heavyBelowGpuLimit: boolean | null;
  lowRam: boolean | null;
  vramFull: boolean | null;
  hotGpu: boolean | null;
  crossover: Cs2FullBenchCrossover | null;
  settingImpacts: Cs2FullBenchSettingImpact[];
}

// ---------- Restauração (src-tauri/src/restore.rs) ----------
/** `restore_create_point`: `protectionOff` = a Proteção do Sistema está desligada (o FreeBoost não liga sozinho). */
export interface RestorePointResult extends ActionResult {
  protectionOff: boolean;
}

export interface RestorePoint {
  sequence: number;
  description: string;
  createdAt: string;
}

export interface BackupFile {
  name: string;
  sizeBytes: number;
  createdAt: number;
  /** Por que não pode ser apagado (ausente = pode). */
  locked?: BackupLock;
}

/** revert = original do "Reverter vídeo" · pending = operação pendente · unknown = não deu para conferir. */
export type BackupLock = "revert" | "pending" | "unknown" | "foreign";

/** cs2Video = cópia do cs2_video.txt · cs2FpsMax = cópia do cs2_machine_convars.vcfg (linha fps_max). */
export type GameBackupKind = "cs2Video" | "cs2FpsMax" | "cs2Autoexec";

/** Backup do benchmark do CS2 (`restore_list_game_backups`). Só listado: não há restauração por aqui. */
export interface GameBackupFile {
  name: string;
  kind: GameBackupKind;
  sizeBytes: number;
  /** Segundos Unix. */
  createdAt: number;
  /** É o backup original usado por "Reverter vídeo do CS2" (tela do CS2). */
  usedByRevert: boolean;
  locked?: BackupLock;
}

/** Pasta de backups que `restore_open_backups_folder` abre no Explorer. */
export type BackupFolder = "registry" | "cs2bench";

// ---------- Apps (src-tauri/src/apps.rs) ----------
export interface AppxApp {
  id: string;
  name: string;
  publisher: string;
  recommendedRemove: boolean;
  /** Última abertura registrada pelo Windows (segundos Unix). */
  lastUsed: number | null;
}

// ---------- Programas instalados (src-tauri/src/programs.rs) ----------
/** app = programa comum; runtime = biblioteca usada por outros; driver = software de hardware. */
export type ProgramKind = "app" | "runtime" | "driver";

export interface InstalledProgram {
  id: string;
  name: string;
  publisher: string;
  version: string | null;
  sizeBytes: number | null;
  /** Data de instalação (segundos Unix). */
  installedAt: number | null;
  /** Última abertura registrada pelo Windows (segundos Unix). */
  lastUsed: number | null;
  kind: ProgramKind;
  /** Anti-cheat, Steam, jogos e launchers: o FreeBoost não desinstala. */
  protected: boolean;
  /** false quando o próprio programa bloqueia a remoção (NoRemove). */
  canUninstall: boolean;
  /** Por que a desinstalação completa não vale para ele (null = disponível). */
  completeBlocked: CompleteBlock | null;
}

export type CompleteBlock = "runtime" | "driver" | "windows" | "security" | "game" | "freeBoost" | "unsupported";

/**
 * Emitido quando o desinstalador e seus descendentes fecham. Na Automática, inclui o resultado da
 * limpeza. Na Normal e Completa, pode sair de novo se a entrada do registro demorar a sumir.
 */
export const UNINSTALL_FINISHED_EVENT = "programs://uninstall-finished";
export const UNINSTALL_MANUAL_EVENT = "programs://uninstall-manual";

export interface UninstallManual {
  id: string;
  required: boolean;
}

export interface UninstallFinished {
  id: string;
  name: string;
  /** O programa sumiu da lista de instalados. */
  removed: boolean;
  /** Fechamento confirmado, processo ainda aberto ou acompanhamento inconclusivo. */
  closeStatus: "closed" | "stillOpen" | "untracked";
  /** Desinstalação completa que terminou: já dá para procurar os restos. */
  complete: boolean;
  automatic?: AutomaticUninstallFinished;
}

export interface AutomaticUninstallOptions {
  removeLeftovers: boolean;
  removeData: boolean;
}

export interface AutomaticUninstallFinished {
  restartRequired: boolean;
  cleanup:
    | { status: "blocked" | "unverified" | "failed" }
    | { status: "finished"; result: LeftoverResult; reviewAvailable: boolean }
    | null;
}

export type LeftoverKind = "folder" | "shortcut" | "registry";

/** O que sobrou de um programa (leftovers.rs). */
export interface Leftover {
  id: string;
  path: string;
  kind: LeftoverKind;
  /** null no registro. */
  sizeBytes: number | null;
  selected: boolean;
  /** Pode ter arquivos do usuário. */
  personal: boolean;
  needsAdmin: boolean;
}

export interface LeftoverReview {
  id: string;
  program: string;
  items: Leftover[];
}

export type LeftoverKeptReason =
  | "reinstalled"
  | "inUse"
  | "changed"
  | "needsAdmin"
  | "recycleFailed"
  | "failed"
  | "cancelled"
  | "uncertainOwner"
  | "settingsAndData"
  | "cleanupDisabled";

export interface LeftoverResult {
  removed: string[];
  recycledBytes: number;
  kept: { path: string; reason: LeftoverKeptReason }[];
}

export interface ProgramsReport {
  programs: InstalledProgram[];
  /** Prefetch lido (só como admin): detecta programas abertos por qualquer caminho. */
  prefetchRead: boolean;
  /** O Windows está registrando os programas abertos. */
  trackingEnabled: boolean;
}

export interface StartupItem {
  id: string;
  name: string;
  command: string;
  /** Ex.: "HKCU Run", "Pasta Inicializar", "Microsoft Store". */
  location: string;
  enabled: boolean;
  /** Anti-cheat/Steam: não pode ser desativado. */
  protected: boolean;
  /** Definido por política da empresa/escola (apps da Store): só o administrador muda. */
  managedByPolicy: boolean;
}

/** Estado da pasta cfg do CS2 para o nome de CFG digitado (cs2bench/autoexec.rs). */
export interface Cs2AutoexecStatus {
  installed: boolean;
  /** null = nome vazio ou inválido. */
  cfgFound: boolean | null;
  cfgRunsAutoexec: boolean;
  cfgHasUnbindall: boolean;
  file: "missing" | "exists" | "unsupported";
  /** O autoexec.cfg já executa a CFG digitada. */
  runsCfg: boolean;
  /** Nome no bloco do FreeBoost (null = sem bloco). */
  block: string | null;
  blockDamaged: boolean;
  createdByApp: boolean;
}
