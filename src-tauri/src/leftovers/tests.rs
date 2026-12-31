//! Tudo em pastas temporárias e em `HKCU\Software\FreeBoostTest\...`: nada do PC é lido como candidato,
//! e a "Lixeira" é outra pasta temporária.

use super::*;
use crate::cleanup::fsutil::RuleRoot;
use crate::cleanup::fsutil::tests::{TempDir, junction};
use crate::deepscan::orphans::RootKind;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const NAME: &str = "Cool Tool 3.1 (x64)";
const PUBLISHER: &str = "Acme Labs, Inc.";
const ID: &str = r"hklm|CoolTool_is1";

fn facts<'a>(location: Option<&'a str>, icon: Option<&'a Path>) -> Facts<'a> {
    Facts {
        name: NAME,
        publisher: PUBLISHER,
        version: Some("3.1.0"),
        install_location: location,
        derived_dir: None,
        icon,
    }
}

/// Chave de teste própria, apagada no Drop.
struct TestKey(String);

impl TestKey {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = Self(format!(
            r"{}\leftovers-{}-{nanos}",
            safety::TEST_REGISTRY_SANDBOX,
            std::process::id()
        ));
        safety::ensure_test_registry_sandbox(Hive::Hkcu, &key.0).unwrap();
        key.set(r"Software", "", "");
        key
    }

    fn set(&self, sub: &str, name: &str, value: &str) {
        let (k, _) = Hive::Hkcu.root().create_subkey(format!(r"{}\{sub}", self.0)).unwrap();
        k.set_value(name, &value).unwrap();
    }

    fn exists(&self, sub: &str) -> bool {
        crate::util::registry::key_exists(Hive::Hkcu, &format!(r"{}\{sub}", self.0))
    }

    fn leak(&self, sub: &str) -> &'static [(Hive, &'static str)] {
        let base: &'static str = Box::leak(format!(r"{}\{sub}", self.0).into_boxed_str());
        Box::leak(Box::new([(Hive::Hkcu, base)]))
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = Hive::Hkcu.root().delete_subkey_all(&self.0);
        let _ = Hive::Hkcu.root().delete_subkey(safety::TEST_REGISTRY_SANDBOX);
    }
}

/// Um PC de mentira logo depois da desinstalação.
struct Pc {
    env: Env,
    who: Identity,
    key: TestKey,
    installed: Rc<RefCell<InstalledIndex>>,
    gone: Rc<Cell<bool>>,
    recycle_fails: Rc<Cell<bool>>,
    dir: TempDir,
}

impl Pc {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(prepare: impl FnOnce(&TempDir)) -> Self {
        let dir = TempDir::new("leftovers");
        for d in ["roaming", "programs", "desktop", "bin", "backups"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let root = |name: &str, kind, needs_admin| CandidateRoot {
            root: RuleRoot::new(&dir.join(name), Path::new("")),
            kind,
            needs_admin,
        };
        let roots = vec![
            root("roaming", RootKind::Data, false),
            root("programs", RootKind::Install, true),
        ];
        // Antes de desinstalar: o programa está em `programs\Acme Labs\Cool Tool`.
        let exe = dir.file(r"programs\Acme Labs\Cool Tool\cooltool.exe", 10);
        prepare(&dir);
        let location = exe.parent().unwrap().to_string_lossy().into_owned();
        let who = Identity::capture_with(ID, &facts(Some(&location), Some(&exe)), &roots);
        assert!(who.install_dir.is_some());
        // O desinstalador tirou o executável.
        fs::remove_file(&exe).unwrap();

        let key = TestKey::new();
        key.set("Run", "Keep", r"C:\Windows\explorer.exe");
        let group = |id: &'static str, sub: &str| {
            let real = registry::reg_groups().into_iter().find(|g| g.id == id).unwrap();
            RegGroupDef {
                bases: key.leak(sub),
                ..real
            }
        };
        let installed = Rc::new(RefCell::new(InstalledIndex::default()));
        let gone = Rc::new(Cell::new(true));
        let recycle_fails = Rc::new(Cell::new(false));
        let bin = dir.join("bin");
        let env = Env {
            shortcuts: vec![ShortcutDir {
                path: dir.join("desktop"),
                depth: 0,
                needs_admin: false,
            }],
            software: vec![(Hive::Hkcu, format!(r"{}\Software", key.0))],
            classes: format!(r"{}\Classes", key.0),
            documents: None,
            toast: None,
            groups: vec![group("reg_run", "Run"), group("reg_app_paths", "App Paths")],
            elevated: true,
            backup_dir: dir.join("backups"),
            index: Box::new({
                let (installed, roots) = (installed.clone(), roots.clone());
                move |_| installed.borrow().clone().finish(&roots)
            }),
            entry_gone: Box::new({
                let gone = gone.clone();
                move |_| gone.get()
            }),
            // O "atalho" de teste guarda o destino como texto.
            shortcut_target: Box::new(|p| fs::read_to_string(p).ok()),
            recycle: Box::new({
                let fails = recycle_fails.clone();
                move |p| {
                    if fails.get() {
                        return Err(io::Error::other("Lixeira"));
                    }
                    let n = fs::read_dir(&bin)?.count();
                    fs::rename(p, bin.join(n.to_string()))
                }
            }),
            roots,
        };
        Self {
            env,
            who,
            key,
            installed,
            gone,
            recycle_fails,
            dir,
        }
    }

    fn scan(&self) -> Vec<Found> {
        scan(&self.env, &self.who, &AtomicBool::new(false), None, None).unwrap()
    }

