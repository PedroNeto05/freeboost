//! Restauração: pontos de restauração do Windows + backups do FreeBoost (.reg) + listagem dos backups
//! do benchmark do CS2 (só leitura; a reversão do vídeo fica no cs2bench).
//! Contrato público NÃO deve mudar sem atualizar o frontend.

use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::backups::{BackupStore, recycle_bin};
use crate::cleanup::CleanupReport;
use crate::error::{AppError, AppResult};
use crate::util::registry::{Hive, RawRegValue, RegData, delete_value, read_original, read_value, write_value};
use crate::util::{ActionResult, backups_dir, blocking, is_elevated, require_admin, run_powershell_env};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePoint {
    pub sequence: u32,
    pub description: String,
    /// Data/hora já formatada no idioma atual (`format_wmi_datetime`).
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub name: String,
    pub size_bytes: u64,
    /// Segundos Unix.
    pub created_at: i64,
    /// Por que não pode ser apagado (`None` = pode).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<BackupLock>,
}

/// Por que o FreeBoost não apaga um backup.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BackupLock {
    /// Original que o "Reverter vídeo do CS2" usa.
    Revert,
    /// Ligado a uma operação pendente (benchmark ou `fps_max` a restaurar).
    Pending,
    /// Não deu para ler o que está em uso.
    Unknown,
    /// Nome que o FreeBoost não gera.
    Foreign,
}

/// Arquivo do jogo copiado pelo benchmark do CS2 antes de editar.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
// Todos são do CS2 hoje; o nome vira o código que a tela traduz ("cs2Video"...).
#[allow(clippy::enum_variant_names)]
pub enum GameBackupKind {
    /// Cópia do `cs2_video.txt` (configurações de vídeo).
    Cs2Video,
    /// Cópia do `cs2_machine_convars.vcfg` (o benchmark só mexe na linha `fps_max`).
    Cs2FpsMax,
    /// Cópia do `autoexec.cfg` feita antes de o FreeBoost mudar o bloco dele.
    Cs2Autoexec,
}

/// Backup do benchmark do CS2 em `backups\cs2bench`. Só listado (e a pasta aberta): a Restauração não
/// devolve arquivo de jogo; a reversão do vídeo é o "Reverter vídeo do CS2" da tela Counter-Strike 2.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameBackupFile {
    pub name: String,
    pub kind: GameBackupKind,
    pub size_bytes: u64,
    /// Segundos Unix.
    pub created_at: i64,
    /// É o backup original que o "Reverter vídeo do CS2" usa.
    pub used_by_revert: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<BackupLock>,
}

/// Pasta de backups que a tela pode abrir no Explorer (nunca um caminho vindo do frontend).
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BackupFolder {
    /// `backups` (os .reg do Deep Scan e da desinstalação completa).
    Registry,
    /// `backups\cs2bench` (cópias dos arquivos do CS2).
    Cs2bench,
}

const SYSTEM_RESTORE_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";

/// Resultado de criar um ponto (mesmos campos de `ActionResult` + se a Proteção do Sistema está desligada,
/// para a UI oferecer seguir sem ponto ou abrir a configuração).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePointResult {
    pub ok: bool,
    pub message: String,
    pub protection_off: bool,
}

#[tauri::command]
pub async fn restore_create_point(description: String) -> AppResult<RestorePointResult> {
    require_admin()?;
    blocking(move || {
        Ok(match create_point_outcome(&description)? {
            PointOutcome::Created(message) => RestorePointResult {
                ok: true,
                message,
                protection_off: false,
            },
            PointOutcome::ProtectionOff(message) => RestorePointResult {
                ok: false,
                message,
                protection_off: true,
            },
            PointOutcome::Failed(message) => RestorePointResult {
                ok: false,
                message,
                protection_off: false,
            },
        })
    })
    .await
}

/// Abre Propriedades do Sistema > Proteção do Sistema (onde o usuário liga a proteção da unidade).
#[tauri::command]
pub async fn restore_open_protection_settings() -> AppResult<()> {
    // Exige elevação: ShellExecute dispara o UAC se preciso.
    blocking(|| {
        crate::system::shell_execute("open", "SystemPropertiesProtection.exe")
            .map_err(|e| e.into_app(|code| t!("restore.openProtectionFailed", code = code).into_owned()))
    })
    .await
}

#[tauri::command]
pub async fn restore_list_points() -> AppResult<Vec<RestorePoint>> {
    if !is_elevated() {
        // Get-ComputerRestorePoint exige administrador.
        return Ok(Vec::new());
    }
    blocking(list_points).await
}

/// Abre o assistente de Restauração do Sistema do Windows (rstrui.exe).
#[tauri::command]
pub async fn restore_open_system_ui() -> AppResult<()> {
    // rstrui.exe exige elevação: ShellExecute dispara o UAC se preciso (CreateProcess falharia).
    blocking(|| {
        crate::system::shell_execute("open", "rstrui.exe")
            .map_err(|e| e.into_app(|code| t!("restore.openSystemRestoreFailed", code = code).into_owned()))
    })
    .await
}

/// Lista os arquivos .reg em `%LOCALAPPDATA%\FreeBoost\backups`.
#[tauri::command]
pub async fn restore_list_backups() -> AppResult<Vec<BackupFile>> {
    blocking(|| Ok(BackupStore::system().registry_backups()?)).await
}

/// Lista os backups do benchmark do CS2 (`%LOCALAPPDATA%\FreeBoost\backups\cs2bench`). Só leitura.
#[tauri::command]
pub async fn restore_list_game_backups() -> AppResult<Vec<GameBackupFile>> {
    blocking(|| Ok(BackupStore::system().game_backups(false)?)).await
}

