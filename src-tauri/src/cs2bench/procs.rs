//! Processos e janelas, sem nunca abrir handle em processo nenhum.
//!
//! - Lista de processos: `util::processes` (snapshot do Toolhelp: só nome e PID, sem `OpenProcess`).
//! - Fechar o CS2: `WM_CLOSE` na janela (o mesmo que Alt+F4 / clicar no X). Nunca `TerminateProcess`,
//!   nunca `taskkill /F`, nunca injeção ou input sintético.

use rust_i18n::t;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsIconic};

use crate::error::{AppError, AppResult};

pub const CS2_EXE: &str = "cs2.exe";
pub const STEAM_EXE: &str = "steam.exe";

/// (PID, nome em minúsculas) de todos os processos.
pub fn snapshot() -> Vec<(u32, String)> {
    crate::util::processes::list()
        .into_iter()
        .map(|p| (p.pid, p.name.to_ascii_lowercase()))
        .collect()
}

pub fn pids_named(snap: &[(u32, String)], exe: &str) -> Vec<u32> {
    snap.iter()
        .filter(|(_, n)| n.eq_ignore_ascii_case(exe))
        .map(|(p, _)| *p)
        .collect()
}

/// Para o CS2, só uma lista legível sem o executável confirma que o jogo está fechado.
pub fn is_running(snap: &[(u32, String)], exe: &str) -> bool {
    (snap.is_empty() && exe.eq_ignore_ascii_case(CS2_EXE)) || snap.iter().any(|(_, n)| n.eq_ignore_ascii_case(exe))
}

/// O CS2 está aberto? `Unknown` = a lista de processos veio vazia (o snapshot falhou).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Game {
    Closed,
    Open,
    Unknown,
}

pub fn game_of(snap: &[(u32, String)]) -> Game {
    if snap.is_empty() {
        Game::Unknown
    } else if is_running(snap, CS2_EXE) {
        Game::Open
    } else {
        Game::Closed
    }
}

#[cfg(not(test))]
pub fn game() -> Game {
    game_of(&snapshot())
}

/// Nos testes o estado do jogo é de mentira (nunca a lista de processos do PC): o que foi posto em
/// `fake_game` sai na ordem e o último se repete; sem nada, o jogo está fechado.
#[cfg(test)]
pub fn game() -> Game {
    FAKE_GAME.with_borrow_mut(|q| match q.len() {
        0 => Game::Closed,
        1 => q[0],
        _ => q.remove(0),
    })
}

#[cfg(test)]
thread_local! {
    static FAKE_GAME: std::cell::RefCell<Vec<Game>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub fn fake_game(states: &[Game]) {
    FAKE_GAME.set(states.to_vec());
}

/// Porta de toda escrita na pasta do CS2: só com o jogo comprovadamente fechado. Nunca fecha o jogo.
pub fn ensure_game_closed() -> AppResult<()> {
    let key = match game() {
        Game::Closed => return Ok(()),
        Game::Open => "cs2bench.game.open",
        Game::Unknown => "cs2bench.game.unknown",
    };
    Err(AppError::Msg(t!(key).into_owned()))
}

/// Clients/anti-cheats de terceiros abertos (só pelo nome do processo). Confirmado no PC do dono:
/// anti-cheat da Gamers Club = `GCAC.exe` (prefixo `gcac`); FACEIT = `FACEIT.exe` (launcher),
/// `faceitclient.exe` e `faceitservice.exe` (anti-cheat).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThirdParty {
    pub faceit: bool,
    pub gamers_club: bool,
}

/// Trechos de nome de processo da FACEIT (launcher `FACEIT.exe`, AC `faceitclient.exe` e
/// `faceitservice.exe` — confirmados).
const FACEIT_FRAGMENTS: &[&str] = &["faceit"];
/// Trechos de nome de processo da Gamers Club (client e anti-cheat).
const GC_FRAGMENTS: &[&str] = &["gamersclub", "gamers club", "gcsecure", "gclauncher"];
/// Prefixos curtos da Gamers Club (só no início do nome, para não casar com outros programas).
/// `gcac` = anti-cheat (`GCAC.exe`, confirmado).
const GC_PREFIXES: &[&str] = &["gcac"];

pub fn third_party(snap: &[(u32, String)]) -> ThirdParty {
    let mut out = ThirdParty::default();
    for (_, name) in snap {
        let n = name.to_ascii_lowercase();
        out.faceit |= FACEIT_FRAGMENTS.iter().any(|f| n.contains(f));
        out.gamers_club |= GC_FRAGMENTS.iter().any(|f| n.contains(f)) || GC_PREFIXES.iter().any(|p| n.starts_with(p));
    }
    out
}

pub(super) fn anti_cheat_clear(snap: &[(u32, String)]) -> AppResult<()> {
    let third = third_party(snap);
    let message = if third.faceit {
        t!("cs2bench.round.faceitOpened")
    } else if third.gamers_club {
        t!("cs2bench.round.gamersClubOpened")
    } else if snap.is_empty()
        || snap.iter().any(|(_, name)| {
            matches!(
                crate::safety::diagnostic_process_block(name),
                Some(crate::safety::ProcessBlock::AntiCheat)
            )
        })
    {
        t!("cs2bench.round.antiCheat")
    } else {
        return Ok(());
    };
    Err(AppError::Msg(message.into_owned()))
}

