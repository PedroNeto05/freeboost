//! Acesso real ao Windows para a tela de memória. Nada aqui abre handle em processo, exceto
//! `terminate` ("Forçar fechamento"), que abre só o alvo já aprovado, só com `PROCESS_TERMINATE`.

use rust_i18n::t;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::UNICODE_STRING;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows::core::{HSTRING, Owned, PWSTR};

use super::snapshot::{self, Proc};
use super::{Os, VersionInfo};
use crate::error::{AppError, AppResult};
use crate::util::version::file_version;

/// Caminho do executável de um PID, perguntado ao kernel (sem abrir o processo).
const SYSTEM_PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);

pub struct Windows;

#[repr(C)]
struct ProcessIdInformation {
    process_id: usize,
    image_name: UNICODE_STRING,
}

/// Caminho no formato do kernel (`\Device\HarddiskVolume3\...`).
fn nt_image_path(pid: u32) -> Option<String> {
    let mut buf = vec![0u16; 32_000];
    let mut info = ProcessIdInformation {
        process_id: pid as usize,
        image_name: UNICODE_STRING {
            Length: 0,
            MaximumLength: (buf.len() * 2) as u16,
            Buffer: PWSTR(buf.as_mut_ptr()),
        },
    };
    let mut returned = 0u32;
    // SAFETY: `info` e o buffer apontado por ele são válidos durante a chamada.
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_PROCESS_ID_INFORMATION,
            (&mut info as *mut ProcessIdInformation).cast(),
            std::mem::size_of::<ProcessIdInformation>() as u32,
            &mut returned,
        )
    };
    let len = info.image_name.Length as usize / 2;
    (status.0 >= 0 && len > 0 && len <= buf.len()).then(|| String::from_utf16_lossy(&buf[..len]))
}

/// Troca `\Device\HarddiskVolumeN` pela letra da unidade. Sem letra, devolve como veio.
fn dos_path(nt: &str) -> String {
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:", letter as char);
        let mut target = [0u16; 512];
        // SAFETY: nome terminado em zero e buffer do tamanho informado.
        let n = unsafe { QueryDosDeviceW(&HSTRING::from(drive.as_str()), Some(&mut target)) } as usize;
        if n == 0 {
            continue;
        }
        let device = String::from_utf16_lossy(&target[..n]);
        let device = device.split('\0').next().unwrap_or_default();
        if let Some(rest) = nt.strip_prefix(device).filter(|r| r.starts_with('\\')) {
            return format!("{drive}{rest}");
        }
    }
    nt.to_string()
}

/// Fecha o processo `target`. O handle aberto impede o PID de ser reutilizado, então a conferência
/// de hora de criação e nome, feita DEPOIS de abrir, vale até o `TerminateProcess`.
pub(super) fn terminate(target: &Proc) -> bool {
    // SAFETY: só o direito de encerrar.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, target.pid) }) else {
        return false;
    };
    // SAFETY: handle aberto acima, só deste `Owned`, que o fecha no Drop.
    let handle = unsafe { Owned::new(handle) };
    let same = snapshot::take().is_ok_and(|all| {
        all.iter()
            .any(|p| p.pid == target.pid && p.created == target.created && p.name.eq_ignore_ascii_case(&target.name))
    });
    // SAFETY: handle aberto acima com PROCESS_TERMINATE.
    same && unsafe { TerminateProcess(*handle, 1) }.is_ok()
}

impl Os for Windows {
    fn snapshot(&self) -> AppResult<Vec<Proc>> {
        snapshot::take().map_err(|_| AppError::Msg(t!("cleanup.memory.listFailed").into_owned()))
    }

    fn image_path(&self, pid: u32) -> Option<String> {
        nt_image_path(pid).map(|p| dos_path(&p))
    }

    fn version(&self, path: &str) -> VersionInfo {
        file_version(path)
    }

    fn windows(&self) -> Vec<(isize, u32)> {
        crate::cs2bench::procs::main_windows()
            .into_iter()
            .map(|(hwnd, pid)| (hwnd.0 as isize, pid))
            .collect()
    }

    fn post_close(&self, windows: &[(isize, u32)]) {
        for &(hwnd, pid) in windows {
            crate::cs2bench::procs::post_close(::windows::Win32::Foundation::HWND(hwnd as *mut _), pid);
        }
    }
    fn terminate(&self, target: &Proc) -> bool {
        terminate(target)
    }

    fn memory(&self) -> AppResult<(u64, u64)> {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: estrutura com `dwLength` preenchido.
        unsafe { GlobalMemoryStatusEx(&mut status) }
            .map_err(|_| AppError::Msg(t!("cleanup.memory.usageFailed").into_owned()))?;
        Ok((status.ullTotalPhys, status.ullAvailPhys))
    }

    fn own_pid(&self) -> u32 {
        std::process::id()
    }

    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    use super::*;

    /// Filho do próprio teste, parado esperando entrada: o único processo que os testes encerram.
    fn child() -> (Child, Proc) {
        let child = Command::new("cmd.exe")
            .args(["/d", "/c", "set /p x="])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let proc = snapshot::take()
            .unwrap()
            .into_iter()
            .find(|p| p.pid == child.id())
            .expect("o filho aparece no snapshot");
        (child, proc)
    }

    #[test]
    fn a_reused_pid_is_never_terminated() {
        let (mut child, proc) = child();
        let other_time = Proc {
            created: proc.created - 1,
            ..proc.clone()
        };
        let other_name = Proc {
            name: "other.exe".into(),
            ..proc.clone()
        };
        assert!(!terminate(&other_time));
        assert!(!terminate(&other_name));
        assert!(child.try_wait().unwrap().is_none(), "o filho continua vivo");
        assert!(terminate(&proc));
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }

    #[test]
    fn reads_path_and_version_without_a_process_handle() {
        let path = Windows
            .image_path(std::process::id())
            .expect("caminho do próprio teste");
        let exe = std::env::current_exe().unwrap();
        assert!(
            path.to_lowercase()
                .ends_with(&exe.file_name().unwrap().to_string_lossy().to_lowercase())
        );
        assert!(path.as_bytes()[1] == b':', "{path}");
        let system = std::env::var("SystemRoot").unwrap();
        let info = Windows.version(&format!(r"{system}\System32\cmd.exe"));
        assert!(info.company.is_some_and(|c| c.contains("Microsoft")));
        assert!(info.description.is_some());
    }

    #[test]
    fn reads_physical_memory() {
        let (total, free) = Windows.memory().unwrap();
        assert!(total > 0 && free > 0 && free <= total);
    }
}
