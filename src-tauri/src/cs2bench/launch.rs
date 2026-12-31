//! Uma rodada do benchmark: abre o CS2 pela Steam (já aberta) no mapa da Workshop, lê só o trecho
//! novo do `console.log` até o resultado `[VProf]` e fecha o jogo com `WM_CLOSE`.
//!
//! `steam.exe -applaunch 730 -condebug +map_workshop 3240880604 de_dust2`:
//! - `-condebug` grava o console em `game\csgo\console.log` (anexa; nunca usamos `-conclearlog`);
//! - nunca `-insecure`, `-tools`, `-allow_third_party_software` (VAC / Trusted Mode).
//!
//! Elevação: o FreeBoost roda como administrador. Com a Steam JÁ aberta (pelo usuário, sem elevação),
//! o `steam.exe` que lançamos só repassa o pedido para a Steam aberta e sai: quem abre o CS2 é a Steam
//! do usuário, e o jogo não herda o nosso token. Se a Steam estivesse fechada, esse `steam.exe` viraria
//! a própria Steam, elevada, e o CS2 abriria elevado. Por isso a Steam (registro `ActiveProcess\pid` +
//! processo `steam.exe`), a FACEIT, a Gamers Club e o CS2 são reconferidos antes de CADA lançamento.
//! Avaliado e não adotado: `explorer.exe "steam://rungameid/730//<args>"` (desce para o nível do
//! usuário), porque a Steam mostra uma janela de confirmação para argumentos vindos de URL — o teste
//! deixaria de ser automático — e os argumentos precisariam de codificação de URL não documentada.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rust_i18n::t;

use super::locate::{self, CS2_APP_ID, MAP_ID};
use super::parse::{VProfResult, parse_vprof};
use super::procs::{self, CS2_EXE, Game, STEAM_EXE};
use super::state::Stage;
use super::{Phase, Runner};
use crate::error::{AppError, AppResult};
use crate::safety::ensure_cs2_console_read_allowed;

/// Tempo máximo de uma rodada (abrir + carregar + ~125 s de benchmark + folga).
pub const ROUND_TIMEOUT: Duration = Duration::from_secs(6 * 60);
/// Se o CS2 não aparecer nesse tempo, a Steam provavelmente pediu confirmação ou falhou.
pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(150);
/// Duração típica de uma rodada (para a barra de progresso).
pub const EXPECTED_ROUND: Duration = Duration::from_secs(170);
/// Espera pelo jogo fechar depois do `WM_CLOSE`.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(20);
/// Repete o `WM_CLOSE` se o jogo não mostrar no log que aceitou o primeiro.
const CLOSE_REPEAT: Duration = Duration::from_secs(5);
/// De volta ao menu, o log parado por este tempo = o menu terminou de carregar.
const MENU_QUIET: Duration = Duration::from_secs(5);
/// Limite da espera pelo jogo assentar: depois disso manda o `WM_CLOSE` de qualquer jeito.
const SETTLE_LIMIT: Duration = Duration::from_secs(30);
/// Espera pelo usuário fechar o jogo na mão (se o `WM_CLOSE` não funcionar).
const MANUAL_CLOSE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Folga depois do processo sair (o jogo grava os cfgs ao fechar).
const AFTER_EXIT: Duration = Duration::from_secs(3);
/// Limite do texto guardado do log por rodada.
const MAX_BUF: usize = 1 << 20;
const RESULT_GRACE: Duration = Duration::from_secs(3);
const FOCUS_GRACE: Duration = Duration::from_secs(2);
const FOCUS_ATTEMPT_INTERVAL: Duration = Duration::from_secs(2);
const MAX_FOCUS_ATTEMPTS: u8 = 3;

pub fn launch_args() -> Vec<String> {
    vec![
        "-applaunch".into(),
        CS2_APP_ID.to_string(),
        "-condebug".into(),
        "+map_workshop".into(),
        MAP_ID.into(),
        "de_dust2".into(),
    ]
}

/// Por que uma rodada falhou (o texto sai traduzido em `message`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundFail {
    /// O jogo fechou antes do resultado.
    ClosedEarly,
    /// O jogo nunca apareceu.
    DidNotOpen,
    /// Abriu, mas o resultado não veio a tempo.
    TimedOut,
    Interrupted(Interruption),
}

