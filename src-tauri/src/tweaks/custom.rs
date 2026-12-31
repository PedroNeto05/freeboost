//! Toggles que não são só "escrever valores de registro": plano de energia, serviços,
//! hibernação, Defender, string do DirectX e menu de contexto clássico.
//!
//! `check` lê o estado REAL do sistema (registro), sem abrir processos, para o `list_tweaks`
//! ser rápido.

use std::path::Path;

use rust_i18n::t;

use crate::error::{AppError, AppResult};
use crate::util::registry::{self, Hive, RegData};
use crate::util::{run_cmd, run_powershell};

use super::backup::{BackupStore, TweakBackup};
use super::catalog::Custom;
use super::regspec::{RevertMode, dx_get, dx_set, write_opt};

pub fn check(c: Custom) -> Option<bool> {
    match c {
        Custom::WindowedOpt => windowed_check(),
        Custom::UltimatePower => power_check(),
        Custom::ServicesManual => services_check(),
        Custom::Hibernation => hibernation_check(),
        Custom::DefenderRealtime => defender_check(),
        Custom::ClassicContextMenu => context_menu_check(),
        Custom::CoreIsolation => core_isolation_check(),
    }
}

pub fn apply(c: Custom, id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    match c {
        Custom::WindowedOpt => windowed_apply(id, store, bp),
        Custom::UltimatePower => power_apply(id, store, bp),
        Custom::ServicesManual => services_apply(id, store, bp),
        Custom::Hibernation => store.guarded(
            id,
            bp,
            |_| {},
            || run_cmd("powercfg.exe", &["/hibernate", "off"]).map(|_| ()),
        ),
        Custom::DefenderRealtime => defender_apply(id, store, bp),
        Custom::ClassicContextMenu => context_menu_apply(id, store, bp),
        Custom::CoreIsolation => core_isolation_apply(id, store, bp),
    }
}

/// Desliga. `Ok(Some(texto))` = falta o usuário concluir (ex.: religar o HVCI na tela da Microsoft);
/// nesse caso o backup fica, porque o tweak continua aplicado.
pub fn revert(c: Custom, id: &str, store: &mut BackupStore, bp: &Path, mode: RevertMode) -> AppResult<Option<String>> {
    match c {
        Custom::WindowedOpt => windowed_revert(id, store, mode)?,
        Custom::UltimatePower => power_revert(id, store)?,
        Custom::ServicesManual => services_revert(id, store)?,
        // Só desfaz o que continua aplicado: se o usuário já religou por conta própria, o backup é
        // só descartado. Estado desconhecido (`None`) tenta religar mesmo assim (o lado seguro).
        Custom::Hibernation => {
            if hibernation_check() != Some(false) {
                run_cmd("powercfg.exe", &["/hibernate", "on"])?;
            }
        }
        Custom::DefenderRealtime => {
            if defender_check() != Some(false) {
                defender_set(false)?;
            }
        }
        Custom::ClassicContextMenu => context_menu_revert(id, store)?,
        Custom::CoreIsolation => {
            if let Some(pending) = core_isolation_revert() {
                return Ok(Some(pending));
            }
        }
    }
    store.remove(id);
    store.save(bp)?;
    Ok(None)
}

// ---------------------------------------------------------------------------
// Otimização para jogos em janela (DirectX)
// ---------------------------------------------------------------------------

const DX_PATH: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
const DX_VALUE: &str = "DirectXUserGlobalSettings";
const DX_KEY: &str = "SwapEffectUpgradeEnable";

fn dx_current() -> AppResult<Option<String>> {
    Ok(match registry::read_value(Hive::Hkcu, DX_PATH, DX_VALUE)? {
        Some(RegData::Sz(s)) | Some(RegData::ExpandSz(s)) => Some(s),
        _ => None,
    })
}

fn windowed_check() -> Option<bool> {
    let cur = dx_current().ok()?.unwrap_or_default();
    Some(dx_get(&cur, DX_KEY).is_some_and(|v| v.trim() == "1"))
}

fn windowed_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    // Guarda só a chave SwapEffectUpgradeEnable de antes ("SwapEffectUpgradeEnable=0;" ou "" se não
    // existia): as outras preferências do DirectX (Auto HDR, VRR...) não são do FreeBoost.
    // Valor num tipo não suportado: erro antes de gravar por cima (não daria para devolvê-lo).
    registry::read_original(Hive::Hkcu, DX_PATH, DX_VALUE)?;
    let old_key = dx_current()?.and_then(|s| dx_get(&s, DX_KEY));
    let saved = RegData::Sz(dx_set("", DX_KEY, old_key.as_deref()));
    store.guarded(
        id,
        bp,
        |e| e.record_reg(Hive::Hkcu, DX_PATH, DX_VALUE, Some(saved)),
        || {
            let cur = dx_current()?.unwrap_or_default();
            let new = dx_set(&cur, DX_KEY, Some("1"));
            registry::write_value(Hive::Hkcu, DX_PATH, DX_VALUE, &RegData::Sz(new))
        },
    )
}

