//! Tweaks declarativos de registro: comparação tolerante, aplicar (com backup) e reverter.

use std::path::Path;

use crate::error::AppResult;
use crate::util::registry::{self, Hive, RegData};

use super::backup::{BackupStore, RegBackup};

/// Um valor de registro que o tweak controla.
#[derive(Debug, Clone)]
pub struct RegSpec {
    pub hive: Hive,
    pub path: String,
    pub name: String,
    /// Valor quando o tweak está aplicado.
    pub applied: RegData,
    /// Padrão do Windows (usado ao desligar sem backup). `None` = apagar o valor.
    pub default: Option<RegData>,
    /// Não conta para o estado "aplicado" (ex.: valores por interface de rede).
    pub optional: bool,
    /// Valor ausente conta como aplicado (quando o padrão implícito do Windows já é o aplicado).
    pub absent_is_applied: bool,
}

impl RegSpec {
    pub fn new(hive: Hive, path: &str, name: &str, applied: RegData, default: Option<RegData>) -> Self {
        Self {
            hive,
            path: path.to_string(),
            name: name.to_string(),
            applied,
            default,
            optional: false,
            absent_is_applied: false,
        }
    }

    pub(super) fn matches_destination(&self, b: &RegBackup) -> bool {
        self.hive == b.hive && self.path.eq_ignore_ascii_case(&b.path) && self.name.eq_ignore_ascii_case(&b.name)
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    pub fn absent_is_applied(mut self) -> Self {
        self.absent_is_applied = true;
        self
    }
}

/// DWORD aplicado + padrão (`None` = apagar).
pub fn dw(hive: Hive, path: &str, name: &str, applied: u32, default: Option<u32>) -> RegSpec {
    RegSpec::new(hive, path, name, RegData::Dword(applied), default.map(RegData::Dword))
}

/// REG_SZ aplicado + padrão (`None` = apagar).
pub fn sz(hive: Hive, path: &str, name: &str, applied: &str, default: Option<&str>) -> RegSpec {
    RegSpec::new(
        hive,
        path,
        name,
        RegData::Sz(applied.to_string()),
        default.map(|d| RegData::Sz(d.to_string())),
    )
}

fn as_number(d: &RegData) -> Option<u64> {
    match d {
        RegData::Dword(v) => Some(*v as u64),
        RegData::Qword(v) => Some(*v),
        RegData::Sz(s) | RegData::ExpandSz(s) => parse_number(s),
    }
}

fn parse_number(s: &str) -> Option<u64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// Comparação tolerante: "0" (REG_SZ) bate com 0 (DWORD), textos sem diferenciar maiúsculas.
pub fn values_match(actual: &RegData, expected: &RegData) -> bool {
    match (actual, expected) {
        (RegData::Sz(a) | RegData::ExpandSz(a), RegData::Sz(e) | RegData::ExpandSz(e)) => {
            a.trim().eq_ignore_ascii_case(e.trim())
                || matches!((parse_number(a), parse_number(e)), (Some(x), Some(y)) if x == y)
        }
        _ => matches!((as_number(actual), as_number(expected)), (Some(x), Some(y)) if x == y),
    }
}

/// `true` se o valor atual (ou a ausência dele) corresponde ao estado aplicado.
pub fn spec_matches(spec: &RegSpec, actual: Option<&RegData>) -> bool {
    match actual {
        None => spec.absent_is_applied,
        Some(a) => values_match(a, &spec.applied),
    }
}

fn read(spec: &RegSpec) -> AppResult<Option<RegData>> {
    registry::read_value(spec.hive, &spec.path, &spec.name)
}

/// Estado real: `Some(true)` se todos os valores obrigatórios batem. `None` se não deu para ler.
pub fn specs_applied(specs: &[RegSpec]) -> Option<bool> {
    let mut any = false;
    for s in specs.iter().filter(|s| !s.optional) {
        any = true;
        let v = read(s).ok()?;
        if !spec_matches(s, v.as_ref()) {
            return Some(false);
        }
    }
    any.then_some(true)
}

/// `true` se TODOS os valores (inclusive opcionais) já estão no estado aplicado.
fn fully_applied(specs: &[RegSpec]) -> bool {
    specs
        .iter()
        .all(|s| matches!(read(s), Ok(v) if spec_matches(s, v.as_ref())))
}

/// Escreve `Some(valor)` ou apaga o valor (`None`).
pub fn write_opt(hive: Hive, path: &str, name: &str, value: Option<&RegData>) -> AppResult<()> {
    // Testes rodam no PC real: só a chave descartável `HKCU\Software\FreeBoostTest` pode ser gravada.
    #[cfg(test)]
    crate::safety::ensure_test_registry_sandbox(hive, path)?;
    match value {
        Some(v) => registry::write_value(hive, path, name, v),
        None => registry::delete_value(hive, path, name),
    }
}

/// Como desligar um tweak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevertMode {
    /// O usuário desligou o switch: o resultado tem que ficar desligado, mesmo que o valor de antes
    /// do FreeBoost já fosse o aplicado (aí grava o padrão do Windows).
    TurnOff,
    /// "Reverter tudo": devolve exatamente o valor de antes do FreeBoost.
    RestoreOriginal,
}