impl RoundFail {
    pub fn message(self) -> String {
        match self {
            Self::ClosedEarly => t!("cs2bench.round.closedEarly"),
            Self::DidNotOpen => t!("cs2bench.round.didNotOpen"),
            Self::TimedOut => t!("cs2bench.round.timedOut"),
            Self::Interrupted(why) => return why.message(),
        }
        .into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Interruption {
    MissingVProf,
    LostFocus,
}

impl Interruption {
    pub(super) fn message(self) -> String {
        match self {
            Self::MissingVProf => t!("cs2bench.round.missingVProf"),
            Self::LostFocus => t!("cs2bench.round.lostFocus"),
        }
        .into_owned()
    }
}

#[derive(Debug)]
pub(super) enum Attempt<T> {
    Done(T),
    Interrupted(Interruption),
}

/// Each attempt owns its game close and any configuration restoration.
pub(super) fn retry_round<T, E>(
    mut attempt: impl FnMut() -> Result<Attempt<T>, E>,
    exhausted: impl FnOnce(Interruption) -> E,
) -> Result<T, E> {
    match attempt()? {
        Attempt::Done(result) => return Ok(result),
        Attempt::Interrupted(_) => {}
    }
    match attempt()? {
        Attempt::Done(result) => Ok(result),
        Attempt::Interrupted(why) => Err(exhausted(why)),
    }
}

#[derive(Debug, Default)]
pub(super) struct MapProgress {
    started: bool,
    active: bool,
    ended: bool,
    pub(super) vprof_start: Option<usize>,
    pub(super) vprof_active: bool,
}

impl MapProgress {
    fn read(log: &str) -> Self {
        const HOST: &str = "Host activate: ";
        const LOADING: &str = "Host activate: Loading (de_dust2)";
        const DISCONNECT: &str = "Disconnected from server:";
        let vprof_start = log.rfind("[VProf] VProfLite started.");
        let mut map = Self {
            vprof_start,
            ..Self::default()
        };
        let Some(load) = log.rfind(LOADING) else {
            return map;
        };
        let after_load = &log[load + LOADING.len()..];
        let in_map = after_load.split(HOST).next().unwrap_or_default();
        // BeginMatch is present even if VProf never starts. Idle before the map load doesn't count.
        let Some(start) = ["[Server] BeginMatch", "[VProf] VProfLite started."]
            .iter()
            .filter_map(|marker| in_map.find(marker))
            .min()
            .map(|start| load + LOADING.len() + start)
        else {
            return map;
        };
        let since_start = &log[start..];
        map.started = true;
        map.ended = since_start.contains(DISCONNECT) || since_start.contains("Host activate: Idle");
        let stop = [
            HOST,
            DISCONNECT,
            "[VProf] FPS:",
            "[VProf] VProfLite stopped.",
            "CHostStateMgr::QueueNewRequest(",
            "Connecting to",
        ]
        .iter()
        .filter_map(|marker| log.rfind(marker))
        .max();
        map.active = stop.is_none_or(|last| last < start);
        map.vprof_active = vprof_start.is_some_and(|at| at >= start && stop.is_none_or(|last| last < at));
        map
    }
}

#[derive(Default)]
struct FocusAttempts {
    count: u8,
    last: Option<Duration>,
}

impl FocusAttempts {
    fn should_attempt(
        &mut self,
        elapsed: Duration,
        pid: Option<u32>,
        window: Option<(u32, bool)>,
        measuring_started: bool,
        cancelled: bool,
    ) -> bool {
        if measuring_started
            || cancelled
            || !matches!((pid, window), (Some(pid), Some((owner, false))) if pid == owner)
            || self.count >= MAX_FOCUS_ATTEMPTS
            || self
                .last
                .is_some_and(|last| elapsed.saturating_sub(last) < FOCUS_ATTEMPT_INTERVAL)
        {
            return false;
        }
        self.last = Some(elapsed);
        self.count += 1;
        true
    }
}

/// Decisão a cada segundo de uma rodada (puro, para testar).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tick {
    Wait,
    Done(VProfResult),
    Failed(RoundFail),
}

#[derive(Debug, Default)]
pub struct RoundWatch {
    saw_game: bool,
    measuring_started: bool,
    ended_at: Option<Duration>,
    unfocused_since: Option<Duration>,
}

impl RoundWatch {
    fn tick(
        &mut self,
        elapsed: Duration,
        game: Game,
        result: Option<VProfResult>,
        map: &MapProgress,
        foreground: Option<bool>,
    ) -> Tick {
        self.saw_game |= game == Game::Open;
        self.measuring_started |= map.started || map.vprof_start.is_some();
        if (map.active || map.vprof_active) && foreground == Some(false) {
            let since = *self.unfocused_since.get_or_insert(elapsed);
            if elapsed - since >= FOCUS_GRACE {
                return Tick::Failed(RoundFail::Interrupted(Interruption::LostFocus));
            }
        } else {
            self.unfocused_since = None;
        }
        if let Some(r) = result {
            return Tick::Done(r);
        }
        if map.ended {
            self.ended_at.get_or_insert(elapsed);
        }
        if let Some(ended_at) = self.ended_at {
            return if elapsed - ended_at >= RESULT_GRACE {
                Tick::Failed(RoundFail::Interrupted(Interruption::MissingVProf))
            } else {
                Tick::Wait
            };
        }
        if self.saw_game && game == Game::Closed {
            return Tick::Failed(RoundFail::ClosedEarly);
        }
        if !self.saw_game && elapsed > LAUNCH_TIMEOUT {
            return Tick::Failed(RoundFail::DidNotOpen);
        }
        if elapsed > ROUND_TIMEOUT {
            return Tick::Failed(RoundFail::TimedOut);
        }
        Tick::Wait
    }
}

/// Lê o que foi acrescentado ao log desde `pos` (se o arquivo encolheu, recomeça do início).
fn read_appended(path: &Path, pos: &mut u64, buf: &mut String) -> usize {
    let Ok(mut f) = std::fs::File::open(path) else { return 0 };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len < *pos {
        *pos = 0;
    }
    if len == *pos || f.seek(SeekFrom::Start(*pos)).is_err() {
        return 0;
    }
    let mut bytes = Vec::new();
    if f.take(len - *pos).read_to_end(&mut bytes).is_ok() {
        *pos += bytes.len() as u64;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        if buf.len() > MAX_BUF {
            let cut = buf.len() - MAX_BUF / 2;
            let cut = (cut..buf.len()).find(|i| buf.is_char_boundary(*i)).unwrap_or(buf.len());
            buf.drain(..cut);
            return cut;
        }
    }
    0
}

/// Trecho do `console.log` escrito desde o começo da rodada.
#[derive(Debug, Default)]
pub struct RoundLog {
    path: PathBuf,
    pos: u64,
    text: String,
    text_offset: usize,
    changed_at: Option<Instant>,
}

impl RoundLog {
    /// Começa no fim atual do arquivo (o que já estava lá não conta).
    fn start(path: &Path) -> Self {
        Self {
            path: path.into(),
            pos: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            ..Default::default()
        }
    }

    fn read(&mut self) {
        let before = self.pos;
        self.text_offset += read_appended(&self.path, &mut self.pos, &mut self.text);
        if self.pos != before {
            self.changed_at = Some(Instant::now());
        }
    }

    /// The offset keeps marker positions stable even when old text is trimmed.
    pub(super) fn observed_text(&self) -> (&str, usize) {
        (&self.text, self.text_offset)
    }

