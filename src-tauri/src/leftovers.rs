//! Restos de um programa recém-desinstalado (desinstalação completa da tela Apps).
//!
//! Antes de abrir o desinstalador, `Identity::capture` guarda quem é o programa. Só depois que a entrada
//! dele some de "Programas e Recursos" a limpeza pode começar. A tela devolve ids da última revisão
//! ou as opções da limpeza automática, nunca caminhos.
//!
//! Regra de ouro: **na dúvida, não mostra.** Uma pasta só entra se for a pasta de instalação registrada ou se
//! tiver o nome do programa (igual, não parecido) numa raiz conhecida, se nada instalado casar com ela
//! (`InstalledIndex`, a mesma base das pastas órfãs do Deep Scan) e se passar pelas exclusões fixas e por
//! `safety`. Cada item é conferido de novo, do zero, logo antes de sair.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::KEY_READ;

use crate::cleanup::CleanupReport;
use crate::cleanup::fsutil;
use crate::cleanup::sources;
use crate::deepscan::orphans::{self, CandidateRoot, InstalledIndex, Keep, Match, RootKind};
use crate::deepscan::registry::{self, PathState, RegGroupDef, RegTarget};
use crate::error::{AppError, AppResult};
use crate::repair::paths::{is_fixed_drive, local_parts};
use crate::safety::{self, ProcessBlock};
use crate::util::expand_env;
use crate::util::registry::Hive;

/// Nome menor que isso não diz de qual programa é.
const MIN_NAME: usize = 3;
const MAX_KEYS: usize = 5_000;
const MAX_KEY_DEPTH: u32 = 32;

pub(crate) mod classes;

// ---------------------------------------------------------------------------
// Programas em que a desinstalação completa não é oferecida
// ---------------------------------------------------------------------------

/// Por que a opção Completa não vale para um programa (o texto fica no frontend).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CompleteBlock {
    Runtime,
    Driver,
    Windows,
    Security,
    Game,
    FreeBoost,
    /// Navegadores, mensageiros, senhas, ferramentas de desenvolvimento ou nome que não identifica nada.
    Unsupported,
}

/// O que o registro diz do programa.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts<'a> {
    pub name: &'a str,
    pub publisher: &'a str,
    pub version: Option<&'a str>,
    /// `InstallLocation` registrada.
    pub install_location: Option<&'a str>,
    /// Pasta deduzida do ícone ou do desinstalador, quando não há `InstallLocation`.
    pub derived_dir: Option<&'a Path>,
    pub icon: Option<&'a Path>,
}

impl Facts<'_> {
    fn dir(&self) -> Option<PathBuf> {
        self.install_location
            .map(PathBuf::from)
            .or_else(|| self.derived_dir.map(Path::to_path_buf))
    }
}

/// `.pak` que o Chromium leva dentro de todo app Electron/CEF: recursos da interface, não dados de jogo.
fn is_chromium_pak(path: &Path, name_lower: &str) -> bool {
    let in_dir = |dir: &str| {
        path.parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case(dir))
    };
    let known = matches!(
        name_lower,
        "resources.pak" | "cef.pak" | "cef_extensions.pak" | "devtools_resources.pak"
    ) || ["chrome_", "cef_"]
        .iter()
        .filter_map(|p| name_lower.strip_prefix(p)?.strip_suffix("_percent.pak"))
        .any(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // `Content\Paks` é da Unreal, com qualquer nome.
    !in_dir("paks") && (known || in_dir("locales"))
}

/// Arquivo que só jogos trazem (motor, Steamworks, EOS, GOG).
fn is_game_file(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(name.as_str(), "unityplayer.dll" | ".egstore" | "gameassembly.dll")
        || name.starts_with("steam_api")
        || name.starts_with("eossdk")
        || name.starts_with("goggame-")
        || name.ends_with(".uproject")
        || (name.ends_with(".pak") && !is_chromium_pak(path, &name))
}

/// Só o topo da pasta, mais `Content\Paks` (nele ou em `<Jogo>\`), onde a Unreal guarda os dados.
fn has_game_files(dir: &Path) -> bool {
    let is_unreal = |d: &Path| d.join(r"Content\Paks").is_dir();
    is_unreal(dir)
        || fs::read_dir(dir).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let path = e.path();
                is_game_file(&path) || is_unreal(&path)
            })
        })
}

pub(crate) fn complete_block(f: &Facts) -> Option<CompleteBlock> {
    if f.name.to_lowercase().contains("freeboost") {
        return Some(CompleteBlock::FreeBoost);
    }
    let dir = f.dir();
    let dir_text = dir.as_deref().map(|d| d.to_string_lossy().into_owned());
    let exe = f
        .icon
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned());
    if let Some(block) = safety::program_block(f.name, f.publisher, exe.as_deref(), dir_text.as_deref()) {
        return Some(match block {
            ProcessBlock::AntiCheat | ProcessBlock::Game | ProcessBlock::Launcher => CompleteBlock::Game,
            ProcessBlock::Security => CompleteBlock::Security,
            ProcessBlock::Windows => CompleteBlock::Windows,
            ProcessBlock::Hardware => CompleteBlock::Driver,
            _ => CompleteBlock::Unsupported,
        });
    }
    let texts = [f.name, f.publisher, dir_text.as_deref().unwrap_or("")];
    if registry::excluded(&texts) || dir.as_deref().is_some_and(has_game_files) {
        return Some(CompleteBlock::Game);
    }
    (orphans::is_excluded_name(f.name) || Names::new(f.name, f.publisher, f.version, &[]).product.is_empty())
        .then_some(CompleteBlock::Unsupported)
}

// ---------------------------------------------------------------------------
// Nomes
// ---------------------------------------------------------------------------

/// Palavras do nome: minúsculas, sem acento, sem sufixo de empresa e arquitetura. `Notepad++` e `Notepad`
/// continuam diferentes, e "beta" conta: é outra edição.
fn name_words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace('+', "plus")
        .replace('#', "sharp")
        .chars()
        .map(orphans::fold_char)
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && (*w == "beta" || !orphans::STOP_WORDS.contains(w)))
        .map(str::to_string)
        .collect()
}

/// (palavras do nome, versão no fim): `7-Zip 24.08 (x64)` -> (`7 zip`, `24 08`). Número no meio fica.
fn split_name(s: &str) -> (Vec<String>, Vec<String>) {
    let mut base = name_words(s);
    let end = base
        .iter()
        .rposition(|w| !orphans::is_version_word(w))
        .map_or(0, |i| i + 1);
    let versions = base.split_off(end);
    (base, versions)
}

fn name_key(s: &str) -> String {
    split_name(s).0.concat()
}

pub(crate) fn product_name_matches(name: &str, publisher: &str, version: Option<&str>, candidate: &str) -> bool {
    Names::new(name, publisher, version, &[]).matches(candidate) == Some(true)
}

/// Como o programa pode se chamar em pastas e chaves.
#[derive(Debug, Clone, Default)]
struct Names {
    /// Nome completo, como o programa se registrou.
    full: String,
    /// Nome igual ao do produto, com ou sem o fabricante na frente.
    product: Vec<String>,
    /// Nome curto que o próprio programa registrou (`vlc`): vale, mas o item vem desmarcado.
    aliases: Vec<String>,
    vendors: Vec<String>,
    versions: HashSet<String>,
}

