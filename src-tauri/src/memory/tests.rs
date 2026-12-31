//! Motor sobre um Windows de mentira: nenhum processo real é listado, avisado ou encerrado.

use std::cell::RefCell;

use super::*;

const MIB: u64 = 1024 * 1024;
const OWN: u32 = 500;

#[derive(Clone)]
struct Fake {
    proc: Proc,
    path: String,
    company: &'static str,
    windowed: bool,
    /// Sai quando recebe o `WM_CLOSE`.
    closes: bool,
    /// Ao receber o WM_CLOSE, só esconde a janela (vai para a bandeja).
    hides: bool,
}

#[derive(Default)]
struct FakeOs {
    procs: RefCell<Vec<Fake>>,
    closed_pids: RefCell<Vec<u32>>,
    terminated: RefCell<Vec<u32>>,
    queried_paths: RefCell<Vec<u32>>,
    broken: std::cell::Cell<bool>,
    free: std::cell::Cell<u64>,
}

fn fake(pid: u32, parent: u32, name: &str, path: &str, mib: u64) -> Fake {
    Fake {
        proc: Proc {
            pid,
            parent_pid: parent,
            session_id: 1,
            created: i64::from(pid),
            name: name.into(),
            private_bytes: mib * MIB,
        },
        path: path.into(),
        company: "",
        windowed: true,
        closes: true,
        hides: false,
    }
}

fn app(pid: u32, name: &str, mib: u64) -> Fake {
    fake(pid, 40, name, &format!(r"C:\Program Files\{name}\{name}"), mib)
}

impl FakeOs {
    fn new(mut procs: Vec<Fake>) -> Self {
        // O FreeBoost e o Explorer que o abriu, sempre presentes.
        procs.push(fake(40, 4, "explorer.exe", r"C:\Windows\explorer.exe", 90));
        procs.push(fake(
            OWN,
            40,
            "freeboost.exe",
            r"C:\Program Files\FreeBoost\freeboost.exe",
            80,
        ));
        let os = Self {
            procs: RefCell::new(procs),
            ..Default::default()
        };
        os.free.set(1000 * MIB);
        os
    }

    fn remove(&self, pid: u32) {
        let mut procs = self.procs.borrow_mut();
        if let Some(i) = procs.iter().position(|f| f.proc.pid == pid) {
            let gone = procs.remove(i);
            self.free.set(self.free.get() + gone.proc.private_bytes);
        }
    }

    fn find(&self, pid: u32) -> Option<Fake> {
        self.procs.borrow().iter().find(|f| f.proc.pid == pid).cloned()
    }
}

impl Os for FakeOs {
    fn snapshot(&self) -> AppResult<Vec<Proc>> {
        if self.broken.get() {
            return Err(AppError::Msg("broken".into()));
        }
        Ok(self.procs.borrow().iter().map(|f| f.proc.clone()).collect())
    }

    fn image_path(&self, pid: u32) -> Option<String> {
        self.queried_paths.borrow_mut().push(pid);
        self.find(pid).map(|f| f.path).filter(|p| !p.is_empty())
    }

    fn version(&self, path: &str) -> VersionInfo {
        let procs = self.procs.borrow();
        let company = procs.iter().find(|f| f.path == path).map_or("", |f| f.company);
        VersionInfo {
            company: (!company.is_empty()).then(|| company.to_string()),
            ..Default::default()
        }
    }

    fn windows(&self) -> Vec<(isize, u32)> {
        self.procs
            .borrow()
            .iter()
            .filter(|f| f.windowed)
            .map(|f| (f.proc.pid as isize, f.proc.pid))
            .collect()
    }

    fn post_close(&self, windows: &[(isize, u32)]) {
        for &(_, pid) in windows {
            self.closed_pids.borrow_mut().push(pid);
            let Some(f) = self.find(pid) else { continue };
            if f.hides {
                self.procs
                    .borrow_mut()
                    .iter_mut()
                    .filter(|p| p.proc.pid == pid)
                    .for_each(|p| p.windowed = false);
            } else if f.closes {
                self.remove(pid);
            }
        }
    }
    fn terminate(&self, target: &Proc) -> bool {
        self.terminated.borrow_mut().push(target.pid);
        self.remove(target.pid);
        true
    }

