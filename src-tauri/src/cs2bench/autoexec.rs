//! `autoexec.cfg` do CS2 para executar a CFG do usuário (exceção aprovada pelo dono em 2026-12-28).
//!
//! - Só `<CS2>\game\csgo\cfg\autoexec.cfg`, por `safety::ensure_cs2_autoexec_edit_allowed`.
//! - Só o bloco marcado do FreeBoost muda; o resto do arquivo fica byte a byte, com backup antes.
//! - Só com o CS2 fechado (conferido no começo e de novo logo antes da troca/apagamento).
//! - A CFG do usuário só é lida, nunca alterada.
//! - A leitura do estado acontece quando a tela pede; nada de polling.

use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::Serialize;

use super::{RunGuard, fsio, locate, procs, state};
use crate::error::{AppError, AppResult};
use crate::safety;

/// Marcadores só em ASCII: não dependem da codificação do resto do arquivo.
const BEGIN: &str = "// FreeBoost: inicio";
const END: &str = "// FreeBoost: fim";
const BOM: &[u8] = b"\xEF\xBB\xBF";
/// Prefixo dos backups em `backups\cs2bench` (a Restauração lista por ele).
pub(crate) const BACKUP_PREFIX: &str = "cs2_autoexec";
/// Um cfg de verdade é pequeno: acima disso não mexemos.
const MAX_SIZE: u64 = 1024 * 1024;

// ---------------------------------------------------------------------------
// Nome e conteúdo dos cfgs (puro)
// ---------------------------------------------------------------------------

/// Nome da CFG sem o `.cfg`: letras, números, `_` e `-`, começando por letra ou número (até 60). Nada de
/// aspas, espaço, `;`, `+`, barra ou quebra de linha.
fn cfg_name(input: &str) -> Option<&str> {
    let name = match input.len().checked_sub(4).and_then(|i| input.split_at_checked(i)) {
        Some((stem, ext)) if ext.eq_ignore_ascii_case(".cfg") => stem,
        _ => input,
    };
    let ok = (1..=60).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    ok.then_some(name)
}

/// Mesma tokenização de `src/lib/cs2-cfg.ts`: linha ou `;` separam comandos, e aspas delimitam uma palavra.
fn commands(bytes: &[u8]) -> Vec<Vec<&[u8]>> {
    let mut out = Vec::new();
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    for line in bytes.split(|&c| matches!(c, b'\r' | b'\n')) {
        let mut words = Vec::new();
        let mut rest = line;
        while let Some((&c, tail)) = rest.split_first() {
            match c {
                0..=b' ' => rest = tail,
                b'/' if tail.starts_with(b"/") => break,
                b';' => {
                    if !words.is_empty() {
                        out.push(std::mem::take(&mut words));
                    }
                    rest = tail;
                }
                b'"' => {
                    let end = tail.iter().position(|&c| c == b'"').unwrap_or(tail.len());
                    words.push(&tail[..end]);
                    rest = tail.get(end + 1..).unwrap_or_default();
                }
                _ => {
                    let end = rest
                        .iter()
                        .enumerate()
                        .position(|(i, &c)| c <= b' ' || matches!(c, b';' | b'"') || rest[i..].starts_with(b"//"))
                        .unwrap_or(rest.len());
                    words.push(&rest[..end]);
                    rest = &rest[end..];
                }
            }
        }
        if !words.is_empty() {
            out.push(words);
        }
    }
    out
}

/// O cfg executa `name` direto (`exec name`, `exec "name.cfg"`, `execifexists name`).
fn executes(bytes: &[u8], name: &str) -> bool {
    commands(bytes).iter().any(|c| {
        (c[0].eq_ignore_ascii_case(b"exec") || c[0].eq_ignore_ascii_case(b"execifexists"))
            && c.get(1).is_some_and(|arg| {
                let mut arg = *arg;
                while let [b'/' | b'\\', rest @ ..] | [b'.', b'/' | b'\\', rest @ ..] = arg {
                    arg = rest;
                }
                let stem = match arg.len().checked_sub(4).and_then(|i| arg.split_at_checked(i)) {
                    Some((stem, ext)) if ext.eq_ignore_ascii_case(b".cfg") => stem,
                    _ => arg,
                };
                stem.eq_ignore_ascii_case(name.as_bytes())
            })
    })
}

fn has_unbindall(bytes: &[u8]) -> bool {
    commands(bytes).iter().any(|c| c[0].eq_ignore_ascii_case(b"unbindall"))
}

