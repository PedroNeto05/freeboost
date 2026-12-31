//! Limpeza rápida (categorias fixas: temp, prefetch, lixeira, cache do WU, miniaturas...).
//! Contrato público NÃO deve mudar sem atualizar o frontend.

pub(crate) mod fsutil;
mod recycle;
pub(crate) mod sources;

use rust_i18n::t;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::progress::{Reporter, Update};
use fsutil::{DeleteStats, Rule};
use tauri::ipc::Channel;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupTarget {
    pub id: String,
    pub name: String,
    pub description: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub dangerous: bool,
    pub default_selected: bool,
    /// Tamanho por fabricante (só os que têm arquivos neste PC). Vazio nos outros alvos.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<CleanupPart>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPart {
    /// Nome próprio do fabricante (não se traduz).
    pub label: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    pub freed_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recycled_bytes: Option<u64>,
    pub deleted_files: u64,
    /// Arquivos em uso/bloqueados que foram pulados.
    pub skipped_files: u64,
    pub errors: Vec<String>,
}

impl CleanupReport {
    pub(crate) fn add_stats(&mut self, s: &DeleteStats) {
        self.freed_bytes += s.freed;
        if s.recycled > 0 {
            *self.recycled_bytes.get_or_insert(0) += s.recycled;
        }
        self.deleted_files += s.deleted;
        self.skipped_files += s.skipped;
    }
}