    fn memory(&self) -> AppResult<(u64, u64)> {
        Ok((16_000 * MIB, self.free.get()))
    }

    fn own_pid(&self) -> u32 {
        OWN
    }

    fn pause(&self) {}
}

fn names(report: &MemoryReport) -> Vec<&str> {
    report.apps.iter().map(|a| a.name.as_str()).collect()
}

fn id_of(report: &MemoryReport, name: &str) -> String {
    report.apps.iter().find(|a| a.name == name).expect(name).id.clone()
}

#[test]
fn groups_the_processes_of_an_app_and_orders_by_memory() {
    let mut procs = vec![app(101, "spotify.exe", 300), app(102, "discord.exe", 700)];
    procs.extend((0..20).map(|i| app(200 + i, "chrome.exe", 50)));
    let os = FakeOs::new(procs);
    let report = scan(&os, &mut Session::default()).unwrap();

    assert_eq!(names(&report), ["Chrome", "Discord", "Spotify"]);
    assert_eq!(report.apps[0].process_count, 20);
    assert_eq!(report.apps[0].size_bytes, 1000 * MIB);
    assert!(report.apps.iter().all(|a| !a.still_open));
    assert_eq!((report.total_bytes, report.free_bytes), (16_000 * MIB, 1000 * MIB));
    assert_eq!(report.used_bytes, 15_000 * MIB);
}

#[test]
fn hides_protected_processes_and_never_asks_the_path_of_games_or_anticheats() {
    let mut gpu = app(105, "panel.exe", 400);
    gpu.company = "NVIDIA Corporation";
    let mut other_session = app(106, "other.exe", 400);
    other_session.proc.session_id = 2;
    // Filho do FreeBoost (criado depois dele).
    let mut helper = fake(109, OWN, "helper.exe", r"C:\Program Files\Helper\helper.exe", 200);
    helper.proc.created = i64::from(OWN) + 1;
    let os = FakeOs::new(vec![
        app(101, "cs2.exe", 4000),
        app(102, "faceit.exe", 400),
        app(103, "vgtray.exe", 40),
        fake(
            104,
            40,
            "mygame.exe",
            r"D:\SteamLibrary\steamapps\common\My Game\mygame.exe",
            900,
        ),
        gpu,
        other_session,
        fake(107, 40, "nopath.exe", "", 400),
        fake(
            108,
            OWN,
            "msedgewebview2.exe",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe",
            200,
        ),
        helper,
        app(110, "notepad.exe", 30),
    ]);
    let report = scan(&os, &mut Session::default()).unwrap();

    assert_eq!(names(&report), ["Notepad"]);
    let queried = os.queried_paths.borrow();
    for pid in [101, 102, 103, 106, 108, 109, OWN] {
        assert!(!queried.contains(&pid), "caminho perguntado para {pid}");
    }
}

#[test]
fn one_protected_process_hides_the_whole_app() {
    // Um dos processos do app foi aberto por um launcher de jogo: some o app inteiro.
    let steam = fake(60, 40, "steam.exe", r"C:\Program Files (x86)\Steam\steam.exe", 100);
    let mut from_steam = app(102, "tool.exe", 100);
    from_steam.proc.parent_pid = 60;
    from_steam.proc.created = 102;
    let os = FakeOs::new(vec![steam.clone(), app(101, "tool.exe", 100), from_steam.clone()]);
    // O processo filho do Steam é recusado antes do caminho; o outro, igual, continua listado.
    assert_eq!(names(&scan(&os, &mut Session::default()).unwrap()), ["Tool"]);

    // Já uma recusa pelo caminho/empresa vale para o app todo.
    let mut a = app(201, "panel.exe", 100);
    a.company = "Realtek Semiconductor";
    let os = FakeOs::new(vec![a, app(202, "panel.exe", 100)]);
    assert!(scan(&os, &mut Session::default()).unwrap().apps.is_empty());
}

