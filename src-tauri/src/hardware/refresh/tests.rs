use std::cell::{Cell, RefCell};

use super::*;
use crate::cleanup::fsutil::tests::TempFile;

fn temp_file(tag: &str) -> TempFile {
    TempFile::new(tag, "refresh.json")
}

fn monitor(id: &str, x: i32) -> Monitor {
    Monitor {
        id: id.into(),
        source: format!("display-at-{x}"),
        mode: Mode {
            shape: Shape {
                width: 1920,
                height: 1080,
                bits: 32,
                orientation: 0,
                fixed_output: 1,
                flags: 0,
            },
            position: (x, 0),
            scaling: 2,
            rotation: 1,
            color: (3, 0, 10),
            nominal: 60,
            signal: (60, 1),
            signal_size: (1920, 1080),
        },
        cloned: false,
        dynamic: false,
        progressive: true,
        saved: None,
    }
}

struct Fake {
    monitors: RefCell<Vec<Monitor>>,
    modes: RefCell<Vec<(Shape, u32)>>,
    calls: RefCell<Vec<(String, u32, Operation)>>,
    reject: Cell<Option<(u32, Operation)>>,
    running: Cell<Option<bool>>,
    resets: RefCell<Vec<String>>,
    /// Number of `Restore` changes that fail before one works.
    failing_restores: Cell<u32>,
    /// What Windows does right after the preview is applied.
    after_apply: Cell<Option<fn(&mut Monitor)>>,
    /// Queries that fail after the preview is applied.
    failing_queries: Cell<u32>,
    missing_queries: Cell<u32>,
    detached: RefCell<Option<Monitor>>,
    restore_to: Cell<Option<u32>>,
    broken_reset: Cell<bool>,
}

impl Fake {
    fn new(monitors: Vec<Monitor>) -> Self {
        let shape = monitors[0].mode.shape.clone();
        Self {
            monitors: RefCell::new(monitors),
            modes: RefCell::new(vec![(shape.clone(), 60), (shape, 144)]),
            calls: RefCell::new(Vec::new()),
            reject: Cell::new(None),
            running: Cell::new(Some(false)),
            resets: RefCell::new(Vec::new()),
            failing_restores: Cell::new(0),
            after_apply: Cell::new(None),
            failing_queries: Cell::new(0),
            missing_queries: Cell::new(0),
            detached: RefCell::new(None),
            restore_to: Cell::new(None),
            broken_reset: Cell::new(false),
        }
    }

    fn first(&self) -> Monitor {
        self.monitors.borrow()[0].clone()
    }
}

impl DisplayApi for Fake {
    fn active(&self) -> Result<Vec<Monitor>> {
        let applied = self.calls.borrow().iter().any(|call| call.2 == Operation::Temporary);
        if applied && self.failing_queries.get() > 0 {
            self.failing_queries.set(self.failing_queries.get() - 1);
            return Err(Failure::Changed);
        }
        if self.missing_queries.get() > 0 {
            self.missing_queries.set(self.missing_queries.get() - 1);
            return Ok(Vec::new());
        }
        Ok(self.monitors.borrow().clone())
    }

    fn modes(&self, _: &Monitor) -> Vec<(Shape, u32)> {
        self.modes.borrow().clone()
    }

    fn change(&self, monitor: &Monitor, to: u32, operation: Operation) -> Result<()> {
        self.calls.borrow_mut().push((monitor.id.clone(), to, operation));
        if self.reject.get() == Some((to, operation)) {
            return Err(Failure::Rejected);
        }
        let mut live = self.monitors.borrow_mut();
        let current = live.iter_mut().find(|m| m.id == monitor.id).unwrap();
        assert_eq!(current.mode, monitor.mode);
        match operation {
            Operation::Test => (),
            Operation::Temporary => {
                current.mode.nominal = to;
                current.mode.signal = (to, 1);
                if let Some(adjust) = self.after_apply.get() {
                    adjust(current);
                }
            }
            Operation::Restore => {
                if self.failing_restores.get() > 0 {
                    self.failing_restores.set(self.failing_restores.get() - 1);
                    return Err(Failure::Rejected);
                }
                let to = self.restore_to.get().unwrap_or(to);
                current.mode.nominal = to;
                current.mode.signal = (to, 1);
            }
            Operation::Save => {
                assert_eq!(current.mode.nominal, to);
                current.saved = Some((current.mode.shape.clone(), to, current.mode.position));
            }
        }
        Ok(())
    }

