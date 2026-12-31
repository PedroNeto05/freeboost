//! Write-ahead recovery. The journal is also the backup, and survives power loss.
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::{Deserialize, Serialize};

use super::super::{
    capturable_telemetry, convars, fsio, kv, launch, procs, read_config, state, with_fps_restored,
    with_telemetry_restored, write_config_checked,
};
use crate::error::{AppError, AppResult};
use crate::safety::{self, CS2_SCREEN_KEYS, CS2_VIDEO_KEYS};

const DISPLAY_MODE_KEYS: &[&str] = &[
    "setting.defaultres",
    "setting.defaultresheight",
    "setting.fullscreen",
    "setting.coop_fullscreen",
    "setting.nowindowborder",
];

fn same_values(a: &str, b: &str, key: &str) -> bool {
    kv::values(a, key).eq(kv::values(b, key))
}

#[derive(Deserialize, Serialize)]
pub(super) struct Journal {
    pub video_path: String,
    pub convars_path: String,
    pub before_video: String,
    pub temporary_video: String,
    pub before_convars: String,
    pub original_fps: Option<String>,
    created: u64,
    boot: u64,
    boot_id: Option<u32>,
    #[serde(default)]
    round_finished: bool,
}

impl Journal {
    pub(super) fn new(
        video_path: String,
        convars_path: String,
        before_video: String,
        temporary_video: String,
        before_convars: String,
        original_fps: Option<String>,
    ) -> Self {
        let boot = state::boot_mark();
        Self {
            video_path,
            convars_path,
            before_video,
            temporary_video,
            before_convars,
            original_fps,
            created: state::now_secs(),
            boot: boot.time,
            boot_id: boot.id,
            round_finished: false,
        }
    }

    pub(super) fn save(&self, path: &Path) -> AppResult<()> {
        let json = serde_json::to_vec(self).map_err(|_| invalid())?;
        fsio::atomic_create(path, &json, || Ok(()))
    }

    fn load(path: &Path) -> AppResult<Option<Self>> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| invalid()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn may_still_launch(&self, now: u64, boot: state::BootMark) -> bool {
        !state::rebooted_since(Some(self.boot), self.boot_id, boot)
            && now.saturating_sub(self.created) < launch::LAUNCH_TIMEOUT.as_secs()
    }

    fn mark_round_finished(&mut self, path: &Path) -> AppResult<()> {
        if !self.round_finished {
            self.round_finished = true;
            let json = serde_json::to_vec(self).map_err(|_| invalid())?;
            fsio::atomic_replace(path, &json, || Ok(()))?;
        }
        Ok(())
    }

