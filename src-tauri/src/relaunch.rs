//! Passagem de bastão no "Reabrir como administrador".
//!
//! O plugin single-instance decide só pela existência do mutex: se a cópia elevada chegar nele com a
//! instância antiga ainda viva, ela repassa os argumentos e sai, e a antiga sai logo depois (o app
//! some). Por isso a antiga informa o próprio PID e a nova espera esse processo terminar, por tempo
//! limitado, ANTES de montar o app.
//!
//! Anti-cheat safe: só abre handle no nosso próprio processo anterior. O nome é conferido antes pelo
//! snapshot (sem `OpenProcess`); um PID de outro programa nunca é aberto.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::{Owned, PWSTR};

/// Argumento privado: PID da instância que pediu a elevação.
const PREVIOUS_PID_ARG: &str = "--relaunched-from=";

/// Teto da espera. A antiga sai em milissegundos; isto só impede a nova de ficar presa.
const MAX_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
enum Wait {
    /// O processo anterior terminou (antes ou durante a espera).
    Exited,
    /// Continua vivo depois do teto: a nova segue mesmo assim.
    TimedOut,
    /// O PID não existe, não é o nosso executável ou não pôde ser consultado: não há o que esperar.
    NotOurs,
}

/// Argumento que a instância atual passa para a cópia elevada.
pub(crate) fn argument() -> String {
    format!("{PREVIOUS_PID_ARG}{}", std::process::id())
}

/// Chamado no começo de `run()`, antes do plugin single-instance.
pub(crate) fn wait_for_previous_instance() {
    let Some(pid) = previous_pid(std::env::args_os().skip(1), std::process::id()) else {
        return;
    };
    if let Ok(exe) = std::env::current_exe() {
        wait_for(pid, &exe, MAX_WAIT);
    }
}

/// Aceita exatamente um argumento, só com dígitos, diferente de zero e do próprio PID.
fn previous_pid(args: impl IntoIterator<Item = OsString>, own_pid: u32) -> Option<u32> {
    let mut found = args
        .into_iter()
        .filter_map(|a| a.to_str()?.strip_prefix(PREVIOUS_PID_ARG).map(str::to_owned));
    let value = found.next()?;
    if found.next().is_some() || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&pid| pid != 0 && pid != own_pid)
}

fn same_name(a: &OsStr, b: &OsStr) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Mesmo arquivo, resolvendo junções e diferenças de maiúsculas.
fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    same_name(resolve(a).as_os_str(), resolve(b).as_os_str())
}

fn wait_for(pid: u32, expected_exe: &Path, timeout: Duration) -> Wait {
    let Some(name) = expected_exe.file_name() else {
        return Wait::NotOurs;
    };
    // Sem abrir processo nenhum: se o PID já sumiu ou é de outro programa, acabou aqui.
    if !crate::util::processes::list()
        .iter()
        .any(|p| p.pid == pid && same_name(OsStr::new(&p.name), name))
    {
        return Wait::NotOurs;
    }
    // SAFETY: só consulta e sincronização.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) })
    else {
        return Wait::NotOurs;
    };
    // SAFETY: handle aberto acima, só deste `Owned`, que o fecha no Drop.
    let process = unsafe { Owned::new(process) };
    let mut buffer = vec![0u16; 32_768];
    let mut len = buffer.len() as u32;
    // SAFETY: `buffer` tem `len` posições; a API devolve em `len` quantas escreveu.
    let queried =
        unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) };
    if queried.is_err() {
        // Um processo que acabou de terminar pode não informar mais o caminho.
        Wait::NotOurs
    } else if !same_file(
        &PathBuf::from(OsString::from_wide(&buffer[..len as usize])),
        expected_exe,
    ) {
        Wait::NotOurs
    } else {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: handle válido aberto com PROCESS_SYNCHRONIZE.
        if unsafe { WaitForSingleObject(*process, millis) } == WAIT_OBJECT_0 {
            Wait::Exited
        } else {
            Wait::TimedOut
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    fn parse(args: &[&str]) -> Option<u32> {
        previous_pid(args.iter().map(OsString::from), 100)
    }

    #[test]
    fn argument_round_trips_to_the_new_process() {
        let own = std::process::id();
        let args = [OsString::from(argument())];
        assert_eq!(previous_pid(args, own.wrapping_add(4)), Some(own));
    }

    #[test]
    fn previous_pid_is_validated_strictly() {
        assert_eq!(parse(&["--relaunched-from=4321"]), Some(4321));
        assert_eq!(parse(&["--resume-benchmark", "--relaunched-from=4321"]), Some(4321));
        for bad in [
            "--relaunched-from=",
            "--relaunched-from=0",
            "--relaunched-from=100",
            "--relaunched-from=+4321",
            "--relaunched-from=-1",
            "--relaunched-from= 4321",
            "--relaunched-from=4321x",
            "--relaunched-from=99999999999",
            "--relaunched-from",
            "4321",
        ] {
            assert_eq!(parse(&[bad]), None, "{bad}");
        }
        assert_eq!(parse(&["--relaunched-from=1", "--relaunched-from=2"]), None);
        assert_eq!(parse(&[]), None);
    }

    /// Processo nosso de teste que fica vivo até o stdin fechar.
    fn waiting_child() -> (Child, PathBuf) {
        let exe = PathBuf::from(std::env::var_os("ComSpec").expect("ComSpec"));
        let child = Command::new(&exe)
            .args(["/d", "/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("cmd.exe de teste");
        (child, exe)
    }

    fn finish(mut child: Child) {
        drop(child.stdin.take());
        child.wait().expect("fim do cmd.exe de teste");
    }

    #[test]
    fn waits_until_the_previous_process_exits() {
        let (mut child, exe) = waiting_child();
        let stdin = child.stdin.take();
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(stdin);
        });
        assert_eq!(wait_for(child.id(), &exe, Duration::from_secs(20)), Wait::Exited);
        // Só volta depois que o processo terminou de verdade.
        assert!(child.try_wait().unwrap().is_some());
        closer.join().unwrap();
    }

    #[test]
    fn wait_is_bounded_when_the_previous_process_stays() {
        let (child, exe) = waiting_child();
        let started = Instant::now();
        assert_eq!(wait_for(child.id(), &exe, Duration::from_millis(200)), Wait::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
        finish(child);
    }

    #[test]
    fn does_not_wait_for_another_program_or_a_dead_pid() {
        let (child, exe) = waiting_child();
        let pid = child.id();
        let ours = std::env::current_exe().unwrap();
        assert_eq!(wait_for(pid, &ours, Duration::from_secs(20)), Wait::NotOurs);
        // Mesmo nome em outra pasta também não é o nosso executável.
        let other = std::env::temp_dir().join(exe.file_name().unwrap());
        assert_eq!(wait_for(pid, &other, Duration::from_secs(20)), Wait::NotOurs);
        finish(child);
        assert_eq!(wait_for(u32::MAX, &ours, Duration::from_secs(20)), Wait::NotOurs);
    }

    /// Regressão: a espera tem que vir antes do plugin single-instance, e quem pede a elevação tem
    /// que passar o PID e soltar a trava.
    #[test]
    fn relaunch_is_wired_before_single_instance() {
        let lib = include_str!("lib.rs");
        let wait = lib.find("relaunch::wait_for_previous_instance()");
        let builder = lib.find("tauri::Builder::default()");
        assert!(wait.is_some() && wait < builder);

        let system = include_str!("system.rs");
        assert!(system.contains("crate::relaunch::argument()"));
        assert!(system.contains("tauri_plugin_single_instance::destroy(&app)"));
    }
}
