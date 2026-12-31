//! Limpeza > Memória RAM: lista os apps abertos do usuário, do que mais usa memória para o que menos,
//! e fecha os escolhidos.
//!
//! - Listar não abre handle em processo nenhum: snapshot do kernel (`snapshot.rs`) + caminho pelo kernel.
//! - Toda decisão passa por `safety::ensure_process_close_allowed`, de novo na hora de fechar.
//! - Fechar tem dois passos: `WM_CLOSE` (o app pode perguntar se salva); `TerminateProcess` só no
//!   "Forçar fechamento", confirmado pelo usuário.
//! - O front só manda ids gerados aqui, nunca PID ou nome.
//! - Nada de `EmptyWorkingSet`, memória de outro processo, driver, serviço ou `taskkill`.

mod snapshot;
mod win;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use rust_i18n::t;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::safety::{self, ProcessFacts};
use crate::util::ActionResult;
use crate::util::version::VersionInfo;
use snapshot::Proc;

/// Sem janela e abaixo disto, não vale a linha na lista.
const MIN_BACKGROUND_BYTES: u64 = 10 * 1024 * 1024;
/// Quantas pausas (250 ms) esperar os apps saírem antes de medir de novo.
const CLOSE_WAIT_STEPS: usize = 20;

/// O que a tela precisa do Windows (trocado por um falso nos testes).
trait Os {
    fn snapshot(&self) -> AppResult<Vec<Proc>>;
    fn image_path(&self, pid: u32) -> Option<String>;
    fn version(&self, path: &str) -> VersionInfo;
    /// (janela, PID) das janelas principais visíveis.
    fn windows(&self) -> Vec<(isize, u32)>;
    /// `WM_CLOSE` em cada janela que ainda for do PID informado.
    fn post_close(&self, windows: &[(isize, u32)]);
    fn terminate(&self, target: &Proc) -> bool;
    /// (total, livre) em bytes.
    fn memory(&self) -> AppResult<(u64, u64)>;
    fn own_pid(&self) -> u32;
    fn pause(&self);
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryApp {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub process_count: u32,
    pub has_window: bool,
    /// Já recebeu o pedido de fechamento e continua aberto.
    pub still_open: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReport {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    /// Do maior para o menor.
    pub apps: Vec<MemoryApp>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCloseResult {
    pub free_before_bytes: u64,
    pub free_after_bytes: u64,
    pub closed: u32,
    pub still_open: u32,
    pub report: MemoryReport,
}

#[derive(Default)]
struct Session {
    /// Caminho (minúsculas) -> id. O mesmo app mantém o id entre verificações.
    ids: HashMap<String, String>,
    /// Processos de cada app na última verificação.
    targets: HashMap<String, Vec<Proc>>,
    windowed: HashSet<String>,
    /// Apps que já receberam o pedido de fechamento -> (janela, PID) que o receberam. O pedido é
    /// repetido nelas quando o app as escondeu (foi para a bandeja).
    asked: HashMap<String, Vec<(isize, u32)>>,
    versions: HashMap<String, VersionInfo>,
}

#[derive(Default)]
pub struct MemoryState(Arc<Mutex<Session>>);

/// Um app aprovado, montado a partir de um snapshot novo.
struct Group {
    key: String,
    name: String,
    procs: Vec<Proc>,
}

/// PIDs do próprio FreeBoost, dos pais e dos filhos dele (WebView2 incluído).
fn own_family(all: &[Proc], by_pid: &HashMap<u32, &Proc>, own: u32) -> HashSet<u32> {
    let mut family: HashSet<u32> = ancestors(by_pid, own).iter().map(|p| p.pid).collect();
    family.insert(own);
    let mut stack = vec![own];
    while let Some(parent) = stack.pop() {
        let Some(created) = by_pid.get(&parent).map(|p| p.created) else {
            continue;
        };
        for child in all.iter().filter(|p| p.parent_pid == parent && p.created >= created) {
            if family.insert(child.pid) {
                stack.push(child.pid);
            }
        }
    }
    family
}

/// Pais vivos, do mais próximo ao mais distante. Um "pai" criado depois do filho é PID reutilizado.
fn ancestors<'a>(by_pid: &HashMap<u32, &'a Proc>, pid: u32) -> Vec<&'a Proc> {
    let mut out = Vec::new();
    let mut seen = HashSet::from([pid]);
    let mut current = by_pid.get(&pid).copied();
    while let Some(child) = current {
        current = by_pid
            .get(&child.parent_pid)
            .copied()
            .filter(|p| p.created <= child.created && seen.insert(p.pid));
        out.extend(current);
    }
    out
}

fn display_name(info: &VersionInfo, exe: &str) -> String {
    let clean = |s: &Option<String>| {
        let text: String = s.as_deref()?.chars().filter(|c| !c.is_control()).take(80).collect();
        let text = text.trim().to_string();
        (!text.is_empty() && !text.contains('\u{FFFD}')).then_some(text)
    };
    clean(&info.description)
        .or_else(|| clean(&info.product))
        .unwrap_or_else(|| {
            let stem = exe.get(..exe.len().saturating_sub(4)).unwrap_or(exe);
            let mut chars = stem.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
}

/// Os apps que podem ser fechados agora. Um app com qualquer processo recusado fica de fora inteiro.
fn collect(os: &impl Os, session: &mut Session) -> AppResult<Vec<Group>> {
    let all = os.snapshot()?;
    let own = os.own_pid();
    let by_pid: HashMap<u32, &Proc> = all.iter().map(|p| (p.pid, p)).collect();
    // Sem o próprio processo, a lista não é confiável.
    let Some(own_session) = by_pid.get(&own).map(|p| p.session_id) else {
        return Err(AppError::Msg(t!("cleanup.memory.listFailed").into_owned()));
    };
    let family = own_family(&all, &by_pid, own);

    let mut groups: HashMap<String, Group> = HashMap::new();
    let mut blocked: HashSet<String> = HashSet::new();
    for p in &all {
        let parents: Vec<&str> = ancestors(&by_pid, p.pid).iter().map(|a| a.name.as_str()).collect();
        let mut facts = ProcessFacts {
            name: &p.name,
            session_id: p.session_id,
            own_session,
            own_family: family.contains(&p.pid),
            ancestors: &parents,
            image_path: None,
            company: None,
        };
        // Só pelo que o snapshot já disse: o caminho de um jogo ou anti-cheat nem é perguntado.
        if safety::process_identity_block(&facts).is_some() {
            continue;
        }
        let Some(path) = os.image_path(p.pid) else { continue };
        let key = path.to_lowercase();
        facts.image_path = Some(&path);
        if safety::ensure_process_close_allowed(&facts).is_err() {
            blocked.insert(key);
            continue;
        }
        let info = session.versions.entry(key.clone()).or_insert_with(|| os.version(&path));
        facts.company = info.company.as_deref();
        if safety::ensure_process_close_allowed(&facts).is_err() {
            blocked.insert(key);
            continue;
        }
        let name = display_name(info, &p.name);
        groups
            .entry(key.clone())
            .or_insert_with(|| Group {
                key,
                name,
                procs: Vec::new(),
            })
            .procs
            .push(p.clone());
    }
    Ok(groups.into_values().filter(|g| !blocked.contains(&g.key)).collect())
}

fn scan(os: &impl Os, session: &mut Session) -> AppResult<MemoryReport> {
    let groups = collect(os, session)?;
    let (total, free) = os.memory()?;
    let windowed: HashSet<u32> = os.windows().into_iter().map(|(_, pid)| pid).collect();

    session.targets.clear();
    session.windowed.clear();
    let mut apps = Vec::new();
    for group in groups {
        let next = session.ids.len() + 1;
        let id = session
            .ids
            .entry(group.key)
            .or_insert_with(|| format!("app-{next}"))
            .clone();
        let size: u64 = group.procs.iter().map(|p| p.private_bytes).sum();
        let has_window = group.procs.iter().any(|p| windowed.contains(&p.pid));
        let still_open = session.asked.contains_key(&id);
        if !has_window && !still_open && size < MIN_BACKGROUND_BYTES {
            continue;
        }
        if has_window {
            session.windowed.insert(id.clone());
        }
        apps.push(MemoryApp {
            id: id.clone(),
            name: group.name,
            size_bytes: size,
            process_count: group.procs.len() as u32,
            has_window,
            still_open,
        });
        session.targets.insert(id, group.procs);
    }
    session.asked.retain(|id, _| session.targets.contains_key(id));
    apps.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    Ok(MemoryReport {
        total_bytes: total,
        used_bytes: total.saturating_sub(free),
        free_bytes: free,
        apps,
    })
}

/// Os alvos de `ids` que continuam sendo os mesmos processos (PID, hora de criação e nome) num
/// snapshot novo e que ainda passam pela checagem de segurança.
fn revalidate(os: &impl Os, session: &mut Session, ids: &[String]) -> AppResult<Vec<Proc>> {
    let mut wanted = Vec::new();
    for id in ids {
        let Some(procs) = session.targets.get(id) else {
            return Err(AppError::Msg(t!("cleanup.memory.unknownApp").into_owned()));
        };
        wanted.extend(procs.iter().cloned());
    }
    let fresh: Vec<Proc> = collect(os, session)?.into_iter().flat_map(|g| g.procs).collect();
    Ok(fresh
        .into_iter()
        .filter(|f| {
            wanted
                .iter()
                .any(|w| w.pid == f.pid && w.created == f.created && w.name.eq_ignore_ascii_case(&f.name))
        })
        .collect())
}

/// Espera (com teto) os alvos saírem, mede de novo e conta o que sobrou.
fn after_close(
    os: &impl Os,
    session: &mut Session,
    ids: &[String],
    targets: &[Proc],
    free_before: u64,
) -> AppResult<MemoryCloseResult> {
    for _ in 0..CLOSE_WAIT_STEPS {
        let all = os.snapshot()?;
        if !targets
            .iter()
            .any(|t| all.iter().any(|p| p.pid == t.pid && p.created == t.created))
        {
            break;
        }
        os.pause();
    }
    let report = scan(os, session)?;
    let asked: HashSet<&String> = ids.iter().collect();
    let still_open = report.apps.iter().filter(|a| asked.contains(&a.id)).count();
    Ok(MemoryCloseResult {
        free_before_bytes: free_before,
        free_after_bytes: report.free_bytes,
        closed: (asked.len() - still_open) as u32,
        still_open: still_open as u32,
        report,
    })
}

/// Pede para os apps fecharem. Quem não tem janela nenhuma para receber o pedido é ignorado (e não
/// vira "Continua aberto"); se nenhum dos pedidos tiver janela, é um erro.
fn close(os: &impl Os, session: &mut Session, ids: &[String]) -> AppResult<MemoryCloseResult> {
    let (_, free_before) = os.memory()?;
    let targets = revalidate(os, session, ids)?;
    let visible = os.windows();
    let mut send = Vec::new();
    let mut handled = Vec::new();
    let mut waiting = Vec::new();
    for id in ids {
        let procs: Vec<Proc> = targets
            .iter()
            .filter(|t| session.targets[id].iter().any(|p| p.pid == t.pid))
            .cloned()
            .collect();
        // Já saiu sozinho: conta como fechado.
        if procs.is_empty() {
            handled.push(id.clone());
            continue;
        }
        let of_app = |list: &[(isize, u32)]| -> Vec<(isize, u32)> {
            list.iter()
                .filter(|(_, pid)| procs.iter().any(|p| p.pid == *pid))
                .copied()
                .collect()
        };
        let mut windows = of_app(&visible);
        if windows.is_empty() {
            windows = session.asked.get(id).map(|w| of_app(w)).unwrap_or_default();
        }
        if windows.is_empty() {
            continue;
        }
        send.extend_from_slice(&windows);
        session.asked.insert(id.clone(), windows);
        handled.push(id.clone());
        waiting.extend(procs);
    }
    if handled.is_empty() && !ids.is_empty() {
        return Err(AppError::Msg(t!("cleanup.memory.noWindow").into_owned()));
    }
    os.post_close(&send);
    after_close(os, session, &handled, &waiting, free_before)
}

fn force_close(os: &impl Os, session: &mut Session, ids: &[String], confirmed: bool) -> AppResult<MemoryCloseResult> {
    if !confirmed {
        return Err(AppError::Msg(t!("cleanup.memory.confirmRequired").into_owned()));
    }
    // Com janela, o pedido normal vem primeiro.
    if ids
        .iter()
        .any(|id| session.windowed.contains(id) && !session.asked.contains_key(id))
    {
        return Err(AppError::Msg(t!("cleanup.memory.askFirst").into_owned()));
    }
    let (_, free_before) = os.memory()?;
    let targets = revalidate(os, session, ids)?;
    for target in &targets {
        os.terminate(target);
    }
    after_close(os, session, ids, &targets, free_before)
}
async fn with_session<T: Send + 'static>(
    state: tauri::State<'_, MemoryState>,
    work: impl FnOnce(&mut Session) -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let session = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Um pânico anterior não deixa a sessão pela metade de um jeito perigoso: tudo é revalidado.
        let mut session = session.lock().unwrap_or_else(|e| e.into_inner());
        work(&mut session)
    })
    .await
    .map_err(|e| AppError::Msg(t!("cleanup.memory.failed", error = e).into_owned()))?
}

#[tauri::command]
pub async fn memory_scan(state: tauri::State<'_, MemoryState>) -> AppResult<MemoryReport> {
    with_session(state, |s| scan(&win::Windows, s)).await
}

#[tauri::command]
pub async fn memory_close(state: tauri::State<'_, MemoryState>, ids: Vec<String>) -> AppResult<MemoryCloseResult> {
    with_session(state, move |s| close(&win::Windows, s, &ids)).await
}

#[tauri::command]
pub async fn memory_force_close(
    state: tauri::State<'_, MemoryState>,
    ids: Vec<String>,
    confirmed: bool,
) -> AppResult<MemoryCloseResult> {
    with_session(state, move |s| force_close(&win::Windows, s, &ids, confirmed)).await
}

/// Esvazia a lista de espera (standby) do Windows. Exige administrador.
#[tauri::command]
pub async fn memory_empty_cache() -> AppResult<ActionResult> {
    tauri::async_runtime::spawn_blocking(crate::tweaks::purge_standby)
        .await
        .map_err(|e| AppError::Msg(t!("cleanup.memory.failed", error = e).into_owned()))?
}

#[cfg(test)]
mod tests;
