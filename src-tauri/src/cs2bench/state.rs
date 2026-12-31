//! Arquivos do benchmark em `%LOCALAPPDATA%\FreeBoost\cs2bench`:
//! - `state.json`: benchmark em andamento (fonte da verdade do "reiniciar e continuar");
//! - `results\<id>.json`: resultados concluídos;
//! - `video-backup.json`: o backup original do `cs2_video.txt` de cada conta (para "Reverter").
//!
//! Backups dos arquivos do jogo ficam em `%LOCALAPPDATA%\FreeBoost\backups\cs2bench`.
//! Sem SteamID em nenhum arquivo além do caminho da própria config.

use std::io::Write;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::parse::VProfResult;
use super::video::VideoChange;
use crate::error::{AppError, AppResult};
use crate::util::{backups_dir, data_dir};

pub fn dir() -> PathBuf {
    let d = data_dir().join("cs2bench");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn backup_dir() -> PathBuf {
    let d = backups_dir().join("cs2bench");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn results_dir() -> PathBuf {
    let d = dir().join("results");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Rodando as rodadas "antes".
    Before,
    /// Aplicando o perfil (ponto de restauração, vídeo, Windows). Salvo antes de mudar qualquer
    /// coisa: se o app fechar aqui, parte do perfil pode ter sido aplicada.
    Applying,
    /// Perfil aplicado; esperando o PC reiniciar para o "depois".
    AwaitingRestart,
    /// Rodando as rodadas "depois".
    After,
}

/// Resumo do que foi aplicado no Windows (o `ApplyReport` completo vai para a tela na hora).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowsSummary {
    pub applied: usize,
    pub actions_run: usize,
    /// "Nome — erro" de cada item que falhou.
    pub failed: Vec<String>,
    pub restart_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchState {
    pub id: String,
    pub profile_id: String,
    pub stage: Stage,
    pub started_at: u64,
    pub before_rounds: Vec<VProfResult>,
    /// `fps_max` original (`None` = a linha não existia). Só vale com `fps_max_captured`.
    pub fps_max_original: Option<String>,
    pub fps_max_captured: bool,
    /// `fps_max` do perfil já aplicado (ou a escolha do usuário depois dele): é o que volta depois das rodadas
    /// no lugar do original. `None` = perfil não aplicado, ou o usuário manteve o dele.
    #[serde(default)]
    pub fps_max_applied: Option<String>,
    /// `cl_hud_telemetry_frametime_show` original (`None` = ausente, inesperado ou estado antigo).
    /// Atualizado se o usuário mudar no jogo antes da retomada (`adopt_fps_choice`).
    #[serde(default)]
    pub telemetry_original: Option<String>,
    pub machine_convars_path: String,
    pub video_path: String,
    pub map_version_before: Option<u64>,
    pub video_changes: Vec<VideoChange>,
    pub windows: Option<WindowsSummary>,
    pub restarted: bool,
    /// Momento do boot (segundos Unix) quando o reinício foi pedido: na retomada, um boot mais novo
    /// prova que o PC reiniciou de verdade.
    #[serde(default)]
    pub boot_time_at_apply: Option<u64>,
    /// `BootId` do Windows quando o reinício foi pedido (`None` = não deu para ler; vale só o boot_time).
    #[serde(default)]
    pub boot_id_at_apply: Option<u32>,
    /// Backup do `cs2_machine_convars.vcfg` feito no começo (nome dentro de `backups\cs2bench`).
    #[serde(default)]
    pub convars_backup: Option<String>,
}

/// `fps_max` que ficou para restaurar porque o CS2 não fechou (tenta de novo na próxima abertura do
/// app, ao começar outro benchmark e ao descartar). Um por `cs2_machine_convars.vcfg` (conta).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FpsRestore {
    pub machine_convars_path: String,
    /// Valor que deve voltar: o original ou, com o perfil já aplicado, o do perfil.
    pub fps_max_original: Option<String>,
    /// `cl_hud_telemetry_frametime_show` que deve voltar (`None` = não mexer).
    #[serde(default)]
    pub telemetry_original: Option<String>,
    /// Backup do arquivo feito antes do teste (nome dentro de `backups\cs2bench`).
    #[serde(default)]
    pub backup_file: Option<String>,
    /// Texto do problema salvo por versões antigas (já em português). Versões novas usam `problem_code`
    /// e só leem este campo; ele é apagado quando um problema novo é registrado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Última tentativa falhou por um motivo que não passa sozinho (arquivo protegido, formato
    /// inesperado, somente leitura...): a tela mostra o motivo (traduzido na hora) e permite descartar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem_code: Option<FpsProblem>,
}

impl FpsRestore {
    /// Tem um problema que não passa sozinho (novo ou de uma versão antiga).
    pub fn has_problem(&self) -> bool {
        self.problem_code.is_some() || self.problem.is_some()
    }

    /// Registra um problema novo (só o código vai para o disco).
    pub fn set_problem(&mut self, code: FpsProblem) {
        self.problem_code = Some(code);
        self.problem = None;
    }

    /// Motivo para a tela, no idioma atual (o texto antigo passa como está).
    pub fn problem_reason(&self) -> Option<String> {
        self.problem_code
            .map(FpsProblem::message)
            .or_else(|| self.problem.clone())
    }
}

/// Por que um `fps_max` pendente não pode ser restaurado sozinho (salvo como código).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FpsProblem {
    /// O `safety.rs` recusou o arquivo.
    Protected,
    /// Somente leitura ou bloqueado.
    AccessDenied,
    /// O arquivo sumiu.
    Missing,
    /// Formato inesperado (KeyValues inválido).
    InvalidFormat,
}