/// Aplica: salva os originais no backup (antes de escrever) e grava os valores aplicados.
/// Se alguma escrita falhar, desfaz as que já foram feitas e o backup volta ao que era.
pub fn apply(id: &str, specs: &[RegSpec], store: &mut BackupStore, backup_path: &Path) -> AppResult<()> {
    apply_with(id, specs, store, backup_path, |s| {
        write_opt(s.hive, &s.path, &s.name, Some(&s.applied))
    })
}

fn apply_with(
    id: &str,
    specs: &[RegSpec],
    store: &mut BackupStore,
    backup_path: &Path,
    mut write: impl FnMut(&RegSpec) -> AppResult<()>,
) -> AppResult<()> {
    if fully_applied(specs) {
        return Ok(());
    }
    for s in specs {
        crate::safety::ensure_registry_allowed(&s.path)?;
    }
    // Tipo de valor não suportado = erro antes de mexer (o backup não conseguiria devolvê-lo).
    let originals = specs
        .iter()
        .map(|s| registry::read_original(s.hive, &s.path, &s.name))
        .collect::<AppResult<Vec<_>>>()?;
    store.guarded(
        id,
        backup_path,
        |entry| {
            for (s, orig) in specs.iter().zip(&originals) {
                entry.record_reg_applied(s.hive, &s.path, &s.name, orig.clone(), Some(s.applied.clone()));
            }
        },
        || {
            for (i, s) in specs.iter().enumerate() {
                if let Err(e) = write(s) {
                    // Escrita parcial: devolve os valores que já tinham sido trocados (melhor esforço).
                    for (done, orig) in specs[..i].iter().zip(&originals) {
                        let _ = write_opt(done.hive, &done.path, &done.name, orig.as_ref());
                    }
                    return Err(e);
                }
            }
            Ok(())
        },
    )
}

/// O valor salvo no backup ainda é o que o FreeBoost gravou? Backups antigos (sem `applied`): sim.
fn still_ours(b: &RegBackup) -> AppResult<bool> {
    let Some(applied) = &b.applied else {
        return Ok(true);
    };
    Ok(registry::read_value(b.hive, &b.path, &b.name)?.is_some_and(|cur| values_match(&cur, applied)))
}

