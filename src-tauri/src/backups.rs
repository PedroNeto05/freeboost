//! Apagar os backups que o próprio FreeBoost cria, para a Restauração e o alvo "Backups do FreeBoost"
//! da Limpeza.
//!
//! - Só `backups\deepscan-*.reg` e as cópias do CS2 em `backups\cs2bench`, com o nome que o app gera.
//!   Os arquivos de estado (que permitem reverter) ficam fora dessas pastas e nunca entram.
//! - O que está em uso é conferido aqui, na hora de apagar, nunca só na tela.
//! - Vai para a Lixeira. Se a Lixeira recusar, o arquivo fica onde está (nunca é apagado direto).

use std::io;
use std::path::{Path, PathBuf};

use rust_i18n::t;

use crate::cleanup::CleanupReport;
use crate::cleanup::fsutil::{self, DeleteStats};
use crate::cs2bench::{self, BackupsInUse};
use crate::restore::{self, BackupFile, BackupFolder, BackupLock, GameBackupFile, GameBackupKind};
use crate::safety;

/// Como um arquivo sai: a Lixeira (nos testes, outra pasta temporária).
pub(crate) type Recycle<'a> = dyn FnMut(&Path) -> io::Result<()> + 'a;

pub(crate) fn recycle_bin(path: &Path) -> io::Result<()> {
    trash::delete(path).map_err(|e| io::Error::other(e.to_string()))
}

pub(crate) struct BackupStore {
    /// `%LOCALAPPDATA%\FreeBoost` (nos testes, uma pasta temporária).
    data: PathBuf,
}

impl BackupStore {
    pub(crate) fn system() -> Self {
        Self::at(&crate::util::data_dir())
    }

    pub(crate) fn at(data: &Path) -> Self {
        // Só a base pode ser redirecionada: abaixo dela, junção ou link é recusado.
        Self {
            data: fsutil::canonical(data).unwrap_or_else(|| data.to_path_buf()),
        }
    }

    fn dir(&self, folder: BackupFolder) -> PathBuf {
        let backups = self.data.join("backups");
        match folder {
            BackupFolder::Registry => backups,
            BackupFolder::Cs2bench => backups.join("cs2bench"),
        }
    }

    /// Quem usa as cópias do CS2 agora (`None` = não deu para saber: nenhuma pode sair).
    fn in_use(&self) -> Option<BackupsInUse> {
        cs2bench::backups_in_use(&self.data.join("cs2bench"))
    }

    pub(crate) fn registry_backups(&self) -> io::Result<Vec<BackupFile>> {
        restore::list_backups_in(&self.dir(BackupFolder::Registry))
    }

    /// `busy` = há uma operação do benchmark em curso neste momento.
    pub(crate) fn game_backups(&self, busy: bool) -> io::Result<Vec<GameBackupFile>> {
        let in_use = self.in_use();
        let mut files = restore::list_game_backups_in(&self.dir(BackupFolder::Cs2bench))?;
        for file in &mut files {
            let video = file.kind == GameBackupKind::Cs2Video;
            file.used_by_revert = video && in_use.as_ref().is_some_and(|u| u.is_original(&file.name));
            file.locked = match &in_use {
                _ if file.used_by_revert => Some(BackupLock::Revert),
                None => Some(BackupLock::Unknown),
                // O fps_max pendente e o benchmark em andamento usam as cópias dos convars.
                Some(u) if busy || (u.pending && file.kind == GameBackupKind::Cs2FpsMax) => Some(BackupLock::Pending),
                Some(_) => None,
            };
        }
        Ok(files)
    }

    /// (nome, tamanho, trava) do que há numa pasta agora (vazio se não der para ler).
    fn listed(&self, folder: BackupFolder, busy: bool) -> Vec<(String, u64, Option<BackupLock>)> {
        match folder {
            BackupFolder::Registry => self
                .registry_backups()
                .map(|l| l.into_iter().map(|b| (b.name, b.size_bytes, b.locked)).collect()),
            BackupFolder::Cs2bench => self
                .game_backups(busy)
                .map(|l| l.into_iter().map(|b| (b.name, b.size_bytes, b.locked)).collect()),
        }
        .unwrap_or_default()
    }

    /// (nome, tamanho) do que pode sair de uma pasta.
    fn deletable_in(&self, folder: BackupFolder, busy: bool) -> Vec<(String, u64)> {
        self.listed(folder, busy)
            .into_iter()
            .filter(|(_, _, lock)| lock.is_none())
            .map(|(name, size, _)| (name, size))
            .collect()
    }