    fn reset(&self, monitor: &Monitor, allow_vacant: bool) -> Result<()> {
        let mut live = self.monitors.borrow_mut();
        let mut owners = live.iter_mut().filter(|current| current.source == monitor.source);
        let mut detached = self.detached.borrow_mut();
        let current = match owners.next() {
            Some(owner) => owner,
            None if allow_vacant => detached.as_mut().ok_or(Failure::Changed)?,
            None => return Err(Failure::Changed),
        };
        if current.id != monitor.id || current.cloned || owners.next().is_some() {
            return Err(Failure::Changed);
        }
        self.resets.borrow_mut().push(monitor.source.clone());
        if self.broken_reset.get() {
            return Err(Failure::Rejected);
        }
        let rate = current.saved.as_ref().map_or(60, |(_, rate, _)| *rate);
        current.mode.nominal = rate;
        current.mode.signal = (rate, 1);
        Ok(())
    }

    fn game_running(&self) -> bool {
        self.running
            .get()
            .unwrap_or_else(|| win32::WindowsDisplay.game_running())
    }
}

fn request(monitor: &Monitor, rate: u32) -> Request {
    Request {
        id: monitor.id.clone(),
        before: monitor.mode.clone(),
        rate,
        restore: false,
    }
}

fn start(api: &Fake) -> Result<Preview> {
    Preview::start(api, request(&api.first(), 144), &Backups::default())
}

#[test]
fn selects_the_highest_progressive_rate_at_the_current_resolution_and_depth() {
    let mon = monitor("one", 0);
    let api = Fake::new(vec![mon.clone()]);
    let shape = mon.mode.shape.clone();
    api.modes.borrow_mut().extend([
        (
            Shape {
                width: 1280,
                ..shape.clone()
            },
            360,
        ),
        (
            Shape {
                bits: 16,
                ..shape.clone()
            },
            300,
        ),
        (
            Shape {
                flags: 2,
                ..shape.clone()
            },
            240,
        ),
        (
            Shape {
                orientation: 1,
                ..shape.clone()
            },
            200,
        ),
        (
            Shape {
                fixed_output: 2,
                ..shape.clone()
            },
            185,
        ),
        (shape, 165),
    ]);
    assert_eq!(highest(&api, &mon), Some(165));
}

#[test]
fn equivalent_fractional_rate_is_not_an_upgrade() {
    let mut mon = monitor("one", 0);
    mon.mode.nominal = 143;
    mon.mode.signal = (7199, 50);
    let api = Fake::new(vec![mon.clone()]);
    api.modes.borrow_mut().push((mon.mode.shape.clone(), 143));
    assert_eq!(highest(&api, &mon), None);
    assert!(matches!(start(&api), Err(Failure::Changed)));
    assert!(api.calls.borrow().is_empty());
}

#[test]
fn clone_groups_dynamic_refresh_and_interlaced_desktops_stay_untouched() {
    for excluded in [
        Monitor {
            cloned: true,
            ..monitor("clone", 0)
        },
        Monitor {
            dynamic: true,
            ..monitor("laptop", 0)
        },
        Monitor {
            progressive: false,
            ..monitor("interlaced", 0)
        },
    ] {
        let api = Fake::new(vec![excluded.clone()]);
        assert_eq!(highest(&api, &excluded), None);
        assert!(matches!(start(&api), Err(Failure::Changed)));
        assert!(api.calls.borrow().is_empty());
    }
}

#[test]
fn uses_monitor_identity_and_only_changes_its_rate_then_undoes_temporarily() {
    // Friendly names aren't part of identity. These can be two units of the same model.
    let first = monitor("device-path-one", 0);
    let second = monitor("device-path-two", 1920);
    let api = Fake::new(vec![first.clone(), second.clone()]);
    let preview = Preview::start(&api, request(&second, 144), &Backups::default()).unwrap();
    let mut expected = second.mode.clone();
    expected.nominal = 144;
    expected.signal = (144, 1);
    assert_eq!(api.monitors.borrow()[1].mode, expected);
    assert_eq!(api.first().mode, first.mode);
    assert_eq!(
        *api.calls.borrow(),
        [
            (second.id.clone(), 60, Operation::Test),
            (second.id.clone(), 144, Operation::Test),
            (second.id.clone(), 144, Operation::Temporary),
        ]
    );
    let path = temp_file("refresh-undo");
    preview.finish(&api, Decision::Undo, &path).unwrap();
    assert!(!path.exists());
    assert_eq!(api.monitors.borrow()[1].mode, second.mode);
    assert_eq!(api.calls.borrow().last(), Some(&(second.id, 60, Operation::Restore)));
    assert!(api.resets.borrow().is_empty());
}