/// String nova ao desligar, mexendo só em SwapEffectUpgradeEnable. `None` = nada a gravar (o usuário
/// já desligou por conta própria, ou "Reverter tudo" e a chave já estava ligada antes do FreeBoost).
/// `backup`: o que foi salvo ao ligar — só a chave (formato atual) ou a string inteira (backups antigos).
pub fn windowed_reverted(current: &str, backup: Option<&str>, mode: RevertMode) -> Option<String> {
    if dx_get(current, DX_KEY).as_deref() != Some("1") {
        return None;
    }
    let old = backup.and_then(|b| dx_get(b, DX_KEY));
    let value = match (old.as_deref(), mode) {
        (Some(v), _) if v != "1" => Some(v.to_string()),
        (_, RevertMode::TurnOff) => Some("0".to_string()),
        (Some(_), RevertMode::RestoreOriginal) => return None, // já era ligado antes
        (None, RevertMode::RestoreOriginal) => None,           // não existia: remove só a chave
    };
    Some(dx_set(current, DX_KEY, value.as_deref()))
}

fn windowed_revert(id: &str, store: &BackupStore, mode: RevertMode) -> AppResult<()> {
    let backup = store
        .get(id)
        .and_then(|e| e.find_reg(Hive::Hkcu, DX_PATH, DX_VALUE))
        .and_then(|b| match &b.original {
            Some(RegData::Sz(s)) | Some(RegData::ExpandSz(s)) => Some(s.clone()),
            _ => None,
        });
    let cur = dx_current()?.unwrap_or_default();
    if let Some(new) = windowed_reverted(&cur, backup.as_deref(), mode) {
        let value = (!new.is_empty()).then_some(RegData::Sz(new));
        write_opt(Hive::Hkcu, DX_PATH, DX_VALUE, value.as_ref())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Plano de energia Desempenho Máximo (Ultimate Performance)
// ---------------------------------------------------------------------------

pub const ULTIMATE_GUID: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
pub const BALANCED_GUID: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const SCHEMES_PATH: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

/// Procura o primeiro GUID (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`) num texto.
pub fn find_guid(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if b.len() < 36 {
        return None;
    }
    (0..=b.len() - 36).find_map(|i| {
        let w = &b[i..i + 36];
        let ok = w.iter().enumerate().all(|(j, c)| match j {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        });
        ok.then(|| String::from_utf8_lossy(w).to_ascii_lowercase())
    })
}

/// Nome do plano indica Desempenho Máximo? Tolera nome indireto (`powrprof.dll,-19,...`),
/// inglês, PT-BR e acentuação corrompida pela codepage do console.
pub fn is_ultimate_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("ultimate performance")
        || n.contains("powrprof.dll,-19,")
        || (n.contains("desempenho m") && n.contains("ximo"))
}

fn scheme_name(guid: &str) -> Option<String> {
    match registry::read_value(Hive::Hklm, &format!(r"{SCHEMES_PATH}\{guid}"), "FriendlyName") {
        Ok(Some(RegData::Sz(s))) | Ok(Some(RegData::ExpandSz(s))) => Some(s),
        _ => None,
    }
}

fn is_ultimate_scheme(guid: &str) -> bool {
    guid.eq_ignore_ascii_case(ULTIMATE_GUID) || scheme_name(guid).is_some_and(|n| is_ultimate_name(&n))
}

/// GUID do plano ativo (registro; fallback `powercfg /getactivescheme`). Devolve também o nome
/// que o powercfg mostrou, quando usado.
fn active_scheme() -> Option<(String, Option<String>)> {
    if let Ok(Some(RegData::Sz(s))) = registry::read_value(Hive::Hklm, SCHEMES_PATH, "ActivePowerScheme")
        && let Some(g) = find_guid(&s)
    {
        return Some((g, None));
    }
    let out = run_cmd("powercfg.exe", &["/getactivescheme"]).ok()?;
    let guid = find_guid(&out)?;
    let name = out
        .split_once('(')
        .map(|(_, r)| r.trim_end().trim_end_matches(')').to_string());
    Some((guid, name))
}

fn power_check() -> Option<bool> {
    let (guid, name) = active_scheme()?;
    Some(active_is_ultimate(&guid, name.as_deref()))
}

fn active_is_ultimate(guid: &str, name: Option<&str>) -> bool {
    is_ultimate_scheme(guid) || name.is_some_and(is_ultimate_name)
}

/// Um plano listado pelo `powercfg /list` (os que o usuário vê em Opções de Energia).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedScheme {
    pub guid: String,
    pub name: Option<String>,
    pub active: bool,
}