/// Manda para a Lixeira backups do próprio FreeBoost, pelo nome (a pasta é relida aqui).
#[tauri::command]
pub async fn restore_delete_backups(folder: BackupFolder, names: Vec<String>) -> AppResult<CleanupReport> {
    blocking(move || {
        // Segura as operações do benchmark enquanto confere e apaga.
        let guard = crate::cs2bench::hold_backups();
        let mut report = CleanupReport::default();
        BackupStore::system().delete(folder, &names, guard.is_none(), &mut recycle_bin, &mut report);
        Ok(report)
    })
    .await
}

/// Abre uma pasta de backups do FreeBoost no Explorer.
#[tauri::command]
pub async fn restore_open_backups_folder(folder: BackupFolder) -> AppResult<()> {
    blocking(move || {
        let dir = match folder {
            BackupFolder::Registry => backups_dir(),
            BackupFolder::Cs2bench => crate::cs2bench::backup_dir(),
        };
        crate::system::shell_execute("open", &dir.to_string_lossy()).map_err(|e| {
            e.into_app(|code| t!("restore.openFolderFailed", code = code, path = dir.display()).into_owned())
        })
    })
    .await
}

/// Importa um backup .reg pelo nome (nunca aceitar caminho completo do frontend).
#[tauri::command]
pub async fn restore_import_backup(name: String) -> AppResult<ActionResult> {
    blocking(move || import_backup(&name)).await
}

// ---------------------------------------------------------------------------
// Pontos de restauração
// ---------------------------------------------------------------------------