#[test]
fn leaves_external_mode_changes_in_place_before_any_restore_attempt() {
    for change in [
        |monitors: &mut Vec<Monitor>| {
            monitors[0].mode.nominal = 120;
            monitors[0].mode.signal = (120, 1);
        },
        |monitors: &mut Vec<Monitor>| monitors[0].mode.position = (20, 0),
        |monitors: &mut Vec<Monitor>| {
            let m = &mut monitors[0];
            m.saved = Some((m.mode.shape.clone(), 144, m.mode.position));
        },
    ] {
        let api = Fake::new(vec![monitor("one", 0)]);
        let preview = start(&api).unwrap();
        change(&mut api.monitors.borrow_mut());
        let path = temp_file("refresh-changed");
        assert_eq!(preview.finish(&api, Decision::Undo, &path), Ok(()));
        assert_eq!(preview.finish(&api, Decision::Keep, &path), Err(Failure::Changed));
        assert_eq!(api.calls.borrow().len(), 3);
        assert!(api.resets.borrow().is_empty());
        assert!(!path.exists());
    }
}

#[test]
fn rejects_a_stale_offer_and_refuses_changes_while_cs2_runs() {
    let original = monitor("one", 0);
    let api = Fake::new(vec![original.clone()]);
    api.monitors.borrow_mut()[0].mode.shape.width = 1280;
    assert!(matches!(
        Preview::start(&api, request(&original, 144), &Backups::default()),
        Err(Failure::Changed)
    ));
    api.running.set(Some(true));
    assert!(matches!(start(&api), Err(Failure::Game)));
    assert!(api.calls.borrow().is_empty());

    api.running.set(Some(false));
    api.monitors.borrow_mut()[0] = original.clone();
    let preview = start(&api).unwrap();
    api.running.set(Some(true));
    let path = temp_file("refresh-game");
    assert_eq!(preview.finish(&api, Decision::Keep, &path), Err(Failure::Game));
    assert_eq!(api.first().mode, original.mode);
    assert!(!path.exists());
}

#[test]
fn snapshot_failure_blocks_preview_and_keep_but_never_undo() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let path = temp_file("refresh-process-snapshot");
    crate::util::processes::UNREADABLE_SNAPSHOT.set(true);
    api.running.set(None);
    assert!(matches!(start(&api), Err(Failure::Game)));
    assert!(api.calls.borrow().is_empty());

    for decision in [Decision::Keep, Decision::Undo] {
        api.running.set(Some(false));
        let preview = start(&api).unwrap();
        api.running.set(None);
        let expected = if decision == Decision::Keep {
            Err(Failure::Game)
        } else {
            Ok(())
        };
        assert_eq!(preview.finish(&api, decision, &path), expected);
        assert_eq!(api.first().mode, preview.before.mode);
        assert!(!path.exists());
    }
}

#[test]
fn rejected_test_or_apply_does_not_persist() {
    for operation in [Operation::Test, Operation::Temporary] {
        let api = Fake::new(vec![monitor("one", 0)]);
        api.reject.set(Some((144, operation)));
        assert!(matches!(start(&api), Err(Failure::Rejected)));
        assert_eq!(api.first().mode.nominal, 60);
        assert_eq!(api.calls.borrow().last().unwrap().2, operation);
    }
}