    fn video_restore_keys(&self, current: &str) -> Vec<&'static str> {
        let before = &self.before_video;
        let written = &self.temporary_video;
        let mut keys: Vec<_> = CS2_VIDEO_KEYS
            .iter()
            .copied()
            .filter(|key| {
                !same_values(before, written, key)
                    && (self.round_finished
                        || same_values(current, written, key)
                        || kv::values(current, key).next().is_none())
            })
            .collect();
        let screen_altered = CS2_SCREEN_KEYS.iter().any(|key| !same_values(before, written, key));
        // CS2 can normalize refresh rate, aspect ratio and focus behavior when closing.
        let display_changed = DISPLAY_MODE_KEYS
            .iter()
            .any(|key| kv::values(current, key).next().is_some() && !same_values(current, written, key));
        if screen_altered && (self.round_finished || !display_changed) {
            keys.extend(CS2_SCREEN_KEYS);
        }
        keys
    }

    fn restore_video(&self, current: &str, keys: &[&str]) -> AppResult<String> {
        let mut restored = current.to_owned();
        for key in keys {
            if same_values(current, &self.before_video, key) {
                continue;
            }
            restored = match kv::values(&self.before_video, key).next() {
                Some(value) => kv::set_values(&restored, &[(key, value)], true),
                None => kv::remove_key(&restored, key),
            };
            if !same_values(&restored, &self.before_video, key) {
                return Err(invalid());
            }
        }
        Ok(restored)
    }

    fn restore_with(
        &self,
        read: impl Fn(&str) -> AppResult<String>,
        write: impl Fn(&str, &str, &str) -> AppResult<()>,
    ) -> AppResult<()> {
        let mut video_keys = Vec::new();
        if self.before_video != self.temporary_video {
            let current = read(&self.video_path)?;
            video_keys = self.video_restore_keys(&current);
            write(&self.video_path, &current, &self.restore_video(&current, &video_keys)?)?;
        }
        let current = read(&self.convars_path)?;
        let original_telemetry = capturable_telemetry(&self.before_convars);
        let convars = with_telemetry_restored(
            &with_fps_restored(&current, self.original_fps.as_deref()),
            original_telemetry.as_deref(),
        );
        write(&self.convars_path, &current, &convars)?;
        if !video_keys.is_empty() {
            let video = read(&self.video_path)?;
            if video_keys
                .iter()
                .any(|key| !same_values(&video, &self.before_video, key))
            {
                return Err(invalid());
            }
        }
        let after_convars = read(&self.convars_path)?;
        if !same_values(&after_convars, &convars, convars::FPS_MAX)
            || !same_values(&after_convars, &convars, convars::TELEMETRY)
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn restore(&self) -> AppResult<()> {
        procs::ensure_game_closed()?;
        if !crate::util::is_elevated() {
            return Err(AppError::NeedsAdmin);
        }
        if safety::cs2_config_kind(&self.video_path) != Some(safety::Cs2ConfigFile::Video)
            || safety::cs2_config_kind(&self.convars_path) != Some(safety::Cs2ConfigFile::MachineConvars)
            || Path::new(&self.video_path).parent() != Path::new(&self.convars_path).parent()
            || !safety::cs2_config_path_is_real(&self.video_path)
            || !safety::cs2_config_path_is_real(&self.convars_path)
            || super::super::capturable_fps(&self.before_convars)? != self.original_fps
        {
            return Err(invalid());
        }
        self.restore_with(read_config, |path, old, new| {
            write_config_checked(path, old, new, || Ok(()))
        })
    }
}

fn invalid() -> AppError {
    AppError::Msg(t!("cs2bench.full.invalidBackup").into_owned())
}

pub(super) fn path() -> PathBuf {
    super::super::state::dir().join("full-recovery.json")
}

fn restore_saved(path: &Path, round_finished: bool, restore: impl FnOnce(&Journal) -> AppResult<()>) -> AppResult<()> {
    if let Some(mut journal) = Journal::load(path)? {
        if round_finished {
            journal.mark_round_finished(path)?;
        }
        restore(&journal)?;
        std::fs::remove_file(path)?;
    }
    Ok(())
}

pub(super) fn mark_round_finished() -> AppResult<()> {
    let path = path();
    if let Some(mut journal) = Journal::load(&path)? {
        journal.mark_round_finished(&path)?;
    }
    Ok(())
}

pub(super) fn recover(after_confirmed_exit: bool) -> AppResult<()> {
    restore_saved(&path(), after_confirmed_exit, |journal| {
        if !after_confirmed_exit && journal.may_still_launch(state::now_secs(), state::boot_mark()) {
            return Err(AppError::Msg(t!("cs2bench.full.waitForLaunch").into_owned()));
        }
        journal.restore()
    })
}

