//! Grupos de registro do Deep Scan: entradas órfãs que apontam para arquivos/pastas
//! que não existem mais. Tudo é só leitura até a limpeza, que faz backup .reg antes.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use winreg::RegKey;
use winreg::enums::KEY_READ;

use rust_i18n::t;

use super::{RegReason, RegReasonCode};
use crate::cleanup::CleanupReport;
use crate::cleanup::sources::win_dir;
use crate::error::AppError;
use crate::safety;
use crate::util::registry::{self as reg, Hive};
use crate::util::{FILETIME_UNIX_DIFF_SECS, expand_env, is_drive_abs};

#[cfg(test)]
use crate::util::registry::UNINSTALL;
pub(crate) use crate::util::registry::open;
use crate::util::registry::{RUN, RUN_WOW, UNINSTALL_BASES};
const MUICACHE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
pub(crate) const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
pub(crate) const APP_PATHS_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths";
pub(crate) const SHARED_DLLS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs";
pub(crate) const SHARED_DLLS_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\SharedDLLs";

/// Separador entre chave e valor no caminho exibido (`HKCU\...\Run → Nome`).
pub(crate) const VALUE_SEP: &str = " → ";

/// Qualquer coisa que mencione anti-cheat, Steam ou jogos fica de fora (além de `safety.rs`).
const GAME_FRAGMENTS: &[&str] = &[
    "steam",
    "valve",
    "faceit",
    "gamersclub",
    "gamers club",
    "gcsecure",
    "vanguard",
    "riot",
    "easyanticheat",
    "easy anti-cheat",
    "battleye",
    "esea",
    "punkbuster",
    "counter-strike",
    "cs2",
    "csgo",
    "epic games",
    "epicgames",
    "battle.net",
    "blizzard",
    "ubisoft",
    "ea app",
    "electronic arts",
    "origin",
    "rockstar",
    "gog galaxy",
    "xbox",
    "gaming",
    "\\games\\",
];

/// Item de registro encontrado.
#[derive(Debug, Clone)]
pub(crate) struct RegFinding {
    pub hive: Hive,
    pub key: String,
    /// `Some` = apagar só este valor; `None` = apagar a chave inteira.
    pub value: Option<String>,
    pub reason: RegReason,
    pub modified: Option<i64>,
}

/// Motivo sem nome de programa.
fn reason(code: RegReasonCode, path: impl Into<String>) -> RegReason {
    RegReason {
        code,
        path: path.into(),
        program: None,
    }
}

impl RegFinding {
    pub(crate) fn display(&self) -> String {
        display(self.hive, &self.key, self.value.as_deref())
    }
}

pub(crate) fn display(hive: Hive, key: &str, value: Option<&str>) -> String {
    match value {
        Some(v) => format!("{}\\{}{VALUE_SEP}{}", hive.short(), key, v),
        None => format!("{}\\{}", hive.short(), key),
    }
}

/// Alvo de exclusão reconstruído a partir do caminho exibido (vindo de `state.last`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegTarget {
    pub hive: Hive,
    pub key: String,
    pub value: Option<String>,
}

pub(crate) fn parse_display(s: &str, is_value: bool) -> Option<RegTarget> {
    let (hive_s, rest) = s.split_once('\\')?;
    let hive = match hive_s {
        "HKLM" => Hive::Hklm,
        "HKCU" => Hive::Hkcu,
        _ => return None,
    };
    if is_value {
        let (key, value) = rest.split_once(VALUE_SEP)?;
        Some(RegTarget {
            hive,
            key: key.to_string(),
            value: Some(value.to_string()),
        })
    } else {
        (!rest.is_empty() && !rest.contains(VALUE_SEP)).then(|| RegTarget {
            hive,
            key: rest.to_string(),
            value: None,
        })
    }
}

/// Entradas de desinstalação cujos arquivos sumiram todos (caminhos no formato de `display`).
pub(crate) fn dead_uninstall_entries() -> HashSet<String> {
    UNINSTALL_BASES
        .into_iter()
        .flat_map(|(hive, base)| scan_uninstall(hive, base))
        .map(|f| f.display())
        .collect()
}

type ScanFn = fn(Hive, &str) -> Vec<RegFinding>;

/// Definição de um grupo de registro. Nome e descrição ficam no frontend (`groups.<id>`), pelo `id`.
pub(crate) struct RegGroupDef {
    pub id: &'static str,
    /// `true` = itens são valores; `false` = itens são subchaves diretas das bases.
    pub values: bool,
    pub bases: &'static [(Hive, &'static str)],
    pub scan: ScanFn,
}

impl RegGroupDef {
    pub(crate) fn run_scan(&self) -> Vec<RegFinding> {
        let mut out: Vec<RegFinding> = self.bases.iter().flat_map(|(h, b)| (self.scan)(*h, b)).collect();
        out.sort_by_key(|f| f.display().to_lowercase());
        out
    }