impl Names {
    fn new(name: &str, publisher: &str, version: Option<&str>, registered: &[String]) -> Self {
        let long_enough = |s: &String| s.chars().count() >= MIN_NAME;
        let (mut words, in_name) = split_name(name);
        let vendor = name_key(publisher);
        let full = words.concat();
        let mut product = vec![full.clone()];
        let vendor_words = split_name(publisher).0;
        if !vendor_words.is_empty() && words.len() > vendor_words.len() && words.starts_with(&vendor_words) {
            words.drain(..vendor_words.len());
            product.push(words.concat());
        }
        product.retain(long_enough);
        // Só o começo do nome do produto serve ("vlc" de "VLC media player"), nunca o fabricante sozinho.
        let prefixes: Vec<String> = (1..words.len()).map(|n| words[..n].concat()).collect();
        let aliases = registered
            .iter()
            .filter(|r| !orphans::is_excluded_name(r) && !orphans::is_shared_component(r))
            .map(|r| name_key(r))
            .filter(|k| long_enough(k) && *k != vendor && prefixes.contains(k) && !product.contains(k))
            .collect();
        let versions = in_name
            .into_iter()
            .chain(name_words(version.unwrap_or_default()))
            .map(|v| v.trim_start_matches('v').to_string())
            .collect();
        Self {
            full,
            product,
            aliases,
            vendors: Some(vendor).filter(long_enough).into_iter().collect(),
            versions,
        }
    }

    /// `Some(true)` = nome igual ao do produto; `Some(false)` = nome curto registrado por ele.
    fn matches(&self, folder: &str) -> Option<bool> {
        let (base, versions) = split_name(folder);
        // Pasta de outra versão ("App 2" quando saiu o "App 3") não é deste programa.
        let same_version = versions.iter().all(|v| {
            let v = v.trim_start_matches('v').trim_end_matches("bit");
            matches!(v, "64" | "32" | "86") || self.versions.contains(v)
        });
        let key = base.concat();
        if !same_version {
            None
        } else if self.product.contains(&key) {
            Some(true)
        } else {
            self.aliases.contains(&key).then_some(false)
        }
    }

    /// Dentro da pasta do fabricante, um nome genérico ("Acme Updater" -> `Acme\Updater`) pode ser de todos os
    /// produtos dele: só vale se for o nome completo do programa.
    fn is_shared_component(&self, folder: &str) -> bool {
        orphans::is_shared_component(folder) && name_key(folder) != self.full
    }

    fn is_vendor(&self, folder: &str) -> bool {
        self.vendors.contains(&name_key(folder))
    }

    fn exact_product(&self, display: &str, candidate: &str) -> bool {
        self.matches(candidate) == Some(true)
            && (display.eq_ignore_ascii_case(candidate)
                || display
                    .get(..candidate.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(candidate))
                    && display.get(candidate.len()..).is_some_and(|tail| {
                        tail.starts_with(char::is_whitespace)
                            && name_words(tail).iter().all(|word| orphans::is_version_word(word))
                    }))
    }
}

// ---------------------------------------------------------------------------
// Identidade guardada antes de abrir o desinstalador
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct Identity {
    /// Id do programa na lista (`<origem>|<subchave>`).
    pub id: String,
    pub name: String,
    names: Names,
    /// Pasta de instalação, só se passou por `install_dir`.
    install_dir: Option<PathBuf>,
    /// Executáveis registrados ou com o nome do produto, guardados pelo caminho e pelos metadados.
    exes: HashMap<String, (u64, u64, u64)>,
}

impl Identity {
    pub(crate) fn capture(id: &str, facts: &Facts) -> Self {
        Self::capture_with(id, facts, &orphans::system_roots())
    }

    fn capture_with(id: &str, facts: &Facts, roots: &[CandidateRoot]) -> Self {
        let sub = id.split_once('|').map_or("", |(_, sub)| sub);
        let stem = |p: &Path| p.file_stem().map(|n| n.to_string_lossy().into_owned());
        let mut registered: Vec<String> = facts.icon.and_then(stem).into_iter().collect();
        if !orphans::is_guid_like(sub) {
            registered.push(sub.trim_end_matches("_is1").to_string());
        }
        let base = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        registered.extend(facts.dir().as_deref().and_then(base));
        let mut names = Names::new(facts.name, facts.publisher, facts.version, &registered);
        let install_dir = install_dir(facts, &names, roots);
        // `Arquivos de Programas\<Fabricante>\<Produto>`: a pasta de cima também nomeia o fabricante.
        if let Some(parent) = install_dir.as_deref().and_then(Path::parent)
            && parent
                .parent()
                .is_some_and(|p| roots.iter().any(|r| orphans::lower(&r.root.path) == orphans::lower(p)))
            && let Some(vendor) = base(parent).filter(|v| !orphans::is_excluded_name(v))
        {
            names.vendors.push(name_key(&vendor));
        }
        names.vendors.retain(|v| v.chars().count() >= MIN_NAME);
        let mut exes = HashMap::new();
        if let Some(dir) = &install_dir {
            let _ = orphans::inspect_tree(dir, None, &AtomicBool::new(false), &AtomicU64::new(0), |p, m| {
                let known = facts.icon.is_some_and(|icon| orphans::lower(icon) == orphans::lower(p))
                    || p.parent() == Some(dir.as_path())
                        && stem(p).is_some_and(|name| names.matches(&name) == Some(true));
                if let Some(exe) = exe_identity(p, m).filter(|_| known) {
                    exes.insert(orphans::lower(p), exe);
                }
            });
        }
        Self {
            id: id.to_string(),
            name: facts.name.to_string(),
            names,
            install_dir,
            exes,
        }
    }

    /// `path` (já expandido) aponta para dentro da pasta de instalação.
    fn owns(&self, path: &str) -> bool {
        let Some(dir) = &self.install_dir else {
            return false;
        };
        let path = path.trim().trim_matches('"').replace('/', "\\").to_lowercase();
        local_parts(&path).is_some() && orphans::is_inside(&path, &orphans::lower(dir))
    }
}

fn exe_identity(path: &Path, m: &fs::Metadata) -> Option<(u64, u64, u64)> {
    use std::os::windows::fs::MetadataExt;

    (m.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
        .then(|| (m.creation_time(), m.last_write_time(), m.len()))
}

/// A pasta é o próprio caminho real dela: sem link/junção, nome curto ou unidade trocada em nenhum nível.
fn is_real_dir(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !fsutil::is_reparse(&m))
        && fsutil::canonical(dir).is_some_and(|c| orphans::lower(&c) == orphans::lower(dir))
}

fn is_local_fixed(dir: &Path) -> bool {
    let text = dir.to_string_lossy();
    local_parts(&text).is_some() && text.get(..3).is_some_and(is_fixed_drive)
}

/// Só caminho: `safety`, raízes conhecidas (ou acima delas), pastas pessoais e exclusões fixas.
fn is_allowed_path(dir: &Path, roots: &[CandidateRoot]) -> bool {
    is_allowed_path_in(dir, roots, fsutil::is_dangerous_root(dir))
}