/// Lê a saída do `powercfg /list` (pt-BR: "GUID do Esquema de Energia: <guid>  (Nome) *";
/// inglês: "Power Scheme GUID: <guid>  (Name) *"). GUIDs repetidos (o Windows às vezes lista o mesmo
/// plano duas vezes) viram um só; o `*` marca o ativo.
pub fn parse_scheme_list(out: &str) -> Vec<ListedScheme> {
    let mut schemes: Vec<ListedScheme> = Vec::new();
    for line in out.lines() {
        let Some(guid) = find_guid(line) else { continue };
        let line = line.trim_end();
        let active = line.ends_with('*');
        let name = line
            .split_once('(')
            .and_then(|(_, rest)| rest.rsplit_once(')'))
            .map(|(n, _)| n.trim().to_string())
            .filter(|n| !n.is_empty());
        match schemes.iter_mut().find(|s| s.guid == guid) {
            Some(s) => s.active |= active,
            None => schemes.push(ListedScheme { guid, name, active }),
        }
    }
    schemes
}

/// Planos visíveis (`powercfg /list`). Nunca inclui o modelo oculto do Desempenho Máximo
/// (`ULTIMATE_GUID`): ele existe no registro, mas não aparece para o usuário e não deve ser ativado.
fn list_schemes() -> Vec<ListedScheme> {
    run_cmd("powercfg.exe", &["/list"])
        .map(|out| parse_scheme_list(&out))
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.guid.eq_ignore_ascii_case(ULTIMATE_GUID))
        .collect()
}

/// Plano Desempenho Máximo já visível para ativar (pelo nome listado ou pelo `FriendlyName` do
/// registro). `None` = precisa duplicar o modelo.
pub fn pick_ultimate(schemes: &[ListedScheme], registry_says_ultimate: impl Fn(&str) -> bool) -> Option<String> {
    schemes
        .iter()
        .filter(|s| !s.guid.eq_ignore_ascii_case(ULTIMATE_GUID))
        .find(|s| s.name.as_deref().is_some_and(is_ultimate_name) || registry_says_ultimate(&s.guid))
        .map(|s| s.guid.clone())
}

fn power_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    let current = active_scheme();
    if current
        .as_ref()
        .is_some_and(|(guid, name)| active_is_ultimate(guid, name.as_deref()))
    {
        return Ok(());
    }
    let (target, create) = match pick_ultimate(&list_schemes(), is_ultimate_scheme) {
        Some(guid) => (guid, false),
        None => {
            let guid =
                windows::core::GUID::new().map_err(|_| AppError::Msg(t!("tweaks.power.createFailed").into_owned()))?;
            (format!("{guid:?}").to_ascii_lowercase(), true)
        }
    };
    let record = |entry: &mut TweakBackup| {
        if entry.power_scheme.is_none() {
            entry.power_scheme = current.map(|(guid, _)| guid);
        }
        entry.activated_scheme = Some(target.clone());
        if create && entry.created_scheme.is_none() {
            entry.created_scheme = Some(target.clone());
        }
    };
    store.guarded(id, bp, record, || {
        if create {
            run_cmd("powercfg.exe", &["-duplicatescheme", ULTIMATE_GUID, &target])
                .map_err(|_| AppError::Msg(t!("tweaks.power.ultimateUnavailable").into_owned()))?;
        }
        let res = run_cmd("powercfg.exe", &["-setactive", &target]).map(|_| ());
        if res.is_err() && create {
            // Não deixa para trás o plano que acabou de ser criado e nem chegou a ser usado.
            delete_inactive_scheme(&target);
        }
        res
    })
}

fn should_restore_power(entry: Option<&TweakBackup>, active: Option<&str>, still_ultimate: bool) -> bool {
    match entry {
        None => true,
        Some(entry) => match entry.activated_scheme.as_deref() {
            Some(applied) => active.is_some_and(|guid| guid.eq_ignore_ascii_case(applied)),
            None => still_ultimate,
        },
    }
}

fn can_delete_scheme(created: &str, active: Option<&str>) -> bool {
    active.is_some_and(|guid| !guid.eq_ignore_ascii_case(created))
}

fn delete_inactive_scheme(created: &str) {
    let active = active_scheme();
    if can_delete_scheme(created, active.as_ref().map(|(guid, _)| guid.as_str())) {
        let _ = run_cmd("powercfg.exe", &["-delete", created]);
    }
}