#[test]
fn small_background_processes_are_left_out() {
    let mut tiny = app(101, "tiny.exe", 3);
    tiny.windowed = false;
    let mut tray = app(102, "tray.exe", 40);
    tray.windowed = false;
    let os = FakeOs::new(vec![tiny, tray, app(103, "window.exe", 3)]);
    let report = scan(&os, &mut Session::default()).unwrap();
    assert_eq!(names(&report), ["Tray", "Window"]);
    assert!(!report.apps[0].has_window && report.apps[1].has_window);
}

#[test]
fn a_broken_snapshot_is_an_error_not_a_partial_list() {
    let os = FakeOs::new(vec![app(101, "a.exe", 100)]);
    os.broken.set(true);
    assert!(scan(&os, &mut Session::default()).is_err());
    // Snapshot sem o próprio processo também não vale.
    os.broken.set(false);
    os.remove(OWN);
    assert!(scan(&os, &mut Session::default()).is_err());
}

#[test]
fn closing_asks_the_windows_and_measures_free_memory() {
    let os = FakeOs::new(vec![
        app(101, "a.exe", 300),
        app(102, "a.exe", 100),
        app(103, "b.exe", 200),
    ]);
    let mut session = Session::default();
    let report = scan(&os, &mut session).unwrap();
    let result = close(&os, &mut session, &[id_of(&report, "A")]).unwrap();

    assert_eq!(*os.closed_pids.borrow(), [101, 102]);
    assert!(os.terminated.borrow().is_empty());
    assert_eq!((result.closed, result.still_open), (1, 0));
    assert_eq!(result.free_before_bytes, 1000 * MIB);
    assert_eq!(result.free_after_bytes, 1400 * MIB);
    assert_eq!(names(&result.report), ["B"]);
}

#[test]
fn an_app_that_does_not_close_stays_and_can_then_be_forced() {
    let mut stubborn = app(101, "stubborn.exe", 300);
    stubborn.closes = false;
    let os = FakeOs::new(vec![stubborn]);
    let mut session = Session::default();
    let ids = [id_of(&scan(&os, &mut session).unwrap(), "Stubborn")];

    // Com janela, forçar sem pedir antes é recusado.
    assert!(force_close(&os, &mut session, &ids, true).is_err());
    let result = close(&os, &mut session, &ids).unwrap();
    assert_eq!((result.closed, result.still_open), (0, 1));
    assert!(result.report.apps[0].still_open);
    // O estado continua numa nova verificação.
    assert!(scan(&os, &mut session).unwrap().apps[0].still_open);

    // Sem confirmação, nada é encerrado.
    assert!(force_close(&os, &mut session, &ids, false).is_err());
    assert!(os.terminated.borrow().is_empty());

    let result = force_close(&os, &mut session, &ids, true).unwrap();
    assert_eq!(*os.terminated.borrow(), [101]);
    assert_eq!((result.closed, result.still_open), (1, 0));
}

#[test]
fn an_app_without_a_window_is_never_asked_and_can_only_be_forced() {
    let mut tray = app(101, "tray.exe", 300);
    tray.windowed = false;
    let os = FakeOs::new(vec![tray]);
    let mut session = Session::default();
    let ids = [id_of(&scan(&os, &mut session).unwrap(), "Tray")];

    assert!(close(&os, &mut session, &ids).is_err());
    assert!(os.closed_pids.borrow().is_empty() && session.asked.is_empty());
    assert!(!scan(&os, &mut session).unwrap().apps[0].still_open);

    assert!(force_close(&os, &mut session, &ids, false).is_err());
    assert_eq!(force_close(&os, &mut session, &ids, true).unwrap().closed, 1);
}

#[test]
fn an_app_without_a_window_is_ignored_next_to_one_that_has_it() {
    let mut tray = app(101, "tray.exe", 300);
    tray.windowed = false;
    let os = FakeOs::new(vec![tray, app(102, "b.exe", 100)]);
    let mut session = Session::default();
    let report = scan(&os, &mut session).unwrap();
    let result = close(&os, &mut session, &[id_of(&report, "Tray"), id_of(&report, "B")]).unwrap();

    assert_eq!(*os.closed_pids.borrow(), [102]);
    assert_eq!((result.closed, result.still_open), (1, 0));
    assert!(!result.report.apps[0].still_open);
}