/// Descrição final: "FreeBoost - <texto>", sem caracteres de controle, tamanho limitado.
fn build_description(user: &str) -> String {
    let clean: String = user
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clean: String = clean.chars().take(200).collect();
    if clean.is_empty() {
        format!("FreeBoost - {}", t!("restore.defaultPointDescription"))
    } else {
        format!("FreeBoost - {clean}")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CheckpointOutcome {
    before: Option<f64>,
    after: Option<f64>,
    error: Option<String>,
}

const FREQUENCY_VALUE: &str = "SystemRestorePointCreationFrequency";
/// Política "Desativar a Restauração do Sistema" (`DisableSR=1`).
const SYSTEM_RESTORE_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore";
/// Variável de ambiente com a descrição do ponto (nunca interpolada no script do PowerShell).
const DESC_ENV: &str = "FREEBOOST_RESTORE_DESCRIPTION";

/// O FreeBoost nunca liga a Proteção do Sistema sozinho (ela reserva espaço em disco): avisa e a UI
/// oferece seguir sem ponto ou abrir a configuração.
fn protection_off_msg() -> String {
    t!("restore.protectionOff").into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PointOutcome {
    Created(String),
    ProtectionOff(String),
    Failed(String),
}

/// Cria o ponto de restauração (também usado pelo benchmark do CS2 antes de aplicar o perfil).
pub(crate) fn create_point(user_description: &str) -> AppResult<ActionResult> {
    Ok(match create_point_outcome(user_description)? {
        PointOutcome::Created(m) => ActionResult::ok(m),
        PointOutcome::ProtectionOff(m) | PointOutcome::Failed(m) => ActionResult::fail(m),
    })
}

/// Proteção do Sistema desligada pela leitura do registro (`None` = não dá para afirmar).
fn protection_off_by_registry() -> Option<PointOutcome> {
    if matches!(
        read_value(Hive::Hklm, SYSTEM_RESTORE_POLICY, "DisableSR"),
        Ok(Some(RegData::Dword(1)))
    ) {
        // Também é "proteção desligada": a UI oferece seguir sem ponto (ou abrir a configuração).
        return Some(PointOutcome::ProtectionOff(t!("restore.disabledByPolicy").into_owned()));
    }
    // RPSessionInterval=0: Proteção do Sistema desligada em todas as unidades.
    matches!(
        read_value(Hive::Hklm, SYSTEM_RESTORE_KEY, "RPSessionInterval"),
        Ok(Some(RegData::Dword(0)))
    )
    .then(|| PointOutcome::ProtectionOff(protection_off_msg()))
}

/// Mensagem de "não dá para criar ponto de restauração" pela leitura do registro (só leitura), para
/// avisar ANTES de começar algo demorado (benchmark do CS2). `None` = não dá para afirmar.
pub(crate) fn protection_off_message() -> Option<String> {
    protection_off_by_registry().map(|o| match o {
        PointOutcome::Created(m) | PointOutcome::ProtectionOff(m) | PointOutcome::Failed(m) => m,
    })
}

pub(crate) fn create_point_outcome(user_description: &str) -> AppResult<PointOutcome> {
    if let Some(off) = protection_off_by_registry() {
        return Ok(off);
    }
    // Sem isso o Windows só permite 1 ponto a cada 24 h (e ignora em silêncio com um aviso).
    // Liberado só durante a criação: o valor original volta logo depois (inclusive em erro).
    let original = read_original(Hive::Hklm, SYSTEM_RESTORE_KEY, FREQUENCY_VALUE)?;
    write_value(Hive::Hklm, SYSTEM_RESTORE_KEY, FREQUENCY_VALUE, &RegData::Dword(0))?;
    let result = checkpoint(user_description);
    let restored = match &original {
        Some(v) => write_value(Hive::Hklm, SYSTEM_RESTORE_KEY, FREQUENCY_VALUE, v),
        None => delete_value(Hive::Hklm, SYSTEM_RESTORE_KEY, FREQUENCY_VALUE),
    };
    let result = result?;
    if let Err(e) = restored {
        let note = t!("restore.frequencyNotRestored", value = FREQUENCY_VALUE, error = e).into_owned();
        return Ok(match result {
            PointOutcome::Created(m) => PointOutcome::Created(m + &note),
            PointOutcome::ProtectionOff(m) => PointOutcome::ProtectionOff(m + &note),
            PointOutcome::Failed(m) => PointOutcome::Failed(m + &note),
        });
    }
    Ok(result)
}

/// Script do checkpoint. A descrição chega por variável de ambiente (`$env:...`), então nenhuma aspa
/// (nem as tipográficas ‘ ’ ‚ ‛, que o PowerShell também trata como aspas simples) quebra o script.
/// Não liga a Proteção do Sistema (sem `Enable-ComputerRestore`).
fn checkpoint_script() -> String {
    format!(
        r#"$before = (Get-ComputerRestorePoint -ErrorAction SilentlyContinue | Measure-Object -Property SequenceNumber -Maximum).Maximum
$err = $null
try {{ Checkpoint-Computer -Description $env:{DESC_ENV} -RestorePointType MODIFY_SETTINGS -WarningAction SilentlyContinue -ErrorAction Stop }} catch {{ $err = $_.Exception.Message }}
$after = (Get-ComputerRestorePoint -ErrorAction SilentlyContinue | Measure-Object -Property SequenceNumber -Maximum).Maximum
[pscustomobject]@{{ Before = $before; After = $after; Error = $err }} | ConvertTo-Json -Compress"#
    )
}

fn checkpoint(user_description: &str) -> AppResult<PointOutcome> {
    let desc = build_description(user_description);
    let out = run_powershell_env(&checkpoint_script(), &[(DESC_ENV, &desc)])?;
    let outcome: CheckpointOutcome = serde_json::from_str(out.trim())
        .map_err(|e| AppError::Msg(t!("restore.unexpectedPowershell", error = e).into_owned()))?;

    let created = match (outcome.before, outcome.after) {
        (Some(b), Some(a)) => a > b,
        (None, Some(_)) => true,
        _ => false,
    };
    if created {
        return Ok(PointOutcome::Created(desc));
    }
    Ok(explain_checkpoint_error(&outcome.error.unwrap_or_default()))
}

fn explain_checkpoint_error(err: &str) -> PointOutcome {
    let e = err.to_lowercase();
    if e.contains("disabled")
        || e.contains("desativad")
        || e.contains("desabilitad")
        || e.contains("desligad")
        || e.contains("0x80042306")
        || e.contains("turned off")
    {
        PointOutcome::ProtectionOff(protection_off_msg())
    } else if err.trim().is_empty() {
        PointOutcome::Failed(t!("restore.pointNotCreated").into_owned())
    } else {
        PointOutcome::Failed(t!("restore.pointFailed", error = err.trim()).into_owned())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawRestorePoint {
    sequence_number: u32,
    description: Option<String>,
    creation_time: Option<String>,
}

fn list_points() -> AppResult<Vec<RestorePoint>> {
    let raw: Vec<RawRestorePoint> = crate::util::run_powershell_json(
        "Get-ComputerRestorePoint -ErrorAction SilentlyContinue | \
         Select-Object SequenceNumber, Description, CreationTime | ConvertTo-Json -Compress",
    )?;
    let locale = rust_i18n::locale();
    let mut points: Vec<RestorePoint> = raw
        .into_iter()
        .map(|r| RestorePoint {
            sequence: r.sequence_number,
            description: r.description.unwrap_or_default(),
            created_at: r
                .creation_time
                .as_deref()
                .and_then(|s| format_wmi_datetime(s, &locale))
                .unwrap_or_default(),
        })
        .collect();
    points.sort_by_key(|p| std::cmp::Reverse(p.sequence));
    Ok(points)
}

/// WMI datetime `yyyyMMddHHmmss.ffffff+zzz` (hora local já embutida) no formato do idioma:
/// pt-BR `dd/MM/yyyy HH:mm`; en `M/d/yyyy h:mm AM` (como o `en-US` do frontend).
fn format_wmi_datetime(s: &str, locale: &str) -> Option<String> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 12 || !b[..12].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let (y, mo, d, h, mi) = (&s[0..4], &s[4..6], &s[6..8], &s[8..10], &s[10..12]);
    let in_range = |v: &str, lo: u32, hi: u32| v.parse::<u32>().is_ok_and(|n| (lo..=hi).contains(&n));
    if !(in_range(mo, 1, 12) && in_range(d, 1, 31) && in_range(h, 0, 23) && in_range(mi, 0, 59)) {
        return None;
    }
    if locale == "pt-BR" {
        return Some(format!("{d}/{mo}/{y} {h}:{mi}"));
    }
    let num = |v: &str| v.parse::<u32>().unwrap_or(0);
    let hour = num(h);
    let period = if hour < 12 { "AM" } else { "PM" };
    let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
    Some(format!("{}/{}/{y} {hour12}:{mi} {period}", num(mo), num(d)))
}

// ---------------------------------------------------------------------------
// Backups .reg
// ---------------------------------------------------------------------------

pub(crate) fn list_backups_in(dir: &std::path::Path) -> std::io::Result<Vec<BackupFile>> {
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(e) => return Err(e),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_reg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("reg"));
        let Ok(meta) = entry.metadata() else { continue };
        if !is_reg || !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let ours = crate::safety::is_generated_backup_name(&name, BackupFolder::Registry);
        files.push(BackupFile {
            locked: (!ours).then_some(BackupLock::Foreign),
            name,
            size_bytes: meta.len(),
            created_at: created_secs(&meta),
        });
    }
    files.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    Ok(files)
}

/// Criação (ou, sem ela, modificação) em segundos Unix; 0 se o sistema não informar.
fn created_secs(meta: &std::fs::Metadata) -> i64 {
    meta.created()
        .or_else(|_| meta.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Backups do benchmark do CS2 (só listagem)
// ---------------------------------------------------------------------------

/// Tipo do backup pelo nome gerado pelo benchmark (`<prefixo>-AAAAMMDD-HHMMSS.<ext>`). Outros arquivos
/// da pasta (temporários, nomes estranhos) ficam de fora.
fn game_backup_kind(name: &str) -> Option<GameBackupKind> {
    let lower = name.to_ascii_lowercase();
    let matches = |prefix: &str, ext: &str| {
        lower
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
            .and_then(|rest| rest.strip_suffix(ext))
            .is_some_and(|stamp| !stamp.is_empty())
    };
    if !crate::cs2bench::is_simple_backup_name(name) {
        None
    } else if matches(crate::cs2bench::VIDEO_BACKUP_PREFIX, ".txt") {
        Some(GameBackupKind::Cs2Video)
    } else if matches(crate::cs2bench::CONVARS_BACKUP_PREFIX, ".vcfg") {
        Some(GameBackupKind::Cs2FpsMax)
    } else if matches(crate::cs2bench::autoexec::BACKUP_PREFIX, ".cfg") {
        Some(GameBackupKind::Cs2Autoexec)
    } else {
        None
    }
}

/// Backups do benchmark em `dir`, do mais novo para o mais antigo. Pasta ausente = lista vazia.
/// Quem está em uso é marcado por `backups::BackupStore::game_backups`.
pub(crate) fn list_game_backups_in(dir: &std::path::Path) -> std::io::Result<Vec<GameBackupFile>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut files: Vec<GameBackupFile> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = game_backup_kind(&name)?;
            let ours = crate::safety::is_generated_backup_name(&name, BackupFolder::Cs2bench);
            Some(GameBackupFile {
                used_by_revert: false,
                locked: (!ours).then_some(BackupLock::Foreign),
                kind,
                size_bytes: meta.len(),
                created_at: created_secs(&meta),
                name,
            })
        })
        .collect();
    // Os nomes têm o horário (AAAAMMDD-HHMMSS): desempata quando o sistema não informa a data.
    files.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    Ok(files)
}

/// Aceita só um nome de arquivo simples terminado em `.reg` (sem caminho nem "..").
fn validate_backup_name(name: &str) -> AppResult<()> {
    let bad = name.is_empty()
        || name.contains(['/', '\\', ':'])
        || name.contains("..")
        || name.chars().any(|c| c.is_control())
        || !name.to_ascii_lowercase().ends_with(".reg")
        || name.len() <= 4;
    if bad {
        Err(AppError::Msg(t!("restore.invalidBackupName", name = name).into_owned()))
    } else {
        Ok(())
    }
}

/// Decodifica um .reg (o `reg.exe export` grava UTF-16 LE com BOM).
fn decode_reg_file(bytes: &[u8]) -> Option<String> {
    if let Some(body) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (pairs, rest) = body.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        String::from_utf16(&units).ok()
    } else {
        std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .ok()
            .map(str::to_owned)
    }
}

