//! Deep Scan: varredura profunda de arquivos inúteis e entradas órfãs do registro.
//! DONO: agente "limpeza". Contrato público NÃO deve mudar sem atualizar o frontend.
//!
//! Evento emitido durante a varredura: `deepscan://progress` com payload `DeepScanProgress`.
//!
//! Idioma: o resultado fica em memória (`state.last` e o store do frontend) e pode ser mostrado depois
//! de trocar o idioma. Por isso nomes/descrições de grupos, motivos dos itens e fases do progresso
//! saem como códigos (id do grupo, `RegReasonCode`, código da fase) e o frontend traduz
//! (`src/locales/*/deepscan.json`). Só mensagens de erro/relatório usam `t!` (`locales/deepscan.yml`).

mod files;
pub(crate) mod orphans;
pub(crate) mod registry;

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{Emitter, Manager};

use crate::cleanup::CleanupReport;
use crate::cleanup::fsutil::{self, DeleteStats, FoundFile, Visit};
use crate::error::{AppError, AppResult};
use crate::progress::{Reporter as OperationReporter, Update};
use files::FileGroupDef;
use orphans::OrphanScan;
use registry::RegGroupDef;

pub const PROGRESS_EVENT: &str = "deepscan://progress";

/// Intervalo mínimo entre eventos de progresso.
const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);
/// Máximo de itens mostrados por grupo na resposta (o resto fica só em `state.last`).
const PREVIEW_ITEMS: usize = 500;
/// Limite de memória: máximo de itens guardados por grupo.
const MAX_ITEMS_PER_GROUP: usize = 250_000;
/// Código da fase de registro no progresso (as fases de arquivos usam o id do grupo).
const PHASE_REGISTRY: &str = "registry";
/// Código da fase final no progresso.
const PHASE_DONE: &str = "done";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeepScanGroupKind {
    Files,
    Registry,
    /// Pastas inteiras (pastas órfãs de programas), enviadas para a Lixeira.
    Folders,
}

/// Por que um item de registro ou uma pasta é órfã (o frontend traduz pelo código: `reasons.<code>`).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegReasonCode {
    /// Pasta que nenhum programa, app da Store, serviço ou item de inicialização instalado usa.
    OrphanFolder,
    /// Como `OrphanFolder`, mas remover exige administrador (e o FreeBoost não está elevado).
    OrphanFolderNeedsAdmin,
    /// Entrada de "Programas e Recursos" cujos arquivos sumiram.
    ProgramUninstalled,
    /// Executável citado (MuiCache, App Paths) não existe mais.
    MissingExecutable,
    /// Item de inicialização (Run) aponta para arquivo inexistente.
    BrokenStartup,
    /// Contador de SharedDLLs de arquivo inexistente.
    MissingSharedFile,
}

/// Motivo de um item de registro: código + os dados que o texto mostra.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegReason {
    pub code: RegReasonCode,
    /// Caminho que não existe mais (pastas órfãs: a própria pasta).
    pub path: String,
    /// Nome do programa (só `ProgramUninstalled`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepScanProgress {
    /// Código da fase: id do grupo de arquivos, `registry` ou `done` (traduzido no frontend).
    pub phase: &'static str,
    pub current_path: String,
    pub files_scanned: u64,
    pub bytes_found: u64,
    pub groups_done: usize,
    pub groups_total: usize,
    /// Percentual dos grupos concluídos, sem estimar o trabalho dentro de cada grupo.
    pub percent: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepScanItem {
    pub id: String,
    /// Caminho do arquivo ou chave/valor do registro.
    pub path: String,
    pub size_bytes: u64,
    /// Último acesso/modificação em segundos Unix.
    pub last_modified: Option<i64>,
    /// Só itens de registro. Itens de arquivo usam o motivo do grupo, traduzido no frontend pelo id do
    /// grupo (nada guardado por item; `Box` mantém o item pequeno nas listas de centenas de milhares).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Box<RegReason>>,
}

/// Nome e descrição do grupo vêm do frontend, pelo `id` (`groups.<id>` em `deepscan.json`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepScanGroup {
    pub id: String,
    pub kind: DeepScanGroupKind,
    /// Seguro para limpar sem revisar.
    pub safe: bool,
    /// Vem marcado na UI.
    pub default_selected: bool,
    pub total_bytes: u64,
    pub item_count: u64,
    /// O grupo passou do limite de itens: só os maiores foram guardados.
    pub truncated: bool,
    /// Prévia: no máximo 500 maiores itens do grupo.
    pub items: Vec<DeepScanItem>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeepScanResult {
    pub groups: Vec<DeepScanGroup>,
    pub total_bytes: u64,
    pub total_items: u64,
    pub duration_ms: u64,
}

/// Seleção enviada pelo frontend: grupos inteiros + itens avulsos (por id).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepScanSelection {
    pub group_ids: Vec<String>,
    pub item_ids: Vec<String>,
}

/// Estado gerenciado pelo Tauri (`app.manage`).
#[derive(Default)]
pub struct DeepScanState {
    pub cancel: AtomicBool,
    /// Resultado completo da última varredura (todos os itens, não só a prévia),
    /// usado para mapear ids -> caminhos na hora de limpar. Nunca confiar em
    /// caminhos vindos do frontend.
    pub last: Mutex<Option<DeepScanResult>>,
}

// ---------------------------------------------------------------------------
// Progresso
// ---------------------------------------------------------------------------

struct Reporter<'a> {
    emit: &'a mut dyn FnMut(DeepScanProgress),
    last: Option<Instant>,
    phase: &'static str,
    groups_done: usize,
    groups_total: usize,
    files_scanned: u64,
    bytes_found: u64,
}

impl<'a> Reporter<'a> {
    fn new(emit: &'a mut dyn FnMut(DeepScanProgress), groups_total: usize) -> Self {
        Self {
            emit,
            last: None,
            phase: "",
            groups_done: 0,
            groups_total,
            files_scanned: 0,
            bytes_found: 0,
        }
    }

    fn phase(&mut self, phase: &'static str) {
        self.phase = phase;
        self.send(String::new());
    }

    /// Emite no máximo a cada `PROGRESS_THROTTLE`.
    fn tick(&mut self, path: &Path) {
        if self.last.is_none_or(|t| t.elapsed() >= PROGRESS_THROTTLE) {
            self.send(path.to_string_lossy().into_owned());
        }
    }

    fn send(&mut self, current_path: String) {
        let percent = if self.groups_total == 0 {
            100.0
        } else {
            100.0 * self.groups_done as f32 / self.groups_total as f32
        };
        (self.emit)(DeepScanProgress {
            phase: self.phase,
            current_path,
            files_scanned: self.files_scanned,
            bytes_found: self.bytes_found,
            groups_done: self.groups_done,
            groups_total: self.groups_total,
            percent,
        });
        self.last = Some(Instant::now());
    }
}

// ---------------------------------------------------------------------------
// Varredura
// ---------------------------------------------------------------------------

impl DeepScanState {
    fn run_scan(&self, scan: impl FnOnce(&AtomicBool) -> AppResult<DeepScanResult>) -> AppResult<DeepScanResult> {
        check_cancel(&self.cancel)?;
        scan(&self.cancel)
    }
}

fn check_cancel(cancel: &AtomicBool) -> AppResult<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(AppError::Cancelled)
    } else {
        Ok(())
    }
}

fn build_file_group(def: &FileGroupDef, mut files: Vec<FoundFile>, truncated: bool) -> DeepScanGroup {
    files.sort_by_key(|f| std::cmp::Reverse(f.size));
    let total_bytes = files.iter().map(|f| f.size).sum();
    let items: Vec<DeepScanItem> = files
        .into_iter()
        .enumerate()
        .map(|(i, f)| DeepScanItem {
            id: format!("{}:{i}", def.id),
            path: f.path.to_string_lossy().into_owned(),
            size_bytes: f.size,
            last_modified: f.modified,
            reason: None,
        })
        .collect();
    DeepScanGroup {
        id: def.id.to_string(),
        kind: DeepScanGroupKind::Files,
        safe: def.safe,
        default_selected: def.default_selected,
        total_bytes,
        item_count: items.len() as u64,
        truncated,
        items,
    }
}

