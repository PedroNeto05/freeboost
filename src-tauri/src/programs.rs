//! Programas instalados (lista de "Adicionar ou remover programas"), com o último uso de cada um.
//! Listar é somente leitura. Desinstalar só abre o desinstalador oficial do próprio programa:
//! quem remove é ele. `leftovers` procura o que sobrou depois que a entrada some.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rust_i18n::t;
use serde::Serialize;
use windows::core::Owned;
use winreg::RegKey;
use winreg::enums::*;

use crate::error::{AppError, AppResult};
use crate::leftovers::{self, AutomaticCleanup, AutomaticOptions, CompleteBlock, Facts, Identity, LeftoverState};
use crate::safety;
use crate::usage::UsageIndex;
use crate::util::processes::{self, Descendants};
use crate::util::registry::{UNINSTALL, UNINSTALL_WOW};
use crate::util::{ActionResult, blocking, expand_env};

mod dialog_policy;
pub(crate) mod silent;
mod window_assistant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProgramKind {
    /// Programa comum: o último uso diz se ainda serve.
    App,
    /// Biblioteca usada por outros programas (Visual C++, .NET, DirectX...): nunca "aberta".
    Runtime,
    /// Driver ou software de hardware: roda em segundo plano, sem "abrir".
    Driver,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledProgram {
    /// `<origem>|<subchave>` (re-lido do registro antes de desinstalar).
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: Option<String>,
    pub size_bytes: Option<u64>,
    /// Data de instalação (segundos Unix), se o instalador registrou.
    pub installed_at: Option<i64>,
    /// Última abertura registrada pelo Windows (segundos Unix).
    pub last_used: Option<i64>,
    pub kind: ProgramKind,
    /// Anti-cheat, Steam, jogos e launchers: o FreeBoost não desinstala.
    pub protected: bool,
    /// `false` quando o próprio programa pede para não ser removido (`NoRemove`).
    pub can_uninstall: bool,
    /// Por que a desinstalação completa não vale para ele (`None` = disponível).
    pub complete_blocked: Option<CompleteBlock>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramsReport {
    pub programs: Vec<InstalledProgram>,
    /// O Prefetch foi lido (só como admin): detecta programas abertos por qualquer caminho.
    pub prefetch_read: bool,
    /// O Windows está registrando os programas abertos.
    pub tracking_enabled: bool,
}

#[tauri::command]
pub async fn programs_list() -> AppResult<ProgramsReport> {
    blocking(|| Ok(list())).await
}

/// Evento emitido quando o desinstalador fecha ou a espera atinge o limite. Na Automática, inclui
/// o resultado da limpeza. Na Normal e Completa, pode sair de novo se a entrada demorar a sumir.
pub const UNINSTALL_FINISHED_EVENT: &str = "programs://uninstall-finished";
const UNINSTALL_MANUAL_EVENT: &str = "programs://uninstall-manual";

#[derive(Clone, Serialize)]
struct UninstallManual<'a> {
    id: &'a str,
    required: bool,
}

#[tauri::command]
pub fn programs_stop_assistant(state: tauri::State<'_, LeftoverState>, id: String) {
    state.stop_assistant(&id);
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallFinished {
    pub id: String,
    pub name: String,
    /// A entrada sumiu de "Programas e Recursos" (o programa foi removido).
    pub removed: bool,
    pub close_status: UninstallClose,
    /// Desinstalação completa que terminou: a busca dos restos já pode ser pedida.
    pub complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic: Option<AutomaticFinished>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomaticFinished {
    pub restart_required: bool,
    pub cleanup: Option<AutomaticCleanup>,
}

impl UninstallFinished {
    fn with_automatic(
        mut self,
        restart_required: bool,
        identity: Option<Identity>,
        run: impl FnOnce(Identity) -> AutomaticCleanup,
    ) -> Self {
        let cleanup = automatic_cleanup(self.close_status, self.removed, identity, run);
        self.automatic = Some(AutomaticFinished {
            restart_required,
            cleanup,
        });
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UninstallClose {
    Closed,
    StillOpen,
    Untracked,
}

/// Abre o desinstalador e devolve na hora. Uma thread de fundo espera o processo terminar,
/// reconfere se o programa sumiu e emite `UNINSTALL_FINISHED_EVENT`.
#[tauri::command]
pub async fn programs_uninstall(
    app: tauri::AppHandle,
    state: tauri::State<'_, LeftoverState>,
    id: String,
    complete: bool,
    automatic: Option<AutomaticOptions>,
) -> AppResult<ActionResult> {
    let state = state.inner().clone();
    let turn = state.begin_uninstall(&id, automatic.is_some())?;
    let (mut launched, turn) =
        blocking(move || Ok::<_, AppError>((uninstall(&id, complete, automatic)?, turn))).await?;
    let message = if launched.silent {
        t!("apps.programs.uninstallerStarted", name = launched.name)
    } else {
        t!("apps.programs.uninstallerOpened", name = launched.name)
    }
    .into_owned();
    let started = Instant::now();
    std::thread::spawn(move || {
        use tauri::Emitter;
        let attempt = turn.attempt;
        let stopped = turn.assistant_stopped.clone();
        let mut turn = Some(turn);
        let mut identity = launched.identity.take();
        let process = launched.process.take();
        let opened_pid = process
            .as_ref()
            .map(ProcessHandle::id)
            .filter(|pid| *pid != 0 && !launched.before.iter().any(|p| p.pid == *pid));
        let mut family = process.as_ref().and_then(|p| {
            let pid = p.id();
            (pid != 0 && !launched.before.is_empty())
                .then(|| Descendants::new(pid, std::mem::take(&mut launched.before), &launched.exe_name))
        });
        let tracked = family.is_some();
        let observe = tracked && launched.automatic.is_some();
        let mut assistant = opened_pid
            .filter(|_| launched.assist && tracked && !stopped.load(Ordering::Acquire))
            .map(|pid| window_assistant::Assistant::new(pid, &launched.exe_name, &launched.exe));
        let mut manual = false;
        let restart = || {
            launched.msi
                && process
                    .as_ref()
                    .and_then(ProcessHandle::exit_code)
                    .is_some_and(msi_restart)
        };
        let process_state = || {
            let running = process.as_ref().is_some_and(ProcessHandle::running);
            let mut snapshot = Vec::new();
            let status = if let Some(family) = family.as_mut().filter(|_| observe || !running) {
                snapshot = processes::list();
                if running {
                    family.observe(&snapshot);
                    WatchProcess::Root
                } else {
                    WatchProcess::after_root_exit(family, &snapshot)
                }
            } else if running {
                WatchProcess::Root
            } else {
                WatchProcess::Exited
            };
            let required = status != WatchProcess::Exited
                && launched.automatic.is_some_and(|options| {
                    assistant
                        .as_mut()
                        .zip(family.as_ref())
                        .is_some_and(|(assistant, family)| {
                            assistant.tick(&snapshot, family, options.remove_data, &stopped, Instant::now())
                        })
                });
            if required != manual {
                manual = required;
                let _ = app.emit(
                    UNINSTALL_MANUAL_EVENT,
                    UninstallManual {
                        id: &launched.id,
                        required,
                    },
                );
            }
            status
        };
        let wait_completed =
            |timeout: Duration, root_running| {
                if entry_gone(&launched.id) || restart() {
                    return true;
                }
                if timeout.is_zero() {
                    return false;
                }
                let stop = process.as_ref().filter(|_| root_running);
                let timeout = if observe && root_running {
                    timeout.min(DESCENDANT_CHECK)
                } else {
                    timeout
                };
                let waiting_since = Instant::now();
                if launched.src.open_notify().is_some_and(|root| {
                    wait_subkey_removed(&root, &launched.sub, timeout, stop.map(ProcessHandle::raw))
                }) && entry_gone(&launched.id)
                {
                    return true;
                }
                let left = timeout.saturating_sub(waiting_since.elapsed());
                if stop.is_none_or(|p| p.wait(left.as_millis() as u32) != windows::Win32::Foundation::WAIT_OBJECT_0) {
                    std::thread::sleep(timeout.saturating_sub(waiting_since.elapsed()));
                }
                false
            };
        watch_uninstall(
            process_state,
            wait_completed,
            || started.elapsed(),
            std::thread::sleep,
            |completed, process| {
                let close_status = process.close_status(tracked);
                let gone = entry_gone(&launched.id);
                let mut event = UninstallFinished {
                    id: launched.id.clone(),
                    name: launched.name.clone(),
                    removed: gone,
                    close_status,
                    complete: false,
                    automatic: None,
                };
                let publish = if let Some(options) = launched.automatic {
                    event = event.with_automatic(restart(), identity.take(), |who| state.run_automatic(who, options));
                    true
                } else {
                    event.removed &= completed;
                    let who = (event.removed && close_status == UninstallClose::Closed)
                        .then(|| identity.take())
                        .flatten();
                    event.complete = who.is_some();
                    state.finish_uninstall(&launched.id, attempt, who)
                };
                drop(turn.take());
                if publish {
                    let _ = app.emit(UNINSTALL_FINISHED_EVENT, event);
                }
            },
            launched.automatic.is_none() && tracked,
        );
    });
    Ok(ActionResult::ok(message))
}

fn automatic_cleanup(
    close_status: UninstallClose,
    gone: bool,
    identity: Option<Identity>,
    run: impl FnOnce(Identity) -> AutomaticCleanup,
) -> Option<AutomaticCleanup> {
    match (close_status, gone, identity) {
        (UninstallClose::Closed, true, Some(who)) => Some(run(who)),
        (UninstallClose::Closed, true, None) => Some(AutomaticCleanup::Blocked),
        (UninstallClose::Closed, false, _) => None,
        _ => Some(AutomaticCleanup::Unverified),
    }
}

// ---------------------------------------------------------------------------
// Origens no registro
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Src {
    Machine,
    Machine32,
    User,
}

const SOURCES: [Src; 3] = [Src::Machine, Src::Machine32, Src::User];

impl Src {
    fn key(self) -> &'static str {
        match self {
            Src::Machine => "hklm",
            Src::Machine32 => "hklm32",
            Src::User => "hkcu",
        }
    }
    fn from_key(k: &str) -> Option<Self> {
        SOURCES.into_iter().find(|s| s.key() == k)
    }
    fn location(self) -> (winreg::HKEY, &'static str) {
        match self {
            Src::Machine => (HKEY_LOCAL_MACHINE, UNINSTALL),
            Src::Machine32 => (HKEY_LOCAL_MACHINE, UNINSTALL_WOW),
            Src::User => (HKEY_CURRENT_USER, UNINSTALL),
        }
    }
    fn open(self) -> Option<RegKey> {
        let (hive, path) = self.location();
        RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ).ok()
    }
    /// A chave Uninstall da origem, aberta para leitura e aviso de mudanças.
    fn open_notify(self) -> Option<RegKey> {
        let (hive, path) = self.location();
        RegKey::predef(hive)
            .open_subkey_with_flags(path, KEY_READ | KEY_NOTIFY)
            .ok()
    }
    fn reg_path(self, sub: &str) -> String {
        match self {
            Src::Machine => format!(r"HKLM\{UNINSTALL}\{sub}"),
            Src::Machine32 => format!(r"HKLM\{UNINSTALL_WOW}\{sub}"),
            Src::User => format!(r"HKCU\{UNINSTALL}\{sub}"),
        }
    }
}

/// Uma entrada de desinstalação já filtrada (sem componentes do sistema nem atualizações).
#[derive(Debug, Clone, Default)]
struct Entry {
    name: String,
    publisher: String,
    version: Option<String>,
    uninstall: String,
    quiet_uninstall: Option<String>,
    windows_installer: bool,
    install_location: Option<String>,
    display_icon: Option<String>,
    size_kb: Option<u32>,
    install_date: Option<String>,
    /// `NoRemove = 1`: o instalador marcou como não removível pelo Painel de Controle.
    no_remove: bool,
}

fn read_entry(key: &RegKey) -> Option<Entry> {
    let s = |n: &str| {
        key.get_value::<String, _>(n)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let d = |n: &str| key.get_value::<u32, _>(n).ok();
    let name = s("DisplayName")?;
    let uninstall = s("UninstallString")?;
    if d("SystemComponent") == Some(1) || s("ParentKeyName").is_some() {
        return None;
    }
    if s("ReleaseType").is_some_and(|r| r.to_lowercase().contains("update") || r.eq_ignore_ascii_case("hotfix")) {
        return None;
    }
    Some(Entry {
        name,
        publisher: s("Publisher").unwrap_or_default(),
        version: s("DisplayVersion"),
        uninstall,
        quiet_uninstall: s("QuietUninstallString"),
        windows_installer: d("WindowsInstaller") == Some(1),
        install_location: s("InstallLocation").map(|p| expand_env(p.trim_matches('"'))),
        display_icon: s("DisplayIcon"),
        size_kb: d("EstimatedSize").filter(|&k| k > 0),
        install_date: s("InstallDate"),
        no_remove: d("NoRemove") == Some(1),
    })
}

// ---------------------------------------------------------------------------
// Classificação e proteção
// ---------------------------------------------------------------------------

const RUNTIME_HINTS: &[&str] = &[
    "visual c++",
    "microsoft .net",
    ".net framework",
    ".net runtime",
    "desktop runtime",
    "asp.net",
    "windows sdk",
    "software development kit",
    "directx",
    "webview2",
    "vulkan run",
    "physx",
    "gameinput",
    "java(tm)",
    "java runtime",
    "redistributable",
    "runtime",
    "update health tools",
    "windows app runtime",
    // Componentes que outros programas usam em segundo plano (nunca "abertos").
    "build tools",
    "ferramentas de build",
    "maintenance service",
    "editorfonts",
    "compatibility fix",
    "visual studio installer",
    " sdk",
];

const DRIVER_HINTS: &[&str] = &[
    "driver",
    "chipset",
    "amd software",
    "radeon",
    "nvidia",
    "realtek",
    "intel(r)",
    "firmware",
];

/// Nomes de anti-cheats, plataformas e jogos que o FreeBoost nunca desinstala.
const PROTECTED_NAMES: &[&str] = &[
    "faceit",
    "gamers club",
    "gamersclub",
    "vanguard",
    "riot client",
    "valorant",
    "league of legends",
    "easy anti-cheat",
    "easyanticheat",
    "battleye",
    "steam",
    "counter-strike",
    "epic games",
];

fn classify(name: &str) -> ProgramKind {
    let n = name.to_lowercase();
    if RUNTIME_HINTS.iter().any(|h| n.contains(h)) {
        ProgramKind::Runtime
    } else if DRIVER_HINTS.iter().any(|h| n.contains(h)) {
        ProgramKind::Driver
    } else {
        ProgramKind::App
    }
}

fn is_protected(e: &Entry) -> bool {
    let n = e.name.to_lowercase();
    PROTECTED_NAMES.iter().any(|p| n.contains(p))
        || e.uninstall.to_lowercase().starts_with("steam://")
        || safety::is_protected_path(&e.uninstall)
        || e.install_location.as_deref().is_some_and(safety::is_protected_path)
        || e.display_icon.as_deref().is_some_and(safety::is_protected_path)
}

// ---------------------------------------------------------------------------
// Último uso: pastas e executáveis de cada programa
// ---------------------------------------------------------------------------

/// Executáveis que rodam sozinhos ou não indicam uso de verdade (desinstaladores, atualizadores).
const NOT_USAGE: &[&str] = &[
    "unins",
    "uninst",
    "setup",
    "update",
    "updater",
    "crashpad",
    "crashreport",
    "elevate",
    "helper",
];

fn counts_as_usage(exe_name: &str) -> bool {
    let n = exe_name.to_lowercase();
    !NOT_USAGE.iter().any(|h| n.contains(h))
}

/// Caminho de `DisplayIcon` (`"C:\x\app.exe",0` → `C:\x\app.exe`), se for um .exe fora do Windows.
fn icon_exe(icon: &str) -> Option<PathBuf> {
    let raw = icon.trim().trim_matches('"');
    let raw = match raw.rsplit_once(',') {
        Some((p, idx)) if idx.trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => p,
        _ => raw,
    };
    let p = PathBuf::from(expand_env(raw.trim().trim_matches('"')));
    let lower = p.to_string_lossy().to_lowercase();
    (lower.ends_with(".exe") && !lower.contains(r"\windows\")).then_some(p)
}

/// Pasta do programa: `InstallLocation` ou, sem ela, a pasta do executável do ícone ou do desinstalador.
fn program_dir(e: &Entry) -> Option<PathBuf> {
    let parent = |p: PathBuf| p.parent().map(Path::to_path_buf);
    let dir = e
        .install_location
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| e.display_icon.as_deref().and_then(icon_exe).and_then(parent))
        .or_else(|| {
            split_command(&e.uninstall)
                .map(|(exe, _)| PathBuf::from(exe))
                .and_then(parent)
        })?;
    let lower = dir.to_string_lossy().to_lowercase();
    // Pastas genéricas demais ("C:\", "Program Files", "Windows") casariam com tudo.
    let generic = lower.len() <= 3
        || lower.contains(r"\windows")
        || [
            r"\program files",
            r"\program files (x86)",
            r"\appdata\local",
            r"\appdata\roaming",
            r"\programdata",
        ]
        .iter()
        .any(|g| lower.trim_end_matches('\\').ends_with(g));
    (!generic && dir.is_dir()).then_some(dir)
}

/// Executáveis da pasta do programa (até 2 níveis, no máximo 300), só os que contam como uso.
fn exes_in(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, depth: u8, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            if out.len() >= 300 {
                return;
            }
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() && depth > 0 {
                walk(&e.path(), depth - 1, out);
            } else if ft.is_file() && name.to_lowercase().ends_with(".exe") && counts_as_usage(&name) {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 2, &mut out);
    out
}

fn last_used(e: &Entry, usage: &UsageIndex) -> Option<i64> {
    let dir = program_dir(e);
    let mut exes = dir.as_deref().map(exes_in).unwrap_or_default();
    let icon_name = e
        .display_icon
        .as_deref()
        .and_then(icon_exe)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    exes.extend(icon_name.filter(|n| counts_as_usage(n)));
    let dirs: Vec<String> = dir.iter().map(|d| d.to_string_lossy().to_string()).collect();
    usage.last_for(&dirs, &exes)
}

/// `20250131` → segundos Unix (meia-noite UTC).
fn parse_install_date(s: &str) -> Option<i64> {
    if s.len() != 8 || !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (s[..4].parse().ok()?, s[4..6].parse().ok()?, s[6..].parse().ok()?);
    if !(1995..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Dias desde 1970 (algoritmo de Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400)
}

fn list() -> ProgramsReport {
    let usage = UsageIndex::collect();
    let mut programs: Vec<InstalledProgram> = Vec::new();
    for src in SOURCES {
        let Some(root) = src.open() else { continue };
        for sub in root.enum_keys().flatten() {
            let Some(e) = root.open_subkey(&sub).ok().as_ref().and_then(read_entry) else {
                continue;
            };
            // Mesmo programa registrado em 32 e 64 bits ou por usuário e máquina.
            if programs.iter().any(|p| p.name == e.name && p.version == e.version) {
                continue;
            }
            let kind = classify(&e.name);
            let protected = is_protected(&e);
            let complete_blocked = if protected {
                Some(CompleteBlock::Game)
            } else {
                complete_block(&e)
            };
            programs.push(InstalledProgram {
                id: format!("{}|{sub}", src.key()),
                last_used: if kind == ProgramKind::App && !protected {
                    last_used(&e, &usage)
                } else {
                    None
                },
                installed_at: e.install_date.as_deref().and_then(parse_install_date),
                size_bytes: e.size_kb.map(|k| u64::from(k) * 1024),
                version: e.version,
                publisher: e.publisher,
                name: e.name,
                kind,
                protected,
                can_uninstall: !e.no_remove,
                complete_blocked,
            });
        }
    }
    programs.sort_by_key(|p| p.name.to_lowercase());
    ProgramsReport {
        programs,
        prefetch_read: usage.prefetch_read,
        tracking_enabled: usage.tracking_enabled,
    }
}

// ---------------------------------------------------------------------------
// Desinstalar = abrir o desinstalador do programa
// ---------------------------------------------------------------------------

/// Separa a linha de comando em (executável, argumentos). MSI: `/I` vira `/X` (desinstalar).
fn split_command(cmd: &str) -> Option<(String, String)> {
    let cmd = cmd.trim();
    if cmd.contains('\0') {
        return None;
    }
    let (exe, args) = if let Some(rest) = cmd.strip_prefix('"') {
        let (exe, args) = rest.split_once('"')?;
        (exe.to_string(), args.trim().to_string())
    } else {
        // Só ASCII: `to_lowercase` muda o tamanho de letras como İ e o índice não serviria em `cmd`.
        let lower = cmd.to_ascii_lowercase();
        match lower.find(".exe") {
            Some(i) => (cmd[..i + 4].to_string(), cmd[i + 4..].trim().to_string()),
            None => cmd
                .split_once(char::is_whitespace)
                .filter(|(exe, _)| exe.eq_ignore_ascii_case("msiexec"))
                .map_or_else(
                    || (cmd.to_string(), String::new()),
                    |(exe, args)| (exe.to_string(), args.trim().to_string()),
                ),
        }
    };
    let exe = expand_env(&exe);
    let is_msi = Path::new(&exe)
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("msiexec.exe") || n.eq_ignore_ascii_case("msiexec"));
    let args = if is_msi {
        let a = args.trim_start();
        if a.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("/i")) {
            format!("/X{}", &a[2..])
        } else {
            args
        }
    } else {
        args
    };
    (!exe.is_empty()).then_some((exe, args))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchProcess {
    Root,
    Descendant,
    Exited,
    Unknown,
}

impl WatchProcess {
    fn after_root_exit(family: &mut Descendants, snapshot: &[processes::ProcessEntry]) -> Self {
        if snapshot.is_empty() {
            Self::Unknown
        } else if family.alive(snapshot) {
            Self::Descendant
        } else {
            Self::Exited
        }
    }

    fn close_status(self, tracked: bool) -> UninstallClose {
        match self {
            Self::Root | Self::Descendant => UninstallClose::StillOpen,
            Self::Exited if tracked => UninstallClose::Closed,
            Self::Exited | Self::Unknown => UninstallClose::Untracked,
        }
    }
}

/// Inno Setup e NSIS podem fechar o processo raiz enquanto uma cópia em %TEMP% ainda roda.
/// `wait_completed` espera a entrada sumir ou o MSI pedir reinício e acorda se o processo raiz fechar.
fn watch_uninstall(
    mut process_state: impl FnMut() -> WatchProcess,
    mut wait_completed: impl FnMut(Duration, bool) -> bool,
    mut elapsed: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
    mut emit: impl FnMut(bool, WatchProcess),
    late_event: bool,
) {
    let mut root_exited_at = None;
    let mut completed_at = None;
    let mut emitted_kept = false;
    loop {
        if completed_at.is_none() && wait_completed(Duration::ZERO, false) {
            completed_at = Some(elapsed());
        }
        let process = process_state();
        let now = elapsed();
        let root_running = process == WatchProcess::Root;
        if !root_running {
            root_exited_at.get_or_insert(now);
        }
        if process == WatchProcess::Exited {
            if completed_at.is_some() || !late_event {
                emit(completed_at.is_some(), process);
                return;
            }
            if !emitted_kept {
                emit(false, process);
                emitted_kept = true;
            }
        }

        let root_deadline = Duration::from_millis(MAX_UNINSTALL_WAIT_MS.into());
        let deadline = match (completed_at, root_exited_at) {
            (Some(completed), None) => (completed + WAIT_AFTER_COMPLETION).min(root_deadline),
            (Some(completed), Some(_)) => completed + WAIT_AFTER_COMPLETION,
            (None, Some(exited)) => exited + WATCH_AFTER_EXIT,
            (None, None) => root_deadline,
        };
        let left = deadline.saturating_sub(elapsed());
        if left.is_zero() {
            if !emitted_kept || completed_at.is_some() || process != WatchProcess::Exited {
                emit(completed_at.is_some(), process);
            }
            return;
        }

        if completed_at.is_some() {
            sleep(left.min(DESCENDANT_CHECK));
        } else {
            let slice = if root_running || process == WatchProcess::Exited {
                left
            } else {
                left.min(DESCENDANT_CHECK)
            };
            if wait_completed(slice, root_running) {
                completed_at = Some(elapsed());
            }
        }
    }
}

/// Desinstalador aberto, com o que a thread de fundo precisa para acompanhar.
struct Launched {
    id: String,
    name: String,
    src: Src,
    sub: String,
    process: Option<ProcessHandle>,
    exe: String,
    exe_name: String,
    /// Processos que já rodavam antes de abrir: nunca contam como descendentes ou cópias.
    before: Vec<processes::ProcessEntry>,
    /// Só na desinstalação completa: quem é o programa, lido antes de abrir o desinstalador.
    identity: Option<Identity>,
    automatic: Option<AutomaticOptions>,
    silent: bool,
    assist: bool,
    msi: bool,
}

fn invalid_program() -> AppError {
    AppError::Msg(t!("apps.programs.invalid").into_owned())
}

fn uninstall(id: &str, complete: bool, automatic: Option<AutomaticOptions>) -> AppResult<Launched> {
    let (src, sub) = parse_id(id).ok_or_else(invalid_program)?;
    if sub.is_empty() || sub.contains(['\\', '\0']) {
        return Err(invalid_program());
    }
    let entry = src
        .open()
        .and_then(|root| root.open_subkey(sub).ok())
        .as_ref()
        .and_then(read_entry)
        .ok_or_else(|| AppError::Msg(t!("apps.programs.notFound").into_owned()))?;

    safety::ensure_registry_allowed(&src.reg_path(sub))?;
    if is_protected(&entry) {
        return Err(AppError::AntiCheatProtected(entry.name));
    }
    if entry.no_remove {
        return Err(AppError::Msg(
            t!("apps.programs.noRemove", name = entry.name).into_owned(),
        ));
    }
    let (exe, args) = split_command(&entry.uninstall)
        .ok_or_else(|| AppError::Msg(t!("apps.programs.uninstallerNotFound").into_owned()))?;
    safety::ensure_path_allowed(&exe)?;
    if let Some(dir) = &entry.install_location {
        safety::ensure_path_allowed(dir)?;
    }
    let blocked = (complete || automatic.is_some())
        .then(|| complete_block(&entry))
        .flatten();
    if complete && blocked.is_some() {
        return Err(AppError::Msg(
            t!("apps.leftovers.unavailable", name = entry.name).into_owned(),
        ));
    }
    let quiet = automatic.and_then(|_| silent::command(&entry, sub, blocked));
    let identity = (blocked.is_none() && (complete || automatic.is_some()))
        .then(|| with_facts(&entry, |facts| Identity::capture(id, facts)));
    let before = processes::list();
    let (exe, args) = quiet
        .as_ref()
        .map_or((exe.as_str(), args.as_str()), |c| (c.exe.as_str(), c.args.as_str()));
    let process = open_uninstaller(exe, args)?;
    Ok(Launched {
        id: id.to_string(),
        name: entry.name,
        src,
        sub: sub.to_string(),
        process,
        exe: exe.into(),
        exe_name: Path::new(exe)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .into(),
        before,
        identity,
        automatic,
        silent: quiet.is_some(),
        assist: automatic.is_some()
            && quiet.is_none()
            && blocked.is_none_or(|block| block == CompleteBlock::Unsupported),
        msi: quiet.is_some_and(|c| c.msi),
    })
}

fn parse_id(id: &str) -> Option<(Src, &str)> {
    let (src, sub) = id.split_once('|')?;
    Some((Src::from_key(src)?, sub))
}

/// O que `leftovers` precisa saber de uma entrada.
fn with_facts<T>(e: &Entry, f: impl FnOnce(&Facts) -> T) -> T {
    let icon = e.display_icon.as_deref().and_then(icon_exe);
    let dir = if e.install_location.is_none() {
        program_dir(e)
    } else {
        None
    };
    f(&Facts {
        name: &e.name,
        publisher: &e.publisher,
        version: e.version.as_deref(),
        install_location: e.install_location.as_deref(),
        derived_dir: dir.as_deref(),
        icon: icon.as_deref(),
    })
}

fn complete_block(e: &Entry) -> Option<CompleteBlock> {
    match classify(&e.name) {
        ProgramKind::Runtime => Some(CompleteBlock::Runtime),
        ProgramKind::Driver => Some(CompleteBlock::Driver),
        ProgramKind::App => with_facts(e, leftovers::complete_block),
    }
}

/// A entrada sumiu com certeza (sem permissão ou erro de leitura não conta).
pub(crate) fn entry_gone(id: &str) -> bool {
    parse_id(id).is_some_and(|(src, sub)| {
        src.open().is_some_and(|root| {
            root.open_subkey(sub)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        })
    })
}

fn msi_restart(exit_code: u32) -> bool {
    matches!(exit_code, 3010 | 1641)
}

/// Tempo máximo esperando o desinstalador (janela esquecida aberta não prende a thread para sempre).
const MAX_UNINSTALL_WAIT_MS: u32 = 2 * 60 * 60 * 1000;
/// Depois que o processo termina, quanto tempo esperar a entrada sumir. É também o limite para um
/// descendente que fica vivo (ex.: o programa que o desinstalador reabre).
const WATCH_AFTER_EXIT: Duration = Duration::from_secs(15 * 60);
/// Depois que a entrada some ou o MSI pede reinício, tempo máximo para confirmar o fechamento.
const WAIT_AFTER_COMPLETION: Duration = Duration::from_secs(2 * 60);
/// Com descendentes rodando, de quanto em quanto tempo conferir se ainda estão.
const DESCENDANT_CHECK: Duration = Duration::from_secs(1);

/// Espera a subchave `sub` de `parent` sumir, por no máximo `timeout`. Sem polling: o Windows avisa
/// (`RegNotifyChangeKeyValue`) quando subchaves de `parent` são criadas ou apagadas, e só então a
/// entrada é reconferida. `parent` precisa ter sido aberta com `KEY_NOTIFY`. A espera também acaba se `stop`
/// (o handle do processo aberto) for sinalizado.
fn wait_subkey_removed(
    parent: &RegKey,
    sub: &str,
    timeout: Duration,
    stop: Option<windows::Win32::Foundation::HANDLE>,
) -> bool {
    use windows::Win32::Foundation::{ERROR_SUCCESS, WAIT_OBJECT_0};
    use windows::Win32::System::Registry::{HKEY, REG_NOTIFY_CHANGE_NAME, RegNotifyChangeKeyValue};
    use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};

    let missing = || {
        parent
            .open_subkey(sub)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    // SAFETY: evento sem nome nem atributos, só deste `Owned`, que o fecha no Drop.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None).map(|h| Owned::new(h)) }) else {
        return missing();
    };
    let hkey = HKEY(parent.raw_handle());
    let deadline = Instant::now() + timeout;
    loop {
        // Registra o aviso ANTES de conferir: uma mudança entre a conferência e a espera não se perde.
        // SAFETY: chave e evento válidos durante toda a espera (o aviso é desta thread).
        let rc = unsafe { RegNotifyChangeKeyValue(hkey, false, REG_NOTIFY_CHANGE_NAME, Some(*event), true) };
        if rc != ERROR_SUCCESS {
            return missing();
        }
        if missing() {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 1);
        let handles = [*event, stop.unwrap_or_default()];
        let count = if stop.is_some() { 2 } else { 1 };
        // SAFETY: evento válido e `stop` é um handle que quem chamou mantém aberto.
        if unsafe { WaitForMultipleObjects(&handles[..count], false, ms) } != WAIT_OBJECT_0 {
            return missing();
        }
    }
}

/// Handle de processo devolvido pelo ShellExecuteExW (fechado no Drop).
struct ProcessHandle(Owned<windows::Win32::Foundation::HANDLE>);

// SAFETY: um HANDLE de processo pode ser usado e fechado em qualquer thread.
unsafe impl Send for ProcessHandle {}

impl ProcessHandle {
    /// Pid lido do handle que já é nosso: nenhum processo é aberto.
    fn id(&self) -> u32 {
        // SAFETY: handle válido até o Drop.
        unsafe { windows::Win32::System::Threading::GetProcessId(*self.0) }
    }

    /// Vale enquanto o `ProcessHandle` existir.
    fn raw(&self) -> windows::Win32::Foundation::HANDLE {
        *self.0
    }

    fn wait(&self, ms: u32) -> windows::Win32::Foundation::WAIT_EVENT {
        // SAFETY: handle válido até o Drop.
        unsafe { windows::Win32::System::Threading::WaitForSingleObject(*self.0, ms) }
    }

    fn running(&self) -> bool {
        self.wait(0) != windows::Win32::Foundation::WAIT_OBJECT_0
    }

    fn exit_code(&self) -> Option<u32> {
        if self.running() {
            return None;
        }
        let mut code = 0;
        // SAFETY: handle válido até o Drop, e `code` é gravável.
        unsafe { windows::Win32::System::Threading::GetExitCodeProcess(self.raw(), &mut code) }.ok()?;
        Some(code)
    }
}

/// ShellExecuteEx: respeita o manifesto do desinstalador (pede UAC se ele exigir) e devolve o
/// processo para acompanhar. `None` se o shell não devolver processo (ex.: reaproveitou um aberto).
fn open_uninstaller(exe: &str, args: &str) -> AppResult<Option<ProcessHandle>> {
    open_uninstaller_with(exe, args, |info| {
        // SAFETY: `info` e as strings vivem até o fim da chamada; sem janela dona.
        unsafe { windows::Win32::UI::Shell::ShellExecuteExW(info) }
    })
}

fn open_uninstaller_with(
    exe: &str,
    args: &str,
    execute: impl FnOnce(&mut windows::Win32::UI::Shell::SHELLEXECUTEINFOW) -> windows::core::Result<()>,
) -> AppResult<Option<ProcessHandle>> {
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let file = HSTRING::from(exe);
    let params = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        // A thread de trabalho não tem loop de mensagens. O handle é usado para acompanhar a saída.
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params.as_ptr())
        },
        // Só os argumentos controlam o modo silencioso, para que perguntas do desinstalador apareçam.
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    execute(&mut info).map_err(|e| {
        // "Não" na janela do UAC.
        if e.code() == windows::Win32::Foundation::ERROR_CANCELLED.to_hresult() {
            AppError::Msg(t!("apps.programs.uacDenied").into_owned())
        } else {
            AppError::Msg(t!("apps.programs.openFailed", exe = exe).into_owned())
        }
    })?;
    // SAFETY: handle aberto pelo ShellExecuteExW com SEE_MASK_NOCLOSEPROCESS, só deste `Owned`.
    Ok((!info.hProcess.is_invalid()).then(|| ProcessHandle(unsafe { Owned::new(info.hProcess) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, uninstall: &str) -> Entry {
        Entry {
            name: name.into(),
            uninstall: uninstall.into(),
            ..Default::default()
        }
    }

    #[test]
    fn splits_uninstall_commands() {
        assert_eq!(
            split_command(r#""C:\Program Files\VideoLAN\VLC\uninstall.exe" /S"#),
            Some((r"C:\Program Files\VideoLAN\VLC\uninstall.exe".into(), "/S".into()))
        );
        assert_eq!(
            split_command(r"C:\Program Files\CPUID\CPU-Z\unins000.exe"),
            Some((r"C:\Program Files\CPUID\CPU-Z\unins000.exe".into(), String::new()))
        );
        assert_eq!(
            split_command("MsiExec.exe /I{1D8E6291-B0D5-35EC-8441-6616F567A0F7}"),
            Some(("MsiExec.exe".into(), "/X{1D8E6291-B0D5-35EC-8441-6616F567A0F7}".into()))
        );
    }

    #[test]
    fn split_command_with_letters_that_change_size_when_lowercased() {
        // İ (2 bytes) vira "i̇" (3 bytes) em to_lowercase; K (Kelvin) e Ω (Ohm) também mudam.
        let exe = "C:\\\u{130}\u{130}\u{130}\\\u{212A}\u{2126} App\\app.exe";
        assert_eq!(split_command(&format!("{exe} /S")), Some((exe.into(), "/S".into())));
        assert_eq!(
            split_command(r"C:\Program Files\İstanbul\unins000.EXE"),
            Some((r"C:\Program Files\İstanbul\unins000.EXE".into(), String::new()))
        );
    }

    #[test]
    fn waits_for_uninstall_entry_removal_without_polling() {
        let base = format!(
            r"Software\FreeBoostTest\watch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.create_subkey(format!(r"{base}\Entrada")).unwrap();
        hkcu.create_subkey(format!(r"{base}\Outra")).unwrap();
        let parent = hkcu.open_subkey_with_flags(&base, KEY_READ | KEY_NOTIFY).unwrap();
        // Ninguém remove: estoura o tempo.
        assert!(!wait_subkey_removed(
            &parent,
            "Entrada",
            Duration::from_millis(200),
            None
        ));
        // O processo aberto sair (handle sinalizado) encerra a espera antes do tempo.
        // SAFETY: eventos sem nome, fechados pelo `Owned`.
        let stop = |signaled| unsafe {
            Owned::new(windows::Win32::System::Threading::CreateEventW(None, true, signaled, None).unwrap())
        };
        let (exited, running) = (stop(true), stop(false));
        let started = Instant::now();
        assert!(!wait_subkey_removed(
            &parent,
            "Entrada",
            Duration::from_secs(20),
            Some(*exited)
        ));
        assert!(started.elapsed() < Duration::from_secs(10));
        // Mudança em outra subchave acorda a espera, mas não conta; a remoção da entrada conta.
        let b = base.clone();
        let t = std::thread::spawn(move || {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            std::thread::sleep(Duration::from_millis(100));
            hkcu.delete_subkey(format!(r"{b}\Outra")).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            hkcu.delete_subkey(format!(r"{b}\Entrada")).unwrap();
        });
        let started = Instant::now();
        let removed = wait_subkey_removed(&parent, "Entrada", Duration::from_secs(20), Some(*running));
        t.join().unwrap();
        drop(parent);
        let _ = hkcu.delete_subkey_all(&base);
        let _ = hkcu.delete_subkey(r"Software\FreeBoostTest");
        assert!(removed);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Acompanha processos falsos e devolve os eventos com a hora de cada um (segundos).
    fn watched_with(
        gone_at: Option<u64>,
        root_exits_at: u64,
        mut after_exit: impl FnMut(u64) -> WatchProcess,
        late_event: bool,
    ) -> Vec<(u64, bool, UninstallClose)> {
        let now = std::cell::Cell::new(Duration::ZERO);
        let root_exits_at = Duration::from_secs(root_exits_at);
        let gone_at = gone_at.map(Duration::from_secs);
        let mut events = Vec::new();
        watch_uninstall(
            || {
                if now.get() < root_exits_at {
                    WatchProcess::Root
                } else {
                    after_exit(now.get().as_secs())
                }
            },
            |timeout, root_running| {
                let until = now.get() + timeout;
                let until = if root_running { until.min(root_exits_at) } else { until };
                let gone = gone_at.filter(|&at| at <= until);
                now.set(now.get().max(gone.unwrap_or(until)));
                gone.is_some()
            },
            || now.get(),
            |time| now.set(now.get() + time),
            |removed, process| events.push((now.get().as_secs(), removed, process.close_status(true))),
            late_event,
        );
        events
    }

    fn watched(gone_at: Option<u64>, alive_until: u64) -> Vec<(u64, bool, UninstallClose)> {
        watched_with(
            gone_at,
            0,
            |now| {
                if now < alive_until {
                    WatchProcess::Descendant
                } else {
                    WatchProcess::Exited
                }
            },
            true,
        )
    }

    /// Regressão: NSIS/Inno saem na hora e continuam numa cópia; "continua instalado" saía com a janela
    /// aberta.
    #[test]
    fn not_removed_waits_for_the_descendants_of_the_uninstaller() {
        // Cancelado na cópia: só quando ela sai.
        assert_eq!(watched(None, 60), [(60, false, UninstallClose::Closed)]);
        // Sem descendente: na hora, e a entrada ainda pode sumir depois.
        assert_eq!(watched(None, 0), [(0, false, UninstallClose::Closed)]);
        assert_eq!(
            watched(Some(30), 0),
            [(0, false, UninstallClose::Closed), (30, true, UninstallClose::Closed)]
        );
    }

    /// Regressão: a chave do Rainmeter sumiu 13 s antes de a cópia do desinstalador fechar, e o lote abriu o
    /// desinstalador seguinte por cima dela.
    #[test]
    fn removed_waits_for_the_uninstaller_to_close() {
        assert_eq!(watched(Some(39), 52), [(52, true, UninstallClose::Closed)]);
        assert_eq!(watched(Some(0), 13), [(13, true, UninstallClose::Closed)]);
        // Também quando ela some na espera depois do "continua instalado".
        assert_eq!(
            watched_with(
                Some(30),
                0,
                |now| {
                    if (30..50).contains(&now) {
                        WatchProcess::Descendant
                    } else {
                        WatchProcess::Exited
                    }
                },
                true,
            ),
            [(0, false, UninstallClose::Closed), (50, true, UninstallClose::Closed)]
        );
    }

    #[test]
    fn reports_open_uninstallers_at_each_wait_limit_in_all_modes() {
        for late_event in [false, true] {
            let descendant = |_| WatchProcess::Descendant;
            assert_eq!(
                watched_with(None, 30, descendant, late_event),
                [(930, false, UninstallClose::StillOpen)]
            );
            assert_eq!(
                watched_with(Some(40), 30, descendant, late_event),
                [(160, true, UninstallClose::StillOpen)]
            );
            // Perto do fim dos 15 minutos, os 2 minutos depois da remoção continuam valendo.
            assert_eq!(
                watched_with(Some(890), 0, descendant, late_event),
                [(1010, true, UninstallClose::StillOpen)]
            );
            assert_eq!(
                watched_with(None, u64::MAX, descendant, late_event),
                [(7200, false, UninstallClose::StillOpen)]
            );
            assert_eq!(
                watched_with(Some(40), u64::MAX, descendant, late_event),
                [(160, true, UninstallClose::StillOpen)]
            );
            assert_eq!(
                watched_with(Some(7190), u64::MAX, descendant, late_event),
                [(7200, true, UninstallClose::StillOpen)]
            );
            assert_eq!(
                watched_with(None, 30, |_| WatchProcess::Unknown, late_event),
                [(930, false, UninstallClose::Untracked)]
            );
        }
    }

    #[test]
    fn escaped_uninstaller_copy_delays_completion_in_automatic_and_complete() {
        let before = processes::ProcessEntry {
            pid: 1,
            parent_pid: 0,
            name: "explorer.exe".into(),
        };
        let snapshot = [
            before.clone(),
            processes::ProcessEntry {
                pid: 30,
                parent_pid: 20,
                name: "_iu539.tmp".into(),
            },
        ];
        for late_event in [false, true] {
            for (copy_exits_at, at, expected) in [
                (Some(25), 25, UninstallClose::Closed),
                (None, 132, UninstallClose::StillOpen),
            ] {
                let mut family = Descendants::new(10, vec![before.clone()], "uninstall.exe");
                let after_exit = |now| {
                    let snapshot = if copy_exits_at.is_none_or(|exit| now < exit) {
                        &snapshot[..]
                    } else {
                        &snapshot[..1]
                    };
                    WatchProcess::after_root_exit(&mut family, snapshot)
                };
                assert_eq!(
                    watched_with(Some(12), 5, after_exit, late_event),
                    [(at, true, expected)]
                );
            }
        }
    }

    #[test]
    fn msi_restart_only_counts_as_removed_when_the_entry_is_gone() {
        let program = entry("FreeBoost Test Product", "");
        for exit_code in [3010, 1641] {
            for gone in [false, true] {
                let id = "hkcu|FreeBoostTestProduct";
                let identity = with_facts(&program, |facts| Identity::capture(id, facts));
                let event = UninstallFinished {
                    id: id.into(),
                    name: program.name.clone(),
                    removed: gone,
                    close_status: UninstallClose::Closed,
                    complete: false,
                    automatic: None,
                }
                .with_automatic(msi_restart(exit_code), Some(identity), |_| {
                    assert!(gone, "a entrada ainda existe para o MSI {exit_code}");
                    AutomaticCleanup::Finished {
                        result: Default::default(),
                        review_available: false,
                    }
                });
                assert_eq!(event.removed, gone, "MSI {exit_code}");
                assert!(!event.complete);
                let details = event.automatic.unwrap();
                assert!(details.restart_required);
                if gone {
                    assert!(matches!(details.cleanup, Some(AutomaticCleanup::Finished { .. })));
                } else {
                    assert!(details.cleanup.is_none());
                }
            }
        }
    }

    #[test]
    fn automatic_cleanup_skips_an_uninstaller_that_may_still_be_open() {
        let program = entry("FreeBoost Test Product", "");
        for close in [UninstallClose::StillOpen, UninstallClose::Untracked] {
            for gone in [false, true] {
                let identity = with_facts(&program, |facts| Identity::capture("hkcu|FreeBoostTestProduct", facts));
                let result = automatic_cleanup(close, gone, Some(identity), |_| {
                    panic!("a limpeza exige confirmação de fechamento");
                });
                assert!(matches!(result, Some(AutomaticCleanup::Unverified)));
            }
        }
    }

    #[test]
    fn silent_uninstall_keeps_prompts_visible_and_reports_denied_elevation() {
        use windows::Win32::Foundation::ERROR_CANCELLED;
        use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS};
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let result = open_uninstaller_with("uninstall.exe", "/S", |info| {
            assert_eq!(info.nShow, SW_SHOWNORMAL.0);
            assert_eq!(info.fMask, SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC);
            // SAFETY: as strings de `info` estão vivas e terminadas em NUL durante a chamada.
            unsafe {
                assert_eq!(info.lpVerb.to_string().unwrap(), "open");
                assert_eq!(info.lpParameters.to_string().unwrap(), "/S");
            }
            Err(windows::core::Error::from_hresult(ERROR_CANCELLED.to_hresult()))
        });
        assert!(matches!(result, Err(AppError::Msg(message)) if message == t!("apps.programs.uacDenied")));
    }

    #[test]
    fn protects_anticheat_platforms_and_games() {
        assert!(is_protected(&entry(
            "FACEIT AC",
            r"C:\Program Files\FACEIT AC\uninstall.exe"
        )));
        assert!(is_protected(&entry(
            "Riot Vanguard",
            r#""C:\Program Files\Riot Vanguard\installer.exe" --uninstall"#
        )));
        assert!(is_protected(&entry("Counter-Strike 2", "steam://uninstall/730")));
        assert!(is_protected(&entry(
            "Steam",
            r"C:\Program Files (x86)\Steam\uninstall.exe"
        )));
        assert!(is_protected(&entry(
            "VALORANT",
            r#""C:\Riot Games\Riot Client\RiotClientServices.exe" --uninstall-product=valorant"#
        )));
        assert!(!is_protected(&entry(
            "VLC media player",
            r"C:\Program Files\VideoLAN\VLC\uninstall.exe"
        )));
        assert!(!is_protected(&entry(
            "LTspice",
            r"C:\Program Files\ADI\LTspice\unins000.exe"
        )));
    }

    #[test]
    fn classifies_runtimes_and_drivers() {
        assert_eq!(
            classify("Microsoft Visual C++ 2015-2022 Redistributable (x64)"),
            ProgramKind::Runtime
        );
        assert_eq!(
            classify("Microsoft Windows Desktop Runtime - 8.0.11 (x64)"),
            ProgramKind::Runtime
        );
        assert_eq!(classify("AMD Software"), ProgramKind::Driver);
        assert_eq!(classify("Realtek High Definition Audio Driver"), ProgramKind::Driver);
        assert_eq!(
            classify("Ferramentas de Build do Visual Studio 2022"),
            ProgramKind::Runtime
        );
        assert_eq!(classify("Mozilla Maintenance Service"), ProgramKind::Runtime);
        assert_eq!(classify("CPUID CPU-Z 2.10"), ProgramKind::App);
        assert_eq!(classify("Discord"), ProgramKind::App);
    }

    #[test]
    fn icon_paths_and_dates() {
        assert_eq!(
            icon_exe(r#""C:\Tools\app.exe",0"#),
            Some(PathBuf::from(r"C:\Tools\app.exe"))
        );
        assert_eq!(
            icon_exe(r"C:\Tools\app.exe,-101"),
            Some(PathBuf::from(r"C:\Tools\app.exe"))
        );
        assert_eq!(icon_exe(r"C:\Windows\Installer\{X}\icon.exe"), None);
        assert_eq!(icon_exe(r"C:\Tools\app.ico"), None);
        assert_eq!(parse_install_date("20260101"), Some(1_767_225_600));
        assert_eq!(parse_install_date("19700101"), None);
        assert_eq!(parse_install_date("2026-01-01"), None);
        assert!(!counts_as_usage("unins000.exe"));
        assert!(!counts_as_usage("GoogleUpdate.exe"));
        assert!(counts_as_usage("vlc.exe"));
    }

    /// Lê entradas montadas numa chave de teste própria (`HKCU\Software\FreeBoostTest\...`,
    /// criada e apagada pelo teste).
    #[test]
    fn read_entry_filters() {
        let base = format!(
            r"Software\FreeBoostTest\programs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let make = |name: &str, values: &[(&str, &str)], dwords: &[(&str, u32)]| -> RegKey {
            let (k, _) = hkcu.create_subkey(format!(r"{base}\{name}")).unwrap();
            for (n, v) in values {
                k.set_value(n, v).unwrap();
            }
            for (n, v) in dwords {
                k.set_value(n, v).unwrap();
            }
            k
        };
        let uninst = ("UninstallString", r"C:\Apps\X\uninstall.exe");
        let ok = make(
            "ok",
            &[
                ("DisplayName", " Meu App "),
                uninst,
                ("Publisher", "ACME"),
                ("InstallDate", "20250101"),
            ],
            &[("EstimatedSize", 2048)],
        );
        let no_remove = make("noremove", &[("DisplayName", "Fixo"), uninst], &[("NoRemove", 1)]);
        let no_remove_zero = make("noremove0", &[("DisplayName", "Livre"), uninst], &[("NoRemove", 0)]);
        let no_name = make("noname", &[uninst], &[]);
        let no_uninstall = make("nouninstall", &[("DisplayName", "Sem desinstalador")], &[]);
        let blank_uninstall = make(
            "blankuninstall",
            &[("DisplayName", "Vazio"), ("UninstallString", "  ")],
            &[],
        );
        let system = make(
            "system",
            &[("DisplayName", "Componente"), uninst],
            &[("SystemComponent", 1)],
        );
        let child = make(
            "child",
            &[("DisplayName", "Filho"), uninst, ("ParentKeyName", "ok")],
            &[],
        );
        let update = make(
            "update",
            &[("DisplayName", "KB123"), uninst, ("ReleaseType", "Security Update")],
            &[],
        );
        let hotfix = make(
            "hotfix",
            &[("DisplayName", "KB9"), uninst, ("ReleaseType", "Hotfix")],
            &[],
        );

        let e = read_entry(&ok).expect("entrada válida");
        assert_eq!(e.name, "Meu App");
        assert_eq!(e.publisher, "ACME");
        assert_eq!(e.size_kb, Some(2048));
        assert!(!e.no_remove);
        assert!(read_entry(&no_remove).unwrap().no_remove);
        assert!(!read_entry(&no_remove_zero).unwrap().no_remove);
        for (label, k) in [
            ("sem nome", &no_name),
            ("sem desinstalador", &no_uninstall),
            ("desinstalador vazio", &blank_uninstall),
            ("componente do sistema", &system),
            ("filho", &child),
            ("atualização", &update),
            ("hotfix", &hotfix),
        ] {
            assert!(read_entry(k).is_none(), "{label}");
        }

        drop((
            ok,
            no_remove,
            no_remove_zero,
            no_name,
            no_uninstall,
            blank_uninstall,
            system,
            child,
            update,
            hotfix,
        ));
        let _ = hkcu.delete_subkey_all(&base);
        let _ = hkcu.delete_subkey(r"Software\FreeBoostTest");
    }

    /// Somente leitura: `cargo test --lib programs::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let r = list();
        println!(
            "prefetch={} tracking={} total={}",
            r.prefetch_read,
            r.tracking_enabled,
            r.programs.len()
        );
        for p in &r.programs {
            let days = p.last_used.map(|t| (now - t) / 86_400);
            println!("{:<55} {:?} prot={} dias={:?}", p.name, p.kind, p.protected, days);
        }
    }
}