#[test]
fn confirmation_backs_up_the_original_and_a_later_preview_can_restore_it() {
    let original = monitor("one", 0);
    let api = Fake::new(vec![original.clone()]);
    let path = temp_file("refresh-keep");
    let preview = start(&api).unwrap();
    assert!(!path.exists());
    preview.finish(&api, Decision::Keep, &path).unwrap();
    let current = api.first();
    let backup = Backups::load(&path).unwrap();
    assert_eq!(backup.restorable(&current).unwrap().original, original.mode);
    assert_eq!(api.calls.borrow().last().unwrap().2, Operation::Save);

    let restore = Request {
        restore: true,
        ..request(&current, 60)
    };
    Preview::start(&api, restore, &backup)
        .unwrap()
        .finish(&api, Decision::Keep, &path)
        .unwrap();
    assert_eq!(api.first().mode, original.mode);
    assert!(Backups::load(&path).unwrap().restorable(&api.first()).is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn rejected_persistence_rolls_back_the_preview_and_the_backup() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let path = temp_file("refresh-save-failed");
    let preview = start(&api).unwrap();
    api.reject.set(Some((144, Operation::Save)));
    assert_eq!(preview.finish(&api, Decision::Keep, &path), Err(Failure::Rejected));
    assert_eq!(api.first().mode.nominal, 60);
    assert!(Backups::load(&path).unwrap().monitors.is_empty());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_fractional_timing_of_the_same_rate_is_not_offered() {
    for (nominal, signal, top) in [(119, (120_000, 1001), 120), (143, (144_000, 1001), 144)] {
        let mut mon = monitor("one", 0);
        mon.mode.nominal = nominal;
        mon.mode.signal = signal;
        let api = Fake::new(vec![mon.clone()]);
        api.modes
            .borrow_mut()
            .extend([(mon.mode.shape.clone(), nominal), (mon.mode.shape.clone(), top)]);
        api.modes.borrow_mut().retain(|(_, rate)| *rate <= top);
        assert_eq!(highest(&api, &mon), None);
    }
}

#[test]
fn a_failed_undo_is_retried() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let preview = start(&api).unwrap();
    api.failing_restores.set(2);
    assert_eq!(preview.undo(&api), Ok(()));
    assert_eq!(api.first().mode.nominal, 60);
    assert!(api.resets.borrow().is_empty());
}

#[test]
fn an_undo_that_keeps_failing_falls_back_to_the_saved_mode_and_reports_it_if_that_fails_too() {
    for broken in [false, true] {
        let api = Fake::new(vec![monitor("one", 0)]);
        let preview = start(&api).unwrap();
        api.failing_restores.set(u32::MAX);
        api.broken_reset.set(broken);
        let result = preview.undo(&api);
        assert_eq!(*api.resets.borrow(), ["display-at-0"]);
        if broken {
            assert_eq!(result, Err(Failure::Restore));
        } else {
            assert_eq!(result, Ok(()));
            assert_eq!(api.first().mode.nominal, 60);
        }
    }
}

#[test]
fn undo_never_resets_a_replacement_using_the_same_source() {
    for (failures, missing) in [(0, 0), (u32::MAX, 0), (0, u32::MAX)] {
        let api = Fake::new(vec![monitor("one", 0)]);
        let preview = start(&api).unwrap();
        let mut replacement = monitor("replacement", 0);
        replacement.mode.nominal = 120;
        replacement.mode.signal = (120, 1);
        replacement.saved = Some((replacement.mode.shape.clone(), 60, replacement.mode.position));
        api.monitors.replace(vec![replacement.clone()]);
        api.failing_queries.set(failures);
        api.missing_queries.set(missing);

        assert_eq!(preview.undo(&api), Err(Failure::Restore));
        assert!(api.resets.borrow().is_empty());
        assert_eq!(api.calls.borrow().len(), 3);
        assert_eq!(api.first().mode, replacement.mode);
    }
}

#[test]
fn undo_reports_when_only_the_windows_saved_rate_was_restored() {
    let mut original = monitor("one", 0);
    original.mode.nominal = 120;
    original.mode.signal = (120, 1);
    original.saved = Some((original.mode.shape.clone(), 60, original.mode.position));
    let api = Fake::new(vec![original.clone()]);
    api.modes.borrow_mut().push((original.mode.shape, 120));
    let preview = start(&api).unwrap();
    api.failing_restores.set(u32::MAX);

    let result = preview.finish(&api, Decision::Undo, &temp_file("refresh-wrong-rate"));
    assert_eq!(api.first().mode.nominal, 60);
    let err = result.unwrap_err();
    assert_eq!(err, Failure::Restore);
    assert_eq!(
        crate::error::AppError::from(err).to_string(),
        t!("hardware.refresh.restoreFailed")
    );
}

#[test]
fn a_colour_or_timing_adjustment_does_not_block_the_undo() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let preview = start(&api).unwrap();
    api.monitors.borrow_mut()[0].mode.color = (1, 2, 8);
    api.monitors.borrow_mut()[0].mode.signal = (14_399, 100);
    assert_eq!(preview.undo(&api), Ok(()));
    assert_eq!(api.first().mode.nominal, 60);
}