/// Only a single CS2 process can be claimed after launch. Keep checking the same PID.
pub(super) fn round_pid(snap: &[(u32, String)], previous: Option<u32>) -> AppResult<Option<u32>> {
    anti_cheat_clear(snap)?;
    match pids_named(snap, CS2_EXE).as_slice() {
        [pid] if previous.is_some_and(|previous| previous != *pid) => {
            Err(AppError::Msg(t!("cs2bench.round.gameChanged").into_owned()))
        }
        [pid] => Ok(Some(*pid)),
        _ => Ok(None),
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: only reads the owner PID, leaving zero if the window disappeared.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub(super) struct GameWindow {
    hwnd: HWND,
    pub(super) pid: u32,
}

impl GameWindow {
    pub(super) fn find(pid: u32) -> Option<Self> {
        // SAFETY: reads the current foreground HWND.
        let foreground = unsafe { GetForegroundWindow() };
        let (hwnd, pid) = main_windows()
            .into_iter()
            .filter(|(_, owner)| *owner == pid)
            .min_by_key(|(hwnd, _)| *hwnd != foreground)?;
        Some(Self { hwnd, pid })
    }

    pub(super) fn is_foreground(&self) -> bool {
        // SAFETY: only reads window state. A minimized or vanished HWND isn't foreground.
        (unsafe { GetForegroundWindow() == self.hwnd && !IsIconic(self.hwnd).as_bool() })
            && window_pid(self.hwnd) == self.pid
    }

    pub(super) fn try_foreground(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{SW_RESTORE, SetForegroundWindow, ShowWindowAsync};

        if window_pid(self.hwnd) == self.pid {
            // SAFETY: the window still belongs to the verified game PID.
            if unsafe { IsIconic(self.hwnd) }.as_bool() {
                let _ = unsafe { ShowWindowAsync(self.hwnd, SW_RESTORE) };
            }
            if window_pid(self.hwnd) == self.pid {
                // Windows can refuse foreground activation. Check the actual foreground HWND.
                let _ = unsafe { SetForegroundWindow(self.hwnd) };
            }
        }
        self.is_foreground()
    }
}

/// (janela, PID) de todas as janelas principais (visíveis, sem dono). Não abre processo nenhum.
pub fn main_windows() -> Vec<(windows::Win32::Foundation::HWND, u32)> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GetWindow, IsWindowVisible};
    use windows::core::BOOL;

    type Found = Vec<(HWND, u32)>;

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` aponta para o `Found` vivo durante o EnumWindows abaixo.
        let found = unsafe { &mut *(lparam.0 as *mut Found) };
        let pid = window_pid(hwnd);
        let top_level = unsafe { GetWindow(hwnd, GW_OWNER) }.map_or(true, |o| o.is_invalid());
        if unsafe { IsWindowVisible(hwnd) }.as_bool() && top_level {
            found.push((hwnd, pid));
        }
        BOOL(1)
    }

    let mut found = Found::new();
    // SAFETY: callback síncrono; `found` vive até o fim da chamada.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut found as *mut Found as isize)) };
    found
}

/// `WM_CLOSE` na janela, só se ela ainda for do processo `pid` (o identificador pode ser reutilizado).
pub fn post_close(hwnd: windows::Win32::Foundation::HWND, pid: u32) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    pid != 0 && window_pid(hwnd) == pid && unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Manda `WM_CLOSE` para as janelas principais dos processos `pids`.
/// Devolve quantas janelas receberam a mensagem.
pub fn close_windows_of(pids: &[u32]) -> usize {
    if pids.is_empty() {
        return 0;
    }
    main_windows()
        .into_iter()
        .filter(|(h, pid)| pids.contains(pid) && post_close(*h, *pid))
        .count()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn snap(names: &[&str]) -> Vec<(u32, String)> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| (i as u32 + 1, n.to_ascii_lowercase()))
            .collect()
    }

    #[test]
    fn detects_third_party_clients_by_name() {
        assert_eq!(
            third_party(&snap(&["explorer.exe", "steam.exe", "cs2.exe"])),
            ThirdParty::default()
        );
        assert!(third_party(&snap(&["FACEIT.exe"])).faceit);
        assert!(third_party(&snap(&["faceitservice.exe"])).faceit);
        let gc = third_party(&snap(&["GamersClub.exe"]));
        assert!(gc.gamers_club && !gc.faceit);
        assert!(third_party(&snap(&["gcac.exe"])).gamers_club);
        assert!(third_party(&snap(&["GCSecure.exe"])).gamers_club);
        // "gcac" só no início do nome.
        assert!(!third_party(&snap(&["logcacher.exe"])).gamers_club);
    }

    #[test]
    fn finds_processes_by_exact_name() {
        let s = snap(&["Steam.exe", "steamwebhelper.exe", "cs2.exe", "cs2.exe"]);
        assert!(is_running(&s, STEAM_EXE));
        assert_eq!(pids_named(&s, CS2_EXE), vec![3, 4]);
        assert!(!is_running(&snap(&["cs2_launcher.exe"]), CS2_EXE));
    }

    #[test]
    fn an_unreadable_snapshot_cannot_confirm_cs2_is_closed() {
        assert!(is_running(&[], CS2_EXE));
        assert!(!is_running(&[], STEAM_EXE));
        assert!(!is_running(&snap(&["explorer.exe"]), CS2_EXE));
    }

    #[test]
    fn game_state_from_the_process_list() {
        assert_eq!(game_of(&[]), Game::Unknown);
        assert_eq!(game_of(&snap(&["explorer.exe"])), Game::Closed);
        assert_eq!(game_of(&snap(&["CS2.exe"])), Game::Open);
    }

    #[test]
    fn closing_nothing_is_a_no_op() {
        assert_eq!(close_windows_of(&[]), 0);
        // PID que não existe: nenhuma janela.
        assert_eq!(close_windows_of(&[u32::MAX - 7]), 0);
        // Janela que não existe (ou que mudou de dono) não recebe nada.
        assert!(!post_close(Default::default(), std::process::id()));
    }
}
