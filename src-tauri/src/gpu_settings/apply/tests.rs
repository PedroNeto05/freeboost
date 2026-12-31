//! Every flow against a fake driver. Nothing here touches ADLX.
use std::cell::{Cell, RefCell};

use super::*;

const RDNA: &str = "AMD Radeon RX 6600";
const OLD: &str = "Radeon RX 580 Series";

#[derive(Clone)]
struct Card {
    gpu: Gpu,
    values: Values,
}

type Link = ((Key, i32), (Key, i32));

#[derive(Default)]
struct Fake {
    cards: RefCell<Vec<Card>>,
    writes: RefCell<Vec<(String, Key, i32)>>,
    /// Writes refused by the driver.
    refuse: Cell<Option<(Key, i32)>>,
    /// Writes accepted that change nothing.
    ignore: Cell<Option<(Key, i32)>>,
    /// `(on write, also change)`: the driver changing a linked setting by itself.
    link: Cell<Option<Link>>,
    /// Writes allowed before every further one is refused.
    budget: Cell<Option<usize>>,
    broken: Cell<bool>,
}

impl Driver for Fake {
    fn gpus(&self) -> Result<Vec<Gpu>, State> {
        if self.broken.get() {
            return Err(State::ApiError);
        }
        Ok(self.cards.borrow().iter().map(|card| card.gpu.clone()).collect())
    }

    fn read(&self, id: &str) -> Result<Values, State> {
        self.cards
            .borrow()
            .iter()
            .find(|card| card.gpu.id == id)
            .map(|card| card.values.clone())
            .ok_or(State::Unsupported)
    }

    fn write(&self, id: &str, key: Key, value: i32) -> Result<(), State> {
        // No setter in the real driver either.
        if key == Key::WaitForRefresh {
            return Err(State::Unsupported);
        }
        if let Some(left) = self.budget.get() {
            if left == 0 {
                return Err(State::ApiError);
            }
            self.budget.set(Some(left - 1));
        }
        if self.refuse.get() == Some((key, value)) {
            return Err(State::ApiError);
        }
        self.writes.borrow_mut().push((id.into(), key, value));
        if self.ignore.get() == Some((key, value)) {
            return Ok(());
        }
        let mut cards = self.cards.borrow_mut();
        let card = cards
            .iter_mut()
            .find(|card| card.gpu.id == id)
            .ok_or(State::Unsupported)?;
        card.values.insert(key, value);
        // Anti-Lag and Chill are mutually exclusive in the real driver.
        if value == 1 && key == Key::Chill {
            card.values.insert(Key::AntiLag, 0);
        }
        if value == 1 && key == Key::AntiLag {
            card.values.insert(Key::Chill, 0);
        }
        if let Some((when, (other, to))) = self.link.get()
            && when == (key, value)
        {
            card.values.insert(other, to);
        }
        Ok(())
    }
}

impl Fake {
    fn values(&self, id: &str) -> Values {
        self.read(id).unwrap()
    }

    fn set(&self, id: &str, key: Key, value: i32) {
        let mut cards = self.cards.borrow_mut();
        let card = cards.iter_mut().find(|card| card.gpu.id == id).unwrap();
        card.values.insert(key, value);
    }
}

fn values(anti_lag: i32, chill: i32) -> Values {
    Values::from([
        (Key::AntiLag, anti_lag),
        (Key::Chill, chill),
        (Key::ChillMin, 60),
        (Key::ChillMax, 144),
        (Key::Boost, 0),
        (Key::EnhancedSync, 0),
        (Key::FrameRateTarget, 0),
        (Key::Sharpening, 1),
        (Key::Sharpness, 80),
        (Key::WaitForRefresh, 1),
    ])
}

fn card(id: &str, name: &str, values: Values) -> Card {
    Card {
        gpu: Gpu {
            id: id.into(),
            name: name.into(),
        },
        values,
    }
}

fn fake(cards: &[Card]) -> Fake {
    Fake {
        cards: RefCell::new(cards.to_vec()),
        ..Fake::default()
    }
}