/// Como uma categoria é medida/limpa.
enum Kind {
    Files(Vec<Rule>),
    RecycleBin,
    /// Cmdlet `Delete-DeliveryOptimizationCache` (admin) + arquivos que sobrarem.
    DeliveryOptimization(Vec<Rule>),
    /// Caches de shaders por fabricante; não são limpos com um jogo aberto.
    Shaders(Vec<(&'static str, Vec<Rule>)>),
}

struct TargetDef {
    id: &'static str,
    /// Chave de tradução (`cleanup.yml`) do nome; o texto é montado em cada análise, no idioma atual.
    name_key: &'static str,
    /// Chave de tradução da descrição.
    description_key: &'static str,
    dangerous: bool,
    default_selected: bool,
    kind: Kind,
}

fn target_defs() -> Vec<TargetDef> {
    use sources::*;
    vec![
        TargetDef {
            id: "temp",
            name_key: "cleanup.targets.temp.name",
            description_key: "cleanup.targets.temp.description",
            dangerous: false,
            default_selected: true,
            kind: Kind::Files(temp_rules()),
        },
        TargetDef {
            id: "prefetch",
            name_key: "cleanup.targets.prefetch.name",
            description_key: "cleanup.targets.prefetch.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::Files(prefetch_rules()),
        },
        TargetDef {
            id: "recycle",
            name_key: "cleanup.targets.recycle.name",
            description_key: "cleanup.targets.recycle.description",
            dangerous: true,
            default_selected: false,
            kind: Kind::RecycleBin,
        },
        TargetDef {
            id: "wu_cache",
            name_key: "cleanup.targets.wuCache.name",
            description_key: "cleanup.targets.wuCache.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::Files(wu_download_rules()),
        },
        TargetDef {
            id: "thumbnails",
            name_key: "cleanup.targets.thumbnails.name",
            description_key: "cleanup.targets.thumbnails.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::Files(thumbnail_rules()),
        },
        TargetDef {
            id: "shader_cache",
            name_key: "cleanup.targets.shaderCache.name",
            description_key: "cleanup.targets.shaderCache.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::Shaders(shader_vendor_rules()),
        },
        TargetDef {
            id: "crash_dumps",
            name_key: "cleanup.targets.crashDumps.name",
            description_key: "cleanup.targets.crashDumps.description",
            dangerous: false,
            default_selected: true,
            kind: Kind::Files(crash_dump_rules()),
        },
        TargetDef {
            id: "wer",
            name_key: "cleanup.targets.wer.name",
            description_key: "cleanup.targets.wer.description",
            dangerous: false,
            default_selected: true,
            kind: Kind::Files(wer_rules()),
        },
        TargetDef {
            id: "delivery_optimization",
            name_key: "cleanup.targets.deliveryOptimization.name",
            description_key: "cleanup.targets.deliveryOptimization.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::DeliveryOptimization(delivery_optimization_rules()),
        },
        TargetDef {
            id: "old_logs",
            name_key: "cleanup.targets.oldLogs.name",
            description_key: "cleanup.targets.oldLogs.description",
            dangerous: false,
            default_selected: false,
            kind: Kind::Files(vec![
                Rule::flat(sources::win_dir(), r"Logs\CBS", &["*.log"]).older_than(7),
            ]),
        },
    ]
}

/// (bytes, arquivos, detalhamento por fabricante).
fn measure_target(def: &TargetDef, progress: &mut Reporter) -> (u64, u64, Vec<CleanupPart>) {
    let (bytes, count) = match &def.kind {
        Kind::Files(rules) | Kind::DeliveryOptimization(rules) => fsutil::measure_files(rules, || progress.files(1)),
        Kind::RecycleBin => recycle::query(),
        Kind::Shaders(vendors) => return measure_vendors(vendors, progress),
    };
    (bytes, count, Vec::new())
}

fn measure_vendors(vendors: &[(&'static str, Vec<Rule>)], progress: &mut Reporter) -> (u64, u64, Vec<CleanupPart>) {
    let (mut bytes, mut count, mut parts) = (0, 0, Vec::new());
    for (label, rules) in vendors {
        let (b, n) = fsutil::measure_files(rules, || progress.files(1));
        bytes += b;
        count += n;
        if n > 0 {
            parts.push(CleanupPart {
                label: (*label).to_string(),
                size_bytes: b,
            });
        }
    }
    (bytes, count, parts)
}

/// Por que os caches de shaders não podem ser apagados agora: um jogo está aberto (ele usa e
/// recria esses arquivos) ou a lista de processos não pôde ser lida (na dúvida, não limpa).
pub(crate) fn shader_blocker() -> Option<String> {
    blocker_for(&running_processes())
}

fn blocker_for(processes: &[String]) -> Option<String> {
    if processes.is_empty() {
        return Some(t!("cleanup.shaderGameUnknown").into_owned());
    }
    crate::games::running_game(processes).map(|game| t!("cleanup.shaderGameOpen", game = game).into_owned())
}

#[cfg(not(test))]
fn running_processes() -> Vec<String> {
    crate::util::processes::names_lowercase()
}

/// Nos testes a lista é de mentira (nunca a do PC): por padrão, nenhum jogo aberto.
#[cfg(test)]
fn running_processes() -> Vec<String> {
    FAKE_PROCESSES.with_borrow_mut(|snapshots| {
        if snapshots.len() > 1 {
            snapshots.pop_front().unwrap()
        } else {
            snapshots[0].clone()
        }
    })
}

#[cfg(test)]
thread_local! {
    static FAKE_PROCESSES: std::cell::RefCell<std::collections::VecDeque<Vec<String>>> =
        std::cell::RefCell::new([vec!["explorer.exe".into()]].into());
}

#[cfg(test)]
pub(crate) fn fake_processes(names: &[&str]) {
    fake_process_snapshots(&[names]);
}

#[cfg(test)]
pub(crate) fn fake_process_snapshots(snapshots: &[&[&str]]) {
    assert!(!snapshots.is_empty());
    FAKE_PROCESSES.set(
        snapshots
            .iter()
            .map(|names| names.iter().map(|n| n.to_string()).collect())
            .collect(),
    );
}

/// Alvo dos backups do próprio FreeBoost (fora do catálogo: os arquivos e as regras são de `backups.rs`).
const BACKUPS_ID: &str = "freeboost_backups";

/// Só aparece quando há o que apagar. Nunca vem marcado e sempre pede confirmação.
fn backups_target((size_bytes, file_count): (u64, u64)) -> Option<CleanupTarget> {
    (file_count > 0).then(|| CleanupTarget {
        id: BACKUPS_ID.to_string(),
        name: t!("cleanup.targets.freeboostBackups.name").into_owned(),
        description: t!("cleanup.targets.freeboostBackups.description").into_owned(),
        size_bytes,
        file_count,
        dangerous: true,
        default_selected: false,
        parts: Vec::new(),
    })
}

/// Os backups saem por último: esvaziar a Lixeira depois os apagaria para sempre.
fn run_order(ids: &[String]) -> Vec<&String> {
    let mut ordered: Vec<&String> = ids.iter().collect();
    ordered.sort_by_key(|id| id.as_str() == BACKUPS_ID);
    ordered
}

fn scan_blocking(progress: &mut Reporter) -> Vec<CleanupTarget> {
    let backups = backups_target(crate::backups::BackupStore::system().deletable_totals(false));
    let defs = target_defs();
    let total = defs.len() + 1; // Includes the backup directory, even when it is empty.
    progress.items(1, total);
    let targets = defs
        .iter()
        .enumerate()
        .map(|(done, def)| {
            progress.items(done + 1, total);
            let (size_bytes, file_count, parts) = measure_target(def, progress);
            CleanupTarget {
                id: def.id.to_string(),
                name: t!(def.name_key).into_owned(),
                description: t!(def.description_key).into_owned(),
                size_bytes,
                file_count,
                dangerous: def.dangerous,
                default_selected: def.default_selected,
                parts,
            }
        })
        .chain(backups)
        .collect();
    progress.items(total, total);
    targets
}

fn clean_rules(rules: &[Rule], report: &mut CleanupReport, progress: &mut Reporter) {
    let mut stats = DeleteStats::default();
    for rule in fsutil::dedupe_rules(rules) {
        fsutil::clean_rule(rule, &mut stats, || progress.files(1));
    }
    report.add_stats(&stats);
}

fn count_whole_target(report: &mut CleanupReport, progress: &mut Reporter, clean: impl FnOnce(&mut CleanupReport)) {
    let before = report.deleted_files + report.skipped_files;
    clean(report);
    progress.files(report.deleted_files + report.skipped_files - before);
}

fn run_target(def: &TargetDef, report: &mut CleanupReport, progress: &mut Reporter) {
    match &def.kind {
        Kind::Files(rules) => clean_rules(rules, report, progress),
        Kind::Shaders(vendors) => {
            let mut stats = DeleteStats::default();
            for rule in vendors.iter().flat_map(|(_, rules)| fsutil::dedupe_rules(rules)) {
                // Confere antes de cada pasta de cache, inclusive na troca de fabricante.
                if let Some(reason) = shader_blocker() {
                    report.errors.push(reason);
                    break;
                }
                fsutil::clean_rule(rule, &mut stats, || progress.files(1));
            }
            report.add_stats(&stats);
        }
        Kind::RecycleBin => count_whole_target(report, progress, |report| {
            let (bytes, items) = recycle::query();
            match recycle::empty() {
                Ok(()) => {
                    let (left, left_items) = recycle::query();
                    report.freed_bytes += bytes.saturating_sub(left);
                    report.deleted_files += items.saturating_sub(left_items);
                }
                Err(e) => report.errors.push(e),
            }
        }),
        Kind::DeliveryOptimization(rules) => {
            if crate::util::is_elevated() {
                count_whole_target(report, progress, |report| {
                    let (before, before_n) = fsutil::measure(rules);
                    // Falha do cmdlet não é fatal: os arquivos restantes são apagados abaixo.
                    let _ = crate::util::run_powershell("Delete-DeliveryOptimizationCache -Force");
                    let (after, after_n) = fsutil::measure(rules);
                    report.freed_bytes += before.saturating_sub(after);
                    report.deleted_files += before_n.saturating_sub(after_n);
                });
            }
            clean_rules(rules, report, progress);
        }
    }
}

fn run_blocking(ids: &[String], progress: &mut Reporter) -> CleanupReport {
    let mut report = CleanupReport::default();
    let defs = target_defs();
    for (done, id) in run_order(ids).into_iter().enumerate() {
        progress.items(done, ids.len());
        if id == BACKUPS_ID {
            let guard = crate::cs2bench::hold_backups();
            let store = crate::backups::BackupStore::system();
            count_whole_target(&mut report, progress, |report| {
                store.delete_all(guard.is_none(), &mut crate::backups::recycle_bin, report);
            });
            continue;
        }
        match defs.iter().find(|d| d.id == id) {
            Some(def) => run_target(def, &mut report, progress),
            None => report.errors.push(t!("cleanup.unknownTarget", id = id).into_owned()),
        }
    }
    progress.items(ids.len(), ids.len());
    report
}

/// Calcula o tamanho de cada categoria de limpeza.
#[tauri::command]
pub async fn cleanup_scan(progress: Channel<Update>) -> AppResult<Vec<CleanupTarget>> {
    tauri::async_runtime::spawn_blocking(move || scan_blocking(&mut Reporter::new("cleanup_scan", Some(progress))))
        .await
        .map_err(|e| AppError::Msg(t!("cleanup.scanFailed", error = e).into_owned()))
}

/// Limpa as categorias selecionadas.
#[tauri::command]
pub async fn cleanup_run(ids: Vec<String>, progress: Channel<Update>) -> AppResult<CleanupReport> {
    tauri::async_runtime::spawn_blocking(move || run_blocking(&ids, &mut Reporter::new("cleanup_run", Some(progress))))
        .await
        .map_err(|e| AppError::Msg(t!("cleanup.runFailed", error = e).into_owned()))
}

/// Análise (só leitura) para testes de fumaça em outros módulos.
#[cfg(test)]
pub(crate) fn scan_for_tests() -> Vec<CleanupTarget> {
    scan_blocking(&mut Reporter::new("test", None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_ids_are_unique_and_complete() {
        let defs = target_defs();
        let mut ids: Vec<_> = defs.iter().map(|d| d.id).collect();
        for want in ["temp", "prefetch", "recycle", "wu_cache", "thumbnails"] {
            assert!(ids.contains(&want), "faltando {want}");
        }
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(defs.iter().find(|d| d.id == "recycle").unwrap().dangerous);
        assert!(defs.iter().find(|d| d.id == "temp").unwrap().default_selected);
    }

    #[test]
    fn no_target_points_at_protected_paths() {
        for def in target_defs() {
            let rules: Vec<&Rule> = match &def.kind {
                Kind::Files(rules) | Kind::DeliveryOptimization(rules) => rules.iter().collect(),
                Kind::Shaders(vendors) => vendors.iter().flat_map(|(_, rules)| rules).collect(),
                Kind::RecycleBin => Vec::new(),
            };
            for r in rules {
                assert!(
                    !crate::safety::is_protected_path(&r.root.path.to_string_lossy()),
                    "{} -> {:?}",
                    def.id,
                    r.root.path
                );
                assert!(crate::safety::ensure_path_allowed(&r.root.path.to_string_lossy()).is_ok());
            }
        }
    }

    #[test]
    fn every_target_is_translated() {
        for def in target_defs() {
            for key in [def.name_key, def.description_key] {
                for locale in crate::i18n::SUPPORTED_LOCALES {
                    assert!(
                        crate::_rust_i18n_try_translate(locale, key).is_some(),
                        "{}: falta `{key}` em {locale}",
                        def.id
                    );
                }
            }
        }
    }

    #[test]
    fn freeboost_backups_are_listed_only_when_there_are_any_and_never_preselected() {
        assert!(backups_target((0, 0)).is_none());
        let target = backups_target((10, 2)).unwrap();
        assert!(target.dangerous && !target.default_selected);
        assert_eq!((target.size_bytes, target.file_count), (10, 2));
        assert!(!target.name.starts_with("cleanup.") && !target.description.starts_with("cleanup."));
    }

    #[test]
    fn freeboost_backups_go_after_the_recycle_bin_is_emptied() {
        let ids = [BACKUPS_ID, "recycle", "temp"].map(String::from);
        assert_eq!(run_order(&ids), ["recycle", "temp", BACKUPS_ID]);
    }

    #[test]
    fn unknown_id_is_reported_not_fatal() {
        let mut reporter = Reporter::new("test", None);
        let r = run_blocking(&["nao_existe".to_string()], &mut reporter);
        assert_eq!(reporter.item_counts(), (Some(1), Some(1)));
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.deleted_files, 0);
        assert_eq!(
            t!("cleanup.unknownTarget", locale = "pt-BR", id = "x"),
            "Categoria desconhecida: x"
        );
    }

    /// Todas as pastas que o app trata como cache de shaders: (base, caminho).
    const SHADER_FOLDERS: &[(&str, &str)] = &[
        ("local", "D3DSCache"),
        ("local", r"NVIDIA\DXCache"),
        ("local", r"NVIDIA\GLCache"),
        ("local", r"NVIDIA Corporation\NV_Cache"),
        ("local", r"AMD\Dx9Cache"),
        ("local", r"AMD\DxCache"),
        ("local", r"AMD\DxcCache"),
        ("local", r"AMD\GLCache"),
        ("local", r"AMD\OglCache"),
        ("local", r"AMD\OglpCache"),
        ("local", r"AMD\VkCache"),
        ("local", r"Intel\ShaderCache"),
        ("low", r"NVIDIA\PerDriverVersion\DXCache"),
        ("low", r"NVIDIA\PerDriverVersion\GLCache"),
        ("low", r"AMD\Dx9Cache"),
        ("low", r"AMD\DxCache"),
        ("low", r"AMD\DxcCache"),
        ("low", r"AMD\GLCache"),
        ("low", r"AMD\OglpCache"),
        ("low", r"AMD\VkCache"),
        ("low", r"Intel\ShaderCache"),
    ];

    /// Arquivos vizinhos, nas mesmas pastas de fabricante, que nunca podem sair.
    const SHADER_NEIGHBOURS: &[(&str, &str)] = &[
        ("local", r"NVIDIA\settings.bin"),
        ("local", r"NVIDIA\PerDriverVersion\profile.bin"),
        ("local", r"NVIDIA Corporation\GfeSDK\sdk.log"),
        ("local", r"AMD\CN\gmdb.blb"),
        ("local", r"AMD\DVR\clip.mp4"),
        ("local", r"AMD\cl.cache\kernel.bin"),
        ("local", r"Intel\config.ini"),
        ("low", r"NVIDIA\PerDriverVersion\drs.bin"),
        ("low", r"AMD\settings.json"),
        ("low", r"Intel\other\data.bin"),
    ];

    fn shader_fixture(folders: &[(&str, &str)]) -> (fsutil::tests::TempDir, TargetDef, Vec<std::path::PathBuf>) {
        let t = fsutil::tests::TempDir::new("shaders");
        let files = folders
            .iter()
            .map(|(base, dir)| t.file(&format!(r"{base}\{dir}\sub\entry.bin"), 10))
            .collect();
        let def = TargetDef {
            kind: Kind::Shaders(sources::shader_vendor_rules_in(
                Some(&t.0.join("local")),
                Some(&t.0.join("low")),
            )),
            ..target_defs().into_iter().find(|d| d.id == "shader_cache").unwrap()
        };
        (t, def, files)
    }

    #[test]
    fn every_shader_folder_is_cleaned_and_neighbours_survive() {
        fake_processes(&["explorer.exe", "steam.exe"]);
        let (t, def, files) = shader_fixture(SHADER_FOLDERS);
        let neighbours: Vec<_> = SHADER_NEIGHBOURS
            .iter()
            .map(|(base, rel)| t.file(&format!(r"{base}\{rel}"), 5))
            .collect();
        // Cada pasta é encontrada, e só ela.
        let (bytes, count, parts) = measure_target(&def, &mut Reporter::new("test", None));
        assert_eq!((bytes, count), (10 * files.len() as u64, files.len() as u64));
        let labels: Vec<_> = parts.iter().map(|p| (p.label.as_str(), p.size_bytes)).collect();
        assert_eq!(labels, [("DirectX", 10), ("NVIDIA", 50), ("AMD", 130), ("Intel", 20)]);
        let mut report = CleanupReport::default();
        run_target(&def, &mut report, &mut Reporter::new("test", None));
        assert_eq!(report.deleted_files, files.len() as u64);
        for f in files {
            assert!(!f.exists(), "{f:?}");
        }
        for f in neighbours {
            assert!(f.exists(), "{f:?}");
        }
    }

    #[test]
    fn only_vendors_present_on_the_pc_are_listed() {
        let (_t, def, _) = shader_fixture(&[("local", r"AMD\OglCache")]);
        let (_, _, parts) = measure_target(&def, &mut Reporter::new("test", None));
        assert_eq!(
            parts,
            [CleanupPart {
                label: "AMD".into(),
                size_bytes: 10
            }]
        );
    }

    #[test]
    fn shaders_are_kept_while_a_game_is_open_or_unknown() {
        for processes in [&["explorer.exe", "cs2.exe"][..], &["r5apex.exe"], &[]] {
            fake_processes(processes);
            let (_t, def, files) = shader_fixture(SHADER_FOLDERS);
            let mut report = CleanupReport::default();
            run_target(&def, &mut report, &mut Reporter::new("test", None));
            assert_eq!((report.deleted_files, report.errors.len()), (0, 1), "{processes:?}");
            assert!(files.iter().all(|f| f.exists()), "{processes:?}");
        }
    }

    #[test]
    fn shader_cleanup_stops_between_vendors_and_between_folders() {
        let folders = &SHADER_FOLDERS[..3];
        for cleaned in [1, 2] {
            let (_t, def, files) = shader_fixture(folders);
            let mut snapshots = vec![&["explorer.exe"][..]; cleaned];
            snapshots.push(&["cs2.exe"]);
            snapshots.push(&["explorer.exe"]);
            fake_process_snapshots(&snapshots);

            let mut report = CleanupReport::default();
            run_target(&def, &mut report, &mut Reporter::new("test", None));

            assert_eq!(report.deleted_files, cleaned as u64);
            assert!(files[..cleaned].iter().all(|f| !f.exists()));
            assert!(files[cleaned..].iter().all(|f| f.exists()));
            assert_eq!(report.errors.len(), 1);
            assert!(report.errors[0].contains("Counter-Strike 2"));
        }
    }

    #[test]
    fn shader_blocker_messages() {
        assert_eq!(blocker_for(&["explorer.exe".into()]), None);
        assert!(blocker_for(&["cs2.exe".into()]).unwrap().contains("Counter-Strike 2"));
        assert!(blocker_for(&[]).is_some());
        for locale in crate::i18n::SUPPORTED_LOCALES {
            for key in ["cleanup.shaderGameOpen", "cleanup.shaderGameUnknown"] {
                assert!(
                    crate::_rust_i18n_try_translate(locale, key).is_some(),
                    "{locale}: {key}"
                );
            }
            let name = t!("cleanup.targets.shaderCache.name", locale = locale);
            for vendor in ["DirectX", "NVIDIA", "AMD"] {
                assert!(name.contains(vendor), "{locale}: {name}");
            }
        }
    }

    #[test]
    fn whole_target_counts_add_to_per_file_progress() {
        let (mut progress, received) = crate::progress::capture();
        let mut report = CleanupReport::default();
        progress.files(3);
        report.deleted_files = 2;
        report.skipped_files = 1;
        count_whole_target(&mut report, &mut progress, |report| report.deleted_files += 5);
        count_whole_target(&mut report, &mut progress, |report| {
            report.deleted_files += 2;
            report.skipped_files += 1;
        });
        count_whole_target(&mut report, &mut progress, |report| report.deleted_files += 7);
        progress.files(1);
        progress.items(4, 4);
        assert_eq!(received.lock().unwrap().last().unwrap()["filesDone"], 19);
    }

    #[test]
    fn clean_rules_temp_dir() {
        let t = fsutil::tests::TempDir::new("cleanrules");
        t.file("a.tmp", 11);
        t.file(r"d\b.tmp", 22);
        let mut report = CleanupReport::default();
        let (mut progress, received) = crate::progress::capture();
        clean_rules(&[Rule::dir(&t.0, "")], &mut report, &mut progress);
        progress.items(1, 1);
        let received = received.lock().unwrap();
        assert_eq!(received.last().unwrap()["filesDone"], 2);
        assert_eq!(report.freed_bytes, 33);
        assert_eq!(report.deleted_files, 2);
        assert!(!t.0.join("d").exists());
    }
}
