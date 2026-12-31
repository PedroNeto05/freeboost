//! Backup dos valores originais tocados pelos tweaks (`%LOCALAPPDATA%\FreeBoost\tweak-backup.json`).
//!
//! O backup é usado SÓ para reverter (restaurar o valor original). O estado "aplicado" exibido
//! na UI sempre vem do sistema real (registro/powercfg/serviços), nunca deste arquivo.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::util::registry::{Hive, RegData};

const CURRENT_VERSION: u32 = 1;

/// Valor original de um item de registro. `original: None` = o valor não existia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegBackup {
    pub hive: Hive,
    pub path: String,
    pub name: String,
    pub original: Option<RegData>,
    /// Valor que o FreeBoost gravou. Ao reverter, o original só volta se o valor atual ainda for este
    /// (se o usuário mudou depois, a escolha dele fica). `None` em backups antigos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<RegData>,
}

/// Tipo de inicialização original de um serviço (valor `Start` do registro: 2 = automático,
/// 3 = manual, 4 = desativado) e se era "automático (atraso)".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceBackup {
    pub name: String,
    pub start: u32,
    #[serde(default)]
    pub delayed: bool,
}

/// Tudo o que um tweak mudou. A simples existência da entrada indica que o FreeBoost aplicou o
/// tweak (usado por "Reverter tudo").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TweakBackup {
    #[serde(default)]
    pub saved_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registry: Vec<RegBackup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<ServiceBackup>,
    /// GUID do plano de energia ativo antes do tweak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_scheme: Option<String>,
    /// GUID do plano de energia ativado pelo FreeBoost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_scheme: Option<String>,
    /// GUID do plano Desempenho Máximo que o próprio FreeBoost criou (apagado ao desligar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_scheme: Option<String>,
}

impl TweakBackup {
    pub fn find_reg(&self, hive: Hive, path: &str, name: &str) -> Option<&RegBackup> {
        self.registry
            .iter()
            .find(|r| r.hive == hive && r.path.eq_ignore_ascii_case(path) && r.name.eq_ignore_ascii_case(name))
    }

    /// Guarda o valor original só se ainda não houver um salvo (o primeiro original vence).
    pub fn record_reg(&mut self, hive: Hive, path: &str, name: &str, original: Option<RegData>) {
        self.record_reg_applied(hive, path, name, original, None);
    }

    /// Como `record_reg`, guardando também o valor que vai ser gravado (o mais recente vence).
    pub fn record_reg_applied(
        &mut self,
        hive: Hive,
        path: &str,
        name: &str,
        original: Option<RegData>,
        applied: Option<RegData>,
    ) {
        match self
            .registry
            .iter_mut()
            .find(|r| r.hive == hive && r.path.eq_ignore_ascii_case(path) && r.name.eq_ignore_ascii_case(name))
        {
            Some(existing) => {
                if applied.is_some() {
                    existing.applied = applied;
                }
            }
            None => self.registry.push(RegBackup {
                hive,
                path: path.to_string(),
                name: name.to_string(),
                original,
                applied,
            }),
        }
    }

