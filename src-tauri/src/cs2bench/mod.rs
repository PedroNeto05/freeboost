//! Perfis do CS2 com benchmark antes/depois (exceção aprovada pelo dono em 2026-12-25).
//!
//! Fluxo ao escolher um perfil (Equilibrado / Desempenho / Competitivo):
//! 1. checagens (só leitura): CS2 instalado, Steam aberta e logada, CS2 fechado, FACEIT e Gamers Club
//!    fechados, mapa da Workshop baixado, config do usuário encontrada;
//! 2. backup de `cs2_machine_convars.vcfg` e leitura do `fps_max` original;
//! 3. `ROUNDS` rodadas "antes" (abre o CS2, lê o `[VProf]` do `console.log`, fecha com `WM_CLOSE`),
//!    restaurando a linha `fps_max` depois de cada uma (o mapa grava 0);
//! 4. aplica: ponto de restauração (opcional), `cs2_video.txt` (só linhas de `CS2_VIDEO_KEYS`, com
//!    backup; a tela, em `CS2_SCREEN_KEYS`, só muda pelo Aplicar, nunca aqui), contraste e `fps_max` do
//!    perfil (999, ou o que o usuário escolher) e o perfil de otimizações do Windows
//!    (`tweaks::apply_changes`). Daqui em diante é o `fps_max` do perfil que volta depois de cada rodada;
//! 5. se algum tweak pede reinício: tarefa agendada temporária + `state.json` e o app continua depois
//!    de reiniciar (`cs2bench_resume`);
//! 6. `ROUNDS` rodadas "depois", comparativo salvo em `results\`.
//!
//! Toda escrita em arquivo do jogo passa por `safety::ensure_cs2_config_edit_allowed` e é atômica
//! (`fsio`). Nunca: matar processo, abrir handle em processo (lista de processos só pelo snapshot do
//! Toolhelp, `util::processes`), injeção, memória, IFEO, afinidade/prioridade, binários/VPK,
//! `cs2_user_*`. Progresso pelo evento `cs2bench://progress`; fim pelo `cs2bench://done` (para a tela
//! se reconectar se o webview recarregar no meio).

pub(crate) mod autoexec;
mod convars;
pub(crate) mod fsio;
pub(crate) mod full;
mod gpu_vendor;
mod kv;
mod launch;
mod locate;
mod parse;
pub(crate) mod procs;

pub(crate) use launch::cs2_running as game_running;
mod resume;
mod screen;
mod state;
mod video;

use std::cell::{Cell, RefCell};
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::error::{AppError, AppResult};
use crate::safety::{self, RESUME_TASK_ARG};
use crate::tweaks::TweakChange;
use crate::util::{ActionResult, blocking};
use locate::Paths;
use parse::VProfResult;
use state::{
    BenchState, Cs2BenchResult, FpsProblem, FpsRestore, Stage, Summary, VideoBackup, VideoBackupStore, WindowsSummary,
};
pub use video::Cs2Profile;

pub const PROGRESS_EVENT: &str = "cs2bench://progress";
/// Emitido quando `cs2bench_run`/`cs2bench_resume` termina (com o resultado ou o erro).
pub const DONE_EVENT: &str = "cs2bench://done";
/// A tarefa de retomada abriu uma segunda instância, que repassou o pedido para esta (single-instance).
pub const RESUME_REQUESTED_EVENT: &str = "cs2bench://resume-requested";

/// Rodadas antes e depois (resultado = média). O dono ainda vai confirmar: mude só aqui.
pub const ROUNDS: u32 = 2;
/// Espera pela Steam abrir depois do reinício.
const STEAM_WAIT: Duration = Duration::from_secs(5 * 60);
const STEAM_POLL: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });
/// Folga depois do logon para os programas de inicialização assentarem. **[a testar]**
const SETTLE_AFTER_RESTART: Duration = Duration::from_secs(60);

/// Prefixo dos backups do `cs2_machine_convars.vcfg` (só os `KEEP_CONVARS_BACKUPS` mais novos ficam).
/// A Restauração usa os prefixos para listar os backups (`restore_list_game_backups`).
pub(crate) const CONVARS_BACKUP_PREFIX: &str = "cs2_machine_convars";
/// Prefixo dos backups do `cs2_video.txt`.
pub(crate) const VIDEO_BACKUP_PREFIX: &str = "cs2_video";

// Para a Restauração: a pasta dos backups do benchmark, quem os usa e os nomes aceitos.
pub(crate) use state::{BackupsInUse, backup_dir, backups_in_use, is_simple_name as is_simple_backup_name};

/// Segura as operações do benchmark enquanto backups são apagados (`None` = há uma em curso).
pub(crate) fn hold_backups() -> Option<RunGuard> {
    RunGuard::acquire_quiet()
}

/// Para os testes de outros módulos: um `state.json` de benchmark em andamento.
#[cfg(test)]
pub(crate) mod tests_support {
    pub(crate) fn bench_state_json() -> String {
        serde_json::json!({
            "id": "1", "profileId": "competitive", "stage": "awaitingRestart", "startedAt": 1,
            "beforeRounds": [], "fpsMaxOriginal": null, "fpsMaxCaptured": true,
            "machineConvarsPath": "a", "videoPath": "b", "mapVersionBefore": null,
            "videoChanges": [], "windows": null, "restarted": false
        })
        .to_string()
    }
}