fn build_reg_group(def: &RegGroupDef, findings: Vec<registry::RegFinding>) -> DeepScanGroup {
    let items: Vec<DeepScanItem> = findings
        .into_iter()
        .enumerate()
        .map(|(i, f)| DeepScanItem {
            id: format!("{}:{i}", def.id),
            path: f.display(),
            size_bytes: 0,
            last_modified: f.modified,
            reason: Some(Box::new(f.reason)),
        })
        .collect();
    DeepScanGroup {
        id: def.id.to_string(),
        kind: DeepScanGroupKind::Registry,
        safe: false,
        default_selected: false,
        total_bytes: 0,
        item_count: items.len() as u64,
        truncated: false,
        items,
    }
}

/// Grupo das pastas órfãs: nunca vem marcado e cada pasta traz o próprio motivo.
fn build_orphan_group(mut found: Vec<orphans::OrphanFolder>) -> DeepScanGroup {
    found.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    let total_bytes = found.iter().map(|f| f.size).sum();
    let items: Vec<DeepScanItem> = found
        .into_iter()
        .enumerate()
        .map(|(i, f)| {
            let path = f.path.to_string_lossy().into_owned();
            DeepScanItem {
                id: format!("{}:{i}", orphans::GROUP_ID),
                reason: Some(Box::new(RegReason {
                    code: if f.needs_admin {
                        RegReasonCode::OrphanFolderNeedsAdmin
                    } else {
                        RegReasonCode::OrphanFolder
                    },
                    path: path.clone(),
                    program: None,
                })),
                path,
                size_bytes: f.size,
                last_modified: f.modified,
            }
        })
        .collect();
    DeepScanGroup {
        id: orphans::GROUP_ID.to_string(),
        kind: DeepScanGroupKind::Folders,
        safe: false,
        default_selected: false,
        total_bytes,
        item_count: items.len() as u64,
        truncated: false,
        items,
    }
}

fn folder_paths<'a>(dirs: impl IntoIterator<Item = &'a Path>) -> HashSet<String> {
    dirs.into_iter()
        .map(|d| fsutil::lower_str(d).trim_end_matches('\\').to_owned())
        .collect()
}

fn file_inside_folder(path: &Path, folders: &HashSet<String>) -> bool {
    let path = fsutil::lower_str(path);
    Path::new(&path)
        .ancestors()
        .skip(1)
        .any(|p| p.to_str().is_some_and(|p| folders.contains(p)))
}

/// Tira dos grupos de arquivos o que está dentro de uma pasta órfã (vai para a Lixeira junto com ela):
/// o tamanho não conta duas vezes e apagar um arquivo de dentro não muda a data da pasta antes da
/// re-checagem dela. Refaz ids (`<grupo>:<índice>`) e totais; grupos que ficam vazios saem.
fn drop_files_inside(groups: &mut Vec<DeepScanGroup>, dirs: &HashSet<String>) {
    for g in groups.iter_mut().filter(|g| g.kind == DeepScanGroupKind::Files) {
        let before = g.items.len();
        g.items.retain(|item| !file_inside_folder(Path::new(&item.path), dirs));
        if g.items.len() == before {
            continue;
        }
        for (i, it) in g.items.iter_mut().enumerate() {
            it.id = format!("{}:{i}", g.id);
        }
        g.total_bytes = g.items.iter().map(|it| it.size_bytes).sum();
        g.item_count = g.items.len() as u64;
    }
    groups.retain(|g| g.item_count > 0);
}

/// Junta até `cap` arquivos, ficando com os maiores (e não com os primeiros que aparecerem).
struct Largest {
    cap: usize,
    files: Vec<FoundFile>,
    /// (tamanho, posição em `files`), o menor no topo. Só é montado quando o limite estoura.
    smallest: BinaryHeap<Reverse<(u64, usize)>>,
}

/// O que `Largest::offer` fez com o arquivo.
enum Offer {
    Added,
    /// Entrou no lugar do menor, que sai da lista.
    Replaced(FoundFile),
    /// Não é maior que nenhum dos guardados.
    Rejected,
}

impl Largest {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            files: Vec::new(),
            smallest: BinaryHeap::new(),
        }
    }

    fn offer(&mut self, file: FoundFile) -> Offer {
        if self.files.len() < self.cap {
            self.files.push(file);
            return Offer::Added;
        }
        if self.smallest.is_empty() {
            self.smallest = self
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| Reverse((f.size, i)))
                .collect();
        }
        match self.smallest.peek_mut() {
            Some(mut top) if file.size > top.0.0 => {
                let index = top.0.1;
                top.0.0 = file.size;
                Offer::Replaced(std::mem::replace(&mut self.files[index], file))
            }
            _ => Offer::Rejected,
        }
    }
}

/// Núcleo da varredura (testável sem Tauri). Grupos vazios não entram no resultado.
fn scan_core(
    file_defs: &[FileGroupDef],
    orphan_scan: Option<&OrphanScan>,
    reg_defs: &[RegGroupDef],
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(DeepScanProgress),
) -> AppResult<DeepScanResult> {
    scan_capped(MAX_ITEMS_PER_GROUP, file_defs, orphan_scan, reg_defs, cancel, emit)
}