    /// Defesa em profundidade: o alvo precisa estar exatamente onde este grupo procura.
    pub(crate) fn allows(&self, t: &RegTarget) -> bool {
        let key_l = t.key.to_ascii_lowercase();
        let in_base = self.bases.iter().any(|(h, b)| {
            let b_l = b.to_ascii_lowercase();
            *h == t.hive
                && if self.values {
                    t.value.is_some() && key_l == b_l
                } else {
                    t.value.is_none()
                        && key_l
                            .strip_prefix(&b_l)
                            .and_then(|r| r.strip_prefix('\\'))
                            .is_some_and(|sub| !sub.is_empty() && !sub.contains('\\'))
                }
        });
        in_base
            && !safety::is_protected_registry(&t.key)
            && !t.value.as_deref().is_some_and(safety::is_protected_registry)
            && !excluded(&[&t.key, t.value.as_deref().unwrap_or("")])
    }
}

pub(crate) fn reg_groups() -> Vec<RegGroupDef> {
    vec![
        RegGroupDef {
            id: "reg_uninstall",
            values: false,
            bases: &UNINSTALL_BASES,
            scan: scan_uninstall,
        },
        RegGroupDef {
            id: "reg_muicache",
            values: true,
            bases: &[(Hive::Hkcu, MUICACHE)],
            scan: scan_muicache,
        },
        RegGroupDef {
            id: "reg_run",
            values: true,
            bases: &[(Hive::Hkcu, RUN), (Hive::Hklm, RUN), (Hive::Hklm, RUN_WOW)],
            scan: scan_run,
        },
        RegGroupDef {
            id: "reg_app_paths",
            values: false,
            bases: &[
                (Hive::Hklm, APP_PATHS),
                (Hive::Hklm, APP_PATHS_WOW),
                (Hive::Hkcu, APP_PATHS),
            ],
            scan: scan_app_paths,
        },
        RegGroupDef {
            id: "reg_shared_dlls",
            values: true,
            bases: &[(Hive::Hklm, SHARED_DLLS), (Hive::Hklm, SHARED_DLLS_WOW)],
            scan: scan_shared_dlls,
        },
    ]
}

// ---------------------------------------------------------------------------
// Análise de caminhos
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathState {
    Missing,
    Present,
    /// Relativo, de rede, em unidade ausente, dentro do Windows ou sem permissão:
    /// nunca é tratado como órfão.
    Unknown,
}

pub(crate) fn excluded(texts: &[&str]) -> bool {
    texts.iter().any(|t| {
        let l = t.to_lowercase();
        safety::is_protected_path(&l)
            || safety::is_protected_registry(&l)
            || GAME_FRAGMENTS.iter().any(|f| l.contains(f))
    })
}

/// Extrai o executável de uma linha de comando (`"C:\x\a.exe" /s`, `C:\x\a.exe -b`).
pub(crate) fn exe_from_command(cmd: &str) -> Option<String> {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest
            .split('"')
            .next()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
    }
    let lower = c.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        return Some(c[..i + 4].to_string());
    }
    // Sem aspas e sem .exe: só aceita se não houver espaços (senão é ambíguo).
    (!c.is_empty() && !c.contains(' ')).then(|| c.to_string())
}

/// `"C:\x\app.exe",0` -> `C:\x\app.exe`.
pub(crate) fn strip_icon_index(icon: &str) -> String {
    let s = icon.trim().trim_matches('"');
    if let Some((head, tail)) = s.rsplit_once(',') {
        let t = tail.trim();
        let digits = t.strip_prefix('-').unwrap_or(t);
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            return head.trim().trim_matches('"').to_string();
        }
    }
    s.to_string()
}

fn state_of(expanded: &str) -> PathState {
    if !is_drive_abs(expanded) {
        return PathState::Unknown;
    }
    let lower = expanded.to_ascii_lowercase();
    let win = win_dir().to_string_lossy().to_ascii_lowercase();
    // Dentro do Windows há redirecionamento WOW64 (System32 x SysWOW64): não arriscar.
    if lower.starts_with(win.trim_end_matches('\\')) {
        return PathState::Unknown;
    }
    if fs::metadata(&expanded[..3]).is_err() {
        return PathState::Unknown;
    }
    match fs::symlink_metadata(expanded) {
        Ok(_) => PathState::Present,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => PathState::Missing,
        Err(_) => PathState::Unknown,
    }
}

/// Estado de um caminho vindo do registro (expande variáveis; para `%ProgramFiles%`
/// também testa a versão x86).
pub(crate) fn check_path(raw: &str) -> PathState {
    let raw = raw.trim().trim_matches('"').trim();
    if raw.is_empty() {
        return PathState::Unknown;
    }
    let mut candidates = vec![expand_env(raw)];
    let l = raw.to_ascii_lowercase();
    for (var, x86) in [
        ("%programfiles%", "ProgramFiles(x86)"),
        ("%commonprogramfiles%", "CommonProgramFiles(x86)"),
    ] {
        if let (Some(i), Ok(alt)) = (l.find(var), std::env::var(x86)) {
            let swapped = format!("{}{}{}", &raw[..i], alt, &raw[i + var.len()..]);
            candidates.push(expand_env(&swapped));
        }
    }
    let states: Vec<PathState> = candidates.iter().map(|c| state_of(c)).collect();
    if states.contains(&PathState::Present) {
        PathState::Present
    } else if states.iter().all(|s| *s == PathState::Missing) {
        PathState::Missing
    } else {
        PathState::Unknown
    }
}