/// O backup que "Reverter" usa: o da conta logada (ou da única conta com CS2, sem ninguém logado).
/// Com várias contas e ninguém logado, o mais novo: a opção não some, e reverter pede para entrar na conta.
fn revert_backup(store: &VideoBackupStore, paths: &Paths) -> Option<VideoBackup> {
    match (paths.video(), paths.active_user) {
        (Some(video), _) => store.find(&video.to_string_lossy()),
        (None, None) => store.newest(),
        (None, Some(_)) => Ok(None),
    }
    .ok()?
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
/// O `RUNNING` atual é uma manutenção curta em segundo plano (retomar o `fps_max` na abertura):
/// trava as outras operações, mas a tela não mostra "benchmark rodando".
static QUIET: AtomicBool = AtomicBool::new(false);
/// O app foi aberto pela tarefa de retomada (direto ou repassado por uma segunda instância).
static OPENED_BY_TASK: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Tipos do contrato (espelhados em src/lib/types.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Checking,
    Preparing,
    Launching,
    Benchmarking,
    Closing,
    CloseManually,
    RestorePoint,
    ApplyingVideo,
    ApplyingWindows,
    WaitingSteam,
    Settling,
    Finishing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchProgress {
    pub phase: Phase,
    /// Antes/depois (`None` fora das rodadas).
    pub stage: Option<Stage>,
    /// Rodada atual (1..=totalRounds) da fase.
    pub round: u32,
    pub total_rounds: u32,
    pub message: String,
    pub needs_focus: bool,
    /// 0 a 100 (benchmark inteiro).
    pub percent: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Blocker {
    /// notInstalled, noConfig, configLinked, configReadOnly, cs2Update, notAdmin, steamClosed,
    /// steamLoggedOut, cs2Open, faceitOpen, gamersClubOpen, mapMissing
    pub id: String,
    pub message: String,
}

/// `fps_max` pendente que não dá para restaurar sozinho (o motivo não passa com o tempo).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FpsRestoreProblem {
    /// Por que falhou (só nomes de arquivo, nunca o SteamID).
    pub reason: String,
    /// O `fps_max` que deveria voltar (`None` = a linha não existia).
    pub fps_max_original: Option<String>,
    /// Caminho completo do backup do `cs2_machine_convars.vcfg` (pasta de backups do FreeBoost).
    pub backup_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBench {
    pub profile_id: String,
    pub profile_name: String,
    pub stage: Stage,
    pub started_at: u64,
    /// Com `stage = awaitingRestart`: o PC já reiniciou depois de aplicar (dá para continuar).
    /// `false` = falta reiniciar.
    pub restart_done: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchStatus {
    pub full_restore_pending: bool,
    pub full_plan: Option<full::PlanSummary>,
    pub full_report: Option<full::Report>,
    pub installed: bool,
    pub steam_logged_in: bool,
    pub gpu_vendor: Option<gpu_vendor::GpuVendor>,
    /// Vazio = pode começar.
    pub blockers: Vec<Blocker>,
    pub video_blockers: Vec<Blocker>,
    pub video_target: Option<String>,
    /// Tela do CS2 (`None` = arquivo não lido ou sem as chaves esperadas).
    pub screen: Option<screen::Screen>,
    pub video_settings: Vec<video::VideoOverride>,
    /// Contraste e limites de FPS (vazio = arquivo não lido).
    pub convars: Vec<convars::ConvarSetting>,
    /// Benchmark esperando o reinício (ou interrompido) para continuar.
    pub pending: Option<PendingBench>,
    /// O `fps_max` original ainda não foi restaurado (o CS2 estava aberto); o app tenta de novo.
    pub fps_restore_pending: bool,
    /// Pendentes que falharam por um motivo que não passa sozinho (dá para descartar na tela).
    pub fps_restore_problems: Vec<FpsRestoreProblem>,
    /// Aberto pela tarefa de retomada sem o PC ter reiniciado de verdade (desligou e ligou, ou saiu
    /// e entrou na conta): a tela pede para reiniciar.
    pub opened_without_restart: bool,
    pub running: bool,
    /// Há backup do `cs2_video.txt` para "Reverter" (data, segundos Unix).
    pub video_backup_at: Option<u64>,
    pub profiles: Vec<Cs2Profile>,
    pub rounds: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchRequest {
    pub profile_id: String,
    /// Toggles do perfil do Windows escolhidos na tela (como no `apply_tweaks`).
    pub changes: Vec<TweakChange>,
    pub actions: Vec<String>,
    pub create_restore_point: bool,
    #[serde(default)]
    pub video_overrides: Vec<video::VideoOverride>,
    pub video_target: Option<String>,
    /// Sempre recusados (`refuse_apply_only_edits`): só o Aplicar muda a tela e o limite de FPS dos menus.
    #[serde(default)]
    pub screen: screen::ScreenEdit,
    #[serde(default)]
    pub convar_overrides: Vec<video::VideoOverride>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Cs2VideoRequest {
    Profile(ProfileVideoRequest),
    Round(RoundVideoRequest),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileVideoRequest {
    pub profile_id: String,
    pub video_target: String,
    pub video_overrides: Vec<video::VideoOverride>,
    #[serde(default)]
    pub screen: screen::ScreenEdit,
    /// Limite dos menus que o usuário mudou (`value: null` = manter). Contraste e `fps_max` vão em
    /// `video_overrides`.
    #[serde(default)]
    pub convar_overrides: Vec<video::VideoOverride>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoundVideoRequest {
    video_target: String,
    round: RoundVideo,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoundVideo {
    screen: screen::RoundScreen,
    settings: Vec<video::VideoOverride>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchOutcome {
    /// Perfil aplicado; falta reiniciar para o "depois".
    pub awaiting_restart: bool,
    /// A tarefa de retomada foi criada (senão o usuário abre o app depois de reiniciar).
    pub auto_resume: bool,
    pub windows: Option<WindowsSummary>,
    pub result: Option<Cs2BenchResult>,
}

/// Como o benchmark parou: a tela escolhe o título pelo `kind`, nunca pelo texto.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StopKind {
    /// Cancelado com tudo restaurado (inclusive o `fps_max`).
    Cancelled,
    /// Cancelado, mas o `fps_max` ficou pendente (`message` explica).
    CancelledPending,
    /// Retomada pausada ou bloqueada: o benchmark continua pendente (nada foi descartado).
    StillPending,
    /// A segunda tentativa perdeu foco ou terminou sem VProf.
    RoundInterrupted,
    /// Qualquer outro erro.
    Failed,
}

/// Erro de `cs2bench_run`/`cs2bench_resume` (e do `cs2bench://done`). `message` sai no idioma atual.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchStop {
    pub kind: StopKind,
    pub message: String,
}

impl Cs2BenchStop {
    fn new(kind: StopKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    fn should_announce(&self) -> bool {
        matches!(self.kind, StopKind::Failed | StopKind::RoundInterrupted)
    }
}

impl From<AppError> for Cs2BenchStop {
    fn from(e: AppError) -> Self {
        let kind = if matches!(e, AppError::Cancelled) {
            StopKind::Cancelled
        } else {
            StopKind::Failed
        };
        Self::new(kind, e.to_string())
    }
}

impl std::fmt::Display for Cs2BenchStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

type StopResult<T> = Result<T, Cs2BenchStop>;

/// Payload do `cs2bench://done`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchDone {
    pub outcome: Option<Cs2BenchOutcome>,
    pub error: Option<Cs2BenchStop>,
}

// ---------------------------------------------------------------------------
// Execução (um benchmark por vez)
// ---------------------------------------------------------------------------

/// Marca "rodando" enquanto vive.
pub(crate) struct RunGuard {
    quiet: bool,
}

impl RunGuard {
    fn acquire() -> AppResult<Self> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(AppError::Msg(t!("cs2bench.alreadyRunning").into_owned()));
        }
        CANCEL.store(false, Ordering::SeqCst);
        Ok(Self { quiet: false })
    }

    /// Como `acquire`, para manutenção em segundo plano (a tela não mostra "rodando").
    fn acquire_quiet() -> Option<Self> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return None;
        }
        QUIET.store(true, Ordering::SeqCst);
        CANCEL.store(false, Ordering::SeqCst);
        Some(Self { quiet: true })
    }

    /// Testes que mexem no `RUNNING`/`CANCEL` globais rodam um de cada vez.
    #[cfg(test)]
    fn acquire_for_test() -> Self {
        loop {
            if let Ok(g) = Self::acquire() {
                return g;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if self.quiet {
            QUIET.store(false, Ordering::SeqCst);
        }
        RUNNING.store(false, Ordering::SeqCst);
        CANCEL.store(false, Ordering::SeqCst);
    }
}

/// Um benchmark (ou operação do usuário) está rodando — não conta a manutenção em segundo plano.
fn busy_for_ui() -> bool {
    RUNNING.load(Ordering::SeqCst) && !QUIET.load(Ordering::SeqCst)
}

pub(crate) struct Runner {
    app: Option<AppHandle>,
    full_progress: Option<full::ProgressContext>,
    /// O CS2 aberto agora foi lançado por nós (só então a limpeza pode fechá-lo).
    launched: Cell<bool>,
    /// Pedimos para a Steam abrir o CS2 e ele ainda não apareceu (a limpeza espera por ele).
    awaiting_launch: Cell<bool>,
    /// PID único conferido nesta tentativa, mantido até o resultado da captura.
    game_pid: Cell<Option<u32>>,
    needs_focus: Cell<bool>,
    /// Último percentual emitido: a barra nunca volta (ex.: "Fechando" fora das rodadas).
    last_percent: Cell<f32>,
    /// `console.log` da rodada atual: diz quando dá para fechar o jogo.
    log: RefCell<launch::RoundLog>,
}

impl Runner {
    fn new(app: Option<AppHandle>) -> Self {
        Self {
            app,
            full_progress: None,
            launched: Cell::new(false),
            awaiting_launch: Cell::new(false),
            game_pid: Cell::new(None),
            needs_focus: Cell::new(false),
            last_percent: Cell::new(0.0),
            log: RefCell::default(),
        }
    }

    fn new_full(progress: full::ProgressContext) -> Self {
        Self {
            full_progress: Some(progress),
            ..Self::new(None)
        }
    }

    /// O jogo que lançamos fechou (ou nunca apareceu): nada nosso aberto.
    fn mark_closed(&self) {
        self.launched.set(false);
        self.awaiting_launch.set(false);
    }

    /// Progresso do benchmark inteiro: `ROUNDS` antes, 1 passo de aplicar, `ROUNDS` depois.
    fn percent(stage: Option<Stage>, phase: Phase, round: u32, frac: f32) -> f32 {
        let total = (2 * ROUNDS + 1) as f32;
        let done = match (stage, phase) {
            (Some(Stage::Before), _) => round.saturating_sub(1) as f32 + frac,
            (Some(Stage::After), _) => (ROUNDS + 1 + round.saturating_sub(1)) as f32 + frac,
            (_, Phase::RestorePoint | Phase::ApplyingVideo | Phase::ApplyingWindows) => ROUNDS as f32 + frac,
            (_, Phase::WaitingSteam | Phase::Settling) => (ROUNDS + 1) as f32,
            (_, Phase::Finishing) => total,
            _ => 0.0,
        };
        (done / total * 100.0).clamp(0.0, 100.0)
    }

    fn emit(&self, phase: Phase, stage: Option<Stage>, round: u32, frac: f32, message: &str) {
        let needs_focus = matches!(phase, Phase::Launching | Phase::Benchmarking) && self.needs_focus.get();
        if let Some(progress) = &self.full_progress {
            progress.emit_with_focus(phase, needs_focus);
            return;
        }
        let percent = Self::percent(stage, phase, round, frac).max(self.last_percent.get());
        self.last_percent.set(percent);
        let Some(app) = &self.app else { return };
        let _ = app.emit(
            PROGRESS_EVENT,
            Cs2BenchProgress {
                phase,
                stage,
                round,
                total_rounds: ROUNDS,
                message: message.to_string(),
                needs_focus,
                percent,
            },
        );
    }

    fn check_cancel(&self) -> AppResult<()> {
        if CANCEL.load(Ordering::SeqCst) {
            Err(AppError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Dorme em passos curtos, parando se o usuário cancelar.
    fn sleep(&self, d: Duration) -> AppResult<()> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.check_cancel()?;
            std::thread::sleep((end - Instant::now()).min(Duration::from_millis(250)));
        }
        self.check_cancel()
    }

    fn sleep_uncancellable(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

// ---------------------------------------------------------------------------
// Checagens (somente leitura)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct Probe {
    installed: bool,
    config_found: bool,
    /// A config existe, mas o caminho passa por junção/link simbólico/`subst` (o safety.rs recusaria
    /// gravar: as rodadas deixariam o fps_max em 0 sem poder restaurar).
    config_linked: bool,
    video_found: bool,
    video_linked: bool,
    video_read_only: bool,
    convars_read_only: bool,
    /// O CS2 precisa atualizar na Steam (o jogo não abriria direto no mapa).
    update_pending: bool,
    elevated: bool,
    steam_running: bool,
    steam_logged_in: bool,
    cs2_running: bool,
    faceit: bool,
    gamers_club: bool,
    map_installed: bool,
}

/// Arquivo com o atributo "Somente leitura" (só leitura do atributo; nunca o remove).
fn is_read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

fn probe(paths: Option<&Paths>) -> Probe {
    let snap = procs::snapshot();
    let third = procs::third_party(&snap);
    let video = paths.and_then(Paths::video).filter(|v| v.is_file());
    let convars = paths.and_then(Paths::machine_convars).filter(|m| m.is_file());
    let config_found = video.is_some() && convars.is_some();
    let real = |p: &Option<std::path::PathBuf>| {
        p.as_ref()
            .is_some_and(|p| safety::cs2_config_path_is_real(&p.to_string_lossy()))
    };
    let video_linked = video.is_some() && !real(&video);
    Probe {
        installed: paths.is_some(),
        config_found,
        config_linked: config_found && (video_linked || !real(&convars)),
        video_found: video.is_some(),
        video_linked,
        video_read_only: video.as_deref().is_some_and(is_read_only),
        convars_read_only: convars.as_deref().is_some_and(is_read_only),
        update_pending: paths.is_some_and(|p| p.update_pending),
        elevated: crate::util::is_elevated(),
        steam_running: locate::steam_pid().is_some() && procs::is_running(&snap, procs::STEAM_EXE),
        steam_logged_in: paths.is_some_and(|p| p.active_user.is_some() && p.active_user == locate::active_user()),
        // Sem conseguir conferir (lista vazia), vale como aberto: nada é gravado.
        cs2_running: procs::game_of(&snap) != procs::Game::Closed,
        faceit: third.faceit,
        gamers_club: third.gamers_club,
        map_installed: paths.is_some_and(|p| locate::map_dir(&p.workshop_dirs).is_some()),
    }
}

fn video_blockers(p: &Probe) -> Vec<Blocker> {
    let mut list = blockers(&Probe {
        config_found: p.video_found,
        config_linked: p.video_linked,
        convars_read_only: false,
        update_pending: false,
        map_installed: true,
        ..*p
    });
    if let Some(missing) = list.iter_mut().find(|b| b.id == "noConfig") {
        missing.message = t!("cs2bench.videoApply.noVideo").into_owned();
    }
    list
}

/// Identifica a conta da prévia sem enviar o SteamID à tela.
fn video_target(path: &Path) -> String {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    format!("{:016x}", HASHER.get_or_init(RandomState::new).hash_one(path))
}

fn verify_video_target(path: &Path, expected: Option<&str>) -> AppResult<()> {
    if expected.is_some_and(|expected| expected != video_target(path)) {
        return Err(AppError::Msg(t!("cs2bench.videoApply.accountChanged").into_owned()));
    }
    Ok(())
}

fn active_video(paths: &Paths) -> Option<std::path::PathBuf> {
    paths.active_user.filter(|id| Some(*id) == locate::active_user())?;
    paths.video()
}

fn check_live_video(path: &Path) -> AppResult<()> {
    let paths = locate::locate();
    let current = paths.as_ref().and_then(active_video);
    check_video_path(path, current, &video_blockers(&probe(paths.as_ref())))
}

/// Como `check_live_video`, para reverter: a Steam pode estar fechada.
fn check_revert_video(path: &Path) -> AppResult<()> {
    let paths = locate::locate();
    let current = paths.as_ref().and_then(Paths::video);
    check_video_path(path, current, &revert_blockers(&probe(paths.as_ref())))
}

fn check_video_path(path: &Path, current: Option<std::path::PathBuf>, list: &[Blocker]) -> AppResult<()> {
    if !current.is_some_and(|v| same_path(&v.to_string_lossy(), path)) {
        return Err(AppError::Msg(t!("cs2bench.videoApply.accountChanged").into_owned()));
    }
    ensure_unblocked(list)
}

/// Reverter só volta linhas de um arquivo já localizado: não precisa da Steam aberta nem de administrador.
fn revert_blockers(p: &Probe) -> Vec<Blocker> {
    let mut list = video_blockers(&Probe {
        elevated: true,
        steam_running: true,
        steam_logged_in: true,
        ..*p
    });
    if let Some(open) = list.iter_mut().find(|b| b.id == "cs2Open") {
        open.message = t!("cs2bench.revert.closeCs2").into_owned();
    }
    list
}

/// O que impede o benchmark de começar (puro, para testar). Vazio = pode começar. A mensagem sai
/// no idioma atual (o status é consultado de novo quando o idioma muda).
fn blockers(p: &Probe) -> Vec<Blocker> {
    let b = |id: &str, key: &str| Blocker {
        id: id.into(),
        message: t!(key).into_owned(),
    };
    if !p.installed {
        return vec![b("notInstalled", "cs2bench.blocker.notInstalled")];
    }
    let mut out = Vec::new();
    if !p.elevated {
        out.push(b("notAdmin", "cs2bench.blocker.notAdmin"));
    }
    if !p.steam_running {
        out.push(b("steamClosed", "cs2bench.blocker.steamClosed"));
    } else if !p.steam_logged_in {
        out.push(b("steamLoggedOut", "cs2bench.blocker.steamLoggedOut"));
    }
    if p.steam_logged_in && !p.config_found {
        out.push(b("noConfig", "cs2bench.blocker.noConfig"));
    }
    if p.config_found && p.config_linked {
        out.push(b("configLinked", "cs2bench.blocker.configLinked"));
    }
    if p.config_found && (p.video_read_only || p.convars_read_only) {
        let key = match (p.video_read_only, p.convars_read_only) {
            (true, true) => "cs2bench.blocker.configReadOnly.both",
            (true, false) => "cs2bench.blocker.configReadOnly.video",
            _ => "cs2bench.blocker.configReadOnly.convars",
        };
        out.push(b("configReadOnly", key));
    }
    if p.update_pending {
        out.push(b("cs2Update", "cs2bench.blocker.cs2Update"));
    }
    if p.cs2_running {
        out.push(b("cs2Open", "cs2bench.blocker.cs2Open"));
    }
    if p.faceit {
        out.push(b("faceitOpen", "cs2bench.blocker.faceitOpen"));
    }
    if p.gamers_club {
        out.push(b("gamersClubOpen", "cs2bench.blocker.gamersClubOpen"));
    }
    if !p.map_installed {
        out.push(b("mapMissing", "cs2bench.blocker.mapMissing"));
    }
    out
}

/// Recusa com todas as mensagens se houver algum bloqueio.
fn ensure_unblocked(list: &[Blocker]) -> AppResult<()> {
    if list.is_empty() {
        return Ok(());
    }
    Err(AppError::Msg(
        list.iter().map(|b| b.message.as_str()).collect::<Vec<_>>().join(" "),
    ))
}

/// O PC reiniciou de verdade desde o pedido de reinício deste benchmark?
fn restarted(s: &BenchState, boot_now: state::BootMark) -> bool {
    state::rebooted_since(s.boot_time_at_apply, s.boot_id_at_apply, boot_now)
}

fn pending_of(s: &BenchState, boot_now: state::BootMark) -> PendingBench {
    PendingBench {
        profile_id: s.profile_id.clone(),
        profile_name: video::profile_name(&s.profile_id).unwrap_or_else(|| "CS2".into()),
        stage: s.stage,
        started_at: s.started_at,
        restart_done: s.stage == Stage::AwaitingRestart && restarted(s, boot_now),
    }
}

/// Mesmo arquivo (sem diferenciar maiúsculas e `/`/`\`).
fn same_path(a: &str, b: &Path) -> bool {
    state::same_path_str(a, &b.to_string_lossy())
}

/// Erro da retomada que não descarta nada: avisa que o benchmark continua pendente.
fn still_pending(e: AppError) -> Cs2BenchStop {
    Cs2BenchStop::new(
        StopKind::StillPending,
        t!("cs2bench.stillPending", error = e.to_string().trim_end()),
    )
}

/// Defesa em profundidade: os caminhos guardados no `state.json` têm que ser os da conta e da
/// instalação localizadas agora (não confiar só no arquivo).
fn ensure_state_matches(st: &BenchState, paths: &Paths) -> AppResult<()> {
    let ok = paths
        .machine_convars()
        .is_some_and(|p| same_path(&st.machine_convars_path, &p))
        && paths.video().is_some_and(|p| same_path(&st.video_path, &p));
    if ok {
        Ok(())
    } else {
        Err(AppError::Msg(t!("cs2bench.accountChanged").into_owned()))
    }
}

fn status_blocking() -> Cs2BenchStatus {
    let paths = locate::locate();
    let p = probe(paths.as_ref());
    let video_path = paths.as_ref().and_then(Paths::video);
    let current = video_path
        .as_deref()
        .filter(|_| p.steam_logged_in && p.video_found && !p.video_linked)
        .and_then(|v| read_config(&v.to_string_lossy()).ok());
    let video_backup = paths.as_ref().and_then(|p| revert_backup(&VideoBackupStore::open(), p));
    let video_target = video_path
        .as_deref()
        .filter(|_| current.is_some())
        .or_else(|| {
            video_backup
                .as_ref()
                .filter(|_| !p.steam_logged_in)
                .map(|b| Path::new(&b.target))
        })
        .map(video_target);
    let mut video_blockers = video_blockers(&p);
    if video_blockers.is_empty() && current.is_none() {
        video_blockers.push(Blocker {
            id: "invalidVideo".into(),
            message: t!("cs2bench.videoApply.invalidVideo").into_owned(),
        });
    }
    let running = busy_for_ui();
    let boot = state::boot_mark();
    let bench = state::load_state();
    let restores = state::load_fps_restores().unwrap_or_default();
    let opened_without_restart = OPENED_BY_TASK.load(Ordering::SeqCst)
        && bench
            .as_ref()
            .is_some_and(|s| s.stage == Stage::AwaitingRestart && !restarted(s, boot));
    let machine_convars = paths
        .as_ref()
        .and_then(Paths::machine_convars)
        .filter(|_| current.is_some())
        .and_then(|c| read_config(&c.to_string_lossy()).ok());
    let screen = current
        .as_deref()
        .and_then(|text| screen::read(text, screen::monitor_modes));
    let full_plan = current
        .as_deref()
        .zip(screen.as_ref())
        .and_then(|(text, display)| full::plan_summary(text, display));
    let full_report = full::load_saved_report();
    let profiles = video::profiles(current.as_deref(), machine_convars.as_deref(), screen.as_ref());
    Cs2BenchStatus {
        full_restore_pending: full::pending(),
        full_plan,
        full_report,
        installed: p.installed,
        steam_logged_in: p.steam_logged_in,
        gpu_vendor: current.as_deref().and_then(gpu_vendor::read),
        blockers: blockers(&p),
        video_blockers,
        video_target,
        screen,
        video_settings: current.as_deref().map(video::recorded_settings).unwrap_or_default(),
        convars: machine_convars.as_deref().map(convars::settings).unwrap_or_default(),
        // Enquanto roda, o estado é do benchmark em andamento (não é "pendente").
        pending: if running {
            None
        } else {
            bench.as_ref().map(|s| pending_of(s, boot))
        },
        fps_restore_pending: !restores.is_empty(),
        fps_restore_problems: problems_of(&restores, state::backup_dir),
        opened_without_restart,
        running,
        video_backup_at: video_backup.map(|b| b.saved_at),
        profiles,
        rounds: ROUNDS,
    }
}

// ---------------------------------------------------------------------------
// Arquivos do jogo (sempre pela checagem do safety.rs)
// ---------------------------------------------------------------------------

fn read_config(path: &str) -> AppResult<String> {
    if safety::cs2_config_kind(path).is_none() {
        // Caminho completo só no log (a tela não mostra o SteamID).
        eprintln!("cs2bench: leitura recusada em {path}");
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned());
        return Err(AppError::AntiCheatProtected(
            t!("cs2bench.configNotAllowed", file = name.unwrap_or_default()).into_owned(),
        ));
    }
    let text = std::fs::read_to_string(path)?;
    kv::validate(&text)?;
    Ok(text)
}

/// Grava `new` no lugar de `old`, só se o safety.rs aprovar o caminho e as linhas alteradas.
/// Atômico (temporário + renomeação); logo antes da troca, confere de novo o caminho e se o
/// arquivo ainda é o `old` lido (o jogo pode ter gravado no meio).
fn write_config(path: &str, old: &str, new: &str) -> AppResult<()> {
    write_config_checked(path, old, new, || Ok(()))
}

fn write_config_checked(path: &str, old: &str, new: &str, check: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    write_config_rereading(path, old, new, check, |path| std::fs::read_to_string(path))
}

fn write_config_rereading(
    path: &str,
    old: &str,
    new: &str,
    check: impl FnOnce() -> AppResult<()>,
    reread: impl FnOnce(&str) -> std::io::Result<String>,
) -> AppResult<()> {
    if old == new {
        return Ok(());
    }
    procs::ensure_game_closed()?;
    safety::ensure_cs2_config_edit_allowed(path, old, new)?;
    kv::validate(new)?;
    fsio::atomic_replace(Path::new(path), new.as_bytes(), || {
        check()?;
        safety::ensure_cs2_config_edit_allowed(path, old, new)?;
        if reread(path)? != old {
            return Err(AppError::Msg(t!("cs2bench.configChangedWhileWriting").into_owned()));
        }
        // O jogo pode ter aberto durante a leitura. A checagem fica por último, antes da troca.
        procs::ensure_game_closed()
    })
}

/// Desfaz o 0 que o mapa gravou em `fps_max` e em `cl_hud_telemetry_frametime_show`, preservando
/// escolhas feitas depois. Se `fps_max` sumiu e havia um valor, ela é inserida de volta; a telemetria
/// só muda em linha existente. `original` = o valor que deve ficar (`fps_max_target`).
fn restore_fps_value(path: &str, original: Option<&str>, telemetry_original: Option<&str>) -> AppResult<()> {
    let old = read_config(path)?;
    let restored = with_fps_restored(&old, original);
    let restored = with_telemetry_restored(&restored, telemetry_original);
    write_config(path, &old, &restored)
}

/// O conteúdo com o `fps_max` de volta; um limite diferente de 0 fica como está. Puro.
fn with_fps_restored(current: &str, original: Option<&str>) -> String {
    let fps = convars::FPS_MAX;
    if kv::values(current, fps).any(|value| value != "0") {
        return current.to_owned();
    }
    match original {
        Some(value) => kv::set_or_insert(current, fps, value),
        None => kv::remove_key(current, fps),
    }
}

/// O conteúdo com `cl_hud_telemetry_frametime_show` de volta, só desfazendo o 0 do mapa numa linha
/// existente. Nunca insere, nunca remove e nunca altera um valor diferente de 0. Puro.
fn with_telemetry_restored(current: &str, original: Option<&str>) -> String {
    let key = convars::TELEMETRY;
    let Some(value) = original.filter(|&v| v != "0" && safety::cs2_convar_value_allowed(key, v)) else {
        return current.to_owned();
    };
    let mut values = kv::values(current, key);
    if values.next() != Some("0") || values.any(|v| v != "0") {
        return current.to_owned();
    }
    kv::set_values(current, &[(key, value)], false)
}

/// `fps_max` original para restaurar depois das rodadas. Um valor que o safety.rs não deixaria gravar de
/// volta para o teste antes de abrir o jogo.
fn capturable_fps(convars: &str) -> AppResult<Option<String>> {
    let value = kv::get_value(convars, convars::FPS_MAX);
    if let Some(v) = value
        .as_deref()
        .filter(|v| !safety::cs2_convar_value_allowed(convars::FPS_MAX, v))
    {
        return Err(AppError::Msg(
            t!("cs2bench.invalidFormat", error = format!("fps_max \"{v}\"")).into_owned(),
        ));
    }
    Ok(value)
}

/// `cl_hud_telemetry_frametime_show` original para restaurar depois das rodadas. Ausente ou inesperado
/// vira `None` e nunca impede o benchmark nem o `fps_max`.
fn capturable_telemetry(convars: &str) -> Option<String> {
    let mut values = kv::values(convars, convars::TELEMETRY);
    let first = values.next()?;
    if values.any(|v| v != first) || !safety::cs2_convar_value_allowed(convars::TELEMETRY, first) {
        return None;
    }
    Some(first.to_owned())
}

/// O `fps_max` que tem que ficar depois de uma rodada: o do perfil já aplicado ou, sem ele, o original.
fn fps_max_target(s: &BenchState) -> Option<&str> {
    s.fps_max_applied.as_deref().or(s.fps_max_original.as_deref())
}

/// Volta as linhas `fps_max` e `cl_hud_telemetry_frametime_show` (o mapa grava 0). Só com o jogo fechado.
fn restore_fps_max(s: &BenchState) -> AppResult<()> {
    if !s.fps_max_captured {
        return Ok(());
    }
    restore_fps_value(
        &s.machine_convars_path,
        fps_max_target(s),
        s.telemetry_original.as_deref(),
    )
}

/// Na retomada, antes das rodadas "depois": limite e telemetria escolhidos depois do Aplicar são os que
/// voltam no fim. `zero_is_choice` = nenhuma rodada rodou desde o Aplicar, então até o 0 é do usuário
/// (e não do mapa).
fn adopt_fps_choice(s: &mut BenchState, zero_is_choice: bool) -> AppResult<()> {
    if !s.fps_max_captured {
        return Ok(());
    }
    let text = read_config(&s.machine_convars_path)?;
    let current = kv::get_value(&text, convars::FPS_MAX).filter(|v| {
        safety::cs2_convar_value_allowed(convars::FPS_MAX, v) && (zero_is_choice || v.parse() != Ok(0.0_f64))
    });
    if current.is_some() {
        s.fps_max_applied = current;
    }
    let telemetry = capturable_telemetry(&text).filter(|v| zero_is_choice || v != "0");
    if telemetry.is_some() {
        s.telemetry_original = telemetry;
    }
    Ok(())
}

/// O que ainda pode estar zerado pelo mapa. Aplicando ou esperando o reinício, nenhuma rodada rodou desde
/// a última restauração: um 0 no arquivo é escolha do usuário e não se mexe.
fn fps_restore_of(s: &BenchState) -> Option<FpsRestore> {
    let rounds = matches!(s.stage, Stage::Before | Stage::After);
    (s.fps_max_captured && rounds).then(|| FpsRestore {
        machine_convars_path: s.machine_convars_path.clone(),
        fps_max_original: fps_max_target(s).map(str::to_owned),
        telemetry_original: s.telemetry_original.clone(),
        backup_file: s.convars_backup.clone(),
        problem: None,
        problem_code: None,
    })
}

/// Falha que não passa sozinha (tentar de novo não adianta): arquivo recusado pelo safety.rs,
/// formato inesperado, somente leitura, arquivo sumiu. Puro, para testar. `invalid_format` diz se o
/// arquivo está em formato inesperado agora (checado pela estrutura, nunca pelo texto do erro).
fn lasting_problem(e: &AppError, invalid_format: impl FnOnce() -> bool) -> Option<FpsProblem> {
    match e {
        AppError::AntiCheatProtected(_) => Some(FpsProblem::Protected),
        AppError::Io(io) => match io.kind() {
            std::io::ErrorKind::PermissionDenied => Some(FpsProblem::AccessDenied),
            std::io::ErrorKind::NotFound => Some(FpsProblem::Missing),
            _ => None,
        },
        AppError::Msg(_) if invalid_format() => Some(FpsProblem::InvalidFormat),
        _ => None,
    }
}

/// A config do CS2 em `path` existe e não é KeyValues válido (só leitura, e só de config liberada).
fn config_has_invalid_format(path: &str) -> bool {
    safety::cs2_config_kind(path).is_some()
        && std::fs::read_to_string(path).is_ok_and(|text| kv::validate(&text).is_err())
}

/// Tenta restaurar um `fps_max` agora. `Ok(true)` = resolvido; `Ok(false)` = ainda não dá (CS2
/// aberto, outra conta logada ou falha passageira); `Err(motivo)` = falha que não passa sozinha.
fn try_restore(r: &FpsRestore, paths: Option<&Paths>, game_open: bool) -> Result<bool, FpsProblem> {
    let same_account = paths
        .and_then(Paths::machine_convars)
        .is_some_and(|p| same_path(&r.machine_convars_path, &p));
    if game_open || !same_account {
        return Ok(false);
    }
    match restore_fps_value(
        &r.machine_convars_path,
        r.fps_max_original.as_deref(),
        r.telemetry_original.as_deref(),
    ) {
        Ok(()) => Ok(true),
        Err(e) => match lasting_problem(&e, || config_has_invalid_format(&r.machine_convars_path)) {
            Some(problem) => {
                eprintln!("cs2bench: fps_max não pode ser restaurado sozinho: {e}");
                Err(problem)
            }
            None => {
                eprintln!("cs2bench: fps_max ainda não restaurado: {e}");
                Ok(false)
            }
        },
    }
}

/// Restaura o `fps_max` agora, ou deixa pendente (`fps-restore.json`, um por conta) se o CS2
/// estiver aberto, a conta for outra ou a gravação falhar. `true` = restaurado (ou nada a restaurar).
fn restore_or_defer(r: Option<FpsRestore>, paths: Option<&Paths>) -> bool {
    let Some(mut r) = r else { return true };
    let game_open = procs::game() != procs::Game::Closed;
    let done = match try_restore(&r, paths, game_open) {
        Ok(true) => true,
        Ok(false) => false,
        Err(problem) => {
            r.set_problem(problem);
            false
        }
    };
    update_fps_restores(|list| {
        if done {
            list.retain(|x| !state::same_path_str(&x.machine_convars_path, &r.machine_convars_path));
        } else {
            state::upsert_fps_restore(list, r);
        }
    });
    done
}

/// Muda os pendentes em disco (melhor esforço). Arquivo ilegível fica como está.
fn update_fps_restores(change: impl FnOnce(&mut Vec<FpsRestore>)) {
    let saved = state::load_fps_restores().and_then(|mut list| {
        change(&mut list);
        state::save_fps_restores(&list)
    });
    if let Err(e) = saved {
        eprintln!("cs2bench: fps_max pendente não foi salvo: {e}");
    }
}

/// Deixa `r` pendente mesmo que já tenha sido restaurado agora (ex.: o CS2 que pedimos para abrir
/// ainda pode aparecer e gravar 0): a próxima abertura do app confere de novo.
fn keep_pending(r: FpsRestore) {
    update_fps_restores(|list| state::upsert_fps_restore(list, r));
}

/// Tenta de novo os `fps_max` pendentes. `true` = nada pendente agora.
fn retry_fps_restore(paths: Option<&Paths>) -> bool {
    // Ilegível: pode haver pendente.
    let Ok(list) = state::load_fps_restores() else {
        return false;
    };
    if list.is_empty() {
        return true;
    }
    let game_open = procs::game() != procs::Game::Closed;
    let left = restore_all(list, paths, game_open);
    let _ = state::save_fps_restores(&left);
    left.is_empty()
}

/// Restaura o que der e devolve o que continua pendente.
fn restore_all(list: Vec<FpsRestore>, paths: Option<&Paths>, game_open: bool) -> Vec<FpsRestore> {
    let mut left = Vec::new();
    for mut r in list {
        match try_restore(&r, paths, game_open) {
            Ok(true) => {}
            Ok(false) => left.push(r),
            Err(problem) => {
                r.set_problem(problem);
                left.push(r);
            }
        }
    }
    left
}

/// Pendente com problema, para a tela (motivo + onde está o backup; sem o caminho do jogo).
/// `backups` = pasta dos backups do benchmark (`state::backup_dir()`).
fn problem_of(r: &FpsRestore, backups: &Path) -> Option<FpsRestoreProblem> {
    let reason = r.problem_reason()?;
    let backup_path = r
        .backup_file
        .as_deref()
        .filter(|f| state::is_simple_name(f))
        .map(|f| backups.join(f))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        // Sem o arquivo exato, a pasta dos backups ajuda a achar o mais recente.
        .or_else(|| Some(backups.to_string_lossy().into_owned()));
    Some(FpsRestoreProblem {
        reason,
        fps_max_original: r.fps_max_original.clone(),
        backup_path,
    })
}

/// Os pendentes que não passam sozinhos (a pasta de backups só é consultada se houver algum).
fn problems_of(restores: &[FpsRestore], backups: impl FnOnce() -> std::path::PathBuf) -> Vec<FpsRestoreProblem> {
    if !restores.iter().any(FpsRestore::has_problem) {
        return Vec::new();
    }
    let backups = backups();
    restores.iter().filter_map(|r| problem_of(r, &backups)).collect()
}

fn backup_file(src: &Path, prefix: &str, ext: &str) -> AppResult<String> {
    let name = format!("{prefix}-{}.{ext}", crate::util::timestamp());
    std::fs::copy(src, state::backup_dir().join(&name))?;
    Ok(name)
}

fn video_edits<'a>(
    profile_id: &str,
    current: &str,
    overrides: &'a [video::VideoOverride],
) -> AppResult<Vec<(&'static str, &'a str)>> {
    video::edits_for(profile_id, current, overrides)
        .ok_or_else(|| AppError::Msg(t!("cs2bench.videoApply.invalidSettings").into_owned()))
}

fn convar_edits<'a>(
    current: &str,
    overrides: &'a [video::VideoOverride],
    limits: &'a [video::VideoOverride],
) -> AppResult<Vec<(&'static str, &'a str)>> {
    convars::edits_for(current, overrides, limits)
        .ok_or_else(|| AppError::Msg(t!("cs2bench.videoApply.invalidConvars").into_owned()))
}

/// O que gravar: perfil, ajustes do usuário (com contraste e `fps_max`) e, só no Aplicar, a tela e o limite
/// dos menus.
struct VideoChoice<'a> {
    profile_id: &'a str,
    overrides: &'a [video::VideoOverride],
    screen: &'a screen::ScreenEdit,
    convars: &'a [video::VideoOverride],
}

enum VideoSource<'a> {
    Profile(&'a VideoChoice<'a>),
    Round(&'a RoundVideo),
}

/// O que foi gravado: as mudanças das configurações do perfil e se o `cs2_machine_convars.vcfg` também mudou.
#[derive(Debug, PartialEq)]
struct Applied {
    video: Vec<video::VideoChange>,
    convars: bool,
    /// `fps_max` que o perfil deixou no arquivo (`None` = o do usuário continua).
    fps_max: Option<String>,
}

/// Uma edição do `cs2_machine_convars.vcfg` já conferida, pronta para gravar.
struct ConvarsEdit {
    path: String,
    old: String,
    new: String,
}

impl ConvarsEdit {
    /// `None` = nada muda. Confere tudo o que dá para conferir antes de gravar qualquer arquivo.
    fn new(video_path: &str, make: impl FnOnce(&str) -> AppResult<String>) -> AppResult<Option<Self>> {
        // Sempre o arquivo ao lado do `cs2_video.txt`: a mesma conta.
        let path = Path::new(video_path).with_file_name("cs2_machine_convars.vcfg");
        let read_only = is_read_only(&path);
        let path = path.to_string_lossy().into_owned();
        let old = read_config(&path)?;
        let new = make(&old)?;
        if new == old {
            return Ok(None);
        }
        if read_only {
            return Err(AppError::Msg(
                t!("cs2bench.blocker.configReadOnly.convars").into_owned(),
            ));
        }
        kv::validate(&new)?;
        safety::ensure_cs2_config_edit_allowed(&path, &old, &new)?;
        Ok(Some(Self { path, old, new }))
    }

    /// Devolve o arquivo ao que era, se ele chegou a mudar. `false` = continua mudado.
    fn undo(&self, check: impl FnOnce() -> AppResult<()>) -> bool {
        if !safety::cs2_config_path_is_real(&self.path) {
            return false;
        }
        let Ok(now) = read_config(&self.path) else { return false };
        let restored = if now == self.new {
            self.old.clone()
        } else if let Some(restored) = kv::undo_values(&now, &self.old, &self.new, safety::CS2_MACHINE_CONVARS_KEYS) {
            restored
        } else {
            return false;
        };
        write_config_checked(&self.path, &now, &restored, check).is_ok()
    }
}

/// O segundo arquivo falhou e o estado final não foi confirmado: indica como recuperar os ajustes.
fn half_done(e: &AppError) -> AppError {
    AppError::Msg(t!("cs2bench.videoApply.convarsOnly", error = e.to_string().trim_end()).into_owned())
}

fn apply_video_settings(path: &str, source: VideoSource) -> AppResult<Applied> {
    apply_video_in(&VideoBackupStore::open(), path, source, screen::monitor_modes, || {
        check_live_video(Path::new(path))
    })
}

fn apply_video_in(
    store: &VideoBackupStore,
    path: &str,
    source: VideoSource,
    monitor_modes: impl Fn(u32) -> screen::MonitorModes,
    check: impl Fn() -> AppResult<()>,
) -> AppResult<Applied> {
    check()?;
    let old = read_config(path)?;
    let unsupported = || AppError::Msg(t!("cs2bench.videoApply.unsupportedScreen").into_owned());
    let invalid = || AppError::Msg(t!("cs2bench.videoApply.invalidSettings").into_owned());
    // O monitor é consultado de novo aqui: a lista mostrada na tela pode estar velha.
    let (mut edits, screen_edits) = match source {
        VideoSource::Profile(choice) => (
            video_edits(choice.profile_id, &old, choice.overrides)?,
            if choice.screen.is_empty() {
                Vec::new()
            } else {
                screen::read(&old, monitor_modes)
                    .and_then(|s| screen::edits_for(&s, choice.screen))
                    .ok_or_else(unsupported)?
            },
        ),
        VideoSource::Round(round) => {
            let edits = video::round_edits(&old, &round.settings).ok_or_else(invalid)?;
            let screen = screen::read(&old, monitor_modes)
                .and_then(|s| screen::round_edits(&s, &round.screen))
                .ok_or_else(unsupported)?;
            if edits.iter().any(|(key, _)| kv::values(&old, key).count() > 1)
                || safety::CS2_SCREEN_KEYS
                    .iter()
                    .any(|key| kv::values(&old, key).count() != 1)
            {
                return Err(invalid());
            }
            (edits, screen)
        }
    };
    edits.extend(screen_edits.iter().map(|(k, v)| (*k, v.as_str())));
    let (new, mut changes) = video::apply(&old, &edits);
    if new != old {
        kv::validate(&new)?;
        safety::ensure_cs2_config_edit_allowed(path, &old, &new)?;
    }
    let mut convar_originals: Vec<(String, String)> = Vec::new();
    let mut fps_max = None;
    let convars = if let VideoSource::Profile(choice) = source {
        ConvarsEdit::new(path, |text| {
            let edits = convar_edits(text, choice.overrides, choice.convars)?;
            convar_originals = edits
                .iter()
                .filter_map(|(k, _)| Some(((*k).to_string(), kv::get_value(text, k)?)))
                .collect();
            fps_max = convars::fps_max_target(text, choice.overrides);
            // Contraste e fps_max são do perfil: aparecem nas mudanças do resultado como as outras configurações.
            let profile: Vec<_> = edits
                .iter()
                .filter(|(k, _)| convars::is_profile_key(k))
                .copied()
                .collect();
            changes.extend(video::apply(text, &profile).1);
            Ok(kv::set_values(text, &edits, false))
        })?
    } else {
        None
    };
    // Os dois arquivos já foram conferidos. Se o vídeo falhar, tentamos desfazer as convars.
    // Backup usado nesta gravação e como ele estava antes (`None` = criado agora).
    let mut saved: Option<(VideoBackup, Option<VideoBackup>)> = None;
    let mut prepare = || {
        check()?;
        if saved.is_some() {
            return Ok(());
        }
        let before = store.find(path)?;
        let mut backup = match &before {
            Some(b) => b.clone(),
            None => store.create(path, &old)?,
        };
        saved = Some((backup.clone(), before));
        // A tela guarda o valor de antes da primeira mudança do app, que pode vir depois do backup.
        for (key, value) in screen::originals(&old, &screen_edits) {
            if !backup.screen.iter().any(|(k, _)| k == &key) {
                backup.screen.push((key, value));
            }
        }
        let missing_convars: Vec<_> = convar_originals
            .iter()
            .filter(|(key, _)| !backup.convars.iter().any(|(k, _)| k == key))
            .cloned()
            .collect();
        backup.convars.extend(missing_convars);
        if saved.as_ref().is_some_and(|(original, _)| *original != backup) {
            store.update(&backup)?;
        }
        Ok(())
    };
    let convars_written = match &convars {
        Some(c) => write_config_checked(&c.path, &c.old, &c.new, &mut prepare),
        None => Ok(()),
    };
    let convars_changed = convars.is_some() && convars_written.is_ok();
    let written = convars_written.and_then(|()| write_config_checked(path, &old, &new, &mut prepare));
    if let Err(e) = written {
        let video_matches_new = if new == old || (convars.is_some() && !convars_changed) {
            Some(false)
        } else if safety::cs2_config_path_is_real(path) {
            std::fs::read_to_string(path).ok().map(|now| now == new)
        } else {
            None
        };
        // Um vídeo ilegível não confirma a troca. Tenta desfazer as convars e conserva o backup.
        if video_matches_new != Some(true)
            && convars_changed
            && let Some(c) = &convars
            && (!c.undo(&check) || video_matches_new.is_none())
        {
            return Err(half_done(&e));
        }
        // Nada foi aplicado: este backup não pode virar o "original" de um Aplicar futuro.
        if let Some((backup, before)) = saved
            && video_matches_new == Some(false)
        {
            let _ = match before {
                Some(before) => store.update(&before),
                None => store.discard(&backup),
            };
        }
        return Err(e);
    }
    Ok(Applied {
        video: changes,
        convars: convars.is_some(),
        fps_max,
    })
}

fn revert_video_in(store: &VideoBackupStore, path: &str, check: impl Fn() -> AppResult<()>) -> AppResult<()> {
    check()?;
    let b = store
        .find(path)?
        .ok_or_else(|| AppError::Msg(t!("cs2bench.revert.noBackup").into_owned()))?;
    let current = read_config(path)?;
    let missing_line = |key: &str| AppError::Msg(t!("cs2bench.revert.missingLine", key = key).into_owned());
    let backup = std::fs::read_to_string(store.path_of(&b))?;
    kv::validate(&backup)?;
    let restored = video::restore_from_backup(&current, &backup);
    for key in safety::CS2_VIDEO_KEYS {
        if kv::get_value(&restored, key) != kv::get_value(&backup, key) {
            return Err(missing_line(key));
        }
    }
    // Só os grupos da tela que o app mudou.
    if let Some((key, _)) = b
        .screen
        .iter()
        .find(|(key, _)| !safety::CS2_SCREEN_KEYS.contains(&key.as_str()))
    {
        return Err(missing_line(key));
    }
    let screen: Vec<(&str, &str)> = b.screen.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let restored = kv::set_values(&restored, &screen, true);
    for (key, value) in screen {
        if kv::get_value(&restored, key).as_deref() != Some(value) {
            return Err(missing_line(key));
        }
    }
    if restored != current {
        kv::validate(&restored)?;
        safety::ensure_cs2_config_edit_allowed(path, &current, &restored)?;
    }
    let convars = if b.convars.is_empty() {
        None
    } else {
        ConvarsEdit::new(path, |text| {
            let mut restored = text.to_owned();
            for (key, value) in &b.convars {
                restored = kv::set_or_insert(&restored, key, value);
                if kv::get_value(&restored, key).as_deref() != Some(value) {
                    return Err(missing_line(key));
                }
            }
            Ok(restored)
        })?
    };
    if let Some(c) = &convars {
        write_config_checked(&c.path, &c.old, &c.new, &check)?;
    }
    if let Err(e) = write_config_checked(path, &current, &restored, &check) {
        let video_changed = !std::fs::read_to_string(path).is_ok_and(|now| now != restored);
        if !video_changed && convars.is_some_and(|c| !c.undo(&check)) {
            return Err(half_done(&e));
        }
        return Err(e);
    }
    // O vídeo já voltou: falhar aqui não pode aparecer como "não foi possível reverter".
    if let Err(e) = store.forget(path) {
        eprintln!("cs2bench: backup de vídeo revertido continua na lista: {e}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fluxo
// ---------------------------------------------------------------------------

/// Só ligar, e só o que pertence ao perfil do Windows associado ao perfil do CS2.
fn restrict_to_windows_profile(req: &mut Cs2BenchRequest) -> AppResult<()> {
    let id = video::windows_profile(&req.profile_id).ok_or_else(|| AppError::NotFound(req.profile_id.clone()))?;
    let profile = crate::tweaks::profiles::catalog()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::NotFound(id.to_string()))?;
    req.changes.retain(|c| c.enabled && profile.enable.contains(&c.id));
    req.actions.retain(|a| profile.actions.contains(a));
    Ok(())
}

/// Com outra resolução no "depois", a comparação de FPS não faria sentido. O limite dos menus não faz parte
/// do perfil: só o Aplicar muda. O `fps_max` das rodadas é sempre o do mapa (0), antes e depois.
fn refuse_apply_only_edits(req: &Cs2BenchRequest) -> AppResult<()> {
    if req.screen.is_empty() && req.convar_overrides.is_empty() {
        Ok(())
    } else {
        Err(AppError::Msg(t!("cs2bench.applyOnlyInBenchmark").into_owned()))
    }
}

/// O Aplicar grava o `fps_max` do perfil, a não ser que o usuário escolha manter o atual.
fn writes_fps_max(overrides: &[video::VideoOverride]) -> bool {
    !overrides.iter().any(|o| o.key == convars::FPS_MAX && o.value.is_none())
}

/// Antes de mexer no `fps_max`: um valor pendente de um teste volta primeiro. Senão o "original" guardado
/// seria o 0 do mapa, e a restauração atrasada passaria por cima da escolha nova do usuário.
fn settle_pending_fps(paths: Option<&Paths>, video_path: &Path) -> AppResult<()> {
    retry_fps_restore(paths);
    let convars = video_path.with_file_name("cs2_machine_convars.vcfg");
    if state::fps_restore_pending_for(&convars.to_string_lossy())? {
        return Err(AppError::Msg(t!("cs2bench.previousFpsPending").into_owned()));
    }
    Ok(())
}

fn run_fresh(runner: &Runner, mut req: Cs2BenchRequest) -> StopResult<Cs2BenchOutcome> {
    refuse_apply_only_edits(&req)?;
    let _guard = RunGuard::acquire()?;
    full::ensure_restored()?;
    if state::load_state().is_some() {
        return Err(AppError::Msg(t!("cs2bench.alreadyPending").into_owned()).into());
    }
    restrict_to_windows_profile(&mut req)?;
    runner.emit(Phase::Checking, None, 0, 0.0, &t!("cs2bench.progress.checking"));
    let paths = locate::locate().ok_or_else(|| AppError::Msg(t!("cs2bench.cs2NotFound").into_owned()))?;
    ensure_unblocked(&blockers(&probe(Some(&paths))))?;
    let (Some(video_path), Some(convars_path)) = (paths.video(), paths.machine_convars()) else {
        return Err(AppError::Msg(t!("cs2bench.configNotFound").into_owned()).into());
    };
    verify_video_target(&video_path, req.video_target.as_deref())?;
    let video = read_config(&video_path.to_string_lossy())?;
    video_edits(&req.profile_id, &video, &req.video_overrides)?;
    let convars_str = convars_path.to_string_lossy().into_owned();
    // Ponto de restauração pedido com a Proteção do Sistema desligada: avisar ANTES das rodadas
    // (a tela pergunta antes e manda `create_restore_point = false` para seguir sem ponto).
    if req.create_restore_point
        && let Some(why) = crate::restore::protection_off_message()
    {
        return Err(AppError::Msg(why).into());
    }
    // `fps_max` de um teste anterior ainda pendente nesta conta: restaurar antes, senão o "original"
    // capturado agora seria o 0 do mapa.
    settle_pending_fps(Some(&paths), &video_path)?;

    runner.emit(Phase::Preparing, None, 0, 0.0, &t!("cs2bench.progress.preparing"));
    let convars = read_config(&convars_str)?;
    convar_edits(&convars, &req.video_overrides, &[])?;
    let fps_max_original = capturable_fps(&convars)?;
    let telemetry_original = capturable_telemetry(&convars);
    let convars_backup = backup_file(&convars_path, CONVARS_BACKUP_PREFIX, "vcfg")?;
    state::prune_backups(
        &state::backup_dir(),
        &format!("{CONVARS_BACKUP_PREFIX}-"),
        state::KEEP_CONVARS_BACKUPS,
    );
    let mut st = BenchState {
        id: crate::util::timestamp(),
        profile_id: req.profile_id.clone(),
        stage: Stage::Before,
        started_at: state::now_secs(),
        before_rounds: Vec::new(),
        fps_max_original,
        fps_max_captured: true,
        fps_max_applied: None,
        telemetry_original,
        machine_convars_path: convars_str,
        video_path: video_path.to_string_lossy().into_owned(),
        map_version_before: locate::map_version(&paths.workshop_dirs),
        video_changes: Vec::new(),
        windows: None,
        restarted: false,
        boot_time_at_apply: None,
        boot_id_at_apply: None,
        convars_backup: Some(convars_backup),
    };
    state::save_state(&st)?;
    guarded(runner, &mut st, |runner, st| {
        run_fresh_steps(
            runner,
            st,
            |st| run_before(runner, &paths, st),
            |st| apply_profile(runner, st, &req),
            |st| run_after(runner, &paths, st),
        )
    })
}

fn run_fresh_steps(
    runner: &Runner,
    st: &mut BenchState,
    before: impl FnOnce(&mut BenchState) -> AppResult<()>,
    apply: impl FnOnce(&mut BenchState) -> AppResult<Cs2BenchOutcome>,
    after: impl FnOnce(&mut BenchState) -> AppResult<Cs2BenchOutcome>,
) -> AppResult<Cs2BenchOutcome> {
    before(st)?;
    runner.check_cancel()?;
    let outcome = apply(st)?;
    runner.check_cancel()?;
    if outcome.awaiting_restart {
        return Ok(outcome);
    }
    after(st)
}

/// Espera a Steam abrir com uma conta logada. Localiza de novo a cada volta: só depois do login a
/// Steam diz qual é a conta (e, com várias contas no PC, onde está a config dela).
fn wait_for_steam(
    runner: &Runner,
    locate: impl Fn() -> Option<Paths>,
    ready: impl Fn(&Paths) -> bool,
) -> StopResult<Paths> {
    let start = Instant::now();
    loop {
        if let Some(paths) = locate().filter(|p| ready(p)) {
            return Ok(paths);
        }
        if start.elapsed() > STEAM_WAIT {
            return Err(Cs2BenchStop::new(
                StopKind::StillPending,
                t!("cs2bench.steamDidNotOpen"),
            ));
        }
        runner.emit(Phase::WaitingSteam, None, 0, 0.0, &t!("cs2bench.progress.waitingSteam"));
        runner
            .sleep(STEAM_POLL)
            .map_err(|_| Cs2BenchStop::new(StopKind::StillPending, t!("cs2bench.resumePaused")))?;
    }
}

fn run_resume(runner: &Runner) -> StopResult<Cs2BenchOutcome> {
    let _guard = RunGuard::acquire()?;
    let mut st = state::load_state().ok_or_else(|| AppError::Msg(t!("cs2bench.nothingToResume").into_owned()))?;
    match st.stage {
        // Interrompido (o app fechou no meio): não há "depois" para medir.
        Stage::Before => {
            return Err(AppError::Msg(t!("cs2bench.interruptedBefore").into_owned()).into());
        }
        Stage::Applying => {
            return Err(AppError::Msg(t!("cs2bench.interruptedApplying").into_owned()).into());
        }
        Stage::AwaitingRestart if !restarted(&st, state::boot_mark()) => {
            // A tarefa de retomada continua valendo para o reinício de verdade (o `on_startup` só a
            // apaga quando o app abre por ela depois de um reinício).
            return Err(Cs2BenchStop::new(
                StopKind::StillPending,
                t!("cs2bench.notRestartedYet"),
            ));
        }
        _ => {}
    }
    let not_found = || still_pending(AppError::Msg(t!("cs2bench.cs2NotFound").into_owned()));
    let mut paths = locate::locate().ok_or_else(not_found)?;

    // Antes das rodadas, erros e cancelamento não descartam o benchmark (como o tempo esgotado da
    // Steam): ele continua pendente e nenhum CS2 que o usuário tenha aberto é fechado.
    let paused = || Cs2BenchStop::new(StopKind::StillPending, t!("cs2bench.resumePaused"));
    if st.stage == Stage::AwaitingRestart {
        paths = wait_for_steam(runner, locate::locate, |p| {
            let p = probe(Some(p));
            p.steam_running && p.steam_logged_in
        })?;
    }
    ensure_state_matches(&st, &paths).map_err(still_pending)?;
    // Conta e pasta confirmadas: daqui em diante a tarefa nunca dispara de novo.
    resume::unregister_if_registered();
    retry_fps_restore(Some(&paths));

    if st.stage == Stage::AwaitingRestart {
        ensure_unblocked(&blockers(&probe(Some(&paths)))).map_err(still_pending)?;
        runner.emit(Phase::Settling, None, 0, 0.0, &t!("cs2bench.progress.settling"));
        runner.sleep(SETTLE_AFTER_RESTART).map_err(|_| paused())?;
        adopt_fps_choice(&mut st, true).map_err(still_pending)?;
        st.stage = Stage::After;
        st.restarted = true;
        state::save_state(&st)?;
    }
    ensure_unblocked(&blockers(&probe(Some(&paths)))).map_err(still_pending)?;
    adopt_fps_choice(&mut st, false).map_err(still_pending)?;
    state::save_state(&st)?;
    guarded(runner, &mut st, |runner, st| run_after(runner, &paths, st))
}

/// Roda `f`; se falhar (ou for cancelado), deixa tudo como estava: fecha o jogo (só se fomos nós que
/// abrimos), restaura o `fps_max` (ou deixa pendente, se o jogo não fechou), apaga a tarefa de
/// retomada e o estado. Vídeo/tweaks já aplicados ficam (há "Reverter").
fn guarded(
    runner: &Runner,
    st: &mut BenchState,
    f: impl FnOnce(&Runner, &mut BenchState) -> AppResult<Cs2BenchOutcome>,
) -> StopResult<Cs2BenchOutcome> {
    match f(runner, st) {
        Ok(outcome) => Ok(outcome),
        Err(e) => {
            let restored = cleanup(runner, st);
            Err(with_fps_note(e, restored))
        }
    }
}

/// Como terminou um benchmark que parou. Cancelado com tudo restaurado = `Cancelled` (a tela diz
/// "fps_max restaurado"); com o `fps_max` pendente, `CancelledPending` com o aviso em vez de prometer.
fn with_fps_note(e: AppError, fps_restored: bool) -> Cs2BenchStop {
    if fps_restored {
        return e.into();
    }
    let note = t!("cs2bench.fpsNotRestored");
    match e {
        AppError::Cancelled => Cs2BenchStop::new(StopKind::CancelledPending, note),
        other => Cs2BenchStop::new(StopKind::Failed, format!("{} {note}", other.to_string().trim_end())),
    }
}

/// Desfaz o que dá: fecha o jogo (só se fomos nós que abrimos), restaura o `fps_max` (ou deixa
/// pendente), apaga a tarefa e o estado. `true` = o `fps_max` está restaurado (ou não havia o que restaurar).
fn cleanup(runner: &Runner, st: &BenchState) -> bool {
    // Uma tentativa curta (sem repetir a espera de 10 min do `close_game` que já pode ter falhado).
    // Se o lançamento acabou de ser pedido, espera o jogo aparecer para fechá-lo.
    let close = launch::close_game_for_cleanup(runner);
    // Com o jogo ainda aberto, o `fps_max` fica pendente (o CS2 regrava o arquivo ao fechar).
    let r = fps_restore_of(st);
    let mut restored = restore_or_defer(r.clone(), locate::locate().as_ref());
    // O CS2 pedido não apareceu: ele ainda pode abrir depois (e o mapa grava 0). Fica pendente
    // mesmo restaurado agora; a próxima abertura do app confere de novo.
    if close == launch::CleanupClose::NotSeen
        && let Some(r) = r
    {
        keep_pending(r);
        restored = false;
    }
    resume::unregister_if_registered();
    state::clear_state();
    restored
}

fn run_classic_round(
    runner: &Runner,
    paths: &Paths,
    st: &BenchState,
    stage: Stage,
    round: u32,
) -> AppResult<VProfResult> {
    launch::retry_round(
        || {
            runner.check_cancel()?;
            let result = launch::run_round(runner, &paths.steam_exe, &paths.console_log, stage, round)?;
            restore_fps_max(st)?;
            runner.check_cancel()?;
            Ok(result)
        },
        |why| AppError::Msg(why.message()),
    )
}

fn run_before(runner: &Runner, paths: &Paths, st: &mut BenchState) -> AppResult<()> {
    for round in st.before_rounds.len() as u32 + 1..=ROUNDS {
        let r = run_classic_round(runner, paths, st, Stage::Before, round)?;
        st.before_rounds.push(r);
        state::save_state(st)?;
    }
    Ok(())
}

fn apply_profile(runner: &Runner, st: &mut BenchState, req: &Cs2BenchRequest) -> AppResult<Cs2BenchOutcome> {
    let name = video::profile_name(&req.profile_id).unwrap_or_else(|| "CS2".into());
    // Salvo antes de mudar qualquer coisa: se o app fechar daqui em diante, a retomada sabe que
    // parte do perfil pode ter sido aplicada.
    st.stage = Stage::Applying;
    state::save_state(st)?;
    if req.create_restore_point {
        runner.emit(Phase::RestorePoint, None, 0, 0.1, &t!("cs2bench.progress.restorePoint"));
        // Nome do ponto no Windows: fica no idioma de agora (o Windows guarda o texto).
        let r = crate::restore::create_point(&t!("cs2bench.restorePointName", profile = name))?;
        if !r.ok {
            return Err(AppError::Msg(
                t!("cs2bench.restorePointFailed", error = r.message).into_owned(),
            ));
        }
    }

    runner.emit(
        Phase::ApplyingVideo,
        None,
        0,
        0.4,
        &t!("cs2bench.progress.applyingVideo"),
    );
    runner.check_cancel()?;
    let applied = apply_video_settings(
        &st.video_path,
        VideoSource::Profile(&VideoChoice {
            profile_id: &req.profile_id,
            overrides: &req.video_overrides,
            screen: &req.screen,
            convars: &req.convar_overrides,
        }),
    )?;
    record_applied(st, applied);
    state::save_state(st)?;

    runner.emit(
        Phase::ApplyingWindows,
        None,
        0,
        0.7,
        &t!("cs2bench.progress.applyingWindows"),
    );
    runner.check_cancel()?;
    let report = crate::tweaks::apply_changes(&req.changes, &req.actions);
    let summary = WindowsSummary {
        applied: report.applied.len(),
        actions_run: report.actions_run.len(),
        failed: report
            .failed
            .iter()
            .map(|f| format!("{} — {}", f.name, f.error))
            .collect(),
        restart_required: report.restart_required,
    };
    st.windows = Some(summary.clone());
    runner.check_cancel()?;

    if summary.restart_required {
        // Sem a tarefa, o fallback é abrir o app depois de reiniciar (o estado fica salvo).
        let auto_resume = match resume::register() {
            Ok(()) => true,
            Err(e) => {
                eprintln!("cs2bench: não foi possível criar a tarefa de retomada: {e}");
                false
            }
        };
        let boot = state::boot_mark();
        st.stage = Stage::AwaitingRestart;
        st.boot_time_at_apply = Some(boot.time);
        st.boot_id_at_apply = boot.id;
        state::save_state(st)?;
        return Ok(Cs2BenchOutcome {
            awaiting_restart: true,
            auto_resume,
            windows: Some(summary),
            result: None,
        });
    }
    st.stage = Stage::After;
    state::save_state(st)?;
    Ok(Cs2BenchOutcome {
        awaiting_restart: false,
        auto_resume: false,
        windows: Some(summary),
        result: None,
    })
}

/// Guarda o que o perfil gravou: daqui em diante é o `fps_max` dele que volta depois das rodadas.
fn record_applied(st: &mut BenchState, applied: Applied) {
    st.video_changes = applied.video;
    st.fps_max_applied = applied.fps_max;
}

fn run_after(runner: &Runner, paths: &Paths, st: &mut BenchState) -> AppResult<Cs2BenchOutcome> {
    let mut rounds = Vec::new();
    for round in 1..=ROUNDS {
        let r = run_classic_round(runner, paths, st, Stage::After, round)?;
        rounds.push(r);
    }
    runner.emit(Phase::Finishing, None, 0, 1.0, &t!("cs2bench.progress.finishing"));
    let result = build_result(
        st,
        &rounds,
        locate::map_version(&paths.workshop_dirs),
        state::now_secs(),
    )
    .ok_or_else(|| AppError::Msg(t!("cs2bench.missingRounds").into_owned()))?;
    state::save_result(&result)?;
    resume::unregister_if_registered();
    state::clear_state();
    Ok(Cs2BenchOutcome {
        awaiting_restart: false,
        auto_resume: false,
        windows: st.windows.clone(),
        result: Some(localized_result(result)),
    })
}

/// Resultado para a tela: nome do perfil e mudanças de vídeo no idioma atual (em disco ficam códigos).
fn localized_result(mut r: Cs2BenchResult) -> Cs2BenchResult {
    if let Some(name) = video::profile_name(&r.profile_id) {
        r.profile_name = name;
    } else if r.profile_name.is_empty() {
        r.profile_name = "CS2".into();
    }
    r.video_changes = r.video_changes.iter().map(video::VideoChange::localized).collect();
    r
}

/// Comparativo antes × depois (puro, para testar). Como vai para o disco: sem textos traduzidos
/// (nome do perfil vazio, mudanças de vídeo em código); a tela recebe `localized_result`.
fn build_result(st: &BenchState, after: &[VProfResult], map_after: Option<u64>, now: u64) -> Option<Cs2BenchResult> {
    let b = parse::average(&st.before_rounds)?;
    let a = parse::average(after)?;
    Some(Cs2BenchResult {
        id: st.id.clone(),
        profile_id: st.profile_id.clone(),
        profile_name: String::new(),
        started_at: st.started_at,
        finished_at: now,
        before: Summary {
            avg_fps: b.avg_fps,
            p1_fps: b.p1_fps,
            rounds: st.before_rounds.clone(),
        },
        after: Summary {
            avg_fps: a.avg_fps,
            p1_fps: a.p1_fps,
            rounds: after.to_vec(),
        },
        avg_delta_pct: parse::delta_pct(b.avg_fps, a.avg_fps),
        p1_delta_pct: parse::delta_pct(b.p1_fps, a.p1_fps),
        map_version_before: st.map_version_before,
        map_version_after: map_after,
        map_changed: matches!((st.map_version_before, map_after), (Some(x), Some(y)) if x != y),
        restarted: st.restarted,
        video_changes: st.video_changes.clone(),
        windows: st.windows.clone().unwrap_or_default(),
    })
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

/// Pré-requisitos, bloqueios, perfis e benchmark pendente (somente leitura).
#[tauri::command]
pub async fn cs2bench_status() -> AppResult<Cs2BenchStatus> {
    blocking(|| Ok(status_blocking())).await
}

fn present_benchmark_end(app: &AppHandle) {
    use tauri::{Manager, UserAttentionType};

    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if !busy_for_ui()
            && let Some(window) = handle.get_webview_window("main")
        {
            let _ = window.unminimize();
            let _ = crate::reveal_window(&window);
            let _ = window.set_focus();
            // Windows can deny foreground activation even if set_focus successfully dispatches it.
            if !window.is_focused().unwrap_or(false) {
                let _ = window.request_user_attention(Some(UserAttentionType::Informational));
            }
        }
    });
}

/// Avisa o fim (para uma tela que se reconectou depois de recarregar o webview).
fn emit_done(app: &AppHandle, result: &StopResult<Cs2BenchOutcome>) {
    let _ = app.emit(
        DONE_EVENT,
        Cs2BenchDone {
            outcome: result.as_ref().ok().cloned(),
            error: result.as_ref().err().cloned(),
        },
    );
    if match result {
        Ok(outcome) => outcome.result.is_some(),
        Err(stop) => stop.should_announce(),
    } {
        present_benchmark_end(app);
    }
}

/// Roda o benchmark completo do perfil (antes, aplicar, depois). Demora ~12–16 min.
#[tauri::command]
pub async fn cs2bench_run(app: AppHandle, request: Cs2BenchRequest) -> StopResult<Cs2BenchOutcome> {
    let handle = app.clone();
    let result = blocking(move || run_fresh(&Runner::new(Some(handle)), request)).await;
    emit_done(&app, &result);
    result
}

/// Continua o "depois" de um benchmark pendente (após reiniciar).
#[tauri::command]
pub async fn cs2bench_resume(app: AppHandle) -> StopResult<Cs2BenchOutcome> {
    let handle = app.clone();
    let result = blocking(move || run_resume(&Runner::new(Some(handle)))).await;
    emit_done(&app, &result);
    result
}

/// O benchmark está rodando agora (barato: para o "fechar a janela" decidir na hora).
#[tauri::command]
pub async fn cs2bench_running() -> AppResult<bool> {
    Ok(busy_for_ui() && !full::running())
}

/// Antes de começar com "criar ponto de restauração": a Proteção do Sistema está desligada?
/// `Some(mensagem)` = o ponto vai falhar (a tela oferece seguir sem ponto). Só leitura do registro.
#[tauri::command]
pub async fn cs2bench_restore_point_check() -> AppResult<Option<String>> {
    blocking(|| Ok(crate::restore::protection_off_message())).await
}

/// Descarta os `fps_max` pendentes que não dá para restaurar sozinho (o usuário viu o motivo e
/// onde está o backup do `cs2_machine_convars.vcfg`). Os pendentes passageiros (CS2 aberto) ficam.
#[tauri::command]
pub async fn cs2bench_discard_fps_restore() -> AppResult<ActionResult> {
    blocking(|| {
        let _guard = RunGuard::acquire()?;
        let mut list = state::load_fps_restores()?;
        let before = list.len();
        list.retain(|r| !r.has_problem());
        state::save_fps_restores(&list)?;
        Ok(ActionResult::ok(if list.len() < before {
            t!("cs2bench.fpsDiscarded")
        } else {
            t!("cs2bench.noFpsProblem")
        }))
    })
    .await
}

/// Pede para parar o benchmark em andamento (fecha o jogo e restaura o `fps_max`).
#[tauri::command]
pub async fn cs2bench_cancel() -> AppResult<()> {
    if RUNNING.load(Ordering::SeqCst) {
        CANCEL.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Descarta um benchmark pendente (não continuar depois do reinício).
#[tauri::command]
pub async fn cs2bench_discard() -> AppResult<ActionResult> {
    blocking(|| {
        let _guard = RunGuard::acquire()?;
        let paths = locate::locate();
        // Também tenta de novo um `fps_max` pendente de um teste anterior.
        retry_fps_restore(paths.as_ref());
        let Some(st) = state::load_state() else {
            resume::unregister();
            return Ok(ActionResult::ok(t!("cs2bench.discard.noPending")));
        };
        // Com o CS2 aberto (ou outra conta logada), o `fps_max` fica pendente e é restaurado depois.
        let restored = restore_or_defer(fps_restore_of(&st), paths.as_ref());
        resume::unregister();
        state::clear_state();
        let applied = if st.stage == Stage::Before {
            t!("cs2bench.discard.nothingApplied")
        } else {
            t!("cs2bench.discard.appliedKept")
        };
        Ok(ActionResult::ok(if restored {
            t!("cs2bench.discard.done", applied = applied)
        } else {
            t!("cs2bench.discard.doneFpsPending", applied = applied)
        }))
    })
    .await
}

/// Resultados salvos (mais novos primeiro).
#[tauri::command]
pub async fn cs2bench_results() -> AppResult<Vec<Cs2BenchResult>> {
    blocking(|| Ok(state::list_results(10).into_iter().map(localized_result).collect())).await
}

/// Aplica só as configurações de vídeo, sem abrir o CS2 ou mudar o Windows.
#[tauri::command]
pub async fn cs2bench_apply_video(request: Cs2VideoRequest) -> AppResult<ActionResult> {
    blocking(move || {
        let _guard =
            RunGuard::acquire_quiet().ok_or_else(|| AppError::Msg(t!("cs2bench.alreadyRunning").into_owned()))?;
        full::ensure_restored()?;
        if state::load_state().is_some() {
            return Err(AppError::Msg(t!("cs2bench.alreadyPending").into_owned()));
        }
        let paths = locate::locate();
        ensure_unblocked(&video_blockers(&probe(paths.as_ref())))?;
        let path = paths
            .as_ref()
            .and_then(active_video)
            .ok_or_else(|| AppError::Msg(t!("cs2bench.videoApply.accountChanged").into_owned()))?;
        let target = match &request {
            Cs2VideoRequest::Profile(request) => &request.video_target,
            Cs2VideoRequest::Round(request) => &request.video_target,
        };
        verify_video_target(&path, Some(target))?;
        let applied = match &request {
            Cs2VideoRequest::Profile(request) => {
                if writes_fps_max(&request.video_overrides) {
                    settle_pending_fps(paths.as_ref(), &path)?;
                }
                apply_video_settings(
                    &path.to_string_lossy(),
                    VideoSource::Profile(&VideoChoice {
                        profile_id: &request.profile_id,
                        overrides: &request.video_overrides,
                        screen: &request.screen,
                        convars: &request.convar_overrides,
                    }),
                )?
            }
            Cs2VideoRequest::Round(request) => {
                if !state::load_fps_restores()?.is_empty() {
                    return Err(AppError::Msg(t!("cs2bench.alreadyPending").into_owned()));
                }
                apply_video_settings(&path.to_string_lossy(), VideoSource::Round(&request.round))?
            }
        };
        Ok(ActionResult::ok(if applied.video.is_empty() && !applied.convars {
            t!("cs2bench.videoApply.unchanged")
        } else {
            t!("cs2bench.videoApply.done")
        }))
    })
    .await
}

/// Volta as configurações de vídeo do CS2 ao backup original.
#[tauri::command]
pub async fn cs2bench_revert_video(video_target: String) -> AppResult<ActionResult> {
    blocking(move || {
        let _guard = RunGuard::acquire()?;
        full::ensure_restored()?;
        if state::load_state().is_some() {
            return Err(AppError::Msg(t!("cs2bench.revert.pendingBench").into_owned()));
        }
        let paths = locate::locate();
        let path = paths
            .as_ref()
            .and_then(Paths::video)
            .ok_or_else(|| AppError::Msg(t!("cs2bench.revert.otherAccount").into_owned()))?;
        verify_video_target(&path, Some(&video_target))?;
        let store = VideoBackupStore::open();
        if store
            .find(&path.to_string_lossy())?
            .is_some_and(|b| b.convars.iter().any(|(k, _)| k == convars::FPS_MAX))
        {
            settle_pending_fps(paths.as_ref(), &path)?;
        }
        revert_video_in(&store, &path.to_string_lossy(), || check_revert_video(&path))?;
        Ok(ActionResult::ok(t!("cs2bench.revert.done")))
    })
    .await
}

/// Abre a página do mapa na Steam (o usuário clica em "Inscrever-se"; o app não inscreve sozinho).
/// Só com a Steam já aberta: o `steam://` sai do processo elevado, e com a Steam fechada o
/// `steam.exe` aberto por ele seria a própria Steam, elevada. Com ela aberta, só repassa a URL.
#[tauri::command]
pub async fn cs2bench_open_map_page() -> AppResult<()> {
    blocking(|| {
        let steam_open = locate::steam_pid().is_some() && procs::is_running(&procs::snapshot(), procs::STEAM_EXE);
        if !steam_open {
            return Err(AppError::Msg(t!("cs2bench.openMap.steamClosed").into_owned()));
        }
        crate::system::shell_execute("open", locate::MAP_URL)
            .map_err(|_| AppError::Msg(t!("cs2bench.openMap.failed").into_owned()))
    })
    .await
}

/// Reserva para abrir o jogo: recusa com um benchmark rodando ou um Aplicar/Reverter gravando os arquivos.
fn play_guard() -> AppResult<RunGuard> {
    RunGuard::acquire_quiet().ok_or_else(|| AppError::Msg(t!("cs2bench.play.busy").into_owned()))
}

/// Abre o CS2 normalmente, pela Steam já aberta (ver o cabeçalho de `launch.rs`). Não muda nenhum arquivo.
#[tauri::command]
pub async fn cs2_launch() -> AppResult<()> {
    blocking(|| {
        let _guard = play_guard()?;
        full::ensure_restored()?;
        let paths = locate::locate().ok_or_else(|| AppError::Msg(t!("cs2bench.play.notInstalled").into_owned()))?;
        if let Some(why) = launch::play_blocker(&procs::snapshot(), locate::steam_pid().is_some()) {
            return Err(AppError::Msg(why));
        }
        crate::util::hidden_command(&paths.steam_exe.to_string_lossy())
            .args(launch::play_args())
            .spawn()
            .map(drop)
            .map_err(|e| AppError::Msg(t!("cs2bench.play.failed", error = e).into_owned()))
    })
    .await
}

/// Reinicia o PC agora (só com um benchmark esperando o reinício; o usuário confirmou na tela).
#[tauri::command]
pub async fn cs2bench_restart_now() -> AppResult<()> {
    blocking(|| {
        let pending = state::load_state().is_some_and(|s| s.stage == Stage::AwaitingRestart);
        if !pending {
            return Err(AppError::Msg(t!("cs2bench.restart.noPending").into_owned()));
        }
        // Aviso do Windows antes de reiniciar (no idioma de agora).
        let delay = Duration::from_secs(5);
        crate::repair::schedule_restart(delay, || {
            let comment = t!("cs2bench.restart.comment");
            crate::util::run_cmd(
                "shutdown.exe",
                &["/r", "/t", &delay.as_secs().to_string(), "/c", &comment],
            )
            .map(|_| ())
        })
    })
    .await
}

/// Na abertura do app. Tarefa de retomada:
/// - aberto por ela DEPOIS de um reinício de verdade -> apaga já (nunca roda duas vezes);
/// - aberto por ela sem reinício (desligou/ligou com Inicialização rápida, saiu e entrou na conta)
///   -> fica (expira em 2 dias) e a tela pede para reiniciar (`openedWithoutRestart`);
/// - sobrando sem benchmark esperando reinício -> limpa.
///
/// Só mexe no Agendador se o app criou a tarefa (marcador).
pub fn on_startup() {
    // `fps_max` que ficou pendente (o CS2 estava aberto no fim do último teste). Com o mesmo guard
    // do benchmark: nunca grava ao mesmo tempo que um teste/descartar/reverter.
    if !full::pending()
        && state::load_fps_restores().is_ok_and(|list| !list.is_empty())
        && state::load_state().is_none()
        && let Some(_guard) = RunGuard::acquire_quiet()
    {
        retry_fps_restore(locate::locate().as_ref());
    }
    let launched_by_task = std::env::args().any(|a| a == RESUME_TASK_ARG);
    handle_task_launch(launched_by_task);
}

/// O que fazer com a tarefa de retomada nesta abertura (puro, para testar). `true` = apagar.
fn should_unregister(launched_by_task: bool, awaiting: bool, restarted: bool) -> bool {
    !awaiting || (launched_by_task && restarted)
}

fn handle_task_launch(launched_by_task: bool) {
    if launched_by_task {
        OPENED_BY_TASK.store(true, Ordering::SeqCst);
    }
    if !resume::task_registered() {
        return;
    }
    let bench = state::load_state();
    let awaiting = bench.as_ref().is_some_and(|s| s.stage == Stage::AwaitingRestart);
    let restarted = bench.as_ref().is_some_and(|s| restarted(s, state::boot_mark()));
    if should_unregister(launched_by_task, awaiting, restarted) {
        resume::unregister();
    }
}

/// Segunda instância (single-instance) aberta com `--resume-benchmark`: a tarefa disparou com o app
/// já aberto. Mesma regra da abertura e avisa a tela (que pergunta se continua).
pub fn on_second_instance(app: &AppHandle, args: &[String]) {
    if !args.iter().any(|a| a == RESUME_TASK_ARG) {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        handle_task_launch(true);
        let _ = handle.emit(RESUME_REQUESTED_EVENT, ());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Probe {
        Probe {
            installed: true,
            config_found: true,
            config_linked: false,
            video_found: true,
            video_linked: false,
            video_read_only: false,
            convars_read_only: false,
            update_pending: false,
            elevated: true,
            steam_running: true,
            steam_logged_in: true,
            cs2_running: false,
            faceit: false,
            gamers_club: false,
            map_installed: true,
        }
    }

    fn ids(p: Probe) -> Vec<String> {
        blockers(&p).into_iter().map(|b| b.id).collect()
    }

    #[test]
    fn applying_only_video_ignores_benchmark_requirements() {
        let video_only = Probe {
            config_found: false,
            map_installed: false,
            convars_read_only: true,
            update_pending: true,
            ..ready()
        };
        assert!(!blockers(&video_only).is_empty());
        assert!(video_blockers(&video_only).is_empty());
        let unsafe_video = Probe {
            video_linked: true,
            cs2_running: true,
            faceit: true,
            ..video_only
        };
        let ids: Vec<_> = video_blockers(&unsafe_video).into_iter().map(|b| b.id).collect();
        assert_eq!(ids, ["configLinked", "cs2Open", "faceitOpen"]);
    }

    #[test]
    fn blockers_cover_every_requirement() {
        assert!(blockers(&ready()).is_empty());
        assert_eq!(
            ids(Probe {
                installed: false,
                ..ready()
            }),
            ["notInstalled"]
        );
        assert_eq!(
            ids(Probe {
                steam_running: false,
                steam_logged_in: false,
                ..ready()
            }),
            ["steamClosed"]
        );
        assert_eq!(
            ids(Probe {
                steam_logged_in: false,
                ..ready()
            }),
            ["steamLoggedOut"]
        );
        assert_eq!(
            ids(Probe {
                cs2_running: true,
                ..ready()
            }),
            ["cs2Open"]
        );
        assert_eq!(
            ids(Probe {
                faceit: true,
                gamers_club: true,
                ..ready()
            }),
            ["faceitOpen", "gamersClubOpen"]
        );
        assert_eq!(
            ids(Probe {
                map_installed: false,
                ..ready()
            }),
            ["mapMissing"]
        );
        assert_eq!(
            ids(Probe {
                config_found: false,
                ..ready()
            }),
            ["noConfig"]
        );
        assert_eq!(
            ids(Probe {
                elevated: false,
                ..ready()
            }),
            ["notAdmin"]
        );
        assert_eq!(
            ids(Probe {
                config_linked: true,
                ..ready()
            }),
            ["configLinked"]
        );
        assert_eq!(
            ids(Probe {
                update_pending: true,
                ..ready()
            }),
            ["cs2Update"]
        );
        let ro = blockers(&Probe {
            convars_read_only: true,
            ..ready()
        });
        assert_eq!(ro.len(), 1);
        assert_eq!(ro[0].id, "configReadOnly");
        // Testes rodam em inglês (o idioma padrão sem `set_locale`).
        assert!(
            ro[0].message.contains("cs2_machine_convars.vcfg is") && !ro[0].message.contains("cs2_video"),
            "{}",
            ro[0].message
        );
        let both = blockers(&Probe {
            video_read_only: true,
            convars_read_only: true,
            ..ready()
        });
        assert!(
            both[0]
                .message
                .contains("cs2_video.txt and cs2_machine_convars.vcfg are")
        );
        assert!(
            t!("cs2bench.blocker.configReadOnly.both", locale = "pt-BR")
                .contains("cs2_video.txt e cs2_machine_convars.vcfg estão")
        );
        // Sem config, os avisos sobre ela não aparecem (só o noConfig).
        assert_eq!(
            ids(Probe {
                config_found: false,
                config_linked: true,
                ..ready()
            }),
            ["noConfig"]
        );
        let msg = blockers(&Probe {
            faceit: true,
            ..ready()
        })[0]
            .message
            .clone();
        assert!(msg.contains("Close FACEIT (client and anti-cheat)"), "{msg}");
        // Em português, nenhuma mensagem com a palavra em inglês ("client").
        for key in ["cs2bench.blocker.faceitOpen", "cs2bench.blocker.gamersClubOpen"] {
            let pt = t!(key, locale = "pt-BR");
            assert!(pt.contains("(cliente e anti-cheat)") && !pt.contains("client "), "{pt}");
        }
    }

    #[test]
    fn probe_flags_linked_and_read_only_config() {
        let base = crate::safety::tests::real_temp_dir("probe");
        let cfg = base.join(r"steam\userdata\42\730\local\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("cs2_video.txt"), "\"video.cfg\"\n{\n}\n").unwrap();
        std::fs::write(cfg.join("cs2_machine_convars.vcfg"), CONVARS).unwrap();
        let paths = |cfg_dir: std::path::PathBuf| Paths {
            steam_exe: base.join(r"steam\steam.exe"),
            console_log: base.join(r"game\csgo\console.log"),
            cfg_dir: Some(cfg_dir),
            active_user: None,
            workshop_dirs: vec![],
            update_pending: false,
        };
        let p = probe(Some(&paths(cfg.clone())));
        assert!(p.config_found && !p.config_linked && !p.video_read_only && !p.convars_read_only);

        // A conta "43" é uma junção para a pasta real: config achada, mas "linked".
        crate::safety::tests::make_junction(&base.join(r"steam\userdata\43"), &base.join(r"steam\userdata\42"));
        let p = probe(Some(&paths(base.join(r"steam\userdata\43\730\local\cfg"))));
        assert!(p.config_found && p.config_linked);

        // Somente leitura: detectado (e o atributo não é mexido pelo probe).
        let video = cfg.join("cs2_video.txt");
        let mut perm = std::fs::metadata(&video).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&video, perm.clone()).unwrap();
        let p = probe(Some(&paths(cfg.clone())));
        assert!(p.video_read_only && !p.convars_read_only);
        assert!(std::fs::metadata(&video).unwrap().permissions().readonly());
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&video, perm).unwrap();

        // A junção é removida como pasta (sem apagar o destino) antes do resto.
        std::fs::remove_dir(base.join(r"steam\userdata\43")).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lasting_failures_are_told_apart() {
        let never = || -> bool { panic!("só erros de texto conferem o formato do arquivo") };
        assert_eq!(
            lasting_problem(&AppError::AntiCheatProtected("x".into()), never),
            Some(FpsProblem::Protected)
        );
        assert_eq!(
            lasting_problem(
                &AppError::Io(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                never
            ),
            Some(FpsProblem::AccessDenied)
        );
        assert_eq!(
            lasting_problem(&AppError::Io(std::io::Error::from(std::io::ErrorKind::NotFound)), never),
            Some(FpsProblem::Missing)
        );
        // Erro em texto: decide pelo arquivo (formato inválido agora), nunca pelo texto do erro.
        let msg = AppError::Msg("x".into());
        assert_eq!(lasting_problem(&msg, || true), Some(FpsProblem::InvalidFormat));
        assert_eq!(lasting_problem(&msg, || false), None);
        assert_eq!(lasting_problem(&AppError::Cancelled, never), None);
        assert!(!config_has_invalid_format(r"Z:\nao\existe\cs2_machine_convars.vcfg"));
    }

    #[test]
    fn messages_never_promise_a_restore_that_did_not_happen() {
        let clean = with_fps_note(AppError::Cancelled, true);
        assert_eq!(clean.kind, StopKind::Cancelled);
        let pending = with_fps_note(AppError::Cancelled, false);
        assert_eq!(pending.kind, StopKind::CancelledPending);
        let note = t!("cs2bench.fpsNotRestored");
        assert_eq!(pending.message, note, "{pending}");
        let failed = with_fps_note(AppError::Msg("CS2 didn't open.".into()), false);
        assert_eq!(failed.kind, StopKind::Failed);
        assert!(
            failed.message.starts_with("CS2 didn't open.") && failed.message.contains(&*note),
            "{failed}"
        );
        let other = with_fps_note(AppError::Msg("x".into()), true);
        assert_eq!((other.kind, other.message.as_str()), (StopKind::Failed, "x"));
        let m = still_pending(AppError::Msg("Close CS2 before starting.".into()));
        assert_eq!(m.kind, StopKind::StillPending);
        assert!(m.message.contains("still pending"), "{m}");
        // O que a tela recebe: `kind` em camelCase.
        let json = serde_json::to_string(&pending).unwrap();
        assert!(json.contains("\"kind\":\"cancelledPending\""), "{json}");
    }

    #[test]
    fn resume_task_is_kept_until_a_real_restart() {
        // Aberto pela tarefa depois de reiniciar: apaga.
        assert!(should_unregister(true, true, true));
        // Aberto pela tarefa sem reiniciar (desligou/ligou ou trocou de usuário): fica.
        assert!(!should_unregister(true, true, false));
        // Aberto à mão com o benchmark esperando: fica (a tarefa ainda vai disparar).
        assert!(!should_unregister(false, true, true));
        assert!(!should_unregister(false, true, false));
        // Sobrando sem benchmark esperando reinício: limpa.
        assert!(should_unregister(false, false, false));
        assert!(should_unregister(true, false, false));
    }

    #[test]
    fn request_is_limited_to_the_windows_profile() {
        let change = |id: &str, enabled| TweakChange { id: id.into(), enabled };
        let mut req = Cs2BenchRequest {
            profile_id: "competitive".into(),
            changes: vec![
                change("game-mode", true),
                change("core-isolation", true),
                change("game-dvr", false),
            ],
            actions: vec!["purge-standby".into(), "remove-onedrive".into()],
            create_restore_point: false,
            video_overrides: Vec::new(),
            video_target: None,
            screen: Default::default(),
            convar_overrides: Vec::new(),
        };
        restrict_to_windows_profile(&mut req).unwrap();
        assert_eq!(
            req.changes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["game-mode"]
        );
        assert_eq!(req.actions, ["purge-standby"]);
        let mut bad = Cs2BenchRequest {
            profile_id: "nao-existe".into(),
            ..req
        };
        assert!(restrict_to_windows_profile(&mut bad).is_err());
    }

    fn st() -> BenchState {
        BenchState {
            id: "x".into(),
            profile_id: "competitive".into(),
            stage: Stage::After,
            started_at: 10,
            before_rounds: vec![
                VProfResult {
                    avg_fps: 200.0,
                    p1_fps: 100.0,
                    frames: None,
                },
                VProfResult {
                    avg_fps: 210.0,
                    p1_fps: 110.0,
                    frames: None,
                },
            ],
            fps_max_original: Some("400".into()),
            fps_max_captured: true,
            fps_max_applied: None,
            telemetry_original: None,
            machine_convars_path: String::new(),
            video_path: String::new(),
            map_version_before: Some(100),
            video_changes: vec![],
            windows: None,
            restarted: true,
            boot_time_at_apply: None,
            boot_id_at_apply: None,
            convars_backup: None,
        }
    }

    const CONVARS: &str = "\"config\"\n{\n\t\"fps_max\"\t\t\"0\"\n\t\"r_fullscreen_gamma\"\t\t\"2.2\"\n}\n";

    /// `...\freeboost-test-*\userdata\<id>\730\local\cfg\cs2_machine_convars.vcfg` com `text`.
    fn convars_file(tag: &str, text: &str) -> (crate::cleanup::fsutil::tests::TempDir, String) {
        let base = crate::safety::tests::real_temp_dir(tag);
        let cfg = base.join(r"userdata\42\730\local\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cfg.join("cs2_machine_convars.vcfg");
        std::fs::write(&file, text).unwrap();
        let path = file.to_string_lossy().into_owned();
        (base, path)
    }

    // Regressão: nada reconferia se o CS2 tinha aberto entre a primeira checagem e a troca do arquivo.
    #[test]
    fn no_cs2_file_is_written_unless_the_game_is_closed_right_before_the_swap() {
        let base = safety::tests::real_temp_dir("write-closed");
        let cfg = base.join(r"userdata\1\730\local\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cfg.join("cs2_machine_convars.vcfg");
        let old = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"fps_max\"\t\t\"0\"\n\t}\n}\n";
        std::fs::write(&file, old).unwrap();
        let path = file.to_string_lossy().into_owned();
        for state in [procs::Game::Open, procs::Game::Unknown] {
            procs::fake_game(&[state]);
            assert!(restore_fps_value(&path, Some("400"), None).is_err(), "{state:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
            assert_eq!(std::fs::read_dir(&cfg).unwrap().count(), 1, "sem temporário sobrando");
        }
        procs::fake_game(&[]);
        restore_fps_value(&path, Some("400"), None).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"400\""));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn write_config_is_atomic_and_checked() {
        let (base, path) = convars_file("write", CONVARS);
        let new = CONVARS.replace("\"0\"", "\"400\"");
        write_config(&path, CONVARS, &new).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        // Outra linha além do fps_max: recusado, arquivo intacto.
        let bad = new.replace("2.2", "1.0");
        assert!(write_config(&path, &new, &bad).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        // O arquivo mudou depois da leitura (o jogo gravou): não sobrescreve.
        let stale = CONVARS.replace("\"0\"", "\"999\"");
        assert!(write_config(&path, CONVARS, &stale).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        // Nenhum temporário sobrando na pasta do jogo.
        let dir = Path::new(&path).parent().unwrap();
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rechecks_game_state_after_rereading_the_video_file() {
        let (base, video, _) = both_files("video-game-opens-during-reread");
        let old = screen::tests::FILE;
        let new = kv::set_values(old, &[("setting.mat_vsync", "1")], true);
        assert_ne!(old, new);
        for (state, key) in [
            (procs::Game::Open, "cs2bench.game.open"),
            (procs::Game::Unknown, "cs2bench.game.unknown"),
        ] {
            let result = write_config_rereading(
                &video,
                old,
                &new,
                || Ok(()),
                |path| {
                    let current = std::fs::read_to_string(path)?;
                    procs::fake_game(&[state]);
                    Ok(current)
                },
            );
            procs::fake_game(&[]);
            assert_eq!(result.unwrap_err().to_string(), t!(key));
            assert_eq!(std::fs::read_to_string(&video).unwrap(), old);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn video_preview_for_another_account_stops_the_atomic_write() {
        let (base, convars) = convars_file("video-account-switch", CONVARS);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        let other = base.join(r"userdata\24\730\local\cfg\cs2_video.txt");
        let original = "\"video.cfg\"\n{\n\t\"setting.mat_vsync\"\t\t\"0\"\n}\n";
        let new = kv::set_values(original, &[("setting.mat_vsync", "1")], true);
        std::fs::write(&video, original).unwrap();
        let token = video_target(&video);
        write_config_checked(&video.to_string_lossy(), original, &new, || {
            verify_video_target(&other, Some(&token))
        })
        .unwrap_err();
        assert_eq!(std::fs::read_to_string(&video).unwrap(), original);
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), CONVARS);
        write_config_checked(&video.to_string_lossy(), original, &new, || {
            verify_video_target(&video, Some(&token))
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(&video).unwrap(), new);
        assert_eq!(video_target(&video), token, "o token depende da conta, não do conteúdo");
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), CONVARS);
        let _ = std::fs::remove_dir_all(&base);
    }

    const VIDEO: &str = "\"video.cfg\"\n{\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.mat_vsync\"\t\t\"1\"\n\t\"setting.msaa_samples\"\t\t\"8\"\n}\n";

    /// Aplica um perfil sem ajustes do usuário, com a tela de `json` (`{}` = manter).
    fn apply_in(
        store: &VideoBackupStore,
        path: &str,
        profile_id: &str,
        json: &str,
        check: impl Fn() -> AppResult<()>,
    ) -> AppResult<Vec<video::VideoChange>> {
        let choice = VideoChoice {
            profile_id,
            overrides: &[],
            screen: &serde_json::from_str(json).unwrap(),
            convars: &[],
        };
        apply_video_in(store, path, VideoSource::Profile(&choice), screen::tests::modes, check).map(|a| a.video)
    }

    /// Aplica o Competitivo com opções do `cs2_machine_convars.vcfg`.
    fn apply_convars(
        store: &VideoBackupStore,
        path: &str,
        list: &[(&str, &str)],
        check: impl Fn() -> AppResult<()>,
    ) -> AppResult<Applied> {
        // Como na tela: o fps_max vai com os ajustes do perfil; o dos menus, com os limites.
        let (overrides, convars): (Vec<_>, Vec<_>) = list
            .iter()
            .map(|(k, v)| convars::tests::choice(k, Some(v)))
            .partition(|o| o.key == "fps_max");
        let choice = VideoChoice {
            profile_id: "competitive",
            overrides: &overrides,
            screen: &Default::default(),
            convars: &convars,
        };
        apply_video_in(store, path, VideoSource::Profile(&choice), screen::tests::modes, check)
    }

    /// (pasta, cs2_video.txt, cs2_machine_convars.vcfg) de teste, com os dois arquivos.
    fn both_files(name: &str) -> (crate::cleanup::fsutil::tests::TempDir, String, String) {
        let (base, convars) = convars_file(name, convars::tests::FILE);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        std::fs::write(&video, screen::tests::FILE).unwrap();
        (base, video.to_string_lossy().into_owned(), convars)
    }

    fn round_video() -> RoundVideo {
        serde_json::from_value(serde_json::json!({
            "screen": {
                "displayMode": "fullscreen", "width": 1920, "height": 1080, "aspect": 1,
                "refreshRate": "60000/1001",
            },
            "settings": [
                { "key": "setting.mat_vsync", "value": "1" },
                { "key": "setting.msaa_samples", "value": "4" },
            ],
        }))
        .unwrap()
    }

    #[test]
    fn profile_then_round_reverts_to_the_original_video_screen_and_convars() {
        let (base, path, convars) = both_files("round-apply");
        let store = VideoBackupStore::at(&base);
        let original = std::fs::read_to_string(&path).unwrap();
        let convars_original = kv::set_or_insert(convars::tests::FILE, "r_player_visibility_mode", "0");
        std::fs::write(&convars, &convars_original).unwrap();
        apply_in(&store, &path, "performance", "{}", || Ok(())).unwrap();
        let profile = std::fs::read_to_string(&path).unwrap();
        let convars_profile = std::fs::read_to_string(&convars).unwrap();
        for (key, value) in [("fps_max", "999"), ("r_player_visibility_mode", "1")] {
            assert_eq!(kv::get_value(&convars_profile, key).as_deref(), Some(value));
        }
        let round = round_video();

        let apply = || {
            apply_video_in(&store, &path, VideoSource::Round(&round), screen::tests::modes, || {
                Ok(())
            })
            .unwrap()
        };
        assert!(!apply().video.is_empty());
        let applied = std::fs::read_to_string(&path).unwrap();
        let mut allowed = safety::CS2_SCREEN_KEYS.to_vec();
        allowed.extend(["setting.mat_vsync", "setting.msaa_samples"]);
        assert!(safety::only_keys_changed(&profile, &applied, &allowed));
        let display = screen::read(&applied, screen::tests::modes).unwrap();
        assert_eq!(
            (display.display_mode, display.aspect, display.width, display.height),
            (screen::DisplayMode::Fullscreen, 1, 1920, 1080)
        );
        assert_eq!(display.refresh_rate.unwrap().value, "60000/1001");
        assert_eq!(kv::get_value(&applied, "setting.mat_vsync").as_deref(), Some("1"));
        assert_eq!(kv::get_value(&applied, "setting.msaa_samples").as_deref(), Some("4"));
        assert_eq!(
            std::fs::read_to_string(&convars).unwrap(),
            convars_profile,
            "FPS and contrast"
        );
        let saved = store.find(&path).unwrap();
        assert!(apply().video.is_empty());
        assert_eq!(store.find(&path).unwrap(), saved);

        revert_video_in(&store, &path, || Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars_original);
        assert_eq!(store.find(&path).unwrap(), None);
        revert_video_in(&store, &path, || Ok(())).unwrap_err();
    }

    #[test]
    fn round_rejects_invalid_values_and_an_open_game_without_writing() {
        let (base, path, convars) = both_files("round-reject");
        let store = VideoBackupStore::at(&base);
        let video = std::fs::read_to_string(&path).unwrap();
        let convars_before = std::fs::read_to_string(&convars).unwrap();
        let check_unchanged = || {
            assert_eq!(std::fs::read_to_string(&path).unwrap(), video);
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars_before);
            assert_eq!(store.find(&path).unwrap(), None);
        };
        for (key, value) in [
            ("setting.monitor_index", "1"),
            ("fps_max", "60"),
            ("r_player_visibility_mode", "0"),
            ("setting.msaa_samples", "17"),
            ("setting.videocfg_ao_detail", "4"),
            ("setting.videocfg_fsr_detail", "5"),
        ] {
            let mut round = round_video();
            round.settings[1] = video::VideoOverride {
                key: key.into(),
                value: Some(value.into()),
            };
            assert!(
                apply_video_in(&store, &path, VideoSource::Round(&round), screen::tests::modes, || Ok(
                    ()
                ))
                .is_err()
            );
            check_unchanged();
        }
        for (width, aspect, rate) in [(1234, 1, "60/1"), (1920, 2, "60/1"), (1920, 1, "240/1")] {
            let mut round = round_video();
            round.screen.width = width;
            round.screen.aspect = aspect;
            round.screen.refresh_rate = rate.into();
            assert!(
                apply_video_in(&store, &path, VideoSource::Round(&round), screen::tests::modes, || Ok(
                    ()
                ))
                .is_err()
            );
            check_unchanged();
        }
        let open = video_blockers(&Probe {
            cs2_running: true,
            ..ready()
        });
        let error = apply_video_in(
            &store,
            &path,
            VideoSource::Round(&round_video()),
            screen::tests::modes,
            || ensure_unblocked(&open),
        )
        .unwrap_err();
        assert_eq!(open[0].id, "cs2Open");
        assert!(error.to_string().contains(&open[0].message));
        check_unchanged();
    }

    #[test]
    fn round_then_round_or_profile_reverts_to_the_original_video_screen_and_convars() {
        for profile in [false, true] {
            let (base, path, convars) = both_files("round-revert-original");
            let store = VideoBackupStore::at(&base);
            let original = std::fs::read_to_string(&path).unwrap();
            let convars_before = kv::set_or_insert(convars::tests::FILE, "r_player_visibility_mode", "0");
            std::fs::write(&convars, &convars_before).unwrap();
            let apply_round = |round: &RoundVideo| {
                apply_video_in(
                    &store,
                    &path,
                    VideoSource::Round(round),
                    screen::tests::modes,
                    || Ok(()),
                )
                .unwrap();
            };
            let mut round = round_video();
            apply_round(&round);
            let first = std::fs::read_to_string(&path).unwrap();
            if profile {
                apply_in(&store, &path, "performance", r#"{"displayMode":"windowed"}"#, || Ok(())).unwrap();
                assert_ne!(std::fs::read_to_string(&convars).unwrap(), convars_before);
            } else {
                round.settings[1].value = Some("8".into());
                round.screen.refresh_rate = "60/1".into();
                apply_round(&round);
                assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars_before);
            }
            assert_ne!(std::fs::read_to_string(&path).unwrap(), first);
            revert_video_in(&store, &path, || Ok(())).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars_before);
            assert_eq!(store.find(&path).unwrap(), None);
            revert_video_in(&store, &path, || Ok(())).unwrap_err();
        }
    }

    #[test]
    fn convars_change_only_on_request_and_revert_brings_them_back() {
        let (base, video, convars) = both_files("convars-apply");
        let store = VideoBackupStore::at(&base);
        let file = |p: &str| std::fs::read_to_string(p).unwrap();
        // Mantendo o fps_max (e o contraste já ativado), o backup fica sem convars: o outro arquivo não muda
        // nem ao reverter.
        let keep = [video::VideoOverride {
            key: "fps_max".into(),
            value: None,
        }];
        let choice = VideoChoice {
            profile_id: "competitive",
            overrides: &keep,
            screen: &Default::default(),
            convars: &[],
        };
        let applied = apply_video_in(
            &store,
            &video,
            VideoSource::Profile(&choice),
            screen::tests::modes,
            || Ok(()),
        )
        .unwrap();
        assert!(!applied.convars && applied.fps_max.is_none());
        assert_eq!(file(&convars), convars::tests::FILE);
        std::fs::write(&convars, convars::tests::FILE.replace("\"60\"", "\"90\"")).unwrap();
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(kv::get_value(&file(&convars), "fps_max_ui$2").as_deref(), Some("90"));

        // O usuário escolhe: muda só essas linhas, e o original é o de antes da primeira mudança.
        let before = file(&convars);
        let applied = apply_convars(&store, &video, &[("fps_max", "240")], || Ok(())).unwrap();
        assert!(applied.convars);
        // Vídeo já igual ao perfil (só o fps_max muda): conta como aplicado, e o backup continua valendo.
        let again = apply_convars(
            &store,
            &video,
            &[("fps_max", "300"), ("fps_max_ui$2", "120")],
            || Ok(()),
        )
        .unwrap();
        assert!(again.video.iter().all(|c| c.key == "fps_max") && again.convars);
        let now = file(&convars);
        assert_eq!(kv::get_value(&now, "fps_max").as_deref(), Some("300"));
        assert_eq!(kv::get_value(&now, "fps_max_ui$2").as_deref(), Some("120"));
        assert_eq!(kv::get_value(&now, "r_fullscreen_gamma").as_deref(), Some("2.2"));
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(file(&convars), before);
        assert_eq!(store.find(&video).unwrap(), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Os perfis ativam o contraste, junto com o vídeo, e o Reverter devolve o valor do usuário.
    #[test]
    fn every_profile_turns_contrast_on_and_revert_brings_it_back() {
        const KEY: &str = convars::CONTRAST;
        let (base, video, convars) = both_files("contrast-default");
        let store = VideoBackupStore::at(&base);
        let off = kv::set_values(convars::tests::FILE, &[(KEY, "0")], false);
        let value = || kv::get_value(&std::fs::read_to_string(&convars).unwrap(), KEY);
        let apply = |profile_id: &str, overrides: &[video::VideoOverride]| {
            let choice = VideoChoice {
                profile_id,
                overrides,
                screen: &Default::default(),
                convars: &[],
            };
            apply_video_in(
                &store,
                &video,
                VideoSource::Profile(&choice),
                screen::tests::modes,
                || Ok(()),
            )
        };
        for id in ["balanced", "performance", "competitive", "skins"] {
            std::fs::write(&convars, &off).unwrap();
            let applied = apply(id, &[]).unwrap();
            assert_eq!(value().as_deref(), Some("1"), "{id}");
            // O resultado do benchmark mostra a mudança com nome e valores do menu.
            let shown = applied.video.iter().find(|c| c.key == KEY).unwrap().localized();
            assert_eq!(
                (shown.label.as_str(), shown.from.as_deref(), shown.to.as_str()),
                ("Boost Player Contrast", Some("Disabled"), "Enabled")
            );
            revert_video_in(&store, &video, || Ok(())).unwrap();
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), off, "{id}");
        }
        // O mesmo para o fps_max 999 dos perfis, e o Reverter devolve o valor exato do usuário.
        let fps = || kv::get_value(&std::fs::read_to_string(&convars).unwrap(), "fps_max");
        for id in ["balanced", "performance", "competitive", "skins"] {
            let original = kv::set_values(&off, &[("fps_max", "356.674164")], false);
            std::fs::write(&convars, &original).unwrap();
            let applied = apply(id, &[]).unwrap();
            assert_eq!(fps().as_deref(), Some("999"), "{id}");
            assert_eq!(applied.fps_max.as_deref(), Some("999"), "{id}");
            let shown = applied.video.iter().find(|c| c.key == "fps_max").unwrap().localized();
            assert_eq!(
                (shown.label.as_str(), shown.from.as_deref(), shown.to.as_str()),
                ("Max FPS In Game", Some("357 FPS"), "999 FPS")
            );
            // O limite dos menus não é do perfil.
            let now = std::fs::read_to_string(&convars).unwrap();
            assert_eq!(kv::get_value(&now, "fps_max_ui$2").as_deref(), Some("60"));
            revert_video_in(&store, &video, || Ok(())).unwrap();
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), original, "{id}");
        }
        // Sem a linha fps_max, o perfil é aplicado sem criá-la.
        std::fs::write(&convars, kv::remove_key(&off, "fps_max")).unwrap();
        assert_eq!(apply("competitive", &[]).unwrap().fps_max, None);
        assert_eq!(fps(), None);
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(fps(), None);
        std::fs::write(&convars, &off).unwrap();
        // Quem escolhe desativar ou manter não tem o contraste ligado pelo perfil.
        apply("competitive", &[convars::tests::choice(KEY, None)]).unwrap();
        assert_eq!(value().as_deref(), Some("0"));
        std::fs::write(&convars, convars::tests::FILE).unwrap();
        apply("competitive", &[convars::tests::choice(KEY, Some("0"))]).unwrap();
        assert_eq!(value().as_deref(), Some("0"));
        // Valor inválido: nada muda.
        apply("competitive", &[convars::tests::choice(KEY, Some("2"))]).unwrap_err();
        assert_eq!(value().as_deref(), Some("0"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_convars_stop_before_either_file_changes() {
        let (base, video, convars) = both_files("convars-invalid");
        let store = VideoBackupStore::at(&base);
        let refused = |list: &[(&str, &str)]| {
            let before = std::fs::read_to_string(&convars).unwrap();
            let e = apply_convars(&store, &video, list, || Ok(())).unwrap_err();
            assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), before);
            assert_eq!(store.find(&video).unwrap(), None);
            e.to_string()
        };
        refused(&[("fps_max", "7")]);
        refused(&[("r_fullscreen_gamma", "2")]);
        // Somente leitura e arquivo quebrado: conferidos antes do vídeo.
        let set_read_only = |on| {
            let mut p = std::fs::metadata(&convars).unwrap().permissions();
            p.set_readonly(on);
            std::fs::set_permissions(&convars, p).unwrap();
        };
        set_read_only(true);
        assert!(refused(&[("fps_max", "240")]).contains("cs2_machine_convars.vcfg is marked as read-only"));
        set_read_only(false);
        std::fs::write(&convars, "\"config\"\n{\n").unwrap();
        refused(&[("fps_max", "240")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Outro programa segura o cs2_video.txt (sem deixar trocar) logo depois de o primeiro arquivo ser gravado.
    fn lock_video(video: &str) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(video)
            .unwrap()
    }

    #[test]
    fn a_failed_second_file_puts_the_first_one_back() {
        let (base, video, convars) = both_files("convars-rollback");
        let store = VideoBackupStore::at(&base);
        let lock = lock_video(&video);
        apply_convars(&store, &video, &[("fps_max", "240")], || Ok(())).unwrap_err();
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars::tests::FILE);
        assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
        assert_eq!(store.find(&video).unwrap(), None, "nada aplicado: sem backup sobrando");
        drop(lock);

        // Reverter também: ou volta tudo, ou nada.
        apply_convars(&store, &video, &[("fps_max", "240")], || Ok(())).unwrap();
        let applied = std::fs::read_to_string(&convars).unwrap();
        let lock = lock_video(&video);
        revert_video_in(&store, &video, || Ok(())).unwrap_err();
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), applied);
        assert!(store.find(&video).unwrap().is_some(), "o Reverter continua disponível");
        drop(lock);
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars::tests::FILE);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unreadable_video_attempts_fps_rollback_and_keeps_revert_available() {
        use std::os::windows::fs::OpenOptionsExt;

        for block_rollback in [false, true] {
            let (base, video, convars) = both_files(if block_rollback {
                "unreadable-video-blocked-rollback"
            } else {
                "unreadable-video-rollback"
            });
            let store = VideoBackupStore::at(&base);
            let original = kv::set_values(convars::tests::FILE, &[("fps_max", "400")], false);
            std::fs::write(&convars, &original).unwrap();
            let checks = Cell::new(0);
            let locks = Cell::new(None);
            let lock = |path: &str| std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
            let error = apply_convars(&store, &video, &[], || {
                checks.set(checks.get() + 1);
                if checks.get() == 3 {
                    let current = std::fs::read_to_string(&convars).unwrap();
                    assert_eq!(kv::get_value(&current, "fps_max").as_deref(), Some("999"));
                    locks.set(Some((lock(&video), block_rollback.then(|| lock(&convars)))));
                }
                Ok(())
            })
            .unwrap_err()
            .to_string();
            drop(locks.into_inner().unwrap());

            let current = std::fs::read_to_string(&convars).unwrap();
            let expected = if block_rollback { "999" } else { "400" };
            assert_eq!(kv::get_value(&current, "fps_max").as_deref(), Some(expected));
            assert!(error.contains("FPS limit settings may still be changed"), "{error}");
            assert!(error.contains("Revert CS2 video"), "{error}");
            assert!(store.find(&video).unwrap().is_some());
            assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
            revert_video_in(&store, &video, || Ok(())).unwrap();
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), original);
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn a_half_apply_is_reported_and_can_be_reverted() {
        let (base, video, convars) = both_files("convars-half");
        let store = VideoBackupStore::at(&base);
        // O CS2 abre entre as duas gravações: o app não escreve mais em nenhum dos arquivos.
        let e = apply_convars(&store, &video, &[("fps_max", "240")], || {
            let first_written = std::fs::read_to_string(&convars).unwrap() != convars::tests::FILE;
            if first_written {
                let current = std::fs::read_to_string(&convars).unwrap();
                std::fs::write(&convars, current.replace("\"0.7\"", "\"0.8\"")).unwrap();
                Err(AppError::Msg("CS2 is open.".into()))
            } else {
                Ok(())
            }
        })
        .unwrap_err()
        .to_string();
        assert!(e.starts_with("CS2 is open.") && e.contains("Revert CS2 video"), "{e}");
        assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(
            std::fs::read_to_string(&convars).unwrap(),
            convars::tests::FILE.replace("\"0.7\"", "\"0.8\"")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_video_apply_and_revert_undo_only_unchanged_convar_values() {
        let (base, video, convars) = both_files("convars-concurrent-rollback");
        let store = VideoBackupStore::at(&base);
        let options = &[("fps_max", "240"), ("fps_max_ui$2", "120")];
        for reverting in [false, true] {
            let new_menu_limit = if reverting { "165" } else { "144" };
            let before = if reverting {
                apply_convars(&store, &video, options, || Ok(())).unwrap();
                std::fs::read_to_string(&convars).unwrap()
            } else {
                convars::tests::FILE.to_string()
            };
            let checks = Cell::new(0);
            let change_during_video_write = || {
                checks.set(checks.get() + 1);
                if checks.get() == 3 {
                    let current = std::fs::read_to_string(&convars).unwrap();
                    std::fs::write(
                        &convars,
                        kv::set_values(
                            &current,
                            &[("fps_max_ui$2", new_menu_limit), ("cl_radar_scale", "0.8")],
                            false,
                        ),
                    )
                    .unwrap();
                    return Err(AppError::Msg("Second write failed.".into()));
                }
                Ok(())
            };
            if reverting {
                revert_video_in(&store, &video, change_during_video_write).unwrap_err();
            } else {
                apply_convars(&store, &video, options, change_during_video_write).unwrap_err();
            }
            assert_eq!(store.find(&video).unwrap().is_some(), reverting);
            assert_eq!(
                std::fs::read_to_string(&convars).unwrap(),
                kv::set_values(
                    &before,
                    &[("fps_max_ui$2", new_menu_limit), ("cl_radar_scale", "0.8")],
                    false,
                )
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_restores_missing_fps_and_video_lines() {
        let (base, video, convars) = both_files("revert-missing-lines");
        let store = VideoBackupStore::at(&base);
        let original_video = std::fs::read_to_string(&video).unwrap();
        apply_convars(&store, &video, &[("fps_max", "240")], || Ok(())).unwrap();
        for (path, key) in [(&video, "setting.mat_vsync"), (&convars, "fps_max")] {
            std::fs::write(path, kv::remove_key(&std::fs::read_to_string(path).unwrap(), key)).unwrap();
        }
        revert_video_in(&store, &video, || Ok(())).unwrap();
        let restored = std::fs::read_to_string(&convars).unwrap();
        assert!(restored.ends_with("\t\t\"fps_max\"\t\t\"0\"\n\t}\n}\n"), "{restored}");
        let restored = std::fs::read_to_string(&video).unwrap();
        assert_eq!(
            kv::get_value(&restored, "setting.mat_vsync"),
            kv::get_value(&original_video, "setting.mat_vsync")
        );
        assert!(store.find(&video).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_reinserts_missing_convar_lines_and_restores_video() {
        let (base, video, convars) = both_files("revert-missing-convar-lines");
        let store = VideoBackupStore::at(&base);
        let original_video = std::fs::read_to_string(&video).unwrap();
        std::fs::write(
            &convars,
            convars::tests::FILE.replace("visibility_mode\"\t\t\"1\"", "visibility_mode\"\t\t\"0\""),
        )
        .unwrap();
        apply_convars(&store, &video, &[("fps_max_ui$2", "120")], || Ok(())).unwrap();
        let mut current = std::fs::read_to_string(&convars).unwrap();
        for key in ["fps_max_ui$2", convars::CONTRAST] {
            current = kv::remove_key(&current, key);
        }
        std::fs::write(&convars, &current).unwrap();
        revert_video_in(&store, &video, || Ok(())).unwrap();
        let restored_convars = std::fs::read_to_string(&convars).unwrap();
        assert_eq!(kv::get_value(&restored_convars, "fps_max_ui$2").as_deref(), Some("60"));
        assert_eq!(
            kv::get_value(&restored_convars, convars::CONTRAST).as_deref(),
            Some("0")
        );
        assert_eq!(std::fs::read_to_string(&video).unwrap(), original_video);
        assert!(store.find(&video).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_keeps_backup_if_safety_refuses_damaged_backup() {
        let (base, video, convars) = both_files("revert-damaged-backup");
        let store = VideoBackupStore::at(&base);
        apply_convars(&store, &video, &[("fps_max_ui$2", "120")], || Ok(())).unwrap();
        let applied_video = std::fs::read_to_string(&video).unwrap();
        let applied_convars = std::fs::read_to_string(&convars).unwrap();
        let mut backup = store.find(&video).unwrap().unwrap();
        backup.convars = vec![("fps_max_ui$2".into(), "-1".into())];
        store.update(&backup).unwrap();
        assert!(matches!(
            revert_video_in(&store, &video, || Ok(())),
            Err(AppError::AntiCheatProtected(_))
        ));
        assert_eq!(std::fs::read_to_string(&video).unwrap(), applied_video);
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), applied_convars);
        assert!(store.find(&video).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn benchmark_keeps_the_fps_limit_the_user_chose() {
        let (base, video, convars) = both_files("convars-bench");
        let store = VideoBackupStore::at(&base);
        apply_convars(
            &store,
            &video,
            &[("fps_max", "240"), ("fps_max_ui$2", "120")],
            || Ok(()),
        )
        .unwrap();
        let chosen = std::fs::read_to_string(&convars).unwrap();
        // O teste captura o limite, o mapa grava 0 e a restauração devolve o do usuário.
        let original = capturable_fps(&chosen).unwrap();
        assert_eq!(original.as_deref(), Some("240"));
        std::fs::write(&convars, kv::set_values(&chosen, &[("fps_max", "0")], false)).unwrap();
        restore_fps_value(&convars, original.as_deref(), None).unwrap();
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), chosen);
        // Um valor que não daria para devolver para antes de abrir o jogo.
        assert!(capturable_fps(&chosen.replace("\"240\"", "\"-1\"")).is_err());
        assert_eq!(capturable_fps("\"a\"\n{\n}\n").unwrap(), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// O Aplicar resolve o pendente antes de gravar (`settle_pending_fps`): depois não sobra nada que passe
    /// por cima da escolha, e o Reverter volta ao limite do usuário, não ao 0 do mapa.
    #[test]
    fn a_pending_restore_does_not_overwrite_a_newer_limit() {
        let (base, video, convars) = both_files("convars-pending");
        let store = VideoBackupStore::at(&base);
        let paths = Paths {
            steam_exe: base.join("steam.exe"),
            console_log: base.join("console.log"),
            cfg_dir: Path::new(&video).parent().map(Into::into),
            active_user: Some(1),
            workshop_dirs: vec![],
            update_pending: false,
        };
        let pending = vec![FpsRestore {
            machine_convars_path: convars.clone(),
            fps_max_original: Some("400".into()),
            telemetry_original: None,
            backup_file: None,
            problem: None,
            problem_code: None,
        }];
        let fps = || kv::get_value(&std::fs::read_to_string(&convars).unwrap(), "fps_max").unwrap();
        // Com o CS2 aberto, continua pendente (e o Aplicar recusa).
        assert_eq!(restore_all(pending.clone(), Some(&paths), true), pending);
        assert_eq!(fps(), "0");
        let left = restore_all(pending.clone(), Some(&paths), false);
        assert!(left.is_empty());
        apply_convars(&store, &video, &[("fps_max", "240")], || Ok(())).unwrap();
        // A próxima abertura do app não tem mais o que restaurar.
        restore_all(left, Some(&paths), false);
        assert_eq!(fps(), "240");
        revert_video_in(&store, &video, || Ok(())).unwrap();
        assert_eq!(fps(), "400");
        let current = std::fs::read_to_string(&convars).unwrap();
        for original in [Some("400".to_string()), None] {
            std::fs::write(&convars, kv::set_values(&current, &[("fps_max", "144")], false)).unwrap();
            let restore = FpsRestore {
                fps_max_original: original,
                ..pending[0].clone()
            };
            assert!(restore_all(vec![restore], Some(&paths), false).is_empty());
            assert_eq!(fps(), "144");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Os problemas novos são salvos só como código e não apareciam na tela (o filtro olhava o texto antigo).
    #[test]
    fn coded_fps_problems_reach_the_screen() {
        let mut r = FpsRestore {
            machine_convars_path: "x".into(),
            fps_max_original: Some("400".into()),
            telemetry_original: None,
            backup_file: None,
            problem: None,
            problem_code: None,
        };
        let shown = |r: &FpsRestore| problems_of(std::slice::from_ref(r), std::env::temp_dir);
        assert!(shown(&r).is_empty());
        r.set_problem(FpsProblem::AccessDenied);
        assert_eq!(shown(&r).len(), 1);
    }

    fn fps_of(path: &str) -> Option<String> {
        kv::get_value(&std::fs::read_to_string(path).unwrap(), "fps_max")
    }

    fn set_fps(path: &str, value: &str) {
        let text = std::fs::read_to_string(path).unwrap();
        std::fs::write(path, kv::set_values(&text, &[("fps_max", value)], false)).unwrap();
    }

    /// Um teste com as rodadas "antes" já feitas: o original é o que estava no arquivo.
    fn bench_at(video: &str, convars: &str) -> BenchState {
        let text = std::fs::read_to_string(convars).unwrap();
        BenchState {
            stage: Stage::Before,
            fps_max_original: capturable_fps(&text).unwrap(),
            telemetry_original: capturable_telemetry(&text),
            machine_convars_path: convars.into(),
            video_path: video.into(),
            ..st()
        }
    }

    /// Uma rodada: o mapa zera o limite e a restauração roda com o jogo fechado.
    fn round(s: &BenchState) {
        set_fps(&s.machine_convars_path, "0");
        restore_fps_max(s).unwrap();
    }

    /// O passo de aplicar do benchmark (sem o Windows), como o `apply_profile`.
    fn apply_step(store: &VideoBackupStore, s: &mut BenchState, overrides: &[video::VideoOverride]) {
        s.stage = Stage::Applying;
        let choice = VideoChoice {
            profile_id: "competitive",
            overrides,
            screen: &Default::default(),
            convars: &[],
        };
        let applied = apply_video_in(
            store,
            &s.video_path,
            VideoSource::Profile(&choice),
            screen::tests::modes,
            || Ok(()),
        )
        .unwrap();
        record_applied(s, applied);
    }

    /// Antes com o limite do usuário, depois com o do perfil: no fim fica o do perfil, e o Reverter devolve
    /// o original.
    #[test]
    fn benchmark_ends_with_the_profile_limit_and_revert_brings_the_original_back() {
        for (overrides, expected) in [
            (vec![], "999"),
            (vec![convars::tests::choice("fps_max", Some("240"))], "240"),
            (vec![convars::tests::choice("fps_max", Some("0"))], "0"),
            (vec![convars::tests::choice("fps_max", None)], "356.674164"),
        ] {
            let (base, video, convars) = both_files("bench-fps-end");
            let store = VideoBackupStore::at(&base);
            set_fps(&convars, "356.674164");
            let mut s = bench_at(&video, &convars);
            round(&s);
            assert_eq!(fps_of(&convars).as_deref(), Some("356.674164"));
            apply_step(&store, &mut s, &overrides);
            s.stage = Stage::After;
            for _ in 0..ROUNDS {
                round(&s);
                assert_eq!(fps_of(&convars).as_deref(), Some(expected), "{expected}");
            }
            revert_video_in(&store, &video, || Ok(())).unwrap();
            assert_eq!(fps_of(&convars).as_deref(), Some("356.674164"));
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn benchmark_never_creates_a_missing_fps_line() {
        let (base, video, convars) = both_files("bench-fps-missing");
        let store = VideoBackupStore::at(&base);
        std::fs::write(&convars, kv::remove_key(convars::tests::FILE, "fps_max")).unwrap();
        let mut s = bench_at(&video, &convars);
        assert_eq!(s.fps_max_original, None);
        // O mapa cria a linha com 0 e a restauração a remove.
        let map = || {
            let text = std::fs::read_to_string(&convars).unwrap();
            std::fs::write(&convars, kv::set_or_insert(&text, "fps_max", "0")).unwrap();
        };
        map();
        restore_fps_max(&s).unwrap();
        apply_step(&store, &mut s, &[]);
        assert_eq!((s.fps_max_applied.clone(), fps_of(&convars)), (None, None));
        s.stage = Stage::After;
        map();
        restore_fps_max(&s).unwrap();
        assert_eq!(fps_of(&convars), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Cancelar ou falhar: antes de aplicar volta o original; depois de aplicar fica o do perfil (o vídeo
    /// também fica). Com o CS2 aberto, o pendente guarda o mesmo valor e não passa por cima de escolha nova.
    #[test]
    fn cancel_and_pending_restore_follow_whether_the_profile_was_applied() {
        let (base, video, convars) = both_files("bench-fps-cancel");
        let store = VideoBackupStore::at(&base);
        let paths = Paths {
            steam_exe: base.join("steam.exe"),
            console_log: base.join("console.log"),
            cfg_dir: Path::new(&video).parent().map(Into::into),
            active_user: Some(1),
            workshop_dirs: vec![],
            update_pending: false,
        };
        set_fps(&convars, "400");
        let mut s = bench_at(&video, &convars);
        // Parou nas rodadas: o mapa deixou 0 e o CS2 ainda está aberto.
        let pending_then_closed = |s: &BenchState| {
            set_fps(&convars, "0");
            let pending = vec![fps_restore_of(s).unwrap()];
            assert_eq!(restore_all(pending.clone(), Some(&paths), true), pending);
            assert_eq!(fps_of(&convars).as_deref(), Some("0"));
            // O pendente salvo em disco volta igual.
            let saved: Vec<FpsRestore> = serde_json::from_str(&serde_json::to_string(&pending).unwrap()).unwrap();
            assert!(restore_all(saved, Some(&paths), false).is_empty());
        };
        pending_then_closed(&s);
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));

        apply_step(&store, &mut s, &[]);
        // Cancelado no meio de aplicar ou esperando o reinício: nada a restaurar, mesmo que o usuário já
        // tenha escolhido "Sem limite" no jogo.
        for stage in [Stage::Applying, Stage::AwaitingRestart] {
            s.stage = stage;
            assert_eq!(fps_restore_of(&s), None);
        }
        s.stage = Stage::After;
        pending_then_closed(&s);
        assert_eq!(fps_of(&convars).as_deref(), Some("999"));
        // Um limite escolhido depois continua.
        let pending = vec![fps_restore_of(&s).unwrap()];
        set_fps(&convars, "144");
        assert!(restore_all(pending, Some(&paths), false).is_empty());
        assert_eq!(fps_of(&convars).as_deref(), Some("144"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_after_restart_keeps_a_limit_chosen_after_apply() {
        let (base, video, convars) = both_files("bench-fps-resume");
        let store = VideoBackupStore::at(&base);
        set_fps(&convars, "400");
        let mut applied = bench_at(&video, &convars);
        apply_step(&store, &mut applied, &[]);
        applied.stage = Stage::AwaitingRestart;
        // Como fica no state.json.
        let saved: BenchState = serde_json::from_str(&serde_json::to_string(&applied).unwrap()).unwrap();
        assert_eq!(saved.fps_max_applied.as_deref(), Some("999"));
        for choice in ["999", "240", "0"] {
            set_fps(&convars, choice);
            let mut s = saved.clone();
            adopt_fps_choice(&mut s, true).unwrap();
            s.stage = Stage::After;
            round(&s);
            assert_eq!(fps_of(&convars).as_deref(), Some(choice));
        }
        // Interrompido no meio do "depois": o 0 é do mapa; outro valor é do usuário.
        for (left, expected) in [("0", "999"), ("240", "240")] {
            let mut s = saved.clone();
            s.stage = Stage::After;
            set_fps(&convars, left);
            adopt_fps_choice(&mut s, false).unwrap();
            round(&s);
            assert_eq!(fps_of(&convars).as_deref(), Some(expected));
        }
        // Estado salvo por uma versão anterior (sem o campo): volta o original.
        let mut json = serde_json::to_value(&saved).unwrap();
        json.as_object_mut().unwrap().remove("fpsMaxApplied").unwrap();
        let old: BenchState = serde_json::from_value(json).unwrap();
        assert_eq!(fps_max_target(&old), Some("400"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn apply_settles_a_pending_limit_unless_the_user_keeps_the_current_one() {
        assert!(writes_fps_max(&[]));
        assert!(writes_fps_max(&[convars::tests::choice("fps_max", Some("240"))]));
        assert!(!writes_fps_max(&[convars::tests::choice("fps_max", None)]));
    }

    #[test]
    fn video_backup_is_the_original_and_is_made_once() {
        let (base, convars) = convars_file("video-backup-once", CONVARS);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        let path = video.to_string_lossy().into_owned();
        std::fs::write(&video, VIDEO).unwrap();
        let store = VideoBackupStore::at(&base);
        let backups = || {
            std::fs::read_dir(&base)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(VIDEO_BACKUP_PREFIX))
                .count()
        };
        apply_in(&store, &path, "competitive", "{}", || Ok(())).unwrap();
        let first = store.find(&path).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(store.path_of(&first)).unwrap(), VIDEO);
        apply_in(&store, &path, "balanced", "{}", || Ok(())).unwrap();
        // Sem diferença: não grava nem cria backup.
        assert!(apply_in(&store, &path, "balanced", "{}", || Ok(())).unwrap().is_empty());
        assert_eq!(store.find(&path).unwrap(), Some(first));
        assert_eq!(backups(), 1);
        revert_video_in(&store, &path, || Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&video).unwrap(), VIDEO);
        assert_eq!(store.find(&path).unwrap(), None);
        assert!(revert_video_in(&store, &path, || Ok(())).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_video_write_leaves_no_backup_behind() {
        let (base, convars) = convars_file("video-backup-failed", CONVARS);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        let path = video.to_string_lossy().into_owned();
        std::fs::write(&video, VIDEO).unwrap();
        let store = VideoBackupStore::at(&base);
        // O jogo grava entre a leitura e a troca: recusado.
        let from_game = VIDEO.replace("\"8\"", "\"2\"");
        let calls = Cell::new(0);
        apply_in(&store, &path, "competitive", "{}", || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                std::fs::write(&video, &from_game).unwrap();
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(std::fs::read_to_string(&video).unwrap(), from_game);
        assert_eq!(store.find(&path).unwrap(), None);
        // O próximo Aplicar guarda o que o usuário tem agora, não a leitura antiga.
        apply_in(&store, &path, "competitive", "{}", || Ok(())).unwrap();
        revert_video_in(&store, &path, || Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&video).unwrap(), from_game);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn benchmark_refuses_screen_and_convar_edits() {
        let request = |extra: &str| -> Cs2BenchRequest {
            serde_json::from_str(&format!(
                r#"{{"profileId":"competitive","changes":[],"actions":[],"createRestorePoint":false{extra}}}"#
            ))
            .unwrap()
        };
        assert!(refuse_apply_only_edits(&request("")).is_ok());
        for edit in [
            r#","screen":{"displayMode":"windowed"}"#,
            r#","screen":{"resolution":{"width":1280,"height":960}}"#,
            r#","screen":{"refreshRate":"60/1"}"#,
            r#","convarOverrides":[{"key":"fps_max_ui$2","value":"240"}]"#,
        ] {
            // Recusado pelo próprio comando, antes de olhar ou abrir qualquer coisa.
            let e = run_fresh(&Runner::new(None), request(edit)).unwrap_err();
            assert!(
                e.message
                    .starts_with("Use Apply for screen and menu FPS limit changes."),
                "{edit}: {e}"
            );
        }
    }

    #[test]
    fn screen_changes_only_on_request_and_revert_brings_it_back() {
        let (base, convars) = convars_file("video-screen", CONVARS);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        let path = video.to_string_lossy().into_owned();
        let file = || std::fs::read_to_string(&video).unwrap();
        let set_size = |width, height| {
            let size = [("setting.defaultres", width), ("setting.defaultresheight", height)];
            std::fs::write(&video, kv::set_values(&file(), &size, false)).unwrap();
        };
        let without_graphics = |text: &str| {
            text.split('\n')
                .filter(|l| !safety::kv_line_key(l).is_some_and(|k| safety::CS2_VIDEO_KEYS.contains(&k)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let store = VideoBackupStore::at(&base);
        let apply = |json: &str| apply_in(&store, &path, "competitive", json, || Ok(()));
        let revert = || revert_video_in(&store, &path, || Ok(())).unwrap();
        std::fs::write(&video, screen::tests::FILE).unwrap();

        // Só o perfil: as linhas da tela continuam idênticas.
        apply("{}").unwrap();
        assert_eq!(without_graphics(&file()), without_graphics(screen::tests::FILE));

        // O usuário muda a resolução no jogo. Este backup não tem a tela (como os de versões antigas):
        // reverter não pode trazer de volta a resolução do arquivo antigo.
        set_size("1024", "768");
        revert();
        assert_eq!(kv::get_value(&file(), "setting.defaultres").as_deref(), Some("1024"));

        // Perfil primeiro, tela depois: o original da tela é o de antes da primeira mudança dela.
        apply("{}").unwrap();
        set_size("1280", "960");
        let before = file();
        assert!(apply(r#"{"resolution":{"width":1234,"height":567}}"#).is_err());
        assert_eq!(file(), before, "modo recusado não grava nada");
        apply(r#"{"resolution":{"width":1920,"height":1080},"refreshRate":"60/1"}"#).unwrap();
        apply(r#"{"displayMode":"windowed"}"#).unwrap();
        assert_eq!(
            kv::get_value(&file(), "setting.refreshrate_numerator").as_deref(),
            Some("0")
        );
        revert();
        assert_eq!(without_graphics(&file()), without_graphics(&before));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn skins_applies_the_highest_supported_resolution_and_reverts() {
        for (name, sizes, native, expected) in [
            (
                "1080p",
                &[(2560, 1080), (1920, 1080)][..],
                Some((1920, 1080)),
                Some((1920, 1080)),
            ),
            (
                "1440p",
                &[(2560, 1440), (1920, 1080)],
                Some((2560, 1440)),
                Some((2560, 1440)),
            ),
            (
                "ultrawide",
                &[(3840, 2160), (3440, 1440), (2560, 1080)],
                Some((3440, 1440)),
                Some((3440, 1440)),
            ),
            (
                "unknown-aspect",
                &[(3440, 1440), (3200, 1800)],
                None,
                Some((3200, 1800)),
            ),
            ("unknown-modes", &[], None, None),
        ] {
            let (base, path, convars) = both_files(name);
            let store = VideoBackupStore::at(&base);
            let original = kv::set_values(
                screen::tests::FILE,
                &[
                    ("VendorID", "4318"),
                    ("setting.videocfg_ao_detail", "1"),
                    ("setting.videocfg_hdr_detail", "3"),
                ],
                true,
            );
            std::fs::write(&path, &original).unwrap();
            let modes = |_| screen::tests::mode_list(sizes, native);
            let now = screen::read(&original, modes).unwrap();
            let skins = video::profiles(Some(&original), None, Some(&now)).pop().unwrap();
            assert_eq!(skins.id, "skins");
            assert_eq!(
                skins.screen.resolution,
                expected.map(|(width, height)| screen::Size { width, height }),
                "{name}"
            );
            let screen_edit = screen::ScreenEdit {
                display_mode: Some(skins.screen.display_mode),
                resolution: skins.screen.resolution,
                refresh_rate: None,
            };
            let choice = VideoChoice {
                profile_id: &skins.id,
                overrides: &[],
                screen: &screen_edit,
                convars: &[],
            };
            apply_video_in(&store, &path, VideoSource::Profile(&choice), modes, || Ok(())).unwrap();
            let applied = std::fs::read_to_string(&path).unwrap();
            let screen = screen::read(&applied, modes).unwrap();
            assert_eq!(
                (screen.width, screen.height),
                expected.unwrap_or((now.width, now.height)),
                "{name}"
            );
            assert_eq!(screen.display_mode, screen::DisplayMode::FullscreenWindowed);
            assert!(screen.refresh_rate.is_none());
            assert_eq!(
                kv::get_value(&applied, "setting.videocfg_ao_detail").as_deref(),
                Some("3")
            );
            assert_eq!(
                kv::get_value(&applied, "setting.videocfg_hdr_detail").as_deref(),
                Some("-1")
            );

            revert_video_in(&store, &path, || Ok(())).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original, "{name}");
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars::tests::FILE);
            std::fs::remove_dir_all(&base).unwrap();
        }
    }

    #[test]
    fn stale_performance_resolution_is_rejected_before_writing() {
        let (base, video, convars) = both_files("video-screen-performance-unavailable");
        let store = VideoBackupStore::at(&base);
        let choice = VideoChoice {
            profile_id: "performance",
            overrides: &[],
            screen: &serde_json::from_str(r#"{"resolution":{"width":1024,"height":768},"refreshRate":"60/1"}"#)
                .unwrap(),
            convars: &[],
        };
        let modes = |monitor| {
            let mut modes = screen::tests::modes(monitor);
            modes
                .resolutions
                .retain(|mode| (mode.width, mode.height) != (1024, 768));
            modes
        };
        let error = apply_video_in(&store, &video, VideoSource::Profile(&choice), modes, || Ok(()))
            .err()
            .unwrap();
        assert_eq!(error.to_string(), t!("cs2bench.videoApply.unsupportedScreen"));
        assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
        assert_eq!(std::fs::read_to_string(&convars).unwrap(), convars::tests::FILE);
        assert_eq!(store.find(&video).unwrap(), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_screen_write_keeps_the_previous_backup_entry() {
        let (base, convars) = convars_file("video-screen-failed", CONVARS);
        let video = Path::new(&convars).with_file_name("cs2_video.txt");
        let path = video.to_string_lossy().into_owned();
        std::fs::write(&video, screen::tests::FILE).unwrap();
        let store = VideoBackupStore::at(&base);
        apply_in(&store, &path, "competitive", "{}", || Ok(())).unwrap();
        let before = store.find(&path).unwrap();
        let calls = Cell::new(0);
        apply_in(&store, &path, "competitive", r#"{"displayMode":"windowed"}"#, || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                std::fs::write(&video, screen::tests::windowed_file()).unwrap();
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(calls.get(), 2);
        assert_eq!(store.find(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn revert_stays_available_with_steam_closed() {
        let base = crate::safety::tests::real_temp_dir("video-revert-closed");
        let store = VideoBackupStore::at(&base);
        let paths = |cfg: Option<&str>, active_user| Paths {
            steam_exe: r"C:\Steam\steam.exe".into(),
            console_log: r"C:\Steam\console.log".into(),
            cfg_dir: cfg.map(Into::into),
            active_user,
            workshop_dirs: vec![],
            update_pending: false,
        };
        let cfg = r"C:\Steam\userdata\42\730\local\cfg";
        let saved = store.create(&format!(r"{cfg}\cs2_video.txt"), VIDEO).unwrap();
        assert_eq!(revert_backup(&store, &paths(Some(cfg), Some(42))), Some(saved.clone()));
        assert_eq!(revert_backup(&store, &paths(Some(cfg), None)), Some(saved.clone()));
        assert_eq!(revert_backup(&store, &paths(None, None)), Some(saved), "várias contas");
        // Outra conta logada: o backup não é dela.
        assert_eq!(revert_backup(&store, &paths(None, Some(43))), None);

        let closed = Probe {
            elevated: false,
            steam_running: false,
            steam_logged_in: false,
            ..ready()
        };
        assert!(revert_blockers(&closed).is_empty());
        let open = revert_blockers(&Probe {
            cs2_running: true,
            video_linked: true,
            ..closed
        });
        assert_eq!(
            open.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["configLinked", "cs2Open"]
        );
        assert_eq!(open[1].message, "Close CS2 before reverting.");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_notices_a_login_that_happens_after_the_app_opens() {
        let _guard = RunGuard::acquire_for_test();
        let calls = Cell::new(0);
        let locate = || {
            calls.set(calls.get() + 1);
            Some(Paths {
                steam_exe: r"C:\Steam\steam.exe".into(),
                console_log: r"C:\Steam\console.log".into(),
                cfg_dir: None,
                // O FreeBoost abre antes da Steam: sem conta nas primeiras voltas.
                active_user: (calls.get() > 2).then_some(42),
                workshop_dirs: vec![],
                update_pending: false,
            })
        };
        let paths = wait_for_steam(&Runner::new(None), locate, |p| p.active_user.is_some()).unwrap();
        assert_eq!((paths.active_user, calls.get()), (Some(42), 3));
    }

    #[test]
    fn write_config_refuses_a_junction() {
        let base = crate::safety::tests::real_temp_dir("cs2junction");
        let real = base.join(r"real\730\local\cfg");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("cs2_machine_convars.vcfg"), CONVARS).unwrap();
        std::fs::create_dir_all(base.join("userdata")).unwrap();
        crate::safety::tests::make_junction(&base.join(r"userdata\42"), &base.join("real"));
        let path = base.join(r"userdata\42\730\local\cfg\cs2_machine_convars.vcfg");
        let new = CONVARS.replace("\"0\"", "\"400\"");
        let err = write_config(&path.to_string_lossy(), CONVARS, &new).unwrap_err();
        assert!(matches!(err, AppError::AntiCheatProtected(_)), "{err}");
        assert_eq!(
            std::fs::read_to_string(real.join("cs2_machine_convars.vcfg")).unwrap(),
            CONVARS
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn restores_the_original_fps_max() {
        let (base, path) = convars_file("fpsmax", CONVARS);
        let mut s = BenchState {
            machine_convars_path: path.clone(),
            ..st()
        };
        restore_fps_max(&s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"fps_max\"\t\t\"400\""), "{text}");
        assert!(text.contains("r_fullscreen_gamma"));
        // A linha não existia antes: é removida.
        std::fs::write(&path, CONVARS).unwrap();
        s.fps_max_original = None;
        restore_fps_max(&s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("fps_max") && text.contains("r_fullscreen_gamma"),
            "{text}"
        );
        // A linha sumiu mas havia valor: é inserida de volta (só a linha fps_max muda).
        s.fps_max_original = Some("400".into());
        restore_fps_max(&s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\t\"fps_max\"\t\t\"400\"\n"), "{text}");
        kv::validate(&text).unwrap();
        // Sem captura, não mexe.
        std::fs::write(&path, CONVARS).unwrap();
        s.fps_max_captured = false;
        restore_fps_max(&s).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CONVARS);
        assert!(fps_restore_of(&s).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_fps_max_line_goes_back_inside_the_convars_block() {
        let nested =
            "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"fps_max\"\t\t\"0\"\n\t\t\"fps_max_ui$2\"\t\t\"60\"\n\t}\n}\n";
        let (base, path) = convars_file("fpsinsert", &kv::remove_key(nested, "fps_max"));
        restore_fps_value(&path, Some("240"), None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"fps_max_ui$2\"\t\t\"60\"\n\t\t\"fps_max\"\t\t\"240\"\n\t}\n}\n"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lasting_restore_failures_are_reported_without_the_steam_id() {
        // Caminho fora do padrão: recusado pelo safety.rs = problema que não passa sozinho.
        let r = FpsRestore {
            machine_convars_path: r"C:\Steam\userdata\987654\730\local\cfg\outro.vcfg".into(),
            fps_max_original: Some("400".into()),
            telemetry_original: None,
            backup_file: Some("cs2_machine_convars-20261225-120000.vcfg".into()),
            problem: None,
            problem_code: None,
        };
        let paths = Paths {
            steam_exe: r"C:\Steam\steam.exe".into(),
            console_log: r"C:\Steam\console.log".into(),
            cfg_dir: Some(r"C:\Steam\userdata\987654\730\local\cfg".into()),
            active_user: Some(987654),
            workshop_dirs: vec![],
            update_pending: false,
        };
        // A conta logada é outra: espera (não é problema).
        assert_eq!(try_restore(&r, Some(&paths), false), Ok(false));
        // CS2 aberto: espera.
        assert_eq!(try_restore(&r, Some(&paths), true), Ok(false));
        let r = FpsRestore {
            machine_convars_path: r"C:\Steam\userdata\987654\730\local\cfg\cs2_machine_convars.vcfg".into(),
            ..r
        };
        // Mesma conta, arquivo inexistente: problema, e a mensagem não tem o SteamID.
        let why = try_restore(&r, Some(&paths), false).unwrap_err();
        assert!(!why.message().contains("987654"), "{why:?}");
        // Backup existente: o caminho do arquivo; sem ele, a pasta.
        let backups = crate::safety::tests::real_temp_dir("fpsproblem");
        let problem = problem_of(
            &FpsRestore {
                problem_code: Some(why),
                ..r.clone()
            },
            &backups,
        )
        .unwrap();
        assert_eq!(problem.reason, why.message());
        assert_eq!(problem.fps_max_original.as_deref(), Some("400"));
        assert_eq!(problem.backup_path.as_deref(), Some(&*backups.to_string_lossy()));
        std::fs::write(backups.join("cs2_machine_convars-20261225-120000.vcfg"), "x").unwrap();
        let problem = problem_of(
            &FpsRestore {
                problem_code: Some(why),
                ..r.clone()
            },
            &backups,
        )
        .unwrap();
        let backup = problem.backup_path.unwrap();
        assert!(backup.ends_with("cs2_machine_convars-20261225-120000.vcfg"), "{backup}");
        assert!(!backup.contains("987654") && !backup.contains("userdata"), "{backup}");
        assert!(
            problem_of(&r, &backups).is_none(),
            "sem problema registrado, nada para a tela"
        );
        let _ = std::fs::remove_dir_all(&backups);
    }

    #[test]
    fn state_paths_must_match_the_located_ones() {
        let paths = Paths {
            steam_exe: r"C:\Steam\steam.exe".into(),
            console_log: r"C:\Steam\console.log".into(),
            cfg_dir: Some(r"C:\Steam\userdata\42\730\local\cfg".into()),
            active_user: Some(42),
            workshop_dirs: vec![],
            update_pending: false,
        };
        let mut s = BenchState {
            machine_convars_path: r"c:/steam/USERDATA/42/730/local/cfg/cs2_machine_convars.vcfg".into(),
            video_path: r"C:\Steam\userdata\42\730\local\cfg\cs2_video.txt".into(),
            ..st()
        };
        assert!(ensure_state_matches(&s, &paths).is_ok());
        s.video_path = r"C:\Steam\userdata\43\730\local\cfg\cs2_video.txt".into();
        assert!(ensure_state_matches(&s, &paths).is_err());
        let none = Paths { cfg_dir: None, ..paths };
        assert!(ensure_state_matches(&st(), &none).is_err());
    }

    #[test]
    fn pending_reports_whether_the_pc_restarted() {
        let at = |time| state::BootMark { time, id: None };
        let s = BenchState {
            stage: Stage::AwaitingRestart,
            boot_time_at_apply: Some(1_000),
            ..st()
        };
        assert!(!pending_of(&s, at(1_010)).restart_done);
        assert!(pending_of(&s, at(9_000)).restart_done);
        // Com o BootId gravado: o mesmo boot (relógio acertado) não conta como reinício.
        let with_id = BenchState {
            boot_id_at_apply: Some(5),
            ..s.clone()
        };
        assert!(
            !pending_of(
                &with_id,
                state::BootMark {
                    time: 9_000,
                    id: Some(5)
                }
            )
            .restart_done
        );
        assert!(
            pending_of(
                &with_id,
                state::BootMark {
                    time: 9_000,
                    id: Some(6)
                }
            )
            .restart_done
        );
        assert!(
            !pending_of(
                &BenchState {
                    stage: Stage::Applying,
                    ..s
                },
                at(9_000)
            )
            .restart_done
        );
    }

    #[test]
    fn result_compares_averages_and_flags_map_change() {
        let after = [
            VProfResult {
                avg_fps: 230.0,
                p1_fps: 120.0,
                frames: None,
            },
            VProfResult {
                avg_fps: 240.0,
                p1_fps: 130.0,
                frames: None,
            },
        ];
        let r = build_result(&st(), &after, Some(100), 20).unwrap();
        assert_eq!((r.before.avg_fps, r.after.avg_fps), (205.0, 235.0));
        assert_eq!((r.before.p1_fps, r.after.p1_fps), (105.0, 125.0));
        assert_eq!(r.avg_delta_pct, 14.6);
        assert_eq!(r.p1_delta_pct, 19.0);
        assert!(!r.map_changed && r.restarted);
        // Em disco, sem nome traduzido; a tela recebe o nome no idioma atual.
        assert_eq!(r.profile_name, "");
        assert_eq!(localized_result(r.clone()).profile_name, "Competitive");
        // Resultado antigo de um perfil que não existe mais: mantém o nome salvo.
        let gone = Cs2BenchResult {
            profile_id: "removido".into(),
            profile_name: "Antigo".into(),
            ..r.clone()
        };
        assert_eq!(localized_result(gone).profile_name, "Antigo");
        assert!(build_result(&st(), &after, Some(101), 20).unwrap().map_changed);
        // Data do mapa desconhecida não acusa mudança.
        assert!(!build_result(&st(), &after, None, 20).unwrap().map_changed);
        assert!(build_result(&st(), &[], Some(100), 20).is_none());
    }

    #[test]
    fn progress_is_monotonic_over_the_flow() {
        let steps = [
            Runner::percent(None, Phase::Checking, 0, 0.0),
            Runner::percent(Some(Stage::Before), Phase::Benchmarking, 1, 0.5),
            Runner::percent(Some(Stage::Before), Phase::Benchmarking, ROUNDS, 0.9),
            Runner::percent(None, Phase::ApplyingVideo, 0, 0.4),
            Runner::percent(None, Phase::WaitingSteam, 0, 0.0),
            Runner::percent(Some(Stage::After), Phase::Benchmarking, 1, 0.1),
            Runner::percent(Some(Stage::After), Phase::Closing, ROUNDS, 1.0),
            Runner::percent(None, Phase::Finishing, 0, 1.0),
        ];
        assert!(steps.windows(2).all(|w| w[0] <= w[1]), "{steps:?}");
        assert_eq!(steps[steps.len() - 1], 100.0);
        // "Fechando" fora das rodadas (limpeza) não volta a barra para 0%.
        let runner = Runner::new(None);
        runner.emit(Phase::Benchmarking, Some(Stage::Before), 2, 0.5, "x");
        let before = runner.last_percent.get();
        runner.emit(Phase::Closing, None, 0, 1.0, "x");
        assert!(before > 0.0 && runner.last_percent.get() == before);
    }

    #[test]
    fn play_button_is_refused_while_a_benchmark_runs() {
        let _guard = RunGuard::acquire_for_test();
        assert!(play_guard().is_err());
    }

    #[test]
    fn cancel_flag_stops_sleep() {
        let _guard = RunGuard::acquire_for_test();
        assert!(RunGuard::acquire().is_err(), "um benchmark por vez");
        assert!(RunGuard::acquire_quiet().is_none(), "nem a manutenção em segundo plano");
        let runner = Runner::new(None);
        assert!(runner.sleep(Duration::from_millis(10)).is_ok());
        CANCEL.store(true, Ordering::SeqCst);
        assert!(matches!(runner.sleep(Duration::from_secs(5)), Err(AppError::Cancelled)));
    }

    #[test]
    fn cancel_during_last_before_close_skips_apply() {
        let _guard = RunGuard::acquire_for_test();
        let applied = Cell::new(false);
        let error = run_fresh_steps(
            &Runner::new(None),
            &mut st(),
            |_| {
                CANCEL.store(true, Ordering::SeqCst);
                Ok(())
            },
            |_| {
                applied.set(true);
                Err(AppError::Cancelled)
            },
            |_| unreachable!(),
        )
        .unwrap_err();
        assert!(matches!(error, AppError::Cancelled));
        assert!(!applied.get());
    }

    #[test]
    fn cancel_during_apply_takes_cancel_path_even_when_restart_is_needed() {
        let _guard = RunGuard::acquire_for_test();
        let error = run_fresh_steps(
            &Runner::new(None),
            &mut st(),
            |_| Ok(()),
            |_| {
                CANCEL.store(true, Ordering::SeqCst);
                Ok(Cs2BenchOutcome {
                    awaiting_restart: true,
                    auto_resume: false,
                    windows: None,
                    result: None,
                })
            },
            |_| unreachable!(),
        )
        .unwrap_err();
        assert!(matches!(error, AppError::Cancelled));
    }

    #[test]
    fn status_serializes_camel_case() {
        let s = Cs2BenchStatus {
            full_restore_pending: false,
            full_plan: None,
            full_report: None,
            installed: true,
            steam_logged_in: false,
            gpu_vendor: Some(gpu_vendor::GpuVendor::Amd),
            blockers: vec![],
            video_blockers: vec![],
            video_target: None,
            screen: screen::read(screen::tests::FILE, screen::tests::modes),
            video_settings: video::recorded_settings(screen::tests::FILE),
            convars: convars::settings(convars::tests::FILE),
            pending: None,
            fps_restore_pending: false,
            fps_restore_problems: vec![FpsRestoreProblem {
                reason: "x".into(),
                fps_max_original: None,
                backup_path: None,
            }],
            opened_without_restart: false,
            running: false,
            video_backup_at: None,
            profiles: video::profiles(None, None, None),
            rounds: ROUNDS,
        };
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains(r#""gpuVendor":"amd""#));
        for k in [
            "steamLoggedIn",
            "fullRestorePending",
            "fullPlan",
            "fullReport",
            "videoBackupAt",
            "videoBlockers",
            "videoTarget",
            "videoSettings",
            "\"displayMode\":\"fullscreen\"",
            "\"key\":\"fps_max_ui$2\"",
            "\"refreshRate\":{\"value\":\"144/1\"",
            "fpsRestorePending",
            "fpsRestoreProblems",
            "backupPath",
            "openedWithoutRestart",
            "windowsProfileId",
            "valueLabel",
            "nvidiaOnly",
        ] {
            assert!(j.contains(k), "{k}");
        }
    }

    #[test]
    fn with_telemetry_restored_only_undoes_map_zero_on_existing_line() {
        let base = "\"config\"\r\n{\r\n\t\"convars\"\r\n\t{\r\n\t\t\"cl_hud_telemetry_frametime_show\"\t\t\"0\"\r\n\t\t\"fps_max\"\t\t\"0\"\r\n\t}\r\n}\r\n";
        assert_eq!(
            with_telemetry_restored(base, Some("1")),
            base.replace("show\"\t\t\"0\"", "show\"\t\t\"1\"")
        );
        assert_eq!(
            with_telemetry_restored(base, Some("2")),
            base.replace("show\"\t\t\"0\"", "show\"\t\t\"2\"")
        );
        assert_eq!(with_telemetry_restored(base, Some("0")), base);
        assert_eq!(with_telemetry_restored(base, None), base);
        for odd in ["3", "-1", "1.0", "1 ", "abc", ""] {
            assert_eq!(with_telemetry_restored(base, Some(odd)), base, "{odd:?}");
        }
        let two = base.replace("show\"\t\t\"0\"", "show\"\t\t\"2\"");
        assert_eq!(with_telemetry_restored(&two, Some("1")), two);
        let missing = kv::remove_key(base, convars::TELEMETRY);
        assert_eq!(with_telemetry_restored(&missing, Some("1")), missing);
    }

    #[test]
    fn benchmark_restores_telemetry_across_rounds_cancel_pending_and_resume() {
        let (base, video, convars) = both_files("bench-telemetry");
        let store = VideoBackupStore::at(&base);
        let paths = Paths {
            steam_exe: base.join("steam.exe"),
            console_log: base.join("console.log"),
            cfg_dir: Path::new(&video).parent().map(Into::into),
            active_user: Some(1),
            workshop_dirs: vec![],
            update_pending: false,
        };
        let telemetry_of = |path: &str| kv::get_value(&std::fs::read_to_string(path).unwrap(), convars::TELEMETRY);
        let write_both = |fps: &str, telemetry: Option<&str>| {
            let mut text = kv::set_values(convars::tests::FILE, &[("fps_max", fps)], false);
            if let Some(v) = telemetry {
                text = kv::set_or_insert(&text, convars::TELEMETRY, v);
            }
            std::fs::write(&convars, text).unwrap();
        };

        // Rodada normal, cancelamento e pendente após falha: 1 e 2 voltam.
        for original in ["1", "2"] {
            write_both("400", Some(original));
            let before_text = std::fs::read_to_string(&convars).unwrap();
            let s = bench_at(&video, &convars);
            assert_eq!(s.telemetry_original.as_deref(), Some(original));
            write_both("0", Some("0"));
            restore_fps_max(&s).unwrap();
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), before_text);

            // Falha com o CS2 aberto: o pendente salvo em disco devolve ambos ao fechar.
            write_both("0", Some("0"));
            let pending = vec![fps_restore_of(&s).unwrap()];
            assert_eq!(restore_all(pending.clone(), Some(&paths), true), pending);
            assert_eq!(telemetry_of(&convars).as_deref(), Some("0"));
            let saved: Vec<FpsRestore> = serde_json::from_str(&serde_json::to_string(&pending).unwrap()).unwrap();
            assert!(restore_all(saved, Some(&paths), false).is_empty());
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), before_text);
        }

        // Escolha posterior diferente de 0 é mantida.
        write_both("400", Some("1"));
        let s = bench_at(&video, &convars);
        write_both("0", Some("2"));
        let pending = vec![fps_restore_of(&s).unwrap()];
        assert!(restore_all(pending, Some(&paths), false).is_empty());
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars).as_deref(), Some("2"));

        // Original 0 fica em 0.
        write_both("400", Some("0"));
        let s = bench_at(&video, &convars);
        write_both("0", Some("0"));
        restore_fps_max(&s).unwrap();
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars).as_deref(), Some("0"));

        // Linha ausente continua ausente (nunca inserida), e fps_max volta.
        write_both("400", Some("1"));
        let s = bench_at(&video, &convars);
        write_both("0", None);
        restore_fps_max(&s).unwrap();
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars), None);

        // Valor inesperado no original ou no arquivo nunca impede a restauração do fps_max.
        write_both("400", Some("3"));
        let s = bench_at(&video, &convars);
        assert_eq!(s.telemetry_original, None);
        write_both("0", Some("0"));
        let odd_pending = vec![FpsRestore {
            telemetry_original: Some("3".into()),
            ..fps_restore_of(&s).unwrap()
        }];
        assert!(restore_all(odd_pending, Some(&paths), false).is_empty());
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars).as_deref(), Some("0"));

        write_both("0", Some("3"));
        restore_fps_value(&convars, Some("400"), Some("1")).unwrap();
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars).as_deref(), Some("3"));

        // Retomada (`adopt_fps_choice`): valor escolhido entre Aplicar e retomar é mantido (inclusive 0).
        write_both("400", Some("1"));
        let mut applied = bench_at(&video, &convars);
        apply_step(&store, &mut applied, &[]);
        applied.stage = Stage::AwaitingRestart;
        let saved: BenchState = serde_json::from_str(&serde_json::to_string(&applied).unwrap()).unwrap();
        for choice in ["2", "1", "0"] {
            write_both("999", Some(choice));
            let mut resumed = saved.clone();
            adopt_fps_choice(&mut resumed, true).unwrap();
            adopt_fps_choice(&mut resumed, false).unwrap();
            resumed.stage = Stage::After;
            write_both("0", Some("0"));
            restore_fps_max(&resumed).unwrap();
            assert_eq!(fps_of(&convars).as_deref(), Some("999"), "{choice}");
            assert_eq!(telemetry_of(&convars).as_deref(), Some(choice), "{choice}");
        }
        // Interrompido no meio do "depois": 0 é do mapa (volta 1); outro valor é do usuário.
        for (left, expected) in [("0", "1"), ("2", "2")] {
            write_both("0", Some(left));
            let mut resumed = saved.clone();
            resumed.stage = Stage::After;
            adopt_fps_choice(&mut resumed, false).unwrap();
            write_both("0", Some("0"));
            restore_fps_max(&resumed).unwrap();
            assert_eq!(telemetry_of(&convars).as_deref(), Some(expected), "{left}");
        }

        // JSON antigo de pendente (sem telemetryOriginal) carrega e restaura fps_max.
        write_both("0", Some("0"));
        let old_json = serde_json::json!([{
            "machineConvarsPath": convars,
            "fpsMaxOriginal": "400"
        }])
        .to_string();
        let old_list: Vec<FpsRestore> = serde_json::from_str(&old_json).unwrap();
        assert_eq!(old_list[0].telemetry_original, None);
        assert!(restore_all(old_list, Some(&paths), false).is_empty());
        assert_eq!(fps_of(&convars).as_deref(), Some("400"));
        assert_eq!(telemetry_of(&convars).as_deref(), Some("0"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn profiles_and_round_apply_refuse_telemetry_key() {
        let (base, video, convars) = both_files("telemetry-profile-refused");
        let store = VideoBackupStore::at(&base);
        let original_convars = kv::set_or_insert(convars::tests::FILE, convars::TELEMETRY, "1");
        std::fs::write(&convars, &original_convars).unwrap();
        let check_unchanged = || {
            assert_eq!(std::fs::read_to_string(&video).unwrap(), screen::tests::FILE);
            assert_eq!(std::fs::read_to_string(&convars).unwrap(), original_convars);
            assert_eq!(store.find(&video).unwrap(), None);
        };
        let telemetry = [convars::tests::choice(convars::TELEMETRY, Some("2"))];
        for (overrides, limits) in [(&telemetry[..], &[][..]), (&[][..], &telemetry[..])] {
            let choice = VideoChoice {
                profile_id: "competitive",
                overrides,
                screen: &Default::default(),
                convars: limits,
            };
            let res = apply_video_in(
                &store,
                &video,
                VideoSource::Profile(&choice),
                screen::tests::modes,
                || Ok(()),
            );
            assert!(res.is_err());
            check_unchanged();
        }
        let mut round = round_video();
        round
            .settings
            .push(convars::tests::choice(convars::TELEMETRY, Some("2")));
        let res = apply_video_in(&store, &video, VideoSource::Round(&round), screen::tests::modes, || {
            Ok(())
        });
        assert!(res.is_err());
        check_unchanged();
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Status real nesta máquina (somente leitura: não abre nada, não grava nada).
    /// `cargo test cs2bench::tests::live_status -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_status() {
        let s = status_blocking();
        println!(
            "instalado={} logado={} gpu={:?}",
            s.installed, s.steam_logged_in, s.gpu_vendor
        );
        for b in s.blockers {
            println!("bloqueio: {} — {}", b.id, b.message);
        }
    }

    /// Uma rodada DE VERDADE: pede para a Steam aberta abrir o CS2 no mapa de benchmark, lê o
    /// `[VProf]` do `console.log`, fecha o jogo com `WM_CLOSE` e volta o `fps_max` original.
    /// Abre o jogo e grava o `cs2_machine_convars.vcfg`: rode só quando o dono pedir, com a Steam
    /// aberta e a FACEIT/GC fechadas.
    /// `cargo test --lib cs2bench::tests::live_one_round -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_one_round() {
        let _guard = RunGuard::acquire_for_test();
        CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
        let paths = locate::locate().expect("CS2/Steam não encontrados");
        let vcfg = paths
            .cfg_dir
            .as_ref()
            .expect("pasta cfg da conta logada")
            .join("cs2_machine_convars.vcfg")
            .to_string_lossy()
            .into_owned();
        let fps = || kv::get_value(&read_config(&vcfg).unwrap(), "fps_max");
        let original = fps();
        let telemetry = capturable_telemetry(&read_config(&vcfg).unwrap());
        println!("fps_max antes: {original:?}, telemetria antes: {telemetry:?}");
        let runner = Runner::new(None);
        let start = std::time::Instant::now();
        let result = launch::run_round(&runner, &paths.steam_exe, &paths.console_log, Stage::Before, 1);
        if result.is_err() {
            println!("limpeza: {:?}", launch::close_game_for_cleanup(&runner));
        }
        println!("fps_max depois do mapa: {:?}", fps());
        restore_fps_value(&vcfg, original.as_deref(), telemetry.as_deref()).unwrap();
        println!("fps_max restaurado: {:?}", fps());
        println!("tempo: {:?}", start.elapsed());
        println!("resultado: {result:?}");
        result.unwrap();
    }

    /// Aplicar, abrir o jogo e reverter DE VERDADE, na conta logada: grava o `cs2_video.txt` e o
    /// `cs2_machine_convars.vcfg` e volta tudo no fim, mesmo se a rodada falhar. Rode só quando o dono
    /// pedir. `FREEBOOST_LIVE_SCREEN` = `ScreenEdit` em JSON (padrão: não mexe na tela).
    /// `FREEBOOST_LIVE_PROFILE` = id do perfil, sem alterações do usuário (para as fotos dos cartões).
    /// `cargo test --lib cs2bench::tests::live_apply_and_revert -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_apply_and_revert() {
        let _guard = RunGuard::acquire_for_test();
        CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
        let screen: screen::ScreenEdit = std::env::var("FREEBOOST_LIVE_SCREEN")
            .map(|json| serde_json::from_str(&json).unwrap())
            .unwrap_or_default();
        let paths = locate::locate().expect("CS2/Steam não encontrados");
        let video = paths.video().expect("cs2_video.txt da conta logada");
        let vcfg = video.with_file_name("cs2_machine_convars.vcfg");
        let path = video.to_string_lossy().into_owned();
        let read = || {
            (
                std::fs::read_to_string(&video).unwrap(),
                std::fs::read_to_string(&vcfg).unwrap(),
            )
        };
        let changed = |from: &(String, String), to: &(String, String)| -> Vec<String> {
            let lines = |a: &str, b: &str| {
                b.lines()
                    .filter(|l| !a.lines().any(|x| x == *l))
                    .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
            };
            [lines(&from.0, &to.0), lines(&from.1, &to.1)].concat()
        };
        let store = VideoBackupStore::open();
        assert_eq!(store.find(&path).unwrap(), None, "já existe um backup: reverta antes");
        let before = read();
        let edit = |key: &str, value: &str| video::VideoOverride {
            key: key.into(),
            value: Some(value.into()),
        };
        let overrides = [edit("r_player_visibility_mode", "0")];
        let convars = [edit("fps_max_ui$2", "120")];
        let profile = std::env::var("FREEBOOST_LIVE_PROFILE").ok();
        let choice = VideoChoice {
            profile_id: profile.as_deref().unwrap_or("balanced"),
            overrides: if profile.is_some() { &[] } else { &overrides },
            screen: &screen,
            convars: if profile.is_some() { &[] } else { &convars },
        };
        let check = || check_revert_video(&video);
        apply_video_in(
            &store,
            &path,
            VideoSource::Profile(&choice),
            screen::monitor_modes,
            check,
        )
        .unwrap();
        let applied = read();
        println!("aplicado: {:#?}", changed(&before, &applied));
        // Sessão manual (fotos dos cartões): espera o arquivo de aviso, criado depois que o jogo fecha.
        if let Ok(done) = std::env::var("FREEBOOST_LIVE_UNTIL") {
            while !std::path::Path::new(&done).exists() {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            println!("mudado pelo jogo: {:#?}", changed(&applied, &read()));
            revert_video_in(&store, &path, check).unwrap();
            println!("diferente do original: {:#?}", changed(&before, &read()));
            assert_eq!(store.find(&path).unwrap(), None);
            return;
        }
        let runner = Runner::new(None);
        let round = launch::run_round(&runner, &paths.steam_exe, &paths.console_log, Stage::Before, 1);
        if round.is_err() {
            println!("limpeza: {:?}", launch::close_game_for_cleanup(&runner));
        }
        println!("mudado pelo jogo: {:#?}", changed(&applied, &read()));
        println!("resultado: {round:?}");
        let reverted = revert_video_in(&store, &path, check);
        let after = read();
        println!("diferente do original: {:#?}", changed(&before, &after));
        reverted.unwrap();
        round.unwrap();
        assert_eq!(after, before);
        assert_eq!(store.find(&path).unwrap(), None);
    }
}