fn power_revert(id: &str, store: &BackupStore) -> AppResult<()> {
    let entry = store.get(id);
    let active = active_scheme();
    let still_ultimate = active
        .as_ref()
        .is_some_and(|(guid, name)| active_is_ultimate(guid, name.as_deref()));
    // O usuário trocou de plano depois do FreeBoost: a escolha dele fica (só o backup é descartado).
    if should_restore_power(entry, active.as_ref().map(|(guid, _)| guid.as_str()), still_ultimate) {
        let schemes = list_schemes();
        let saved = entry
            .and_then(|e| e.power_scheme.clone())
            .filter(|g| !is_ultimate_scheme(g) && schemes.iter().any(|s| s.guid.eq_ignore_ascii_case(g)));
        let target = saved.unwrap_or_else(|| BALANCED_GUID.to_string());
        run_cmd("powercfg.exe", &["-setactive", &target])?;
    }
    if let Some(created) = entry.and_then(|e| e.created_scheme.as_deref()) {
        delete_inactive_scheme(created);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Serviços para Manual (lista conservadora)
// ---------------------------------------------------------------------------

/// (serviço, tipo de inicialização padrão do Windows para `sc config start=`).
/// Nada aqui é dependência de anti-cheat, Steam, rede, áudio, input ou atualização.
pub const MANUAL_SERVICES: &[(&str, &str)] = &[
    ("DiagTrack", "auto"),          // Telemetria (Experiências do Usuário Conectado)
    ("dmwappushservice", "demand"), // Roteamento de mensagens WAP (telemetria)
    ("MapsBroker", "delayed-auto"), // Gerenciador de mapas baixados
    ("RetailDemo", "demand"),       // Modo de demonstração de loja
    ("Fax", "demand"),              // Fax
    ("TrkWks", "auto"),             // Cliente de rastreamento de links distribuídos
    ("PcaSvc", "auto"),             // Assistente de compatibilidade de programas
    ("WMPNetworkSvc", "demand"),    // Compartilhamento de rede do Windows Media Player
    ("XblAuthManager", "demand"),   // Xbox Live (autenticação)
    ("XblGameSave", "demand"),      // Xbox Live (salvamento na nuvem)
    ("XboxNetApiSvc", "demand"),    // Xbox Live (rede)
];

/// Lê (Start, DelayedAutostart) do registro. `None` se o serviço não existir.
fn service_start(name: &str) -> Option<(u32, bool)> {
    let path = format!(r"{}\{name}", registry::SERVICES);
    let start = match registry::read_value(Hive::Hklm, &path, "Start") {
        Ok(Some(RegData::Dword(v))) => v,
        _ => return None,
    };
    let delayed = matches!(
        registry::read_value(Hive::Hklm, &path, "DelayedAutostart"),
        Ok(Some(RegData::Dword(1)))
    );
    Some((start, delayed))
}

/// Converte o `Start` do registro para o argumento do `sc config start=`.
pub fn start_arg(start: u32, delayed: bool) -> &'static str {
    match start {
        0 => "boot",
        1 => "system",
        2 if delayed => "delayed-auto",
        2 => "auto",
        4 => "disabled",
        _ => "demand",
    }
}

fn sc_set_start(name: &str, arg: &str) -> AppResult<()> {
    crate::safety::ensure_service_allowed(name)?;
    run_cmd("sc.exe", &["config", name, "start=", arg]).map(|_| ())
}

fn services_check() -> Option<bool> {
    let mut any = false;
    for (name, _) in MANUAL_SERVICES {
        if let Some((start, _)) = service_start(name) {
            any = true;
            if start < 3 {
                return Some(false);
            }
        }
    }
    any.then_some(true)
}

fn services_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    // Checa a lista toda antes de mexer em qualquer coisa.
    for (name, _) in MANUAL_SERVICES {
        crate::safety::ensure_service_allowed(name)?;
    }
    let targets: Vec<(&str, u32, bool)> = MANUAL_SERVICES
        .iter()
        .filter_map(|(name, _)| service_start(name).map(|(s, d)| (*name, s, d)))
        .filter(|(_, start, _)| *start == 2) // só automáticos; manual/desativado ficam como estão
        .collect();
    let previous = store.get(id).cloned();
    let entry = store.entry(id);
    for (name, start, delayed) in &targets {
        entry.record_service(name, *start, *delayed);
    }
    store.save(bp)?;

    let mut failed = Vec::new();
    for (name, _, _) in &targets {
        if let Err(e) = sc_set_start(name, "demand") {
            failed.push(format!("{name} ({e})"));
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    if failed.len() == targets.len() {
        // Nenhum serviço mudou: não deixa entrada órfã no "Reverter tudo".
        store.restore_entry(id, previous, bp);
    }
    Err(AppError::Msg(
        t!("tweaks.services.changeFailed", items = failed.join(", ")).into_owned(),
    ))
}

/// Para onde voltar um serviço ao desligar (`None` = não mexe). Só os que continuam em Manual (como o
/// FreeBoost deixou): se o usuário mudou depois (ex.: desativou), a escolha dele fica. Com backup, só os
/// serviços salvos nele (os que o FreeBoost tirou do automático); os que já eram manuais antes ficam.
/// Sem backup (tweak aplicado fora do FreeBoost ou backup perdido), usa o padrão do Windows.
pub fn service_revert_target(
    name: &str,
    default: &'static str,
    current: (u32, bool),
    backup: Option<&super::backup::TweakBackup>,
) -> Option<&'static str> {
    if current.0 != 3 {
        return None;
    }
    let target = match backup {
        Some(b) => {
            let s = b.find_service(name)?;
            start_arg(s.start, s.delayed)
        }
        None => default,
    };
    (start_arg(current.0, current.1) != target).then_some(target)
}

fn services_revert(id: &str, store: &BackupStore) -> AppResult<()> {
    let backup = store.get(id);
    let mut failed = Vec::new();
    for (name, default) in MANUAL_SERVICES {
        let Some(current) = service_start(name) else {
            continue;
        };
        let Some(target) = service_revert_target(name, default, current, backup) else {
            continue;
        };
        if let Err(e) = sc_set_start(name, target) {
            failed.push(format!("{name} ({e})"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(AppError::Msg(
            t!("tweaks.services.restoreFailed", items = failed.join(", ")).into_owned(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Hibernação
// ---------------------------------------------------------------------------

fn hibernation_check() -> Option<bool> {
    match registry::read_value(
        Hive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power",
        "HibernateEnabled",
    ) {
        Ok(Some(v)) => Some(super::regspec::values_match(&v, &RegData::Dword(0))),
        Ok(None) => Some(false),
        Err(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Defender: proteção em tempo real
// ---------------------------------------------------------------------------

fn defender_check() -> Option<bool> {
    let paths = [
        r"SOFTWARE\Microsoft\Windows Defender\Real-Time Protection",
        r"SOFTWARE\Policies\Microsoft\Windows Defender\Real-Time Protection",
    ];
    let mut readable = false;
    for p in paths {
        match registry::read_value(Hive::Hklm, p, "DisableRealtimeMonitoring") {
            Ok(Some(v)) => {
                readable = true;
                if super::regspec::values_match(&v, &RegData::Dword(1)) {
                    return Some(true);
                }
            }
            Ok(None) => readable = true,
            Err(_) => {}
        }
    }
    readable.then_some(false)
}

fn defender_set(disable: bool) -> AppResult<()> {
    let flag = if disable { "$true" } else { "$false" };
    let script = format!(
        "$s = Get-MpComputerStatus; \
         if ({flag} -and $s.IsTamperProtected) {{ 'TAMPER'; exit }}; \
         Set-MpPreference -DisableRealtimeMonitoring {flag}; \
         Start-Sleep -Milliseconds 800; \
         if ((Get-MpPreference).DisableRealtimeMonitoring -eq {flag}) {{ 'OK' }} else {{ 'BLOCKED' }}"
    );
    let out = run_powershell(&script)
        .map_err(|e| AppError::Msg(t!("tweaks.defender.changeFailed", error = e).into_owned()))?;
    match out.trim() {
        "OK" => Ok(()),
        "TAMPER" => Err(AppError::Msg(t!("tweaks.defender.tamper").into_owned())),
        _ if disable => Err(AppError::Msg(
            t!("tweaks.defender.blocked", tamper = t!("tweaks.defender.tamper")).into_owned(),
        )),
        _ => Err(AppError::Msg(t!("tweaks.defender.notConfirmed").into_owned())),
    }
}

fn defender_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    store.guarded(id, bp, |_| {}, || defender_set(true))
}

// ---------------------------------------------------------------------------
// Menu de contexto clássico (Windows 11)
// ---------------------------------------------------------------------------

const CTX_CLSID: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CTX_INPROC: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";

fn context_menu_check() -> Option<bool> {
    context_menu_check_at(CTX_INPROC)
}

fn context_menu_check_at(inproc: &str) -> Option<bool> {
    match registry::read_value(Hive::Hkcu, inproc, "") {
        Ok(Some(RegData::Sz(s))) | Ok(Some(RegData::ExpandSz(s))) => Some(s.trim().is_empty()),
        Ok(_) => Some(false),
        Err(_) => None,
    }
}

fn context_menu_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    let original = registry::read_original(Hive::Hkcu, CTX_INPROC, "")?;
    store.guarded(
        id,
        bp,
        |e| e.record_reg(Hive::Hkcu, CTX_INPROC, "", original),
        || registry::write_value(Hive::Hkcu, CTX_INPROC, "", &RegData::Sz(String::new())),
    )
}

fn context_menu_revert(id: &str, store: &BackupStore) -> AppResult<()> {
    context_menu_revert_at(id, store, CTX_CLSID, CTX_INPROC)
}

fn context_menu_revert_at(id: &str, store: &BackupStore, clsid: &str, inproc: &str) -> AppResult<()> {
    if context_menu_check_at(inproc) != Some(true) {
        return Ok(()); // o usuário já desfez por conta própria: nada a restaurar
    }
    let original = store
        .get(id)
        .and_then(|e| e.find_reg(Hive::Hkcu, inproc, ""))
        .and_then(|b| b.original.clone());
    match original {
        Some(v) if !matches!(&v, RegData::Sz(s) if s.trim().is_empty()) => {
            registry::write_value(Hive::Hkcu, inproc, "", &v)
        }
        _ => {
            registry::delete_value(Hive::Hkcu, inproc, "")?;
            registry::delete_empty_key(Hive::Hkcu, inproc)?;
            registry::delete_empty_key(Hive::Hkcu, clsid)
        }
    }
}

// ---------------------------------------------------------------------------
// Isolamento do Núcleo (Integridade de Memória / HVCI)
// ---------------------------------------------------------------------------

/// O tweak ("HVCI desligado") está aplicado? `Enabled=1` = ligado; outro valor = desligado.
/// Sem o valor, o Windows trata como desligado — a não ser que o HVCI esteja rodando (ligado por
/// política de grupo ou pelo fabricante, sem passar por essa chave).
pub fn core_isolation_off(enabled: Option<&RegData>, running: Option<bool>) -> bool {
    match enabled {
        Some(v) => !super::regspec::values_match(v, &RegData::Dword(1)),
        None => running != Some(true),
    }
}

fn core_isolation_check() -> Option<bool> {
    let enabled = registry::read_value(Hive::Hklm, crate::anticheat::HVCI_KEY, "Enabled").ok()?;
    Some(core_isolation_off(enabled.as_ref(), crate::anticheat::hvci_running()))
}

fn core_isolation_apply(id: &str, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    // Defesa extra além do `lock_reason`: com o cliente da FACEIT ou o FACEIT AC no PC, nunca desliga o HVCI.
    if let Some(reason) = crate::anticheat::detect().core_isolation_lock() {
        return Err(AppError::Msg(reason));
    }
    let key = crate::anticheat::HVCI_KEY;
    let original = registry::read_original(Hive::Hklm, key, "Enabled")?;
    store.guarded(
        id,
        bp,
        |e| e.record_reg_applied(Hive::Hklm, key, "Enabled", original, Some(RegData::Dword(0))),
        || registry::write_value(Hive::Hklm, key, "Enabled", &RegData::Dword(0)),
    )
}

/// Religar o HVCI fica com a tela da Microsoft, que verifica drivers incompatíveis antes (gravar
/// `Enabled=1` direto pode deixar um driver incompatível bloqueado ou impedir o boot). O FreeBoost
/// nunca grava nada aqui ao desligar: só abre a tela. `None` = já está ligado, nada a fazer.
fn core_isolation_revert() -> Option<String> {
    if core_isolation_check() == Some(false) {
        return None;
    }
    let key = match crate::anticheat::open_core_isolation() {
        Ok(()) => "tweaks.hvci.reenableOpened",
        Err(_) => "tweaks.hvci.reenableManual",
    };
    Some(t!(key).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_revert_keeps_a_different_ultimate_plan() {
        let activated = "c9ec96e2-b586-4ff9-a01c-7d10213ea808";
        let other = "3ae4ac89-2e35-49a4-bb73-853361563e51";
        let legacy: TweakBackup =
            serde_json::from_str(r#"{"power_scheme":"381b4222-f694-41f0-9685-ff5bb260df2e"}"#).unwrap();
        assert!(should_restore_power(Some(&legacy), Some(other), true));
        assert!(!should_restore_power(Some(&legacy), Some(BALANCED_GUID), false));
        let backup = TweakBackup {
            activated_scheme: Some(activated.into()),
            ..legacy
        };
        assert!(!should_restore_power(Some(&backup), Some(other), true));
        assert!(should_restore_power(
            Some(&backup),
            Some(&activated.to_uppercase()),
            false
        ));
        assert!(!should_restore_power(Some(&backup), None, false));
        assert_eq!(
            serde_json::from_str::<TweakBackup>(&serde_json::to_string(&backup).unwrap()).unwrap(),
            backup
        );
        assert!(!can_delete_scheme(activated, Some(&activated.to_uppercase())));
        assert!(!can_delete_scheme(activated, None));
        assert!(can_delete_scheme(activated, Some(other)));
    }

    #[test]
    fn context_menu_revert_preserves_existing_key_contents() {
        let sandbox = super::super::regspec::Sandbox::new("context-menu");
        let clsid = format!(r"{}\CLSID", sandbox.path);
        let inproc = format!(r"{clsid}\InprocServer32");
        let child = format!(r"{inproc}\Other");
        let sibling = format!(r"{clsid}\Other");
        for path in [&clsid, &inproc, &child, &sibling] {
            registry::write_value(Hive::Hkcu, path, "Keep", &RegData::Dword(7)).unwrap();
        }
        let id = "context_menu";
        let mut store = BackupStore::default();
        store.entry(id).record_reg(Hive::Hkcu, &inproc, "", None);
        registry::write_value(Hive::Hkcu, &inproc, "", &RegData::Sz(String::new())).unwrap();
        assert_eq!(context_menu_check_at(&inproc), Some(true));
        context_menu_revert_at(id, &store, &clsid, &inproc).unwrap();
        assert_eq!(registry::read_value(Hive::Hkcu, &inproc, "").unwrap(), None);
        assert_eq!(context_menu_check_at(&inproc), Some(false));
        for path in [&clsid, &inproc, &child, &sibling] {
            assert_eq!(
                registry::read_value(Hive::Hkcu, path, "Keep").unwrap(),
                Some(RegData::Dword(7))
            );
        }

        registry::delete_key_tree(Hive::Hkcu, &child).unwrap();
        registry::delete_value(Hive::Hkcu, &inproc, "Keep").unwrap();
        registry::write_value(Hive::Hkcu, &inproc, "", &RegData::Sz(String::new())).unwrap();
        context_menu_revert_at(id, &store, &clsid, &inproc).unwrap();
        assert!(!registry::key_exists(Hive::Hkcu, &inproc));
        assert!(registry::key_exists(Hive::Hkcu, &clsid));

        registry::delete_key_tree(Hive::Hkcu, &sibling).unwrap();
        registry::delete_value(Hive::Hkcu, &clsid, "Keep").unwrap();
        registry::write_value(Hive::Hkcu, &inproc, "", &RegData::Sz(String::new())).unwrap();
        context_menu_revert_at(id, &store, &clsid, &inproc).unwrap();
        assert!(!registry::key_exists(Hive::Hkcu, &clsid));

        registry::write_value(Hive::Hkcu, &inproc, "", &RegData::Sz(String::new())).unwrap();
        registry::delete_value(Hive::Hkcu, &inproc, "").unwrap();
        assert!(registry::key_exists(Hive::Hkcu, &inproc));
        assert_eq!(context_menu_check_at(&inproc), Some(false));
    }

    #[test]
    fn core_isolation_state() {
        // Enabled=1: HVCI ligado (tweak não aplicado), rodando ou não (pode estar esperando reinício).
        assert!(!core_isolation_off(Some(&RegData::Dword(1)), Some(false)));
        assert!(!core_isolation_off(Some(&RegData::Dword(1)), None));
        // Enabled=0: desligado, mesmo que ainda esteja rodando até reiniciar.
        assert!(core_isolation_off(Some(&RegData::Dword(0)), Some(true)));
        // Sem o valor: desligado (o caso que antes aparecia como "não aplicado")...
        assert!(core_isolation_off(None, Some(false)));
        assert!(core_isolation_off(None, None));
        // ...a não ser que o HVCI esteja rodando por outro caminho (política de grupo).
        assert!(!core_isolation_off(None, Some(true)));
    }

    #[test]
    fn windowed_revert_touches_only_its_key() {
        let cur = "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;AutoHDREnable=1;";
        // Backup novo (só a chave) e antigo (string inteira de antes, com outras preferências velhas).
        for backup in [
            "SwapEffectUpgradeEnable=0;",
            "VRROptimizeEnable=1;SwapEffectUpgradeEnable=0;",
        ] {
            assert_eq!(
                windowed_reverted(cur, Some(backup), RevertMode::TurnOff).as_deref(),
                Some("VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;AutoHDREnable=1;"),
                "{backup}"
            );
        }
        // A chave não existia antes: "Reverter tudo" remove só ela; desligar grava 0.
        for backup in [Some(""), Some("AutoHDREnable=0;"), None] {
            assert_eq!(
                windowed_reverted(cur, backup, RevertMode::RestoreOriginal).as_deref(),
                Some("VRROptimizeEnable=0;AutoHDREnable=1;"),
                "{backup:?}"
            );
            assert_eq!(
                windowed_reverted(cur, backup, RevertMode::TurnOff).as_deref(),
                Some("VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;AutoHDREnable=1;")
            );
        }
        // Já era ligada antes do FreeBoost: "Reverter tudo" não mexe; desligar grava 0.
        let was_on = Some("SwapEffectUpgradeEnable=1;");
        assert_eq!(windowed_reverted(cur, was_on, RevertMode::RestoreOriginal), None);
        assert!(windowed_reverted(cur, was_on, RevertMode::TurnOff).is_some());
        // O usuário já desligou por conta própria: nada a gravar (o backup é só descartado).
        let off = "AutoHDREnable=1;SwapEffectUpgradeEnable=0;";
        assert_eq!(
            windowed_reverted(off, Some("SwapEffectUpgradeEnable=0;"), RevertMode::TurnOff),
            None
        );
        assert_eq!(windowed_reverted("", None, RevertMode::TurnOff), None);
    }

    #[test]
    fn guid_parsing() {
        let out = "GUID do Esquema de Energia: c9ec96e2-b586-4ff9-a01c-7d10213ea808  (Desempenho M\u{fffd}ximo)";
        assert_eq!(find_guid(out).as_deref(), Some("c9ec96e2-b586-4ff9-a01c-7d10213ea808"));
        assert_eq!(
            find_guid("{E9A42B02-D5DF-448D-AA00-03F14749EB61}").as_deref(),
            Some(ULTIMATE_GUID)
        );
        assert_eq!(find_guid("sem guid aqui"), None);
        assert_eq!(find_guid("e9a42b02-d5df-448d-aa00-03f14749eb6"), None);
    }

    #[test]
    fn ultimate_names() {
        assert!(is_ultimate_name(
            r"@%SystemRoot%\system32\powrprof.dll,-19,Ultimate Performance"
        ));
        assert!(is_ultimate_name("Desempenho Máximo"));
        assert!(is_ultimate_name("Desempenho M\u{fffd}ximo"));
        assert!(!is_ultimate_name(
            r"@%SystemRoot%\system32\powrprof.dll,-13,High performance"
        ));
        assert!(!is_ultimate_name(
            r"@%SystemRoot%\system32\powrprof.dll,-1403,Max Performance Overlay"
        ));
        assert!(!is_ultimate_name("Alto desempenho"));
    }

    #[test]
    fn start_args() {
        assert_eq!(start_arg(2, false), "auto");
        assert_eq!(start_arg(2, true), "delayed-auto");
        assert_eq!(start_arg(3, false), "demand");
        assert_eq!(start_arg(4, false), "disabled");
    }

    #[test]
    fn services_revert_only_what_the_backup_saved() {
        let mut b = super::super::backup::TweakBackup::default();
        b.record_service("DiagTrack", 2, false);
        b.record_service("MapsBroker", 2, true);
        let manual = (3, false);
        // Com backup: volta ao que estava salvo...
        assert_eq!(
            service_revert_target("DiagTrack", "auto", manual, Some(&b)),
            Some("auto")
        );
        assert_eq!(
            service_revert_target("MapsBroker", "delayed-auto", manual, Some(&b)),
            Some("delayed-auto")
        );
        // ...e os que já eram manuais antes do FreeBoost (fora do backup) ficam em Manual.
        assert_eq!(service_revert_target("PcaSvc", "auto", manual, Some(&b)), None);
        // Backup vazio (nada saiu do automático): nada a restaurar.
        let empty = super::super::backup::TweakBackup::default();
        assert_eq!(service_revert_target("DiagTrack", "auto", manual, Some(&empty)), None);
        // Sem backup: padrão do Windows.
        assert_eq!(service_revert_target("PcaSvc", "auto", manual, None), Some("auto"));
        assert_eq!(
            service_revert_target("Fax", "demand", manual, None),
            None,
            "já está no padrão"
        );
        // O usuário mudou depois (desativou ou voltou para automático): a escolha dele fica.
        assert_eq!(service_revert_target("DiagTrack", "auto", (4, false), Some(&b)), None);
        assert_eq!(service_revert_target("DiagTrack", "auto", (2, false), None), None);
    }

    #[test]
    fn scheme_list_parsing() {
        // Saída real (pt-BR, com acento corrompido pela codepage e o plano ativo listado duas vezes).
        let pt = "Esquemas de Energia Existentes (* Ativos)\r\n-----------------------------------\r\n\
                  GUID do Esquema de Energia: 381b4222-f694-41f0-9685-ff5bb260df2e  (Equilibrado)\r\n\
                  GUID do Esquema de Energia: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Alto desempenho)\r\n\
                  GUID do Esquema de Energia: c9ec96e2-b586-4ff9-a01c-7d10213ea808  (Desempenho M\u{fffd}ximo) *\r\n\
                  GUID do Esquema de Energia: c9ec96e2-b586-4ff9-a01c-7d10213ea808  (Desempenho M\u{fffd}ximo)\r\n";
        let list = parse_scheme_list(pt);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name.as_deref(), Some("Equilibrado"));
        assert!(!list[0].active);
        assert_eq!(list[2].guid, "c9ec96e2-b586-4ff9-a01c-7d10213ea808");
        assert!(list[2].active);
        assert_eq!(
            pick_ultimate(&list, |_| false).as_deref(),
            Some("c9ec96e2-b586-4ff9-a01c-7d10213ea808")
        );

        let en = "Existing Power Schemes (* Active)\n-----------------------------------\n\
                  Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\n\
                  Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\n\
                  Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (Power saver)\n";
        let list = parse_scheme_list(en);
        assert_eq!(list.len(), 3);
        assert!(list[0].active && list[0].name.as_deref() == Some("Balanced"));
        // Sem Desempenho Máximo visível: precisa duplicar o modelo.
        assert_eq!(pick_ultimate(&list, |_| false), None);
        // Nome personalizado, mas o FriendlyName do registro diz que é Desempenho Máximo.
        assert_eq!(
            pick_ultimate(&list, |g| g.starts_with("8c5e7fda")).as_deref(),
            Some("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
        );
    }

    #[test]
    fn hidden_ultimate_template_is_never_the_target() {
        let out = format!("Power Scheme GUID: {ULTIMATE_GUID}  (Ultimate Performance)\n");
        let list = parse_scheme_list(&out);
        assert_eq!(list.len(), 1);
        assert_eq!(pick_ultimate(&list, |_| true), None);
    }

    #[test]
    fn services_list_is_anticheat_safe() {
        for (name, default) in MANUAL_SERVICES {
            assert!(crate::safety::ensure_service_allowed(name).is_ok(), "{name}");
            assert!(["auto", "delayed-auto", "demand"].contains(default));
        }
    }
}