/// Reverte: só mexe nos valores que ainda estão como o FreeBoost deixou (se o usuário mudou algum
/// depois, a escolha dele fica e o backup daquele valor é descartado). Restaura o original salvo;
/// sem backup, usa o padrão do Windows da spec em `TurnOff` e não mexe em `RestoreOriginal`.
/// Em `TurnOff`, se o tweak continuar "aplicado"
/// (original == aplicado), grava os padrões.
pub fn revert(
    id: &str,
    specs: &[RegSpec],
    store: &mut BackupStore,
    backup_path: &Path,
    mode: RevertMode,
) -> AppResult<()> {
    let backup = store.get(id).cloned().unwrap_or_default();
    // Validar a entrada inteira antes da primeira escrita, inclusive valores já alterados pelo usuário.
    let mut inactive = Vec::new();
    for b in &backup.registry {
        if !specs.iter().any(|s| s.matches_destination(b)) {
            if !super::catalog::allows_inactive(id, b) {
                return Err(super::invalid_backup());
            }
            inactive.push(b);
        }
    }
    for s in specs {
        if !spec_matches(s, read(s)?.as_ref()) {
            continue; // mudou depois (ou nunca foi aplicado): fica como está
        }
        let target = match (backup.find_reg(s.hive, &s.path, &s.name), mode) {
            (Some(b), _) => b.original.clone(),
            // "Reverter tudo" devolve só o que o FreeBoost salvou: valor fora do backup (ex.: opcional
            // que já estava aplicado antes) fica como está, sem gravar o padrão do Windows.
            (None, RevertMode::RestoreOriginal) => continue,
            (None, RevertMode::TurnOff) => s.default.clone(),
        };
        write_opt(s.hive, &s.path, &s.name, target.as_ref())?;
    }
    for b in inactive {
        if still_ours(b)? {
            write_opt(b.hive, &b.path, &b.name, b.original.as_ref())?;
        }
    }
    if mode == RevertMode::TurnOff && specs_applied(specs) == Some(true) {
        for s in specs.iter().filter(|s| !s.optional) {
            write_opt(s.hive, &s.path, &s.name, s.default.as_ref())?;
        }
    }
    store.remove(id);
    store.save(backup_path)
}

// ---------------------------------------------------------------------------
// String "chave=valor;" do DirectX (UserGpuPreferences\DirectXUserGlobalSettings)
// ---------------------------------------------------------------------------

/// Lê uma chave de uma string `"A=1;B=0;"`.
pub fn dx_get(settings: &str, key: &str) -> Option<String> {
    settings
        .split(';')
        .filter_map(|part| part.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim().to_string())
}

/// Define (`Some`) ou remove (`None`) uma chave, preservando as outras entradas e a ordem.
pub fn dx_set(settings: &str, key: &str, value: Option<&str>) -> String {
    let mut out = String::new();
    let mut done = false;
    for part in settings.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let is_key = part
            .split_once('=')
            .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key));
        if is_key {
            if let (Some(v), false) = (value, done) {
                out.push_str(&format!("{key}={v};"));
                done = true;
            }
        } else {
            out.push_str(part);
            out.push(';');
        }
    }
    if let (Some(v), false) = (value, done) {
        out.push_str(&format!("{key}={v};"));
    }
    out
}

/// Chave descartável `HKCU\Software\FreeBoostTest\<único>` para testes de ponta a ponta.
/// É apagada no `Drop` (e a chave-mãe também, quando o último teste termina).
#[cfg(test)]
pub(crate) struct Sandbox {
    pub path: String,
}

#[cfg(test)]
impl Sandbox {
    pub fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = format!(
            r"{}\{tag}-{}-{nanos}",
            crate::safety::TEST_REGISTRY_SANDBOX,
            std::process::id()
        );
        crate::safety::ensure_test_registry_sandbox(Hive::Hkcu, &path).expect("sandbox");
        Self { path }
    }

    pub fn set(&self, name: &str, value: Option<RegData>) {
        write_opt(Hive::Hkcu, &self.path, name, value.as_ref()).unwrap();
    }

    pub fn get(&self, name: &str) -> Option<RegData> {
        registry::read_value(Hive::Hkcu, &self.path, name).unwrap()
    }

    pub fn dw(&self, name: &str, applied: u32, default: Option<u32>) -> RegSpec {
        dw(Hive::Hkcu, &self.path, name, applied, default)
    }
}