    /// (bytes, arquivos) de tudo o que pode sair: o alvo da Limpeza.
    pub(crate) fn deletable_totals(&self, busy: bool) -> (u64, u64) {
        [BackupFolder::Registry, BackupFolder::Cs2bench]
            .into_iter()
            .flat_map(|folder| self.deletable_in(folder, busy))
            .fold((0, 0), |(bytes, count), (_, size)| (bytes + size, count + 1))
    }

    /// Manda para a Lixeira os `names` de `folder`. A pasta é relida e o uso conferido agora.
    pub(crate) fn delete(
        &self,
        folder: BackupFolder,
        names: &[String],
        busy: bool,
        recycle: &mut Recycle,
        report: &mut CleanupReport,
    ) {
        let listed = self.listed(folder, busy);
        let dir = self.dir(folder);
        let mut stats = DeleteStats::default();
        let mut done = std::collections::HashSet::new();
        for name in names {
            if !done.insert(name) {
                continue;
            }
            let lock = match listed.iter().find(|(n, ..)| n == name) {
                Some((.., lock)) => *lock,
                None => Some(BackupLock::Foreign),
            };
            let path = dir.join(name);
            let outcome = match lock {
                Some(lock) => Err(lock_message(lock, name)),
                None => safety::ensure_backup_delete_allowed(&dir, name, folder)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        let removed = fsutil::recycle_file_with(&path, &mut *recycle);
                        let failed = removed.as_ref().err().map(ToString::to_string);
                        stats.record_recycled(removed);
                        failed.map_or(Ok(()), |error| {
                            Err(t!("restore.deleteBackupFailed", name = name, error = error).into_owned())
                        })
                    }),
            };
            if let Err(message) = outcome {
                // A falha da remoção já contou em `stats`; as recusas contam aqui.
                if lock.is_some() {
                    stats.skipped += 1;
                }
                report.errors.push(message);
            }
        }
        report.add_stats(&stats);
    }

    /// Alvo da Limpeza: tudo o que pode sair, nas duas pastas.
    pub(crate) fn delete_all(&self, busy: bool, recycle: &mut Recycle, report: &mut CleanupReport) {
        for folder in [BackupFolder::Registry, BackupFolder::Cs2bench] {
            let names: Vec<String> = self.deletable_in(folder, busy).into_iter().map(|(n, _)| n).collect();
            self.delete(folder, &names, busy, recycle, report);
        }
    }
}