fn is_allowed_path_in(dir: &Path, roots: &[CandidateRoot], dangerous: bool) -> bool {
    let l = orphans::lower(dir);
    dir.file_name()
        .is_some_and(|n| !orphans::is_excluded_name(&n.to_string_lossy()))
        && safety::ensure_path_allowed(&dir.to_string_lossy()).is_ok()
        && !dangerous
        && !orphans::is_inside(&l, &orphans::lower(&sources::win_dir()))
        && !roots.iter().any(|r| {
            let root = orphans::lower(&r.root.path);
            root == l || orphans::is_inside(&root, &l)
        })
}

/// A pasta de instalação registrada pode vir errada: só vale se for local, real e tiver cara de ser do
/// programa (o nome dele ou, na `InstallLocation`, o executável dele dentro).
fn install_dir(facts: &Facts, names: &Names, roots: &[CandidateRoot]) -> Option<PathBuf> {
    let raw = facts.dir()?;
    let text = raw.to_string_lossy().replace('/', "\\");
    let dir = PathBuf::from(text.trim().trim_end_matches('\\'));
    let named = dir
        .file_name()
        .is_some_and(|n| names.matches(&n.to_string_lossy()).is_some());
    let has_icon = facts.install_location.is_some()
        && facts
            .icon
            .is_some_and(|i| i.is_file() && i.parent().is_some_and(|p| orphans::lower(p) == orphans::lower(&dir)));
    ((named || has_icon)
        && is_local_fixed(&dir)
        && is_allowed_path(&dir, roots)
        && !registry::excluded(&[&dir.to_string_lossy()])
        && is_real_dir(&dir))
    .then_some(dir)
}

// ---------------------------------------------------------------------------
// Onde procurar (o sistema real ou, nos testes, pastas temporárias e uma chave de teste)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexScope {
    /// Tudo o que está instalado (sem as referências mortas que o próprio programa deixou).
    Full,
    /// Só programas instalados e processos: barato, para reconferir item por item.
    Volatile,
}

type ReadTarget = dyn Fn(&Path) -> Option<String>;
type Recycle = dyn Fn(&Path) -> io::Result<()>;

struct ShortcutDir {
    path: PathBuf,
    /// Níveis de subpasta (0 = só a própria pasta).
    depth: u8,
    needs_admin: bool,
}

struct Env {
    roots: Vec<CandidateRoot>,
    shortcuts: Vec<ShortcutDir>,
    /// Chaves `Software` onde os programas guardam configurações.
    software: Vec<(Hive, String)>,
    classes: String,
    documents: Option<fsutil::RuleRoot>,
    toast: Option<fsutil::RuleRoot>,
    /// Grupos do Deep Scan cujos achados podem apontar para a pasta de instalação.
    groups: Vec<RegGroupDef>,
    elevated: bool,
    backup_dir: PathBuf,
    index: Box<dyn Fn(IndexScope) -> InstalledIndex>,
    /// A entrada do programa continua fora de "Programas e Recursos".
    entry_gone: Box<dyn Fn(&str) -> bool>,
    shortcut_target: Box<ReadTarget>,
    recycle: Box<Recycle>,
}

const SOFTWARE_BASES: &[(Hive, &str)] = &[
    (Hive::Hkcu, "Software"),
    (Hive::Hklm, "SOFTWARE"),
    (Hive::Hklm, r"SOFTWARE\WOW6432Node"),
];

/// Chaves de `Software` que não são de um programa.
const RESERVED_KEYS: &[&str] = &[
    "classes",
    "clients",
    "microsoft",
    "odbc",
    "partner",
    "policies",
    "registeredapplications",
    "wow6432node",
    "appdatalow",
    // Camadas do Vulkan e afins são carregadas dentro dos jogos.
    "khronos",
    "openssh",
    "windows",
    "netscape",
];

/// `Software\<Produto>` ou `Software\<Fabricante>\<Produto>`, fora das chaves reservadas e excluídas.
fn software_parts<'a>(base: &str, key: &'a str) -> Option<Vec<&'a str>> {
    let head = key.get(..base.len())?;
    let rest = key[base.len()..].strip_prefix('\\')?;
    let parts: Vec<&str> = rest.split('\\').collect();
    (head.eq_ignore_ascii_case(base)
        && parts.len() <= 2
        && parts.iter().all(|p| {
            !p.trim().is_empty() && !RESERVED_KEYS.contains(&p.to_lowercase().as_str()) && !orphans::is_excluded_name(p)
        })
        && !registry::excluded(&[rest]))
    .then_some(parts)
}

/// Chaves que a tela Restauração aceita de volta num backup de árvore feito por aqui.
pub(crate) fn is_restorable_key(hive: Hive, key: &str) -> bool {
    SOFTWARE_BASES
        .iter()
        .any(|(h, base)| *h == hive && software_parts(base, key).is_some())
        || (hive == Hive::Hkcu && classes::class_key(classes::BASE, key).is_some())
}

impl Env {
    fn system() -> Self {
        use windows::Win32::UI::Shell::{
            FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Programs, FOLDERID_PublicDesktop,
        };
        let shortcuts = [
            (&FOLDERID_Programs, 3, false),
            (&FOLDERID_CommonPrograms, 3, true),
            (&FOLDERID_Desktop, 0, false),
            (&FOLDERID_PublicDesktop, 0, true),
        ]
        .into_iter()
        .filter_map(|(id, depth, needs_admin)| {
            Some(ShortcutDir {
                path: fsutil::canonical(&sources::known_folder(id)?)?,
                depth,
                needs_admin,
            })
        })
        .collect();
        let roots = orphans::system_roots();
        let index_roots = roots.clone();
        let links = crate::apps::LnkReader::new();
        Self {
            roots,
            shortcuts,
            software: SOFTWARE_BASES.iter().map(|(h, b)| (*h, b.to_string())).collect(),
            classes: classes::BASE.to_string(),
            documents: sources::known_folder(&FOLDERID_Documents).map(|d| fsutil::RuleRoot::new(&d, Path::new(""))),
            toast: sources::local_appdata()
                .map(|p| fsutil::RuleRoot::new(&p, Path::new(r"ToastNotificationManagerCompat\Apps"))),
            groups: registry::reg_groups()
                .into_iter()
                .filter(|g| matches!(g.id, "reg_uninstall" | "reg_run" | "reg_app_paths"))
                .collect(),
            elevated: crate::util::is_elevated(),
            backup_dir: crate::util::backups_dir(),
            index: Box::new(move |scope| match scope {
                IndexScope::Full => orphans::collect_live(&index_roots),
                IndexScope::Volatile => orphans::collect_volatile(&index_roots),
            }),
            entry_gone: Box::new(crate::programs::entry_gone),
            shortcut_target: Box::new(move |lnk| links.target_path(lnk)),
            recycle: Box::new(crate::backups::recycle_bin),
        }
    }
}

// ---------------------------------------------------------------------------
// Itens
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LeftoverKind {
    Folder,
    Shortcut,
    Registry,
}

