use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::error::AppResult;

use super::{Backups, Decision, Failure, Preview, Request, Result, backup_path, win32::WindowsDisplay};

const WORKER_ARG: &str = "--display-preview-worker";
const PREVIEW_TIME: Duration = Duration::from_secs(15);

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewInfo {
    id: u32,
    deadline_ms: u64,
}

struct Session {
    id: u32,
    generation: u32,
    input: Mutex<Option<ChildStdin>>,
    result: Mutex<Option<Result<()>>>,
    done: Condvar,
}

impl Session {
    fn decide(&self, decision: Decision) {
        if let Some(mut input) = self.input.lock().unwrap().take() {
            let _ = send(&mut input, &decision);
        }
    }

    fn wait(&self) -> Result<()> {
        let result = self
            .done
            .wait_while(self.result.lock().unwrap(), |value| value.is_none())
            .unwrap();
        result.unwrap()
    }
}

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static EXITING: AtomicBool = AtomicBool::new(false);
static CLOSE_GENERATION: AtomicU32 = AtomicU32::new(0);

fn send(writer: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn read<T: DeserializeOwned>(reader: &mut impl BufRead) -> Result<T> {
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|_| Failure::Worker)?;
    serde_json::from_str(&line).map_err(|_| Failure::Worker)
}

fn launch(request: Request, generation: u32) -> Result<PreviewInfo> {
    let mut slot = SESSION.lock().unwrap();
    if EXITING.load(Ordering::SeqCst)
        || generation != CLOSE_GENERATION.load(Ordering::SeqCst)
        || slot
            .as_ref()
            .is_some_and(|session| session.result.lock().unwrap().is_none())
    {
        return Err(Failure::Busy);
    }
    let exe = std::env::current_exe().map_err(|_| Failure::Worker)?;
    crate::safety::ensure_path_allowed(&exe.to_string_lossy()).map_err(|_| Failure::Worker)?;
    let mut child = crate::util::hidden_command(&exe.to_string_lossy())
        .arg(WORKER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Failure::Worker)?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let start = send(&mut input, &request)
        .map_err(|_| Failure::Worker)
        .and_then(|()| read::<Result<u64>>(&mut output));
    if start.is_err() {
        // No answer at all: the worker may have died with the preview on screen.
        let _ = child.wait();
        super::recover(&WindowsDisplay, &request.id);
    }
    let deadline_ms = match start.and_then(|result| result) {
        Ok(deadline) => deadline,
        Err(error) => {
            drop(input);
            let _ = child.wait();
            return Err(error);
        }
    };
    let id = child.id();
    let session = Arc::new(Session {
        id,
        generation,
        input: Mutex::new(Some(input)),
        result: Mutex::new(None),
        done: Condvar::new(),
    });
    *slot = Some(Arc::clone(&session));
    std::thread::spawn(move || {
        let answer = read::<Result<()>>(&mut output);
        let _ = child.wait();
        if answer.is_err() {
            super::recover(&WindowsDisplay, &request.id);
        }
        let result = answer.and_then(|result| result);
        session.input.lock().unwrap().take();
        *session.result.lock().unwrap() = Some(result);
        session.done.notify_all();
    });
    Ok(PreviewInfo { id, deadline_ms })
}

fn session(id: u32) -> Result<Arc<Session>> {
    SESSION
        .lock()
        .unwrap()
        .clone()
        .filter(|s| s.id == id)
        .ok_or(Failure::Changed)
}

pub fn close_preview(exiting: bool) {
    if exiting {
        EXITING.store(true, Ordering::SeqCst);
    }
    let generation = CLOSE_GENERATION.fetch_add(1, Ordering::SeqCst);
    // Display changes can broadcast window messages while the worker is running.
    // Keep the Tauri event loop free to handle them, including during the handshake.
    std::thread::spawn(move || {
        if let Some(session) = SESSION
            .lock()
            .unwrap()
            .as_ref()
            .filter(|s| s.generation == generation || exiting)
        {
            session.decide(Decision::Undo);
        }
    });
}

#[tauri::command]
pub async fn refresh_preview_start(token: String) -> AppResult<PreviewInfo> {
    let request = serde_json::from_str(&token).map_err(|_| Failure::Changed)?;
    let generation = CLOSE_GENERATION.load(Ordering::SeqCst);
    Ok(
        tauri::async_runtime::spawn_blocking(move || launch(request, generation))
            .await
            .map_err(|_| Failure::Worker)??,
    )
}

#[tauri::command]
pub async fn refresh_preview_decide(id: u32, keep: bool) -> AppResult<()> {
    session(id)?.decide(if keep { Decision::Keep } else { Decision::Undo });
    Ok(())
}

#[tauri::command]
pub async fn refresh_preview_wait(id: u32) -> AppResult<()> {
    let session = session(id)?;
    Ok(tauri::async_runtime::spawn_blocking(move || session.wait())
        .await
        .map_err(|_| Failure::Worker)??)
}

fn decision(input: &mpsc::Receiver<String>, until: Instant) -> Decision {
    match input.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(line) if Instant::now() < until => serde_json::from_str(&line).unwrap_or(Decision::Undo),
        _ => Decision::Undo,
    }
}

pub fn run_worker() -> bool {
    if !std::env::args_os().nth(1).is_some_and(|arg| arg == WORKER_ARG) {
        return false;
    }
    let (sender, input) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(std::result::Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let path = backup_path();
    let api = WindowsDisplay;
    let mut output = std::io::stdout().lock();
    let preview = (|| {
        let line = input.recv().map_err(|_| Failure::Worker)?;
        let request = serde_json::from_str(&line).map_err(|_| Failure::Changed)?;
        Preview::start(&api, request, &Backups::load(&path)?)
    })();
    match preview {
        Ok(preview) => {
            let now = Instant::now();
            let deadline = SystemTime::now() + PREVIEW_TIME;
            let deadline_ms = deadline.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            let choice = if send(&mut output, &Ok::<_, Failure>(deadline_ms)).is_ok() {
                decision(&input, now + PREVIEW_TIME)
            } else {
                Decision::Undo
            };
            let result = preview.finish(&api, choice, &path);
            let _ = send(&mut output, &result);
        }
        Err(error) => {
            let _ = send(&mut output, &Err::<u64, _>(error));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_expires_even_when_parent_pipe_is_open() {
        let (_parent, input) = mpsc::channel();
        assert_eq!(
            decision(&input, Instant::now() + Duration::from_millis(5)),
            Decision::Undo
        );
    }

    #[test]
    fn parent_exit_or_crash_closes_pipe_and_undoes_without_waiting_for_timeout() {
        let (parent, input) = mpsc::channel();
        drop(parent);
        assert_eq!(decision(&input, Instant::now() + PREVIEW_TIME), Decision::Undo);
    }

    #[test]
    fn window_close_and_explicit_undo_use_the_same_rollback() {
        let (parent, input) = mpsc::channel();
        parent.send(serde_json::to_string(&Decision::Undo).unwrap()).unwrap();
        assert_eq!(decision(&input, Instant::now() + PREVIEW_TIME), Decision::Undo);
    }

    #[test]
    fn only_an_on_time_keep_confirms() {
        let (parent, input) = mpsc::channel();
        let keep = serde_json::to_string(&Decision::Keep).unwrap();
        parent.send(keep.clone()).unwrap();
        assert_eq!(decision(&input, Instant::now() + PREVIEW_TIME), Decision::Keep);
        parent.send(keep).unwrap();
        assert_eq!(decision(&input, Instant::now()), Decision::Undo);
    }
}