/// `scan_core` com o limite de itens por grupo (os testes usam um limite pequeno).
fn scan_capped(
    max_items: usize,
    file_defs: &[FileGroupDef],
    orphan_scan: Option<&OrphanScan>,
    reg_defs: &[RegGroupDef],
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(DeepScanProgress),
) -> AppResult<DeepScanResult> {
    let started = Instant::now();
    let mut rep = Reporter::new(
        emit,
        file_defs.len() + usize::from(orphan_scan.is_some()) + reg_defs.len(),
    );
    let mut groups = Vec::new();
    // Um arquivo só aparece no primeiro grupo que o encontrar.
    let mut seen: HashSet<String> = HashSet::new();
    // Entradas lidas do disco (inclui as que não casam com os filtros).
    let scanned = Arc::new(AtomicU64::new(0));

    for def in file_defs {
        check_cancel(cancel)?;
        rep.phase(def.id);
        let rules = fsutil::dedupe_rules(&def.rules);
        let mut largest = Largest::new(max_items);
        let mut truncated = false;
        for rule in rules {
            check_cancel(cancel)?;
            fsutil::walk_rule_visit(rule, Some(scanned.clone()), |v| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                rep.files_scanned = scanned.load(Ordering::Relaxed);
                match v {
                    Visit::Dir(dir) => rep.tick(dir),
                    Visit::File(f) => {
                        rep.tick(&f.path);
                        let key = fsutil::lower_str(&f.path);
                        if !seen.contains(&key) {
                            let size = f.size;
                            // No limite a varredura continua: um arquivo maior ainda pode aparecer.
                            match largest.offer(f) {
                                Offer::Added => {
                                    rep.bytes_found += size;
                                    seen.insert(key);
                                }
                                Offer::Replaced(out) => {
                                    truncated = true;
                                    rep.bytes_found = rep.bytes_found + size - out.size;
                                    seen.remove(&fsutil::lower_str(&out.path));
                                    seen.insert(key);
                                }
                                Offer::Rejected => truncated = true,
                            }
                        }
                    }
                }
                true
            });
        }
        check_cancel(cancel)?;
        if !largest.files.is_empty() {
            groups.push(build_file_group(def, largest.files, truncated));
        }
        rep.groups_done += 1;
    }
    drop(seen);

    if let Some(cfg) = orphan_scan {
        check_cancel(cancel)?;
        rep.phase(orphans::GROUP_ID);
        let found = orphans::scan(cfg, cancel, &scanned, &mut |_, path| {
            rep.files_scanned = scanned.load(Ordering::Relaxed);
            rep.tick(path);
        });
        check_cancel(cancel)?;
        rep.files_scanned = scanned.load(Ordering::Relaxed);
        if !found.is_empty() {
            let dirs = folder_paths(found.iter().map(|folder| folder.path.as_path()));
            drop_files_inside(&mut groups, &dirs);
            groups.push(build_orphan_group(found));
            // A pasta já inclui seus arquivos. Só divulgue o total quando as sobreposições saírem.
            rep.bytes_found = groups.iter().map(|group| group.total_bytes).sum();
        }
        rep.groups_done += 1;
    }

    if !reg_defs.is_empty() {
        rep.phase = PHASE_REGISTRY;
        for def in reg_defs {
            check_cancel(cancel)?;
            // Caminho atual = a primeira chave que o grupo analisa (texto sem idioma).
            let current = def
                .bases
                .first()
                .map(|(hive, base)| registry::display(*hive, base, None))
                .unwrap_or_default();
            rep.send(current);
            let findings = def.run_scan();
            rep.files_scanned += findings.len() as u64;
            if !findings.is_empty() {
                groups.push(build_reg_group(def, findings));
            }
            rep.groups_done += 1;
        }
        check_cancel(cancel)?;
    }

    rep.phase(PHASE_DONE);

    let total_bytes = groups.iter().map(|g| g.total_bytes).sum();
    let total_items = groups.iter().map(|g| g.item_count).sum();
    Ok(DeepScanResult {
        groups,
        total_bytes,
        total_items,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Cópia do resultado com no máximo `PREVIEW_ITEMS` itens (os maiores) por grupo.
fn preview_of(full: &DeepScanResult) -> DeepScanResult {
    DeepScanResult {
        groups: full
            .groups
            .iter()
            .map(|g| DeepScanGroup {
                id: g.id.clone(),
                kind: g.kind,
                safe: g.safe,
                default_selected: g.default_selected,
                total_bytes: g.total_bytes,
                item_count: g.item_count,
                truncated: g.truncated,
                items: g.items.iter().take(PREVIEW_ITEMS).cloned().collect(),
            })
            .collect(),
        total_bytes: full.total_bytes,
        total_items: full.total_items,
        duration_ms: full.duration_ms,
    }
}

// ---------------------------------------------------------------------------
// Limpeza
// ---------------------------------------------------------------------------

const SHADER_GROUP_ID: &str = "shader_cache";

/// Item a apagar, resolvido a partir de `state.last`.
#[derive(Debug, Clone)]
struct WorkItem {
    group_id: String,
    kind: DeepScanGroupKind,
    path: String,
}

/// Resolve grupos/itens selecionados contra o resultado guardado. Ids desconhecidos
/// são ignorados; nada vindo do frontend além dos ids é usado.
fn resolve_selection(result: &DeepScanResult, sel: &DeepScanSelection) -> Vec<WorkItem> {
    let mut out = Vec::new();
    let mut taken: HashSet<&str> = HashSet::new();
    let by_id: HashMap<&str, &DeepScanGroup> = result.groups.iter().map(|g| (g.id.as_str(), g)).collect();
    fn push(g: &DeepScanGroup, it: &DeepScanItem, out: &mut Vec<WorkItem>) {
        out.push(WorkItem {
            group_id: g.id.clone(),
            kind: g.kind,
            path: it.path.clone(),
        });
    }
    for gid in &sel.group_ids {
        if let Some(g) = by_id.get(gid.as_str()) {
            for it in &g.items {
                if taken.insert(it.id.as_str()) {
                    push(g, it, &mut out);
                }
            }
        }
    }
    for iid in &sel.item_ids {
        let Some((gid, idx)) = iid.rsplit_once(':') else {
            continue;
        };
        let (Some(g), Ok(idx)) = (by_id.get(gid), idx.parse::<usize>()) else {
            continue;
        };
        if let Some(it) = g.items.get(idx).filter(|it| it.id == *iid)
            && taken.insert(it.id.as_str())
        {
            push(g, it, &mut out);
        }
    }
    out
}

/// Apaga os itens resolvidos, re-checando cada um contra as regras do seu grupo
/// (raiz, nome, idade) e contra `safety.rs`.
fn clean_core(
    work: &[WorkItem],
    file_defs: &[FileGroupDef],
    orphan_scan: Option<&OrphanScan>,
    reg_defs: &[RegGroupDef],
    backup_dir: &Path,
    progress: &mut OperationReporter,
) -> CleanupReport {
    let mut report = CleanupReport::default();
    let mut stats = DeleteStats::default();
    let now = fsutil::now_unix();
    // pasta -> raízes onde a subida para remoção de pastas vazias deve parar
    let mut parents = HashMap::new();
    // (grupo, alvo, caminho exibido) — re-checados com uma varredura nova antes de apagar.
    let mut reg_work: Vec<(&RegGroupDef, registry::RegTarget, &str)> = Vec::new();
    let mut recycle_failed = 0u64;
    let mut shader_blocker = None;

    // Pastas órfãs primeiro, com o índice atualizado uma vez e o conteúdo re-checado pasta por pasta.
    let (folder_items, remaining): (Vec<_>, Vec<_>) = work
        .iter()
        .partition(|w| w.kind == DeepScanGroupKind::Folders && w.group_id == orphans::GROUP_ID);
    let folder_work: Vec<PathBuf> = folder_items.into_iter().map(|w| PathBuf::from(&w.path)).collect();
    let selected_folders = folder_paths(folder_work.iter().map(PathBuf::as_path));
    let mut folders = orphans::CleanOutcome::default();
    progress.stage(1, 2, "selectedItems");
    progress.items(0, work.len());
    if !folder_work.is_empty() {
        match orphan_scan {
            Some(cfg) => {
                let mut done = 0;
                folders = orphans::clean(cfg, &folder_work, &mut stats, || {
                    done += 1;
                    progress.items(done, work.len());
                });
            }
            None => {
                stats.skipped += folder_work.len() as u64;
                progress.items(folder_work.len(), work.len());
            }
        }
    }

    // A seleção pode intercalar arquivos de várias pastas de cache. Agrupa por caminho
    // para conferir a lista de processos uma vez por pasta, sem conferir a cada arquivo.
    let (mut shaders, other): (Vec<_>, Vec<_>) = remaining.into_iter().partition(|w| w.group_id == SHADER_GROUP_ID);
    shaders.sort_by_cached_key(|w| fsutil::lower_str(Path::new(&w.path)));
    let mut shader_root = None;
    for (done, w) in other.into_iter().chain(shaders).enumerate() {
        progress.items(folder_work.len() + done, work.len());
        let is_shader = w.group_id == SHADER_GROUP_ID;
        if is_shader && shader_blocker.is_some() {
            continue;
        }
        match w.kind {
            DeepScanGroupKind::Folders => stats.skipped += 1,
            DeepScanGroupKind::Files => {
                let Some(def) = file_defs.iter().find(|d| d.id == w.group_id) else {
                    stats.skipped += 1;
                    continue;
                };
                let path = PathBuf::from(&w.path);
                // Mesmo uma seleção antiga não autoriza exclusão permanente em uma pasta selecionada
                // para a Lixeira, inclusive quando a pasta mudou ou o Windows recusou a operação.
                if !selected_folders.is_empty() && file_inside_folder(&path, &selected_folders) {
                    continue;
                }
                let modified = match std::fs::symlink_metadata(&path) {
                    Ok(m) => fsutil::mtime_unix(&m),
                    Err(_) => continue, // já sumiu
                };
                let Some(rule) = def.rules.iter().find(|r| r.accepts(&path, now, modified)) else {
                    // Mudou desde a varredura (ex.: foi modificado recentemente): não apagar.
                    stats.skipped += 1;
                    continue;
                };
                if is_shader && shader_root != Some(&rule.root.path) {
                    shader_blocker = crate::cleanup::shader_blocker();
                    if shader_blocker.is_some() {
                        continue;
                    }
                    shader_root = Some(&rule.root.path);
                }
                let removed = if def.to_recycle_bin {
                    let result = fsutil::recycle_file(&path);
                    if result
                        .as_ref()
                        .is_err_and(|err| err.kind() != std::io::ErrorKind::NotFound)
                    {
                        recycle_failed += 1;
                    }
                    stats.record_recycled(result)
                } else {
                    stats.record(fsutil::delete_file(&path))
                };
                if removed
                    && rule.prune_empty_dirs
                    && let Some(parent) = path.parent()
                {
                    parents.entry(parent.to_path_buf()).or_insert((&rule.root, is_shader));
                }
            }
            DeepScanGroupKind::Registry => {
                let Some(def) = reg_defs.iter().find(|d| d.id == w.group_id) else {
                    stats.skipped += 1;
                    continue;
                };
                match registry::parse_display(&w.path, def.values) {
                    Some(t) if def.allows(&t) => reg_work.push((def, t, w.path.as_str())),
                    _ => stats.skipped += 1,
                }
            }
        }
    }

    progress.items(work.len(), work.len());
    progress.stage(2, 2, "finishCleanup");
    // Pastas mais profundas primeiro. Agrupa as pastas de shaders por raiz para verificar
    // novamente antes de removê-las, pois o jogo pode ter aberto durante a limpeza.
    let mut dirs: Vec<_> = parents.into_iter().collect();
    dirs.sort_by(|(a, (a_root, a_shader)), (b, (b_root, b_shader))| {
        a_shader
            .then_some(&a_root.path)
            .cmp(&b_shader.then_some(&b_root.path))
            .then_with(|| b.components().count().cmp(&a.components().count()))
    });
    let mut shader_root = None;
    for (dir, (root, is_shader)) in dirs {
        if is_shader {
            if shader_blocker.is_none() && shader_root != Some(&root.path) {
                shader_blocker = crate::cleanup::shader_blocker();
                shader_root = Some(&root.path);
            }
            if shader_blocker.is_some() {
                continue;
            }
        }
        fsutil::remove_empty_parents(&dir, root);
    }

    // Registro: entre a varredura e a limpeza o programa pode ter sido reinstalado ou o arquivo ter
    // voltado. Re-varre só os grupos envolvidos e apaga só o que continua órfão agora.
    let mut still_orphan: HashMap<&str, HashSet<String>> = HashMap::new();
    let mut reg_targets = Vec::new();
    for (def, t, shown) in reg_work {
        let fresh = still_orphan
            .entry(def.id)
            .or_insert_with(|| def.run_scan().iter().map(|f| f.display()).collect());
        if fresh.contains(shown) {
            reg_targets.push(t);
        } else {
            stats.skipped += 1;
        }
    }

    report.add_stats(&stats);
    report.errors.extend(shader_blocker);
    if recycle_failed > 0 {
        report.errors.push(recycle_failed_message(recycle_failed));
    }
    if folders.recycle_failed > 0 {
        report
            .errors
            .push(plural_message("deepscan.folderRecycleFailed", folders.recycle_failed));
    }
    if folders.needs_admin > 0 {
        report
            .errors
            .push(plural_message("deepscan.foldersNeedAdmin", folders.needs_admin));
    }
    if !reg_targets.is_empty() {
        registry::delete_targets(&reg_targets, backup_dir, &mut report);
    }
    report
}

fn recycle_failed_message(count: u64) -> String {
    plural_message("deepscan.recycleFailed", count)
}

/// Mensagem com plural (`<key>_one` / `<key>_other`) e `%{count}`.
fn plural_message(key: &str, count: u64) -> String {
    t!(crate::i18n::plural_key(key, count), count = count).into_owned()
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn deepscan_prepare(state: tauri::State<'_, DeepScanState>) -> AppResult<()> {
    // O frontend aguarda este comando antes de pedir a varredura. O start já pode chegar cancelado.
    state.cancel.store(false, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn deepscan_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, DeepScanState>,
) -> AppResult<DeepScanResult> {
    if let Ok(mut last) = state.last.lock() {
        *last = None;
    }
    let handle = app.clone();
    let full = tauri::async_runtime::spawn_blocking(move || {
        let st = handle.state::<DeepScanState>();
        st.run_scan(|cancel| {
            let file_defs = files::file_groups();
            let reg_defs = registry::reg_groups();
            let mut emit = |p: DeepScanProgress| {
                let _ = handle.emit(PROGRESS_EVENT, p);
            };
            let orphan_scan = OrphanScan::system();
            scan_core(&file_defs, Some(&orphan_scan), &reg_defs, cancel, &mut emit)
        })
    })
    .await
    .map_err(|e| AppError::Msg(e.to_string()))??;

    let preview = preview_of(&full);
    *state
        .last
        .lock()
        .map_err(|_| AppError::Msg(t!("deepscan.stateCorrupted").into_owned()))? = Some(full);
    Ok(preview)
}

#[tauri::command]
pub async fn deepscan_cancel(state: tauri::State<'_, DeepScanState>) -> AppResult<()> {
    state.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn deepscan_clean(
    selection: DeepScanSelection,
    state: tauri::State<'_, DeepScanState>,
    progress: Channel<Update>,
) -> AppResult<CleanupReport> {
    let work = {
        let last = state
            .last
            .lock()
            .map_err(|_| AppError::Msg(t!("deepscan.stateCorrupted").into_owned()))?;
        let Some(result) = last.as_ref() else {
            return Err(AppError::Msg(t!("deepscan.noScan").into_owned()));
        };
        let work = resolve_selection(result, &selection);
        if work.is_empty() {
            return Err(AppError::Msg(t!("deepscan.nothingSelected").into_owned()));
        }
        // `last` continua guardado até a limpeza terminar: se ela falhar, "tentar de novo" ainda
        // funciona (itens que já sumiram são ignorados e o resto é re-checado contra as regras).
        work
    };
    let report = tauri::async_runtime::spawn_blocking(move || {
        clean_core(
            &work,
            &files::file_groups(),
            Some(&OrphanScan::system()),
            &registry::reg_groups(),
            &crate::util::backups_dir(),
            &mut OperationReporter::new("deepscan_clean", Some(progress)),
        )
    })
    .await
    .map_err(|e| AppError::Msg(e.to_string()))?;
    // Terminou: a tela vai para o resumo (limpar de novo exige nova varredura). Libera a lista
    // completa da memória (pode ter centenas de milhares de itens).
    if let Ok(mut last) = state.last.lock() {
        *last = None;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::Rule;
    use crate::cleanup::fsutil::tests::{TempDir, set_age_days};

    fn group(id: &'static str, safe: bool, rules: Vec<Rule>) -> FileGroupDef {
        FileGroupDef {
            id,
            safe,
            default_selected: safe,
            to_recycle_bin: false,
            rules,
        }
    }

    fn scan(defs: &[FileGroupDef]) -> (DeepScanResult, Vec<DeepScanProgress>) {
        let cancel = AtomicBool::new(false);
        let mut events = Vec::new();
        let mut emit = |p: DeepScanProgress| events.push(p);
        let r = scan_core(defs, None, &[], &cancel, &mut emit).unwrap();
        (r, events)
    }

    #[test]
    fn scan_groups_sizes_ages_and_dedupe() {
        let t = TempDir::new("ds-scan");
        t.file(r"tmp\a.bin", 300);
        t.file(r"tmp\b.bin", 100);
        let old = t.file(r"appdata\x.tmp", 50);
        t.file(r"appdata\new.tmp", 70);
        t.file(r"appdata\keep.dat", 999);
        set_age_days(&old, 40);
        let defs = vec![
            group("temp", true, vec![Rule::dir(&t.0, "tmp")]),
            group(
                "old_temp",
                false,
                vec![
                    Rule::dir(&t.0, "")
                        .with_patterns(&["*.tmp", "*.bin"])
                        .older_than(30)
                        .keep_dirs(),
                ],
            ),
            group("empty", true, vec![Rule::dir(&t.0, "nope")]),
        ];
        // a.bin/b.bin são novos -> não entram em old_temp de qualquer jeito;
        // x.tmp é antigo -> old_temp.
        let (r, events) = scan(&defs);
        assert_eq!(r.groups.len(), 2, "grupo vazio não entra");
        let temp = &r.groups[0];
        assert_eq!((temp.total_bytes, temp.item_count), (400, 2));
        assert_eq!(temp.items[0].size_bytes, 300, "ordenado do maior para o menor");
        assert_eq!(temp.items[0].id, "temp:0");
        let old_g = &r.groups[1];
        assert_eq!(old_g.item_count, 1);
        assert!(old_g.items[0].path.ends_with("x.tmp"));
        assert!(old_g.items[0].last_modified.is_some());
        assert_eq!(r.total_bytes, 450);
        assert!(!events.is_empty());
        assert_eq!(events.last().unwrap().percent, 100.0);
        assert_eq!(events.last().unwrap().phase, PHASE_DONE);
        assert!(events.iter().any(|e| e.phase == "old_temp"), "fase = id do grupo");
        assert!(temp.items[0].reason.is_none(), "arquivos usam o motivo do grupo");
        assert!(events.windows(2).all(|w| w[0].percent <= w[1].percent));
    }

    /// Regressão: no limite, a varredura parava e ficava com os primeiros arquivos achados (um arquivo
    /// enorme no fim do disco não aparecia na lista).
    #[test]
    fn a_full_group_keeps_the_largest_files_not_the_first() {
        let t = TempDir::new("ds-largest");
        // Ordem de nome (a da varredura): os pequenos vêm antes dos grandes.
        for (name, size) in [("a", 1), ("b", 2), ("c", 50), ("d", 3), ("e", 40), ("f", 4)] {
            t.file(&format!("{name}.tmp"), size);
        }
        let defs = vec![group("temp", true, vec![Rule::dir(&t.0, "")])];
        let mut events = Vec::new();
        let r = scan_capped(2, &defs, None, &[], &AtomicBool::new(false), &mut |p| events.push(p)).unwrap();
        let g = &r.groups[0];
        let sizes: Vec<u64> = g.items.iter().map(|it| it.size_bytes).collect();
        assert_eq!(sizes, [50, 40]);
        assert_eq!((g.total_bytes, g.item_count, g.truncated), (90, 2, true));
        assert_eq!(g.items[1].id, "temp:1");
        assert_eq!(events.last().unwrap().bytes_found, 90);

        // Dentro do limite nada muda.
        let r = scan_capped(6, &defs, None, &[], &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!((r.total_bytes, r.total_items, r.groups[0].truncated), (100, 6, false));
    }

    #[test]
    fn scan_dedupes_across_groups() {
        let t = TempDir::new("ds-dedupe");
        t.file("a.tmp", 10);
        let defs = vec![
            group("first", true, vec![Rule::dir(&t.0, "")]),
            group("second", true, vec![Rule::dir(&t.0, "")]),
        ];
        let (r, _) = scan(&defs);
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.groups[0].id, "first");
    }

    #[test]
    fn scan_cancel() {
        let t = TempDir::new("ds-cancel");
        t.file("a.tmp", 10);
        let defs = vec![group("temp", true, vec![Rule::dir(&t.0, "")])];
        let cancel = AtomicBool::new(true);
        let mut emit = |_p: DeepScanProgress| {};
        let r = scan_core(&defs, None, &[], &cancel, &mut emit);
        assert!(matches!(r, Err(AppError::Cancelled)));
    }

    #[test]
    fn scan_start_preserves_cancel_received_before_worker() {
        let state = DeepScanState::default();
        state.cancel.store(true, Ordering::SeqCst);
        let result = state.run_scan(|_| panic!("a cancelled scan must skip native setup"));
        assert!(matches!(result, Err(AppError::Cancelled)));
    }

    #[test]
    fn scan_skips_protected() {
        let t = TempDir::new("ds-prot");
        t.file("ok.tmp", 10);
        t.file(r"steamapps\shadercache\730\x.bin", 10);
        t.file(r"EasyAntiCheat\a.tmp", 10);
        let defs = vec![group("temp", true, vec![Rule::dir(&t.0, "")])];
        let (r, _) = scan(&defs);
        assert_eq!(r.groups[0].item_count, 1);
    }

    #[test]
    fn preview_caps_items() {
        let items: Vec<DeepScanItem> = (0..1200)
            .map(|i| DeepScanItem {
                id: format!("g:{i}"),
                path: format!(r"C:\x\{i}"),
                size_bytes: 1,
                last_modified: None,
                reason: None,
            })
            .collect();
        let full = DeepScanResult {
            groups: vec![DeepScanGroup {
                id: "g".into(),
                kind: DeepScanGroupKind::Files,
                safe: true,
                default_selected: true,
                total_bytes: 1200,
                item_count: 1200,
                truncated: false,
                items,
            }],
            total_bytes: 1200,
            total_items: 1200,
            duration_ms: 0,
        };
        let p = preview_of(&full);
        assert_eq!(p.groups[0].items.len(), PREVIEW_ITEMS);
        // A prévia são os primeiros da lista completa, que já vem do maior para o menor.
        let big = (0..600)
            .map(|i| FoundFile {
                path: PathBuf::from(format!(r"C:\x\{i}")),
                size: i,
                modified: None,
            })
            .collect();
        let def = group("temp", true, vec![]);
        let listed = preview_of(&DeepScanResult {
            groups: vec![build_file_group(&def, big, false)],
            ..Default::default()
        });
        let sizes: Vec<u64> = listed.groups[0].items.iter().map(|it| it.size_bytes).collect();
        assert_eq!(sizes, (100..600).rev().collect::<Vec<u64>>());
        assert_eq!(p.groups[0].item_count, 1200);
        assert_eq!(full.groups[0].items.len(), 1200);
    }

    #[test]
    fn selection_resolution_and_clean() {
        let t = TempDir::new("ds-select");
        let a = t.file(r"g1\sub\a.tmp", 30);
        let b = t.file(r"g1\b.tmp", 20);
        let c = t.file(r"g2\c.tmp", 10);
        let d = t.file(r"g2\d.tmp", 5);
        let defs = vec![
            group("g1", true, vec![Rule::dir(&t.0, "g1")]),
            group("g2", true, vec![Rule::dir(&t.0, "g2")]),
        ];
        let (r, _) = scan(&defs);
        let g2 = r.groups.iter().find(|g| g.id == "g2").unwrap();
        let c_id = g2.items.iter().find(|i| i.path.ends_with("c.tmp")).unwrap().id.clone();
        let sel = DeepScanSelection {
            group_ids: vec!["g1".into(), "nao_existe".into()],
            item_ids: vec![
                c_id.clone(),
                c_id.clone(),    // duplicado
                "g1:0".into(),   // já incluído pelo grupo
                "g2:999".into(), // índice inválido
                "lixo".into(),   // formato inválido
            ],
        };
        let work = resolve_selection(&r, &sel);
        assert_eq!(work.len(), 3);
        // Item com id forjado (índice certo, id diferente) não passa.
        let forged = DeepScanSelection {
            group_ids: vec![],
            item_ids: vec!["g2:00".into()],
        };
        assert!(resolve_selection(&r, &forged).is_empty());

        let (mut progress, received) = crate::progress::capture();
        let report = clean_core(&work, &defs, None, &[], &t.0, &mut progress);
        let received = received.lock().unwrap();
        assert!(
            received
                .iter()
                .any(|event| event["itemsDone"] == 0 && event["itemsTotal"] == 3)
        );
        assert!(
            received
                .iter()
                .any(|event| event["itemsDone"] == 3 && event["itemsTotal"] == 3)
        );
        assert_eq!(received.last().unwrap()["stage"], "finishCleanup");
        assert_eq!(report.deleted_files, 3);
        assert_eq!(report.freed_bytes, 60);
        assert!(!a.exists() && !b.exists() && !c.exists());
        assert!(d.exists(), "não selecionado");
        assert!(!t.0.join(r"g1\sub").exists(), "pasta vazia removida");
        assert!(t.0.join("g1").exists(), "raiz do grupo mantida");
    }

    #[test]
    fn clean_rechecks_rules_and_safety() {
        let t = TempDir::new("ds-recheck");
        let old = t.file(r"logs\old.log", 10);
        set_age_days(&old, 30);
        let prot = t.file(r"logs\faceit\x.log", 10);
        set_age_days(&prot, 30);
        let defs = vec![group(
            "old_logs",
            false,
            vec![Rule::dir(&t.0, "logs").with_patterns(&["*.log"]).older_than(14)],
        )];
        // Simula itens adulterados/obsoletos em state.last.
        let work = vec![
            // Modificado depois da varredura -> não é mais "antigo".
            WorkItem {
                group_id: "old_logs".into(),
                kind: DeepScanGroupKind::Files,
                path: old.to_string_lossy().into(),
            },
            // Protegido.
            WorkItem {
                group_id: "old_logs".into(),
                kind: DeepScanGroupKind::Files,
                path: prot.to_string_lossy().into(),
            },
            // Fora da raiz do grupo.
            WorkItem {
                group_id: "old_logs".into(),
                kind: DeepScanGroupKind::Files,
                path: t.0.join("other.log").to_string_lossy().into(),
            },
            // Grupo desconhecido.
            WorkItem {
                group_id: "xx".into(),
                kind: DeepScanGroupKind::Files,
                path: old.to_string_lossy().into(),
            },
        ];
        set_age_days(&old, 0);
        std::fs::write(t.0.join("other.log"), b"x").unwrap();
        let report = clean_core(&work, &defs, None, &[], &t.0, &mut OperationReporter::new("test", None));
        assert_eq!(report.deleted_files, 0);
        assert!(old.exists() && prot.exists() && t.0.join("other.log").exists());
        assert!(report.skipped_files >= 3);
    }

    /// Só leitura, na máquina real: `cargo test real_scan_smoke -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_scan_smoke() {
        let t0 = Instant::now();
        let quick = crate::cleanup::scan_for_tests();
        for q in &quick {
            println!(
                "[quick] {:<22} {:>12} B {:>8} arquivos",
                q.id, q.size_bytes, q.file_count
            );
        }
        println!("[quick] {:?}", t0.elapsed());
        let cancel = AtomicBool::new(false);
        let mut n_events = 0u32;
        let mut emit = |_p: DeepScanProgress| n_events += 1;
        let r = scan_core(
            &files::file_groups(),
            Some(&OrphanScan::system()),
            &registry::reg_groups(),
            &cancel,
            &mut emit,
        )
        .unwrap();
        for g in &r.groups {
            println!(
                "[deep] {:<16} {:>12} B {:>8} itens safe={}",
                g.id, g.total_bytes, g.item_count, g.safe
            );
            if g.kind == DeepScanGroupKind::Registry {
                for it in g.items.iter().take(5) {
                    println!("        {} | {:?}", it.path, it.reason);
                }
            }
        }
        println!("[deep] {} ms, {} eventos", r.duration_ms, n_events);
    }

    #[test]
    fn same_folder_by_short_name_counts_once() {
        let t = TempDir::new("ds-short");
        let long = t.0.join("Pasta Temporaria Comprida");
        t.file(r"Pasta Temporaria Comprida\a.tmp", 10);
        let Some(short) = crate::cleanup::fsutil::tests::short_path(&long) else {
            println!("volume sem nomes 8.3: teste pulado");
            return;
        };
        let defs = vec![
            group("temp", true, vec![Rule::dir(&short, ""), Rule::dir(&long, "")]),
            group("other", true, vec![Rule::dir(&short, "")]),
        ];
        let (r, _) = scan(&defs);
        assert_eq!(r.total_items, 1);
        assert_eq!(r.total_bytes, 10);
    }

    #[test]
    fn deep_scan_rechecks_the_origin_of_file_and_orphan_roots() {
        use crate::cleanup::fsutil::tests::{junction, set_age_days, set_dir_age_days};

        let t = TempDir::new("ds-root-origin");
        let trash = TempDir::new("ds-root-origin-trash");
        let file = t.file(r"moved\NVIDIA\DXCache\cache.bin", 10);
        let data = t.file(r"moved\Programs\LeftoverInstall\prefs.dat", 5);
        let folder = data.parent().unwrap();
        set_age_days(&data, 40);
        set_dir_age_days(folder, 40);
        let base = t.0.join("LocalAppData");
        junction(&base, &t.0.join("moved"));
        let file_defs = || vec![group("shader_cache", true, vec![Rule::dir(&base, r"NVIDIA\DXCache")])];
        let orphan_cfg = || OrphanScan {
            roots: vec![orphans::CandidateRoot {
                root: fsutil::RuleRoot::new(&base, Path::new("Programs")),
                kind: orphans::RootKind::Install,
                needs_admin: false,
            }],
            index: Some(orphans::InstalledIndex::default()),
            elevated: false,
            min_age_days: orphans::MIN_AGE_DAYS,
            remover: orphans::Remover::MoveTo(trash.0.clone()),
        };
        let defs = file_defs();
        let cfg = orphan_cfg();
        let scan = |defs: &[FileGroupDef], cfg: &OrphanScan| {
            scan_core(defs, Some(cfg), &[], &AtomicBool::new(false), &mut |_| {}).unwrap()
        };
        assert_eq!(scan(&defs, &cfg).total_items, 2);

        // Os mesmos caminhos canônicos continuam acessíveis, mas agora passam por junções abaixo da base.
        std::fs::remove_dir(&base).unwrap();
        let replacement = t.0.join("replacement");
        std::fs::create_dir(&replacement).unwrap();
        junction(&replacement.join("NVIDIA"), &t.0.join(r"moved\NVIDIA"));
        junction(&replacement.join("Programs"), &t.0.join(r"moved\Programs"));
        junction(&base, &replacement);
        assert_eq!(scan(&file_defs(), &orphan_cfg()).total_items, 0);
        assert_eq!(scan(&defs, &cfg).total_items, 0);
        let work = [
            WorkItem {
                group_id: "shader_cache".into(),
                kind: DeepScanGroupKind::Files,
                path: file.to_string_lossy().into_owned(),
            },
            WorkItem {
                group_id: orphans::GROUP_ID.into(),
                kind: DeepScanGroupKind::Folders,
                path: folder.to_string_lossy().into_owned(),
            },
        ];
        let report = clean_core(
            &work,
            &defs,
            Some(&cfg),
            &[],
            &t.0,
            &mut OperationReporter::new("test", None),
        );
        assert_eq!(report.deleted_files, 0);
        assert!(file.exists());
        assert!(data.exists());
    }

    #[test]
    fn deep_scan_stops_at_the_next_shader_folder_when_a_game_opens() {
        let t = TempDir::new("ds-shader-started");
        let first = t.file(r"D3DSCache\cache.bin", 10);
        let same_folder = t.file(r"D3DSCache\other.bin", 10);
        let second = t.file(r"NVIDIA\DXCache\cache.bin", 10);
        let third = t.file(r"NVIDIA\GLCache\cache.bin", 10);
        let other = t.file(r"Temp\other.tmp", 10);
        let file_defs = [
            group(
                SHADER_GROUP_ID,
                true,
                vec![
                    Rule::dir(&t.0, "D3DSCache"),
                    Rule::dir(&t.0, r"NVIDIA\DXCache"),
                    Rule::dir(&t.0, r"NVIDIA\GLCache"),
                ],
            ),
            group("temp", true, vec![Rule::dir(&t.0, "Temp")]),
        ];
        let work: Vec<WorkItem> = [
            (SHADER_GROUP_ID, &first),
            (SHADER_GROUP_ID, &second),
            (SHADER_GROUP_ID, &same_folder),
            (SHADER_GROUP_ID, &third),
            ("temp", &other),
        ]
        .into_iter()
        .map(|(id, path)| WorkItem {
            group_id: id.into(),
            kind: DeepScanGroupKind::Files,
            path: path.to_string_lossy().into_owned(),
        })
        .collect();
        crate::cleanup::fake_process_snapshots(&[&["explorer.exe"], &["cs2.exe"], &["explorer.exe"]]);

        let report = clean_core(
            &work,
            &file_defs,
            None,
            &[],
            &t.0,
            &mut OperationReporter::new("test", None),
        );
        assert!(!first.exists() && !same_folder.exists() && !other.exists());
        assert!(second.exists() && third.exists());
        assert_eq!(report.deleted_files, 3);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("Counter-Strike 2"));
    }

    #[test]
    fn deep_scan_keeps_shaders_while_a_game_is_open_or_unknown() {
        let t = TempDir::new("ds-shader-game");
        let shader = t.file(r"DXCache\cache.bin", 10);
        let other = t.file(r"Other\a.tmp", 7);
        let defs = vec![
            group("shader_cache", true, vec![Rule::dir(&t.0, "DXCache")]),
            group("temp", true, vec![Rule::dir(&t.0, "Other")]),
        ];
        let work: Vec<WorkItem> = [("shader_cache", &shader), ("temp", &other)]
            .iter()
            .map(|(id, path)| WorkItem {
                group_id: (*id).into(),
                kind: DeepScanGroupKind::Files,
                path: path.to_string_lossy().into_owned(),
            })
            .collect();

        for processes in [&["cs2.exe"][..], &[]] {
            crate::cleanup::fake_processes(processes);
            let report = clean_core(&work, &defs, None, &[], &t.0, &mut OperationReporter::new("test", None));
            assert!(shader.exists(), "{processes:?}");
            assert_eq!(report.errors.len(), 1, "{processes:?}");
        }
        // O resto é limpo mesmo com o jogo aberto.
        assert!(!other.exists());

        crate::cleanup::fake_processes(&["explorer.exe"]);
        let report = clean_core(&work, &defs, None, &[], &t.0, &mut OperationReporter::new("test", None));
        assert!(!shader.exists() && report.errors.is_empty());
    }

    #[test]
    fn recycle_failures_get_their_own_message() {
        let t = TempDir::new("ds-recycle");
        let other = TempDir::new("ds-recycle-target");
        let victim = other.file("setup.exe", 10);
        let scanned = t.file(r"sub\setup.exe", 10);
        std::fs::remove_dir_all(t.0.join("sub")).unwrap();
        crate::cleanup::fsutil::tests::junction(&t.0.join("sub"), &other.0);
        let mut def = group("old_installers", false, vec![Rule::dir(&t.0, "").keep_dirs()]);
        def.to_recycle_bin = true;
        let work = vec![WorkItem {
            group_id: "old_installers".into(),
            kind: DeepScanGroupKind::Files,
            path: scanned.to_string_lossy().into(),
        }];
        let report = clean_core(
            &work,
            &[def],
            None,
            &[],
            &t.0,
            &mut OperationReporter::new("test", None),
        );
        assert_eq!(report.deleted_files, 0);
        assert!(victim.exists());
        assert_eq!(report.errors, vec![recycle_failed_message(1)]);
    }

    #[test]
    fn recycle_failed_message_plurals() {
        let pt = |n: u64| {
            t!(
                crate::i18n::plural_key("deepscan.recycleFailed", n),
                locale = "pt-BR",
                count = n
            )
        };
        assert_eq!(pt(1), "1 instalador não pôde ir para a Lixeira; ele não foi apagado.");
        assert_eq!(pt(3), "3 instaladores não puderam ir para a Lixeira; nada foi apagado.");
    }

    /// O frontend traduz grupos, motivos e fases pelos códigos: todos precisam existir em
    /// `src/locales/<idioma>/deepscan.json`.
    #[test]
    fn frontend_translates_every_code() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("locales");
        let reason_codes = [
            RegReasonCode::OrphanFolder,
            RegReasonCode::OrphanFolderNeedsAdmin,
            RegReasonCode::ProgramUninstalled,
            RegReasonCode::MissingExecutable,
            RegReasonCode::BrokenStartup,
            RegReasonCode::MissingSharedFile,
        ];
        for lang in crate::i18n::SUPPORTED_LOCALES {
            let file = dir.join(lang).join("deepscan.json");
            let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            let has = |path: &[&str]| path.iter().fold(&json, |v, k| &v[*k]).is_string();
            for def in files::file_groups() {
                for field in ["name", "description", "reason", "phase"] {
                    assert!(has(&["groups", def.id, field]), "{lang}: groups.{}.{field}", def.id);
                }
            }
            for def in registry::reg_groups() {
                for field in ["name", "description"] {
                    assert!(has(&["groups", def.id, field]), "{lang}: groups.{}.{field}", def.id);
                }
            }
            // Pastas órfãs: fase própria e o aviso de confirmação antes de mandar para a Lixeira.
            for field in ["name", "description", "phase"] {
                assert!(
                    has(&["groups", orphans::GROUP_ID, field]),
                    "{lang}: groups.{}.{field}",
                    orphans::GROUP_ID
                );
            }
            for field in ["title", "description", "action"] {
                assert!(has(&["orphanConfirm", field]), "{lang}: orphanConfirm.{field}");
            }
            for code in reason_codes {
                let code = serde_json::to_value(code).unwrap();
                let code = code.as_str().unwrap();
                assert!(has(&["reasons", code]), "{lang}: reasons.{code}");
            }
            for phase in [PHASE_REGISTRY, PHASE_DONE] {
                assert!(has(&["scanning", "phases", phase]), "{lang}: scanning.phases.{phase}");
            }
        }
    }

    #[test]
    fn orphan_group_is_never_preselected_and_items_carry_codes() {
        let found = vec![
            orphans::OrphanFolder {
                path: PathBuf::from(r"C:\x\Small"),
                size: 10,
                modified: Some(1),
                needs_admin: false,
            },
            orphans::OrphanFolder {
                path: PathBuf::from(r"C:\x\Big"),
                size: 99,
                modified: Some(2),
                needs_admin: true,
            },
        ];
        let g = build_orphan_group(found);
        assert_eq!(g.id, "orphan_folders");
        assert_eq!(g.kind, DeepScanGroupKind::Folders);
        assert!(!g.safe && !g.default_selected);
        assert_eq!((g.total_bytes, g.item_count), (109, 2));
        assert_eq!(g.items[0].path, r"C:\x\Big", "maior primeiro");
        assert_eq!(g.items[0].id, "orphan_folders:0");
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(json["kind"], "folders");
        assert_eq!(json["items"][0]["reason"]["code"], "orphanFolderNeedsAdmin");
        assert_eq!(json["items"][1]["reason"]["code"], "orphanFolder");
        // Sem a configuração das pastas órfãs, nenhuma pasta é tocada.
        let t = TempDir::new("ds-orphan-none");
        std::fs::create_dir_all(t.0.join("Keep")).unwrap();
        let work = vec![WorkItem {
            group_id: "orphan_folders".into(),
            kind: DeepScanGroupKind::Folders,
            path: t.0.join("Keep").to_string_lossy().into(),
        }];
        let report = clean_core(&work, &[], None, &[], &t.0, &mut OperationReporter::new("test", None));
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert!(t.0.join("Keep").is_dir());
    }

    /// Regressão: um `.tmp` antigo dentro de uma pasta órfã aparecia também no grupo `old_temp` (tamanho
    /// contado duas vezes) e, com os dois marcados, o arquivo era apagado para sempre antes de a pasta ir
    /// para a Lixeira (e a data da pasta mudava, o que podia fazer a re-checagem recusá-la).
    #[test]
    fn files_inside_orphan_folders_are_not_counted_twice_nor_spoil_the_folder() {
        use crate::cleanup::fsutil::tests::set_dir_age_days;
        let t = TempDir::new("ds-orphan-overlap");
        let trash = TempDir::new("ds-orphan-overlap-trash");
        let roaming = t.0.join("roaming");
        let inner = t.file(r"roaming\OldApp\sub\leftover.tmp", 40);
        let other = t.file(r"roaming\Kept\other.tmp", 7);
        t.file(r"roaming\OldApp\settings.ini", 5);
        t.file(r"roaming\Kept\Player.log", 1);
        for f in [&inner, &other] {
            set_age_days(f, 40);
        }
        set_age_days(&roaming.join(r"OldApp\settings.ini"), 40);
        set_age_days(&roaming.join(r"Kept\Player.log"), 40);
        for d in [r"OldApp\sub", "OldApp", "Kept"] {
            set_dir_age_days(&roaming.join(d), 40);
        }
        let orphan_cfg = || OrphanScan {
            roots: vec![orphans::CandidateRoot {
                root: fsutil::RuleRoot::new(&roaming, Path::new("")),
                kind: orphans::RootKind::Data,
                needs_admin: false,
            }],
            index: Some(orphans::InstalledIndex::default()),
            elevated: false,
            min_age_days: orphans::MIN_AGE_DAYS,
            remover: orphans::Remover::MoveTo(trash.0.clone()),
        };
        let defs = vec![FileGroupDef {
            id: "old_temp",
            safe: false,
            default_selected: false,
            to_recycle_bin: false,
            rules: vec![
                Rule::dir(&roaming, "")
                    .with_patterns(&["*.tmp"])
                    .older_than(30)
                    .keep_dirs(),
            ],
        }];
        let cancel = AtomicBool::new(false);
        let cfg = orphan_cfg();
        let mut progress = Vec::new();
        let r = scan_core(&defs, Some(&cfg), &[], &cancel, &mut |event| progress.push(event)).unwrap();
        let files = r.groups.iter().find(|g| g.id == "old_temp").unwrap();
        let folders = r.groups.iter().find(|g| g.id == orphans::GROUP_ID).unwrap();
        assert_eq!(folders.item_count, 1, "{:?}", folders.items);
        assert_eq!(folders.total_bytes, 45);
        // O .tmp de dentro da pasta órfã sai do old_temp (vai junto com a pasta); o outro fica.
        assert_eq!((files.item_count, files.total_bytes), (1, 7));
        assert_eq!(files.items[0].id, "old_temp:0");
        assert!(files.items[0].path.ends_with("other.tmp"));
        assert_eq!(r.total_bytes, 52);
        assert!(progress.iter().all(|event| event.bytes_found <= r.total_bytes));
        let done = progress.last().unwrap();
        assert_eq!((done.phase, done.bytes_found), (PHASE_DONE, r.total_bytes));

        // Mesmo com um arquivo de dentro da pasta na lista (seleção antiga), a pasta vai primeiro.
        let work = vec![
            WorkItem {
                group_id: "old_temp".into(),
                kind: DeepScanGroupKind::Files,
                path: inner.to_string_lossy().into(),
            },
            WorkItem {
                group_id: orphans::GROUP_ID.into(),
                kind: DeepScanGroupKind::Folders,
                path: roaming.join("OldApp").to_string_lossy().into(),
            },
        ];
        let (mut progress, received) = crate::progress::capture();
        let report = clean_core(&work, &defs, Some(&orphan_cfg()), &[], &t.0, &mut progress);
        let updates = received.lock().unwrap();
        let counts: Vec<_> = updates.iter().filter_map(|event| event["itemsDone"].as_u64()).collect();
        assert_eq!(counts.first(), Some(&0));
        assert_eq!(counts.last(), Some(&2));
        assert!(counts.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!roaming.join("OldApp").exists(), "{report:?}");
        assert!(trash.0.join(r"OldApp\sub\leftover.tmp").exists());
        assert_eq!(report.deleted_files, 1);
        assert_eq!((report.freed_bytes, report.recycled_bytes), (0, Some(45)));
        assert!(other.exists());

        // Se a pasta selecionada ganhou conteúdo recente, ambos os caminhos devem ficar no disco.
        let kept = t.file(r"roaming\Kept\more.tmp", 3);
        set_age_days(&kept, 40);
        let work = vec![
            WorkItem {
                group_id: "old_temp".into(),
                kind: DeepScanGroupKind::Files,
                path: kept.to_string_lossy().into_owned(),
            },
            WorkItem {
                group_id: orphans::GROUP_ID.into(),
                kind: DeepScanGroupKind::Folders,
                path: roaming.join("Kept").to_string_lossy().into_owned(),
            },
        ];
        let report = clean_core(
            &work,
            &defs,
            Some(&orphan_cfg()),
            &[],
            &t.0,
            &mut OperationReporter::new("test", None),
        );
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert!(kept.is_file());
    }

    #[test]
    fn folder_messages_are_translated() {
        let pt = |key: &str, n: u64| t!(crate::i18n::plural_key(key, n), locale = "pt-BR", count = n).into_owned();
        assert!(pt("deepscan.foldersNeedAdmin", 1).starts_with("1 pasta exige administrador"));
        assert!(pt("deepscan.foldersNeedAdmin", 2).starts_with("2 pastas exigem administrador"));
        assert!(pt("deepscan.folderRecycleFailed", 1).starts_with("1 pasta não pôde ir para a Lixeira"));
        assert!(plural_message("deepscan.folderRecycleFailed", 3).starts_with("3 folders couldn't"));
    }

    #[test]
    fn reg_reason_serializes_as_code() {
        let r = RegReason {
            code: RegReasonCode::ProgramUninstalled,
            path: r"C:\x".into(),
            program: Some("App".into()),
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({ "code": "programUninstalled", "path": r"C:\x", "program": "App" })
        );
        let r = RegReason {
            code: RegReasonCode::BrokenStartup,
            path: "y".into(),
            program: None,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({ "code": "brokenStartup", "path": "y" })
        );
    }

    /// Grupo de registro de teste: valores com dado "orfao" em `HKCU\Software\FreeBoostTest\<único>`.
    fn scan_test_orphans(hive: crate::util::registry::Hive, base: &str) -> Vec<registry::RegFinding> {
        let Ok(k) = hive.root().open_subkey(base) else {
            return Vec::new();
        };
        k.enum_values()
            .flatten()
            .filter(|(name, _)| k.get_value::<String, _>(name).is_ok_and(|v| v == "orfao"))
            .map(|(name, _)| registry::RegFinding {
                hive,
                key: base.to_string(),
                value: Some(name),
                reason: RegReason {
                    code: RegReasonCode::MissingExecutable,
                    path: "teste".into(),
                    program: None,
                },
                modified: None,
            })
            .collect()
    }

    #[test]
    fn registry_items_are_rescanned_before_deleting() {
        use crate::util::registry::Hive;
        let path = format!(
            r"Software\FreeBoostTest\ds-rescan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let (k, _) = Hive::Hkcu.root().create_subkey(&path).unwrap();
        k.set_value("A", &"orfao").unwrap();
        k.set_value("B", &"orfao").unwrap();
        k.set_value("C", &"vivo").unwrap();
        let base: &'static str = Box::leak(path.clone().into_boxed_str());
        let bases: &'static [(Hive, &'static str)] = Box::leak(vec![(Hive::Hkcu, base)].into_boxed_slice());
        let def = RegGroupDef {
            id: "reg_test",
            values: true,
            bases,
            scan: scan_test_orphans,
        };
        let cancel = AtomicBool::new(false);
        let r = scan_core(&[], None, std::slice::from_ref(&def), &cancel, &mut |_| {}).unwrap();
        assert_eq!(r.total_items, 2);
        let mut work: Vec<WorkItem> = r.groups[0]
            .items
            .iter()
            .map(|it| WorkItem {
                group_id: "reg_test".into(),
                kind: DeepScanGroupKind::Registry,
                path: it.path.clone(),
            })
            .collect();
        // Entre a varredura e a limpeza, B voltou a ser válido; C nunca foi órfão (estado adulterado).
        k.set_value("B", &"vivo").unwrap();
        work.push(WorkItem {
            group_id: "reg_test".into(),
            kind: DeepScanGroupKind::Registry,
            path: registry::display(Hive::Hkcu, &path, Some("C")),
        });
        let dir = TempDir::new("ds-rescan-backup");
        let report = clean_core(
            &work,
            &[],
            None,
            std::slice::from_ref(&def),
            &dir.0,
            &mut OperationReporter::new("test", None),
        );
        let a_gone = k.get_value::<String, _>("A").is_err();
        let b_kept = k.get_value::<String, _>("B").is_ok();
        let c_kept = k.get_value::<String, _>("C").is_ok();
        drop(k);
        let _ = Hive::Hkcu.root().delete_subkey_all(&path);
        let _ = Hive::Hkcu.root().delete_subkey(r"Software\FreeBoostTest");
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!((report.deleted_files, report.skipped_files), (1, 2));
        assert!(a_gone && b_kept && c_kept);
    }

    #[test]
    fn registry_items_outside_allowlist_are_never_touched() {
        let t = TempDir::new("ds-reg");
        let reg_defs = registry::reg_groups();
        let work = vec![
            // Chave fora das bases do grupo.
            WorkItem {
                group_id: "reg_run".into(),
                kind: DeepScanGroupKind::Registry,
                path: r"HKCU\SOFTWARE\FreeBoostNaoExiste → x".into(),
            },
            // Formato inválido.
            WorkItem {
                group_id: "reg_uninstall".into(),
                kind: DeepScanGroupKind::Registry,
                path: r"HKCR\x".into(),
            },
        ];
        let report = clean_core(
            &work,
            &[],
            None,
            &reg_defs,
            &t.0,
            &mut OperationReporter::new("test", None),
        );
        assert_eq!(report.deleted_files, 0);
        assert_eq!(report.skipped_files, 2);
        assert!(
            std::fs::read_dir(&t.0).unwrap().next().is_none(),
            "nenhum backup gerado"
        );
    }
}