/// Um resto mostrado na revisão.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftover {
    pub id: String,
    pub path: String,
    pub kind: LeftoverKind,
    /// `None` no registro.
    pub size_bytes: Option<u64>,
    /// Vem marcado: ligação certa com o programa, sem sinal de dados pessoais.
    pub selected: bool,
    /// Pode ter arquivos do usuário.
    pub personal: bool,
    /// Só sai com o FreeBoost aberto como administrador.
    pub needs_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverReview {
    pub id: String,
    pub program: String,
    pub items: Vec<Leftover>,
}

/// Por que um item ficou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeptReason {
    Reinstalled,
    InUse,
    Changed,
    NeedsAdmin,
    /// A Lixeira recusou: o item continua no lugar.
    RecycleFailed,
    Failed,
    Cancelled,
    UncertainOwner,
    SettingsAndData,
    CleanupDisabled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptLeftover {
    pub path: String,
    pub reason: KeptReason,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverResult {
    pub removed: Vec<String>,
    pub recycled_bytes: u64,
    pub kept: Vec<KeptLeftover>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomaticOptions {
    remove_leftovers: bool,
    pub(crate) remove_data: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AutomaticCleanup {
    Blocked,
    Unverified,
    Failed,
    Finished {
        result: LeftoverResult,
        #[serde(rename = "reviewAvailable")]
        review_available: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Folder(PathBuf),
    Shortcut(PathBuf),
    Registry(RegTarget),
}

/// Conteúdo no momento da revisão: se mudar até a remoção, o item fica.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Fingerprint {
    size: u64,
    entries: u64,
    newest: u64,
}

/// Resultado de conferir um item.
#[derive(Debug)]
struct Judged {
    strong: bool,
    personal: bool,
    needs_admin: bool,
    data: bool,
    print: Fingerprint,
}

struct Found {
    view: Leftover,
    target: Target,
    print: Fingerprint,
    automatic_reason: Option<KeptReason>,
}

struct Review {
    id: String,
    identity: Identity,
    items: Vec<Found>,
}

/// Pastas que costumam guardar coisas do usuário (forma `name_words` junta).
const PERSONAL_DIRS: &[&str] = &[
    "backup",
    "backups",
    "capturas",
    "database",
    "databases",
    "documentos",
    "documents",
    "downloads",
    "exports",
    "gravacoes",
    "indexeddb",
    "libraries",
    "library",
    "localstorage",
    "media",
    "modelos",
    "music",
    "mydocuments",
    "notas",
    "notes",
    "perfis",
    "photos",
    "pictures",
    "playlists",
    "presets",
    "profile",
    "profiles",
    "project",
    "projects",
    "projetos",
    "recordings",
    "savedgames",
    "saves",
    "screenshots",
    "session",
    "sessions",
    "templates",
    "userdata",
    "videos",
    "workspace",
    "workspaces",
];

/// Documentos, projetos, bancos de dados, mídia e chaves.
const PERSONAL_EXTENSIONS: &[&str] = &[
    "3gp", "accdb", "aep", "ai", "als", "aup", "aup3", "avi", "bak", "blend", "cpr", "cr2", "csv", "db", "db3", "doc",
    "docx", "dwg", "dxf", "eml", "flac", "flp", "heic", "jpeg", "jpg", "kdbx", "key", "kra", "m4a", "mdb", "mkv",
    "mov", "mp3", "mp4", "nef", "odp", "ods", "odt", "ost", "ovpn", "pdf", "pem", "ppk", "ppt", "pptx", "prproj",
    "psd", "pst", "raw", "rtf", "skp", "sqlite", "sqlite3", "wallet", "wav", "xcf", "xls", "xlsx",
];

/// Só binários de programa. Arquivos de configuração ou de tipo desconhecido são dados.
const PROGRAM_EXTENSIONS: &[&str] = &["exe", "dll", "ocx", "cpl", "sys"];

fn is_personal(name: &str, is_dir: bool) -> bool {
    let l = name.to_lowercase();
    if orphans::looks_like_game_data(&l) {
        return true;
    }
    if is_dir {
        PERSONAL_DIRS.contains(&name_words(&l).concat().as_str())
    } else {
        l == "wallet.dat"
            || l.rsplit_once('.')
                .is_some_and(|(_, ext)| PERSONAL_EXTENSIONS.contains(&ext))
    }
}

// ---------------------------------------------------------------------------
// Conferência de cada item (a mesma na busca e logo antes de apagar)
// ---------------------------------------------------------------------------

struct Judge<'a> {
    env: &'a Env,
    who: &'a Identity,
    /// Todos precisam concordar que nada instalado usa o item.
    indexes: Vec<&'a InstalledIndex>,
    cancel: &'a AtomicBool,
}

impl Judge<'_> {
    /// Outra versão, edição ou cópia do programa continua instalada.
    fn other_installed(&self) -> bool {
        self.indexes.iter().any(|i| i.has_program(&self.who.name))
    }

    fn unused(&self, path: &Path) -> bool {
        self.indexes.iter().all(|i| i.match_folder(path) == Match::None)
    }

    /// Raiz e pasta de fabricante (`None` = direto na raiz) de uma pasta.
    fn locate(&self, path: &Path) -> Option<(&CandidateRoot, Option<String>)> {
        let parent = path.parent()?;
        let find = |p: &Path| {
            let l = orphans::lower(p);
            self.env.roots.iter().find(|r| orphans::lower(&r.root.path) == l)
        };
        if let Some(root) = find(parent) {
            return Some((root, None));
        }
        let vendor = parent.file_name()?.to_string_lossy().into_owned();
        Some((find(parent.parent()?)?, Some(vendor)))
    }

    fn special_folder(&self, root: Option<&fsutil::RuleRoot>, path: &Path) -> bool {
        let Some(root) = root else { return false };
        root.is_current()
            && path
                .parent()
                .is_some_and(|p| orphans::lower(p) == orphans::lower(&root.path))
            && path.file_name().is_some_and(|n| {
                self.who.names.exact_product(&self.who.name, &n.to_string_lossy())
                    && !self.who.names.is_shared_component(&n.to_string_lossy())
            })
    }

    fn folder(&self, path: &Path) -> Result<Judged, KeptReason> {
        let is_install = self
            .who
            .install_dir
            .as_deref()
            .is_some_and(|d| orphans::lower(d) == orphans::lower(path));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let matched = self.who.names.matches(&name);
        let located = self.locate(path);
        let documents = self.special_folder(self.env.documents.as_ref(), path);
        let toast = self.special_folder(self.env.toast.as_ref(), path);
        if !is_install && !documents && !toast {
            let Some((root, vendor)) = &located else {
                return Err(KeptReason::Changed);
            };
            let vendor_ok = vendor.as_deref().is_none_or(|v| {
                self.who.names.is_vendor(v)
                    && !orphans::is_excluded_name(v)
                    && !self.who.names.is_shared_component(&name)
            });
            let texts = [name.as_str(), vendor.as_deref().unwrap_or("")];
            if matched.is_none() || !vendor_ok || registry::excluded(&texts) || !root.contains_real_dir(path) {
                return Err(KeptReason::Changed);
            }
        }
        let dangerous = if documents {
            fsutil::is_dangerous_program_documents(path, &self.env.documents.as_ref().unwrap().path)
        } else {
            fsutil::is_dangerous_root(path)
        };
        if !is_local_fixed(path) || !is_allowed_path_in(path, &self.env.roots, dangerous) || !is_real_dir(path) {
            return Err(KeptReason::Changed);
        }
        if self.other_installed() || !self.unused(path) {
            return Err(KeptReason::InUse);
        }
        let mut print = Fingerprint::default();
        let (mut personal, mut game, mut uncertain_files) = (documents, false, false);
        let mut has_data_files = false;
        let ins = orphans::inspect_tree(path, None, self.cancel, &AtomicU64::new(0), |p, m| {
            use std::os::windows::fs::MetadataExt;
            print.entries += 1;
            print.newest = print.newest.max(m.last_write_time()).max(m.creation_time());
            // A própria pasta tem o nome do programa, não de um conteúdo.
            if p != path {
                let n = p.file_name().unwrap_or_default().to_string_lossy();
                personal |= is_personal(&n, m.is_dir());
                game |= is_game_file(p);
                has_data_files |= !m.is_dir()
                    && !p
                        .extension()
                        .is_some_and(|ext| PROGRAM_EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known)));
                uncertain_files |=
                    exe_identity(p, m).is_some_and(|id| self.who.exes.get(&orphans::lower(p)) != Some(&id));
                uncertain_files |=
                    toast && (p.parent() != Some(path) || !m.is_file() || !n.eq_ignore_ascii_case("Icon.png"));
            }
        })
        .map_err(|k| match k {
            Keep::Cancelled => KeptReason::Cancelled,
            _ => KeptReason::Changed,
        })?;
        print.size = ins.size;
        if game {
            return Err(KeptReason::Changed);
        }
        if self.indexes.iter().any(|i| i.runs_from(&ins.exes)) {
            return Err(KeptReason::InUse);
        }
        let data = personal
            || (!toast
                && (has_data_files
                    || (!is_install && located.as_ref().is_some_and(|(r, _)| r.kind == RootKind::Data))));
        Ok(Judged {
            strong: matched == Some(true) && !uncertain_files,
            personal,
            needs_admin: located.as_ref().is_some_and(|(r, _)| r.needs_admin) && !self.env.elevated,
            data,
            print,
        })
    }

    /// Atalho quebrado cujo destino ficava na pasta de instalação.
    fn shortcut(&self, path: &Path) -> Result<Judged, KeptReason> {
        let m = fs::symlink_metadata(path).map_err(|_| KeptReason::Changed)?;
        let dir = self
            .env
            .shortcuts
            .iter()
            .filter(|d| orphans::is_inside(&orphans::lower(path), &orphans::lower(&d.path)))
            .max_by_key(|d| d.path.as_os_str().len())
            .ok_or(KeptReason::Changed)?;
        let target = (self.env.shortcut_target)(path)
            .filter(|t| self.who.owns(t) && registry::check_path(t) == PathState::Missing);
        let Some(target) = target.filter(|_| m.is_file() && !fsutil::is_reparse(&m)) else {
            return Err(KeptReason::Changed);
        };
        if !self.unused(Path::new(&target)) {
            return Err(KeptReason::InUse);
        }
        if safety::ensure_path_allowed(&path.to_string_lossy()).is_err() {
            return Err(KeptReason::Changed);
        }
        Ok(Judged {
            strong: true,
            personal: false,
            needs_admin: dir.needs_admin && !self.env.elevated,
            data: false,
            print: Fingerprint {
                size: m.len(),
                entries: 1,
                newest: fsutil::mtime_unix(&m).unwrap_or(0).unsigned_abs(),
            },
        })
    }

    fn registry(&self, t: &RegTarget) -> Result<Judged, KeptReason> {
        if safety::ensure_registry_allowed(&t.key).is_err() {
            return Err(KeptReason::Changed);
        }
        let (print, data) = match classes::class_key(&self.env.classes, &t.key) {
            Some(kind) => (self.class_registration(t, kind)?, false),
            None => match self.broken_reference(t) {
                Some(print) => (print, false),
                None => (self.software_key(t)?, true),
            },
        };
        Ok(Judged {
            strong: true,
            personal: false,
            needs_admin: t.hive == Hive::Hklm && !self.env.elevated,
            data,
            print,
        })
    }

    /// Run, App Paths e entrada de desinstalação que apontam para a pasta de instalação, sem o arquivo.
    fn broken_references(&self) -> Vec<RegTarget> {
        self.env
            .groups
            .iter()
            .flat_map(|g| {
                g.run_scan()
                    .into_iter()
                    .filter(|f| {
                        let path = expand_env(&f.reason.path);
                        self.who.owns(&path) && self.unused(Path::new(&path))
                    })
                    .map(|f| RegTarget {
                        hive: f.hive,
                        key: f.key,
                        value: f.value,
                    })
                    .filter(|t| g.allows(t))
            })
            .collect()
    }

    fn broken_reference(&self, t: &RegTarget) -> Option<Fingerprint> {
        if !self.broken_references().contains(t) {
            return None;
        }
        match &t.value {
            Some(v) => {
                let key = registry::open(t.hive, &t.key)?;
                let raw = crate::util::registry::read_raw_value(&key, v).ok()?;
                Some(Fingerprint {
                    size: raw.bytes.len() as u64,
                    entries: 1,
                    newest: 0,
                })
            }
            None => key_fingerprint(&registry::open(t.hive, &t.key)?).ok(),
        }
    }

    fn software_key(&self, t: &RegTarget) -> Result<Fingerprint, KeptReason> {
        let parts = self
            .env
            .software
            .iter()
            .filter(|(h, _)| *h == t.hive && t.value.is_none())
            .find_map(|(_, base)| software_parts(base, &t.key))
            .ok_or(KeptReason::Changed)?;
        let named = match parts.as_slice() {
            [product] => self.who.names.matches(product) == Some(true),
            [vendor, product] => {
                self.who.names.is_vendor(vendor)
                    && self.who.names.matches(product) == Some(true)
                    && !self.who.names.is_shared_component(product)
            }
            _ => false,
        };
        if !named {
            return Err(KeptReason::Changed);
        }
        if self.other_installed() || !parts.last().is_some_and(|p| self.unused(Path::new(p))) {
            return Err(KeptReason::InUse);
        }
        let key = registry::open(t.hive, &t.key).ok_or(KeptReason::Changed)?;
        key_fingerprint(&key)
    }
}