    /// Há quanto tempo o jogo não escreve nada.
    fn quiet(&self) -> Duration {
        self.changed_at.map_or(Duration::MAX, |t| t.elapsed())
    }
}

/// O jogo já aceitou fechar.
fn is_quitting(log: &str) -> bool {
    log.contains("QueueNewRequest( Quitting") || log.contains("HSR_QUIT") || log.contains("Source2Shutdown")
}

/// Mandar o `WM_CLOSE` agora? (puro, para testar). `quiet` = tempo sem o log crescer, `waited` = tempo
/// desde que queremos fechar, `last_post` = tempo desde o último `WM_CLOSE`.
///
/// Em 28/12/2026 o CS2 travou ao fechar: no mesmo segundo do resultado ele descarregou o mapa, começou a
/// carregar o menu e recebeu o `WM_CLOSE`; chegou ao `Source2Shutdown`, mas o processo nunca saiu. A
/// causa provável é fechar no meio da troca: então espera ela acabar e, no menu, o log parar de crescer.
fn should_post_close(log: &str, quiet: Duration, waited: Duration, last_post: Option<Duration>) -> bool {
    if is_quitting(log) {
        return false;
    }
    if let Some(since) = last_post {
        return since >= CLOSE_REPEAT;
    }
    if waited >= SETTLE_LIMIT {
        return true;
    }
    let requested = log.rfind("CHostStateMgr::QueueNewRequest(");
    let active = log.rfind("Host activate: ");
    let changing = requested > active || log.rfind("[VProf] FPS:") > active;
    let in_menu = active.is_some_and(|i| log[i..].starts_with("Host activate: Idle"));
    !changing && (!in_menu || quiet >= MENU_QUIET)
}

/// O que impede de lançar a próxima rodada (puro, para testar), já traduzido. `steam_registered` =
/// a Steam registrou um processo ativo (`ActiveProcess\pid`).
pub fn round_blocker(snap: &[(u32, String)], steam_registered: bool) -> Option<String> {
    let third = procs::third_party(snap);
    let why = if !(steam_registered && procs::is_running(snap, STEAM_EXE)) {
        t!("cs2bench.round.steamClosed")
    } else if third.faceit {
        t!("cs2bench.round.faceitOpened")
    } else if third.gamers_club {
        t!("cs2bench.round.gamersClubOpened")
    } else if procs::is_running(snap, CS2_EXE) {
        t!("cs2bench.round.cs2AlreadyOpen")
    } else {
        return None;
    };
    Some(why.into_owned())
}

/// Argumentos para abrir o jogo normalmente (botão da tela do CS2): nada além do app, para as opções de
/// inicialização do usuário na Steam continuarem valendo.
pub fn play_args() -> [String; 2] {
    ["-applaunch".into(), CS2_APP_ID.to_string()]
}

/// O que impede de abrir o jogo pelo botão (puro, para testar), já traduzido. FACEIT e Gamers Club
/// abertas não impedem: essa restrição é só do benchmark.
pub fn play_blocker(snap: &[(u32, String)], steam_registered: bool) -> Option<String> {
    let why = if !(steam_registered && procs::is_running(snap, STEAM_EXE)) {
        // Com a Steam fechada, o `steam.exe` aberto por nós seria a própria Steam, elevada.
        t!("cs2bench.play.steamClosed")
    } else if procs::is_running(snap, CS2_EXE) {
        t!("cs2bench.play.alreadyOpen")
    } else {
        return None;
    };
    Some(why.into_owned())
}

/// Roda uma rodada e devolve o resultado. Deixa o jogo fechado ao terminar com sucesso.
pub fn run_round(
    runner: &Runner,
    steam_exe: &Path,
    console_log: &Path,
    stage: Stage,
    round: u32,
) -> AppResult<Attempt<VProfResult>> {
    run_round_observed(
        runner,
        steam_exe,
        console_log,
        stage,
        round,
        || (),
        |_, _, _, ()| Ok(()),
    )
}

pub(super) fn run_round_observed<T>(
    runner: &Runner,
    steam_exe: &Path,
    console_log: &Path,
    stage: Stage,
    round: u32,
    mut begin_tick: impl FnMut() -> T,
    mut observe: impl FnMut(&MapProgress, Option<u32>, Tick, T) -> AppResult<()>,
) -> AppResult<Attempt<VProfResult>> {
    // Cancelado entre rodadas: nunca pedir para a Steam abrir o jogo de novo.
    runner.check_cancel()?;
    ensure_cs2_console_read_allowed(&console_log.to_string_lossy())?;
    runner.log.replace(RoundLog::start(console_log));
    runner.game_pid.set(None);
    runner.needs_focus.set(false);

    runner.emit(
        Phase::Launching,
        Some(stage),
        round,
        0.0,
        &t!("cs2bench.progress.launching"),
    );
    // Reconfere logo antes de lançar (a Steam pode ter fechado, a FACEIT/GC pode ter aberto).
    let snap = procs::snapshot();
    if let Some(why) = round_blocker(&snap, locate::steam_pid().is_some()) {
        return Err(AppError::Msg(why));
    }
    procs::anti_cheat_clear(&snap)?;
    runner.check_cancel()?;
    crate::util::hidden_command(&steam_exe.to_string_lossy())
        .args(launch_args())
        .spawn()
        .map_err(|e| AppError::Msg(t!("cs2bench.round.launchFailed", error = e).into_owned()))?;
    // A partir daqui, um CS2 aberto é nosso: o cancelamento/erro pode fechá-lo. Até ele aparecer,
    // a limpeza espera por ele (a Steam pode abrir o jogo segundos depois do cancelamento).
    runner.launched.set(true);
    runner.awaiting_launch.set(true);

    let start = Instant::now();
    let mut watch = RoundWatch::default();
    let mut focus = FocusAttempts::default();
    let result = loop {
        runner.sleep(Duration::from_secs(1))?;
        let stamp = begin_tick();
        runner.log.borrow_mut().read();
        let (result, map) = {
            let log = runner.log.borrow();
            let (text, offset) = log.observed_text();
            let mut map = MapProgress::read(text);
            map.vprof_start = map.vprof_start.map(|at| offset + at);
            (parse_vprof(text), map)
        };
        let snap = procs::snapshot();
        let game = procs::game_of(&snap);
        let pid = procs::round_pid(&snap, runner.game_pid.get())?;
        if pid.is_some() {
            runner.game_pid.set(pid);
        }
        let window = pid.and_then(procs::GameWindow::find);
        let mut foreground = window.as_ref().map(procs::GameWindow::is_foreground);
        let elapsed = start.elapsed();
        let tick = watch.tick(elapsed, game, result, &map, pid.map(|_| foreground.unwrap_or(false)));
        if watch.saw_game {
            runner.awaiting_launch.set(false);
        }
        let cancelled = runner.check_cancel();
        if let Some(window) = window
            && tick == Tick::Wait
            && focus.should_attempt(
                elapsed,
                pid,
                foreground.map(|front| (window.pid, front)),
                watch.measuring_started,
                cancelled.is_err(),
            )
        {
            foreground = Some(window.try_foreground());
        }
        cancelled?;
        runner.needs_focus.set(foreground == Some(false) && !map.ended);
        observe(&map, pid, tick, stamp)?;
        runner.check_cancel()?;
        match tick {
            Tick::Done(r) => break Attempt::Done(r),
            Tick::Failed(RoundFail::Interrupted(why)) => break Attempt::Interrupted(why),
            Tick::Failed(why) => return Err(AppError::Msg(why.message())),
            Tick::Wait => {
                let frac = (elapsed.as_secs_f32() / EXPECTED_ROUND.as_secs_f32()).min(0.95);
                let (phase, msg) = if watch.measuring_started {
                    (Phase::Benchmarking, t!("cs2bench.progress.benchmarking"))
                } else {
                    (Phase::Launching, t!("cs2bench.progress.launching"))
                };
                runner.emit(phase, Some(stage), round, frac, &msg);
            }
        }
    };
    let discarded = matches!(result, Attempt::Interrupted(_));
    close_game(runner, Some(stage), round, discarded)?;
    Ok(result)
}

pub(crate) fn cs2_running() -> bool {
    procs::is_running(&procs::snapshot(), CS2_EXE)
}

fn post_close(snap: &[(u32, String)], close_windows: impl FnOnce(&[u32]) -> usize) -> bool {
    let pids = procs::pids_named(snap, CS2_EXE);
    if pids.is_empty() {
        return false;
    }
    close_windows(&pids);
    true
}

fn owned_close_pids(pids: &[u32], owned_pid: Option<u32>) -> &[u32] {
    match owned_pid {
        Some(owned) => pids.iter().position(|pid| *pid == owned).map_or(&[], |i| &pids[i..=i]),
        None if pids.len() == 1 => pids,
        None => &[],
    }
}

/// Espera o jogo assentar (`should_post_close`), manda o `WM_CLOSE` e espera até `CLOSE_TIMEOUT`.
/// Não cancelável: é curto, e fechar no meio de uma troca de mapa pode travar o jogo. Um cancelamento
/// vale logo depois. `true` = fechou.
fn request_close(runner: &Runner, stage: Option<Stage>, round: u32) -> bool {
    runner.emit(Phase::Closing, stage, round, 1.0, &t!("cs2bench.progress.closing"));
    let start = Instant::now();
    let mut last_post: Option<Instant> = None;
    let mut closing_since: Option<Instant> = None;
    while closing_since.is_none_or(|t| t.elapsed() < CLOSE_TIMEOUT) {
        let (post, quitting) = {
            let mut log = runner.log.borrow_mut();
            log.read();
            let since = last_post.map(|t| t.elapsed());
            (
                should_post_close(&log.text, log.quiet(), start.elapsed(), since),
                is_quitting(&log.text),
            )
        };
        if post
            && post_close(&procs::snapshot(), |pids| {
                procs::close_windows_of(owned_close_pids(pids, runner.game_pid.get()))
            })
        {
            last_post = Some(Instant::now());
        }
        if let Some(progress) = &runner.full_progress {
            progress.emit_waiting(Phase::Closing);
        }
        // O prazo começa mesmo quando a lista de processos não está disponível.
        if post || quitting {
            closing_since.get_or_insert_with(Instant::now);
        }
        runner.sleep_uncancellable(Duration::from_millis(500));
        if procs::game() == Game::Closed {
            runner.sleep_uncancellable(AFTER_EXIT);
            runner.mark_closed();
            return true;
        }
    }
    false
}

/// Fecha o CS2 com `WM_CLOSE` (Alt+F4). Se não fechar, pede ao usuário (essa espera pode ser
/// cancelada). Nunca mata o processo.
fn close_game(runner: &Runner, stage: Option<Stage>, round: u32, discarded: bool) -> AppResult<()> {
    if procs::game() == Game::Closed {
        runner.mark_closed();
        return runner.check_cancel();
    }
    if request_close(runner, stage, round) {
        return runner.check_cancel();
    }
    let message = if discarded {
        t!("cs2bench.progress.closeManuallyDiscarded")
    } else {
        t!("cs2bench.progress.closeManually")
    };
    runner.emit(Phase::CloseManually, stage, round, 1.0, &message);
    let start = Instant::now();
    while start.elapsed() < MANUAL_CLOSE_TIMEOUT {
        runner.sleep(Duration::from_secs(1))?;
        if let Some(progress) = &runner.full_progress {
            progress.emit_waiting(Phase::CloseManually);
        }
        if procs::game() == Game::Closed {
            runner.sleep_uncancellable(AFTER_EXIT);
            runner.mark_closed();
            return runner.check_cancel();
        }
    }
    Err(AppError::Msg(t!("cs2bench.round.stillOpen").into_owned()))
}

/// Na limpeza: quanto esperar por um CS2 que pedimos para a Steam abrir e ainda não apareceu.
const LATE_LAUNCH_WAIT: Duration = Duration::from_secs(60);

/// Resultado da limpeza do jogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupClose {
    /// O jogo está fechado.
    Closed,
    /// Continua aberto (do usuário, ou o `WM_CLOSE` não funcionou).
    StillOpen,
    /// Pedimos para abrir, mas ele não apareceu a tempo: pode abrir depois (e gravar fps_max 0).
    NotSeen,
}