    pub fn find_service(&self, name: &str) -> Option<&ServiceBackup> {
        self.services.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn record_service(&mut self, name: &str, start: u32, delayed: bool) {
        if self.find_service(name).is_none() {
            self.services.push(ServiceBackup {
                name: name.to_string(),
                start,
                delayed,
            });
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub tweaks: BTreeMap<String, TweakBackup>,
}

/// Caminho padrão do arquivo de backup.
pub fn default_path() -> PathBuf {
    crate::util::data_dir().join("tweak-backup.json")
}

impl BackupStore {
    /// Carrega o backup. Arquivo inexistente = backup vazio. Arquivo corrompido é copiado para
    /// `*.corrupt.json` (para não perder os originais) e começa-se um backup vazio; sem a cópia, é erro.
    pub fn load(path: &Path) -> AppResult<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(AppError::Io(e)),
        };
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        match serde_json::from_str::<BackupStore>(&text) {
            Ok(store) => Ok(store),
            Err(_) => {
                crate::util::keep_corrupt_copy(path, text.as_bytes())
                    .map_err(|e| AppError::Msg(t!("restore.tweakBackupFailed", error = e).into_owned()))?;
                Ok(Self::default())
            }
        }
    }

    /// Salva de forma atômica (escreve num temporário e renomeia).
    pub fn save(&mut self, path: &Path) -> AppResult<()> {
        self.version = CURRENT_VERSION;
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| AppError::Msg(t!("restore.tweakBackupFailed", error = e).into_owned()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Ok(crate::util::write_atomic(path, json.as_bytes())?)
    }

    pub fn get(&self, id: &str) -> Option<&TweakBackup> {
        self.tweaks.get(id)
    }

    /// Entrada do tweak, criada (com data) se não existir.
    pub fn entry(&mut self, id: &str) -> &mut TweakBackup {
        self.tweaks.entry(id.to_string()).or_insert_with(|| TweakBackup {
            saved_at: crate::util::timestamp(),
            ..Default::default()
        })
    }

    pub fn remove(&mut self, id: &str) {
        self.tweaks.remove(id);
    }

    /// Volta a entrada do tweak ao que era antes (`None` = não existia) e salva (melhor esforço).
    pub fn restore_entry(&mut self, id: &str, previous: Option<TweakBackup>, path: &Path) {
        match previous {
            Some(p) => {
                self.tweaks.insert(id.to_string(), p);
            }
            None => self.remove(id),
        }
        let _ = self.save(path);
    }

    /// Grava o backup ANTES de mexer no sistema (se o app cair no meio, o original não se perde) e o
    /// desfaz se `run` falhar: "Reverter tudo" não pode tentar desfazer o que nunca foi aplicado.
    pub fn guarded(
        &mut self,
        id: &str,
        path: &Path,
        record: impl FnOnce(&mut TweakBackup),
        run: impl FnOnce() -> AppResult<()>,
    ) -> AppResult<()> {
        let previous = self.get(id).cloned();
        record(self.entry(id));
        self.save(path)?;
        let res = run();
        if res.is_err() {
            self.restore_entry(id, previous, path);
        }
        res
    }

    pub fn ids(&self) -> Vec<String> {
        self.tweaks.keys().cloned().collect()
    }
}

/// Arquivo de backup temporário e único para testes (nunca o backup real do usuário).
#[cfg(test)]
pub(crate) fn temp_file(tag: &str) -> crate::cleanup::fsutil::tests::TempFile {
    crate::cleanup::fsutil::tests::TempFile::new(tag, "backup.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let path = temp_file("roundtrip");
        let mut store = BackupStore::default();
        {
            let e = store.entry("menu-delay");
            e.record_reg(
                Hive::Hkcu,
                r"Control Panel\Desktop",
                "MenuShowDelay",
                Some(RegData::Sz("400".into())),
            );
            e.record_reg(Hive::Hklm, r"SOFTWARE\X", "Absent", None);
            // O primeiro original vence.
            e.record_reg(
                Hive::Hkcu,
                r"control panel\desktop",
                "menushowdelay",
                Some(RegData::Sz("0".into())),
            );
            e.record_service("DiagTrack", 2, false);
            e.power_scheme = Some("381b4222-f694-41f0-9685-ff5bb260df2e".into());
        }
        store.save(&path).unwrap();
        let loaded = BackupStore::load(&path).unwrap();
        assert_eq!(loaded, store);
        let e = loaded.get("menu-delay").unwrap();
        assert_eq!(e.registry.len(), 2);
        assert_eq!(
            e.find_reg(Hive::Hkcu, r"Control Panel\Desktop", "MenuShowDelay")
                .unwrap()
                .original,
            Some(RegData::Sz("400".into()))
        );
        assert_eq!(e.find_reg(Hive::Hklm, r"SOFTWARE\X", "Absent").unwrap().original, None);
        assert_eq!(e.find_service("diagtrack").unwrap().start, 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn guarded_keeps_entry_only_on_success() {
        let path = temp_file("guarded");
        let mut store = BackupStore::default();
        let fail = || Err(AppError::Msg("falhou".into()));

        // Falha sem entrada anterior: nada fica no backup (nem no arquivo).
        let res = store.guarded("hibernation", &path, |_| {}, fail);
        assert!(res.is_err());
        assert!(store.get("hibernation").is_none());
        assert!(BackupStore::load(&path).unwrap().get("hibernation").is_none());

        // Sucesso: a entrada fica, com o que foi registrado.
        store
            .guarded(
                "ultimate-power",
                &path,
                |e| e.power_scheme = Some("a".into()),
                || Ok(()),
            )
            .unwrap();
        assert_eq!(
            BackupStore::load(&path)
                .unwrap()
                .get("ultimate-power")
                .unwrap()
                .power_scheme
                .as_deref(),
            Some("a")
        );

        // Falha com entrada anterior: volta exatamente ao que era.
        let res = store.guarded(
            "ultimate-power",
            &path,
            |e| e.record_service("DiagTrack", 2, false),
            fail,
        );
        assert!(res.is_err());
        let e = BackupStore::load(&path)
            .unwrap()
            .get("ultimate-power")
            .cloned()
            .unwrap();
        assert!(e.services.is_empty());
        assert_eq!(e.power_scheme.as_deref(), Some("a"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn applied_value_is_kept_and_old_backups_still_load() {
        let mut e = TweakBackup::default();
        e.record_reg_applied(Hive::Hkcu, "K", "A", Some(RegData::Dword(5)), Some(RegData::Dword(1)));
        // Reaplicar: o original continua o primeiro; o aplicado é o mais recente.
        e.record_reg_applied(Hive::Hkcu, "k", "a", Some(RegData::Dword(1)), Some(RegData::Dword(2)));
        let r = e.find_reg(Hive::Hkcu, "K", "A").unwrap();
        assert_eq!(r.original, Some(RegData::Dword(5)));
        assert_eq!(r.applied, Some(RegData::Dword(2)));
        // Backup gravado por versões anteriores (sem `applied` nem `created_scheme`).
        let old = r#"{"version":1,"tweaks":{"x":{"saved_at":"1","registry":[{"hive":"HKCU","path":"P","name":"N","original":null}]}}}"#;
        let s: BackupStore = serde_json::from_str(old).unwrap();
        let r = s.get("x").unwrap().find_reg(Hive::Hkcu, "P", "N").unwrap();
        assert_eq!(r.applied, None);
        assert_eq!(s.get("x").unwrap().created_scheme, None);
    }

    #[test]
    fn missing_and_corrupt() {
        let path = temp_file("missing");
        assert_eq!(BackupStore::load(&path).unwrap(), BackupStore::default());

        let path = temp_file("corrupt");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(BackupStore::load(&path).unwrap(), BackupStore::default());
        let aside = path.with_extension("corrupt.json");
        assert!(aside.exists());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&aside);
    }

    #[test]
    fn a_second_corruption_keeps_the_first_copy() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("corrupt-twice");
        let path = dir.join("tweak-backup.json");
        for (text, copy) in [
            ("primeiro", "tweak-backup.corrupt.json"),
            ("segundo", "tweak-backup.corrupt-2.json"),
        ] {
            std::fs::write(&path, text).unwrap();
            // Ler de novo o mesmo conteúdo não cria outra cópia.
            BackupStore::load(&path).unwrap();
            BackupStore::load(&path).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join(copy)).unwrap(), text);
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("tweak-backup.corrupt.json")).unwrap(),
            "primeiro"
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    }

    #[test]
    fn a_corrupt_backup_that_cannot_be_copied_is_an_error() {
        let dir = crate::cleanup::fsutil::tests::TempDir::new("corrupt-no-copy");
        // O nome cabe no NTFS (255), o da cópia não.
        let path = dir.join(format!("{}.json", "a".repeat(248)));
        std::fs::write(&path, "{ not json").unwrap();
        assert!(BackupStore::load(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }
}
