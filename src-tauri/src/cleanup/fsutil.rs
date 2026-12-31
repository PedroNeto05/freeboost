//! Helpers de sistema de arquivos compartilhados pela limpeza rápida e pelo Deep Scan:
//! varredura paralela (jwalk) que não segue junções/links simbólicos, não desce em
//! caminhos protegidos (anti-cheat) e exclusão arquivo a arquivo tolerante a arquivos em uso.
//!
//! Raízes são canônicas, com redirecionamentos permitidos apenas na base conhecida ou acima dela.
//! A exclusão é feita pelo handle do arquivo, depois de conferir que o caminho
//! final dele é exatamente o caminho varrido (`open_verified`).

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::safety;
use crate::util::is_drive_abs;

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const ACCESS_DELETE: u32 = 0x0001_0000;
const ACCESS_READ_ATTRIBUTES: u32 = 0x80;
const ACCESS_WRITE_ATTRIBUTES: u32 = 0x100;
/// FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
const SHARE_ALL: u32 = 0x7;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Tira o prefixo `\\?\` de caminhos `\\?\X:\...` (o resto, ex. `\\?\UNC\...`, fica como está).
fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if is_drive_abs(rest) => PathBuf::from(rest),
        _ => p,
    }
}

/// Caminho canônico de algo que existe: nomes longos (sem 8.3), sem ponto/espaço no fim e com
/// junções/links de qualquer pasta do caminho resolvidos. `None` se não existir.
pub(crate) fn canonical(p: &Path) -> Option<PathBuf> {
    fs::canonicalize(p).ok().map(strip_verbatim)
}

/// Só a base conhecida pode ser redirecionada. Abre cada pasta abaixo dela sem seguir
/// o ponto de nova análise e usa o nome longo do handle para o próximo componente.
pub(crate) fn rule_root(base: &Path, relative: &Path) -> Option<PathBuf> {
    if !base.is_absolute() || safety::is_protected_path(&base.join(relative).to_string_lossy()) {
        return None;
    }
    let mut path = canonical(base)?;
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return None;
        };
        let dir = open_dir(&path.join(name)).ok()?;
        let m = dir.metadata().ok()?;
        if !m.is_dir() || is_reparse(&m) {
            return None;
        }
        let final_dir = final_path(&dir).ok()?;
        if final_dir.parent().is_none_or(|parent| norm(parent) != norm(&path)) {
            return None;
        }
        path = final_dir;
    }
    root_ok(&path).then_some(path)
}

/// Guarda de onde veio a raiz para poder revalidá-la sem confiar no cache canônico.
#[derive(Debug, Clone)]
pub(crate) struct RuleRoot {
    pub path: PathBuf,
    base: PathBuf,
    relative: PathBuf,
}

impl RuleRoot {
    pub(crate) fn new(base: &Path, relative: &Path) -> Self {
        Self {
            path: rule_root(base, relative).unwrap_or_else(|| base.join(relative)),
            base: base.to_path_buf(),
            relative: relative.to_path_buf(),
        }
    }

    pub(crate) fn is_current(&self) -> bool {
        rule_root(&self.base, &self.relative).is_some_and(|path| norm(&path) == norm(&self.path))
    }
}

/// Padrão de nome de arquivo com no máximo um `*` (ex.: `thumbcache_*.db`, `*.log`).
/// Comparação sem diferenciar maiúsculas/minúsculas.
#[derive(Debug, Clone)]
pub(crate) struct NamePattern {
    prefix: String,
    suffix: String,
    exact: bool,
}

impl NamePattern {
    pub(crate) fn new(pattern: &str) -> Self {
        let p = pattern.to_lowercase();
        match p.split_once('*') {
            Some((pre, suf)) => Self {
                prefix: pre.to_string(),
                suffix: suf.to_string(),
                exact: false,
            },
            None => Self {
                prefix: p,
                suffix: String::new(),
                exact: true,
            },
        }
    }

    /// `name_lower` precisa estar em minúsculas.
    pub(crate) fn matches(&self, name_lower: &str) -> bool {
        if self.exact {
            return name_lower == self.prefix;
        }
        name_lower.len() >= self.prefix.len() + self.suffix.len()
            && name_lower.starts_with(&self.prefix)
            && name_lower.ends_with(&self.suffix)
    }
}

/// Regra de varredura: uma pasta raiz + filtros.
#[derive(Debug, Clone)]
pub(crate) struct Rule {
    pub root: RuleRoot,
    /// `false` = só os arquivos diretamente dentro de `root`.
    pub recursive: bool,
    /// Vazio = todos os arquivos.
    pub patterns: Vec<NamePattern>,
    /// Só arquivos não modificados há pelo menos N dias.
    pub min_age_days: Option<u64>,
    /// Remover subpastas vazias depois de limpar (nunca a raiz).
    pub prune_empty_dirs: bool,
}

impl Rule {
    /// Pasta inteira, recursiva, removendo subpastas vazias.
    pub(crate) fn dir(base: impl AsRef<Path>, relative: impl AsRef<Path>) -> Self {
        Self {
            root: RuleRoot::new(base.as_ref(), relative.as_ref()),
            recursive: true,
            patterns: Vec::new(),
            min_age_days: None,
            prune_empty_dirs: true,
        }
    }

    /// Só arquivos diretamente em `root` que casem com os padrões.
    pub(crate) fn flat(base: impl AsRef<Path>, relative: impl AsRef<Path>, patterns: &[&str]) -> Self {
        let mut rule = Self::dir(base, relative).with_patterns(patterns).keep_dirs();
        rule.recursive = false;
        rule
    }

    pub(crate) fn with_patterns(mut self, patterns: &[&str]) -> Self {
        self.patterns = patterns.iter().map(|p| NamePattern::new(p)).collect();
        self
    }

    pub(crate) fn older_than(mut self, days: u64) -> Self {
        self.min_age_days = Some(days);
        self
    }

    pub(crate) fn keep_dirs(mut self) -> Self {
        self.prune_empty_dirs = false;
        self
    }

    fn cutoff(&self, now: i64) -> Option<i64> {
        self.min_age_days.map(|d| now - (d as i64) * 86_400)
    }

    fn age_ok(&self, now: i64, modified: Option<i64>) -> bool {
        match self.cutoff(now) {
            None => true,
            Some(cut) => matches!(modified, Some(m) if m <= cut),
        }
    }

    fn name_ok(&self, name_lower: &str) -> bool {
        self.patterns.is_empty() || self.patterns.iter().any(|p| p.matches(name_lower))
    }

    /// Regra "larga": pega qualquer nome de arquivo ou remove pastas vazias. Só pode rodar
    /// em raízes que passem por `is_dangerous_root`.
    fn is_broad(&self) -> bool {
        self.patterns.is_empty() || self.prune_empty_dirs
    }

    /// A raiz pode ser varrida/limpa por esta regra?
    fn root_allowed(&self) -> bool {
        !(self.is_broad() && is_dangerous_root(&self.root.path))
    }

    /// Re-checagem: `path` está sob esta regra (raiz, profundidade, nome e idade)?
    pub(crate) fn accepts(&self, path: &Path, now: i64, modified: Option<i64>) -> bool {
        if !self.root_allowed() {
            return false;
        }
        let root = lower_str(&self.root.path);
        let root = root.trim_end_matches('\\');
        let p = lower_str(path);
        let Some(rest) = p.strip_prefix(root).and_then(|r| r.strip_prefix('\\')) else {
            return false;
        };
        if rest.is_empty() || (!self.recursive && rest.contains('\\')) {
            return false;
        }
        let name = rest.rsplit('\\').next().unwrap_or(rest);
        self.name_ok(name) && self.age_ok(now, modified) && self.root.is_current()
    }
}

/// Arquivo encontrado na varredura (só o essencial, para economizar memória).
#[derive(Debug, Clone)]
pub(crate) struct FoundFile {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<i64>,
}

pub(crate) fn lower_str(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().replace('/', "\\")
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn unix_of(t: io::Result<SystemTime>) -> Option<i64> {
    t.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// Data usada para a idade de um arquivo: a mais recente entre criação e modificação.
/// Um arquivo copiado/baixado agora mantém o mtime antigo, mas a criação é de agora:
/// assim ele nunca parece "antigo" logo depois de chegar.
pub(crate) fn mtime_unix(m: &fs::Metadata) -> Option<i64> {
    match (unix_of(m.modified()), unix_of(m.created())) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

pub(crate) fn is_reparse(m: &fs::Metadata) -> bool {
    m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

// ---------------------------------------------------------------------------
// Trava de raízes perigosas (alvos que vêm de variáveis de ambiente)
// ---------------------------------------------------------------------------

/// Pastas comparadas por `is_dangerous_root` (minúsculas, sem barra final).
pub(crate) struct SensitiveDirs {
    /// Não pode ser a própria pasta nem uma pasta acima dela (perfil, AppData, Windows...).
    pub exact_or_ancestor: Vec<String>,
    /// Também não pode ser nada dentro dela (Documentos, Área de Trabalho, Downloads...).
    pub whole_tree: Vec<String>,
}

fn norm(p: &Path) -> String {
    lower_str(p).trim_end_matches('\\').to_string()
}

fn is_same_or_inside(path: &str, base: &str) -> bool {
    path == base || (path.len() > base.len() && path.starts_with(base) && path[base.len()..].starts_with('\\'))
}

fn collect_sensitive_dirs(protect_documents: bool) -> SensitiveDirs {
    use super::sources::{env_dir, known_folder};
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Favorites, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_SavedGames, FOLDERID_SkyDrive, FOLDERID_Videos,
    };

    let mut exact: Vec<PathBuf> = Vec::new();
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "ALLUSERSPROFILE",
        "PUBLIC",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "CommonProgramFiles",
        "CommonProgramFiles(x86)",
        "SystemRoot",
        "windir",
    ] {
        exact.extend(env_dir(var));
    }
    if let Some(p) = env_dir("USERPROFILE") {
        exact.push(p.join(r"AppData\LocalLow"));
        if let Some(users) = p.parent() {
            exact.push(users.to_path_buf());
        }
    }
    for w in [env_dir("SystemRoot"), env_dir("windir")].into_iter().flatten() {
        exact.push(w.join("System32"));
        exact.push(w.join("SysWOW64"));
    }

    let mut tree: Vec<PathBuf> = Vec::new();
    for id in [
        &FOLDERID_Desktop,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
        &FOLDERID_SavedGames,
        &FOLDERID_Favorites,
        &FOLDERID_SkyDrive,
    ] {
        tree.extend(known_folder(id));
    }
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        tree.extend(env_dir(var));
    }
    let documents = known_folder(&FOLDERID_Documents);
    if protect_documents {
        tree.extend(documents.clone());
    }
    if let Some(p) = env_dir("USERPROFILE") {
        for rel in [
            "Desktop",
            "Downloads",
            "Pictures",
            "Music",
            "Videos",
            "Saved Games",
            "Favorites",
            "OneDrive",
        ] {
            tree.push(p.join(rel));
        }
        let conventional = p.join("Documents");
        if protect_documents || documents.as_deref().is_none_or(|d| norm(d) != norm(&conventional)) {
            tree.push(conventional);
        }
    }

    // Compara pela forma canônica (as raízes também são canônicas) e pela forma original.
    let normalize = |v: &[PathBuf]| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in v {
            for s in [Some(norm(p)), canonical(p).map(|c| norm(&c))].into_iter().flatten() {
                if !s.is_empty() && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    };
    SensitiveDirs {
        exact_or_ancestor: normalize(&exact),
        whole_tree: normalize(&tree),
    }
}

/// Pasta de temporários: algum componente do caminho é `temp` ou `tmp`
/// (`...\AppData\Local\Temp`, `...\Temp\2`, `C:\Windows\Temp`, `D:\tmp`).
pub(crate) fn is_temp_dir(root: &Path) -> bool {
    norm(root).split('\\').any(|c| matches!(c, "temp" | "tmp"))
}

/// Raiz que uma regra larga NUNCA pode varrer: raiz de unidade, caminho relativo/de rede,
/// pastas do sistema e do perfil (ou acima delas), pastas pessoais (ou dentro delas) e
/// qualquer pasta rasa demais (ex.: `C:\Jogos`). Exceção: `C:\Temp` / `C:\Tmp`.
/// `root` deve vir canônico (as regras já guardam a raiz assim); nomes com ponto ou espaço no fim
/// (que o Windows ignora) são recusados de qualquer jeito.
pub(crate) fn is_dangerous_root_in(root: &Path, dirs: &SensitiveDirs) -> bool {
    let r = norm(root);
    // Precisa ser absoluto local: `X:\...` (a raiz de unidade, `x:` depois do `norm`, cai aqui).
    if !is_drive_abs(&r) {
        return true;
    }
    let parts: Vec<&str> = r[3..].split('\\').filter(|s| !s.is_empty()).collect();
    if parts
        .iter()
        .any(|p| *p == "." || *p == ".." || p.ends_with('.') || p.ends_with(' '))
    {
        return true;
    }
    let shallow_ok = parts.len() == 1 && matches!(parts[0], "temp" | "tmp");
    if parts.len() < 2 && !shallow_ok {
        return true;
    }
    dirs.exact_or_ancestor.iter().any(|d| is_same_or_inside(d, &r))
        || dirs
            .whole_tree
            .iter()
            .any(|d| is_same_or_inside(d, &r) || is_same_or_inside(&r, d))
}

pub(crate) fn is_dangerous_root(root: &Path) -> bool {
    static DIRS: std::sync::OnceLock<SensitiveDirs> = std::sync::OnceLock::new();
    is_dangerous_root_in(root, DIRS.get_or_init(|| collect_sensitive_dirs(true)))
}

/// Restos de um produto com nome exato, dentro da pasta Documentos conhecida do Windows.
/// Todas as outras exclusões continuam valendo, inclusive a árvore do OneDrive.
pub(crate) fn is_dangerous_program_documents(root: &Path, documents: &Path) -> bool {
    use windows::Win32::UI::Shell::FOLDERID_Documents;

    static DIRS: std::sync::OnceLock<SensitiveDirs> = std::sync::OnceLock::new();
    root.parent() != Some(documents)
        || !super::sources::known_folder(&FOLDERID_Documents)
            .is_some_and(|d| norm(&d) == norm(documents) && canonical(&d).is_some_and(|p| norm(&p) == norm(documents)))
        || is_dangerous_root_in(root, DIRS.get_or_init(|| collect_sensitive_dirs(false)))
}

/// Pasta existe, é diretório real (não junção/link) e não é protegida.
fn root_ok(root: &Path) -> bool {
    if safety::is_protected_path(&root.to_string_lossy()) {
        return false;
    }
    match fs::symlink_metadata(root) {
        Ok(m) => m.is_dir() && !is_reparse(&m),
        Err(_) => false,
    }
}

/// Estado por entrada guardado pelo jwalk: (tamanho, mtime) dos arquivos.
type Walk = jwalk::WalkDirGeneric<((), Option<(u64, Option<i64>)>)>;

fn walker(root: &Path, recursive: bool, patterns: Arc<Vec<NamePattern>>, counter: Option<Arc<AtomicU64>>) -> Walk {
    Walk::new(root)
        .skip_hidden(false)
        .follow_links(false)
        .sort(false)
        .max_depth(if recursive { usize::MAX } else { 1 })
        .parallelism(jwalk::Parallelism::RayonDefaultPool {
            busy_timeout: Duration::from_secs(600),
        })
        .process_read_dir(move |_depth, _dir, _state, children| {
            if let Some(c) = &counter {
                c.fetch_add(children.len() as u64, Ordering::Relaxed);
            }
            children.retain_mut(|res| {
                let Ok(e) = res else { return false };
                // Links simbólicos e junções: nunca seguir nem apagar.
                if e.file_type.is_symlink() {
                    e.read_children = None;
                    return false;
                }
                let path = e.parent_path.join(&e.file_name);
                if safety::is_protected_path(&path.to_string_lossy()) {
                    e.read_children = None;
                    return false;
                }
                if e.file_type.is_dir() {
                    let ok = matches!(fs::symlink_metadata(&path), Ok(m) if !is_reparse(&m));
                    if !ok {
                        e.read_children = None;
                    }
                    return ok;
                }
                if !e.file_type.is_file() {
                    return false;
                }
                if !patterns.is_empty() {
                    let name = e.file_name.to_string_lossy().to_lowercase();
                    if !patterns.iter().any(|p| p.matches(&name)) {
                        return false;
                    }
                }
                match fs::symlink_metadata(&path) {
                    Ok(m) if !is_reparse(&m) => {
                        e.client_state = Some((m.len(), mtime_unix(&m)));
                        true
                    }
                    _ => false,
                }
            });
        })
}

/// Percorre os arquivos que casam com a regra. `f` devolve `false` para parar.
/// Retorna `false` se a varredura foi interrompida por `f`.
pub(crate) fn walk_rule(rule: &Rule, mut f: impl FnMut(FoundFile) -> bool) -> bool {
    walk_rule_visit(rule, None, |v| match v {
        Visit::File(ff) => f(ff),
        Visit::Dir(_) => true,
    })
}

/// O que a varredura encontrou: uma pasta visitada (para progresso) ou um arquivo que casa.
pub(crate) enum Visit<'a> {
    Dir(&'a Path),
    File(FoundFile),
}

/// Como `walk_rule`, mas também avisa cada pasta visitada e soma em `counter` todas as
/// entradas lidas (mesmo as que não casam com os filtros).
pub(crate) fn walk_rule_visit(rule: &Rule, counter: Option<Arc<AtomicU64>>, mut f: impl FnMut(Visit) -> bool) -> bool {
    if !rule.root_allowed() || !rule.root.is_current() {
        return true;
    }
    let now = now_unix();
    let w = walker(
        &rule.root.path,
        rule.recursive,
        Arc::new(rule.patterns.clone()),
        counter,
    );
    for res in w {
        let Ok(e) = res else { continue };
        if e.depth == 0 {
            continue;
        }
        if e.file_type.is_dir() {
            if !f(Visit::Dir(&e.parent_path.join(&e.file_name))) {
                return false;
            }
            continue;
        }
        if !e.file_type.is_file() {
            continue;
        }
        let Some((size, modified)) = e.client_state else {
            continue;
        };
        if !rule.age_ok(now, modified) {
            continue;
        }
        let path = e.parent_path.join(&e.file_name);
        if !f(Visit::File(FoundFile { path, size, modified })) {
            return false;
        }
    }
    true
}

/// Tamanho total e número de arquivos de um conjunto de regras.
pub(crate) fn measure(rules: &[Rule]) -> (u64, u64) {
    measure_files(rules, || {})
}

pub(crate) fn measure_files(rules: &[Rule], mut measured: impl FnMut()) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut count = 0u64;
    for rule in dedupe_rules(rules) {
        walk_rule(rule, |f| {
            bytes += f.size;
            count += 1;
            measured();
            true
        });
    }
    (bytes, count)
}

/// Remove regras com a mesma raiz e mesmos filtros (ex.: %TEMP% == C:\Windows\Temp).
pub(crate) fn dedupe_rules(rules: &[Rule]) -> Vec<&Rule> {
    let mut seen = std::collections::HashSet::new();
    rules
        .iter()
        .filter(|r| r.root.is_current())
        .filter(|r| {
            let key = format!(
                "{}|{}|{:?}|{:?}",
                lower_str(&r.root.path).trim_end_matches('\\'),
                r.recursive,
                r.patterns,
                r.min_age_days
            );
            seen.insert(key)
        })
        .collect()
}

/// Arquivo recusado na hora de apagar. `key` é a chave de tradução do motivo (`cleanup.file.*`).
fn refused(key: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, rust_i18n::t!(key).into_owned())
}

fn protected_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        rust_i18n::t!("cleanup.file.protected").into_owned(),
    )
}

fn win_to_io(e: windows::core::Error) -> io::Error {
    let code = e.code().0 as u32;
    // HRESULT_FROM_WIN32: 0x8007xxxx -> código Win32 xxxx.
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e.to_string())
    }
}

/// Caminho final de um handle aberto (todas as pastas resolvidas, nomes longos), sem `\\?\`.
fn final_path(f: &fs::File) -> io::Result<PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW, VOLUME_NAME_DOS,
    };

    let h = HANDLE(f.as_raw_handle());
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: handle válido enquanto `f` vive; o buffer é um slice mutável do tamanho informado.
        let n = unsafe {
            GetFinalPathNameByHandleW(
                h,
                &mut buf,
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            )
        } as usize;
        if n == 0 {
            return Err(io::Error::last_os_error());
        }
        if n < buf.len() {
            buf.truncate(n);
            break;
        }
        buf.resize(n + 1, 0);
    }
    Ok(strip_verbatim(PathBuf::from(OsString::from_wide(&buf))))
}

/// Abre um arquivo comum para remover, sem seguir link/junção no último componente, e confere que
/// o caminho final do handle (com todas as pastas resolvidas) é exatamente `path`. Uma pasta trocada
/// por junção depois da varredura muda o caminho final, e o arquivo é recusado. Tenta os acessos
/// de `access` em ordem (o primeiro negado passa para o próximo).
fn open_verified(path: &Path, access: &[u32]) -> io::Result<(fs::File, fs::Metadata)> {
    if safety::is_protected_path(&path.to_string_lossy()) {
        return Err(protected_error());
    }
    let mut last = io::Error::from(io::ErrorKind::PermissionDenied);
    let mut opened = None;
    for &a in access {
        match fs::OpenOptions::new()
            .access_mode(a)
            .share_mode(SHARE_ALL)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
        {
            Ok(f) => {
                opened = Some(f);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => last = e,
            Err(e) => return Err(e),
        }
    }
    let f = opened.ok_or(last)?;
    let m = f.metadata()?;
    if !m.is_file() || is_reparse(&m) {
        return Err(refused("cleanup.file.notRegular"));
    }
    let fin = final_path(&f)?;
    if lower_str(&fin) != lower_str(path) {
        return Err(refused("cleanup.file.pathChanged"));
    }
    if safety::is_protected_path(&fin.to_string_lossy()) {
        return Err(protected_error());
    }
    Ok((f, m))
}

/// Marca o arquivo aberto para exclusão pelo próprio handle (nada de reabrir pelo caminho).
fn delete_by_handle(f: &fs::File, m: &fs::Metadata) -> io::Result<()> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
        FILE_DISPOSITION_INFO_EX_FLAGS, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };

    let h = HANDLE(f.as_raw_handle());
    let ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
            FILE_DISPOSITION_FLAG_DELETE.0
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
        ),
    };
    // SAFETY: handle válido enquanto `f` vive; a struct vive até o fim da chamada.
    let r = unsafe {
        SetFileInformationByHandle(
            h,
            FileDispositionInfoEx,
            (&raw const ex).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    let err = match r {
        Ok(()) => return Ok(()),
        Err(e) => win_to_io(e),
    };
    // ERROR_INVALID_FUNCTION / ERROR_NOT_SUPPORTED / ERROR_INVALID_PARAMETER: sistema de arquivos
    // (FAT, exFAT) ou Windows sem FileDispositionInfoEx. Usa o modo clássico.
    if !matches!(err.raw_os_error(), Some(1 | 50 | 87)) {
        return Err(err);
    }
    let attrs = m.file_attributes();
    if attrs & FILE_ATTRIBUTE_READONLY != 0 {
        let rest = attrs & !FILE_ATTRIBUTE_READONLY;
        let basic = FILE_BASIC_INFO {
            // Datas zeradas = não mudar.
            FileAttributes: if rest == 0 { FILE_ATTRIBUTE_NORMAL } else { rest },
            ..Default::default()
        };
        // SAFETY: idem.
        unsafe {
            SetFileInformationByHandle(
                h,
                FileBasicInfo,
                (&raw const basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        }
        .map_err(win_to_io)?;
    }
    let d = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    // SAFETY: idem.
    unsafe {
        SetFileInformationByHandle(
            h,
            FileDispositionInfo,
            (&raw const d).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(win_to_io)
}

/// Envia um arquivo comum para a Lixeira (mesmas checagens de `delete_file`).
/// O shell só aceita caminho, então o arquivo fica aberto (compartilhando a exclusão) durante a
/// chamada: o Windows não deixa renomear nem apagar uma pasta com arquivo aberto dentro, e o caminho
/// final é conferido logo antes. Retorna o tamanho do arquivo.
pub(crate) fn recycle_file(path: &Path) -> io::Result<u64> {
    recycle_file_with(path, crate::backups::recycle_bin)
}

/// `recycle_file` com a remoção escolhida por quem chama (os testes não usam a Lixeira de verdade).
pub(crate) fn recycle_file_with(path: &Path, recycle: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<u64> {
    let (guard, m) = open_verified(path, &[ACCESS_READ_ATTRIBUTES])?;
    recycle(path)?;
    drop(guard);
    Ok(m.len())
}

fn open_dir(path: &Path) -> io::Result<fs::File> {
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    if safety::is_protected_path(&path.to_string_lossy()) {
        return Err(protected_error());
    }
    fs::OpenOptions::new()
        .access_mode(ACCESS_READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Pasta real aberta e conferida: mesma ideia de `open_verified`, para pastas. O handle
/// continua aberto durante `op`, que pode revalidá-lo após inspecionar a pasta.
pub(crate) fn with_verified_dir<T>(path: &Path, op: impl FnOnce(&Path, &fs::File) -> io::Result<T>) -> io::Result<T> {
    let f = open_dir(path)?;
    verify_dir_handle(path, &f)?;
    op(path, &f)
}

/// A pasta examinada ainda precisa ser regular e ter o mesmo caminho no momento da remoção.
pub(crate) fn verify_dir_handle(path: &Path, f: &fs::File) -> io::Result<()> {
    let m = f.metadata()?;
    if !m.is_dir() || is_reparse(&m) {
        return Err(refused("cleanup.file.notRegular"));
    }
    let fin = final_path(f)?;
    if norm(&fin) != norm(path) {
        return Err(refused("cleanup.file.pathChanged"));
    }
    if safety::is_protected_path(&fin.to_string_lossy()) {
        return Err(protected_error());
    }
    Ok(())
}

/// Apaga um arquivo comum pelo handle. Recusa caminhos protegidos, links, pontos de nova análise e
/// arquivos cujo caminho final mudou (junção numa pasta acima). Ignora o atributo somente leitura.
/// Retorna o tamanho liberado.
pub(crate) fn delete_file(path: &Path) -> io::Result<u64> {
    let (f, m) = open_verified(
        path,
        &[
            ACCESS_DELETE | ACCESS_READ_ATTRIBUTES | ACCESS_WRITE_ATTRIBUTES,
            ACCESS_DELETE | ACCESS_READ_ATTRIBUTES,
        ],
    )?;
    delete_by_handle(&f, &m)?;
    Ok(m.len())
}

/// Resultado agregado de uma limpeza de arquivos.
#[derive(Debug, Default, Clone)]
pub(crate) struct DeleteStats {
    pub freed: u64,
    pub recycled: u64,
    pub deleted: u64,
    pub skipped: u64,
}

impl DeleteStats {
    pub(crate) fn record(&mut self, r: io::Result<u64>) -> bool {
        self.record_removal(r, false)
    }

    pub(crate) fn record_recycled(&mut self, r: io::Result<u64>) -> bool {
        self.record_removal(r, true)
    }

    fn record_removal(&mut self, r: io::Result<u64>, recycled: bool) -> bool {
        match r {
            Ok(n) => {
                if recycled {
                    self.recycled += n;
                } else {
                    self.freed += n;
                }
                self.deleted += 1;
                true
            }
            // Sumiu sozinho: não conta.
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(_) => {
                self.skipped += 1;
                false
            }
        }
    }
}

/// Limpa uma regra: apaga arquivo por arquivo (pulando os em uso) e, se a regra
/// pedir, remove as subpastas que ficaram vazias.
pub(crate) fn clean_rule(rule: &Rule, stats: &mut DeleteStats, mut processed: impl FnMut()) {
    // Pastas que ficaram vazias por causa desta limpeza (a data delas muda ao apagar o conteúdo).
    let mut emptied: HashSet<String> = HashSet::new();
    let root_l = norm(&rule.root.path);
    walk_rule(rule, |f| {
        if !rule.root.is_current() {
            return false;
        }
        if stats.record(delete_file(&f.path)) && rule.prune_empty_dirs {
            let mut cur = f.path.parent();
            while let Some(d) = cur {
                let dl = norm(d);
                if dl.len() <= root_l.len() || !emptied.insert(dl) {
                    break;
                }
                cur = d.parent();
            }
        }
        processed();
        true
    });
    if rule.prune_empty_dirs {
        prune_empty_dirs(rule, &emptied);
    }
}

/// Remove subpastas vazias da raiz da regra (de baixo para cima). Nunca remove a raiz. Com
/// `min_age_days`, só remove pastas antigas (a data mais recente entre criação e modificação) ou
/// que ficaram vazias nesta limpeza (`emptied`): pasta vazia recém-criada pode estar para ser usada.
pub(crate) fn prune_empty_dirs(rule: &Rule, emptied: &HashSet<String>) {
    let root = &rule.root.path;
    if is_dangerous_root(root) || !rule.root.is_current() {
        return;
    }
    let now = now_unix();
    let mut dirs: Vec<(usize, PathBuf)> = walker(root, true, Arc::new(Vec::new()), None)
        .into_iter()
        .filter_map(|r| r.ok())
        .filter(|e| e.depth > 0 && e.file_type.is_dir())
        .map(|e| (e.depth, e.parent_path.join(&e.file_name)))
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
    for (_, d) in dirs {
        if !rule.root.is_current() {
            break;
        }
        if rule.min_age_days.is_some() && !emptied.contains(&norm(&d)) {
            let modified = fs::symlink_metadata(&d).ok().and_then(|m| mtime_unix(&m));
            if !rule.age_ok(now, modified) {
                continue;
            }
        }
        // remove_dir só funciona se a pasta estiver vazia.
        let _ = with_verified_dir(&d, |path, _| fs::remove_dir(path));
    }
}

/// Sobe a partir de `dir` removendo pastas vazias, parando antes da raiz da regra.
pub(crate) fn remove_empty_parents(dir: &Path, root: &RuleRoot) {
    let root_l = norm(&root.path);
    let mut cur = Some(dir);
    while let Some(d) = cur {
        let dl = norm(d);
        if dl == root_l || !is_same_or_inside(&dl, &root_l) || !root.is_current() {
            return;
        }
        if with_verified_dir(d, |path, _| fs::remove_dir(path)).is_err() {
            return;
        }
        cur = d.parent();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pasta temporária própria do teste (apagada no Drop).
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new(tag: &str) -> Self {
            let unique = format!(
                "freeboost-test-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
            );
            let p = std::env::temp_dir().join(unique);
            fs::create_dir_all(&p).unwrap();
            // Forma canônica (o %TEMP% do CI tem nome 8.3, ex. `RUNNER~1`): é a que a varredura devolve.
            Self(canonical(&p).unwrap())
        }

        pub(crate) fn file(&self, rel: &str, bytes: usize) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, vec![b'x'; bytes]).unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // Só apaga a pasta criada pelo próprio teste.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for TempDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for TempDir {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    /// Caminho de arquivo dentro de uma `TempDir` própria: o arquivo (se o teste o criar) e o que for
    /// gravado ao lado saem juntos no Drop, também quando o teste falha.
    pub(crate) struct TempFile {
        path: PathBuf,
        _dir: TempDir,
    }

    impl TempFile {
        pub(crate) fn new(tag: &str, name: &str) -> Self {
            let dir = TempDir::new(tag);
            Self {
                path: dir.0.join(name),
                _dir: dir,
            }
        }
    }

    impl std::ops::Deref for TempFile {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl AsRef<Path> for TempFile {
        fn as_ref(&self) -> &Path {
            &self.path
        }
    }

    #[test]
    fn test_folders_are_removed_even_when_the_test_fails() {
        let mut made = Vec::new();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let dir = TempDir::new("guard-dir");
            let file = TempFile::new("guard-file", "backup.json");
            fs::write(dir.join("a"), "x").unwrap();
            fs::write(&file, "x").unwrap();
            fs::write(file.with_extension("old"), "x").unwrap();
            made = vec![dir.to_path_buf(), file.parent().unwrap().to_path_buf()];
            panic!("falha de propósito");
        }));
        assert!(failed.is_err());
        assert_eq!(made.len(), 2);
        assert!(made.iter().all(|p| !p.exists()), "{made:?}");
    }

    /// Para as sobras em `%TEMP%` não voltarem: teste que precisa de pasta ou arquivo temporário usa
    /// `TempDir`/`TempFile`, que apagam no Drop. Uso novo de `temp_dir` fora daqui falha.
    #[test]
    fn tests_get_temp_paths_only_from_the_guards() {
        // (arquivo, usos permitidos): o próprio `TempDir`; e usos que não criam nada (ou só em teste live).
        const ALLOWED: [(&str, usize); 4] = [
            ("cleanup/fsutil.rs", 1),
            ("cs2bench/mod.rs", 1),
            ("gpu_settings/tests.rs", 1),
            ("relaunch.rs", 1),
        ];
        let needle = concat!("env::", "temp_dir");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut pending = vec![src.clone()];
        let mut wrong = Vec::new();
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
                let found = fs::read_to_string(&path).unwrap().matches(needle).count();
                let allowed = ALLOWED.iter().find(|(f, _)| *f == name).map_or(0, |(_, n)| *n);
                if found > allowed {
                    wrong.push(name);
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "use TempDir/TempFile (cleanup::fsutil::tests): {wrong:?}"
        );
    }

    /// Muda criação e modificação (a idade usa a mais recente das duas).
    pub(crate) fn set_age_days(path: &Path, days: u64) {
        set_times_days(path, days, days);
    }

    pub(crate) fn set_times_days(path: &Path, created_days: u64, modified_days: u64) {
        use std::os::windows::fs::FileTimesExt;
        let ago = |d: u64| SystemTime::now() - Duration::from_secs(d * 86_400);
        let f = fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_times(
            fs::FileTimes::new()
                .set_modified(ago(modified_days))
                .set_created(ago(created_days)),
        )
        .unwrap();
    }

    fn dirs_fixture() -> SensitiveDirs {
        SensitiveDirs {
            exact_or_ancestor: [
                r"c:\users\ana",
                r"c:\users\ana\appdata\local",
                r"c:\users\ana\appdata\roaming",
                r"c:\users",
                r"c:\windows",
                r"c:\windows\system32",
                r"c:\program files",
                r"c:\programdata",
            ]
            .map(String::from)
            .to_vec(),
            whole_tree: [r"c:\users\ana\documents", r"c:\users\ana\desktop", r"d:\downloads"]
                .map(String::from)
                .to_vec(),
        }
    }

    #[test]
    fn dangerous_roots_are_refused() {
        let d = dirs_fixture();
        let bad = |p: &str| is_dangerous_root_in(Path::new(p), &d);
        // Raízes de unidade, relativas e de rede.
        for p in [r"C:\", "C:", r"D:\", r"\\server\share\temp", r"temp", r"C:\x\..\Users"] {
            assert!(bad(p), "{p}");
        }
        // Perfil, AppData, Windows, Program Files e pastas acima deles.
        for p in [
            r"C:\Users\Ana",
            r"C:\Users\Ana\",
            r"C:\Users\Ana\AppData",
            r"C:\Users\Ana\AppData\Local",
            r"C:\Users\ana\appdata\roaming",
            r"C:\Users",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Program Files",
            r"C:\ProgramData",
        ] {
            assert!(bad(p), "{p}");
        }
        // Pastas pessoais e qualquer coisa dentro delas.
        for p in [
            r"C:\Users\Ana\Documents",
            r"C:\Users\Ana\Documents\Temp",
            r"C:\Users\Ana\Desktop\coisas\tmp",
            r"D:\Downloads",
            r"D:\Downloads\x\y",
        ] {
            assert!(bad(p), "{p}");
        }
        // Ponto ou espaço no fim (o Windows ignora: seria o próprio perfil).
        assert!(bad(r"C:\Users\Ana."));
        assert!(bad(r"C:\Users\Ana \AppData\Local\Temp"));
        // Rasas demais (TEMP apontando para C:\Jogos, por exemplo).
        assert!(bad(r"C:\Jogos"));
        assert!(bad(r"E:\Dados"));
        // Permitidas.
        for p in [
            r"C:\Users\Ana\AppData\Local\Temp",
            r"C:\Windows\Temp",
            r"C:\Temp",
            r"D:\tmp",
            r"C:\Users\Ana\AppData\Local\NVIDIA\DXCache",
            r"C:\Windows\SoftwareDistribution\Download",
        ] {
            assert!(!bad(p), "{p}");
        }
    }

    #[test]
    fn broad_rules_on_dangerous_roots_do_nothing() {
        let profile = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap();
        let now = now_unix();
        // A trava vale para a varredura, a re-checagem e a remoção de pastas vazias.
        for root in [profile.clone(), PathBuf::from(r"C:\"), sources_win()] {
            let rule = Rule::dir(&root, "").older_than(1);
            let mut n = 0;
            walk_rule(&rule, |_| {
                n += 1;
                false
            });
            assert_eq!(n, 0, "{root:?}");
            assert!(!rule.accepts(&root.join("x.tmp"), now, Some(0)));
        }
        // Regra estreita (padrão de nome, sem remover pastas) continua valendo na raiz do Windows.
        let narrow = Rule::flat(sources_win(), "", &["memory.dmp"]);
        assert!(narrow.root_allowed());
        assert!(!Rule::dir(&profile, "").with_patterns(&["*.tmp"]).root_allowed());
        assert!(
            Rule::dir(&profile, "")
                .with_patterns(&["*.tmp"])
                .keep_dirs()
                .root_allowed()
        );
    }

    fn sources_win() -> PathBuf {
        super::super::sources::win_dir()
    }

    #[test]
    fn age_uses_newest_of_created_and_modified() {
        let t = TempDir::new("ctime");
        // Baixado/copiado agora com mtime antigo: não é "antigo".
        let copied = t.file("copied.exe", 10);
        set_times_days(&copied, 0, 200);
        let old = t.file("old.exe", 10);
        set_times_days(&old, 200, 200);
        let rule = Rule::flat(&t.0, "", &["*.exe"]).older_than(90);
        let mut found = Vec::new();
        walk_rule(&rule, |f| {
            found.push(f.path);
            true
        });
        assert_eq!(found, vec![old]);
    }

    #[test]
    fn recycle_refuses_protected_and_missing() {
        let t = TempDir::new("recycle");
        let prot = t.file(r"FACEIT\x.exe", 1);
        assert!(recycle_file(&prot).is_err());
        assert!(prot.exists());
        assert!(recycle_file(&t.0.join("nope.exe")).is_err());
    }

    #[test]
    fn pattern_matching() {
        let p = NamePattern::new("thumbcache_*.db");
        assert!(p.matches("thumbcache_1024.db"));
        assert!(!p.matches("thumbcache_1024.dbx"));
        assert!(!p.matches("iconcache_1.db"));
        let e = NamePattern::new("MEMORY.DMP");
        assert!(e.matches("memory.dmp"));
        assert!(!e.matches("memory.dmp.bak"));
        let t = NamePattern::new("~*.tmp");
        assert!(t.matches("~wrd0001.tmp"));
        assert!(!t.matches("~.tm"));
    }

    #[test]
    fn size_calculation() {
        let t = TempDir::new("size");
        t.file("a.bin", 100);
        t.file("sub/b.bin", 250);
        t.file("sub/deep/c.bin", 50);
        let (bytes, count) = measure(&[Rule::dir(&t.0, "")]);
        assert_eq!((bytes, count), (400, 3));
        // Não recursivo: só a.bin.
        let (bytes, count) = measure(&[Rule::flat(&t.0, "", &["*.bin"])]);
        assert_eq!((bytes, count), (100, 1));
        // Raiz repetida não conta duas vezes.
        let (bytes, _) = measure(&[Rule::dir(&t.0, ""), Rule::dir(&t.0, "")]);
        assert_eq!(bytes, 400);
    }

    #[test]
    fn age_filtering() {
        let t = TempDir::new("age");
        let old = t.file("old.log", 10);
        t.file("new.log", 20);
        let old_other = t.file("old.txt", 30);
        set_age_days(&old, 20);
        set_age_days(&old_other, 20);
        let rule = Rule::dir(&t.0, "").with_patterns(&["*.log"]).older_than(14);
        let mut found = Vec::new();
        walk_rule(&rule, |f| {
            found.push(f.path);
            true
        });
        assert_eq!(found, vec![old.clone()]);
        let now = now_unix();
        let m = mtime_unix(&fs::metadata(&old).unwrap());
        assert!(rule.accepts(&old, now, m));
        assert!(!rule.accepts(&old, now, Some(now)));
        assert!(!rule.accepts(&old_other, now, m));
        assert!(!rule.accepts(Path::new(r"C:\elsewhere\old.log"), now, m));
    }

    #[test]
    fn protected_paths_are_skipped() {
        let t = TempDir::new("prot");
        t.file("ok.tmp", 10);
        let steam = t.file(r"Steam\steamapps\shadercache\x.bin", 10);
        let faceit = t.file(r"FACEIT\log.tmp", 10);
        let rule = Rule::dir(&t.0, "");
        let (bytes, count) = measure(std::slice::from_ref(&rule));
        assert_eq!((bytes, count), (10, 1));
        let mut stats = DeleteStats::default();
        clean_rule(&rule, &mut stats, || {});
        assert_eq!(stats.deleted, 1);
        assert!(steam.exists() && faceit.exists());
        assert!(delete_file(&steam).is_err());
        // Raiz protegida: nada é varrido.
        let (_, count) = measure(&[Rule::dir(&t.0, "Steam")]);
        assert_eq!(count, 0);
    }

    #[test]
    fn clean_removes_files_and_empty_dirs() {
        let t = TempDir::new("clean");
        t.file("a.tmp", 10);
        let ro = t.file("x/y/ro.tmp", 5);
        let mut perms = fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro, perms).unwrap();
        let mut stats = DeleteStats::default();
        clean_rule(&Rule::dir(&t.0, ""), &mut stats, || {});
        assert_eq!((stats.deleted, stats.freed, stats.skipped), (2, 15, 0));
        assert!(t.0.exists());
        assert!(!t.0.join("x").exists());
    }

    #[test]
    fn locked_files_are_skipped() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = TempDir::new("lock");
        let p = t.file("locked.tmp", 10);
        t.file("free.tmp", 7);
        // share_mode(0): ninguém mais pode abrir/apagar.
        let _h = fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        let mut stats = DeleteStats::default();
        clean_rule(&Rule::dir(&t.0, ""), &mut stats, || {});
        assert_eq!(stats.deleted, 1);
        assert_eq!(stats.freed, 7);
        // O arquivo bloqueado pode nem aparecer na varredura (metadata falha) ou ser pulado.
        assert!(p.exists());
    }

    /// Junção `link` -> `target` (não precisa de administrador). Só entre pastas do próprio teste.
    pub(crate) fn junction(link: &Path, target: &Path) {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(out.status.success(), "mklink /J falhou: {out:?}");
    }

    /// Nome 8.3 de `p`, se o volume gerar nomes curtos (senão `None`).
    pub(crate) fn short_path(p: &Path) -> Option<PathBuf> {
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let wide = windows::core::HSTRING::from(p.as_os_str());
        let mut buf = vec![0u16; 1024];
        // SAFETY: string terminada em zero e buffer do tamanho informado.
        let n = unsafe { GetShortPathNameW(&wide, Some(&mut buf)) } as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let s = PathBuf::from(OsString::from_wide(&buf[..n]));
        (s != p).then_some(s)
    }

    pub(crate) fn set_dir_age_days(dir: &Path, days: u64) {
        use std::os::windows::fs::FileTimesExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let f = fs::OpenOptions::new()
            .access_mode(ACCESS_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .unwrap();
        let ago = SystemTime::now() - Duration::from_secs(days * 86_400);
        f.set_times(fs::FileTimes::new().set_modified(ago).set_created(ago))
            .unwrap();
    }

    #[test]
    fn junction_swapped_into_a_parent_is_refused() {
        let root = TempDir::new("junc-root");
        let other = TempDir::new("junc-target");
        let victim = other.file("victim.tmp", 10);
        set_age_days(&victim, 5);
        // A varredura viu uma pasta real com o arquivo...
        let scanned = root.file(r"sub\victim.tmp", 10);
        // ...que foi trocada por uma junção para outra pasta antes da limpeza.
        fs::remove_dir_all(root.0.join("sub")).unwrap();
        junction(&root.0.join("sub"), &other.0);
        assert!(scanned.exists(), "o caminho antigo agora chega no arquivo do alvo");
        assert!(delete_file(&scanned).is_err());
        assert!(recycle_file(&scanned).is_err());
        let rule = Rule::dir(&root.0, "");
        assert!(rule.accepts(&scanned, now_unix(), Some(0)), "regra sozinha não basta");
        let mut stats = DeleteStats::default();
        clean_rule(&rule, &mut stats, || {});
        assert_eq!(stats.deleted, 0);
        assert!(victim.exists(), "arquivo fora da raiz nunca é apagado");
        // Link no próprio arquivo também é recusado.
        assert!(delete_file(&root.0.join("sub")).is_err());
        assert!(root.0.join("sub").exists() && victim.exists());
    }

    #[test]
    fn junction_above_root_is_resolved_before_the_dangerous_root_check() {
        let base = TempDir::new("junc-above");
        let personal = TempDir::new("junc-personal");
        fs::create_dir_all(personal.0.join("cache")).unwrap();
        junction(&base.0.join("link"), &personal.0);
        let rule = Rule::dir(base.0.join("link"), "cache");
        assert_eq!(rule.root.path, personal.0.join("cache"));
        assert!(rule.root.is_current(), "a base conhecida pode ser uma junção");
        let d = SensitiveDirs {
            exact_or_ancestor: vec![],
            whole_tree: vec![norm(&personal.0)],
        };
        assert!(is_dangerous_root_in(&rule.root.path, &d));
        assert!(
            !is_dangerous_root_in(&base.0.join(r"link\cache"), &d),
            "sem canonizar passaria"
        );
        // A própria raiz sendo junção: fica como veio e nada é varrido.
        let r2 = Rule::dir(&base.0, "link");
        assert_eq!(r2.root.path, base.0.join("link"));
        let (_, n) = measure(&[r2]);
        assert_eq!(n, 0);
    }

    #[test]
    fn rule_skips_junction_below_known_base() {
        let base = TempDir::new("rule-base");
        let other = TempDir::new("rule-target");
        let victim = other.file(r"DXCache\personal.txt", 10);
        junction(&base.0.join("NVIDIA"), &other.0);
        let rule = Rule::dir(&base.0, r"NVIDIA\DXCache");
        assert_eq!(measure(std::slice::from_ref(&rule)), (0, 0));
        let mut stats = DeleteStats::default();
        clean_rule(&rule, &mut stats, || {});
        assert_eq!(stats.deleted, 0);
        assert!(victim.exists());
    }

    #[test]
    fn short_names_and_trailing_dots_are_canonicalized() {
        let t = TempDir::new("short");
        let long = t.0.join("Documentos Pessoais Longos");
        t.file(r"Documentos Pessoais Longos\Temp\a.tmp", 10);
        let d = SensitiveDirs {
            exact_or_ancestor: vec![],
            whole_tree: vec![norm(&long)],
        };
        // Ponto no fim (o Windows ignora): é a mesma pasta.
        let dotted = PathBuf::from(format!("{}.", long.display()));
        assert_eq!(Rule::dir(&dotted, "").root.path, long);
        assert!(is_dangerous_root_in(&dotted, &d));
        assert!(is_dangerous_root_in(&Rule::dir(&dotted, "").root.path, &d));
        match short_path(&long) {
            Some(short) => {
                assert_eq!(Rule::dir(&short, "").root.path, long);
                assert_eq!(Rule::dir(&t.0, short.file_name().unwrap()).root.path, long);
                assert!(is_dangerous_root_in(&Rule::dir(&short, "Temp").root.path, &d));
                // A mesma pasta por dois nomes conta uma vez só.
                let (_, n) = measure(&[Rule::dir(&short, "Temp"), Rule::dir(&long, "Temp")]);
                assert_eq!(n, 1);
            }
            None => println!("volume sem nomes 8.3: parte do teste pulada"),
        }
    }

    #[test]
    fn temp_dir_detection() {
        assert!(is_temp_dir(Path::new(r"C:\Users\Ana\AppData\Local\Temp")));
        assert!(is_temp_dir(Path::new(r"C:\Users\Ana\AppData\Local\Temp\2")));
        assert!(is_temp_dir(Path::new(r"D:\tmp")));
        assert!(!is_temp_dir(Path::new(r"C:\Jogos\CS")));
        assert!(!is_temp_dir(Path::new(r"C:\Users\Ana\Templates")));
    }

    #[test]
    fn prune_keeps_new_empty_dirs_when_rule_has_min_age() {
        let t = TempDir::new("prune-age");
        fs::create_dir_all(t.0.join("nova")).unwrap();
        fs::create_dir_all(t.0.join("velha")).unwrap();
        set_dir_age_days(&t.0.join("velha"), 5);
        let old = t.file(r"esvaziada\x.tmp", 1);
        set_age_days(&old, 5);
        let mut stats = DeleteStats::default();
        clean_rule(&Rule::dir(&t.0, "").older_than(1), &mut stats, || {});
        assert_eq!(stats.deleted, 1);
        assert!(t.0.join("nova").exists(), "pasta vazia recém-criada fica");
        assert!(!t.0.join("velha").exists(), "pasta vazia antiga sai");
        assert!(!t.0.join("esvaziada").exists(), "pasta esvaziada por esta limpeza sai");
    }

    #[test]
    fn remove_empty_parents_stops_at_root() {
        let t = TempDir::new("parents");
        let f = t.file(r"Cache\a\b\c.bin", 1);
        fs::remove_file(&f).unwrap();
        let root = t.0.join("Cache");
        remove_empty_parents(f.parent().unwrap(), &RuleRoot::new(&t.0, Path::new("Cache")));
        assert!(root.exists());
        assert!(!root.join("a").exists());
    }
}