/// Na limpeza (erro/cancelamento): fecha o CS2 só se fomos nós que abrimos, uma tentativa curta e
/// sem esperar o usuário. Se o lançamento foi pedido e o jogo ainda não apareceu, espera por ele
/// (sem cancelar, até `LATE_LAUNCH_WAIT`) para fechá-lo com `WM_CLOSE`.
pub fn close_game_for_cleanup(runner: &Runner) -> CleanupClose {
    close_game_for_cleanup_with(runner, LATE_LAUNCH_WAIT)
}

fn close_game_for_cleanup_with(runner: &Runner, late_wait: Duration) -> CleanupClose {
    let mut game = procs::game();
    if runner.launched.get() && runner.awaiting_launch.get() && game != Game::Open {
        runner.emit(Phase::Closing, None, 0, 1.0, &t!("cs2bench.progress.waitingLaunch"));
        let start = Instant::now();
        while game != Game::Open && start.elapsed() < late_wait {
            runner.sleep_uncancellable(Duration::from_millis(500));
            if let Some(progress) = &runner.full_progress {
                progress.emit_waiting(Phase::Closing);
            }
            game = procs::game();
        }
        if game != Game::Open {
            if game == Game::Closed {
                runner.mark_closed();
            }
            return CleanupClose::NotSeen;
        }
        // Deixa a janela aparecer antes do WM_CLOSE (sem janela não há para quem mandar).
        runner.sleep_uncancellable(Duration::from_secs(5));
        game = procs::game();
    }
    if game == Game::Closed {
        runner.mark_closed();
        return CleanupClose::Closed;
    }
    if runner.launched.get() && request_close(runner, None, 0) {
        CleanupClose::Closed
    } else {
        CleanupClose::StillOpen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: VProfResult = VProfResult {
        avg_fps: 200.0,
        p1_fps: 100.0,
        frames: None,
    };

    #[test]
    fn benchmark_only_closes_the_observed_cs2_pid() {
        assert_eq!(owned_close_pids(&[12, 34], Some(34)), &[34]);
        assert!(owned_close_pids(&[12], Some(34)).is_empty());
        assert!(owned_close_pids(&[12, 34], None).is_empty());
        assert_eq!(owned_close_pids(&[12], None), &[12]);
    }

    fn snap(names: &[&str]) -> Vec<(u32, String)> {
        names.iter().zip(1..).map(|(n, pid)| (pid, n.to_string())).collect()
    }

    #[test]
    fn play_button_opens_the_game_with_no_extra_arguments() {
        assert_eq!(play_args(), ["-applaunch", "730"]);
    }

    #[test]
    fn play_button_needs_steam_open_and_cs2_closed() {
        let closed = Some(t!("cs2bench.play.steamClosed").into_owned());
        assert_eq!(play_blocker(&snap(&[]), true), closed);
        assert_eq!(play_blocker(&snap(&[STEAM_EXE]), false), closed);
        assert_eq!(
            play_blocker(&snap(&[STEAM_EXE, CS2_EXE]), true),
            Some(t!("cs2bench.play.alreadyOpen").into_owned())
        );
        assert_eq!(play_blocker(&snap(&[STEAM_EXE]), true), None);
    }

    #[test]
    fn args_are_safe() {
        let args = launch_args().join(" ");
        assert_eq!(args, "-applaunch 730 -condebug +map_workshop 3240880604 de_dust2");
        for bad in [
            "-insecure",
            "-tools",
            "-allow_third_party_software",
            "-conclearlog",
            "-netconport",
        ] {
            assert!(!args.contains(bad), "{bad}");
        }
        // Só o mapa local: nada que entre num servidor. O outro uso da Steam abre a página do mapa, não o jogo.
        assert!(!args.contains("connect") && !args.contains("steam://"));
        assert_eq!(locate::MAP_URL, format!("steam://url/CommunityFilePage/{MAP_ID}"));
    }

    /// Os avisos de anti-cheat dizem o que fazer e o porquê, como possibilidade, nas duas línguas.
    #[test]
    fn anti_cheat_messages_explain_what_to_do_and_why() {
        for (id, name) in [("faceit", "FACEIT"), ("gamersClub", "Gamers Club")] {
            for key in [
                format!("cs2bench.blocker.{id}Open"),
                format!("cs2bench.round.{id}Opened"),
            ] {
                let en = t!(&key, locale = "en");
                assert!(en.contains(&format!("Close {name} (client and anti-cheat)")), "{en}");
                assert!(
                    en.contains("standard CS2, through Steam") && en.contains("may mistake"),
                    "{en}"
                );
                let pt = t!(&key, locale = "pt-BR");
                assert!(pt.contains(&format!("Feche a {name} (cliente e anti-cheat)")), "{pt}");
                assert!(
                    pt.contains("CS2 padrão, pela Steam") && pt.contains("pode confundir"),
                    "{pt}"
                );
            }
        }
    }

    /// `console.log` da rodada em que o CS2 travou ao fechar (28/12/2026), só as linhas que contam.
    const HUNG_ROUND: &str = "\
12/28 01:32:11 [HostStateManager] CHostStateMgr::QueueNewRequest( Idle (levelload), 1 )
12/28 01:32:11 [HostStateManager] Host activate: Idle (levelload)
12/28 01:32:11 [HostStateManager] CHostStateMgr::QueueNewRequest( Loading (de_dust2), 2 )
12/28 01:32:18 [HostStateManager] Host activate: Loading (de_dust2)
12/28 01:32:19 [VProf] VProfLite started.
12/28 01:34:29 [Client] Disconnected from server: NETWORK_DISCONNECT_DISCONNECT_BY_USER
12/28 01:34:29 [VProf] FPS: Avg=296.7, P1=143.9
12/28 01:34:29 [Server] SV:  Server shutting down: NETWORK_DISCONNECT_DISCONNECT_BY_USER (2)
12/28 01:34:29 [HostStateManager] CHostStateMgr::QueueNewRequest( Idle (levelload), 3 )
12/28 01:34:29 [VProf] VProfLite stopped.
12/28 01:34:29 [HostStateManager] Host activate: Idle (levelload)
12/28 01:34:29 [EngineServiceManager] SwitchToLoop game requested:  id [3] addons []
12/28 01:34:29 [HostStateManager] CHostStateMgr::QueueNewRequest( Quitting, 4 )
12/28 01:34:29 [HostStateManager] HostStateRequest::Start(HSR_QUIT)
12/28 01:34:34 Source2Shutdown
";

    /// O log da rodada até a última linha que contém `last` (inclusive).
    fn log_until(last: &str) -> &'static str {
        let at = HUNG_ROUND.rfind(last).unwrap();
        &HUNG_ROUND[..at + HUNG_ROUND[at..].find('\n').unwrap() + 1]
    }

    const NO_VPROF: &str = "\
12/30 17:00:33 [HostStateManager] Host activate: Loading (de_dust2)
12/30 17:00:35 [Server] BeginMatch
12/30 17:02:45 [Client] Disconnected from server: NETWORK_DISCONNECT_DISCONNECT_BY_USER
12/30 17:02:45 [HostStateManager] CHostStateMgr::QueueNewRequest( Idle (levelload), 3 )
12/30 17:02:45 [HostStateManager] Host activate: Idle (levelload)
";

    fn tick_from_log(watch: &mut RoundWatch, elapsed: u64, log: &str, foreground: bool) -> Tick {
        watch.tick(
            Duration::from_secs(elapsed),
            Game::Open,
            parse_vprof(log),
            &MapProgress::read(log),
            Some(foreground),
        )
    }

    #[test]
    fn exiting_an_active_map_without_vprof_fails_after_three_seconds() {
        let mut watch = RoundWatch::default();
        let beginning = NO_VPROF.split("12/30 17:02:45").next().unwrap();
        let menu_only = NO_VPROF
            .lines()
            .filter(|line| !line.contains("Disconnected from server:"))
            .collect::<Vec<_>>()
            .join("\n");
        let disconnected = NO_VPROF.split("12/30 17:02:45 [HostStateManager]").next().unwrap();
        assert_eq!(tick_from_log(&mut watch, 30, beginning, true), Tick::Wait);
        assert!(watch.measuring_started, "BeginMatch counts without VProf");
        for log in [NO_VPROF, &menu_only, disconnected] {
            let mut watch = RoundWatch::default();
            // Also handles the whole map lifecycle arriving in one log read.
            assert_eq!(tick_from_log(&mut watch, 160, log, true), Tick::Wait);
            assert_eq!(tick_from_log(&mut watch, 162, log, true), Tick::Wait);
            assert_eq!(
                tick_from_log(&mut watch, 163, log, true),
                Tick::Failed(RoundFail::Interrupted(Interruption::MissingVProf))
            );
        }
    }

    #[test]
    fn startup_idle_is_ignored_and_vprof_can_arrive_after_disconnect() {
        let mut watch = RoundWatch::default();
        let startup = log_until("Loading (de_dust2), 2");
        assert_eq!(tick_from_log(&mut watch, 5, startup, false), Tick::Wait);
        assert_eq!(tick_from_log(&mut watch, 20, startup, false), Tick::Wait);
        assert!(!watch.measuring_started);
        assert_eq!(
            tick_from_log(&mut watch, 30, log_until("VProfLite started"), true),
            Tick::Wait
        );
        let exiting = log_until("Disconnected from server:");
        assert_eq!(tick_from_log(&mut watch, 159, exiting, false), Tick::Wait);
        assert_eq!(tick_from_log(&mut watch, 161, exiting, false), Tick::Wait);
        assert_eq!(
            tick_from_log(&mut watch, 162, HUNG_ROUND, false),
            Tick::Done(parse_vprof(HUNG_ROUND).unwrap())
        );
    }

    #[test]
    fn only_samples_between_local_workshop_map_markers() {
        let loading = log_until("Host activate: Loading");
        let measuring = log_until("VProfLite started");
        assert!(!MapProgress::read(loading).vprof_active);
        let map = MapProgress::read(measuring);
        assert!(map.vprof_start.is_some() && map.vprof_active);
        for leaving in [
            "Disconnected from server:",
            "[VProf] FPS:",
            "Host activate: Idle",
            "CHostStateMgr::QueueNewRequest( Idle (levelload), 3 )",
            "Connecting to 10.0.0.1",
        ] {
            let exited = MapProgress::read(&format!("{measuring}{leaving}\n"));
            assert_eq!(exited.vprof_start, map.vprof_start);
            assert!(!exited.vprof_active, "{leaving}");
        }
        assert!(!MapProgress::read(&measuring.replace("de_dust2", "de_mirage")).vprof_active);
        assert!(!MapProgress::read(&measuring.replace("Loading (de_dust2)", "Remote Connect")).vprof_active);
        let next = MapProgress::read(&format!("{measuring}Host activate: Idle\n{measuring}"));
        assert!(next.vprof_active && next.vprof_start > map.vprof_start);
    }

    #[test]
    fn focus_loss_must_last_two_seconds_during_measurement() {
        let measuring = log_until("VProfLite started");
        let mut watch = RoundWatch::default();
        for (secs, focused) in [
            (20, true),
            (21, false),
            (22, false),
            (23, true),
            (25, false),
            (26, false),
        ] {
            assert_eq!(tick_from_log(&mut watch, secs, measuring, focused), Tick::Wait);
        }
        assert_eq!(
            tick_from_log(&mut watch, 27, measuring, false),
            Tick::Failed(RoundFail::Interrupted(Interruption::LostFocus))
        );
    }

    #[test]
    fn foreground_attempts_require_a_safe_owned_window_before_measurement_and_are_spaced() {
        let mut focus = FocusAttempts::default();
        let s = Duration::from_secs;
        let safe = snap(&[STEAM_EXE, CS2_EXE]);
        let pid = procs::round_pid(&safe, Some(2)).unwrap();
        let mut blocked = safe.clone();
        blocked.push((3, "faceitservice.exe".to_owned()));
        for snapshot in [
            blocked,
            vec![(3, CS2_EXE.to_owned())],
            snap(&[CS2_EXE, CS2_EXE]),
            Vec::new(),
        ] {
            assert!(!focus.should_attempt(
                s(0),
                procs::round_pid(&snapshot, Some(2)).ok().flatten(),
                Some((2, false)),
                false,
                false
            ));
        }
        assert!(!focus.should_attempt(s(0), pid, Some((3, false)), false, false));
        assert!(!focus.should_attempt(s(0), pid, None, false, false));
        assert!(!focus.should_attempt(s(0), pid, Some((2, true)), false, false));
        assert!(!focus.should_attempt(s(0), pid, Some((2, false)), true, false));
        assert!(!focus.should_attempt(s(0), pid, Some((2, false)), false, true));
        for (secs, expected) in [(1, true), (2, false), (3, true), (4, false), (5, true), (20, false)] {
            assert_eq!(
                focus.should_attempt(s(secs), pid, Some((2, false)), false, false),
                expected
            );
        }
    }

    #[test]
    fn retry_discards_one_attempt_and_reports_the_second_failure() {
        for first in [Interruption::LostFocus, Interruption::MissingVProf] {
            let mut attempts = [Attempt::Interrupted(first), Attempt::Done(R)].into_iter();
            assert_eq!(retry_round(|| Ok(attempts.next().unwrap()), |why| why), Ok(R));
            assert_eq!(attempts.len(), 0);
        }
        let mut attempts = [Interruption::LostFocus, Interruption::MissingVProf].into_iter();
        assert_eq!(
            retry_round::<(), _>(|| Ok(Attempt::Interrupted(attempts.next().unwrap())), |why| why),
            Err(Interruption::MissingVProf)
        );
    }

    #[test]
    fn cancelling_after_discard_prevents_a_second_launch() {
        let _guard = super::super::RunGuard::acquire_for_test();
        let runner = Runner::new(None);
        let mut launches = 0;
        let result = retry_round::<(), _>(
            || {
                runner.check_cancel()?;
                launches += 1;
                super::super::CANCEL.store(true, super::super::Ordering::SeqCst);
                Ok(Attempt::Interrupted(Interruption::LostFocus))
            },
            |why| AppError::Msg(why.message()),
        );
        assert!(matches!(result, Err(AppError::Cancelled)));
        assert_eq!(launches, 1);
    }

    #[test]
    fn closes_only_after_the_game_settles_in_the_menu() {
        let s = Duration::from_secs;
        // Do resultado até o menu, e no menu enquanto o log cresce: ainda não (foi aqui que travou).
        for last in [
            "[VProf] FPS:",
            "Idle (levelload), 3",
            "VProfLite stopped",
            "Host activate: Idle",
            "SwitchToLoop game",
        ] {
            assert!(!should_post_close(log_until(last), s(0), s(1), None), "{last}");
        }
        // Resultado sem a troca terminar: nem com o log parado.
        assert!(!should_post_close(log_until("[VProf] FPS:"), s(10), s(10), None));
        // Menu carregado (log parado): agora sim.
        let menu = log_until("SwitchToLoop game");
        assert!(!should_post_close(menu, s(4), s(6), None));
        assert!(should_post_close(menu, MENU_QUIET, s(6), None));
        // Nunca espera para sempre.
        for last in ["[VProf] FPS:", "SwitchToLoop game"] {
            assert!(should_post_close(log_until(last), s(0), SETTLE_LIMIT, None), "{last}");
        }

        // Sem sinal de que aceitou, repete; depois de aceitar, nunca mais manda.
        assert!(!should_post_close(menu, s(9), s(12), Some(s(4))));
        assert!(should_post_close(menu, s(9), s(13), Some(CLOSE_REPEAT)));
        for last in ["Quitting, 4", "HSR_QUIT", "Source2Shutdown"] {
            assert!(!should_post_close(log_until(last), s(60), s(60), Some(s(60))), "{last}");
        }
    }

    #[test]
    fn cancelling_closes_at_once_except_while_a_map_loads() {
        let s = Duration::from_secs;
        assert!(!should_post_close(log_until("Loading (de_dust2), 2"), s(9), s(1), None));
        assert!(should_post_close(log_until("VProfLite started"), s(0), s(0), None));
        // Log ilegível: fecha direto, como antes.
        assert!(should_post_close("", RoundLog::default().quiet(), s(0), None));
    }

    #[test]
    fn a_frozen_game_message_says_what_to_do() {
        for (locale, manager, kept) in [
            ("en", "Task Manager", "kept"),
            ("pt-BR", "Gerenciador de Tarefas", "guardado"),
        ] {
            let text = t!("cs2bench.progress.closeManually", locale = locale);
            assert!(
                text.contains(manager) && text.contains("cs2.exe") && text.contains(kept),
                "{text}"
            );
        }
    }

    #[test]
    fn round_states() {
        let s = |secs| Duration::from_secs(secs);
        let map = MapProgress::default();
        // Abrindo: espera.
        let mut w = RoundWatch::default();
        assert_eq!(w.tick(s(10), Game::Closed, None, &map, None), Tick::Wait);
        assert_eq!(w.tick(s(30), Game::Open, None, &map, None), Tick::Wait);
        assert!(w.saw_game);
        // Resultado chegou: pronto, mesmo com o jogo ainda aberto no menu.
        assert_eq!(w.tick(s(170), Game::Open, Some(R), &map, None), Tick::Done(R));
        // O jogo fechou no meio.
        let mut w = RoundWatch::default();
        w.tick(s(20), Game::Open, None, &map, None);
        assert_eq!(
            w.tick(s(60), Game::Closed, None, &map, None),
            Tick::Failed(RoundFail::ClosedEarly)
        );
        // Resultado no mesmo instante em que o jogo some ainda vale.
        let mut w = RoundWatch::default();
        w.tick(s(20), Game::Open, None, &map, None);
        assert_eq!(w.tick(s(150), Game::Closed, Some(R), &map, None), Tick::Done(R));
        // Nunca abriu.
        let mut w = RoundWatch::default();
        assert_eq!(
            w.tick(LAUNCH_TIMEOUT + s(1), Game::Closed, None, &map, None),
            Tick::Failed(RoundFail::DidNotOpen)
        );
        // Abriu mas não terminou a tempo.
        let mut w = RoundWatch::default();
        w.tick(s(30), Game::Open, None, &map, None);
        assert_eq!(
            w.tick(ROUND_TIMEOUT + s(1), Game::Open, None, &map, None),
            Tick::Failed(RoundFail::TimedOut)
        );
        // Cada motivo tem texto próprio nos dois idiomas.
        assert!(RoundFail::DidNotOpen.message().contains("didn't open"));
        assert!(t!("cs2bench.round.didNotOpen", locale = "pt-BR").contains("não abriu"));
    }

    #[test]
    fn an_unknown_snapshot_leaves_round_state_unchanged_and_keeps_deadlines() {
        let second = Duration::from_secs(1);
        let map = MapProgress::default();
        let mut watch = RoundWatch::default();
        assert_eq!(watch.tick(second, Game::Unknown, None, &map, None), Tick::Wait);
        assert!(!watch.saw_game, "a pending launch must stay pending");
        assert_eq!(
            watch.tick(LAUNCH_TIMEOUT + second, Game::Unknown, None, &map, None),
            Tick::Failed(RoundFail::DidNotOpen)
        );

        let mut watch = RoundWatch::default();
        assert_eq!(watch.tick(second, Game::Open, None, &map, None), Tick::Wait);
        assert_eq!(watch.tick(second * 2, Game::Unknown, None, &map, None), Tick::Wait);
        assert!(watch.saw_game);
        assert_eq!(
            watch.tick(ROUND_TIMEOUT + second, Game::Unknown, None, &map, None),
            Tick::Failed(RoundFail::TimedOut)
        );
    }

    #[test]
    fn rechecks_steam_and_third_party_before_each_round() {
        let snap = |names: &[&str]| -> Vec<(u32, String)> {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (i as u32 + 1, n.to_ascii_lowercase()))
                .collect()
        };
        assert_eq!(round_blocker(&snap(&["steam.exe", "explorer.exe"]), true), None);
        // Steam fechada (ou só o registro sobrando): nunca lança (o steam.exe abriria elevado).
        assert!(round_blocker(&snap(&["explorer.exe"]), true).unwrap().contains("Steam"));
        assert!(round_blocker(&snap(&["steam.exe"]), false).unwrap().contains("Steam"));
        assert!(
            round_blocker(&snap(&["steam.exe", "FACEIT.exe"]), true)
                .unwrap()
                .contains("FACEIT")
        );
        assert!(
            round_blocker(&snap(&["steam.exe", "GamersClub.exe"]), true)
                .unwrap()
                .contains("Gamers Club")
        );
        assert!(
            round_blocker(&snap(&["steam.exe", "cs2.exe"]), true)
                .unwrap()
                .contains("CS2")
        );
    }

    #[test]
    fn cleanup_never_closes_a_game_it_did_not_open() {
        let runner = Runner::new(None);
        procs::fake_game(&[Game::Open]);
        assert_eq!(close_game_for_cleanup(&runner), CleanupClose::StillOpen);
        procs::fake_game(&[Game::Closed]);
        assert_eq!(close_game_for_cleanup(&runner), CleanupClose::Closed);
        assert!(!runner.launched.get());
    }

    #[test]
    fn cleanup_waits_for_a_requested_launch() {
        procs::fake_game(&[Game::Closed]);
        // Lançamento pedido e o jogo não apareceu: espera (aqui 1 s) e avisa "não apareceu".
        let runner = Runner::new(None);
        runner.launched.set(true);
        runner.awaiting_launch.set(true);
        let t = Instant::now();
        assert_eq!(
            close_game_for_cleanup_with(&runner, Duration::from_secs(1)),
            CleanupClose::NotSeen
        );
        assert!(t.elapsed() >= Duration::from_secs(1));
        assert!(!runner.launched.get() && !runner.awaiting_launch.get());
        // Sem lançamento pendente: não espera.
        let t = Instant::now();
        assert_eq!(
            close_game_for_cleanup_with(&runner, Duration::from_secs(5)),
            CleanupClose::Closed
        );
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn cleanup_waits_when_a_pending_launch_has_an_unknown_snapshot() {
        procs::fake_game(&[Game::Unknown, Game::Closed]);
        let runner = Runner::new(None);
        runner.launched.set(true);
        runner.awaiting_launch.set(true);
        let start = Instant::now();
        let wait = Duration::from_millis(250);
        assert_eq!(close_game_for_cleanup_with(&runner, wait), CleanupClose::NotSeen);
        assert!(start.elapsed() >= wait);
    }

    #[test]
    fn an_unknown_snapshot_does_not_count_as_a_close_attempt() {
        assert!(!post_close(&[], |_| panic!("there is no known CS2 process to close")));
        assert!(post_close(&snap(&[STEAM_EXE, CS2_EXE]), |pids| {
            assert_eq!(pids, [2]);
            1
        }));
    }

    #[test]
    fn a_cancelled_round_never_launches() {
        let _guard = super::super::RunGuard::acquire_for_test();
        super::super::CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
        let runner = Runner::new(None);
        // Caminhos inexistentes: se passasse do check_cancel, falharia em outro lugar (e nunca abre nada).
        let err = run_round(
            &runner,
            Path::new(r"Z:\nao\existe\steam.exe"),
            Path::new(r"Z:\nao\existe\game\csgo\console.log"),
            Stage::Before,
            1,
        )
        .unwrap_err();
        assert!(matches!(err, AppError::Cancelled), "{err}");
        assert!(!runner.launched.get());
    }

    #[test]
    fn reads_only_the_new_part_of_the_log() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("launch-log");
        let log = dir.join("console.log");
        std::fs::write(&log, "[VProf] FPS: Avg=1.0, P1=1.0\n").unwrap();
        let mut pos = std::fs::metadata(&log).unwrap().len();
        let mut buf = String::new();
        read_appended(&log, &mut pos, &mut buf);
        assert!(buf.is_empty(), "o resultado antigo não conta");
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        std::io::Write::write_all(&mut f, b"[VProf] FPS: Avg=250.5, P1=120.0\n").unwrap();
        drop(f);
        read_appended(&log, &mut pos, &mut buf);
        assert_eq!(parse_vprof(&buf).unwrap().avg_fps, 250.5);
        // Log recriado menor: recomeça do início.
        std::fs::write(&log, "x\n").unwrap();
        read_appended(&log, &mut pos, &mut buf);
        assert_eq!(pos, 2);
    }

    #[test]
    fn observed_marker_positions_survive_log_trimming() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("launch-log-trim");
        let path = dir.join("console.log");
        let mut log = RoundLog::start(&path);
        let marker = "[VProf] VProfLite started.";
        let prefix = "x".repeat(MAX_BUF - 100);
        std::fs::write(&path, format!("{prefix}\n{marker}\n")).unwrap();
        log.read();
        let (text, offset) = log.observed_text();
        let marker_pos = offset + text.rfind(marker).unwrap();

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, &[b'x'; 100]).unwrap();
        drop(file);
        log.read();
        let (text, offset) = log.observed_text();
        assert!(offset > 0);
        assert_eq!(offset + text.rfind(marker).unwrap(), marker_pos);
    }
}