pub(crate) struct RegSection {
    pub hive: Hive,
    pub key: String,
    pub values: Vec<(String, RawRegValue)>,
}

fn strip_newline(s: &str) -> Option<&str> {
    s.strip_prefix("\r\n").or_else(|| s.strip_prefix('\n'))
}

fn strip_line_end(s: &str) -> Option<&str> {
    if s.is_empty() {
        return Some(s);
    }
    strip_newline(s)
}

fn subkey_of(path: &str, root: &str) -> bool {
    let Some(head) = path.get(..root.len()) else {
        return false;
    };
    head.eq_ignore_ascii_case(root) && path[root.len()..].starts_with('\\')
}

// Aspas e barras são os únicos escapes de nomes e strings exportados pelo reg.exe; dentro de
// aspas, cada par CRLF gravado pelo reg.exe representa um LF (CR CR LF -> CR LF, CR isolado fica).
fn quoted(input: &str) -> Option<(String, &str)> {
    let mut chars = input.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((out, chars.as_str())),
            '\\' => match chars.next()? {
                c @ ('\\' | '"') => out.push(c),
                _ => return None,
            },
            '\r' if chars.as_str().starts_with('\n') => {
                chars.next();
                out.push('\n');
            }
            _ => out.push(c),
        }
    }
    None
}

fn reg_data(data: &str) -> Option<(RawRegValue, &str)> {
    use winreg::enums::{REG_BINARY, REG_DWORD, REG_SZ};

    if data.starts_with('"') {
        let (s, rest) = quoted(data)?;
        let rest = strip_line_end(rest)?;
        let bytes = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        return Some((
            RawRegValue {
                vtype: REG_SZ as u32,
                bytes,
            },
            rest,
        ));
    }
    if let Some(after_dword) = data.strip_prefix("dword:") {
        let (n, rest) = after_dword.split_at_checked(8)?;
        if !n.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let rest = strip_line_end(rest)?;
        let bytes = u32::from_str_radix(n, 16).ok()?.to_le_bytes().to_vec();
        return Some((
            RawRegValue {
                vtype: REG_DWORD as u32,
                bytes,
            },
            rest,
        ));
    }
    let (kind, mut rest) = data.split_once(':')?;
    let vtype = if kind == "hex" {
        REG_BINARY as u32
    } else {
        let raw = kind.strip_prefix("hex(")?.strip_suffix(')')?;
        if !(1..=8).contains(&raw.len()) || !raw.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(raw, 16).ok()?
    };
    let mut bytes = Vec::new();
    if let Some(after_line) = strip_line_end(rest) {
        return Some((RawRegValue { vtype, bytes }, after_line));
    }
    if let Some(after_slash) = rest.strip_prefix('\\') {
        rest = strip_newline(after_slash)?.trim_start_matches([' ', '\t']);
    }
    loop {
        let (pair, after_pair) = rest.split_at_checked(2)?;
        if !pair.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
        rest = after_pair;
        if let Some(after_line) = strip_line_end(rest) {
            return Some((RawRegValue { vtype, bytes }, after_line));
        }
        rest = rest.strip_prefix(',')?;
        if let Some(after_slash) = rest.strip_prefix('\\') {
            rest = strip_newline(after_slash)?.trim_start_matches([' ', '\t']);
        }
    }
}

