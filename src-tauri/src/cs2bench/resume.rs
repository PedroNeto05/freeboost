//! "Reiniciar e continuar": tarefa agendada temporária `\FreeBoost\ResumeBenchmark`.
//!
//! O FreeBoost é `requireAdministrator`, e o Windows bloqueia apps que pedem elevação nas entradas
//! Run/RunOnce do logon. Por isso a retomada usa uma tarefa "ao fazer logon" só do usuário atual,
//! com privilégios mais altos, que abre o próprio `FreeBoost.exe --resume-benchmark`. Ela expira em
//! 2 dias e é apagada quando o app abre por ela depois de um reinício de verdade, ao continuar, ao
//! concluir e ao cancelar (a pasta `\FreeBoost` some junto, se ficar vazia).
//! Fallback: abrir o app manualmente com `state.json` pendente oferece continuar.
//! Nome, executável e argumento passam por `safety::ensure_resume_task_allowed`.
//!
//! A tarefa é registrada pela API COM do Agendador (`ITaskService` → `ITaskFolder::RegisterTask`)
//! com o XML em memória: nenhum arquivo intermediário numa pasta gravável pelo usuário (que outro
//! processo poderia trocar entre gravar e o `schtasks` ler). Depois de registrar, a ação guardada é
//! conferida pela API (`Definition().Actions()` → `IExecAction::Path/Arguments`); se não for
//! exatamente uma ação "executar o FreeBoost com `--resume-benchmark`", a tarefa é apagada.

use std::path::PathBuf;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_CREATE_OR_UPDATE,
    TASK_ENUM_HIDDEN, TASK_LOGON_INTERACTIVE_TOKEN, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use rust_i18n::t;

use crate::error::{AppError, AppResult};
use crate::safety::{RESUME_TASK_ARG, RESUME_TASK_NAME, ensure_resume_task_allowed};

/// Pasta e nome da tarefa (de `RESUME_TASK_NAME` = `\FreeBoost\ResumeBenchmark`).
fn task_parts() -> (&'static str, &'static str) {
    let (folder, name) = RESUME_TASK_NAME.rsplit_once('\\').expect("nome com pasta");
    (folder, name)
}

/// COM inicializado nesta thread enquanto vive.
struct ComGuard(bool);