fn path(test: &str) -> crate::cleanup::fsutil::tests::TempFile {
    crate::cleanup::fsutil::tests::TempFile::new(&format!("gpu-{test}"), "gpu-backup.json")
}

fn closed() -> bool {
    false
}

fn run(driver: &Fake, path: &Path) -> Result<(), Failure> {
    apply(driver, path, &plan(driver).unwrap(), &closed)
}

fn saved(path: &Path) -> Backups {
    Backups::load(path).unwrap()
}

#[test]
fn plan_only_changes_rows_with_a_single_recommendation() {
    let mut chill = values(0, 1);
    chill.insert(Key::Boost, 1);
    chill.insert(Key::EnhancedSync, 1);
    let driver = fake(&[card("new", RDNA, values(1, 0)), card("old", OLD, chill)]);
    let plans = plan(&driver).unwrap();
    let changes: Vec<_> = plans.iter().map(|plan| (plan.id.as_str(), &plan.changes)).collect();
    assert_eq!(
        changes,
        [
            (
                "new",
                &vec![Change {
                    setting: Key::AntiLag,
                    from: 1,
                    to: 0
                }]
            ),
            (
                "old",
                &vec![Change {
                    setting: Key::Chill,
                    from: 1,
                    to: 0
                }]
            ),
        ],
    );
    assert!(driver.writes.borrow().is_empty());
    // The RX 580 keeps its Anti-Lag, and unsupported settings are never planned.
    assert!(plan(&fake(&[card("old", OLD, values(1, 0))])).unwrap().is_empty());
    let unsupported = card("new", RDNA, Values::from([(Key::Boost, 1)]));
    assert!(plan(&fake(&[unsupported])).unwrap().is_empty());
}