/// Analisa a sintaxe `.reg` e valida segurança/exclusões e hierarquia de subchaves, separado da
/// allowlist dos grupos do Deep Scan para conferir o arquivo exportado antes de apagar.
pub(crate) fn parse_reg_backup(bytes: &[u8]) -> Option<Vec<RegSection>> {
    use crate::deepscan::registry::excluded;

    let text = decode_reg_file(bytes)?;
    if text.contains('\0') {
        return None;
    }
    let rest = text.strip_prefix("Windows Registry Editor Version 5.00")?;
    let mut rest = strip_newline(rest)?;
    let mut sections: Vec<RegSection> = Vec::new();
    while !rest.is_empty() {
        if let Some(after_blank) = strip_newline(rest) {
            rest = after_blank;
            continue;
        }
        if let Some(after_open) = rest.strip_prefix('[') {
            let line_end = after_open.find(['\r', '\n']).unwrap_or(after_open.len());
            let header = after_open[..line_end].strip_suffix(']')?;
            rest = strip_line_end(&after_open[line_end..])?;
            let (root, path) = header.split_once('\\')?;
            let hive = match root {
                "HKEY_CURRENT_USER" => Hive::Hkcu,
                "HKEY_LOCAL_MACHINE" => Hive::Hklm,
                _ => return None,
            };
            if path.split('\\').any(|p| matches!(p, "" | "." | "..")) || excluded(&[path]) {
                return None;
            }
            crate::safety::ensure_registry_allowed(path).ok()?;
            if let Some(first) = sections.first()
                && (first.hive != hive || !subkey_of(path, &first.key))
            {
                return None;
            }
            sections.push(RegSection {
                hive,
                key: path.to_owned(),
                values: Vec::new(),
            });
        } else {
            let section = sections.last_mut()?;
            let (name, after_name) = if let Some(after_at) = rest.strip_prefix('@') {
                (String::new(), after_at)
            } else {
                quoted(rest)?
            };
            if excluded(&[&name]) {
                return None;
            }
            let (value, after_val) = reg_data(after_name.strip_prefix('=')?)?;
            section.values.push((name, value));
            rest = after_val;
        }
    }
    (!sections.is_empty()).then_some(sections)
}

/// Confere com o mesmo parser da restauração se o `.reg` recém-exportado poderá ser restaurado.
pub(crate) fn ensure_backup_restorable(file: &std::path::Path, hive: Hive, key: &str, tree: bool) -> AppResult<()> {
    let bytes = std::fs::read(file)?;
    let ok = parse_reg_backup(&bytes).is_some_and(|sections| {
        let first = &sections[0];
        first.hive == hive
            && first.key.eq_ignore_ascii_case(key)
            && (tree || (sections.len() == 1 && !first.values.is_empty()))
            && allowed_class_sections(&sections)
    });
    if ok {
        Ok(())
    } else {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        Err(AppError::Msg(t!("restore.notARegBackup", name = name).into_owned()))
    }
}

/// Um arquivo do Deep Scan é uma árvore a partir de uma subchave permitida ou valores
/// de uma única base. Os exports antigos da base inteira também passam valor por valor.
pub(crate) fn checked_backup(bytes: &[u8]) -> Option<Vec<RegSection>> {
    use crate::deepscan::registry::{RegTarget, reg_groups};

    let sections = parse_reg_backup(bytes)?;
    let first = sections.first()?;
    let target = |value| RegTarget {
        hive: first.hive,
        key: first.key.clone(),
        value,
    };
    let allowed = reg_groups().iter().any(|group| {
        if group.values {
            sections.len() == 1
                && !first.values.is_empty()
                && first
                    .values
                    .iter()
                    .all(|(name, _)| group.allows(&target(Some(name.clone()))))
        } else {
            group.allows(&target(None))
        }
    });
    // Chave de configurações de um programa removida pela desinstalação completa.
    let allowed = allowed || crate::leftovers::is_restorable_key(first.hive, &first.key);
    (allowed && allowed_class_sections(&sections)).then_some(sections)
}

fn allowed_class_sections(sections: &[RegSection]) -> bool {
    let first = &sections[0];
    if first.hive != Hive::Hkcu || !crate::leftovers::classes::is_class_key(&first.key) {
        return true;
    }
    sections
        .iter()
        .all(|section| crate::leftovers::classes::backup_section_allowed(&first.key, &section.key, &section.values))
}