#[test]
fn an_app_that_hides_to_the_tray_can_be_asked_again_and_then_forced() {
    let mut discord = app(101, "discord.exe", 300);
    discord.hides = true;
    let os = FakeOs::new(vec![discord]);
    let mut session = Session::default();
    let ids = [id_of(&scan(&os, &mut session).unwrap(), "Discord")];

    let result = close(&os, &mut session, &ids).unwrap();
    let row = &result.report.apps[0];
    assert!(row.still_open && !row.has_window);

    // O mesmo pedido vai de novo para a janela escondida.
    let result = close(&os, &mut session, &ids).unwrap();
    assert_eq!(*os.closed_pids.borrow(), [101, 101]);
    assert_eq!((result.closed, result.still_open), (0, 1));
    assert!(os.terminated.borrow().is_empty());

    assert_eq!(force_close(&os, &mut session, &ids, true).unwrap().closed, 1);
}
#[test]
fn unknown_ids_are_refused_and_nothing_is_touched() {
    let os = FakeOs::new(vec![app(101, "a.exe", 300)]);
    let mut session = Session::default();
    let report = scan(&os, &mut session).unwrap();
    let ids = [id_of(&report, "A"), "app-999".to_string()];
    assert!(close(&os, &mut session, &ids).is_err());
    assert!(force_close(&os, &mut session, &["101".to_string()], true).is_err());
    assert!(os.closed_pids.borrow().is_empty() && os.terminated.borrow().is_empty());
}

#[test]
fn a_reused_pid_is_not_closed() {
    let mut a = app(101, "a.exe", 300);
    a.windowed = false;
    let os = FakeOs::new(vec![a]);
    let mut session = Session::default();
    let ids = [id_of(&scan(&os, &mut session).unwrap(), "A")];

    for (created, name) in [(999, "a.exe"), (101, "b.exe")] {
        let mut procs = os.procs.borrow_mut();
        let p = &mut procs.iter_mut().find(|f| f.proc.pid == 101).unwrap().proc;
        p.created = created;
        p.name = name.into();
        drop(procs);
        session.targets.insert(
            ids[0].clone(),
            vec![Proc {
                pid: 101,
                parent_pid: 40,
                session_id: 1,
                created: 101,
                name: "a.exe".into(),
                private_bytes: MIB,
            }],
        );
        session.windowed.clear();
        force_close(&os, &mut session, &ids, true).unwrap();
        assert!(os.terminated.borrow().is_empty(), "{created} {name}");
    }
}

#[test]
fn a_process_that_became_protected_is_not_closed() {
    let os = FakeOs::new(vec![app(101, "a.exe", 300)]);
    let mut session = Session::default();
    let ids = [id_of(&scan(&os, &mut session).unwrap(), "A")];
    // Entre a verificação e o clique, o processo passa a ser filho de um jogo.
    os.procs.borrow_mut().push(fake(60, 4, "cs2.exe", "", 100));
    os.procs
        .borrow_mut()
        .iter_mut()
        .find(|f| f.proc.pid == 101)
        .unwrap()
        .proc
        .parent_pid = 60;
    close(&os, &mut session, &ids).unwrap();
    assert!(os.closed_pids.borrow().is_empty());
}

#[test]
fn readable_names() {
    let info = |d: &str| VersionInfo {
        description: Some(d.into()),
        ..Default::default()
    };
    assert_eq!(display_name(&info("Google Chrome"), "chrome.exe"), "Google Chrome");
    assert_eq!(display_name(&info("  "), "spotify.exe"), "Spotify");
    assert_eq!(display_name(&VersionInfo::default(), "obs64.exe"), "Obs64");
}

#[test]
fn serializes_camel_case() {
    let os = FakeOs::new(vec![app(101, "a.exe", 300)]);
    let report = scan(&os, &mut Session::default()).unwrap();
    let json = serde_json::to_string(&report.apps[0]).unwrap();
    for key in ["sizeBytes", "processCount", "hasWindow", "stillOpen"] {
        assert!(json.contains(key), "{json}");
    }
}