#[test]
fn card_families_match_the_ones_the_screen_uses() {
    // The table of the frontend test is the source, so the two rules can't drift apart.
    let table = include_str!("../../../../src/components/games/graphics-driver-section.test.tsx");
    let table = table.split("])(\"AMD %s is %s\"").next().unwrap();
    let table = table.rsplit("it.each([").next().unwrap();
    let row = Regex::new(r#"\["([^"]+)", "(newer|older|unknown)"\]"#).unwrap();
    let rows: Vec<_> = row.captures_iter(table).collect();
    assert!(rows.len() > 10);
    for row in rows {
        assert_eq!(has_anti_lag_2(&row[1]), &row[2] == "newer", "{}", &row[1]);
    }
}

#[test]
fn apply_backs_up_writes_and_reverts() {
    let file = path("success");
    let original = values(1, 0);
    let driver = fake(&[card("a", RDNA, original.clone())]);
    run(&driver, &file).unwrap();
    assert_eq!(driver.values("a")[&Key::AntiLag], 0);
    assert_eq!(*driver.writes.borrow(), [("a".into(), Key::AntiLag, 0)]);
    assert_eq!(saved(&file).gpus["a"].before, original);
    let list = backup_list(&file).unwrap();
    assert_eq!(list[0].name, RDNA);
    assert_eq!(
        list[0].changes,
        [Change {
            setting: Key::AntiLag,
            from: 0,
            to: 1
        }]
    );

    let result = revert(&driver, &file, &closed).unwrap();
    assert!(result.ok);
    assert_eq!(result.message, t!("gpuSettings.reverted"));
    assert_eq!(driver.values("a"), original);
    assert!(!has_backup(&file));
    assert_eq!(revert(&driver, &file, &closed).unwrap_err(), Failure::NoBackup);
}

#[test]
fn a_refused_or_ignored_write_leaves_everything_as_before() {
    for refused in [true, false] {
        let file = path(&format!("refused-{refused}"));
        let original = values(0, 1);
        let driver = fake(&[card("a", RDNA, original.clone())]);
        if refused {
            driver.refuse.set(Some((Key::Chill, 0)));
        } else {
            driver.ignore.set(Some((Key::Chill, 0)));
        }
        assert_eq!(run(&driver, &file).unwrap_err(), Failure::Rejected);
        assert_eq!(driver.values("a"), original);
        assert!(!has_backup(&file));
    }
}

#[test]
fn a_linked_setting_changed_by_the_driver_is_put_back() {
    for (key, to) in [
        (Key::Boost, 1),
        (Key::EnhancedSync, 1),
        (Key::ChillMin, 30),
        (Key::Sharpening, 0),
        (Key::Sharpness, 10),
        (Key::FrameRateTarget, 1),
    ] {
        let file = path(&format!("linked-{key:?}"));
        let original = values(0, 1);
        let driver = fake(&[card("a", RDNA, original.clone())]);
        driver.link.set(Some(((Key::Chill, 0), (key, to))));
        assert_eq!(run(&driver, &file).unwrap_err(), Failure::Rejected, "{key:?}");
        assert_eq!(driver.values("a"), original, "{key:?}");
        assert!(!has_backup(&file));
    }
}

#[test]
fn a_setting_that_cannot_be_put_back_is_named_and_kept_in_the_backup() {
    let file = path("stuck");
    let original = values(0, 1);
    let driver = fake(&[card("a", RDNA, original.clone())]);
    // The read-back sees V-Sync changed, and FreeBoost has no setter for it.
    driver.link.set(Some(((Key::Chill, 0), (Key::WaitForRefresh, 0))));
    let error = run(&driver, &file).unwrap_err();
    assert_eq!(
        error,
        Failure::Stuck(vec![Stuck {
            gpu: RDNA.into(),
            key: Key::WaitForRefresh,
            value: 1
        }])
    );
    assert!(error.message().contains("Jogos") || error.message().contains("Gaming"));
    assert_eq!(driver.values("a")[&Key::Chill], 1);
    assert_eq!(saved(&file).gpus["a"].before, original);
}

#[test]
fn a_failure_halfway_rolls_back_every_card_or_says_what_to_fix() {
    let file = path("halfway");
    let cards = [card("a", RDNA, values(0, 1)), card("b", OLD, values(0, 1))];
    let driver = fake(&cards);
    // First card succeeds, the write on the second one fails.
    driver.budget.set(Some(1));
    let error = run(&driver, &file).unwrap_err();
    // Putting the first card back is refused too.
    assert!(matches!(error, Failure::Stuck(ref items) if items.len() == 1 && items[0].key == Key::Chill));
    assert_eq!(driver.values("a")[&Key::Chill], 0);
    assert!(has_backup(&file));
    // Revert finishes the job once the driver answers again.
    driver.budget.set(None);
    assert!(revert(&driver, &file, &closed).unwrap().ok);
    assert_eq!(driver.values("a"), values(0, 1));
    assert_eq!(driver.values("b"), values(0, 1));
    assert!(!has_backup(&file));
}

#[test]
fn revert_keeps_what_the_person_changed_later() {
    let file = path("user-changed");
    let driver = fake(&[card("a", RDNA, values(0, 1))]);
    run(&driver, &file).unwrap();
    driver.set("a", Key::Sharpness, 20);
    driver.set("a", Key::AntiLag, 1);
    // Turning Chill back on would turn that Anti-Lag off again: nothing is changed.
    let before = driver.values("a");
    let result = revert(&driver, &file, &closed).unwrap();
    assert!(!result.ok);
    assert_eq!(result.message, t!("gpuSettings.revertRejected", gpu = RDNA));
    assert_eq!(driver.values("a"), before);
    assert!(has_backup(&file));

    driver.set("a", Key::AntiLag, 0);
    assert!(revert(&driver, &file, &closed).unwrap().ok);
    assert_eq!(driver.values("a")[&Key::Chill], 1);
    assert_eq!(driver.values("a")[&Key::Sharpness], 20);
}

#[test]
fn revert_reports_a_setting_the_person_already_changed_again() {
    let file = path("changed-again");
    let driver = fake(&[card("a", RDNA, values(0, 1))]);
    run(&driver, &file).unwrap();
    // Neither what we saved nor what we applied.
    driver.set("a", Key::Chill, 0);
    let mut backups = saved(&file);
    backups.gpus.get_mut("a").unwrap().before.insert(Key::ChillMin, 40);
    backups.save(&file).unwrap();
    driver.writes.borrow_mut().clear();
    let result = revert(&driver, &file, &closed).unwrap();
    // Chill min was "ours" (40 -> 60): it goes back.
    assert_eq!(driver.values("a")[&Key::ChillMin], 40);
    assert!(result.ok);

    let file = path("changed-value");
    let driver = fake(&[card("a", RDNA, values(0, 1))]);
    run(&driver, &file).unwrap();
    let mut backups = saved(&file);
    backups.gpus.get_mut("a").unwrap().before.insert(Key::ChillMax, 100);
    backups.save(&file).unwrap();
    driver.set("a", Key::ChillMax, 200);
    let result = revert(&driver, &file, &closed).unwrap();
    assert_eq!(driver.values("a")[&Key::ChillMax], 200);
    assert_eq!(driver.values("a")[&Key::Chill], 1);
    assert!(result.message.contains("Radeon Chill (max FPS)"));
}

#[test]
fn a_second_apply_reverts_anti_lag_and_chill_to_their_original_pair() {
    let file = path("twice");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    run(&driver, &file).unwrap();
    // Nothing left to apply: the backup is not rewritten.
    assert!(plan(&driver).unwrap().is_empty());
    assert_eq!(run(&driver, &file).unwrap_err(), Failure::Changed);
    // The person turns Chill on and applies again.
    driver.write("a", Key::Chill, 1).unwrap();
    driver.set("a", Key::Sharpness, 30);
    run(&driver, &file).unwrap();
    let entry = &saved(&file).gpus["a"];
    let result = revert(&driver, &file, &closed).unwrap();
    assert!(result.ok, "{}", result.message);
    assert_eq!(driver.values("a")[&Key::AntiLag], 1);
    assert_eq!(driver.values("a")[&Key::Chill], 0);
    assert_eq!(driver.values("a")[&Key::Sharpness], 30);
    assert_eq!(entry.before[&Key::Sharpness], 30);
}

#[test]
fn revert_recovers_an_older_backup_that_requests_both_switches() {
    let file = path("both-enabled");
    let driver = fake(&[card("a", RDNA, values(0, 0))]);
    Backups {
        gpus: BTreeMap::from([(
            "a".into(),
            Entry {
                name: RDNA.into(),
                before: values(1, 1),
                after: values(0, 0),
            },
        )]),
    }
    .save(&file)
    .unwrap();

    let result = revert(&driver, &file, &closed).unwrap();
    assert!(!result.ok);
    assert!(result.message.contains(&*Key::Chill.title()));
    assert_eq!(driver.values("a"), values(1, 0));
    assert!(!has_backup(&file));
}

#[test]
fn revert_reports_a_refused_original_value_and_keeps_the_backup() {
    let file = path("revert-refused");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    run(&driver, &file).unwrap();
    driver.refuse.set(Some((Key::AntiLag, 1)));

    let result = revert(&driver, &file, &closed).unwrap();
    assert!(!result.ok);
    assert_eq!(result.message, t!("gpuSettings.revertRejected", gpu = RDNA));
    assert_eq!(driver.values("a"), values(0, 0));
    assert!(has_backup(&file));
}

#[test]
fn a_failed_second_apply_keeps_the_first_backup() {
    let file = path("second-failed");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    run(&driver, &file).unwrap();
    let first = saved(&file);
    driver.set("a", Key::Chill, 1);
    driver.refuse.set(Some((Key::Chill, 0)));
    assert_eq!(run(&driver, &file).unwrap_err(), Failure::Rejected);
    assert_eq!(saved(&file), first);
}

#[test]
fn backups_follow_the_card_not_its_position() {
    let file = path("two");
    let driver = fake(&[card("a", RDNA, values(1, 0)), card("b", RDNA, values(0, 1))]);
    run(&driver, &file).unwrap();
    driver.cards.borrow_mut().reverse();
    // One card removed or swapped for another.
    let removed = driver.cards.borrow_mut().pop().unwrap();
    assert_eq!(removed.gpu.id, "a");
    driver.cards.borrow_mut().push(card("c", RDNA, values(0, 0)));
    let result = revert(&driver, &file, &closed).unwrap();
    assert!(!result.ok);
    assert!(result.message.contains(&*t!("gpuSettings.missing", gpu = RDNA)));
    assert_eq!(driver.values("b"), values(0, 1));
    assert_eq!(driver.values("c"), values(0, 0));
    assert_eq!(saved(&file).gpus.keys().collect::<Vec<_>>(), ["a"]);

    // The card comes back.
    driver.cards.borrow_mut().push(removed);
    assert!(revert(&driver, &file, &closed).unwrap().ok);
    assert_eq!(driver.values("a"), values(1, 0));
}

#[test]
fn identical_ids_are_refused() {
    let file = path("ambiguous");
    let driver = fake(&[card("a", RDNA, values(1, 0)), card("a", RDNA, values(1, 0))]);
    assert_eq!(plan(&driver).unwrap_err(), Failure::Ambiguous);
    assert_eq!(apply(&driver, &file, &[], &closed).unwrap_err(), Failure::Ambiguous);
}

#[test]
fn a_plan_that_no_longer_matches_is_refused() {
    let file = path("changed");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    let confirmed = plan(&driver).unwrap();
    driver.set("a", Key::AntiLag, 0);
    driver.set("a", Key::Chill, 1);
    assert_eq!(
        apply(&driver, &file, &confirmed, &closed).unwrap_err(),
        Failure::Changed
    );
    assert!(driver.writes.borrow().is_empty());
}

#[test]
fn missing_and_damaged_backups() {
    let file = path("damaged");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    assert_eq!(revert(&driver, &file, &closed).unwrap_err(), Failure::NoBackup);
    assert!(!has_backup(&file));
    assert!(backup_list(&file).unwrap().is_empty());

    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for damaged in [
        "{",
        r#"{"gpus":{"a":{"name":"x","before":{},"after":{}}}}"#,
        r#"{"gpus":{"a":{"name":"x","before":{"chill":7},"after":{}}}}"#,
    ] {
        std::fs::write(&file, damaged).unwrap();
        assert!(has_backup(&file));
        assert_eq!(backup_list(&file).unwrap_err(), Failure::Backup);
        assert_eq!(revert(&driver, &file, &closed).unwrap_err(), Failure::Backup);
        assert_eq!(run(&driver, &file).unwrap_err(), Failure::Backup);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
    }
    assert!(driver.writes.borrow().is_empty());
}

#[test]
fn nothing_is_written_when_the_backup_cannot_be_saved() {
    let file = path("unsaveable");
    std::fs::create_dir_all(file.with_extension("json.tmp")).unwrap();
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    assert_eq!(run(&driver, &file).unwrap_err(), Failure::Backup);
    assert!(driver.writes.borrow().is_empty());
}

#[test]
fn an_unreachable_driver_changes_nothing() {
    let file = path("broken");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    let confirmed = plan(&driver).unwrap();
    driver.broken.set(true);
    assert_eq!(plan(&driver).unwrap_err(), Failure::Driver);
    assert_eq!(apply(&driver, &file, &confirmed, &closed).unwrap_err(), Failure::Driver);
    assert!(!has_backup(&file));
}

#[test]
fn cs2_open_at_the_start_or_between_checks_refuses() {
    let file = path("game");
    let driver = fake(&[card("a", RDNA, values(1, 0))]);
    let confirmed = plan(&driver).unwrap();
    assert_eq!(apply(&driver, &file, &confirmed, &|| true).unwrap_err(), Failure::Game);
    // Closed at the start, open right before writing.
    let calls = Cell::new(0);
    let opens_later = || {
        calls.set(calls.get() + 1);
        calls.get() > 1
    };
    assert_eq!(
        apply(&driver, &file, &confirmed, &opens_later).unwrap_err(),
        Failure::Game
    );
    assert!(driver.writes.borrow().is_empty());
    assert!(!has_backup(&file));

    run(&driver, &file).unwrap();
    driver.writes.borrow_mut().clear();
    assert_eq!(revert(&driver, &file, &|| true).unwrap_err(), Failure::Game);
    calls.set(0);
    assert_eq!(revert(&driver, &file, &opens_later).unwrap_err(), Failure::Game);
    assert!(driver.writes.borrow().is_empty());
    assert!(has_backup(&file));
}