#[test]
fn undo_retries_until_the_monitor_returns() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let preview = start(&api).unwrap();
    api.missing_queries.set(RESTORE_ATTEMPTS - 1);
    assert_eq!(preview.undo(&api), Ok(()));
    assert_eq!(api.first().mode, preview.before.mode);
    assert!(api.resets.borrow().is_empty());
}

#[test]
fn undo_clears_the_preview_from_a_vacant_source_or_reports_reset_failure() {
    for broken in [false, true] {
        let api = Fake::new(vec![monitor("one", 0)]);
        let preview = start(&api).unwrap();
        api.detached.replace(api.monitors.borrow_mut().pop());
        api.broken_reset.set(broken);

        let expected = if broken { Err(Failure::Restore) } else { Ok(()) };
        assert_eq!(preview.undo(&api), expected);
        assert_eq!(*api.resets.borrow(), ["display-at-0"]);
        let rate = api.detached.borrow().as_ref().unwrap().mode.nominal;
        assert_eq!(rate, if broken { 144 } else { 60 });
    }
}

#[test]
fn an_unexpected_rate_after_our_restore_attempt_is_a_failure() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let preview = start(&api).unwrap();
    api.restore_to.set(Some(120));
    assert_eq!(preview.undo(&api), Err(Failure::Restore));
    assert_eq!(api.first().mode.nominal, 120);
    assert!(api.resets.borrow().is_empty());
}

#[test]
fn an_unverifiable_clone_is_never_changed() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let preview = start(&api).unwrap();
    api.monitors.borrow_mut()[0].cloned = true;
    assert_eq!(preview.undo(&api), Err(Failure::Restore));
    assert_eq!(api.calls.borrow().len(), 3);
    assert!(api.resets.borrow().is_empty());
}

#[test]
fn the_refresh_game_error_tells_players_how_to_retry_in_both_languages() {
    let en = t!("hardware.refresh.game", locale = "en");
    assert!(
        en.contains("Close CS2 first") && en.contains("already closed") && en.contains("try again"),
        "{en}"
    );
    let pt = t!("hardware.refresh.game", locale = "pt-BR");
    assert!(
        pt.contains("Feche o CS2 primeiro") && pt.contains("já estiver fechado") && pt.contains("tente novamente"),
        "{pt}"
    );
}

#[test]
fn the_refresh_restore_error_gives_the_windows_settings_path_in_both_languages() {
    let en = t!("hardware.refresh.restoreFailed", locale = "en");
    assert!(en.contains("Settings > System > Display > Advanced display"), "{en}");
    let pt = t!("hardware.refresh.restoreFailed", locale = "pt-BR");
    assert!(pt.contains("Configurações > Sistema > Tela > Tela avançada"), "{pt}");
}

#[test]
fn a_preview_that_windows_applies_differently_is_put_back() {
    let adjustments: [fn(&mut Monitor); 3] = [
        |m| m.mode.color = (1, 2, 8),
        // Another rate than the one asked for.
        |m| {
            m.mode.nominal = 100;
            m.mode.signal = (100, 1);
        },
        |m| m.mode.scaling = 1,
    ];
    for adjust in adjustments {
        let api = Fake::new(vec![monitor("one", 0)]);
        api.after_apply.set(Some(adjust));
        assert!(matches!(start(&api), Err(Failure::Rejected)));
        assert_eq!(api.first().mode.nominal, 60);
    }
}

#[test]
fn a_query_that_fails_right_after_applying_still_undoes() {
    for failures in [1, u32::MAX] {
        let api = Fake::new(vec![monitor("one", 0)]);
        api.failing_queries.set(failures);
        assert!(start(&api).is_err());
        assert_eq!(api.first().mode.nominal, 60);
    }
}

#[test]
fn a_dead_worker_is_recovered_from_the_saved_mode() {
    let api = Fake::new(vec![monitor("one", 0)]);
    let _preview = start(&api).unwrap();
    recover(&api, "one");
    assert_eq!(api.first().mode.nominal, 60);
}