impl FpsProblem {
    pub fn message(self) -> String {
        match self {
            Self::Protected => t!("cs2bench.fpsProblem.protected"),
            Self::AccessDenied => t!("cs2bench.fpsProblem.accessDenied"),
            Self::Missing => t!("cs2bench.fpsProblem.missing"),
            Self::InvalidFormat => t!("cs2bench.fpsProblem.invalidFormat"),
        }
        .into_owned()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub avg_fps: f64,
    pub p1_fps: f64,
    pub rounds: Vec<VProfResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cs2BenchResult {
    pub id: String,
    pub profile_id: String,
    /// Só na resposta para a tela (traduzido pelo `profile_id`). Em disco fica vazio; arquivos antigos
    /// têm o nome em português, usado só se o perfil não existir mais.
    #[serde(default)]
    pub profile_name: String,
    pub started_at: u64,
    pub finished_at: u64,
    pub before: Summary,
    pub after: Summary,
    pub avg_delta_pct: f64,
    pub p1_delta_pct: f64,
    /// Data de atualização do mapa da Workshop (segundos Unix) em cada fase.
    pub map_version_before: Option<u64>,
    pub map_version_after: Option<u64>,
    /// O mapa foi atualizado entre o antes e o depois: comparação menos confiável.
    pub map_changed: bool,
    pub restarted: bool,
    pub video_changes: Vec<VideoChange>,
    pub windows: WindowsSummary,
}

/// Backup original do `cs2_video.txt` (o primeiro vence, como no backup dos tweaks).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoBackup {
    /// Arquivo dentro de `backups\cs2bench`.
    pub file: String,
    /// `cs2_video.txt` de onde veio (validado de novo pelo `safety.rs` ao reverter).
    pub target: String,
    pub saved_at: u64,
    /// Valores originais das chaves da tela que o app já mudou (vazio = nunca mexeu na tela: o "Reverter"
    /// não toca na resolução atual, mesmo que o arquivo do backup tenha outra).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen: Vec<(String, String)>,
    /// O mesmo para as opções do `cs2_machine_convars.vcfg` da mesma conta (vazio = o app nunca as mudou).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub convars: Vec<(String, String)>,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Momento do boot atual (segundos Unix): agora − `GetTickCount64`. Não abre processo nenhum.
/// O "Inicialização rápida" não zera o contador ao desligar, mas reiniciar sempre zera.
pub fn boot_time() -> u64 {
    // SAFETY: sem parâmetros; só lê o contador do sistema.
    let up = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    now_secs().saturating_sub(up)
}

const PREFETCH_PARAMETERS: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";

/// Contador de boots do Windows (`PrefetchParameters\BootId`, só leitura). `None` se não existir.
pub fn boot_id() -> Option<u32> {
    use crate::util::registry::{Hive, RegData, read_value};
    match read_value(Hive::Hklm, PREFETCH_PARAMETERS, "BootId").ok()?? {
        RegData::Dword(v) => Some(v),
        _ => None,
    }
}

/// Boot atual: momento (pelo contador) e `BootId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootMark {
    pub time: u64,
    pub id: Option<u32>,
}

pub fn boot_mark() -> BootMark {
    BootMark {
        time: boot_time(),
        id: boot_id(),
    }
}

/// Folga para o arredondamento entre o relógio e o contador de boot.
const BOOT_TOLERANCE: u64 = 120;

/// O PC reiniciou depois do pedido? `time_at_apply = None` (estado antigo, sem o dado) conta como
/// reiniciado. Com o `BootId` dos dois lados, ele também tem que ter mudado: um acerto do relógio
/// (que mexe no `boot_time` calculado) sozinho não conta como reinício.
pub fn rebooted_since(time_at_apply: Option<u64>, id_at_apply: Option<u32>, now: BootMark) -> bool {
    let by_time = time_at_apply.is_none_or(|t| now.time > t + BOOT_TOLERANCE);
    match (id_at_apply, now.id) {
        (Some(before), Some(current)) => by_time && before != current,
        _ => by_time,
    }
}

fn load_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Grava em `.tmp` e renomeia (nunca deixa o arquivo pela metade).
fn save_json<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    let json = serde_json::to_string_pretty(value).map_err(|e| AppError::Msg(e.to_string()))?;
    Ok(crate::util::write_atomic(path, json.as_bytes())?)
}