fn key_modified(k: &RegKey) -> Option<i64> {
    let info = k.query_info().ok()?;
    let ft = &*info.last_write_time;
    let ticks = ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    if ticks == 0 {
        return None;
    }
    Some((ticks / 10_000_000) as i64 - FILETIME_UNIX_DIFF_SECS as i64)
}

pub(crate) fn string_values(k: &RegKey) -> Vec<(String, String)> {
    k.enum_values()
        .flatten()
        .filter_map(|(name, _)| k.get_value::<String, _>(&name).ok().map(|v| (name, v)))
        .collect()
}

// ---------------------------------------------------------------------------
// Scanners
// ---------------------------------------------------------------------------

/// Entrada de desinstalação é órfã só se TODOS os caminhos que ela cita faltarem com certeza
/// (nenhum presente, nenhum duvidoso). Devolve o primeiro caminho, para o motivo exibido.
fn orphan_evidence<'a>(refs: &'a [String], states: &[PathState]) -> Option<&'a String> {
    (!refs.is_empty() && states.iter().all(|s| *s == PathState::Missing)).then(|| &refs[0])
}

fn scan_uninstall(hive: Hive, base: &str) -> Vec<RegFinding> {
    let Some(root) = open(hive, base) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in root.enum_keys().flatten() {
        let key_path = format!("{base}\\{name}");
        if excluded(&[&key_path]) {
            continue;
        }
        let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else {
            continue;
        };
        let s = |n: &str| k.get_value::<String, _>(n).ok().filter(|v| !v.trim().is_empty());
        let dword = |n: &str| k.get_value::<u32, _>(n).ok();
        // Sem nome = invisível em "Programas e Recursos": não mexer.
        let Some(display_name) = s("DisplayName") else {
            continue;
        };
        if dword("WindowsInstaller") == Some(1) || dword("SystemComponent") == Some(1) {
            continue;
        }
        let all_text: Vec<String> = string_values(&k).into_iter().map(|(_, v)| v).collect();
        let texts: Vec<&str> = all_text.iter().map(String::as_str).collect();
        if excluded(&texts) {
            continue;
        }
        let uninstall = s("UninstallString");
        if uninstall
            .as_deref()
            .is_some_and(|u| u.to_ascii_lowercase().contains("msiexec"))
        {
            continue;
        }
        let mut refs: Vec<String> = Vec::new();
        if let Some(l) = s("InstallLocation") {
            refs.push(l);
        }
        if let Some(i) = s("DisplayIcon") {
            refs.push(strip_icon_index(&i));
        }
        if let Some(exe) = uninstall.as_deref().and_then(exe_from_command) {
            refs.push(exe);
        }
        let states: Vec<PathState> = refs.iter().map(|r| check_path(r)).collect();
        if let Some(path) = orphan_evidence(&refs, &states) {
            out.push(RegFinding {
                hive,
                key: key_path,
                value: None,
                reason: RegReason {
                    code: RegReasonCode::ProgramUninstalled,
                    path: path.clone(),
                    program: Some(display_name),
                },
                modified: key_modified(&k),
            });
        }
    }
    out
}

fn scan_muicache(hive: Hive, base: &str) -> Vec<RegFinding> {
    let Some(k) = open(hive, base) else {
        return Vec::new();
    };
    let modified = key_modified(&k);
    let mut out = Vec::new();
    for (name, _) in k.enum_values().flatten() {
        if name.starts_with('@') || !name.contains(":\\") || excluded(&[&name]) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let Some(i) = lower.find(".exe") else { continue };
        let exe = &name[..i + 4];
        if check_path(exe) == PathState::Missing {
            out.push(RegFinding {
                hive,
                key: base.to_string(),
                reason: reason(RegReasonCode::MissingExecutable, exe),
                value: Some(name),
                modified,
            });
        }
    }
    out
}

fn scan_run(hive: Hive, base: &str) -> Vec<RegFinding> {
    let Some(k) = open(hive, base) else {
        return Vec::new();
    };
    let modified = key_modified(&k);
    let mut out = Vec::new();
    for (name, data) in string_values(&k) {
        if name.is_empty() || excluded(&[&name, &data]) {
            continue;
        }
        let Some(exe) = exe_from_command(&expand_env(&data)) else {
            continue;
        };
        if check_path(&exe) == PathState::Missing {
            out.push(RegFinding {
                hive,
                key: base.to_string(),
                reason: reason(RegReasonCode::BrokenStartup, exe),
                value: Some(name),
                modified,
            });
        }
    }
    out
}

