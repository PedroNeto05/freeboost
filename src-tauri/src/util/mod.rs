//! Utilitários compartilhados por todos os módulos.

pub mod processes;
pub mod registry;
pub(crate) mod version;

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use rust_i18n::t;

use crate::error::{AppError, AppResult};

/// Flag do Windows para não abrir janela de console ao rodar processos filhos.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Cria um `Command` que não abre janela de console.
pub fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Roda um programa escondido e devolve stdout. Erro se o código de saída != 0.
pub fn run_cmd(program: &str, args: &[&str]) -> AppResult<String> {
    run_cmd_env(program, args, &[])
}

/// Como `run_cmd`, com variáveis de ambiente para o processo filho.
pub(crate) fn run_cmd_env(program: &str, args: &[&str], envs: &[(&str, &std::ffi::OsStr)]) -> AppResult<String> {
    let out = hidden_command(program).args(args).envs(envs.iter().copied()).output()?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let msg = if stderr.trim().is_empty() { stdout } else { stderr };
        Err(AppError::Msg(
            t!("common.errors.commandFailed", program = program, detail = msg.trim()).into_owned(),
        ))
    }
}

/// Roda um script PowerShell (Windows PowerShell 5.1) escondido, com saída UTF-8.
/// Erros não tratados no script fazem o comando falhar.
pub fn run_powershell(script: &str) -> AppResult<String> {
    run_powershell_env(script, &[])
}

/// Como `run_powershell`, com variáveis de ambiente para o processo filho: dados do usuário vão por
/// `$env:NOME` e nunca entram no texto do script.
pub fn run_powershell_env(script: &str, envs: &[(&str, &str)]) -> AppResult<String> {
    let out = powershell_command(script, envs).output()?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(powershell_error(&String::from_utf8_lossy(&out.stderr)))
    }
}

pub(crate) fn powershell_command(script: &str, envs: &[(&str, &str)]) -> Command {
    let full =
        format!("$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[System.Text.Encoding]::UTF8; {script}");
    let mut cmd = hidden_command("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &full,
    ]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd
}

pub(crate) fn powershell_error(stderr: &str) -> AppError {
    AppError::Msg(format!("PowerShell: {}", stderr.trim()))
}

/// Roda um script PowerShell e desserializa a saída JSON (use `| ConvertTo-Json -Compress`).
/// Saída vazia vira `Vec` vazio; objeto único vira `Vec` com 1 item.
pub fn run_powershell_json<T: serde::de::DeserializeOwned>(script: &str) -> AppResult<Vec<T>> {
    let out = run_powershell(script)?;
    parse_powershell_json(&out)
}

pub(crate) fn parse_powershell_json<T: serde::de::DeserializeOwned>(out: &str) -> AppResult<Vec<T>> {
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        serde_json::from_str(trimmed)
            .map_err(|e| AppError::Msg(t!("common.errors.invalidJson", error = e.to_string()).into_owned()))
    } else {
        let one: T = serde_json::from_str(trimmed)
            .map_err(|e| AppError::Msg(t!("common.errors.invalidJson", error = e.to_string()).into_owned()))?;
        Ok(vec![one])
    }
}

/// `true` se o processo atual está rodando como administrador.
pub fn is_elevated() -> bool {
    elevation().unwrap_or(false)
}

/// Ao escolher um executável, falha na consulta não comprova que o processo é limitado.
pub(crate) fn elevation() -> Option<bool> {
    // SAFETY: pseudohandle do processo atual, válido durante toda a consulta.
    process_elevation(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })
}

pub(crate) fn process_elevation(process: windows::Win32::Foundation::HANDLE) -> Option<bool> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::OpenProcessToken;
    use windows::core::Owned;

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let token = Owned::new(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            *token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        ok.then_some(elevation.TokenIsElevated != 0)
    }
}

/// Falha com `NeedsAdmin` se o processo não for administrador.
pub fn require_admin() -> AppResult<()> {
    if is_elevated() {
        Ok(())
    } else {
        Err(AppError::NeedsAdmin)
    }
}

/// Expande variáveis de ambiente no estilo `%TEMP%` (ExpandEnvironmentStringsW). Variáveis
/// inexistentes ficam como estão; em caso de falha devolve o texto original.
pub fn expand_env(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows::core::HSTRING;
    if !s.contains('%') {
        return s.to_string();
    }
    let src = HSTRING::from(s);
    // SAFETY: buffer válido; a API devolve o tamanho necessário (com o NUL) ou 0 em erro.
    let needed = unsafe { ExpandEnvironmentStringsW(&src, None) } as usize;
    if needed == 0 {
        return s.to_string();
    }
    let mut buf = vec![0u16; needed];
    let written = unsafe { ExpandEnvironmentStringsW(&src, Some(&mut buf)) } as usize;
    if written == 0 || written > buf.len() {
        return s.to_string();
    }
    String::from_utf16_lossy(&buf[..written - 1])
}