impl ComGuard {
    fn init() -> Self {
        // SAFETY: inicialização COM da thread atual; desfeita no Drop só se deu certo.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Erro COM com a mensagem do Windows; `key` = texto de `cs2bench.yml` com `%{error}`.
fn com_err(key: &str, e: windows::core::Error) -> AppError {
    AppError::Msg(t!(key, error = e.message()).into_owned())
}

fn connect() -> AppResult<ITaskService> {
    // SAFETY: COM inicializado pelo chamador (ComGuard); parâmetros vazios = máquina/usuário atuais.
    unsafe {
        let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| com_err("cs2bench.task.unavailable", e))?;
        let empty = VARIANT::default();
        svc.Connect(&empty, &empty, &empty, &empty)
            .map_err(|e| com_err("cs2bench.task.connectFailed", e))?;
        Ok(svc)
    }
}

fn folder(svc: &ITaskService, create: bool) -> AppResult<Option<ITaskFolder>> {
    let (path, _) = task_parts();
    // SAFETY: chamadas COM com BSTR/VARIANT válidos.
    unsafe {
        if let Ok(f) = svc.GetFolder(&BSTR::from(path)) {
            return Ok(Some(f));
        }
        if !create {
            return Ok(None);
        }
        let root = svc
            .GetFolder(&BSTR::from("\\"))
            .map_err(|e| com_err("cs2bench.task.rootFailed", e))?;
        root.CreateFolder(&BSTR::from(path), &VARIANT::default())
            .map(Some)
            .map_err(|e| com_err("cs2bench.task.createFolderFailed", e))
    }
}

/// Ação registrada de uma tarefa: (é do tipo "executar programa", caminho, argumentos).
type ActionInfo = (bool, String, String);

/// A tarefa registrada tem exatamente uma ação, "executar programa", com o executável e o argumento
/// esperados (puro, para testar). Compara os valores que o Agendador devolve pela API COM, sem
/// depender de como ele formata/escapa o XML.
fn registered_actions_match(actions: &[ActionInfo], exe: &str) -> bool {
    let norm = |s: &str| s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    matches!(actions, [(true, path, args)] if norm(path) == norm(exe) && args.trim() == RESUME_TASK_ARG)
}

/// Ações da tarefa registrada, lidas pela API COM (`Definition().Actions()` -> `IExecAction`).
fn registered_actions(task: &IRegisteredTask) -> AppResult<Vec<ActionInfo>> {
    // SAFETY: chamadas COM em objetos válidos; COM inicializado pelo chamador. Os índices da
    // coleção começam em 1.
    unsafe {
        let actions = task
            .Definition()
            .and_then(|d| d.Actions())
            .map_err(|e| com_err("cs2bench.task.readFailed", e))?;
        let mut count = 0i32;
        actions
            .Count(&mut count)
            .map_err(|e| com_err("cs2bench.task.readFailed", e))?;
        let mut out = Vec::new();
        for i in 1..=count {
            let action = actions
                .get_Item(i)
                .map_err(|e| com_err("cs2bench.task.readFailed", e))?;
            let mut kind = TASK_ACTION_TYPE::default();
            let _ = action.Type(&mut kind);
            let exec = (kind == TASK_ACTION_EXEC)
                .then(|| action.cast::<IExecAction>().ok())
                .flatten();
            let Some(exec) = exec else {
                out.push((false, String::new(), String::new()));
                continue;
            };
            let (mut path, mut args) = (BSTR::new(), BSTR::new());
            let _ = exec.Path(&mut path);
            let _ = exec.Arguments(&mut args);
            out.push((true, String::from_utf16_lossy(&path), String::from_utf16_lossy(&args)));
        }
        Ok(out)
    }
}

/// Marca "o app criou a tarefa": a limpeza na abertura só chama o `schtasks` se ela existir.
fn marker() -> PathBuf {
    super::state::dir().join("resume-task")
}

pub fn task_registered() -> bool {
    marker().is_file()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// `AAAA-MM-DDTHH:MM:SSZ` (UTC) de um instante Unix.
fn utc_iso(unix: u64) -> String {
    let rem = unix % 86_400;
    let (y, m, d) = crate::util::civil_from_days((unix / 86_400) as i64);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// XML da tarefa (Task Scheduler 1.2). Puro, para testar.
pub fn task_xml(user: &str, exe: &str, end_unix: u64) -> String {
    let user = xml_escape(user);
    let exe = xml_escape(exe);
    let end = utc_iso(end_unix);
    // Texto do Agendador no idioma de agora (a tarefa é temporária: apagada ao continuar/cancelar).
    let description = xml_escape(&t!("cs2bench.task.description"));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>FreeBoost</Author>
    <Description>{description}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT30S</Delay>
      <EndBoundary>{end}</EndBoundary>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>{RESUME_TASK_ARG}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Usuário atual no formato `DOMÍNIO\usuário`.
fn current_user() -> AppResult<String> {
    let user = std::env::var("USERNAME").map_err(|_| AppError::Msg(t!("cs2bench.task.unknownUser").into_owned()))?;
    Ok(match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{d}\\{user}"),
        _ => user,
    })
}

/// Cria (ou substitui) a tarefa de retomada.
pub fn register() -> AppResult<()> {
    let exe = std::env::current_exe()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let exe = exe.to_string_lossy();
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(&exe).to_string();
    ensure_resume_task_allowed(RESUME_TASK_NAME, &exe, RESUME_TASK_ARG)?;

    let xml = task_xml(&current_user()?, &exe, super::state::now_secs() + 2 * 86_400);
    let _com = ComGuard::init();
    let svc = connect()?;
    let folder = folder(&svc, true)?.ok_or_else(|| AppError::Msg(t!("cs2bench.task.folderNotFound").into_owned()))?;
    let (_, name) = task_parts();
    let empty = VARIANT::default();
    // SAFETY: chamadas COM com BSTR/VARIANT válidos; COM inicializado acima.
    let task = unsafe {
        folder.RegisterTask(
            &BSTR::from(name),
            &BSTR::from(xml.as_str()),
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )
    }
    .map_err(|e| com_err("cs2bench.task.registerFailed", e))?;
    // Confere o que ficou registrado (defesa em profundidade), pela API e não pelo texto do XML.
    let matches = registered_actions(&task).is_ok_and(|a| registered_actions_match(&a, &exe));
    if !matches {
        let _ = unsafe { folder.DeleteTask(&BSTR::from(name), 0) };
        delete_folder_if_empty(&svc, &folder);
        return Err(AppError::AntiCheatProtected(
            t!("cs2bench.task.unexpected", task = RESUME_TASK_NAME).into_owned(),
        ));
    }
    std::fs::write(marker(), b"")?;
    Ok(())
}

/// Apaga a pasta `\FreeBoost` do Agendador se ela ficou vazia (sem tarefas, nem ocultas, e sem
/// subpastas). Nunca apaga a pasta com algo dentro.
fn delete_folder_if_empty(svc: &ITaskService, folder: &ITaskFolder) {
    // SAFETY: chamadas COM em objetos válidos; COM inicializado pelo chamador.
    unsafe {
        let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0).and_then(|t| t.Count());
        let folders = folder.GetFolders(0).and_then(|f| f.Count());
        if !matches!((tasks, folders), (Ok(0), Ok(0))) {
            return;
        }
        let (path, _) = task_parts();
        if let Ok(root) = svc.GetFolder(&BSTR::from("\\")) {
            let _ = root.DeleteFolder(&BSTR::from(path.trim_start_matches('\\')), 0);
        }
    }
}

/// Como `unregister`, só se o app criou a tarefa (marcador).
pub fn unregister_if_registered() {
    if task_registered() {
        unregister();
    }
}

/// Apaga a tarefa (ignora se já não existir) e a pasta `\FreeBoost`, se ficar vazia.
pub fn unregister() {
    let _com = ComGuard::init();
    if let Ok(svc) = connect()
        && let Ok(Some(folder)) = folder(&svc, false)
    {
        let (_, name) = task_parts();
        // SAFETY: chamada COM com BSTR válido.
        let _ = unsafe { folder.DeleteTask(&BSTR::from(name), 0) };
        delete_folder_if_empty(&svc, &folder);
    }
    let _ = std::fs::remove_file(marker());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_has_fixed_action_and_escapes() {
        let xml = task_xml(
            r"PC\João & Cia",
            r"C:\Program Files\FreeBoost\FreeBoost.exe",
            1_798_243_200,
        );
        assert!(xml.contains(r"<UserId>PC\João &amp; Cia</UserId>"));
        assert!(xml.contains(r"<Command>C:\Program Files\FreeBoost\FreeBoost.exe</Command>"));
        assert!(xml.contains("<Arguments>--resume-benchmark</Arguments>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<EndBoundary>2026-12-26T00:00:00Z</EndBoundary>"), "{xml}");
        assert_eq!(xml.matches("<Exec>").count(), 1);
    }

    #[test]
    fn task_name_splits_into_folder_and_name() {
        assert_eq!(task_parts(), (r"\FreeBoost", "ResumeBenchmark"));
    }

    #[test]
    fn checks_the_stored_task() {
        let exe = r"C:\Program Files\FreeBoost & Co\FreeBoost.exe";
        let action = |path: &str, args: &str| (true, path.to_string(), args.to_string());
        assert!(registered_actions_match(&[action(exe, RESUME_TASK_ARG)], exe));
        // Mesma coisa com outra grafia (maiúsculas, `/`, aspas): o Agendador pode devolver assim.
        assert!(registered_actions_match(
            &[action(
                r#""c:/program files/freeboost & co/freeboost.exe""#,
                RESUME_TASK_ARG
            )],
            exe
        ));
        assert!(!registered_actions_match(
            &[action(r"C:\Windows\System32\cmd.exe", RESUME_TASK_ARG)],
            exe
        ));
        assert!(!registered_actions_match(
            &[action(exe, "--resume-benchmark /c calc")],
            exe
        ));
        assert!(!registered_actions_match(
            &[action(exe, RESUME_TASK_ARG), action("calc.exe", "")],
            exe
        ));
        // Ação que não é "executar programa" (ex.: e-mail/mensagem) ou nenhuma ação: recusa.
        assert!(!registered_actions_match(
            &[(false, exe.into(), RESUME_TASK_ARG.into())],
            exe
        ));
        assert!(!registered_actions_match(&[], exe));
    }
}