/// Lê a chave inteira. Falha se for grande demais, ilegível ou se citar um executável que ainda existe
/// (outra cópia do programa usa a chave).
fn key_fingerprint(key: &RegKey) -> Result<Fingerprint, KeptReason> {
    fn walk(key: &RegKey, depth: u32, out: &mut Fingerprint) -> Result<(), KeptReason> {
        let info = key.query_info().map_err(|_| KeptReason::Changed)?;
        let written = &*info.last_write_time;
        out.newest = out
            .newest
            .max((u64::from(written.dwHighDateTime) << 32) | u64::from(written.dwLowDateTime));
        out.entries += 1 + u64::from(info.values);
        if out.entries > MAX_KEYS as u64 || depth > MAX_KEY_DEPTH {
            return Err(KeptReason::Changed);
        }
        for (_, value) in registry::string_values(key) {
            if registry::exe_from_command(&expand_env(&value))
                .is_some_and(|p| p.to_lowercase().ends_with(".exe") && registry::check_path(&p) == PathState::Present)
            {
                return Err(KeptReason::InUse);
            }
        }
        for sub in key.enum_keys() {
            let sub = sub.map_err(|_| KeptReason::Changed)?;
            let sub = key
                .open_subkey_with_flags(sub, KEY_READ)
                .map_err(|_| KeptReason::Changed)?;
            walk(&sub, depth + 1, out)?;
        }
        Ok(())
    }
    let mut out = Fingerprint::default();
    walk(key, 0, &mut out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// Busca
// ---------------------------------------------------------------------------

fn subkeys(hive: Hive, key: &str) -> Vec<String> {
    registry::open(hive, key)
        .map(|k| k.enum_keys().flatten().collect())
        .unwrap_or_default()
}

fn list_shortcuts(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if fsutil::is_reparse(&m) {
            continue;
        }
        if m.is_dir() {
            if depth > 0 {
                list_shortcuts(&e.path(), depth - 1, out);
            }
        } else if e.file_name().to_string_lossy().to_lowercase().ends_with(".lnk") {
            out.push(e.path());
        }
    }
}

fn folder_candidates(env: &Env, who: &Identity) -> Vec<PathBuf> {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut out: Vec<PathBuf> = who.install_dir.iter().filter(|d| d.is_dir()).cloned().collect();
    for root in env.roots.iter().filter(|r| r.root.is_current()) {
        for dir in orphans::list_dirs(&root.root.path) {
            let n = name(&dir);
            if who.names.is_vendor(&n) {
                out.extend(
                    orphans::list_dirs(&dir)
                        .into_iter()
                        .filter(|p| who.names.matches(&name(p)).is_some()),
                );
            }
            if who.names.matches(&n).is_some() {
                out.push(dir);
            }
        }
    }
    for root in [&env.documents, &env.toast]
        .into_iter()
        .flatten()
        .filter(|r| r.is_current())
    {
        out.extend(
            orphans::list_dirs(&root.path)
                .into_iter()
                .filter(|p| who.names.exact_product(&who.name, &name(p))),
        );
    }
    // A pasta de fora primeiro: as de dentro dela não viram itens repetidos.
    out.sort_by_key(|p| (p.as_os_str().len(), orphans::lower(p)));
    out.dedup_by_key(|p| orphans::lower(p));
    out
}

fn software_candidates(env: &Env, who: &Identity) -> Vec<RegTarget> {
    let mut out = Vec::new();
    for (hive, base) in &env.software {
        let mut add = |key: String| {
            out.push(RegTarget {
                hive: *hive,
                key,
                value: None,
            });
        };
        for top in subkeys(*hive, base) {
            let key = format!(r"{base}\{top}");
            if who.names.is_vendor(&top) && software_parts(base, &key).is_some() {
                for sub in subkeys(*hive, &key) {
                    if who.names.matches(&sub) == Some(true) {
                        add(format!(r"{key}\{sub}"));
                    }
                }
            }
            if who.names.matches(&top) == Some(true) {
                add(key);
            }
        }
    }
    out
}

fn is_covered(target: &Target, found: &[Found]) -> bool {
    found.iter().any(|f| match (&f.target, target) {
        (Target::Folder(outer), Target::Folder(inner)) => {
            orphans::is_inside(&orphans::lower(inner), &orphans::lower(outer))
        }
        (Target::Registry(outer), Target::Registry(inner)) => {
            outer == inner
                || (outer.value.is_none()
                    && outer.hive == inner.hive
                    && orphans::is_inside(&inner.key.to_lowercase(), &outer.key.to_lowercase()))
        }
        _ => false,
    })
}

/// `None` = cancelada.
fn scan(
    env: &Env,
    who: &Identity,
    cancel: &AtomicBool,
    automatic: Option<AutomaticOptions>,
    mut in_use: Option<&mut Vec<KeptLeftover>>,
) -> Option<Vec<Found>> {
    let index = (env.index)(IndexScope::Full);
    let judge = Judge {
        env,
        who,
        indexes: vec![&index],
        cancel,
    };
    let mut targets: Vec<Target> = folder_candidates(env, who).into_iter().map(Target::Folder).collect();
    if who.install_dir.is_some() {
        for dir in &env.shortcuts {
            let mut links = Vec::new();
            list_shortcuts(&dir.path, dir.depth, &mut links);
            targets.extend(links.into_iter().map(Target::Shortcut));
        }
        targets.extend(judge.broken_references().into_iter().map(Target::Registry));
    }
    targets.extend(software_candidates(env, who).into_iter().map(Target::Registry));
    targets.extend(judge.class_candidates().into_iter().map(Target::Registry));

    let mut found: Vec<Found> = Vec::new();
    for target in targets {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if is_covered(&target, &found) {
            continue;
        }
        let (kind, path) = describe(&target);
        let j = match judge_target(&judge, &target) {
            Ok(j) => j,
            Err(reason) => {
                if matches!(reason, KeptReason::InUse | KeptReason::UncertainOwner)
                    && let Some(report) = in_use.as_mut()
                {
                    report.push(KeptLeftover { path, reason });
                }
                continue;
            }
        };
        let automatic_reason = automatic.and_then(|options| automatic_keep(&judge, &target, &j, options));
        found.push(Found {
            view: Leftover {
                id: found.len().to_string(),
                path,
                size_bytes: (kind != LeftoverKind::Registry).then_some(j.print.size),
                kind,
                selected: j.strong && !j.personal && !j.needs_admin,
                personal: j.personal,
                needs_admin: j.needs_admin,
            },
            target,
            print: j.print,
            automatic_reason,
        });
    }
    (!cancel.load(Ordering::Relaxed)).then_some(found)
}

fn automatic_keep(judge: &Judge, target: &Target, j: &Judged, options: AutomaticOptions) -> Option<KeptReason> {
    let other_copy = match target {
        Target::Folder(path) => {
            // Uma pasta com o mesmo nome em outro local de instalação pode ser uma cópia portátil.
            judge
                .locate(path)
                .is_some_and(|(root, _)| root.kind == RootKind::Install)
                && judge
                    .who
                    .install_dir
                    .as_ref()
                    .is_none_or(|install| orphans::lower(install) != orphans::lower(path))
        }
        _ => judge.other_installed(),
    };
    options.keep_reason(j, other_copy)
}

impl AutomaticOptions {
    fn keep_reason(self, item: &Judged, other_copy: bool) -> Option<KeptReason> {
        if !self.remove_leftovers {
            Some(KeptReason::CleanupDisabled)
        } else if !item.strong {
            Some(KeptReason::UncertainOwner)
        } else if item.needs_admin {
            Some(KeptReason::NeedsAdmin)
        } else if other_copy {
            Some(KeptReason::InUse)
        } else {
            (item.data && !self.remove_data).then_some(KeptReason::SettingsAndData)
        }
    }
}

fn describe(target: &Target) -> (LeftoverKind, String) {
    match target {
        Target::Folder(p) => (LeftoverKind::Folder, p.to_string_lossy().into_owned()),
        Target::Shortcut(p) => (LeftoverKind::Shortcut, p.to_string_lossy().into_owned()),
        Target::Registry(t) => (
            LeftoverKind::Registry,
            registry::display(t.hive, &t.key, t.value.as_deref()),
        ),
    }
}

fn judge_target(judge: &Judge, target: &Target) -> Result<Judged, KeptReason> {
    match target {
        Target::Folder(p) => judge.folder(p),
        Target::Shortcut(p) => judge.shortcut(p),
        Target::Registry(t) => judge.registry(t),
    }
}

// ---------------------------------------------------------------------------
// Remoção
// ---------------------------------------------------------------------------

fn is_gone(target: &Target) -> bool {
    let missing = |p: &Path| fs::symlink_metadata(p).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    match target {
        Target::Folder(p) | Target::Shortcut(p) => missing(p),
        Target::Registry(t) => match (t.hive.root().open_subkey_with_flags(&t.key, KEY_READ), &t.value) {
            (Err(e), _) => e.kind() == io::ErrorKind::NotFound,
            (Ok(k), Some(v)) => k.get_raw_value(v).is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
            (Ok(_), None) => false,
        },
    }
}

/// Confere tudo de novo e remove um item. Devolve os bytes que foram para a Lixeira.
fn remove_one(judge: &Judge, item: &Found, automatic: Option<AutomaticOptions>) -> Result<u64, KeptReason> {
    let check = || {
        if !(judge.env.entry_gone)(&judge.who.id) {
            return Err(KeptReason::Reinstalled);
        }
        let j = judge_target(judge, &item.target)?;
        if j.needs_admin {
            Err(KeptReason::NeedsAdmin)
        } else if j.print != item.print {
            Err(KeptReason::Changed)
        } else if let Some(reason) = automatic.and_then(|options| automatic_keep(judge, &item.target, &j, options)) {
            Err(reason)
        } else {
            Ok(j.print.size)
        }
    };
    let env = judge.env;
    match &item.target {
        Target::Folder(path) => {
            let mut outcome = Err(KeptReason::Changed);
            // A pasta fica aberta da conferência até a Lixeira: não dá para trocá-la por uma junção no meio.
            let _ = fsutil::with_verified_dir(path, |path, guard| {
                outcome = check().and_then(|size| {
                    fsutil::verify_dir_handle(path, guard).map_err(|_| KeptReason::Changed)?;
                    (env.recycle)(path).map_err(|_| KeptReason::RecycleFailed)?;
                    Ok(size)
                });
                Ok(())
            });
            outcome
        }
        Target::Shortcut(path) => {
            let mut outcome = Err(KeptReason::Changed);
            // Conferido com o arquivo já aberto, como na pasta.
            let _ = fsutil::recycle_file_with(path, |p| {
                outcome = check().and_then(|size| {
                    (env.recycle)(p).map_err(|_| KeptReason::RecycleFailed)?;
                    Ok(size)
                });
                Ok(())
            });
            outcome
        }
        Target::Registry(t) => {
            check()?;
            // Exporta o .reg antes; sem backup que a tela Restauração aceite, nada é apagado.
            let mut report = CleanupReport::default();
            let mut refused = None;
            registry::delete_targets_checked(std::slice::from_ref(t), &env.backup_dir, &mut report, |_| {
                refused = check().err();
                refused.is_none()
            });
            if report.deleted_files == 1 {
                if t.hive == Hive::Hkcu && t.value.is_none() {
                    classes::prune_empty_clsid(&env.classes, &t.key);
                }
                Ok(0)
            } else {
                Err(refused.unwrap_or(KeptReason::Failed))
            }
        }
    }
}

fn remove(env: &Env, review: &Review, ids: &HashSet<String>, cancel: &AtomicBool) -> LeftoverResult {
    remove_items(env, review, Some(ids), cancel, None)
}

fn remove_items(
    env: &Env,
    review: &Review,
    ids: Option<&HashSet<String>>,
    cancel: &AtomicBool,
    automatic: Option<AutomaticOptions>,
) -> LeftoverResult {
    let mut out = LeftoverResult::default();
    let full = (env.index)(IndexScope::Full);
    for item in review
        .items
        .iter()
        .filter(|i| ids.is_none_or(|ids| ids.contains(&i.view.id)))
    {
        if is_gone(&item.target) {
            // O próprio desinstalador terminou de apagar.
            if automatic.is_none() {
                out.removed.push(item.view.path.clone());
            }
            continue;
        }
        let result = if let Some(reason) = item.automatic_reason {
            Err(reason)
        } else if cancel.load(Ordering::Relaxed) {
            Err(KeptReason::Cancelled)
        } else if !(env.entry_gone)(&review.identity.id) {
            Err(KeptReason::Reinstalled)
        } else {
            let now = (env.index)(IndexScope::Volatile);
            let judge = Judge {
                env,
                who: &review.identity,
                indexes: vec![&full, &now],
                cancel,
            };
            remove_one(&judge, item, automatic)
        };
        match result {
            Ok(bytes) => {
                out.recycled_bytes += bytes;
                out.removed.push(item.view.path.clone());
            }
            Err(reason) => out.kept.push(KeptLeftover {
                path: item.view.path.clone(),
                reason,
            }),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Estado e comandos
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Inner {
    /// Programas já desinstalados à espera da busca.
    ready: HashMap<String, Ready>,
    /// Busca ou remoção em andamento: (id do programa, cancelamento).
    running: Option<(String, Arc<AtomicBool>)>,
    review: Option<Review>,
    next_review: u64,
    uninstalling: HashSet<String>,
    automatic_uninstalling: bool,
    assistant: Option<(String, Arc<AtomicBool>)>,
    attempts: HashMap<String, u64>,
    exiting: bool,
}

struct Ready {
    identity: Identity,
    kept: Option<HashSet<String>>,
}

#[derive(Default, Clone)]
pub struct LeftoverState {
    inner: Arc<Mutex<Inner>>,
    /// Um trabalho por vez: uma busca cancelada ainda leva um instante para parar, e a próxima espera por ela.
    work: Arc<Mutex<()>>,
}

/// Libera a vez ao terminar, mesmo se o trabalho entrar em pânico.
struct Running {
    state: LeftoverState,
    cancel: Arc<AtomicBool>,
}

pub(crate) struct UninstallTurn {
    state: LeftoverState,
    id: String,
    automatic: bool,
    pub(crate) attempt: u64,
    pub(crate) assistant_stopped: Arc<AtomicBool>,
}

impl Drop for UninstallTurn {
    fn drop(&mut self) {
        let mut inner = self.state.lock();
        inner.uninstalling.remove(&self.id);
        if self.automatic {
            inner.automatic_uninstalling = false;
            inner.assistant = None;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.state.lock().running = None;
    }
}

impl LeftoverState {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn begin_uninstall(&self, id: &str, automatic: bool) -> AppResult<UninstallTurn> {
        let mut inner = self.lock();
        if inner.automatic_uninstalling
            || inner.uninstalling.contains(id)
            || (automatic && !inner.uninstalling.is_empty())
            || inner.running.is_some()
            || inner.review.is_some()
            || inner.exiting
        {
            return Err(AppError::Msg(t!("apps.programs.uninstallBusy").into_owned()));
        }
        inner.ready.remove(id);
        inner.uninstalling.insert(id.to_string());
        inner.automatic_uninstalling = automatic;
        let assistant_stopped = Arc::new(AtomicBool::new(false));
        if automatic {
            inner.assistant = Some((id.to_string(), assistant_stopped.clone()));
        }
        let attempt = inner.attempts.entry(id.to_string()).or_default();
        *attempt += 1;
        Ok(UninstallTurn {
            state: self.clone(),
            id: id.to_string(),
            automatic,
            attempt: *attempt,
            assistant_stopped,
        })
    }

    pub(crate) fn stop_assistant(&self, id: &str) {
        let inner = self.lock();
        if let Some((active, stop)) = &inner.assistant
            && active == id
        {
            stop.store(true, Ordering::Release);
        }
    }

    pub(crate) fn run_automatic(&self, who: Identity, options: AutomaticOptions) -> AutomaticCleanup {
        self.automatic_with(Env::system, who, options)
    }

    fn automatic_with(
        &self,
        make_env: impl FnOnce() -> Env,
        who: Identity,
        options: AutomaticOptions,
    ) -> AutomaticCleanup {
        let _turn = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        let running = {
            let mut inner = self.lock();
            if !inner.automatic_uninstalling || !inner.uninstalling.contains(&who.id) || inner.exiting {
                return AutomaticCleanup::Failed;
            }
            self.start(&mut inner, &who.id)
        };
        let env = make_env();
        if !(env.entry_gone)(&who.id) {
            return AutomaticCleanup::Unverified;
        }
        let mut in_use = Vec::new();
        let Some(items) = scan(&env, &who, &running.cancel, Some(options), Some(&mut in_use)) else {
            return AutomaticCleanup::Failed;
        };
        let review = Review {
            identity: who,
            id: String::new(),
            items,
        };
        let mut result = remove_items(&env, &review, None, &running.cancel, Some(options));
        let review_available = !result.kept.is_empty() && !running.cancel.load(Ordering::Relaxed);
        if review_available {
            let kept = result.kept.iter().map(|item| item.path.clone()).collect();
            self.lock().ready.insert(
                review.identity.id.clone(),
                Ready {
                    identity: review.identity,
                    kept: Some(kept),
                },
            );
        }
        result.kept.extend(in_use);
        AutomaticCleanup::Finished {
            result,
            review_available,
        }
    }

    /// A espera tardia de uma tentativa anterior não pode liberar dados de uma nova desinstalação.
    pub(crate) fn finish_uninstall(&self, id: &str, attempt: u64, who: Option<Identity>) -> bool {
        let mut inner = self.lock();
        if inner.attempts.get(id) != Some(&attempt) || inner.exiting {
            return false;
        }
        if let Some(who) = who {
            inner.ready.insert(
                who.id.clone(),
                Ready {
                    identity: who,
                    kept: None,
                },
            );
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn set_ready(&self, who: Identity) {
        self.lock().ready.insert(
            who.id.clone(),
            Ready {
                identity: who,
                kept: None,
            },
        );
    }

    /// Outra desinstalação do mesmo programa começou, ou a tela fechou a revisão dele.
    pub(crate) fn forget(&self, program: &str) {
        let mut inner = self.lock();
        inner.ready.remove(program);
        if let Some((id, cancel)) = &inner.running
            && id == program
        {
            cancel.store(true, Ordering::Relaxed);
        }
        if inner.review.as_ref().is_some_and(|r| r.identity.id == program) {
            inner.review = None;
        }
    }

    pub(crate) fn cancel_on_exit(&self) {
        let mut inner = self.lock();
        inner.exiting = true;
        if let Some((_, cancel)) = &inner.running {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn start(&self, inner: &mut Inner, program: &str) -> Running {
        let cancel = Arc::new(AtomicBool::new(false));
        inner.running = Some((program.to_string(), cancel.clone()));
        Running {
            state: self.clone(),
            cancel,
        }
    }

    fn run_scan(&self, env: impl FnOnce() -> Env, program: &str) -> AppResult<LeftoverReview> {
        let _turn = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        let (running, Ready { identity: who, kept }) = {
            let mut inner = self.lock();
            if !inner.uninstalling.is_empty() || inner.exiting {
                return Err(expired());
            }
            let who = inner.ready.remove(program).ok_or_else(expired)?;
            let running = self.start(&mut inner, program);
            inner.review = None;
            (running, who)
        };
        let mut items = scan(&env(), &who, &running.cancel, None, None).ok_or_else(expired)?;
        if let Some(kept) = kept {
            items.retain(|item| kept.contains(&item.view.path));
            for item in &mut items {
                item.view.selected = false;
            }
        }
        let mut inner = self.lock();
        // Fechada entre o fim da busca e aqui: `forget` já não acharia a revisão para descartar.
        if running.cancel.load(Ordering::Relaxed) {
            drop(inner);
            return Err(expired());
        }
        inner.next_review += 1;
        let id = inner.next_review.to_string();
        let view = LeftoverReview {
            id: id.clone(),
            program: who.name.clone(),
            items: items.iter().map(|i| i.view.clone()).collect(),
        };
        inner.review = (!items.is_empty()).then_some(Review {
            id,
            identity: who,
            items,
        });
        drop(inner);
        Ok(view)
    }

    fn run_remove(&self, env: impl FnOnce() -> Env, review: &str, ids: Vec<String>) -> AppResult<LeftoverResult> {
        let _turn = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        let ids: HashSet<String> = ids.into_iter().collect();
        let (running, review) = {
            let mut inner = self.lock();
            if !inner.uninstalling.is_empty() || inner.exiting {
                return Err(expired());
            }
            let known = inner.review.as_ref().filter(|r| {
                r.id == review && !ids.is_empty() && ids.iter().all(|id| r.items.iter().any(|i| i.view.id == *id))
            });
            let program = known.map(|r| r.identity.id.clone()).ok_or_else(expired)?;
            let running = self.start(&mut inner, &program);
            // Vale uma vez só: outra remoção exige outra revisão.
            let review = inner.review.take().ok_or_else(expired)?;
            (running, review)
        };
        Ok(remove(&env(), &review, &ids, &running.cancel))
    }
}

fn expired() -> AppError {
    AppError::Msg(t!("apps.leftovers.expired").into_owned())
}

/// Procura os restos de um programa que acabou de sair pela desinstalação completa.
#[tauri::command]
pub async fn leftovers_scan(state: tauri::State<'_, LeftoverState>, program: String) -> AppResult<LeftoverReview> {
    let state = state.inner().clone();
    crate::util::blocking(move || state.run_scan(Env::system, &program)).await
}

/// Remove os itens escolhidos da última revisão (só ids; os caminhos ficam no backend).
#[tauri::command]
pub async fn leftovers_remove(
    state: tauri::State<'_, LeftoverState>,
    review: String,
    items: Vec<String>,
) -> AppResult<LeftoverResult> {
    let state = state.inner().clone();
    crate::util::blocking(move || state.run_remove(Env::system, &review, items)).await
}

/// Fecha a revisão de um programa: cancela a busca e esquece tudo sobre ele.
#[tauri::command]
pub fn leftovers_discard(state: tauri::State<'_, LeftoverState>, program: String) {
    state.forget(&program);
}

#[cfg(test)]
mod tests;