// ---------------------------------------------------------------------------
// Bloco do FreeBoost (puro, em bytes: o resto do arquivo pode estar em qualquer codificação)
// ---------------------------------------------------------------------------

struct Block {
    /// Do começo da linha do marcador inicial até o fim (com a quebra) da linha do marcador final.
    range: Range<usize>,
    /// Só o texto da linha do `exec`, sem a quebra.
    exec: Range<usize>,
    name: String,
}

enum Found {
    None,
    Block(Block),
    /// Marcadores soltos ou repetidos, ou o miolo não é mais o nosso `exec "nome"`.
    Damaged,
}

fn find_block(bytes: &[u8]) -> Found {
    let mut at = if bytes.starts_with(BOM) { BOM.len() } else { 0 };
    // (começo, fim do texto, fim com a quebra)
    let mut lines = Vec::new();
    while at < bytes.len() {
        let next = bytes[at..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| at + i + 1);
        let mut end = next;
        while end > at && matches!(bytes[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        lines.push((at, end, next));
        at = next;
    }
    let marked = |marker: &str| -> Vec<usize> {
        (0..lines.len())
            .filter(|&i| bytes[lines[i].0..lines[i].1].trim_ascii() == marker.as_bytes())
            .collect()
    };
    let (begins, ends) = (marked(BEGIN), marked(END));
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => Found::None,
        (&[b], &[e]) if e == b + 2 => {
            let (start, end, _) = lines[b + 1];
            let name = std::str::from_utf8(bytes[start..end].trim_ascii())
                .ok()
                .and_then(|l| l.strip_prefix("exec \"")?.strip_suffix('"'))
                .filter(|n| cfg_name(n) == Some(n));
            match name {
                Some(name) => Found::Block(Block {
                    range: lines[b].0..lines[e].2,
                    exec: start..end,
                    name: name.to_string(),
                }),
                None => Found::Damaged,
            }
        }
        _ => Found::Damaged,
    }
}

/// Acrescenta o bloco no fim. Se o arquivo não terminava em quebra de linha, o bloco também não termina:
/// é assim que o desfazer sabe devolver os bytes exatos.
fn add_block(old: &[u8], name: &str) -> Vec<u8> {
    let crlf = old.windows(2).any(|w| w == b"\r\n");
    let eol = if crlf || !old.contains(&b'\n') { "\r\n" } else { "\n" };
    let open_line = !old.is_empty() && old != BOM && !old.ends_with(b"\n");
    let mut out = old.to_vec();
    if open_line {
        out.extend_from_slice(eol.as_bytes());
    }
    let block = [BEGIN, &format!("exec \"{name}\""), END].join(eol);
    out.extend_from_slice(block.as_bytes());
    if !open_line {
        out.extend_from_slice(eol.as_bytes());
    }
    out
}

/// Troca só a linha do `exec`.
fn rename_block(old: &[u8], block: &Block, name: &str) -> Vec<u8> {
    let line = format!("exec \"{name}\"");
    [&old[..block.exec.start], line.as_bytes(), &old[block.exec.end..]].concat()
}

fn remove_block(old: &[u8], block: &Block) -> Vec<u8> {
    let Range { mut start, end } = block.range.clone();
    // Bloco no fim sem quebra: a quebra antes dele foi posta por nós.
    if end == old.len() && !old.ends_with(b"\n") && old[..start].ends_with(b"\n") {
        start -= 1;
        if old[..start].ends_with(b"\r") {
            start -= 1;
        }
    }
    [&old[..start], &old[end..]].concat()
}

/// Fora do bloco do FreeBoost, `old` e `new` são iguais byte a byte (usado pelo `safety.rs`).
pub(crate) fn only_block_changed(old: &[u8], new: &[u8]) -> bool {
    let outside = |bytes: &[u8]| match find_block(bytes) {
        Found::None => Some(bytes.to_vec()),
        Found::Block(b) => Some(remove_block(bytes, &b)),
        Found::Damaged => None,
    };
    outside(old).is_some_and(|o| outside(new) == Some(o))
}

// ---------------------------------------------------------------------------
// Estado e ações
// ---------------------------------------------------------------------------

/// Onde mexer (nos testes, só pastas temporárias).
struct Target {
    cs2_dir: PathBuf,
    backups: PathBuf,
    /// Lembra o `autoexec.cfg` que o FreeBoost criou (só esse pode ser apagado no desfazer).
    record: PathBuf,
}

impl Target {
    fn installed() -> Option<Self> {
        Some(Self {
            cs2_dir: locate::install_dir()?,
            backups: state::backup_dir(),
            record: state::dir().join("autoexec-created.txt"),
        })
    }

    fn autoexec(&self) -> PathBuf {
        safety::cs2_autoexec_path(&self.cs2_dir)
    }

    fn created_by_us(&self) -> bool {
        std::fs::read_to_string(&self.record).is_ok_and(|r| Path::new(&r) == self.autoexec())
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    #[default]
    Missing,
    Exists,
    /// Link, atalho, grande demais, UTF-16 ou ilegível: o FreeBoost não mexe.
    Unsupported,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoexecStatus {
    /// A pasta `game\csgo\cfg` do CS2 foi encontrada.
    installed: bool,
    /// `None` = nome vazio ou inválido.
    cfg_found: Option<bool>,
    cfg_runs_autoexec: bool,
    cfg_has_unbindall: bool,
    file: FileState,
    /// O autoexec já executa a CFG digitada.
    runs_cfg: bool,
    /// Nome no bloco do FreeBoost (`None` = sem bloco).
    block: Option<String>,
    block_damaged: bool,
    created_by_app: bool,
}

/// `None` = não existe. Erro = existe mas não dá para mexer (ou ler).
fn read_autoexec(target: &Target) -> AppResult<Option<Vec<u8>>> {
    let path = target.autoexec();
    let text = path.to_string_lossy();
    if !safety::cs2_autoexec_path_is_real(&target.cs2_dir, &text) {
        safety::ensure_cs2_autoexec_edit_allowed(&target.cs2_dir, &text, None, None)?;
    }
    let size = match std::fs::metadata(&path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let unsupported = || AppError::Msg(t!("cs2bench.autoexec.unsupported").into_owned());
    if size > MAX_SIZE {
        return Err(unsupported());
    }
    let bytes = std::fs::read(&path).map_err(failed)?;
    // UTF-16 (ou binário): acrescentar ASCII estragaria o arquivo.
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") || bytes.contains(&0) {
        return Err(unsupported());
    }
    Ok(Some(bytes))
}

fn failed(error: std::io::Error) -> AppError {
    AppError::Msg(t!("cs2bench.autoexec.failed", error = error).into_owned())
}

/// A CFG do usuário na pasta cfg (só leitura).
fn read_cfg(target: &Target, name: &str) -> Option<Vec<u8>> {
    let path = target.autoexec().with_file_name(format!("{name}.cfg"));
    let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_SIZE);
    small.then(|| std::fs::read(&path).ok()).flatten()
}

fn status_of(target: Option<&Target>, input: &str) -> AutoexecStatus {
    let Some(target) = target.filter(|t| t.autoexec().parent().is_some_and(Path::is_dir)) else {
        return AutoexecStatus::default();
    };
    let mut status = AutoexecStatus {
        installed: true,
        ..Default::default()
    };
    let name = cfg_name(input);
    if let Some(name) = name {
        let cfg = read_cfg(target, name);
        status.cfg_found = Some(cfg.is_some());
        if let Some(cfg) = cfg {
            status.cfg_runs_autoexec = executes(&cfg, "autoexec");
            status.cfg_has_unbindall = has_unbindall(&cfg);
        }
    }
    match read_autoexec(target) {
        Ok(None) => {}
        Ok(Some(bytes)) => {
            status.file = FileState::Exists;
            status.runs_cfg = name.is_some_and(|n| executes(&bytes, n));
            match find_block(&bytes) {
                Found::None => {}
                Found::Block(b) => {
                    status.block = Some(b.name);
                    status.created_by_app = target.created_by_us();
                }
                Found::Damaged => status.block_damaged = true,
            }
        }
        Err(_) => status.file = FileState::Unsupported,
    }
    status
}

/// Cópia exata do que estava lá, sem nunca sobrescrever um backup anterior.
fn backup(target: &Target, bytes: &[u8]) -> AppResult<()> {
    let stamp = crate::util::timestamp();
    for n in 1.. {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let path = target.backups.join(format!("{BACKUP_PREFIX}-{stamp}{suffix}.cfg"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut f) => {
                f.write_all(bytes).and_then(|()| f.sync_all()).map_err(failed)?;
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => {}
            Err(e) => return Err(failed(e)),
        }
    }
    Ok(())
}

/// Troca `old` por `new` (`None` = não existe). Antes: backup. Logo antes da troca/apagamento, de novo:
/// jogo fechado, caminho real, só o bloco mudando, arquivo igual ao lido e não somente leitura.
fn write(target: &Target, old: Option<&[u8]>, new: Option<&[u8]>) -> AppResult<()> {
    if new.is_some_and(|bytes| bytes.len() as u64 > MAX_SIZE) {
        return Err(AppError::Msg(t!("cs2bench.autoexec.resultTooLarge").into_owned()));
    }
    let path = target.autoexec();
    let text = path.to_string_lossy().into_owned();
    let check = || {
        safety::ensure_cs2_autoexec_edit_allowed(&target.cs2_dir, &text, old, new)?;
        if read_autoexec(target)?.as_deref() != old {
            return Err(AppError::Msg(t!("cs2bench.autoexec.changed").into_owned()));
        }
        if std::fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(AppError::Msg(t!("cs2bench.autoexec.readOnly").into_owned()));
        }
        // Por último, o mais perto possível da troca.
        procs::ensure_game_closed()
    };
    check()?;
    if let Some(old) = old {
        backup(target, old)?;
    }
    match (old, new) {
        (None, Some(new)) => fsio::atomic_create(&path, new, check),
        (Some(_), Some(new)) => fsio::atomic_replace(&path, new, check),
        (_, None) => {
            check()?;
            std::fs::remove_file(&path).map_err(failed)
        }
    }
}

/// Cria o `autoexec.cfg` (ou acrescenta/atualiza o nosso bloco) para executar a CFG `input`.
fn save_in(target: &Target, input: &str) -> AppResult<()> {
    procs::ensure_game_closed()?;
    let msg = |text: std::borrow::Cow<'_, str>| AppError::Msg(text.into_owned());
    let name = cfg_name(input).ok_or_else(|| msg(t!("cs2bench.autoexec.invalidName")))?;
    if name.eq_ignore_ascii_case("autoexec") {
        return Err(msg(t!("cs2bench.autoexec.selfName")));
    }
    if !target.autoexec().parent().is_some_and(Path::is_dir) {
        return Err(msg(t!("cs2bench.autoexec.notInstalled")));
    }
    let cfg = read_cfg(target, name).ok_or_else(|| msg(t!("cs2bench.autoexec.cfgMissing", name = name)))?;
    if executes(&cfg, "autoexec") {
        return Err(msg(t!("cs2bench.autoexec.loop", name = name)));
    }
    let old = read_autoexec(target)?;
    let new = match old.as_deref() {
        None => add_block(b"", name),
        Some(bytes) => match find_block(bytes) {
            Found::Damaged => return Err(msg(t!("cs2bench.autoexec.damaged"))),
            // Já executa a CFG: preserva o bloco atual e evita um segundo exec.
            _ if executes(bytes, name) => return Ok(()),
            Found::Block(b) => rename_block(bytes, &b, name),
            Found::None => add_block(bytes, name),
        },
    };
    write(target, old.as_deref(), Some(&new))?;
    // Atualizar o nosso bloco não muda quem criou o arquivo.
    match old.as_deref().map(find_block) {
        None => {
            if let Err(e) = std::fs::write(&target.record, target.autoexec().to_string_lossy().as_bytes()) {
                // Sem o registro, o desfazer deixa o arquivo vazio em vez de apagar.
                eprintln!("autoexec: não foi possível lembrar que o arquivo é nosso: {e}");
            }
        }
        Some(Found::None) => {
            let _ = std::fs::remove_file(&target.record);
        }
        Some(_) => {}
    }
    Ok(())
}

/// Tira só o nosso bloco; apaga o arquivo só se o FreeBoost o criou e não sobrou nada nele.
fn undo_in(target: &Target) -> AppResult<()> {
    procs::ensure_game_closed()?;
    let nothing = || AppError::Msg(t!("cs2bench.autoexec.nothingToUndo").into_owned());
    let old = read_autoexec(target)?.ok_or_else(nothing)?;
    let block = match find_block(&old) {
        Found::None => return Err(nothing()),
        Found::Damaged => return Err(AppError::Msg(t!("cs2bench.autoexec.damaged").into_owned())),
        Found::Block(b) => b,
    };
    let rest = remove_block(&old, &block);
    let delete = rest.is_empty() && target.created_by_us();
    write(target, Some(&old), (!delete).then_some(rest.as_slice()))?;
    let _ = std::fs::remove_file(&target.record);
    Ok(())
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

fn act(name: &str, action: impl FnOnce(&Target) -> AppResult<()>) -> AppResult<AutoexecStatus> {
    let _guard = RunGuard::acquire_quiet().ok_or_else(|| AppError::Msg(t!("cs2bench.autoexec.busy").into_owned()))?;
    let target = Target::installed().ok_or_else(|| AppError::Msg(t!("cs2bench.autoexec.notInstalled").into_owned()))?;
    action(&target)?;
    Ok(status_of(Some(&target), name))
}

/// Estado da pasta cfg para o nome digitado (só leitura; vale com o jogo aberto).
#[tauri::command]
pub async fn cs2_autoexec_status(name: String) -> AppResult<AutoexecStatus> {
    super::blocking(move || Ok(status_of(Target::installed().as_ref(), &name))).await
}

#[tauri::command]
pub async fn cs2_autoexec_save(name: String) -> AppResult<AutoexecStatus> {
    super::blocking(move || act(&name, |target| save_in(target, &name))).await
}

#[tauri::command]
pub async fn cs2_autoexec_undo(name: String) -> AppResult<AutoexecStatus> {
    super::blocking(move || act(&name, undo_in)).await
}

#[cfg(test)]
mod tests {
    use super::super::procs::Game;
    use super::*;
    use crate::safety::tests::real_temp_dir;

    const OURS: &str = "// FreeBoost: inicio\r\nexec \"minhacfg\"\r\n// FreeBoost: fim\r\n";

    struct Sandbox {
        /// Guarda a pasta: ela sai quando o sandbox sai.
        _base: crate::cleanup::fsutil::tests::TempDir,
        target: Target,
    }

    impl Sandbox {
        fn new(tag: &str) -> Self {
            procs::fake_game(&[]);
            let base = real_temp_dir(&format!("autoexec-{tag}"));
            let target = Target {
                cs2_dir: base.join("cs2"),
                backups: base.join("backups"),
                record: base.join("created.txt"),
            };
            std::fs::create_dir_all(&target.backups).unwrap();
            std::fs::create_dir_all(target.autoexec().parent().unwrap()).unwrap();
            let s = Self { _base: base, target };
            s.cfg("minhacfg", "bind x buy\r\n");
            s
        }
        fn cfg(&self, name: &str, text: &str) {
            std::fs::write(self.target.autoexec().with_file_name(format!("{name}.cfg")), text).unwrap();
        }
        fn put(&self, bytes: &[u8]) {
            std::fs::write(self.target.autoexec(), bytes).unwrap();
        }
        fn get(&self) -> Option<Vec<u8>> {
            std::fs::read(self.target.autoexec()).ok()
        }
        fn backups(&self) -> Vec<Vec<u8>> {
            std::fs::read_dir(&self.target.backups)
                .unwrap()
                .flatten()
                .map(|e| std::fs::read(e.path()).unwrap())
                .collect()
        }
        fn temps(&self) -> usize {
            std::fs::read_dir(self.target.autoexec().parent().unwrap())
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                .count()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            procs::fake_game(&[]);
        }
    }

    #[test]
    fn only_simple_cfg_names() {
        for (input, name) in [
            ("minhacfg", "minhacfg"),
            ("minhacfg.cfg", "minhacfg"),
            ("Ha_ya-2.CFG", "Ha_ya-2"),
            ("autoexec", "autoexec"),
        ] {
            assert_eq!(cfg_name(input), Some(name));
        }
        for bad in [
            "",
            ".cfg",
            "a b",
            "a\"b",
            "a;quit",
            "a+quit",
            "a/b",
            r"a\b",
            "..",
            "a\nquit",
            "a\r",
            "-novid",
            "_a",
            "a.cfg.cfg",
            "a.exe",
            "ção",
            "ab:c",
        ] {
            assert_eq!(cfg_name(bad), None, "{bad:?}");
        }
        assert_eq!(cfg_name(&"a".repeat(61)), None);
    }

    #[test]
    fn reads_direct_exec_and_unbindall() {
        for text in [
            "exec autoexec",
            "EXEC \"AutoExec.cfg\"",
            "bind x y; execifexists autoexec // ok",
            "\u{feff}exec autoexec",
        ] {
            assert!(executes(text.as_bytes(), "autoexec"), "{text}");
        }
        for text in [
            "// exec autoexec",
            "bind x \"exec autoexec\"",
            "exec autoexec2",
            "echo exec autoexec",
        ] {
            assert!(!executes(text.as_bytes(), "autoexec"), "{text}");
        }
        assert!(has_unbindall(b"  unbindall // limpa\n"));
        assert!(!has_unbindall(b"// unbindall\necho unbindall\n"));
    }

    #[test]
    fn detects_obscured_cycles_before_writing_autoexec() {
        let s = Sandbox::new("quoted-cycle");
        s.put(b"// original\r\n");
        for cfg in [
            r#"exec"autoexec""#,
            r#""exec""autoexec""#,
            "bind w +forward\rexec autoexec\r",
            "// header\rexec autoexec\r",
            r"exec .\autoexec",
            "exec ./autoexec",
            "exec /AutoExec.CFG",
            r"exec \.\autoexec",
        ] {
            s.cfg("minhacfg", cfg);
            assert!(status_of(Some(&s.target), "minhacfg").cfg_runs_autoexec, "{cfg:?}");
            assert!(save_in(&s.target, "minhacfg").is_err(), "{cfg:?}");
            assert_eq!(s.get().as_deref(), Some(b"// original\r\n".as_slice()));
        }
        assert!(s.backups().is_empty());
    }

    #[test]
    fn detects_unbindall_after_a_cr_only_comment() {
        let s = Sandbox::new("cr-unbindall");
        s.cfg("minhacfg", "// cabeçalho\r\"unbindall\"// ok\r");
        assert!(status_of(Some(&s.target), "minhacfg").cfg_has_unbindall);
    }

    #[test]
    fn detects_an_existing_exec_with_cfg_token_boundaries() {
        let s = Sandbox::new("quoted-existing");
        let old = b"// cabe\xe7alho\rexec\"minhacfg\"\r";
        s.put(old);
        assert!(status_of(Some(&s.target), "minhacfg").runs_cfg);
        save_in(&s.target, "minhacfg").unwrap();
        assert_eq!(s.get().as_deref(), Some(old.as_slice()));
    }

    #[test]
    fn updating_a_block_keeps_it_when_the_cfg_already_runs_outside_it() {
        let s = Sandbox::new("duplicate-update");
        let old = format!("{}exec minhacfg\r\n", OURS.replace("minhacfg", "treino"));
        s.put(old.as_bytes());
        save_in(&s.target, "minhacfg").unwrap();
        assert_eq!(s.get().as_deref(), Some(old.as_bytes()));
        assert!(s.backups().is_empty());
    }

    #[test]
    fn creates_updates_and_undoes_its_own_file() {
        let s = Sandbox::new("create");
        assert_eq!(status_of(Some(&s.target), "minhacfg").file, FileState::Missing);
        save_in(&s.target, "minhacfg.cfg").unwrap();
        assert_eq!(s.get().unwrap(), OURS.as_bytes());
        let status = status_of(Some(&s.target), "minhacfg");
        assert!(status.runs_cfg && status.created_by_app && status.block.as_deref() == Some("minhacfg"));
        assert!(s.backups().is_empty(), "nada existia antes");
        // O mesmo nome de novo não grava nada.
        save_in(&s.target, "minhacfg").unwrap();
        assert!(s.backups().is_empty());
        s.cfg("outra", "");
        save_in(&s.target, "outra").unwrap();
        assert_eq!(s.get().unwrap(), OURS.replace("minhacfg", "outra").as_bytes());
        assert_eq!(s.backups(), [OURS.as_bytes()]);
        assert!(status_of(Some(&s.target), "outra").created_by_app);
        undo_in(&s.target).unwrap();
        assert_eq!(s.get(), None);
        assert_eq!(s.backups().len(), 2);
        assert!(undo_in(&s.target).is_err(), "nada para desfazer");
        assert_eq!(s.temps(), 0);
    }

    #[test]
    fn keeps_an_existing_file_byte_for_byte() {
        let cases: [&[u8]; 7] = [
            b"bind a b\r\n",
            b"bind a b\nbind c d\n",
            b"bind a b",
            b"bind a b\nbind c d",
            b"\xEF\xBB\xBFsay oi\r\n",
            b"// coment\xe1rio em Latin-1\r\n\xff\x80\r\n",
            b"",
        ];
        for (i, old) in cases.into_iter().enumerate() {
            let s = Sandbox::new(&format!("keep-{i}"));
            s.put(old);
            save_in(&s.target, "minhacfg").unwrap();
            let new = s.get().unwrap();
            assert!(new.starts_with(old), "{i}");
            assert!(!status_of(Some(&s.target), "minhacfg").created_by_app, "{i}");
            assert_eq!(s.backups(), [old], "{i}");
            s.cfg("outra", "");
            save_in(&s.target, "outra").unwrap();
            assert!(s.get().unwrap().starts_with(old), "{i}");
            undo_in(&s.target).unwrap();
            // O arquivo era do usuário: fica, mesmo vazio.
            assert_eq!(s.get().as_deref(), Some(old), "{i}");
        }
        let lf = OURS.replace('\r', "");
        assert_eq!(
            add_block(b"a\n", "minhacfg"),
            [b"a\n".as_slice(), lf.as_bytes()].concat()
        );
    }

    #[test]
    fn what_the_user_adds_around_the_block_stays() {
        let s = Sandbox::new("around");
        save_in(&s.target, "minhacfg").unwrap();
        s.put(format!("say antes\r\n{OURS}say depois\r\n").as_bytes());
        undo_in(&s.target).unwrap();
        // Criado por nós, mas agora tem coisa do usuário: não apaga.
        assert_eq!(s.get().unwrap(), b"say antes\r\nsay depois\r\n");
    }

    #[test]
    fn a_hand_edited_block_is_left_alone() {
        for (i, text) in [
            OURS.replace("exec \"minhacfg\"", "exec \"minhacfg\"\r\nbind a b"),
            OURS.replace("exec \"minhacfg\"", "exec minhacfg; quit"),
            OURS.replace("// FreeBoost: fim\r\n", ""),
            format!("{OURS}{OURS}"),
        ]
        .iter()
        .enumerate()
        {
            let s = Sandbox::new(&format!("edited-{i}"));
            s.put(text.as_bytes());
            s.cfg("outra", "");
            assert!(status_of(Some(&s.target), "outra").block_damaged, "{i}");
            assert!(save_in(&s.target, "outra").is_err(), "{i}");
            assert!(undo_in(&s.target).is_err(), "{i}");
            assert_eq!(s.get().unwrap(), text.as_bytes(), "{i}");
            assert!(s.backups().is_empty());
        }
    }

    #[test]
    fn does_not_add_a_second_exec_of_the_same_cfg() {
        let s = Sandbox::new("already");
        s.put(b"exec minhacfg\r\n");
        assert!(status_of(Some(&s.target), "minhacfg").runs_cfg);
        save_in(&s.target, "minhacfg").unwrap();
        assert_eq!(s.get().unwrap(), b"exec minhacfg\r\n");
        assert!(s.backups().is_empty());
    }

    #[test]
    fn refuses_bad_names_missing_cfgs_and_loops() {
        let s = Sandbox::new("refuse");
        s.cfg("laco", "exec autoexec\n");
        s.cfg("limpa", "unbindall\nbind w +forward\n");
        for bad in ["a;quit", "autoexec", "AutoExec.cfg", "naoexiste", "laco"] {
            assert!(save_in(&s.target, bad).is_err(), "{bad}");
        }
        assert_eq!(s.get(), None);
        assert_eq!(status_of(Some(&s.target), "naoexiste").cfg_found, Some(false));
        assert!(status_of(Some(&s.target), "laco").cfg_runs_autoexec);
        assert!(status_of(Some(&s.target), "limpa").cfg_has_unbindall);
        assert_eq!(status_of(Some(&s.target), "a b").cfg_found, None);
        assert!(!status_of(None, "minhacfg").installed);
        // A CFG do usuário nunca é alterada.
        save_in(&s.target, "limpa").unwrap();
        let cfg = std::fs::read(s.target.autoexec().with_file_name("limpa.cfg")).unwrap();
        assert_eq!(cfg, b"unbindall\nbind w +forward\n");
    }

    #[test]
    fn refuses_utf16_huge_and_read_only_files() {
        let s = Sandbox::new("unsupported");
        for bytes in [b"\xFF\xFEa\0".to_vec(), vec![b'a'; MAX_SIZE as usize + 1]] {
            s.put(&bytes);
            assert_eq!(status_of(Some(&s.target), "minhacfg").file, FileState::Unsupported);
            assert!(save_in(&s.target, "minhacfg").is_err() && undo_in(&s.target).is_err());
            assert_eq!(s.get().unwrap(), bytes);
        }
        s.cfg("outra", "");
        for old in ["bind a b\r\n", OURS] {
            s.put(old.as_bytes());
            let set_read_only = |value: bool| {
                let mut p = std::fs::metadata(s.target.autoexec()).unwrap().permissions();
                p.set_readonly(value);
                std::fs::set_permissions(s.target.autoexec(), p).unwrap();
            };
            set_read_only(true);
            assert!(save_in(&s.target, "outra").is_err());
            assert!(undo_in(&s.target).is_err());
            assert_eq!(s.get().unwrap(), old.as_bytes());
            assert!(std::fs::metadata(s.target.autoexec()).unwrap().permissions().readonly());
            set_read_only(false);
        }
        assert!(s.backups().is_empty());
        assert_eq!(s.temps(), 0);
    }

    #[test]
    fn save_refuses_to_make_autoexec_too_large_to_undo() {
        let s = Sandbox::new("size-limit");
        let max = MAX_SIZE as usize;
        let original = format!("// {}\r\n", "a".repeat(max - 5));
        s.put(original.as_bytes());
        assert_eq!(s.get().unwrap().len(), max);
        assert_eq!(status_of(Some(&s.target), "minhacfg").file, FileState::Exists);
        assert!(save_in(&s.target, "minhacfg").is_err());
        assert_eq!(s.get().unwrap(), original.as_bytes());
        assert!(s.backups().is_empty());
        assert_eq!(s.temps(), 0);

        let fits = format!("// {}\r\n", "a".repeat(max - 5 - OURS.len()));
        s.put(fits.as_bytes());
        save_in(&s.target, "minhacfg").unwrap();
        assert_eq!(s.get().unwrap().len(), max);
        assert_eq!(
            status_of(Some(&s.target), "minhacfg").block.as_deref(),
            Some("minhacfg")
        );
        undo_in(&s.target).unwrap();
        assert_eq!(s.get().unwrap(), fits.as_bytes());
    }

    /// Cada ação (criar, atualizar, desfazer apagando, desfazer mantendo) com o jogo aberto, sem conferir e
    /// abrindo entre a primeira e a segunda checagem: nada muda.
    #[test]
    fn nothing_is_written_unless_the_game_stays_closed() {
        type Action = fn(&Target) -> AppResult<()>;
        let create: Action = |t| save_in(t, "minhacfg");
        let update: Action = |t| save_in(t, "outra");
        let actions: [(&str, Option<String>, bool, Action); 4] = [
            ("create", None, false, create),
            ("update", Some(OURS.into()), false, update),
            ("delete", Some(OURS.into()), true, undo_in),
            ("undo", Some(format!("bind a b\r\n{OURS}")), false, undo_in),
        ];
        let states: [&[Game]; 5] = [
            &[Game::Open],
            &[Game::Unknown],
            &[Game::Closed, Game::Open],
            &[Game::Closed, Game::Closed, Game::Open],
            &[Game::Closed, Game::Closed, Game::Unknown],
        ];
        for (tag, old, ours, action) in actions {
            let s = Sandbox::new(&format!("game-{tag}"));
            s.cfg("outra", "");
            if let Some(old) = &old {
                s.put(old.as_bytes());
            }
            if ours {
                std::fs::write(&s.target.record, s.target.autoexec().to_string_lossy().as_bytes()).unwrap();
            }
            for state in states {
                procs::fake_game(state);
                assert!(action(&s.target).is_err(), "{tag} {state:?}");
                assert_eq!(s.get(), old.as_ref().map(|o| o.clone().into_bytes()), "{tag} {state:?}");
                assert_eq!(s.temps(), 0, "{tag}");
            }
            procs::fake_game(&[Game::Closed]);
            action(&s.target).unwrap();
            assert_ne!(s.get(), old.map(String::into_bytes), "{tag}");
        }
        // Ler continua liberado com o jogo aberto.
        let s = Sandbox::new("game-read");
        procs::fake_game(&[Game::Open]);
        assert_eq!(status_of(Some(&s.target), "minhacfg").cfg_found, Some(true));
    }

    #[test]
    fn a_file_changed_after_it_was_read_is_not_touched() {
        let s = Sandbox::new("changed");
        s.put(b"novo do usuario\r\n");
        let old = b"o que foi lido\r\n";
        assert!(write(&s.target, Some(old), Some(&add_block(old, "minhacfg"))).is_err());
        assert!(write(&s.target, None, Some(OURS.as_bytes())).is_err());
        assert_eq!(s.get().unwrap(), b"novo do usuario\r\n");
        assert_eq!(s.temps(), 0);
    }
}