/// Aplicar somente os dados já validados em memória. Nunca reabrir o arquivo nem
/// deixar um segundo parser reinterpretar a sintaxe.
pub(crate) fn write_backup(sections: &[RegSection]) -> std::io::Result<()> {
    use crate::leftovers::classes;
    if sections
        .first()
        .is_some_and(|first| first.hive == Hive::Hkcu && classes::is_class_key(&first.key))
        && !sections.iter().all(|section| {
            classes::restore_destination_allowed(&section.key)
                && classes::restore_activator_allowed(&section.key, &section.values)
        })
    {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    for section in sections {
        #[cfg(test)]
        crate::safety::ensure_test_registry_sandbox(section.hive, &section.key)
            .map_err(|_| std::io::ErrorKind::PermissionDenied)?;
        let (key, _) = section
            .hive
            .root()
            .create_subkey_with_flags(&section.key, winreg::enums::KEY_SET_VALUE)?;
        for (name, value) in &section.values {
            crate::util::registry::write_raw_value(&key, name, value)?;
        }
    }
    Ok(())
}

fn import_backup(name: &str) -> AppResult<ActionResult> {
    validate_backup_name(name)?;
    let dir = backups_dir();
    let path = dir.join(name);
    if !path.is_file() {
        return Err(AppError::NotFound(format!("backup {name}")));
    }
    // Garante que o arquivo está mesmo dentro da pasta de backups.
    let path = path.canonicalize()?;
    if path.parent() != Some(dir.canonicalize()?.as_path()) {
        return Err(AppError::Msg(t!("restore.invalidBackupName", name = name).into_owned()));
    }

    let Some(keys) = checked_backup(&std::fs::read(&path)?) else {
        return Ok(ActionResult::fail(
            t!("restore.notARegBackup", name = name).into_owned(),
        ));
    };
    if keys.iter().any(|section| section.hive == Hive::Hklm) && !is_elevated() {
        return Err(AppError::NeedsAdmin);
    }
    match write_backup(&keys) {
        Ok(()) => Ok(ActionResult::ok(t!("restore.backupRestored", name = name).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(ActionResult::fail(
            t!("restore.importAccessDenied", name = name).into_owned(),
        )),
        Err(e) => Ok(ActionResult::fail(
            t!("restore.importFailed", name = name, error = e).into_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmi_datetime() {
        let pt = |s: &str| format_wmi_datetime(s, "pt-BR");
        let en = |s: &str| format_wmi_datetime(s, "en");
        assert_eq!(pt("20241004133015.123456-180").as_deref(), Some("04/10/2024 13:30"));
        assert_eq!(pt("202412312359").as_deref(), Some("31/12/2024 23:59"));
        assert_eq!(en("20241004133015.123456-180").as_deref(), Some("10/4/2024 1:30 PM"));
        assert_eq!(en("202412310005").as_deref(), Some("12/31/2024 12:05 AM"));
        assert_eq!(en("202412311200").as_deref(), Some("12/31/2024 12:00 PM"));
        for bad in ["2024", "20241304133015.000000+000", "abcd1004133015"] {
            assert_eq!(pt(bad), None);
            assert_eq!(en(bad), None);
        }
    }

    #[test]
    fn backup_names() {
        assert!(validate_backup_name("tweak-game-mode-20241004.reg").is_ok());
        assert!(validate_backup_name("X.REG").is_ok());
        assert!(validate_backup_name("../evil.reg").is_err());
        assert!(validate_backup_name("..reg").is_err());
        assert!(validate_backup_name(r"C:\Windows\x.reg").is_err());
        assert!(validate_backup_name("sub/x.reg").is_err());
        assert!(validate_backup_name("x.txt").is_err());
        assert!(validate_backup_name(".reg").is_err());
        assert!(validate_backup_name("").is_err());
    }

    #[test]
    fn description_escaping() {
        assert_eq!(build_description("Antes do 'tweak'"), "FreeBoost - Antes do 'tweak'");
        // Sem set_locale (testes) o idioma é en.
        assert_eq!(build_description("  \n "), "FreeBoost - Restore point");
        assert_eq!(build_description("a\r\nb"), "FreeBoost - a b");
        // A descrição vai por variável de ambiente: o script é fixo e nunca contém texto do usuário.
        let script = checkpoint_script();
        assert!(script.contains(&format!("-Description $env:{DESC_ENV}")), "{script}");
        assert!(!script.contains("FreeBoost - "));
        // Nem liga a Proteção do Sistema sozinho.
        assert!(!script.contains("Enable-ComputerRestore"));
    }

    /// Aspas retas e tipográficas (‘ ’ ‚ ‛ são aspas simples para o PowerShell) chegam intactas.
    #[test]
    fn description_survives_powershell_via_env() {
        let desc = build_description("Antes do ‘tweak’ ‚x‛ d'água \"y\" $env:PATH `n ; Get-Date");
        let out = run_powershell_env(&format!("Write-Output $env:{DESC_ENV}"), &[(DESC_ENV, &desc)]).unwrap();
        assert_eq!(out.trim(), desc);
    }

    /// A chave de um programa removida pela desinstalação completa volta pela Restauração.
    #[test]
    fn leftover_software_keys_can_be_restored() {
        let text = |key: &str| {
            format!("Windows Registry Editor Version 5.00\r\n\r\n[{key}]\r\n\r\n[{key}\\Settings]\r\n\"a\"=\"1\"\r\n")
        };
        let ok = |key: &str| checked_backup(text(key).as_bytes()).is_some();
        assert!(ok(r"HKEY_CURRENT_USER\Software\Cool Tool"));
        assert!(ok(r"HKEY_LOCAL_MACHINE\SOFTWARE\Acme Labs\Cool Tool"));
        assert!(!ok(r"HKEY_CURRENT_USER\Software\Microsoft\Windows"));
        assert!(!ok(r"HKEY_CURRENT_USER\Software\Valve\Cool Tool"));
        assert!(!ok(r"HKEY_LOCAL_MACHINE\SYSTEM\Cool Tool"));
    }

    #[test]
    fn hardening_import_rejects_unknown_destinations_and_syntax() {
        let run = r"HKEY_CURRENT_USER\SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        let valid = format!("Windows Registry Editor Version 5.00\r\n\r\n[{run}]\r\n\"Example\"=\"x\"\r\n");
        assert!(checked_backup(valid.as_bytes()).is_some());
        for invalid in [
            valid.replace(run, r"HKEY_CURRENT_USER\Software\FreeBoostTest"),
            valid.replace("HKEY_CURRENT_USER", "HKEY_CLASSES_ROOT"),
            valid.replace("Run", "Uninstall"),
            valid.replace("Run", r"Run\Child"),
            valid.replace("Version 5.00", "Version 4.00"),
            valid.replace("Example", "Ex\0ample"),
        ] {
            assert!(checked_backup(invalid.as_bytes()).is_none(), "{invalid}");
        }
        for extra in [
            r"[HKEY_CURRENT_USER\Software\FreeBoostTest]",
            r#""Steam"="x""#,
            r#""Example"=-"#,
            r#""Example"=hex:0a,zz"#,
            r#""Bad"=hex():00"#,
            r#""Bad"=hex(g):00"#,
            r#""Bad"=hex(100000000):00"#,
            r#""Bad"=hex:\"#,
            r#""Bad"=hex:01,\"#,
            r#""Bad"="x" trailing"#,
            r#""Bad"=dword:01"#,
            "unknown",
            "[broken",
            "[-HKEY_CURRENT_USER\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run]",
        ] {
            assert!(
                checked_backup(format!("{valid}{extra}\r\n").as_bytes()).is_none(),
                "{extra}"
            );
        }
        // A proteção anti-cheat continua tratando `/` e barras repetidas como separadores.
        let uninstall = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for protected_or_malformed in [
            format!(r"{uninstall}\Valve/Steam"),
            format!(r"{uninstall}\App/esea"),
            format!(r"{uninstall}\\Example"),
            format!("{uninstall}\\Line1\nLine2"),
            format!("{uninstall}\\Line1\rLine2"),
        ] {
            let text = format!("Windows Registry Editor Version 5.00\r\n\r\n[{protected_or_malformed}]\r\n");
            assert!(checked_backup(text.as_bytes()).is_none(), "{protected_or_malformed}");
        }
    }

    #[test]
    fn reg_parser_accepts_legal_reg_export_edge_cases() {
        let uninstall = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for subkey in ["Tool [x64]", "[Bracketed]", "Open [", "Close ]", "App I/O"] {
            let root = format!(r"{uninstall}\{subkey}");
            let text = format!(
                "Windows Registry Editor Version 5.00\r\n\r\n[{root}]\r\n\
                \"Notes\"=\"Line 1 \\\"q\\\" \\\\dir\\\\\r\r\nLine 2\r\nLine 3\n\
                Line 4\r[NotASection]\r\n\\\"Fake\\\"=\\\"1\\\"\"\r\n\
                \"Multi\r\r\nLine\r\nBare\nCr\r\\\"q\\\"\"=\"ok\"\r\n\
                \"Custom\"=hex(100):0a,0b\r\n\
                \"Vendor\"=hex(ffff0001):\\\r\n  de,ad,\\\r\n  be,ef\r\n\r\n\
                [{root}\\Child [a/b] ] []\r\n\
                @=\"\"\r\n"
            );
            let parsed = checked_backup(text.as_bytes()).unwrap_or_else(|| panic!("{subkey}"));
            assert_eq!(parsed.len(), 2);
            let expected_key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{subkey}");
            assert_eq!(parsed[0].key, expected_key);
            assert_eq!(parsed[1].key, format!(r"{expected_key}\Child [a/b] ] ["));

            let expected_sz = "Line 1 \"q\" \\dir\\\r\nLine 2\nLine 3\nLine 4\r[NotASection]\n\"Fake\"=\"1\"";
            let expected_bytes: Vec<u8> = expected_sz
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            assert_eq!(parsed[0].values[0].0, "Notes");
            assert_eq!(parsed[0].values[0].1.vtype, winreg::enums::REG_SZ as u32);
            assert_eq!(parsed[0].values[0].1.bytes, expected_bytes);
            assert_eq!(parsed[0].values[1].0, "Multi\r\nLine\nBare\nCr\r\"q\"");
            assert_eq!(parsed[0].values[2].1.vtype, 0x100);
            assert_eq!(parsed[0].values[2].1.bytes, vec![0x0a, 0x0b]);
            assert_eq!(parsed[0].values[3].1.vtype, 0xffff_0001);
            assert_eq!(parsed[0].values[3].1.bytes, vec![0xde, 0xad, 0xbe, 0xef]);
        }
    }

    #[test]
    fn legacy_deep_scan_exports_cover_every_group() {
        for group in crate::deepscan::registry::reg_groups() {
            for &(hive, base) in group.bases {
                let root = if hive == Hive::Hklm {
                    "HKEY_LOCAL_MACHINE"
                } else {
                    "HKEY_CURRENT_USER"
                };
                let path = if group.values {
                    base.to_string()
                } else {
                    format!(r"{base}\Example")
                };
                let text = format!(
                    "Windows Registry Editor Version 5.00\r\n\r\n[{root}\\{path}]\r\n\"First\"=\"x\"\r\n\"Second\"=hex:01,02\r\n"
                );
                let keys = checked_backup(text.as_bytes()).unwrap_or_else(|| panic!("{path}"));
                assert_eq!(keys[0].values.len(), 2);
                assert_eq!(keys[0].hive, hive);
            }
        }
    }

    #[test]
    fn reg_parsing() {
        let root = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Example";
        let text = format!(
            "Windows Registry Editor Version 5.00\r\n\r\n[{root}]\r\n\"A\"=dword:00000001\r\n\
            @=\"C:\\\\Example\"\r\n\r\n[{root}\\More]\r\n\"B\"=hex(2):41,00,\\\r\n  00,00\r\n"
        );
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let parsed = checked_backup(&bytes).unwrap();
        bytes.fill(0);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].hive, Hive::Hklm);
        assert_eq!(parsed[0].values[0].1.bytes.as_slice(), &1u32.to_le_bytes());
        assert_eq!(parsed[0].values[1].0, "");
        assert_eq!(parsed[1].values[0].1.vtype, winreg::enums::REG_EXPAND_SZ as u32);
        assert_eq!(parsed[1].values[0].1.bytes.as_slice(), &[65, 0, 0, 0]);
        assert!(checked_backup(&[0xff, 0xfe, 1]).is_none());
        assert!(checked_backup(text.replace("Uninstall", "Run").as_bytes()).is_none());
    }

    #[test]
    fn deep_scan_value_backup_round_trips_every_type() {
        use crate::deepscan::registry::value_backup;
        use winreg::enums::*;
        let run = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        let name = "Ç:\\\"Sample\"\r\nSecond\nLine";
        let data: Vec<u8> = (0..=255).collect();
        for vtype in [
            REG_NONE as u32,
            REG_SZ as u32,
            REG_EXPAND_SZ as u32,
            REG_BINARY as u32,
            REG_DWORD as u32,
            REG_DWORD_BIG_ENDIAN as u32,
            REG_LINK as u32,
            REG_MULTI_SZ as u32,
            REG_RESOURCE_LIST as u32,
            REG_FULL_RESOURCE_DESCRIPTOR as u32,
            REG_RESOURCE_REQUIREMENTS_LIST as u32,
            REG_QWORD as u32,
            0x10,
            0xffff_0001,
        ] {
            let bytes = value_backup(Hive::Hkcu, run, [name, "Empty"], |n| {
                Ok(RawRegValue {
                    vtype,
                    bytes: if n == name { data.clone() } else { vec![] },
                })
            })
            .unwrap();
            let parsed = checked_backup(&bytes).unwrap();
            assert_eq!(parsed.len(), 1);
            let values = &parsed[0].values;
            assert_eq!(values.len(), 2);
            assert_eq!(values[0].0, name);
            assert_eq!(values[0].1.vtype, vtype);
            assert_eq!(values[0].1.bytes, data);
            assert!(values[1].1.bytes.is_empty());
        }
    }

    #[test]
    fn checkpoint_errors() {
        assert!(matches!(
            explain_checkpoint_error("System Restore is disabled"),
            PointOutcome::ProtectionOff(m) if m.starts_with("System Protection is off")
        ));
        assert!(matches!(
            explain_checkpoint_error(""),
            PointOutcome::Failed(m) if m.contains("System Protection")
        ));
        assert!(matches!(
            explain_checkpoint_error("Acesso negado"),
            PointOutcome::Failed(_)
        ));
        assert!(t!("restore.protectionOff", locale = "pt-BR").starts_with("A Proteção do Sistema está desligada"));
    }

    #[test]
    fn game_backup_kinds() {
        use GameBackupKind::{Cs2FpsMax, Cs2Video};
        assert_eq!(game_backup_kind("cs2_video-20261225-120000.txt"), Some(Cs2Video));
        assert_eq!(
            game_backup_kind("cs2_autoexec-20261228-120000-2.cfg"),
            Some(GameBackupKind::Cs2Autoexec)
        );
        assert_eq!(
            game_backup_kind("cs2_machine_convars-20261225-120000.vcfg"),
            Some(Cs2FpsMax)
        );
        assert_eq!(game_backup_kind("CS2_VIDEO-20261225-120000.TXT"), Some(Cs2Video));
        for other in [
            "cs2_video.txt",
            "cs2_video-.txt",
            "cs2_video-20261225-120000.vcfg",
            "cs2_machine_convars-20261225-120000.txt",
            "cs2_videox-20261225-120000.txt",
            "video-backup.json",
            "tweak-x.reg",
            "..\\cs2_video-1.txt",
            "",
        ] {
            assert_eq!(game_backup_kind(other), None, "{other}");
        }
    }

    #[test]
    fn lists_game_backups_newest_first() {
        let temp = crate::cleanup::fsutil::tests::TempDir::new("gamebackups");
        let dir = temp.join("cs2bench");
        // Pasta ainda não criada: lista vazia, sem erro.
        assert!(list_game_backups_in(&dir).unwrap().is_empty());
        std::fs::create_dir_all(dir.join("cs2_video-20261201-120000.txt")).unwrap(); // pasta: ignorada
        std::fs::write(dir.join("cs2_video-20261202-120000.txt"), "abc").unwrap();
        std::fs::write(dir.join("cs2_machine_convars-20261203-120000.vcfg"), "abcdef").unwrap();
        std::fs::write(dir.join("lixo.tmp"), "x").unwrap();

        let list = list_game_backups_in(&dir).unwrap();

        assert_eq!(list.len(), 2, "{list:?}");
        let video = list.iter().find(|b| b.kind == GameBackupKind::Cs2Video).unwrap();
        assert_eq!(video.size_bytes, 3);
        assert!(!video.used_by_revert, "quem marca é o BackupStore");
        let convars = list.iter().find(|b| b.kind == GameBackupKind::Cs2FpsMax).unwrap();
        assert_eq!(convars.size_bytes, 6);
        assert!(!convars.used_by_revert);
        assert!(list[0].created_at >= list[1].created_at);

        let json = serde_json::to_value(video).unwrap();
        assert_eq!(json["kind"], "cs2Video");
        assert_eq!(json["usedByRevert"], false);
        assert_eq!(json["sizeBytes"], 3);
        assert_eq!(serde_json::to_value(GameBackupKind::Cs2FpsMax).unwrap(), "cs2FpsMax");
        assert_eq!(
            serde_json::from_str::<BackupFolder>("\"cs2bench\"").unwrap(),
            BackupFolder::Cs2bench
        );
        assert_eq!(
            serde_json::from_str::<BackupFolder>("\"registry\"").unwrap(),
            BackupFolder::Registry
        );
        assert!(serde_json::from_str::<BackupFolder>("\"C:\\\\Windows\"").is_err());
    }

    #[test]
    #[ignore]
    fn live_list_backups() {
        println!("{:#?}", list_backups_in(&crate::util::backups_dir()).unwrap());
    }
}