fn lock_message(lock: BackupLock, name: &str) -> String {
    match lock {
        BackupLock::Revert => t!("restore.backupInUseRevert", name = name),
        BackupLock::Pending => t!("restore.backupInUsePending", name = name),
        BackupLock::Unknown => t!("restore.backupInUseUnknown", name = name),
        BackupLock::Foreign => t!("restore.backupNotOurs", name = name),
    }
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::fsutil::tests::{TempDir, junction};

    const REG: &str = "deepscan-20261201-120000-1.reg";
    const ORIGINAL: &str = "cs2_video-20261201-120000-000000001.txt";
    const OTHER_ACCOUNT: &str = "cs2_video-20261202-120000-000000002.txt";
    const OLD_VIDEO: &str = "cs2_video-20261101-120000-000000003.txt";
    const CONVARS: &str = "cs2_machine_convars-20261201-120000.vcfg";
    const AUTOEXEC: &str = "cs2_autoexec-20261201-120000-2.cfg";

    /// `%LOCALAPPDATA%\FreeBoost` de mentira e a "Lixeira" dele.
    struct Sandbox {
        data: TempDir,
        bin: TempDir,
    }

    impl Sandbox {
        fn new(tag: &str) -> Self {
            let s = Self {
                data: TempDir::new(&format!("backups-{tag}")),
                bin: TempDir::new(&format!("backups-{tag}-bin")),
            };
            s.data.file(&format!(r"backups\{REG}"), 10);
            for (name, size) in [
                (ORIGINAL, 1),
                (OTHER_ACCOUNT, 2),
                (OLD_VIDEO, 3),
                (CONVARS, 4),
                (AUTOEXEC, 5),
            ] {
                s.data.file(&format!(r"backups\cs2bench\{name}"), size);
            }
            s.index(&format!(
                r#"[{{"file":"{ORIGINAL}","target":"a","savedAt":1}},{{"file":"{OTHER_ACCOUNT}","target":"b","savedAt":2}}]"#
            ));
            s
        }

        fn state(&self, name: &str, text: &str) {
            let dir = self.data.join("cs2bench");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }

        fn index(&self, text: &str) {
            self.state("video-backup.json", text);
        }

        fn cs2(&self, name: &str) -> PathBuf {
            self.data.join(r"backups\cs2bench").join(name)
        }

        fn store(&self) -> BackupStore {
            BackupStore::at(&self.data)
        }

        fn delete(&self, folder: BackupFolder, names: &[&str], busy: bool) -> CleanupReport {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            let mut report = CleanupReport::default();
            let mut recycle = |path: &Path| std::fs::rename(path, self.bin.join(path.file_name().unwrap()));
            self.store().delete(folder, &names, busy, &mut recycle, &mut report);
            report
        }

        fn delete_all(&self) -> CleanupReport {
            let mut report = CleanupReport::default();
            let mut recycle = |path: &Path| std::fs::rename(path, self.bin.join(path.file_name().unwrap()));
            self.store().delete_all(false, &mut recycle, &mut report);
            report
        }
    }

    const CS2_ALL: [&str; 5] = [ORIGINAL, OTHER_ACCOUNT, OLD_VIDEO, CONVARS, AUTOEXEC];

    fn left(s: &Sandbox) -> Vec<&'static str> {
        CS2_ALL.into_iter().filter(|n| s.cs2(n).is_file()).collect()
    }

    #[test]
    fn the_revert_video_original_of_every_account_is_never_deleted() {
        let s = Sandbox::new("revert");
        let report = s.delete(BackupFolder::Cs2bench, &CS2_ALL, false);
        assert_eq!(left(&s), [ORIGINAL, OTHER_ACCOUNT]);
        assert_eq!((report.deleted_files, report.skipped_files), (3, 2));
        assert_eq!((report.freed_bytes, report.recycled_bytes), (0, Some(12)));
        assert_eq!(report.errors.len(), 2);
        assert!(s.bin.join(OLD_VIDEO).is_file(), "foi para a Lixeira");
        let listed = s.store().game_backups(false).unwrap();
        assert!(
            listed
                .iter()
                .all(|b| b.used_by_revert && b.locked == Some(BackupLock::Revert))
        );
    }

    #[test]
    fn convars_copies_stay_while_an_operation_is_pending() {
        for (file, text) in [
            (
                "fps-restore.json",
                r#"[{"machineConvarsPath":"a","fpsMaxOriginal":"400"}]"#,
            ),
            (
                "fps-restore.json",
                r#"{"machineConvarsPath":"a","fpsMaxOriginal":null}"#,
            ),
            ("state.json", &cs2bench::tests_support::bench_state_json()),
        ] {
            let s = Sandbox::new("pending");
            s.state(file, text);
            let report = s.delete(BackupFolder::Cs2bench, &CS2_ALL, false);
            assert_eq!(left(&s), [ORIGINAL, OTHER_ACCOUNT, CONVARS], "{file}: {text}");
            assert_eq!(report.deleted_files, 2);
        }
        // Operação rodando agora: nada do CS2 sai.
        let s = Sandbox::new("busy");
        assert_eq!(s.delete(BackupFolder::Cs2bench, &CS2_ALL, true).deleted_files, 0);
        assert_eq!(left(&s), CS2_ALL);
    }

    #[test]
    fn unreadable_or_damaged_state_keeps_every_cs2_copy() {
        for (file, text) in [
            ("video-backup.json", "{"),
            ("video-backup.json", ""),
            ("fps-restore.json", "lixo"),
            ("state.json", "{}"),
        ] {
            let s = Sandbox::new("damaged");
            s.state(file, text);
            let report = s.delete(BackupFolder::Cs2bench, &CS2_ALL, false);
            assert_eq!(left(&s), CS2_ALL, "{file}: {text}");
            assert_eq!((report.deleted_files, report.errors.len()), (0, 5));
            // Os .reg não dependem desse estado.
            assert_eq!(s.store().deletable_totals(false), (10, 1));
        }
        // Lista que é uma pasta (não dá para ler).
        let s = Sandbox::new("unreadable");
        std::fs::remove_file(s.data.join(r"cs2bench\video-backup.json")).unwrap();
        std::fs::create_dir(s.data.join(r"cs2bench\video-backup.json")).unwrap();
        assert_eq!(s.delete(BackupFolder::Cs2bench, &CS2_ALL, false).deleted_files, 0);
    }

    #[test]
    fn state_files_are_never_deleted() {
        let s = Sandbox::new("state");
        let kept = [
            "tweak-backup.json",
            "gpu-backup.json",
            "display-backup.json",
            r"cs2bench\video-backup.json",
            r"cs2bench\autoexec-created.txt",
            r"backups\tweak-backup.json",
            r"backups\cs2bench\video-backup.json",
        ];
        for file in &kept[..3] {
            s.data.file(file, 1);
        }
        s.data.file(kept[4], 1);
        s.data.file(kept[5], 1);
        s.data.file(kept[6], 1);
        let names = [
            r"..\tweak-backup.json",
            "tweak-backup.json",
            "video-backup.json",
            r"..\..\cs2bench\video-backup.json",
        ];
        for folder in [BackupFolder::Registry, BackupFolder::Cs2bench] {
            assert_eq!(s.delete(folder, &names, false).deleted_files, 0);
        }
        s.delete_all();
        for file in kept {
            assert!(s.data.join(file).is_file(), "{file}");
        }
    }

    #[test]
    fn only_generated_names_in_the_two_folders_are_deleted() {
        let s = Sandbox::new("names");
        let strangers = [
            r"backups\minha-chave.reg",
            r"backups\deepscan-abc.reg",
            r"backups\deepscan-20261201-120000-1.reg.bak",
            r"backups\cs2bench\cs2_video.txt",
            r"backups\cs2bench\cs2_video-novo.txt",
            r"backups\cs2bench\cs2_machine_convars-20261201-120000.txt",
            r"outra\deepscan-20261201-120000-1.reg",
        ];
        for file in strangers {
            s.data.file(file, 1);
        }
        s.delete_all();
        for file in strangers {
            assert!(s.data.join(file).is_file(), "{file}");
        }
        let refused = s.delete(
            BackupFolder::Registry,
            &[
                "minha-chave.reg",
                r"..\outra\deepscan-20261201-120000-1.reg",
                r"C:\Windows\win.ini",
            ],
            false,
        );
        assert_eq!((refused.deleted_files, refused.skipped_files), (0, 3));
        let listed = s.store().registry_backups().unwrap();
        let foreign = listed.iter().find(|b| b.name == "minha-chave.reg").unwrap();
        assert_eq!(foreign.locked, Some(BackupLock::Foreign));
    }

    #[test]
    fn a_junction_instead_of_a_backup_folder_is_refused() {
        let s = Sandbox::new("junction");
        let outside = TempDir::new("backups-junction-outside");
        let victim = outside.file(AUTOEXEC, 7);
        let reg = outside.file(REG, 7);
        std::fs::remove_dir_all(s.data.join("backups")).unwrap();
        junction(&s.data.join(r"backups"), &outside);
        for (folder, name) in [(BackupFolder::Registry, REG), (BackupFolder::Registry, AUTOEXEC)] {
            assert_eq!(s.delete(folder, &[name], false).deleted_files, 0);
        }
        s.delete_all();
        assert!(victim.is_file() && reg.is_file());
        std::fs::remove_dir(s.data.join("backups")).unwrap();
    }

    #[test]
    fn a_recycle_bin_failure_keeps_the_file_and_says_why() {
        let s = Sandbox::new("fail");
        let mut report = CleanupReport::default();
        let mut recycle = |_: &Path| Err(io::Error::other("Lixeira desligada"));
        s.store().delete(
            BackupFolder::Registry,
            &[REG.to_string()],
            false,
            &mut recycle,
            &mut report,
        );
        assert!(s.data.join("backups").join(REG).is_file());
        assert_eq!((report.deleted_files, report.skipped_files), (0, 1));
        assert!(report.errors[0].contains("Lixeira desligada"), "{:?}", report.errors);
    }

    #[test]
    fn totals_count_only_what_can_go() {
        let s = Sandbox::new("totals");
        assert_eq!(s.store().deletable_totals(false), (10 + 3 + 4 + 5, 4));
        let report = s.delete_all();
        assert_eq!((report.deleted_files, report.errors.len()), (4, 0));
        assert_eq!(s.store().deletable_totals(false), (0, 0));
    }

    #[test]
    fn lock_messages_are_translated() {
        for lock in [
            BackupLock::Revert,
            BackupLock::Pending,
            BackupLock::Unknown,
            BackupLock::Foreign,
        ] {
            let message = lock_message(lock, "x");
            assert!(message.contains('x') && !message.starts_with("restore."), "{message}");
        }
    }
}