fn state_path() -> PathBuf {
    dir().join("state.json")
}

pub fn load_state() -> Option<BenchState> {
    load_json(&state_path())
}

pub fn save_state(state: &BenchState) -> AppResult<()> {
    save_json(&state_path(), state)
}

pub fn clear_state() {
    let _ = std::fs::remove_file(state_path());
}

#[derive(Deserialize)]
#[serde(untagged)]
enum VideoBackups {
    PerAccount(Vec<VideoBackup>),
    /// Formato antigo: um backup só.
    Legacy(VideoBackup),
}

/// Cópias do CS2 que não podem ser apagadas.
#[derive(Debug, Default)]
pub struct BackupsInUse {
    /// Nomes (minúsculos) dos originais do "Reverter vídeo", de todas as contas.
    originals: Vec<String>,
    /// Há benchmark em andamento ou esperando o reinício, ou `fps_max` a restaurar.
    pub pending: bool,
}

impl BackupsInUse {
    pub fn is_original(&self, name: &str) -> bool {
        self.originals.contains(&name.to_lowercase())
    }
}

/// Leitura estrita dos arquivos de estado em `dir`: arquivo ausente = nada em uso; ilegível ou
/// danificado = `None` (na dúvida, nada é apagado).
pub fn backups_in_use(dir: &Path) -> Option<BackupsInUse> {
    let read = |name: &str| match std::fs::read_to_string(dir.join(name)) {
        Ok(text) => Some(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    };
    let originals = match read("video-backup.json")? {
        None => Vec::new(),
        Some(text) => match serde_json::from_str(&text).ok()? {
            VideoBackups::PerAccount(backups) => backups,
            VideoBackups::Legacy(backup) => vec![backup],
        },
    };
    let restores = match read("fps-restore.json")? {
        None => false,
        Some(text) => match serde_json::from_str::<Vec<FpsRestore>>(&text) {
            Ok(list) => !list.is_empty(),
            Err(_) => serde_json::from_str::<FpsRestore>(&text).ok().map(|_| true)?,
        },
    };
    let bench = match read("state.json")? {
        None => false,
        Some(text) => serde_json::from_str::<BenchState>(&text).ok().map(|_| true)?,
    };
    Some(BackupsInUse {
        originals: originals.into_iter().map(|b| b.file.to_lowercase()).collect(),
        pending: restores || bench,
    })
}

/// Backups originais do `cs2_video.txt`, um por conta: lista em `index`, arquivos em `files`.
pub struct VideoBackupStore {
    index: PathBuf,
    files: PathBuf,
}

impl VideoBackupStore {
    pub fn open() -> Self {
        Self {
            index: dir().join("video-backup.json"),
            files: backup_dir(),
        }
    }

    /// Só testes: tudo dentro de `dir`.
    #[cfg(test)]
    pub fn at(dir: &Path) -> Self {
        Self {
            index: dir.join("video-backup.json"),
            files: dir.to_path_buf(),
        }
    }

    pub fn path_of(&self, b: &VideoBackup) -> PathBuf {
        self.files.join(&b.file)
    }

    /// Lista ilegível ou corrompida é erro, não "sem backup": senão o próximo Aplicar trocaria o original
    /// pelo vídeo já modificado e apagaria os backups das outras contas. A mensagem diz como sair disso.
    fn list(&self) -> AppResult<Vec<VideoBackup>> {
        let text = match std::fs::read_to_string(&self.index) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let backups = match serde_json::from_str(&text) {
            Ok(VideoBackups::PerAccount(backups)) => backups,
            Ok(VideoBackups::Legacy(backup)) => vec![backup],
            Err(_) => {
                return Err(AppError::Msg(
                    t!(
                        "cs2bench.videoApply.backupListDamaged",
                        path = self.index.display(),
                        folder = self.files.display()
                    )
                    .into_owned(),
                ));
            }
        };
        Ok(backups
            .into_iter()
            .filter(|b| is_simple_name(&b.file) && self.path_of(b).is_file())
            .collect())
    }

    pub fn find(&self, target: &str) -> AppResult<Option<VideoBackup>> {
        Ok(self.list()?.into_iter().find(|b| same_path_str(&b.target, target)))
    }

    /// O mais novo, de qualquer conta.
    pub fn newest(&self) -> AppResult<Option<VideoBackup>> {
        Ok(self.list()?.into_iter().max_by_key(|b| b.saved_at))
    }

    /// Guarda `contents` como o original de `target`.
    pub fn create(&self, target: &str, contents: &str) -> AppResult<VideoBackup> {
        let mut backups = self.list()?;
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        let backup = VideoBackup {
            file: format!(
                "{}-{}-{suffix:09}.txt",
                super::VIDEO_BACKUP_PREFIX,
                crate::util::timestamp()
            ),
            target: target.into(),
            saved_at: now_secs(),
            screen: Vec::new(),
            convars: Vec::new(),
        };
        let path = self.path_of(&backup);
        let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let written = output.write_all(contents.as_bytes()).and_then(|()| output.sync_all());
        drop(output);
        backups.retain(|old| !same_path_str(&old.target, target));
        backups.push(backup.clone());
        let saved = written
            .map_err(Into::into)
            .and_then(|()| save_json(&self.index, &backups));
        if let Err(e) = saved {
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        Ok(backup)
    }

    /// Troca a entrada da conta de `b` (o arquivo é o mesmo).
    pub fn update(&self, b: &VideoBackup) -> AppResult<()> {
        let mut backups = self.list()?;
        backups.retain(|old| !same_path_str(&old.target, &b.target));
        backups.push(b.clone());
        save_json(&self.index, &backups)
    }

    /// Esquece o backup de `target` (já revertido). O arquivo fica na pasta de backups.
    pub fn forget(&self, target: &str) -> AppResult<()> {
        let mut backups = self.list()?;
        backups.retain(|b| !same_path_str(&b.target, target));
        save_json(&self.index, &backups)
    }

    /// Desfaz um `create` cuja gravação no jogo não aconteceu.
    pub fn discard(&self, b: &VideoBackup) -> AppResult<()> {
        self.forget(&b.target)?;
        std::fs::remove_file(self.path_of(b))?;
        Ok(())
    }
}

fn fps_restore_path() -> PathBuf {
    dir().join("fps-restore.json")
}

/// Mesmo arquivo (sem diferenciar maiúsculas e `/`/`\`).
pub fn same_path_str(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_start_matches(r"\\?\").to_lowercase();
    norm(a) == norm(b)
}

/// `fps-restore.json`: lista (um por conta). Aceita o formato antigo (um objeto só). `None` = danificado.
fn parse_fps_restores(text: &[u8]) -> Option<Vec<FpsRestore>> {
    serde_json::from_slice::<Vec<FpsRestore>>(text)
        .or_else(|_| serde_json::from_slice::<FpsRestore>(text).map(|r| vec![r]))
        .ok()
}

/// Ausente = lista vazia. Danificado: guarda uma cópia ao lado e segue com lista vazia (o arquivo fica).
/// Sem conseguir ler ou copiar é erro, para nada gravar por cima.
fn read_fps_restores(path: &Path) -> AppResult<Vec<FpsRestore>> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    match parse_fps_restores(&text) {
        Some(list) => Ok(list),
        None => {
            crate::util::keep_corrupt_copy(path, &text)?;
            Ok(Vec::new())
        }
    }
}

fn write_fps_restores(path: &Path, list: &[FpsRestore]) -> AppResult<()> {
    // Antes de substituir ou apagar: um arquivo danificado ganha a cópia; um ilegível barra a gravação.
    read_fps_restores(path)?;
    if list.is_empty() {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    save_json(path, &list)
}

pub fn load_fps_restores() -> AppResult<Vec<FpsRestore>> {
    read_fps_restores(&fps_restore_path())
}

/// Grava a lista (vazia = apaga o arquivo).
pub fn save_fps_restores(list: &[FpsRestore]) -> AppResult<()> {
    write_fps_restores(&fps_restore_path(), list)
}

/// Põe (ou troca) o pendente da conta de `r` (`machine_convars_path`).
pub fn upsert_fps_restore(list: &mut Vec<FpsRestore>, r: FpsRestore) {
    match list
        .iter_mut()
        .find(|x| same_path_str(&x.machine_convars_path, &r.machine_convars_path))
    {
        Some(x) => *x = r,
        None => list.push(r),
    }
}

/// Há `fps_max` pendente para este `cs2_machine_convars.vcfg`?
pub fn fps_restore_pending_for(path: &str) -> AppResult<bool> {
    Ok(load_fps_restores()?
        .iter()
        .any(|r| same_path_str(&r.machine_convars_path, path)))
}

/// Backups de `cs2_machine_convars` guardados (os mais novos).
pub const KEEP_CONVARS_BACKUPS: usize = 5;

/// Apaga os backups mais antigos de `dir` que começam com `prefix`, mantendo `keep`. Os nomes têm
/// o timestamp `AAAAMMDD-HHMMSS`, então a ordem alfabética é a cronológica.
pub fn prune_backups(dir: &Path, prefix: &str, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(prefix) && is_simple_name(n))
        .collect();
    names.sort();
    let extra = names.len().saturating_sub(keep);
    for n in &names[..extra] {
        let _ = std::fs::remove_file(dir.join(n));
    }
}

/// Só nomes simples gerados pelo app (sem caminho).
pub fn is_simple_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && !name.contains("..")
}

pub fn save_result(result: &Cs2BenchResult) -> AppResult<()> {
    save_json(&results_dir().join(format!("{}.json", result.id)), result)
}

fn full_report_path() -> PathBuf {
    dir().join("full-report.json")
}

pub fn load_full_report<T: DeserializeOwned>() -> Option<T> {
    load_full_report_at(&full_report_path())
}

pub fn save_full_report<T: Serialize>(report: &T) -> AppResult<()> {
    save_full_report_at(&full_report_path(), report)
}

pub fn load_full_report_at<T: DeserializeOwned>(path: &Path) -> Option<T> {
    load_json(path)
}

pub fn save_full_report_at<T: Serialize>(path: &Path, report: &T) -> AppResult<()> {
    save_json(path, report)
}

/// Resultados salvos, do mais novo para o mais antigo (no máximo `limit`).
pub fn list_results(limit: usize) -> Vec<Cs2BenchResult> {
    let Ok(entries) = std::fs::read_dir(results_dir()) else {
        return Vec::new();
    };
    let mut out: Vec<Cs2BenchResult> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| load_json(&p))
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.finished_at));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips_camel_case() {
        let s = BenchState {
            id: "20261225-120000".into(),
            profile_id: "competitive".into(),
            stage: Stage::AwaitingRestart,
            started_at: 1,
            before_rounds: vec![VProfResult {
                avg_fps: 200.0,
                p1_fps: 100.0,
                frames: Some(5),
            }],
            fps_max_original: Some("400".into()),
            fps_max_captured: true,
            fps_max_applied: None,
            telemetry_original: Some("1".into()),
            machine_convars_path: "x".into(),
            video_path: "y".into(),
            map_version_before: Some(9),
            video_changes: vec![],
            windows: Some(WindowsSummary {
                restart_required: true,
                ..Default::default()
            }),
            restarted: false,
            boot_time_at_apply: Some(1_000),
            boot_id_at_apply: None,
            convars_backup: None,
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(
            json.contains("\"stage\":\"awaitingRestart\"") && json.contains("\"fpsMaxOriginal\":\"400\""),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<BenchState>(&json).unwrap(), s);
        assert!(json.contains("\"bootTimeAtApply\":1000"), "{json}");
        // state.json antigo, sem o boot nem telemetria: ainda carrega.
        let old = json
            .replace(",\"bootTimeAtApply\":1000", "")
            .replace(",\"telemetryOriginal\":\"1\"", "");
        let old_state: BenchState = serde_json::from_str(&old).unwrap();
        assert_eq!(old_state.boot_time_at_apply, None);
        assert_eq!(old_state.telemetry_original, None);
        assert!(json.contains("\"telemetryOriginal\":\"1\""), "{json}");
        assert_eq!(serde_json::to_string(&Stage::Applying).unwrap(), "\"applying\"");
    }

    #[test]
    fn detects_the_restart_by_boot_time() {
        let at = |time, id| BootMark { time, id };
        // Mesmo boot (com a imprecisão do contador): não reiniciou.
        assert!(!rebooted_since(Some(1_000), None, at(1_000, None)));
        assert!(!rebooted_since(Some(1_000), None, at(1_060, None)));
        // Boot bem depois do pedido: reiniciou.
        assert!(rebooted_since(Some(1_000), None, at(5_000, None)));
        // Sem o dado (estado antigo): não trava a retomada.
        assert!(rebooted_since(None, None, at(1, None)));
        // Com o BootId: o relógio mudou mas o boot é o mesmo -> não reiniciou.
        assert!(!rebooted_since(Some(1_000), Some(7), at(5_000, Some(7))));
        assert!(rebooted_since(Some(1_000), Some(7), at(5_000, Some(8))));
        // BootId mudou, mas o contador não zerou (Inicialização rápida): não conta.
        assert!(!rebooted_since(Some(1_000), Some(7), at(1_010, Some(8))));
        // Só um lado tem o BootId: vale o contador.
        assert!(rebooted_since(Some(1_000), None, at(5_000, Some(8))));
        let b = boot_time();
        assert!(b > 0 && b <= now_secs());
    }

    #[test]
    fn fps_restore_list_reads_the_old_format_and_keeps_one_per_account() {
        let old = r#"{"machineConvarsPath":"C:\\S\\userdata\\1\\730\\local\\cfg\\cs2_machine_convars.vcfg","fpsMaxOriginal":"400"}"#;
        let list = parse_fps_restores(old.as_bytes()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].fps_max_original.as_deref(), Some("400"));
        assert_eq!(list[0].telemetry_original, None);
        assert_eq!(list[0].problem, None);
        assert_eq!(parse_fps_restores(b"lixo"), None);
        let mut list = list;
        let other = FpsRestore {
            machine_convars_path: r"C:\S\userdata\2\730\local\cfg\cs2_machine_convars.vcfg".into(),
            fps_max_original: None,
            telemetry_original: Some("2".into()),
            backup_file: None,
            problem: None,
            problem_code: None,
        };
        upsert_fps_restore(&mut list, other.clone());
        assert_eq!(list.len(), 2);
        // Mesma conta (outra grafia do caminho): troca, não duplica.
        upsert_fps_restore(
            &mut list,
            FpsRestore {
                machine_convars_path: "c:/s/USERDATA/2/730/local/cfg/cs2_machine_convars.vcfg".into(),
                fps_max_original: Some("240".into()),
                ..other
            },
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].fps_max_original.as_deref(), Some("240"));
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(parse_fps_restores(json.as_bytes()), Some(list));
    }

    #[test]
    fn damaged_fps_restore_file_is_copied_before_anything_is_written_over_it() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("fps-damaged");
        let path = dir.join("fps-restore.json");
        let aside = dir.join("fps-restore.corrupt.json");
        std::fs::write(&path, "primeiro").unwrap();
        // Ler: lista vazia, o arquivo continua lá e a cópia fica ao lado.
        assert!(read_fps_restores(&path).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "primeiro");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "primeiro");
        // Gravar lista vazia (apaga) sobre um danificado sem leitura anterior: copia antes.
        std::fs::write(&path, "segundo").unwrap();
        write_fps_restores(&path, &[]).unwrap();
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "primeiro");
        assert_eq!(
            std::fs::read_to_string(dir.join("fps-restore.corrupt-2.json")).unwrap(),
            "segundo"
        );
        // Depois da cópia, o uso segue normal com uma lista nova.
        std::fs::write(&path, "terceiro").unwrap();
        let new = FpsRestore {
            machine_convars_path: "x".into(),
            fps_max_original: Some("400".into()),
            telemetry_original: None,
            backup_file: None,
            problem: None,
            problem_code: None,
        };
        write_fps_restores(&path, std::slice::from_ref(&new)).unwrap();
        assert_eq!(read_fps_restores(&path).unwrap(), [new]);
        assert_eq!(
            std::fs::read_to_string(dir.join("fps-restore.corrupt-3.json")).unwrap(),
            "terceiro"
        );
    }

    #[test]
    fn unreadable_fps_restore_file_is_neither_replaced_nor_deleted() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::cleanup::fsutil::tests::TempDir::new("fps-locked");
        let path = dir.join("fps-restore.json");
        std::fs::write(&path, r#"[{"machineConvarsPath":"x","fpsMaxOriginal":"400"}]"#).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(read_fps_restores(&path).is_err());
        assert!(write_fps_restores(&path, &[]).is_err());
        drop(lock);
        assert_eq!(read_fps_restores(&path).unwrap().len(), 1);
    }

    #[test]
    fn fps_problems_are_saved_as_codes() {
        // Arquivo antigo com o motivo em texto: continua sendo um problema e o texto aparece como está.
        let old = r#"[{"machineConvarsPath":"x","fpsMaxOriginal":"400","problem":"Erro de E/S: acesso negado"}]"#;
        let mut list = parse_fps_restores(old.as_bytes()).unwrap();
        assert!(list[0].has_problem());
        assert_eq!(list[0].problem_reason().as_deref(), Some("Erro de E/S: acesso negado"));
        // Problema novo: só o código vai para o disco, e o motivo sai no idioma atual.
        list[0].set_problem(FpsProblem::AccessDenied);
        let json = serde_json::to_string(&list).unwrap();
        assert!(
            json.contains("\"problemCode\":\"accessDenied\"") && !json.contains("\"problem\""),
            "{json}"
        );
        let back = parse_fps_restores(json.as_bytes()).unwrap();
        assert_eq!(back, list);
        assert!(back[0].problem_reason().unwrap().contains("denied"));
        let none = FpsRestore {
            problem: None,
            problem_code: None,
            ..back[0].clone()
        };
        assert!(!none.has_problem() && none.problem_reason().is_none());
    }

    #[test]
    fn keeps_only_the_newest_backups() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("prune");
        for i in 1..=7 {
            std::fs::write(dir.join(format!("cs2_machine_convars-2026120{i}-120000.vcfg")), "x").unwrap();
        }
        std::fs::write(dir.join("cs2_video-20261201-120000.txt"), "x").unwrap();
        prune_backups(&dir, "cs2_machine_convars-", 5);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 6, "{left:?}");
        assert_eq!(left[0], "cs2_machine_convars-20261203-120000.vcfg");
        assert!(
            left.contains(&"cs2_video-20261201-120000.txt".to_string()),
            "outro prefixo fica"
        );
    }

    #[test]
    fn video_backups_keep_one_original_per_account() {
        let dir = crate::safety::tests::real_temp_dir("video-backups");
        let store = VideoBackupStore::at(&dir);
        let (first, second) = (
            r"C:\Steam\userdata\1\730\local\cfg\cs2_video.txt",
            r"C:\Steam\userdata\2\730\local\cfg\cs2_video.txt",
        );
        assert_eq!(store.find(first).unwrap(), None);
        // Formato antigo (um objeto): continua valendo e sobrevive ao backup de outra conta.
        std::fs::write(dir.join("cs2_video-20261225-120000.txt"), "antigo").unwrap();
        let legacy = VideoBackup {
            file: "cs2_video-20261225-120000.txt".into(),
            target: first.into(),
            saved_at: 1,
            screen: Vec::new(),
            convars: Vec::new(),
        };
        std::fs::write(dir.join("video-backup.json"), serde_json::to_string(&legacy).unwrap()).unwrap();
        let other = store.create(second, "outro").unwrap();
        assert_eq!(store.find(first).unwrap(), Some(legacy.clone()));
        assert_eq!(std::fs::read_to_string(store.path_of(&other)).unwrap(), "outro");
        assert_eq!(store.newest().unwrap(), Some(other.clone()));
        // Mesma conta com outra grafia do caminho.
        assert_eq!(store.find(&first.replace('\\', "/")).unwrap(), Some(legacy.clone()));
        store.forget(first).unwrap();
        assert_eq!(store.find(first).unwrap(), None);
        assert!(store.path_of(&legacy).is_file(), "o arquivo revertido fica na pasta");
        assert_eq!(store.find(second).unwrap(), Some(other));
    }

    #[test]
    fn unreadable_video_backup_list_is_never_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::safety::tests::real_temp_dir("video-backups-locked");
        let store = VideoBackupStore::at(&dir);
        let target = r"C:\Steam\userdata\1\730\local\cfg\cs2_video.txt";
        let original = store.create(target, "original").unwrap();
        // Outro programa com o arquivo aberto sem compartilhar.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.join("video-backup.json"))
            .unwrap();
        assert!(store.find(target).is_err());
        assert!(store.create(target, "modificado").is_err());
        drop(lock);
        assert_eq!(store.find(target).unwrap(), Some(original));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "sem sobras");
    }

    #[test]
    fn damaged_video_backup_list_stops_instead_of_starting_over() {
        let dir = crate::safety::tests::real_temp_dir("video-backups-damaged");
        let store = VideoBackupStore::at(&dir);
        let target = r"C:\Steam\userdata\1\730\local\cfg\cs2_video.txt";
        let original = store.create(target, "original").unwrap();
        let index = dir.join("video-backup.json");
        for damaged in ["", "\0\0\0\0", "[{\"file\":"] {
            std::fs::write(&index, damaged).unwrap();
            let e = store.create(target, "modificado").unwrap_err().to_string();
            assert!(e.contains("video-backup.json") && e.contains("damaged"), "{e}");
            assert!(store.find(target).is_err() && store.forget(target).is_err());
            assert_eq!(std::fs::read_to_string(&index).unwrap(), damaged);
            assert_eq!(std::fs::read_to_string(store.path_of(&original)).unwrap(), "original");
        }
        // A saída que a mensagem ensina: renomear a lista. Os arquivos de backup continuam lá.
        std::fs::rename(&index, dir.join("video-backup.old")).unwrap();
        store.create(target, "atual").unwrap();
        assert!(store.path_of(&original).is_file());
    }

    #[test]
    fn backup_names_are_simple() {
        assert!(is_simple_name("cs2_video-20261225-120000.txt"));
        for bad in ["", "..\\x", "a/b", "C:x", "a\\b"] {
            assert!(!is_simple_name(bad), "{bad}");
        }
    }
}