fn scan_app_paths(hive: Hive, base: &str) -> Vec<RegFinding> {
    let Some(root) = open(hive, base) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in root.enum_keys().flatten() {
        let key_path = format!("{base}\\{name}");
        let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else {
            continue;
        };
        let Ok(target) = k.get_value::<String, _>("") else {
            continue;
        };
        if excluded(&[&key_path, &target]) {
            continue;
        }
        if check_path(&target) == PathState::Missing {
            out.push(RegFinding {
                hive,
                key: key_path,
                value: None,
                reason: reason(RegReasonCode::MissingExecutable, target.trim_matches('"')),
                modified: key_modified(&k),
            });
        }
    }
    out
}

fn scan_shared_dlls(hive: Hive, base: &str) -> Vec<RegFinding> {
    let Some(k) = open(hive, base) else {
        return Vec::new();
    };
    let modified = key_modified(&k);
    let mut out = Vec::new();
    for (name, _) in k.enum_values().flatten() {
        if excluded(&[&name]) {
            continue;
        }
        if check_path(&name) == PathState::Missing {
            out.push(RegFinding {
                hive,
                key: base.to_string(),
                reason: reason(RegReasonCode::MissingSharedFile, name.as_str()),
                value: Some(name),
                modified,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Limpeza
// ---------------------------------------------------------------------------

fn exports_tree(items: &[&RegTarget]) -> bool {
    items.iter().any(|item| item.value.is_none())
}

/// O formato hex(tipo) conserva os bytes exatos, inclusive terminadores, em todos os tipos.
pub(crate) fn value_backup<'a>(
    hive: Hive,
    key: &str,
    names: impl IntoIterator<Item = &'a str>,
    mut read: impl FnMut(&str) -> std::io::Result<reg::RawRegValue>,
) -> std::io::Result<Vec<u8>> {
    use std::fmt::Write;

    if key.contains(['\0', '\r', '\n']) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let root = match hive {
        Hive::Hkcu => "HKEY_CURRENT_USER",
        Hive::Hklm => "HKEY_LOCAL_MACHINE",
        Hive::Hkcr => return Err(std::io::ErrorKind::InvalidInput.into()),
    };
    let mut text = format!("Windows Registry Editor Version 5.00\r\n\r\n[{root}\\{key}]\r\n");
    for name in names {
        if name.contains('\0') {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let raw = read(name)?;
        if name.is_empty() {
            text.push('@');
        } else {
            let escaped = name.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\r\n");
            write!(text, "\"{escaped}\"").unwrap();
        }
        if raw.vtype == winreg::enums::REG_BINARY as u32 {
            text.push_str("=hex:");
        } else {
            write!(text, "=hex({:x}):", raw.vtype).unwrap();
        }
        for (i, byte) in raw.bytes.iter().enumerate() {
            if i > 0 {
                text.push(',');
                if i % 24 == 0 {
                    text.push_str("\\\r\n  ");
                }
            }
            write!(text, "{byte:02x}").unwrap();
        }
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    Ok(std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect())
}

fn export_values(hive: Hive, key: &str, items: &[&RegTarget], file: &Path) -> std::io::Result<()> {
    use std::io::Write;

    let k = hive
        .root()
        .open_subkey_with_flags(key, winreg::enums::KEY_QUERY_VALUE)?;
    let names = items.iter().filter_map(|t| t.value.as_deref());
    let bytes = value_backup(hive, key, names, |name| reg::read_raw_value(&k, name))?;
    let mut output = fs::File::create_new(file)?;
    output.write_all(&bytes)?;
    output.sync_all()
}

/// Apaga os alvos (já validados por `RegGroupDef::allows`). Antes de qualquer
/// exclusão, exporta cada chave afetada para `backup_dir\deepscan-<ts>-<n>.reg`;
/// se o backup falhar, os itens daquela chave não são apagados.
pub(crate) fn delete_targets(targets: &[RegTarget], backup_dir: &Path, report: &mut CleanupReport) {
    delete_targets_checked(targets, backup_dir, report, |_| true);
}

pub(crate) fn delete_targets_checked(
    targets: &[RegTarget],
    backup_dir: &Path,
    report: &mut CleanupReport,
    mut still_allowed: impl FnMut(&RegTarget) -> bool,
) {
    // Faz um backup de cada vez para o Deep Scan e a desinstalação não usarem o mesmo nome de arquivo .reg.
    static BACKUP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _backup = BACKUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Agrupa por chave a exportar (para valores: a chave pai; para chaves: ela mesma).
    let mut by_key: BTreeMap<(String, String), Vec<&RegTarget>> = BTreeMap::new();
    let mut seen = HashSet::new();
    for t in targets {
        if !seen.insert(t.clone_key()) {
            continue;
        }
        by_key
            .entry((t.hive.short().to_string(), t.key.clone()))
            .or_default()
            .push(t);
    }
    let ts = crate::util::timestamp();
    let mut needs_admin = 0u64;
    for (n, ((_, key), items)) in by_key.into_iter().enumerate() {
        let hive = items[0].hive;
        if safety::ensure_registry_allowed(&key).is_err() {
            report.skipped_files += items.len() as u64;
            continue;
        }
        if !reg::key_exists(hive, &key) {
            continue;
        }
        // Sem permissão (HKLM sem administrador): nem cria o backup de algo que não vai ser apagado.
        if !can_modify(hive, &key, &items) {
            needs_admin += items.len() as u64;
            report.skipped_files += items.len() as u64;
            continue;
        }
        // Duas limpezas no mesmo segundo não podem gravar por cima do backup uma da outra.
        let Some(file) = (n + 1..)
            .map(|n| backup_dir.join(format!("deepscan-{ts}-{n}.reg")))
            .find(|f| !f.exists())
        else {
            continue;
        };
        let tree = exports_tree(&items);
        let backup = if tree {
            reg::export_key(hive, &key, &file)
        } else {
            export_values(hive, &key, &items, &file).map_err(AppError::Io)
        }
        .and_then(|()| crate::restore::ensure_backup_restorable(&file, hive, &key, tree));
        if let Err(e) = backup {
            let _ = fs::remove_file(&file);
            report.skipped_files += items.len() as u64;
            report
                .errors
                .push(t!("deepscan.backupFailed", key = display(hive, &key, None), error = e).into_owned());
            continue;
        }
        let mut removed_here = 0u64;
        for t in items {
            if !still_allowed(t) {
                report.skipped_files += 1;
                continue;
            }
            let res = match &t.value {
                Some(v) => reg::delete_value(hive, &key, v),
                None => reg::delete_key_tree(hive, &key),
            };
            match res {
                Ok(()) => {
                    report.deleted_files += 1;
                    removed_here += 1;
                }
                Err(AppError::NeedsAdmin) => {
                    needs_admin += 1;
                    report.skipped_files += 1;
                }
                Err(e) => {
                    report.skipped_files += 1;
                    report
                        .errors
                        .push(format!("{}: {e}", display(hive, &key, t.value.as_deref())));
                }
            }
        }
        if removed_here == 0 {
            // Nada mudou nessa chave: o backup não serve para nada.
            let _ = fs::remove_file(&file);
        }
    }
    if needs_admin > 0 {
        report.errors.push(needs_admin_message(needs_admin));
    }
}

fn needs_admin_message(count: u64) -> String {
    t!(
        crate::i18n::plural_key("deepscan.registryNeedsAdmin", count),
        count = count
    )
    .into_owned()
}

/// A chave abre com o acesso que a exclusão vai pedir (`KEY_SET_VALUE` para valores, `DELETE` para
/// a chave inteira)? Outros erros (ex.: a chave sumiu) ficam para a exclusão tratar.
fn can_modify(hive: Hive, key: &str, items: &[&RegTarget]) -> bool {
    let mut access = 0u32;
    if items.iter().any(|t| t.value.is_some()) {
        access |= winreg::enums::KEY_SET_VALUE;
    }
    if items.iter().any(|t| t.value.is_none()) {
        access |= winreg::enums::DELETE;
    }
    match hive.root().open_subkey_with_flags(key, access) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::PermissionDenied,
    }
}

impl RegTarget {
    fn clone_key(&self) -> (String, String, Option<String>) {
        (
            self.hive.short().to_string(),
            self.key.to_ascii_lowercase(),
            self.value.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_extraction() {
        assert_eq!(
            exe_from_command(r#""C:\Program Files\App\app.exe" --min"#).as_deref(),
            Some(r"C:\Program Files\App\app.exe")
        );
        assert_eq!(
            exe_from_command(r"C:\Program Files\App\app.EXE /background").as_deref(),
            Some(r"C:\Program Files\App\app.EXE")
        );
        assert_eq!(exe_from_command(r"C:\Program Files\App\run.bat x"), None);
        assert_eq!(
            exe_from_command(r"C:\tools\run.bat").as_deref(),
            Some(r"C:\tools\run.bat")
        );
        assert_eq!(strip_icon_index(r#""C:\x\app.exe",0"#), r"C:\x\app.exe");
        assert_eq!(strip_icon_index(r"C:\x\app.exe,-101"), r"C:\x\app.exe");
        assert_eq!(strip_icon_index(r"C:\x\a,b.ico"), r"C:\x\a,b.ico");
    }

    #[test]
    fn path_states() {
        let t = crate::cleanup::fsutil::tests::TempDir::new("regpath");
        let f = t.file("present.exe", 1);
        assert_eq!(check_path(&f.to_string_lossy()), PathState::Present);
        let missing = t.0.join("missing.exe");
        assert_eq!(check_path(&missing.to_string_lossy()), PathState::Missing);
        assert_eq!(check_path("rundll32.exe"), PathState::Unknown);
        assert_eq!(check_path(r"\\server\share\x.exe"), PathState::Unknown);
        let in_windows = win_dir().join(r"System32\definitely-not-here-fb.dll");
        assert_eq!(check_path(&in_windows.to_string_lossy()), PathState::Unknown);
    }

    #[test]
    fn display_roundtrip() {
        let d = display(Hive::Hkcu, RUN, Some("My App"));
        assert_eq!(d, format!(r"HKCU\{RUN} → My App"));
        let t = parse_display(&d, true).unwrap();
        assert_eq!(t.hive, Hive::Hkcu);
        assert_eq!(t.key, RUN);
        assert_eq!(t.value.as_deref(), Some("My App"));
        let k = display(Hive::Hklm, &format!(r"{UNINSTALL}\Foo"), None);
        let t = parse_display(&k, false).unwrap();
        assert_eq!(t.key, format!(r"{UNINSTALL}\Foo"));
        assert!(t.value.is_none());
        assert!(parse_display(r"HKCR\x", false).is_none());
        assert!(parse_display(&d, false).is_none());
    }

    #[test]
    fn allowlist_and_game_exclusion() {
        let groups = reg_groups();
        let g = |id: &str| groups.iter().find(|g| g.id == id).unwrap();
        let ok = RegTarget {
            hive: Hive::Hkcu,
            key: RUN.into(),
            value: Some("Foo".into()),
        };
        assert!(g("reg_run").allows(&ok));
        let steam = RegTarget {
            hive: Hive::Hkcu,
            key: RUN.into(),
            value: Some("Steam".into()),
        };
        assert!(!g("reg_run").allows(&steam));
        let other_key = RegTarget {
            hive: Hive::Hkcu,
            key: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies".into(),
            value: Some("x".into()),
        };
        assert!(!g("reg_run").allows(&other_key));
        let whole_base = RegTarget {
            hive: Hive::Hklm,
            key: UNINSTALL.into(),
            value: None,
        };
        assert!(!g("reg_uninstall").allows(&whole_base));
        let sub = RegTarget {
            hive: Hive::Hklm,
            key: format!(r"{UNINSTALL}\Foo"),
            value: None,
        };
        assert!(g("reg_uninstall").allows(&sub));
        let deep = RegTarget {
            hive: Hive::Hklm,
            key: format!(r"{UNINSTALL}\Foo\Bar"),
            value: None,
        };
        assert!(!g("reg_uninstall").allows(&deep));
        let faceit = RegTarget {
            hive: Hive::Hklm,
            key: format!(r"{UNINSTALL}\FACEIT AC"),
            value: None,
        };
        assert!(!g("reg_uninstall").allows(&faceit));
        let wrong_hive = RegTarget {
            hive: Hive::Hklm,
            key: MUICACHE.into(),
            value: Some("x".into()),
        };
        assert!(!g("reg_muicache").allows(&wrong_hive));
        assert!(excluded(&[r"D:\SteamLibrary\steamapps\common\x.exe"]));
        assert!(excluded(&[r"C:\Riot Games\VALORANT\live\VALORANT.exe"]));
    }

    #[test]
    fn needs_admin_message_plurals() {
        let pt = |n: u64| {
            t!(
                crate::i18n::plural_key("deepscan.registryNeedsAdmin", n),
                locale = "pt-BR",
                count = n
            )
        };
        assert!(pt(1).starts_with("1 item do registro exige administrador"), "{}", pt(1));
        assert!(
            pt(2).starts_with("2 itens do registro exigem administrador"),
            "{}",
            pt(2)
        );
    }

    #[test]
    fn uninstall_orphan_needs_every_path_missing() {
        let refs: Vec<String> = vec![r"C:\a".into(), r"C:\b\x.exe".into()];
        use PathState::*;
        assert_eq!(orphan_evidence(&refs, &[Missing, Missing]), Some(&refs[0]));
        assert_eq!(orphan_evidence(&refs, &[Missing, Unknown]), None);
        assert_eq!(orphan_evidence(&refs, &[Unknown, Missing]), None);
        assert_eq!(orphan_evidence(&refs, &[Missing, Present]), None);
        assert_eq!(orphan_evidence(&[], &[]), None);
    }

    /// Chave de teste própria em `HKCU\Software\FreeBoostTest\<único>`, apagada no Drop.
    struct TestKey {
        path: String,
    }

    impl TestKey {
        fn new(tag: &str) -> Self {
            let path = format!(
                r"Software\FreeBoostTest\{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let (k, _) = Hive::Hkcu.root().create_subkey(&path).unwrap();
            k.set_value("Manter", &"sim").unwrap();
            k.set_value("Apagar", &"x").unwrap();
            let (sub, _) = k.create_subkey("Sub").unwrap();
            sub.set_value("v", &1u32).unwrap();
            Self { path }
        }

        fn key(&self) -> RegKey {
            Hive::Hkcu.root().open_subkey(&self.path).unwrap()
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let root = Hive::Hkcu.root();
            let _ = root.delete_subkey_all(&self.path);
            // Só some se estiver vazia (outros testes podem estar usando).
            let _ = root.delete_subkey(r"Software\FreeBoostTest");
        }
    }

    #[test]
    fn hardening_only_key_deletions_export_a_tree() {
        let value = RegTarget {
            hive: Hive::Hkcu,
            key: RUN.into(),
            value: Some("Example".into()),
        };
        let key = RegTarget {
            hive: Hive::Hkcu,
            key: format!(r"{UNINSTALL}\Example"),
            value: None,
        };
        assert!(!exports_tree(&[&value]));
        assert!(exports_tree(&[&key]));
    }

    #[test]
    fn delete_targets_backs_up_then_deletes() {
        let tk = TestKey::new("ds-del");
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regbackup");
        let targets = vec![
            RegTarget {
                hive: Hive::Hkcu,
                key: tk.path.clone(),
                value: Some("Apagar".into()),
            },
            // Duplicado: conta uma vez só.
            RegTarget {
                hive: Hive::Hkcu,
                key: tk.path.clone(),
                value: Some("Apagar".into()),
            },
            RegTarget {
                hive: Hive::Hkcu,
                key: format!(r"{}\Sub", tk.path),
                value: None,
            },
        ];
        let mut report = CleanupReport::default();
        delete_targets(&targets, &dir.0, &mut report);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!((report.deleted_files, report.skipped_files), (2, 0));
        let k = tk.key();
        assert!(k.get_value::<String, _>("Apagar").is_err(), "valor apagado");
        assert_eq!(k.get_value::<String, _>("Manter").unwrap(), "sim");
        assert!(k.open_subkey("Sub").is_err(), "subchave apagada");
        // Um backup .reg por chave afetada, com o conteúdo de antes.
        let backups: Vec<_> = fs::read_dir(&dir.0).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(backups.len(), 2, "{backups:?}");
        let all: String = backups
            .iter()
            .map(|p| {
                let b = fs::read(p).unwrap();
                // reg.exe grava UTF-16 LE com BOM.
                let w: Vec<u16> = b[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                String::from_utf16_lossy(&w)
            })
            .collect();
        assert!(all.contains("\"Apagar\"=hex(1):78,00,00,00"), "{all}");
        assert!(!all.contains("Manter"), "{all}");
        assert!(all.contains("\"v\"=dword:00000001"), "{all}");
    }

    #[test]
    fn delete_targets_keeps_everything_if_backup_fails() {
        let tk = TestKey::new("ds-nobackup");
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regnobackup");
        // Pasta de backup que não existe: o reg.exe export falha.
        let missing = dir.0.join("nao").join("existe");
        let targets = vec![
            RegTarget {
                hive: Hive::Hkcu,
                key: tk.path.clone(),
                value: Some("Apagar".into()),
            },
            RegTarget {
                hive: Hive::Hkcu,
                key: format!(r"{}\Sub", tk.path),
                value: None,
            },
        ];
        let mut report = CleanupReport::default();
        delete_targets(&targets, &missing, &mut report);
        assert_eq!((report.deleted_files, report.skipped_files), (0, 2));
        assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
        let k = tk.key();
        assert_eq!(k.get_value::<String, _>("Apagar").unwrap(), "x");
        assert!(k.open_subkey("Sub").is_ok());
    }

    #[test]
    fn delete_targets_exports_and_restores_complex_key_tree() {
        let tk = TestKey::new("ds-complex");
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regcomplex");
        let target_path = format!(r"{}\Tool [x64]", tk.path);
        let (root, _) = Hive::Hkcu.root().create_subkey(&target_path).unwrap();
        root.set_value("", &r"C:\Tools\Tool [x64]\app.exe").unwrap();
        let multiline_sz = "Line 1 \"q\" \\dir\\\r\nLine 2\nLine 3\r[NotASection]\n\"Fake\"=\"1\"";
        root.set_value("Notes", &multiline_sz).unwrap();
        let multiline_name = "Multi\r\nLine\nName \"x\"\\y";
        root.set_value(multiline_name, &"val\n2").unwrap();
        let long_name = format!(r"C:\Program Files (x86)\Vendor [x64]\{}\helper.dll", "a".repeat(60));
        let expand = reg::RawRegValue {
            vtype: winreg::enums::REG_EXPAND_SZ as u32,
            bytes: vec![b'A', 0, b'B', 0, 0, 0],
        };
        reg::write_raw_value(&root, &long_name, &expand).unwrap();
        let custom = reg::RawRegValue {
            vtype: 0x100,
            bytes: (0u8..=80).collect(),
        };
        reg::write_raw_value(&root, "CustomType", &custom).unwrap();
        let (child, _) = root.create_subkey("Sub [a/b] ] [").unwrap();
        child.set_value("Flag", &0xdead_beefu32).unwrap();
        let _ = child.create_subkey("Empty / Sub").unwrap();
        drop((child, root));

        let target = RegTarget {
            hive: Hive::Hkcu,
            key: target_path.clone(),
            value: None,
        };
        let mut report = CleanupReport::default();
        delete_targets(&[target], &dir.0, &mut report);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!((report.deleted_files, report.skipped_files), (1, 0));
        assert!(!reg::key_exists(Hive::Hkcu, &target_path));

        let backups: Vec<_> = fs::read_dir(&dir.0).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(backups.len(), 1);
        let raw_backup = fs::read(&backups[0]).unwrap();
        let parsed = crate::restore::parse_reg_backup(&raw_backup).unwrap();
        crate::restore::write_backup(&parsed).unwrap();

        let restored = Hive::Hkcu.root().open_subkey(&target_path).unwrap();
        assert_eq!(
            restored.get_value::<String, _>("").unwrap(),
            r"C:\Tools\Tool [x64]\app.exe"
        );
        assert_eq!(restored.get_value::<String, _>("Notes").unwrap(), multiline_sz);
        assert_eq!(restored.get_value::<String, _>(multiline_name).unwrap(), "val\n2");
        assert_eq!(reg::read_raw_value(&restored, &long_name).unwrap(), expand);
        assert_eq!(reg::read_raw_value(&restored, "CustomType").unwrap(), custom);
        let restored_child = restored.open_subkey("Sub [a/b] ] [").unwrap();
        assert_eq!(restored_child.get_value::<u32, _>("Flag").unwrap(), 0xdead_beef);
        assert!(restored_child.open_subkey("Empty / Sub").is_ok());
    }

    #[test]
    fn delete_targets_skips_key_whose_backup_cannot_be_restored() {
        let tk = TestKey::new("ds-unrestorable");
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regunrestorable");
        let bad_path = format!(r"{}\Unrestorable", tk.path);
        let (bad, _) = Hive::Hkcu.root().create_subkey(&bad_path).unwrap();
        bad.set_value("Keep", &"intact").unwrap();
        // Nome de subchave com quebra de linha é aceito pelo registro, mas o cabeçalho `[...]` do .reg
        // não tem escape e não pode ser restaurado pelo parser.
        let (sub, _) = bad.create_subkey("Child\nBreak").unwrap();
        sub.set_value("ChildVal", &7u32).unwrap();
        drop((sub, bad));

        let probe = dir.0.join("probe.reg");
        reg::export_key(Hive::Hkcu, &bad_path, &probe).unwrap();
        let raw_probe = fs::read(&probe).unwrap();
        assert!(crate::restore::parse_reg_backup(&raw_probe).is_none());
        fs::remove_file(&probe).unwrap();

        let target = RegTarget {
            hive: Hive::Hkcu,
            key: bad_path.clone(),
            value: None,
        };
        let mut report = CleanupReport::default();
        delete_targets(&[target], &dir.0, &mut report);
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
        assert!(report.errors[0].starts_with("Backing up "), "{:?}", report.errors);
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none(), "sem backup");

        let kept = Hive::Hkcu.root().open_subkey(&bad_path).unwrap();
        assert_eq!(kept.get_value::<String, _>("Keep").unwrap(), "intact");
        let kept_sub = kept.open_subkey("Child\nBreak").unwrap();
        assert_eq!(kept_sub.get_value::<u32, _>("ChildVal").unwrap(), 7);
    }

    #[test]
    fn delete_targets_refuses_protected_keys() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regprot");
        let mut report = CleanupReport::default();
        let t = RegTarget {
            hive: Hive::Hkcu,
            key: r"Software\FreeBoostTest\FACEIT".into(),
            value: Some("x".into()),
        };
        delete_targets(&[t], &dir.0, &mut report);
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none(), "sem backup");
    }

    #[test]
    fn no_backup_without_permission() {
        let tk = TestKey::new("ds-perm");
        let own = RegTarget {
            hive: Hive::Hkcu,
            key: tk.path.clone(),
            value: Some("Apagar".into()),
        };
        assert!(can_modify(Hive::Hkcu, &tk.path, &[&own]));
        // Só sem administrador (nunca tenta mexer em HKLM quando o teste roda elevado).
        if crate::util::is_elevated() {
            return;
        }
        let hklm = RegTarget {
            hive: Hive::Hklm,
            key: RUN.into(),
            value: Some("FreeBoostNaoExiste".into()),
        };
        assert!(!can_modify(Hive::Hklm, RUN, &[&hklm]));
        let dir = crate::cleanup::fsutil::tests::TempDir::new("ds-regperm");
        let mut report = CleanupReport::default();
        delete_targets(&[hklm], &dir.0, &mut report);
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert_eq!(report.errors, vec![needs_admin_message(1)]);
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none(), "sem backup inútil");
    }

    /// Só leitura: roda os scanners no registro real e confere que nada protegido aparece.
    #[test]
    fn scanners_are_read_only_and_filtered() {
        for g in reg_groups() {
            for f in g.run_scan() {
                let t = RegTarget {
                    hive: f.hive,
                    key: f.key.clone(),
                    value: f.value.clone(),
                };
                assert!(g.allows(&t), "{}: {}", g.id, f.display());
                assert_eq!(parse_display(&f.display(), g.values), Some(t));
            }
        }
    }
}