/// Pasta de dados do FreeBoost: `%LOCALAPPDATA%\FreeBoost` (criada se não existir).
pub fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(base).join("FreeBoost");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Pasta de backups (.reg e .json) do FreeBoost: `%LOCALAPPDATA%\FreeBoost\backups`.
pub fn backups_dir() -> PathBuf {
    let dir = data_dir().join("backups");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Guarda `contents` (um arquivo de estado ilegível) ao lado de `path`, como `*.corrupt.json`,
/// `*.corrupt-2.json`...: nunca sobrescreve uma cópia anterior e não repete uma igual.
pub(crate) fn keep_corrupt_copy(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    for n in 1..=1000 {
        let aside = path.with_extension(if n == 1 {
            "corrupt.json".to_string()
        } else {
            format!("corrupt-{n}.json")
        });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&aside) {
            Ok(mut file) => {
                let written = file.write_all(contents).and_then(|()| file.sync_all());
                if written.is_err() {
                    drop(file);
                    let _ = std::fs::remove_file(&aside);
                }
                return written;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if std::fs::read(&aside).is_ok_and(|old| old == contents) {
                    return Ok(());
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Timestamp atual no formato `AAAAMMDD-HHMMSS` (hora local via PowerShell evitada; usa UTC).
pub fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

// Algoritmo de Howard Hinnant (dias desde 1970-01-01 -> data civil).
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Roda trabalho bloqueante fora da thread assíncrona (falha do `join` vira erro interno traduzido).
pub(crate) async fn blocking<T, E, F>(f: F) -> Result<T, E>
where
    T: Send + 'static,
    E: From<AppError> + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| E::from(AppError::Msg(t!("common.errors.internal", error = e).into_owned())))?
}

/// Temporário usado por `write_atomic` (quem valida o destino valida este também).
pub(crate) fn json_tmp(path: &std::path::Path) -> PathBuf {
    path.with_extension("json.tmp")
}

/// Grava no temporário, força para o disco e renomeia: o arquivo nunca fica pela metade.
pub(crate) fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let tmp = json_tmp(path);
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// Segundos entre a época do FILETIME (1601) e a do Unix (1970).
pub(crate) const FILETIME_UNIX_DIFF_SECS: u64 = 11_644_473_600;

/// Texto UTF-16 até o primeiro NUL (ou o buffer inteiro, se não houver).
pub(crate) fn from_wide_nul(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Formato `8-4-4-4-12` em hexadecimal, sem chaves.
pub(crate) fn is_guid_like(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn is_braced_guid(s: &str) -> bool {
    s.strip_prefix('{')
        .and_then(|g| g.strip_suffix('}'))
        .is_some_and(is_guid_like)
}

/// Caminho com letra de unidade (`C:\...`).
pub(crate) fn is_drive_abs(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// System32 perguntado ao Windows (variáveis de ambiente podem ser trocadas por quem abriu o app).
pub(crate) fn system_directory() -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = [0u16; 260];
    // SAFETY: a API grava no máximo o tamanho do buffer informado.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(std::ffi::OsString::from_wide(&buf[..len]).into())
}

/// Resultado genérico de uma ação, mostrado como toast no frontend.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restart_required: bool,
}

impl ActionResult {
    pub fn ok(msg: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: msg.into(),
            restart_required: false,
        }
    }
    pub fn fail(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: msg.into(),
            restart_required: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_env() {
        unsafe { std::env::set_var("FB_TEST", "X") };
        assert_eq!(expand_env("a%FB_TEST%b"), "aXb");
        assert_eq!(expand_env("%NOPE_FB%"), "%NOPE_FB%");
        assert_eq!(expand_env(r"C:\plain\path.exe"), r"C:\plain\path.exe");
        let expanded = expand_env(r"%SystemRoot%\System32\cmd.exe");
        assert!(!expanded.contains('%'), "{expanded}");
        assert!(expanded.to_ascii_lowercase().ends_with(r"\system32\cmd.exe"));
        // Sem o segundo "%": texto literal.
        assert_eq!(expand_env("100% certo"), "100% certo");
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temporary() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("atomic");
        let file = dir.0.join("state.json");
        std::fs::write(&file, "old").unwrap();
        write_atomic(&file, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert!(!json_tmp(&file).exists());
    }

    #[test]
    fn civil() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
    }
}