pub(super) fn when_closed() -> AppResult<bool> {
    let Some(journal) = Journal::load(&path())? else {
        return Ok(true);
    };
    if procs::game() != procs::Game::Closed || journal.may_still_launch(state::now_secs(), state::boot_mark()) {
        return Ok(false);
    }
    recover(false)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::TempDir;
    use crate::cs2bench::full::finish_round;
    use crate::cs2bench::{convars, screen, write_config};
    use std::cell::Cell;

    const WIDTH: &str = "setting.defaultres";
    const HEIGHT: &str = "setting.defaultresheight";
    const TEXTURE: &str = "setting.videocfg_texture_detail";
    const MSAA: &str = "setting.msaa_samples";
    const POWER: &str = "setting.mat_vsync";
    const RATE: &str = "setting.refreshrate_numerator";
    const ASPECT: &str = "setting.aspectratiomode";
    const FOCUS: &str = "setting.fullscreen_min_on_focus_loss";

    struct Fixture {
        _temp: TempDir,
        saved: PathBuf,
        journal: Journal,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = TempDir::new("full-bench-recovery");
            let dir = temp.join(r"Steam\userdata\123\730\local\cfg");
            std::fs::create_dir_all(&dir).unwrap();
            let original = kv::set_values(screen::tests::FILE, &[(MSAA, "4")], true);
            let written = kv::set_values(
                &original,
                &[(WIDTH, "1024"), (HEIGHT, "768"), (TEXTURE, "2"), (MSAA, "0")],
                true,
            );
            let convars = kv::set_or_insert(convars::tests::FILE, convars::FPS_MAX, "300");
            let journal = Journal::new(
                dir.join("cs2_video.txt").to_string_lossy().into_owned(),
                dir.join("cs2_machine_convars.vcfg").to_string_lossy().into_owned(),
                original,
                written,
                convars,
                Some("300".to_owned()),
            );
            let saved = temp.join("full-recovery.json");
            std::fs::write(&journal.video_path, &journal.before_video).unwrap();
            std::fs::write(&journal.convars_path, &journal.before_convars).unwrap();
            journal.save(&saved).unwrap();
            write_config(&journal.video_path, &journal.before_video, &journal.temporary_video).unwrap();
            std::fs::write(&journal.convars_path, convars::tests::FILE).unwrap();
            Self {
                _temp: temp,
                saved,
                journal,
            }
        }

        fn with_convars(before_convars: String, current_convars: &str) -> Self {
            let mut f = Self::new();
            let original_fps = crate::cs2bench::capturable_fps(&before_convars).unwrap();
            f.journal.before_convars = before_convars;
            f.journal.original_fps = original_fps;
            std::fs::remove_file(&f.saved).unwrap();
            f.journal.save(&f.saved).unwrap();
            std::fs::write(&f.journal.convars_path, current_convars).unwrap();
            f
        }

        fn restore(&self, after_confirmed_exit: bool) -> AppResult<()> {
            restore_saved(&self.saved, after_confirmed_exit, |journal| {
                procs::ensure_game_closed()?;
                journal.restore_with(read_config, write_config)
            })
        }

        fn assert_restored(&self) {
            assert_eq!(
                read_config(&self.journal.video_path).unwrap(),
                self.journal.before_video
            );
            assert_eq!(
                read_config(&self.journal.convars_path).unwrap(),
                self.journal.before_convars
            );
            assert!(!self.saved.exists());
        }
    }

    #[test]
    fn round_end_restores_normalized_screen_and_changed_or_missing_graphics() {
        let f = Fixture::new();
        let normalized = kv::set_values(
            &f.journal.temporary_video,
            &[(RATE, "120"), (ASPECT, "1"), (FOCUS, "0"), (TEXTURE, "1"), (POWER, "1")],
            false,
        );
        std::fs::write(&f.journal.video_path, kv::remove_key(&normalized, MSAA)).unwrap();

        f.restore(true).unwrap();

        let restored = read_config(&f.journal.video_path).unwrap();
        assert_eq!(
            restored,
            kv::set_values(&f.journal.before_video, &[(POWER, "1")], false)
        );
        assert!(!f.saved.exists());
    }

    #[test]
    fn reopening_restores_the_whole_screen_after_game_normalization() {
        let f = Fixture::new();
        let normalized = kv::set_values(
            &f.journal.temporary_video,
            &[(RATE, "120"), (ASPECT, "1"), (FOCUS, "0")],
            false,
        );
        std::fs::write(&f.journal.video_path, normalized).unwrap();

        f.restore(false).unwrap();

        f.assert_restored();
    }

    #[test]
    fn reopening_retries_round_end_restoration_even_if_the_game_rewrote_the_resolution() {
        let f = Fixture::new();
        let normalized = kv::set_values(
            &f.journal.temporary_video,
            &[(WIDTH, "1152"), (ASPECT, "1"), (MSAA, "2")],
            false,
        );
        std::fs::write(&f.journal.video_path, &normalized).unwrap();
        procs::fake_game(&[procs::Game::Open]);
        assert!(f.restore(true).is_err());
        assert!(f.saved.exists());
        assert_eq!(read_config(&f.journal.video_path).unwrap(), normalized);

        procs::fake_game(&[procs::Game::Closed]);
        f.restore(false).unwrap();

        f.assert_restored();
    }

    #[test]
    fn finish_cancel_and_error_use_the_same_disk_backup() {
        for (result, kind) in [
            (Ok(()), None),
            (Err(AppError::Cancelled), Some(super::super::StopKind::Cancelled)),
            (
                Err(AppError::Msg("map timeout".into())),
                Some(super::super::StopKind::Failed),
            ),
        ] {
            let f = Fixture::new();
            let closed = Cell::new(false);
            let failure = finish_round(
                result,
                || {
                    closed.set(true);
                    Ok(())
                },
                || f.restore(true),
            )
            .err();
            assert_eq!(failure.map(|error| error.kind), kind);
            assert_eq!(closed.get(), kind.is_some());
            f.assert_restored();
        }
    }

    #[test]
    fn reopening_restores_from_disk_but_never_while_cs2_is_open() {
        let f = Fixture::new();
        procs::fake_game(&[procs::Game::Open]);
        assert!(f.restore(false).is_err());
        assert!(f.saved.exists());
        assert_eq!(read_config(&f.journal.video_path).unwrap(), f.journal.temporary_video);
        procs::fake_game(&[procs::Game::Closed]);
        f.restore(false).unwrap();
        f.assert_restored();
    }

    #[test]
    fn later_screen_graphics_and_fps_edits_win() {
        let f = Fixture::new();
        let later = kv::set_values(
            &f.journal.temporary_video,
            &[(WIDTH, "1920"), (TEXTURE, "1"), (POWER, "1")],
            false,
        );
        std::fs::write(&f.journal.video_path, &later).unwrap();
        let fps = kv::set_or_insert(convars::tests::FILE, convars::FPS_MAX, "500");
        std::fs::write(&f.journal.convars_path, &fps).unwrap();
        f.restore(false).unwrap();
        assert_eq!(
            read_config(&f.journal.video_path).unwrap(),
            kv::set_values(&later, &[(MSAA, "4")], false)
        );
        assert_eq!(read_config(&f.journal.convars_path).unwrap(), fps);
    }

    #[test]
    fn missing_screen_line_rejected_by_safety_keeps_the_backup() {
        let f = Fixture::new();
        let incomplete = kv::remove_key(&f.journal.temporary_video, RATE);
        std::fs::write(&f.journal.video_path, &incomplete).unwrap();

        assert!(f.restore(false).is_err());
        assert!(f.saved.exists());
        assert_eq!(read_config(&f.journal.video_path).unwrap(), incomplete);
    }

    #[test]
    fn a_successful_write_without_the_expected_values_keeps_the_backup() {
        let f = Fixture::new();
        let result = restore_saved(&f.saved, false, |journal| {
            journal.restore_with(read_config, |_, _, _| Ok(()))
        });

        assert!(result.is_err());
        assert!(f.saved.exists());
        f.restore(false).unwrap();
        f.assert_restored();
    }

    #[test]
    fn failed_restoration_keeps_the_backup_and_can_be_retried_after_partial_write() {
        let f = Fixture::new();
        let blocked = restore_saved(&f.saved, false, |journal| {
            journal.restore_with(read_config, |path, old, new| {
                if path == journal.convars_path {
                    return Err(AppError::Cancelled);
                }
                write_config(path, old, new)
            })
        });
        assert!(blocked.is_err());
        assert!(f.saved.exists());
        assert_eq!(read_config(&f.journal.video_path).unwrap(), f.journal.before_video);
        f.restore(false).unwrap();
        f.assert_restored();
    }

    #[test]
    fn waits_for_a_possible_late_steam_launch_only_on_the_same_boot() {
        let f = Fixture::new();
        let j = &f.journal;
        let now = state::BootMark {
            time: j.boot,
            id: j.boot_id,
        };
        assert!(j.may_still_launch(j.created + 10, now));
        assert!(!j.may_still_launch(j.created + launch::LAUNCH_TIMEOUT.as_secs(), now));
        let restarted = state::BootMark {
            time: j.boot + 300,
            id: j.boot_id.map(|x| x.wrapping_add(1)),
        };
        assert!(!j.may_still_launch(j.created + 10, restarted));
    }

    #[test]
    fn cancelled_and_reopened_full_benchmark_restores_telemetry_and_keeps_later_choices() {
        let convars_with = |fps: &str, telemetry: Option<&str>| {
            let text = kv::set_or_insert(convars::tests::FILE, convars::FPS_MAX, fps);
            match telemetry {
                Some(v) => kv::set_or_insert(&text, convars::TELEMETRY, v),
                None => text,
            }
        };

        // Cancelado: devolve valor 1 junto com o fps_max, mantendo o resto idêntico.
        let before = convars_with("300", Some("1"));
        let after_map = convars_with("0", Some("0"));
        let f = Fixture::with_convars(before, &after_map);
        let stop = finish_round::<()>(Err(AppError::Cancelled), || Ok(()), || f.restore(true)).unwrap_err();
        assert_eq!(stop.kind, super::super::StopKind::Cancelled);
        f.assert_restored();

        // Recuperação na reabertura: 1 e 2 voltam.
        for original in ["1", "2"] {
            let f = Fixture::with_convars(convars_with("300", Some(original)), &after_map);
            f.restore(false).unwrap();
            f.assert_restored();
        }

        // Escolha posterior diferente de 0 é mantida.
        let f = Fixture::with_convars(convars_with("300", Some("1")), &convars_with("0", Some("2")));
        f.restore(false).unwrap();
        assert_eq!(
            read_config(&f.journal.convars_path).unwrap(),
            convars_with("300", Some("2"))
        );
        assert!(!f.saved.exists());

        // Original 0 fica em 0.
        let f = Fixture::with_convars(convars_with("300", Some("0")), &after_map);
        f.restore(false).unwrap();
        f.assert_restored();

        // Linha ausente no arquivo atual continua ausente (nunca inserida).
        for before in [convars_with("300", Some("1")), convars_with("300", None)] {
            let f = Fixture::with_convars(before, &convars_with("0", None));
            f.restore(false).unwrap();
            let restored = read_config(&f.journal.convars_path).unwrap();
            assert_eq!(restored, convars_with("300", None));
            assert_eq!(kv::get_value(&restored, convars::TELEMETRY), None);
            assert!(!f.saved.exists());
        }

        // Valor inesperado no original nunca bloqueia a restauração do fps_max.
        let f = Fixture::with_convars(convars_with("300", Some("3")), &after_map);
        f.restore(false).unwrap();
        assert_eq!(
            read_config(&f.journal.convars_path).unwrap(),
            convars_with("300", Some("0"))
        );
        assert!(!f.saved.exists());

        // Conferência após a escrita pega falha na telemetria mesmo quando vídeo e fps_max estão corretos.
        let f = Fixture::with_convars(convars_with("300", Some("1")), &after_map);
        let only_fps = restore_saved(&f.saved, false, |journal| {
            journal.restore_with(read_config, |path, old, new| {
                if path == journal.convars_path {
                    return write_config(path, old, &with_fps_restored(old, journal.original_fps.as_deref()));
                }
                write_config(path, old, new)
            })
        });
        assert!(only_fps.is_err());
        assert!(f.saved.exists());
        f.restore(false).unwrap();
        f.assert_restored();
    }

    #[test]
    fn old_journal_without_extra_fields_loads_and_restores_both_lines() {
        let f = Fixture::new();
        let before_convars = kv::set_or_insert(
            &kv::set_or_insert(convars::tests::FILE, convars::FPS_MAX, "300"),
            convars::TELEMETRY,
            "1",
        );
        let after_map = kv::set_or_insert(convars::tests::FILE, convars::TELEMETRY, "0");
        std::fs::write(&f.journal.convars_path, &after_map).unwrap();
        let old_json = serde_json::json!({
            "video_path": f.journal.video_path,
            "convars_path": f.journal.convars_path,
            "before_video": f.journal.before_video,
            "temporary_video": f.journal.temporary_video,
            "before_convars": before_convars,
            "original_fps": "300",
            "created": f.journal.created,
            "boot": f.journal.boot,
            "boot_id": f.journal.boot_id,
        })
        .to_string();
        std::fs::write(&f.saved, old_json).unwrap();

        f.restore(false).unwrap();

        assert_eq!(read_config(&f.journal.convars_path).unwrap(), before_convars);
        assert_eq!(read_config(&f.journal.video_path).unwrap(), f.journal.before_video);
        assert!(!f.saved.exists());
    }
}