#[cfg(test)]
impl Drop for Sandbox {
    fn drop(&mut self) {
        if crate::safety::ensure_test_registry_sandbox(Hive::Hkcu, &self.path).is_ok() {
            let _ = registry::delete_key_tree(Hive::Hkcu, &self.path);
            // Só sai se estiver vazia (outros testes podem estar usando).
            let _ = Hive::Hkcu.root().delete_subkey(crate::safety::TEST_REGISTRY_SANDBOX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use crate::tweaks::backup::temp_file;

    #[test]
    fn writes_outside_the_sandbox_are_refused_in_tests() {
        // O texto do erro é da área `safety` (traduzido lá): aqui só importa que foi recusado.
        assert!(write_opt(Hive::Hkcu, r"Control Panel\Desktop", "MenuShowDelay", None).is_err());
        assert!(write_opt(Hive::Hklm, r"Software\FreeBoostTest\x", "A", Some(&RegData::Dword(1))).is_err());
    }

    #[test]
    fn apply_and_revert_absent_value() {
        let sb = Sandbox::new("absent");
        let bp = temp_file("regspec-absent");
        let mut store = BackupStore::default();
        let specs = vec![sb.dw("A", 1, Some(0))];

        apply("t", &specs, &mut store, &bp).unwrap();
        assert_eq!(sb.get("A"), Some(RegData::Dword(1)));
        let b = BackupStore::load(&bp).unwrap();
        let rb = b.get("t").unwrap().find_reg(Hive::Hkcu, &sb.path, "A").unwrap().clone();
        assert_eq!(rb.original, None);
        assert_eq!(rb.applied, Some(RegData::Dword(1)));
        assert_eq!(specs_applied(&specs), Some(true));

        revert("t", &specs, &mut store, &bp, RevertMode::TurnOff).unwrap();
        assert_eq!(sb.get("A"), None, "o valor não existia: volta a não existir");
        assert!(BackupStore::load(&bp).unwrap().get("t").is_none());
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn revert_keeps_values_the_user_changed_later() {
        let sb = Sandbox::new("stale");
        let bp = temp_file("regspec-stale");
        let mut store = BackupStore::default();
        let specs = vec![sb.dw("A", 1, Some(0)), sb.dw("B", 1, Some(0))];
        sb.set("A", Some(RegData::Dword(5)));
        sb.set("B", Some(RegData::Dword(6)));

        apply("t", &specs, &mut store, &bp).unwrap();
        // Depois do FreeBoost, o usuário mudou A por conta própria.
        sb.set("A", Some(RegData::Dword(7)));

        revert("t", &specs, &mut store, &bp, RevertMode::TurnOff).unwrap();
        assert_eq!(
            sb.get("A"),
            Some(RegData::Dword(7)),
            "backup desatualizado não sobrescreve"
        );
        assert_eq!(
            sb.get("B"),
            Some(RegData::Dword(6)),
            "o que continuava aplicado volta ao original"
        );
        assert!(store.get("t").is_none(), "backup descartado");
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn partial_write_is_rolled_back() {
        let sb = Sandbox::new("partial");
        let bp = temp_file("regspec-partial");
        let mut store = BackupStore::default();
        let specs = vec![sb.dw("A", 1, Some(0)), sb.dw("B", 1, Some(0))];
        sb.set("A", Some(RegData::Dword(3)));

        let res = apply_with("t", &specs, &mut store, &bp, |s| {
            if s.name == "B" {
                Err(AppError::Msg("falhou".into()))
            } else {
                write_opt(s.hive, &s.path, &s.name, Some(&s.applied))
            }
        });
        assert!(res.is_err());
        assert_eq!(
            sb.get("A"),
            Some(RegData::Dword(3)),
            "o que já tinha sido escrito volta"
        );
        assert_eq!(sb.get("B"), None);
        assert!(store.get("t").is_none());
        assert!(
            BackupStore::load(&bp).unwrap().get("t").is_none(),
            "sem entrada órfã no Reverter tudo"
        );
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn turn_off_vs_restore_original_when_original_was_applied() {
        for (mode, expected) in [
            (RevertMode::TurnOff, Some(RegData::Dword(0))),
            (RevertMode::RestoreOriginal, Some(RegData::Dword(1))),
        ] {
            let sb = Sandbox::new("same");
            let bp = temp_file("regspec-same");
            let mut store = BackupStore::default();
            // A já estava como o aplicado; só a opcional B faltava.
            let specs = vec![sb.dw("A", 1, Some(0)), sb.dw("B", 1, None).optional()];
            sb.set("A", Some(RegData::Dword(1)));

            apply("t", &specs, &mut store, &bp).unwrap();
            assert_eq!(sb.get("B"), Some(RegData::Dword(1)));
            revert("t", &specs, &mut store, &bp, mode).unwrap();
            assert_eq!(sb.get("A"), expected, "{mode:?}");
            assert_eq!(sb.get("B"), None, "{mode:?}");
            let _ = std::fs::remove_file(&bp);
        }
    }

    #[test]
    fn restore_original_skips_values_missing_from_backup() {
        for (mode, expected_b) in [
            (RevertMode::RestoreOriginal, Some(RegData::Dword(1))),
            (RevertMode::TurnOff, Some(RegData::Dword(0))),
        ] {
            let sb = Sandbox::new("nobackup");
            let bp = temp_file("regspec-nobackup");
            let mut store = BackupStore::default();
            let specs = vec![sb.dw("A", 1, Some(0)), sb.dw("B", 1, Some(0))];
            // Só A está no backup (ex.: B entrou no catálogo depois de o tweak ser aplicado).
            store.entry("t").record_reg_applied(
                Hive::Hkcu,
                &sb.path,
                "A",
                Some(RegData::Dword(3)),
                Some(RegData::Dword(1)),
            );
            sb.set("A", Some(RegData::Dword(1)));
            sb.set("B", Some(RegData::Dword(1)));

            revert("t", &specs, &mut store, &bp, mode).unwrap();
            assert_eq!(sb.get("A"), Some(RegData::Dword(3)), "{mode:?}");
            assert_eq!(
                sb.get("B"),
                expected_b,
                "{mode:?}: sem backup, Reverter tudo não grava o padrão"
            );
            let _ = std::fs::remove_file(&bp);
        }
    }

    #[test]
    fn unsupported_value_type_blocks_apply() {
        use winreg::enums::REG_BINARY;
        let sb = Sandbox::new("binary");
        let bp = temp_file("regspec-binary");
        let mut store = BackupStore::default();
        let (key, _) = Hive::Hkcu.root().create_subkey(&sb.path).unwrap();
        let raw = winreg::RegValue {
            bytes: vec![1u8, 2, 3].into(),
            vtype: REG_BINARY,
        };
        key.set_raw_value("A", &raw).unwrap();
        // Leitura de estado continua tratando como "sem valor"...
        assert_eq!(sb.get("A"), None);
        // ...mas aplicar recusa: o backup guardaria "não existia" e o reverter apagaria o valor.
        // O texto do erro vem de `util::registry` (área `system`): aqui só importa a recusa.
        assert!(apply("t", &[sb.dw("A", 1, Some(0))], &mut store, &bp).is_err());
        assert_eq!(key.get_raw_value("A").unwrap().vtype, REG_BINARY, "valor intacto");
        assert!(store.get("t").is_none());
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn unlisted_backup_values_block_the_entire_revert() {
        let sb = Sandbox::new("unlisted");
        let bp = temp_file("regspec-unlisted");
        let mut store = BackupStore::default();
        let specs = vec![sb.dw("A", 1, Some(0))];
        apply("t", &specs, &mut store, &bp).unwrap();
        // C ainda como o FreeBoost deixou, D mudado depois. Nenhum dos dois pertence ao tweak.
        let e = store.entry("t");
        e.record_reg_applied(
            Hive::Hkcu,
            &sb.path,
            "C",
            Some(RegData::Dword(3)),
            Some(RegData::Dword(1)),
        );
        e.record_reg_applied(Hive::Hkcu, &sb.path, "D", None, Some(RegData::Dword(1)));
        sb.set("C", Some(RegData::Dword(1)));
        sb.set("D", Some(RegData::Dword(9)));

        assert!(revert("t", &specs, &mut store, &bp, RevertMode::RestoreOriginal).is_err());
        assert!(store.get("t").is_some());
        assert_eq!(sb.get("A"), Some(RegData::Dword(1)));
        assert_eq!(sb.get("C"), Some(RegData::Dword(1)));
        assert_eq!(sb.get("D"), Some(RegData::Dword(9)));
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn inactive_destinations_are_specific_to_the_tweak() {
        let base = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
        let guid = "{12345678-1234-1234-1234-123456789abc}";
        let path = format!(r"{base}\{guid}");
        let valid = RegBackup {
            hive: Hive::Hklm,
            path: path.clone(),
            name: "TCPNoDelay".into(),
            original: None,
            applied: None,
        };
        let allows = |b: &RegBackup| super::super::catalog::allows_inactive("network-optimization", b);
        assert!(allows(&valid));
        assert!(allows(&RegBackup {
            name: "tcpackfrequency".into(),
            ..valid.clone()
        }));
        assert!(!super::super::catalog::allows_inactive("game-mode", &valid));
        assert!(!allows(&RegBackup {
            hive: Hive::Hkcu,
            ..valid.clone()
        }));
        assert!(!allows(&RegBackup {
            name: "Other".into(),
            ..valid.clone()
        }));
        for path in [
            format!(r"{base}\bad"),
            format!(r"{path}\Sub"),
            format!(r"Other\{guid}"),
            format!("{path}\0"),
        ] {
            assert!(!allows(&RegBackup { path, ..valid.clone() }));
        }
    }

    #[test]
    fn inactive_backup_respects_later_changes() {
        let sb = Sandbox::new("orphan");
        let mut store = BackupStore::default();
        let e = store.entry("old-tweak");
        e.record_reg_applied(
            Hive::Hkcu,
            &sb.path,
            "A",
            Some(RegData::Dword(2)),
            Some(RegData::Dword(1)),
        );
        e.record_reg_applied(
            Hive::Hkcu,
            &sb.path,
            "B",
            Some(RegData::Dword(2)),
            Some(RegData::Dword(1)),
        );
        sb.set("A", Some(RegData::Dword(1)));
        sb.set("B", Some(RegData::Dword(8)));
        assert!(still_ours(&e.registry[0]).unwrap());
        assert!(!still_ours(&e.registry[1]).unwrap());
    }

    #[test]
    fn tolerant_matching() {
        assert!(values_match(&RegData::Sz("0".into()), &RegData::Dword(0)));
        assert!(values_match(&RegData::Dword(0), &RegData::Sz("0".into())));
        assert!(values_match(&RegData::Sz(" 400 ".into()), &RegData::Sz("400".into())));
        assert!(values_match(&RegData::Sz("high".into()), &RegData::Sz("High".into())));
        assert!(values_match(&RegData::Dword(0xffff_ffff), &RegData::Dword(u32::MAX)));
        assert!(values_match(&RegData::Qword(38), &RegData::Dword(0x26)));
        assert!(values_match(&RegData::Sz("0x26".into()), &RegData::Dword(38)));
        assert!(!values_match(&RegData::Sz("400".into()), &RegData::Dword(0)));
        assert!(!values_match(&RegData::Sz("Allow".into()), &RegData::Sz("Deny".into())));
        assert!(!values_match(&RegData::Sz("".into()), &RegData::Dword(0)));
    }

    #[test]
    fn absent_handling() {
        let s = dw(Hive::Hkcu, r"Software\X", "A", 1, Some(0));
        assert!(!spec_matches(&s, None));
        assert!(spec_matches(&s, Some(&RegData::Dword(1))));
        let s = s.absent_is_applied();
        assert!(spec_matches(&s, None));
        assert!(!spec_matches(&s, Some(&RegData::Dword(0))));
    }

    #[test]
    fn dx_merge() {
        let base = "VRROptimizeEnable=0;AutoHDREnable=1;";
        assert_eq!(dx_get(base, "SwapEffectUpgradeEnable"), None);
        assert_eq!(dx_get(base, "autohdrenable").as_deref(), Some("1"));

        let on = dx_set(base, "SwapEffectUpgradeEnable", Some("1"));
        assert_eq!(on, "VRROptimizeEnable=0;AutoHDREnable=1;SwapEffectUpgradeEnable=1;");
        assert_eq!(dx_get(&on, "SwapEffectUpgradeEnable").as_deref(), Some("1"));

        let off = dx_set(&on, "SwapEffectUpgradeEnable", Some("0"));
        assert_eq!(off, "VRROptimizeEnable=0;AutoHDREnable=1;SwapEffectUpgradeEnable=0;");

        let removed = dx_set(&on, "SwapEffectUpgradeEnable", None);
        assert_eq!(removed, base);

        assert_eq!(
            dx_set("", "SwapEffectUpgradeEnable", Some("1")),
            "SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            dx_set("SwapEffectUpgradeEnable=0", "SwapEffectUpgradeEnable", Some("1")),
            "SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(dx_set("A=1;;B=2", "C", None), "A=1;B=2;");
        // Chave duplicada vira uma só.
        assert_eq!(dx_set("K=0;K=0;X=1;", "K", Some("1")), "K=1;X=1;");
    }
}