    /// Caminhos relativos à pasta de teste (ou à chave de teste).
    fn paths(&self) -> Vec<String> {
        let key = format!(r"HKCU\{}\", self.key.0);
        let base = format!(r"{}\", self.dir.to_string_lossy());
        self.scan()
            .iter()
            .map(|f| f.view.path.replace(&key, "").replace(&base, ""))
            .collect()
    }

    fn finds(&self, path: &str) -> bool {
        self.paths().iter().any(|p| p == path)
    }

    fn item(&self, end: &str) -> Leftover {
        self.scan()
            .into_iter()
            .map(|f| f.view)
            .find(|v| v.path.ends_with(end))
            .unwrap_or_else(|| panic!("{end} não apareceu"))
    }

    fn review(&self) -> Review {
        Review {
            id: "1".into(),
            identity: self.who.clone(),
            items: self.scan(),
        }
    }

    fn remove(&self, review: &Review) -> LeftoverResult {
        let ids = review.items.iter().map(|i| i.view.id.clone()).collect();
        remove(&self.env, review, &ids, &AtomicBool::new(false))
    }

    fn link(&self, name: &str, target: &str) {
        fs::write(self.dir.join("desktop").join(name), target).unwrap();
    }

    fn install_path(&self, rel: &str) -> String {
        self.dir
            .join(r"programs\Acme Labs\Cool Tool")
            .join(rel)
            .to_string_lossy()
            .into_owned()
    }
}

#[test]
fn only_exact_product_names_match() {
    let n = Names::new(
        NAME,
        PUBLISHER,
        Some("3.1.0"),
        &["cool".into(), "tool".into(), "acmelabs".into()],
    );
    for same in ["Cool Tool", "cool-tool", "CoolTool", "Cool Tool 3.1", "Cool Tool x64"] {
        assert_eq!(n.matches(same), Some(true), "{same}");
    }
    // Nome curto registrado pelo próprio programa: vale, mas é fraco.
    assert_eq!(n.matches("Cool"), Some(false));
    for other in [
        "Tool",
        "Cool Tool Pro",
        "Cool Tool Beta",
        "Cool Tool 2",
        "Cool Tools",
        "My Cool Tool",
        "Acme Labs",
    ] {
        assert_eq!(n.matches(other), None, "{other}");
    }
    let zip = Names::new("7-Zip 24.08 (x64)", "Igor Pavlov", Some("24.08"), &[]);
    assert_eq!(zip.matches("7-Zip"), Some(true));
    assert_eq!(zip.matches("Zip"), None);
    let npp = Names::new("Notepad++ (64-bit x64)", "Notepad++ Team", None, &[]);
    assert_eq!(npp.matches("Notepad++"), Some(true));
    assert_eq!(npp.matches("Notepad"), None);
    let cpuz = Names::new("CPUID CPU-Z 2.10", "CPUID, Inc.", Some("2.10"), &[]);
    assert_eq!(cpuz.matches("CPU-Z"), Some(true));
    assert_eq!(cpuz.matches("CPUID"), None, "só o fabricante");
    let updater = Names::new("Acme Updater", "Acme", None, &[]);
    assert!(
        updater.is_shared_component("Updater"),
        "pode ser de todos os produtos da Acme"
    );
    assert!(!updater.is_shared_component("Acme Updater"));
    assert!(Names::new("X", "", None, &[]).product.is_empty());
}

#[test]
fn complete_uninstall_is_refused_for_protected_programs() {
    let block = |name: &str, publisher: &str| {
        complete_block(&Facts {
            name,
            publisher,
            ..Default::default()
        })
    };
    use CompleteBlock::*;
    assert_eq!(block("FreeBoost", ""), Some(FreeBoost));
    assert_eq!(block("FACEIT AC", "FACEIT LTD"), Some(Game));
    assert_eq!(block("Ubisoft Connect", "Ubisoft"), Some(Game));
    assert_eq!(block("Some Suite", "Kaspersky"), Some(Security));
    assert_eq!(block("Razer Cortex", "Razer Inc."), Some(Driver));
    assert_eq!(block("Visual Studio Code", "Microsoft Corporation"), Some(Windows));
    assert_eq!(block("Mozilla Firefox", "Mozilla"), Some(Unsupported));
    assert_eq!(block("Go", ""), Some(Unsupported));
    assert_eq!(block("VLC media player", "VideoLAN"), None);
    assert_eq!(block(NAME, PUBLISHER), None);
    // Jogo sem nada no nome: a pasta entrega.
    let t = TempDir::new("leftover-game");
    t.file(r"Pretty Quest\UnityPlayer.dll", 1);
    let dir = t.join("Pretty Quest");
    let game = Facts {
        name: "Pretty Quest",
        derived_dir: Some(&dir),
        ..Default::default()
    };
    assert_eq!(complete_block(&game), Some(Game));
}

#[test]
fn wrong_install_locations_are_refused() {
    let t = TempDir::new("leftover-location");
    let exe = t.file(r"apps\Cool Tool\cooltool.exe", 1);
    t.file(r"apps\Other\readme.txt", 1);
    let root = CandidateRoot {
        root: RuleRoot::new(&t.join("apps"), Path::new("")),
        kind: RootKind::Install,
        needs_admin: false,
    };
    let captured = |location: &str| {
        Identity::capture_with(ID, &facts(Some(location), Some(&exe)), std::slice::from_ref(&root)).install_dir
    };
    let text = |rel: &str| t.join(rel).to_string_lossy().into_owned();
    assert!(captured(&text(r"apps\Cool Tool")).is_some());
    assert!(captured(&format!(r"{}\", text(r"apps\Cool Tool"))).is_some());
    let link = t.join(r"apps\link");
    junction(&link, &t.join("apps"));
    for bad in [
        text("apps"),
        text(""),
        text(r"apps\Other"),
        text(r"apps\missing\Cool Tool"),
        // Por dentro de uma junção: o nome bate, o caminho real é outro.
        text(r"apps\link\Cool Tool"),
        r"C:\".into(),
        r"C:\Program Files".into(),
        r"C:\Windows\Cool Tool".into(),
        r"\\server\share\Cool Tool".into(),
        r"..\Cool Tool".into(),
        String::new(),
    ] {
        assert!(captured(&bad).is_none(), "{bad}");
    }
    let _ = fs::remove_dir(&link);
}

#[test]
fn finds_folders_shortcuts_and_registry_of_the_program_only() {
    let pc = Pc::new();
    pc.dir.file(r"programs\Acme Labs\Cool Tool\log.txt", 5);
    pc.dir.file(r"programs\Acme Labs\Other App\other.txt", 5);
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    pc.dir.file(r"roaming\Acme Labs\Cool Tool\settings.ini", 7);
    pc.dir.file(r"roaming\Acme Labs\Shared\x.ini", 7);
    pc.dir.file(r"roaming\Cool Tool Pro\settings.ini", 7);
    pc.link("Cool Tool.lnk", &pc.install_path("cooltool.exe"));
    pc.link("Elsewhere.lnk", r"C:\nowhere-freeboost\x.exe");
    pc.link("Alive.lnk", &pc.install_path("log.txt"));
    pc.key.set(r"Software\Cool Tool\Settings", "a", "1");
    pc.key.set(r"Software\Acme Labs\Cool Tool", "a", "1");
    pc.key.set(r"Software\Acme Labs\Other App", "a", "1");
    pc.key.set(r"Software\Cool Tool Pro", "a", "1");
    pc.key.set(
        "Run",
        "Cool",
        &format!("\"{}\" --tray", pc.install_path("cooltool.exe")),
    );
    pc.key.set("Run", "Missing", r"C:\nowhere-freeboost\x.exe");
    pc.key
        .set(r"App Paths\cooltool.exe", "", &pc.install_path("cooltool.exe"));

    let mut paths = pc.paths();
    paths.sort();
    let mut expected = vec![
        r"App Paths\cooltool.exe",
        "Run → Cool",
        r"Software\Acme Labs\Cool Tool",
        r"Software\Cool Tool",
        r"desktop\Cool Tool.lnk",
        r"programs\Acme Labs\Cool Tool",
        r"roaming\Acme Labs\Cool Tool",
        r"roaming\Cool Tool",
    ];
    expected.sort();
    assert_eq!(paths, expected);
    assert!(pc.scan().iter().all(|f| f.view.selected));
    assert_eq!(pc.item(r"roaming\Cool Tool").size_bytes, Some(7));
}

#[test]
fn another_installed_edition_hides_everything_shared() {
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    pc.key.set(r"Software\Cool Tool", "a", "1");
    pc.link("Cool Tool.lnk", &pc.install_path("cooltool.exe"));
    pc.installed.borrow_mut().add_name("Cool Tool Pro 4");
    assert_eq!(pc.paths(), [r"desktop\Cool Tool.lnk"], "só a referência quebrada");
}

#[test]
fn folder_used_by_another_program_is_hidden() {
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    assert!(pc.finds(r"roaming\Cool Tool"));
    let inside = pc.dir.join(r"roaming\Cool Tool\plugins\zzz.dll");
    pc.installed.borrow_mut().add_path(&inside.to_string_lossy());
    assert!(!pc.finds(r"roaming\Cool Tool"));
}

#[test]
fn personal_data_and_weak_links_come_unselected() {
    for personal in [
        r"projects\a.txt",
        r"Backup\a.txt",
        "library.db",
        "notes.docx",
        r"IndexedDB\0.log",
        "mysave01.dat",
    ] {
        let pc = Pc::new();
        pc.dir.file(&format!(r"roaming\Cool Tool\{personal}"), 7);
        let item = pc.item(r"roaming\Cool Tool");
        assert!(item.personal && !item.selected, "{personal}");
    }
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\tools\unknown.exe", 7);
    let item = pc.item(r"roaming\Cool Tool");
    assert!(!item.personal && !item.selected, "executável que não era do programa");
}

#[test]
fn folders_with_links_or_game_files_are_hidden() {
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    let link = pc.dir.join(r"roaming\Cool Tool\link");
    junction(&link, &pc.dir.join("desktop"));
    assert!(!pc.finds(r"roaming\Cool Tool"), "junção dentro");
    fs::remove_dir(&link).unwrap();
    assert!(pc.finds(r"roaming\Cool Tool"));
    pc.dir.file(r"roaming\Cool Tool\steam_api64.dll", 7);
    assert!(!pc.finds(r"roaming\Cool Tool"), "arquivo de jogo");

    let pc = Pc::new();
    pc.dir.file(r"desktop\real\a.txt", 1);
    junction(&pc.dir.join(r"roaming\Cool Tool"), &pc.dir.join(r"desktop\real"));
    assert!(!pc.finds(r"roaming\Cool Tool"), "a própria pasta é junção");
    let _ = fs::remove_dir(pc.dir.join(r"roaming\Cool Tool"));
}

#[test]
fn registry_key_that_cites_a_living_program_is_hidden() {
    let pc = Pc::new();
    let exe = pc.dir.file(r"desktop\copy\cooltool.exe", 1);
    pc.key.set(r"Software\Cool Tool\Paths", "exe", &exe.to_string_lossy());
    assert!(!pc.finds(r"Software\Cool Tool"));
}

#[test]
fn removal_recycles_files_and_backs_up_the_registry() {
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    pc.key.set(r"Software\Cool Tool\Settings", "a", "1");
    pc.key.set("Run", "Cool", &pc.install_path("cooltool.exe"));
    pc.link("Cool Tool.lnk", &pc.install_path("cooltool.exe"));
    let review = pc.review();
    // 2 pastas, 1 atalho, 2 itens de registro.
    assert_eq!(review.items.len(), 5);
    let r = pc.remove(&review);
    assert!(r.kept.is_empty(), "{:?}", r.kept);
    assert_eq!(r.removed.len(), 5);
    assert!(r.recycled_bytes >= 7);
    assert!(!pc.dir.join(r"roaming\Cool Tool").exists());
    assert_eq!(fs::read_dir(pc.dir.join("bin")).unwrap().count(), 3);
    assert!(!pc.key.exists(r"Software\Cool Tool"));
    assert!(pc.key.exists("Run"), "só o valor sai");
    // Um backup por item, mesmo no mesmo segundo.
    let backups = crate::restore::list_backups_in(&pc.dir.join("backups")).unwrap();
    assert_eq!(backups.len(), 2);
    assert!(backups.iter().all(|b| b.locked.is_none()));
}

#[test]
fn only_the_chosen_items_are_removed() {
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    pc.key.set(r"Software\Cool Tool", "a", "1");
    let review = pc.review();
    let id = &review
        .items
        .iter()
        .find(|i| i.view.path.ends_with(r"roaming\Cool Tool"))
        .unwrap()
        .view
        .id;
    let r = remove(&pc.env, &review, &HashSet::from([id.clone()]), &AtomicBool::new(false));
    assert_eq!(r.removed.len(), 1);
    assert!(pc.key.exists(r"Software\Cool Tool"));
    assert!(pc.dir.join(r"programs\Acme Labs\Cool Tool").exists());
}

#[test]
fn everything_is_checked_again_before_removing() {
    let settings = r"roaming\Cool Tool\settings.ini";
    let kept_after = |change: &dyn Fn(&Pc)| {
        let pc = Pc::new();
        pc.dir.file(settings, 7);
        let review = pc.review();
        assert_eq!(review.items.len(), 2);
        change(&pc);
        let r = pc.remove(&review);
        assert!(pc.dir.join(r"roaming\Cool Tool").exists());
        r.kept
            .iter()
            .find(|k| k.path.ends_with(r"roaming\Cool Tool"))
            .unwrap_or_else(|| panic!("saiu: {:?}", r.removed))
            .reason
    };
    assert_eq!(kept_after(&|pc| pc.gone.set(false)), KeptReason::Reinstalled);
    assert_eq!(
        kept_after(&|pc| pc.installed.borrow_mut().add_name("Cool Tool")),
        KeptReason::InUse
    );
    assert_eq!(
        kept_after(&|pc| pc.installed.borrow_mut().add_process("cooltool.exe")),
        KeptReason::InUse
    );
    assert_eq!(
        kept_after(&|pc| {
            pc.dir.file(r"roaming\Cool Tool\new.txt", 1);
        }),
        KeptReason::Changed
    );
    assert_eq!(
        kept_after(&|pc| pc.recycle_fails.set(true)),
        KeptReason::RecycleFailed,
        "a Lixeira recusou: nada é apagado direto"
    );
    assert_eq!(
        kept_after(&|pc| {
            // Trocada por uma junção para outra pasta com o mesmo conteúdo.
            let real = pc.dir.join(r"roaming\Cool Tool");
            fs::rename(&real, pc.dir.join(r"desktop\moved")).unwrap();
            junction(&real, &pc.dir.join(r"desktop\moved"));
        }),
        KeptReason::Changed
    );
}

#[test]
fn without_admin_the_rest_is_still_removed() {
    let mut pc = Pc::new();
    pc.env.elevated = false;
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    let install = pc.item(r"programs\Acme Labs\Cool Tool");
    assert!(install.needs_admin && !install.selected);
    let r = pc.remove(&pc.review());
    assert_eq!(r.removed.len(), 1);
    assert_eq!(r.kept.len(), 1);
    assert_eq!(r.kept[0].reason, KeptReason::NeedsAdmin);
    assert!(pc.dir.join(r"programs\Acme Labs\Cool Tool").exists());
}

#[test]
fn cancelled_removal_keeps_what_is_left() {
    let pc = Pc::new();
    let review = pc.review();
    let ids = review.items.iter().map(|i| i.view.id.clone()).collect();
    let r = remove(&pc.env, &review, &ids, &AtomicBool::new(true));
    assert!(r.removed.is_empty());
    assert_eq!(r.kept[0].reason, KeptReason::Cancelled);
    assert!(scan(&pc.env, &pc.who, &AtomicBool::new(true), None, None).is_none());
}

#[test]
fn state_only_accepts_ids_of_the_current_review() {
    let state = LeftoverState::default();
    let pc = Pc::new();
    pc.dir.file(r"roaming\Cool Tool\settings.ini", 7);
    let who = pc.who.clone();
    let make = || Pc::new().env;
    // Sem uma desinstalação completa concluída não há busca.
    assert!(state.run_scan(make, ID).is_err());
    state.set_ready(who.clone());
    state.forget(ID);
    assert!(state.run_scan(make, ID).is_err(), "descartada");

    state.set_ready(who);
    let env = RefCell::new(Some(pc.env));
    let review = state.run_scan(|| env.take().unwrap(), ID).unwrap();
    assert_eq!(review.items.len(), 2);
    let ids = || vec![review.items[0].id.clone()];
    assert!(state.run_remove(make, "999", ids()).is_err(), "outra revisão");
    assert!(state.run_remove(make, &review.id, vec![r"C:\x".into()]).is_err());
    assert!(state.run_remove(make, &review.id, vec![]).is_err());
    assert!(state.run_scan(make, ID).is_err(), "a busca vale uma vez");
    state.forget(ID);
    assert!(state.run_remove(make, &review.id, ids()).is_err(), "fechada");
    assert!(state.lock().running.is_none());
}

/// Regressão: os `.pak` do Chromium faziam todo app Electron passar por jogo.
#[test]
fn electron_paks_are_not_game_files_but_unreal_paks_are() {
    const ELECTRON: [&str; 4] = [
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
        "resources.pak",
        r"locales\pt-BR.pak",
    ];
    const GAMES: [&str; 5] = [
        r"Quest\Content\Paks\Quest-Windows.pak",
        r"Content\Paks\resources.pak",
        "data.pak",
        "UnityPlayer.dll",
        "steam_api64.dll",
    ];
    let t = TempDir::new("leftover-pak");
    let block = |tag: &str, files: &[&str]| {
        for f in files {
            t.file(&format!(r"{tag}\{f}"), 1);
        }
        let dir = t.join(tag);
        complete_block(&Facts {
            name: "Pretty Notes",
            derived_dir: Some(&dir),
            ..Default::default()
        })
    };
    assert_eq!(block("electron", &ELECTRON), None);
    for (i, game) in GAMES.iter().enumerate() {
        assert_eq!(block(&format!("app{i}"), &[*game]), Some(CompleteBlock::Game), "{game}");
    }

    let shown = |files: &[&str]| {
        let pc = Pc::new();
        for f in files {
            pc.dir.file(&format!(r"roaming\Cool Tool\{f}"), 1);
        }
        pc.finds(r"roaming\Cool Tool")
    };
    assert!(shown(&ELECTRON));
    for game in GAMES {
        assert!(!shown(&[game]), "{game}");
    }
}

/// Usa a Lixeira de verdade (só com arquivos criados aqui). Rodar à mão:
/// `cargo test --lib live_recycle_bin_accepts_a_verified_folder_and_shortcut -- --ignored`.
#[test]
#[ignore]
fn live_recycle_bin_accepts_a_verified_folder_and_shortcut() {
    let t = TempDir::new("live-recycle");
    let file = t.file(r"folder\file.txt", 3);
    let folder = file.parent().unwrap();
    fsutil::with_verified_dir(folder, |path, guard| {
        fsutil::verify_dir_handle(path, guard)?;
        crate::backups::recycle_bin(path)
    })
    .unwrap();
    assert!(!folder.exists());

    let link = t.file("fake.lnk", 3);
    assert_eq!(
        fsutil::recycle_file_with(&link, crate::backups::recycle_bin).unwrap(),
        3
    );
    assert!(!link.exists());
}

/// Regressão: cancelar uma busca e começar a do próximo programa falhava com "ocupado".
#[test]
fn next_search_waits_for_the_cancelled_one_to_stop() {
    let state = LeftoverState::default();
    let who = Pc::new().who;
    let other = Identity {
        id: "hkcu|Other".into(),
        ..who.clone()
    };
    state.set_ready(who);
    state.set_ready(other);
    let (started_tx, started) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let first = s.spawn(|| {
            state.run_scan(
                move || {
                    started_tx.send(()).unwrap();
                    wait.recv().unwrap();
                    Pc::new().env
                },
                ID,
            )
        });
        started.recv().unwrap();
        state.forget(ID);
        let second = s.spawn(|| state.run_scan(|| Pc::new().env, "hkcu|Other"));
        release.send(()).unwrap();
        assert!(first.join().unwrap().is_err(), "cancelada");
        assert!(second.join().unwrap().is_ok());
    });
}

#[test]
fn software_backups_can_be_restored_only_for_program_keys() {
    assert!(is_restorable_key(Hive::Hkcu, r"Software\Cool Tool"));
    assert!(is_restorable_key(
        Hive::Hklm,
        r"SOFTWARE\WOW6432Node\Acme Labs\Cool Tool"
    ));
    for (hive, key) in [
        (Hive::Hkcu, r"Software"),
        (Hive::Hkcu, r"Software\Microsoft\Windows"),
        (Hive::Hkcu, r"Software\Classes\Cool Tool"),
        (Hive::Hkcu, r"Software\Policies\Cool Tool"),
        (Hive::Hklm, r"SOFTWARE\WOW6432Node"),
        (Hive::Hklm, r"SOFTWARE\Khronos\Vulkan"),
        (Hive::Hkcu, r"Software\Valve\Cool Tool"),
        (Hive::Hkcu, r"Software\Acme Labs\Cool Tool\Deep"),
        (Hive::Hklm, r"SYSTEM\CurrentControlSet"),
        (Hive::Hkcu, r"Softwarex\Cool Tool"),
    ] {
        assert!(!is_restorable_key(hive, key), "{key}");
    }
}

/// Regressão (teste ao vivo): o Greenshot saiu, mas o CLSID que ele deixou (`"...\Greenshot.exe"
/// -ToastActivated`) e a pasta de instalação ainda lá faziam ele contar como instalado, e a busca vinha vazia.
#[test]
fn greenshot_data_folders_show_up_while_its_install_folder_remains() {
    let (dir, _key, env, who) = greenshot_pc(false);
    let found = scan(&env, &who, &AtomicBool::new(false), None, None).unwrap();
    for folder in [r"Roaming\Greenshot", r"Local\Greenshot"] {
        let path = dir.join(folder).to_string_lossy().into_owned();
        let item = found
            .iter()
            .find(|f| f.view.path == path)
            .unwrap_or_else(|| panic!("{folder} não apareceu"));
        assert!(item.view.selected && !item.view.personal, "{folder}");
    }
}

const CLSID_SERVER: &str = r"Classes\CLSID\{47726565-6e73-686f-7400-000000000000}\LocalServer32";
const TOAST_CLSID: &str = "{47726565-6e73-686f-7400-000000000000}";
const APP_ID: &str = r"Classes\AppUserModelId\Greenshot";
const PROG_ID: &str = r"Classes\Greenshot";
const EXT: &str = r"Classes\.greenshot";
const TOAST: &str = r"Local\ToastNotificationManagerCompat\Apps\Greenshot";
const INSTALL: &str = r"Local\Programs\Greenshot";

fn greenshot_pc(personal_install: bool) -> (TempDir, TestKey, Env, Identity) {
    let dir = TempDir::new("leftovers-greenshot");
    let root = |name: &str, kind| CandidateRoot {
        root: RuleRoot::new(&dir.join(name), Path::new("")),
        kind,
        needs_admin: false,
    };
    for parent in ["Roaming", "Backup", "Bin", "Desktop"] {
        fs::create_dir_all(dir.join(parent)).unwrap();
    }
    let exe = dir.file(r"Local\Programs\Greenshot\Greenshot.exe", 10);
    let roots = vec![
        root("Roaming", RootKind::Data),
        root("Local", RootKind::Data),
        root(r"Local\Programs", RootKind::Install),
    ];
    let location = exe.parent().unwrap().to_string_lossy().into_owned();
    let who = Identity::capture_with(
        r"hkcu|Greenshot_is1",
        &Facts {
            name: "Greenshot 1.3.328",
            publisher: "Greenshot",
            version: Some("1.3.328"),
            install_location: Some(&location),
            derived_dir: None,
            icon: Some(&exe),
        },
        &roots,
    );
    dir.file(r"Roaming\Greenshot\Greenshot.ini", 10);
    dir.file(r"Local\Greenshot\Greenshot.log", 10);
    dir.file(r"Local\Greenshot\greenshot-logo.png", 10);
    let icon = dir.file(&format!(r"{TOAST}\Icon.png"), 4);
    dir.file(&format!(r"{INSTALL}\leftover.dll"), 5);
    if personal_install {
        dir.file(&format!(r"{INSTALL}\Projects\saved.pdf"), 6);
        dir.file(r"Local\Greenshot\Profiles\preset.ini", 7);
    }
    fs::write(dir.join(r"Desktop\Greenshot.lnk"), exe.to_string_lossy().as_bytes()).unwrap();
    // O desinstalador tirou o executável; a pasta ainda está lá.
    fs::remove_file(&exe).unwrap();

    let key = TestKey::new();
    let command = format!(r#""{}" -ToastActivated"#, exe.to_string_lossy());
    key.set(CLSID_SERVER, "", &command);
    key.set(
        r"Classes\CLSID\{47726565-6e73-686f-7400-000000000000}\InprocServer32",
        "",
        r"C:\Windows\other.dll",
    );
    key.set(APP_ID, "DisplayName", "Greenshot");
    key.set(APP_ID, "IconUri", &icon.display().to_string());
    key.set(APP_ID, "IconBackgroundColor", "FFDDDDDD");
    key.set(APP_ID, "Has7.0.1Fix", "1");
    key.set(APP_ID, "CustomActivator", TOAST_CLSID);
    let app_id = Hive::Hkcu
        .root()
        .open_subkey_with_flags(format!(r"{}\{APP_ID}", key.0), winreg::enums::KEY_SET_VALUE)
        .unwrap();
    app_id.set_value("HasSentNotification", &1_u32).unwrap();
    key.set(PROG_ID, "", "");
    key.set(
        r"Classes\Greenshot\DefaultIcon",
        "",
        &format!(r#""{}",0"#, exe.display()),
    );
    key.set(r"Classes\Greenshot\shell\open\command", "", &command);
    key.set(EXT, "", "");
    key.set(r"Classes\.png", "", "Greenshot");
    key.set(r"Classes\AnotherProgram\shell\open\command", "", "");
    key.set(r"Software\Greenshot", "SavedFormat", "png");
    let classes = Hive::Hkcu
        .root()
        .open_subkey_with_flags(format!(r"{}\Classes", key.0), KEY_READ)
        .unwrap();
    let env = Env {
        shortcuts: vec![ShortcutDir {
            path: dir.join("Desktop"),
            depth: 0,
            needs_admin: false,
        }],
        software: vec![(Hive::Hkcu, format!(r"{}\Software", key.0))],
        classes: format!(r"{}\Classes", key.0),
        documents: None,
        toast: Some(fsutil::RuleRoot::new(
            &dir.join("Local"),
            Path::new(r"ToastNotificationManagerCompat\Apps"),
        )),
        groups: Vec::new(),
        elevated: false,
        backup_dir: dir.join("Backup"),
        index: Box::new({
            let roots = roots.clone();
            move |_| {
                let mut index = InstalledIndex::default();
                orphans::add_com_servers(&mut index, &classes.open_subkey("CLSID").unwrap(), true);
                orphans::add_open_commands(&mut index, &classes, true);
                index.finish(&roots)
            }
        }),
        entry_gone: Box::new(|_| true),
        shortcut_target: Box::new(|p| fs::read_to_string(p).ok()),
        recycle: Box::new({
            let bin = dir.join("Bin");
            move |p| fs::rename(p, bin.join(fs::read_dir(&bin)?.count().to_string()))
        }),
        roots,
    };
    (dir, key, env, who)
}

fn automatic(env: Env, who: Identity, options: AutomaticOptions) -> LeftoverResult {
    let state = LeftoverState::default();
    let _turn = state.begin_uninstall(&who.id, true).unwrap();
    let id = who.id.clone();
    let AutomaticCleanup::Finished {
        result,
        review_available,
    } = state.automatic_with(|| env, who, options)
    else {
        panic!("expected automatic cleanup to finish");
    };
    assert_eq!(state.lock().ready.contains_key(&id), review_available);
    result
}

#[test]
fn greenshot_automatic_options_cover_all_combinations_and_restore_each_class_backup() {
    for (remove_leftovers, remove_data) in [(false, false), (false, true), (true, false), (true, true)] {
        let (dir, key, env, who) = greenshot_pc(true);
        let link_bytes = fs::metadata(dir.join(r"Desktop\Greenshot.lnk")).unwrap().len();
        let result = automatic(
            env,
            who,
            AutomaticOptions {
                remove_leftovers,
                remove_data,
            },
        );
        let delete_data = remove_leftovers && remove_data;
        for file in [TOAST, r"Desktop\Greenshot.lnk"] {
            assert_eq!(dir.join(file).exists(), !remove_leftovers, "{file}");
        }
        for file in [INSTALL, r"Local\Greenshot", r"Roaming\Greenshot"] {
            assert_eq!(dir.join(file).exists(), !delete_data, "{file}");
        }
        for sub in [CLSID_SERVER, APP_ID, PROG_ID, EXT] {
            assert_eq!(key.exists(sub), !remove_leftovers, "{sub}");
        }
        assert!(key.exists(r"Classes\CLSID\{47726565-6e73-686f-7400-000000000000}\InprocServer32"));
        assert!(key.exists(r"Classes\.png"));
        assert!(key.exists(r"Classes\AnotherProgram"));
        assert_eq!(key.exists(r"Software\Greenshot"), !delete_data);
        assert_eq!(
            result.recycled_bytes,
            if remove_leftovers {
                4 + link_bytes + if delete_data { 48 } else { 0 }
            } else {
                0
            }
        );
        assert_eq!(
            result.removed.len(),
            usize::from(remove_leftovers) * 6 + usize::from(delete_data) * 4
        );
        if !remove_leftovers {
            assert_eq!(result.kept.len(), 10);
            assert!(
                result
                    .kept
                    .iter()
                    .all(|item| item.reason == KeptReason::CleanupDisabled)
            );
            continue;
        }
        assert_eq!(result.kept.len(), if delete_data { 0 } else { 4 });
        assert!(
            result
                .kept
                .iter()
                .all(|item| item.reason == KeptReason::SettingsAndData)
        );

        let mut restored = 0;
        for file in fs::read_dir(dir.join("Backup")).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            let sections = crate::restore::parse_reg_backup(&bytes).unwrap();
            if !sections[0].key.starts_with(&format!(r"{}\Classes\", key.0)) {
                continue;
            }
            let text = String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            let production = text.replace(
                &format!(r"HKEY_CURRENT_USER\{}\", key.0),
                r"HKEY_CURRENT_USER\Software\",
            );
            let production: Vec<u8> = production.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(
                crate::restore::checked_backup(&production).is_some(),
                "{}",
                sections[0].key
            );
            crate::restore::write_backup(&sections).unwrap();
            restored += 1;
        }
        assert_eq!(restored, 4);
        let app = Hive::Hkcu.root().open_subkey(format!(r"{}\{APP_ID}", key.0)).unwrap();
        assert_eq!(app.get_value::<u32, _>("HasSentNotification").unwrap(), 1);
        assert_eq!(app.get_value::<String, _>("Has7.0.1Fix").unwrap(), "1");
        assert_eq!(app.get_value::<String, _>("IconBackgroundColor").unwrap(), "FFDDDDDD");
        assert_eq!(app.get_value::<String, _>("CustomActivator").unwrap(), TOAST_CLSID);
        for sub in [
            CLSID_SERVER,
            APP_ID,
            PROG_ID,
            EXT,
            r"Classes\Greenshot\DefaultIcon",
            r"Classes\Greenshot\shell\open\command",
        ] {
            assert!(key.exists(sub), "{sub}");
        }
    }
}

#[test]
fn toast_app_id_survives_unknown_values_and_unrelated_activators_with_the_owner_reason() {
    for (name, value) in [
        ("OtherValue", "1"),
        ("Has7.0.1Fix", "2"),
        ("IconBackgroundColor", "bad color"),
        ("CustomActivator", "invalid guid"),
        ("CustomActivator", "{47726565-6e73-686f-7400-000000000001}"),
    ] {
        let (dir, key, env, who) = greenshot_pc(false);
        key.set(APP_ID, name, value);
        key.set(
            r"Classes\CLSID\{47726565-6e73-686f-7400-000000000001}\LocalServer32",
            "",
            &format!("\"{}\" -ToastActivated", dir.join(r"Other\foreign.exe").display()),
        );
        let result = automatic(
            env,
            who,
            AutomaticOptions {
                remove_leftovers: true,
                remove_data: false,
            },
        );
        assert!(key.exists(APP_ID));
        let kept = result.kept.iter().find(|item| item.path.ends_with(APP_ID)).unwrap();
        assert_eq!(kept.reason, KeptReason::UncertainOwner, "{name}");
    }
}

#[test]
fn toolkit_executable_app_id_is_backed_up_and_restored_only_when_owned() {
    for scenario in ["valid", "other_folder", "present", "guid", "unknown"] {
        let (dir, key, env, who) = greenshot_pc(false);
        let exe = if scenario == "other_folder" {
            dir.join(r"Other\Greenshot.exe")
        } else {
            dir.join(r"Local\Programs\Greenshot\Greenshot.exe")
        };
        if scenario == "present" {
            fs::write(&exe, b"present").unwrap();
        }
        let app = format!(
            r"Classes\AppUserModelId\{}",
            exe.display().to_string().replace('\\', "/")
        );
        let icon = dir.file(
            r"Local\ToastNotificationManagerCompat\Apps\47726565-6e73-686f-7400-000000000000\Icon.png",
            4,
        );
        key.set(&app, "DisplayName", "Greenshot");
        key.set(&app, "IconUri", &icon.display().to_string());
        key.set(&app, "IconBackgroundColor", "FFDDDDDD");
        key.set(&app, "Has7.0.1Fix", "1");
        key.set(
            &app,
            "CustomActivator",
            if scenario == "guid" {
                "{47726565-6e73-686f-7400-000000000001}"
            } else {
                TOAST_CLSID
            },
        );
        if scenario == "unknown" {
            key.set(&app, "Unknown", "1");
        }
        let result = automatic(
            env,
            who,
            AutomaticOptions {
                remove_leftovers: true,
                remove_data: false,
            },
        );
        if scenario != "valid" {
            assert!(key.exists(&app), "{scenario}");
            assert_eq!(
                result
                    .kept
                    .iter()
                    .find(|item| item.path.ends_with(&app))
                    .unwrap()
                    .reason,
                KeptReason::UncertainOwner,
                "{scenario}"
            );
            continue;
        }
        assert!(!key.exists(&app), "{:?}", result.kept);
        let sections = fs::read_dir(dir.join("Backup"))
            .unwrap()
            .map(|f| fs::read(f.unwrap().path()).unwrap())
            .map(|bytes| (crate::restore::parse_reg_backup(&bytes).unwrap(), bytes))
            .find(|(sections, _)| sections[0].key.ends_with(&app))
            .unwrap();
        let text = String::from_utf16(
            &sections
                .1
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let production = text.replace(
            &format!(r"HKEY_CURRENT_USER\{}\", key.0),
            r"HKEY_CURRENT_USER\Software\",
        );
        let bytes: Vec<u8> = production.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(crate::restore::checked_backup(&bytes).is_some());
        crate::restore::write_backup(&sections.0).unwrap();
        let restored = Hive::Hkcu.root().open_subkey(format!(r"{}\{app}", key.0)).unwrap();
        assert_eq!(restored.get_value::<String, _>("CustomActivator").unwrap(), TOAST_CLSID);
        assert_eq!(
            restored.get_value::<String, _>("IconUri").unwrap(),
            icon.display().to_string()
        );
    }
}

#[test]
fn removes_empty_clsid_after_local_server_and_accepts_an_already_removed_activator() {
    for remove_server_first in [false, true] {
        let (dir, key, env, who) = greenshot_pc(false);
        let clsid = CLSID_SERVER.rsplit_once('\\').unwrap().0;
        let parent = Hive::Hkcu
            .root()
            .open_subkey_with_flags(format!(r"{}\{clsid}", key.0), winreg::enums::KEY_ALL_ACCESS)
            .unwrap();
        parent.delete_subkey("InprocServer32").unwrap();
        if remove_server_first {
            drop(parent);
            Hive::Hkcu
                .root()
                .delete_subkey_all(format!(r"{}\{clsid}", key.0))
                .unwrap();
            fs::remove_dir_all(dir.join(TOAST)).unwrap();
        }
        let result = automatic(
            env,
            who,
            AutomaticOptions {
                remove_leftovers: true,
                remove_data: false,
            },
        );
        assert!(!key.exists(APP_ID), "{:?}", result.kept);
        assert!(!key.exists(clsid));
    }
}

fn install_folder_pc(files: &[&str]) -> (TempDir, PathBuf, Env, Identity) {
    let dir = TempDir::new("leftovers-install");
    let install = dir.join(r"Programs\Cool Tool");
    fs::create_dir_all(&install).unwrap();
    for file in files {
        dir.file(&format!(r"Programs\Cool Tool\{file}"), 5);
    }
    let roots = vec![CandidateRoot {
        root: RuleRoot::new(&dir.join("Programs"), Path::new("")),
        kind: RootKind::Install,
        needs_admin: false,
    }];
    let who = Identity::capture_with(ID, &facts(install.to_str(), None), &roots);
    assert_eq!(who.install_dir.as_deref(), Some(install.as_path()));
    let bin = dir.join("Recycled");
    let env = Env {
        roots,
        shortcuts: Vec::new(),
        software: Vec::new(),
        classes: format!(r"{}\absent", safety::TEST_REGISTRY_SANDBOX),
        documents: None,
        toast: None,
        groups: Vec::new(),
        elevated: false,
        backup_dir: dir.join("Backups"),
        index: Box::new(|_| InstalledIndex::default()),
        entry_gone: Box::new(|_| true),
        shortcut_target: Box::new(|_| None),
        recycle: Box::new(move |p| fs::rename(p, &bin)),
    };
    (dir, install, env, who)
}

#[test]
fn automatic_install_folder_cleanup_respects_the_data_checkbox() {
    for (files, has_data) in [
        (&[r"config\settings.ini"][..], true),
        (&["settings"][..], true),
        (&["settings.unknown"][..], true),
        (&["Cool Tool.EXE", r"lib\helper.dll"][..], false),
        (&[][..], false),
    ] {
        for remove_data in [false, true] {
            let (_dir, path, env, who) = install_folder_pc(files);
            let result = automatic(
                env,
                who,
                AutomaticOptions {
                    remove_leftovers: true,
                    remove_data,
                },
            );
            let kept = has_data && !remove_data;
            assert_eq!(path.exists(), kept, "{files:?}, remove_data={remove_data}");
            if kept {
                assert_eq!(result.kept.len(), 1);
                assert_eq!(result.kept[0].path, path.to_string_lossy());
                assert_eq!(result.kept[0].reason, KeptReason::SettingsAndData);
                assert!(result.removed.is_empty());
            } else {
                assert!(result.kept.is_empty(), "{:?}", result.kept);
                assert_eq!(result.removed, [path.to_string_lossy()]);
            }
        }
    }
}

#[test]
fn an_install_root_folder_can_contain_settings() {
    let (_dir, path, env, mut who) = install_folder_pc(&["settings.json"]);
    who.install_dir = None;
    let judge = Judge {
        env: &env,
        who: &who,
        indexes: Vec::new(),
        cancel: &AtomicBool::new(false),
    };
    assert!(judge.folder(&path).unwrap().data);
}

#[test]
fn automatic_removal_rechecks_install_folder_data() {
    let (_dir, path, env, who) = install_folder_pc(&["settings.ini"]);
    let cancel = AtomicBool::new(false);
    let review = Review {
        id: "1".into(),
        items: scan(&env, &who, &cancel, None, None).unwrap(),
        identity: who,
    };
    let result = remove_items(
        &env,
        &review,
        None,
        &cancel,
        Some(AutomaticOptions {
            remove_leftovers: true,
            remove_data: false,
        }),
    );
    assert!(path.join("settings.ini").exists());
    assert!(result.removed.is_empty());
    assert_eq!(result.kept.len(), 1);
    assert_eq!(result.kept[0].reason, KeptReason::SettingsAndData);
}

#[test]
fn automatic_cleanup_keeps_weak_admin_and_recycle_refusals() {
    let mut pc = Pc::with(|dir| {
        dir.file(r"programs\Acme Labs\Cool Tool\remnant.cfg", 5);
        dir.file(r"roaming\Cool Tool\profile.db", 10);
        dir.file(r"roaming\Cool Tool\cooltool.exe", 11);
    });
    pc.env.elevated = false;
    pc.recycle_fails.set(true);
    pc.link("cooltool.lnk", &pc.install_path("cooltool.exe"));
    let options = AutomaticOptions {
        remove_leftovers: true,
        remove_data: true,
    };
    let result = automatic(pc.env, pc.who, options);
    for (reason, path) in [
        (KeptReason::UncertainOwner, r"roaming\Cool Tool"),
        (KeptReason::NeedsAdmin, r"programs\Acme Labs\Cool Tool"),
        (KeptReason::RecycleFailed, r"desktop\cooltool.lnk"),
    ] {
        assert!(
            result
                .kept
                .iter()
                .any(|item| item.path.ends_with(path) && item.reason == reason),
            "{path}"
        );
        assert!(pc.dir.join(path).exists());
    }
    assert_eq!(result.recycled_bytes, 0);
}

#[test]
fn automatic_cleanup_leaves_registrations_that_point_outside_the_program() {
    let (dir, key, env, who) = greenshot_pc(false);
    let other_icon = dir.file(r"Other\icon.png", 10);
    key.set(EXT, "", "AnotherProgram");
    key.set(APP_ID, "IconUri", &other_icon.display().to_string());
    key.set(r"Classes\Greenshot\DefaultIcon", "", &other_icon.display().to_string());
    key.set(
        CLSID_SERVER,
        "",
        &format!("\"{}\" -ToastActivated", dir.join(r"Other\missing.exe").display()),
    );
    let result = automatic(
        env,
        who,
        AutomaticOptions {
            remove_leftovers: true,
            remove_data: false,
        },
    );
    for sub in [CLSID_SERVER, APP_ID, PROG_ID, EXT] {
        assert!(key.exists(sub), "{sub}");
    }
    assert!(!dir.join(INSTALL).exists());
    assert!(other_icon.exists());
    assert!(result.recycled_bytes > 0);
}

#[test]
fn automatic_cleanup_preserves_another_installed_version_and_its_references() {
    let (dir, key, mut env, who) = greenshot_pc(false);
    env.index = Box::new(|_| {
        let mut index = InstalledIndex::default();
        index.add_name("Greenshot 2.0");
        index
    });
    let result = automatic(
        env,
        who,
        AutomaticOptions {
            remove_leftovers: true,
            remove_data: true,
        },
    );
    assert!(result.removed.is_empty());
    assert!(dir.join(INSTALL).exists() && dir.join(TOAST).exists() && dir.join(r"Desktop\Greenshot.lnk").exists());
    assert!(
        [CLSID_SERVER, APP_ID, PROG_ID, EXT]
            .into_iter()
            .all(|sub| key.exists(sub))
    );
}

#[test]
fn classes_restore_allowlist_rejects_neighbors_other_hives_and_unknown_children() {
    let base = r"Software\";
    for sub in [CLSID_SERVER, APP_ID, PROG_ID, EXT] {
        let key = format!("{base}{sub}");
        assert!(is_restorable_key(Hive::Hkcu, &key));
        assert!(!is_restorable_key(Hive::Hklm, &key));
        assert!(!is_restorable_key(Hive::Hkcu, &format!(r"{key}\Neighbor")));
    }
    for sub in [
        r"Classes\CLSID",
        r"Classes\CLSID\{47726565-6e73-686f-7400-000000000000}",
        r"Classes\CLSID\{47726565-6e73-686f-7400-000000000000}\InprocServer32",
        r"Classes\CLSID\{broken}\LocalServer32",
        r"Classes\AppUserModelId",
        r"Classes\.png",
        r"Classes\.txt",
        r"Classes\Folder",
        r"Classes\http",
    ] {
        assert!(!is_restorable_key(Hive::Hkcu, &format!("{base}{sub}")), "{sub}");
    }
    let backup = format!(
        "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\{base}{PROG_ID}]\r\n\r\n[HKEY_CURRENT_USER\\{base}{PROG_ID}\\shell\\runas]\r\n"
    );
    assert!(crate::restore::checked_backup(backup.as_bytes()).is_none());
}

#[test]
fn uninstall_and_leftover_review_cannot_overlap() {
    let who = Identity::capture_with(ID, &facts(None, None), &[]);
    let state = LeftoverState::default();
    let turn = state.begin_uninstall(ID, true).unwrap();
    assert!(state.begin_uninstall("hkcu|Other", false).is_err());
    state.set_ready(who);
    assert!(
        state
            .run_scan(|| panic!("review ran before uninstall closed"), ID)
            .is_err()
    );
    drop(turn);
    let normal = state.begin_uninstall("hkcu|Other", false).unwrap();
    assert!(state.begin_uninstall(ID, true).is_err());
    drop(normal);
    assert!(state.begin_uninstall(ID, true).is_ok());
}

#[test]
fn late_completion_cannot_prepare_a_review_for_a_new_uninstall() {
    let state = LeftoverState::default();
    let first = state.begin_uninstall(ID, false).unwrap();
    let old = first.attempt;
    drop(first);
    let second = state.begin_uninstall(ID, false).unwrap();
    let who = Identity::capture_with(ID, &facts(None, None), &[]);
    assert!(!state.finish_uninstall(ID, old, Some(who.clone())));
    assert!(!state.lock().ready.contains_key(ID));
    assert!(state.finish_uninstall(ID, second.attempt, Some(who)));
    assert!(state.lock().ready.contains_key(ID));
}

#[test]
fn automatic_policy_protects_data_weak_admin_and_shared_items_in_every_checkbox_combination() {
    for (remove_leftovers, remove_data) in [(false, false), (false, true), (true, false), (true, true)] {
        let options = AutomaticOptions {
            remove_leftovers,
            remove_data,
        };
        for (strong, personal, needs_admin, another_copy) in [
            (true, false, false, false),
            (true, true, false, false),
            (false, true, false, false),
            (true, false, true, false),
            (true, false, false, true),
        ] {
            let item = Judged {
                strong,
                personal,
                needs_admin,
                data: personal,
                print: Fingerprint::default(),
            };
            let expected = if !remove_leftovers {
                Some(KeptReason::CleanupDisabled)
            } else {
                match (strong, personal && !remove_data, needs_admin, another_copy) {
                    (false, _, _, _) => Some(KeptReason::UncertainOwner),
                    (_, _, true, _) => Some(KeptReason::NeedsAdmin),
                    (_, _, _, true) => Some(KeptReason::InUse),
                    (_, true, _, _) => Some(KeptReason::SettingsAndData),
                    _ => None,
                }
            };
            assert_eq!(options.keep_reason(&item, another_copy), expected);
        }
    }
}
