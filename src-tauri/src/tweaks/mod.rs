//! Otimizações (tweaks persistentes) e ações (executar sempre que quiser).
//! Contrato público (tipos + comandos) NÃO deve mudar sem
//! atualizar `src/lib/types.ts` e `src/lib/api.ts`.
//!
//! - `catalog`: lista de tweaks (dados, textos pt-BR).
//! - `regspec`: tweaks declarativos de registro (comparação tolerante, aplicar/reverter).
//! - `custom`: toggles especiais (plano de energia, serviços, hibernação, Defender...).
//! - `actions`: ações de botão "Executar".
//! - `backup`: valores originais salvos em `%LOCALAPPDATA%\FreeBoost\tweak-backup.json`.
//!
//! O estado `applied` SEMPRE vem do sistema real; o backup só é usado para reverter.

mod actions;
pub(crate) use actions::purge_standby;
mod backup;
mod catalog;
mod conflicts;
mod custom;
mod gpu;
pub(crate) mod profiles;
mod regspec;
mod satisfied;

pub use conflicts::TweakConflict;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rust_i18n::t;
use serde::Serialize;
use tauri::ipc::Channel;

use crate::anticheat::AntiCheatStatus;
use crate::error::{AppError, AppResult};
use crate::progress::{Reporter, Update};
use crate::util::registry::{self, Hive, RegData};
use crate::util::{ActionResult, blocking, is_elevated, require_admin};

use backup::BackupStore;
use catalog::{Def, Imp, Post};
use regspec::RevertMode;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TweakCategory {
    Performance,
    Gaming,
    Privacy,
    Network,
    Appearance,
    General,
    Gpu,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TweakKind {
    /// Liga uma vez e deixa ligado (switch).
    Toggle,
    /// Executa na hora (botão "Executar"), pode repetir sempre.
    Action,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RiskLevel {
    Safe,
    Caution,
    Dangerous,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Explicação mais longa (popover de info): o que muda no sistema e por que ajuda.
    pub details: String,
    pub categories: Vec<TweakCategory>,
    pub kind: TweakKind,
    pub risk: RiskLevel,
    /// Aviso específico sobre anti-cheat (FACEIT/GC). `None` = seguro para anti-cheat.
    pub anticheat_warning: Option<String>,
    pub requires_restart: bool,
    pub requires_admin: bool,
    /// Destaque (estrela) na UI.
    pub recommended: bool,
    /// Estado atual (só para `Toggle`). `None` para ações ou estado desconhecido.
    /// Toggles "já feitos" (`already_done`) vêm como `Some(true)`.
    pub applied: Option<bool>,
    /// Não há o que fazer neste PC porque o resultado já existe (ex.: OneDrive não instalado).
    /// Vale para toggles e ações; a UI mostra como concluído e não deixa aplicar.
    pub already_done: Option<String>,
    /// Ligar este toggle está bloqueado neste PC (motivo em PT-BR). Desligar continua permitido.
    /// Ex.: "Desativar Isolamento do Núcleo" com o cliente da FACEIT (ou o FACEIT AC) instalado.
    pub locked: Option<String>,
    /// Programas/situações DESTE PC que podem ser afetados (vazio = nada detectado).
    pub conflicts: Vec<TweakConflict>,
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_tweaks() -> AppResult<Vec<TweakInfo>> {
    blocking(|| {
        let snap = conflicts::Snapshot::capture();
        let ctx = LockCtx::from_snapshot(&snap);
        Ok(catalog::catalog().iter().map(|d| to_info(d, &snap, &ctx)).collect())
    })
    .await
}

/// Liga/desliga um tweak `Toggle`. Devolve o `TweakInfo` atualizado.
#[tauri::command]
pub async fn set_tweak(id: String, enabled: bool) -> AppResult<TweakInfo> {
    blocking(move || set_tweak_blocking(&id, enabled)).await
}

/// Executa um tweak `Action`.
#[tauri::command]
pub async fn run_action(
    id: String,
    progress: Option<tauri::ipc::JavaScriptChannelId>,
    webview: tauri::Webview,
) -> AppResult<ActionResult> {
    let mut progress = Reporter::optional("run_action", progress, webview);
    blocking(move || run_action_blocking(&id, &mut progress)).await
}

fn run_action_blocking(id: &str, progress: &mut Reporter) -> AppResult<ActionResult> {
    let defs = catalog::catalog();
    let def = find(&defs, id)?;
    let Imp::Action(action) = def.imp else {
        return Err(AppError::Msg(t!("tweaks.notAnAction", name = def.name).into_owned()));
    };
    if def.requires_admin() {
        require_admin()?;
    }
    actions::run(action, progress)
}

// ---------------------------------------------------------------------------
// Perfis + aplicação em lote
// ---------------------------------------------------------------------------

pub use profiles::TweakProfile;

#[tauri::command]
pub async fn list_profiles() -> AppResult<Vec<TweakProfile>> {
    Ok(profiles::catalog())
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakChange {
    pub id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyFailure {
    pub id: String,
    pub name: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    /// Ids de toggles alterados com sucesso.
    pub applied: Vec<String>,
    /// Ids de ações executadas com sucesso.
    pub actions_run: Vec<String>,
    pub failed: Vec<ApplyFailure>,
    /// Algum item que mudou de verdade (ou ferramenta executada) pede reinício.
    pub restart_required: bool,
}

/// Resultado do "Reverter tudo" (mesmos campos de `ActionResult` + contagem e reinício).
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RevertAllReport {
    pub ok: bool,
    pub message: String,
    /// Quantas otimizações aplicadas pelo FreeBoost foram desfeitas (0 = não havia nada).
    pub reverted: usize,
    /// Alguma otimização desfeita só termina de valer depois de reiniciar.
    pub restart_required: bool,
    /// Quantas dependem de um passo do usuário (ex.: religar o HVCI na tela da Microsoft); explicado em message.
    pub pending: usize,
}

/// Aplica várias mudanças de uma vez (perfis). Nunca para no primeiro erro:
/// cada falha vai para `failed`. Toggles primeiro, depois ações.
#[tauri::command]
pub async fn apply_tweaks(
    changes: Vec<TweakChange>,
    actions: Vec<String>,
    progress: Channel<Update>,
) -> AppResult<ApplyReport> {
    blocking(move || {
        Ok(apply_with_progress(
            &changes,
            &actions,
            &mut Reporter::new("apply_tweaks", Some(progress)),
        ))
    })
    .await
}

/// Corpo de `apply_tweaks`, também usado pelo benchmark do CS2 (`cs2bench`) para aplicar o perfil.
pub(crate) fn apply_changes(changes: &[TweakChange], actions: &[String]) -> ApplyReport {
    apply_with_progress(changes, actions, &mut Reporter::new("apply_tweaks", None))
}

fn apply_with_progress(changes: &[TweakChange], actions: &[String], progress: &mut Reporter) -> ApplyReport {
    let defs = catalog::catalog();
    let name_of = |id: &str| {
        defs.iter()
            .find(|d| d.id == id)
            .map(|d| d.name.to_string())
            .unwrap_or_else(|| id.to_string())
    };
    let mut report = ApplyReport::default();
    let total = changes.len() + actions.len();
    for (done, change) in changes.iter().enumerate() {
        progress.items(done, total);
        match find(&defs, &change.id).and_then(|def| toggle(def, change.enabled).map(|t| (def, t))) {
            // Falta o usuário concluir (ex.: religar o HVCI na tela da Microsoft): não conta como aplicado;
            // a instrução vai em `failed` para aparecer na tela.
            Ok((
                def,
                Toggled {
                    pending: Some(note), ..
                },
            )) => report.failed.push(ApplyFailure {
                id: change.id.clone(),
                name: def.name.to_string(),
                error: note,
            }),
            Ok((def, t)) => {
                // Toggle que já estava como pedido não pede reinício.
                report.restart_required |= def.requires_restart && t.changed;
                report.applied.push(change.id.clone());
            }
            Err(e) => report.failed.push(ApplyFailure {
                id: change.id.clone(),
                name: name_of(&change.id),
                error: e.to_string(),
            }),
        }
    }
    for (done, id) in actions.iter().enumerate() {
        progress.items(changes.len() + done, total);
        match run_action_blocking(id, &mut Reporter::new("run_action", None)) {
            Ok(r) if r.ok => {
                report.restart_required |= r.restart_required || find(&defs, id).is_ok_and(|d| d.requires_restart);
                report.actions_run.push(id.clone());
            }
            Ok(r) => {
                report.restart_required |= r.restart_required;
                report.failed.push(ApplyFailure {
                    id: id.clone(),
                    name: name_of(id),
                    error: r.message,
                });
            }
            Err(e) => report.failed.push(ApplyFailure {
                id: id.clone(),
                name: name_of(id),
                error: e.to_string(),
            }),
        }
    }
    progress.items(total, total);
    report
}

/// Reverte todos os tweaks aplicados pelo FreeBoost para o valor original salvo, e os ajustes do driver AMD.
#[tauri::command]
pub async fn revert_all_tweaks(progress: Channel<Update>) -> AppResult<RevertAllReport> {
    blocking(move || {
        let mut progress = Reporter::new("revert_all_tweaks", Some(progress));
        progress.stage(1, 2, "tweaks");
        let report = revert_all_blocking(&mut progress)?;
        progress.stage(2, 2, "driver");
        Ok(with_driver_revert(report, crate::gpu_settings::revert_for_revert_all()))
    })
    .await
}

/// Junta o resultado do driver ao das otimizações (None = não havia backup do driver).
fn with_driver_revert(mut report: RevertAllReport, driver: Option<ActionResult>) -> RevertAllReport {
    let Some(driver) = driver else { return report };
    if report.ok && report.reverted == 0 && report.pending == 0 {
        report.message = driver.message;
    } else {
        report.message = format!("{} {}", report.message, driver.message);
    }
    report.reverted += usize::from(driver.ok);
    report.ok &= driver.ok;
    report
}

// ---------------------------------------------------------------------------
// Implementação
// ---------------------------------------------------------------------------

/// Serializa aplicar/reverter (o arquivo de backup é lido-modificado-escrito).
static LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn find<'a>(defs: &'a [Def], id: &str) -> AppResult<&'a Def> {
    defs.iter()
        .find(|d| d.id == id)
        .ok_or_else(|| AppError::NotFound(id.to_string()))
}

/// Estado real no sistema.
fn check(def: &Def) -> Option<bool> {
    match &def.imp {
        Imp::Reg(specs) => regspec::specs_applied(specs),
        Imp::Custom(c) => custom::check(*c),
        Imp::Action(_) => None,
    }
}

/// Risco e recomendação ajustados a este PC. Com Linux/macOS instalado (relógio da placa-mãe em UTC),
/// corrigir a hora deixa de ser "use com cuidado" e passa a ser recomendado.
fn adapted(def: &Def, snap: &conflicts::Snapshot) -> (RiskLevel, bool) {
    let utc_os = snap.dualboot.as_ref().is_some_and(|d| d.utc_clock);
    match def.id {
        "utc-time" | "sync-time" if utc_os => (RiskLevel::Safe, true),
        _ => (def.risk, def.recommended),
    }
}

/// O que decide se um tweak pode ser LIGADO neste PC (leituras baratas).
#[derive(Debug, Clone, Copy, Default)]
struct LockCtx {
    anticheat: AntiCheatStatus,
    windows_build: Option<u32>,
    windows_ubr: Option<u32>,
    hags: Option<gpu::HagsCaps>,
}

impl LockCtx {
    fn capture() -> Self {
        Self {
            anticheat: crate::anticheat::detect(),
            windows_build: conflicts::windows_build(),
            windows_ubr: conflicts::windows_ubr(),
            hags: gpu::hags_caps(),
        }
    }

    fn from_snapshot(snap: &conflicts::Snapshot) -> Self {
        Self {
            anticheat: snap.anticheat,
            windows_build: snap.windows_build,
            windows_ubr: snap.windows_ubr,
            hags: gpu::hags_caps(),
        }
    }
}

/// Motivo para não deixar LIGAR o tweak neste PC (`None` = liberado), no idioma atual. Usado na UI e barrado no backend.
/// O FACEIT AC exige a Integridade de Memória (HVCI) ligada: com o cliente da FACEIT ou o AC no PC, trava.
/// O Vanguard não trava: só avisa (conflitos).
/// Recursos que não existem neste PC (HAGS sem suporte, versão do Windows) também travam.
fn lock_reason(id: &str, ctx: &LockCtx) -> Option<String> {
    match id {
        "core-isolation" => ctx.anticheat.core_isolation_lock(),
        "hags" => gpu::hags_lock(ctx.hags),
        _ => satisfied::unavailable(id, ctx.windows_build, ctx.windows_ubr),
    }
}

fn to_info(def: &Def, snap: &conflicts::Snapshot, ctx: &LockCtx) -> TweakInfo {
    let (risk, recommended) = adapted(def, snap);
    let live = check(def);
    // Aplicado de verdade continua reversível; "já feito" só entra quando não está aplicado.
    let already_done = if live == Some(true) {
        None
    } else {
        satisfied::reason(def.id, snap)
    };
    let applied = match (def.kind(), &already_done) {
        (TweakKind::Toggle, Some(_)) => Some(true),
        _ => live,
    };
    TweakInfo {
        id: def.id.to_string(),
        name: def.name.to_string(),
        description: def.description.to_string(),
        details: def.details.to_string(),
        categories: def.categories.clone(),
        kind: def.kind(),
        risk,
        anticheat_warning: def.anticheat_warning.clone(),
        requires_restart: def.requires_restart,
        requires_admin: def.requires_admin(),
        recommended,
        applied,
        already_done,
        locked: lock_reason(def.id, ctx),
        conflicts: conflicts::for_tweak(def.id, snap),
    }
}

fn apply(def: &Def, store: &mut BackupStore, bp: &Path) -> AppResult<()> {
    match &def.imp {
        Imp::Reg(specs) => regspec::apply(def.id, specs, store, bp),
        Imp::Custom(c) => {
            if custom::check(*c) == Some(true) {
                return Ok(()); // já aplicado (talvez manualmente): nada a fazer
            }
            custom::apply(*c, def.id, store, bp)
        }
        Imp::Action(_) => Err(AppError::Msg(t!("tweaks.notAToggle", name = def.name).into_owned())),
    }
}

fn invalid_backup() -> AppError {
    AppError::Msg(t!("tweaks.revertAll.invalidBackup").into_owned())
}

// Os handlers personalizados usam destinos fixos. Não descartar entradas estranhas ao salvar.
fn custom_destination(c: catalog::Custom, b: &backup::RegBackup) -> bool {
    use catalog::Custom;
    let (hive, path, name) = match c {
        Custom::WindowedOpt => (
            Hive::Hkcu,
            r"Software\Microsoft\DirectX\UserGpuPreferences",
            "DirectXUserGlobalSettings",
        ),
        Custom::ClassicContextMenu => (
            Hive::Hkcu,
            r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32",
            "",
        ),
        Custom::CoreIsolation => (Hive::Hklm, crate::anticheat::HVCI_KEY, "Enabled"),
        _ => return false,
    };
    b.hive == hive && b.path.eq_ignore_ascii_case(path) && b.name.eq_ignore_ascii_case(name)
}

/// `Ok(Some(texto))` = falta o usuário concluir (o tweak continua aplicado e o backup fica).
fn revert(def: &Def, store: &mut BackupStore, bp: &Path, mode: RevertMode) -> AppResult<Option<String>> {
    match &def.imp {
        Imp::Reg(specs) => regspec::revert(def.id, specs, store, bp, mode).map(|()| None),
        Imp::Custom(c) => {
            if store
                .get(def.id)
                .is_some_and(|e| e.registry.iter().any(|b| !custom_destination(*c, b)))
            {
                return Err(invalid_backup());
            }
            custom::revert(*c, def.id, store, bp, mode)
        }
        Imp::Action(_) => Err(invalid_backup()),
    }
}

fn set_tweak_blocking(id: &str, enabled: bool) -> AppResult<TweakInfo> {
    let defs = catalog::catalog();
    let def = find(&defs, id)?;
    toggle(def, enabled)?;
    // Retrato do PC (programas, Appx, dual boot...) só aqui, para devolver o item atualizado.
    let snap = conflicts::Snapshot::capture();
    Ok(to_info(def, &snap, &LockCtx::from_snapshot(&snap)))
}

/// Resultado de ligar/desligar um toggle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Toggled {
    /// O estado mudou de verdade (não estava já como pedido).
    changed: bool,
    /// Falta o usuário concluir (ex.: religar o HVCI na tela da Microsoft).
    pending: Option<String>,
}

/// Liga/desliga sem montar o `TweakInfo` (o `apply_tweaks` não precisa do retrato do PC).
fn toggle(def: &Def, enabled: bool) -> AppResult<Toggled> {
    toggle_in(def, enabled, &backup::default_path())
}

fn toggle_in(def: &Def, enabled: bool, bp: &Path) -> AppResult<Toggled> {
    let _guard = lock();
    if def.kind() != TweakKind::Toggle {
        return Err(AppError::Msg(t!("tweaks.notAToggle", name = def.name).into_owned()));
    }
    // Vale também para `apply_tweaks` (perfis), que passa por aqui. Desligar nunca é barrado.
    if enabled && let Some(reason) = lock_reason(def.id, &LockCtx::capture()) {
        return Err(AppError::Msg(reason));
    }
    if def.requires_admin() {
        require_admin()?;
    }
    let mut store = BackupStore::load(bp)?;
    let before = check(def);
    let mut pending = None;
    if enabled {
        apply(def, &mut store, bp)?;
    } else if before == Some(true) || store.get(def.id).is_some() {
        pending = revert(def, &mut store, bp, RevertMode::TurnOff)?;
    }
    run_post(def.post);
    Ok(Toggled {
        changed: pending.is_none() && before != Some(enabled),
        pending,
    })
}

fn revert_all_blocking(progress: &mut Reporter) -> AppResult<RevertAllReport> {
    let _guard = lock();
    revert_all_in(&catalog::catalog(), &backup::default_path(), is_elevated(), progress)
}

fn revert_all_in(defs: &[Def], bp: &Path, elevated: bool, progress: &mut Reporter) -> AppResult<RevertAllReport> {
    let mut store = BackupStore::load(bp)?;
    let ids = store.ids();
    if ids.is_empty() {
        return Ok(RevertAllReport {
            ok: true,
            ..Default::default()
        });
    }
    let mut ok = 0usize;
    let mut restart = false;
    let mut pending: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    let total = ids.len();
    for (done, id) in ids.into_iter().enumerate() {
        progress.items(done, total);
        match defs.iter().find(|d| d.id == id) {
            Some(def) => {
                if def.requires_admin() && !elevated {
                    failed.push(t!("tweaks.revertAll.needsAdmin", name = def.name).into_owned());
                    continue;
                }
                // Se o usuário já tinha desfeito por conta própria, nada muda e não há o que reiniciar.
                let was_applied = check(def) == Some(true);
                match revert(def, &mut store, bp, RevertMode::RestoreOriginal) {
                    // Só conta (e só pede reinício) o que ainda estava aplicado: o resto só descarta o backup.
                    Ok(None) if was_applied => {
                        ok += 1;
                        restart |= def.requires_restart;
                        run_post(def.post);
                    }
                    Ok(None) => {}
                    Ok(Some(note)) => pending.push(format!("{}: {note}", def.name)),
                    Err(e) => failed.push(format!("{} ({e})", def.name)),
                }
            }
            // Nenhum id removido no histórico. O JSON sozinho não autoriza uma restauração.
            None => failed.push(format!("{id} ({})", invalid_backup())),
        }
    }
    progress.items(total, total);
    let mut message = if ok == 0 && pending.is_empty() && failed.is_empty() {
        t!("tweaks.revertAll.alreadyUndone").into_owned()
    } else {
        t!(
            crate::i18n::plural_key("tweaks.revertAll.reverted", ok as u64),
            count = ok
        )
        .into_owned()
    };
    if restart {
        message.push(' ');
        message.push_str(&t!("tweaks.revertAll.restart"));
    }
    for p in &pending {
        message.push_str(&format!(" {p}"));
    }
    if !failed.is_empty() {
        message.push(' ');
        message.push_str(&t!("tweaks.revertAll.failed", items = failed.join("; ")));
    }
    Ok(RevertAllReport {
        ok: failed.is_empty(),
        message,
        reverted: ok,
        restart_required: restart,
        pending: pending.len(),
    })
}

// ---------------------------------------------------------------------------
// Efeito ao vivo (evita precisar sair/entrar no Windows)
// ---------------------------------------------------------------------------

fn reg_number(hive: Hive, path: &str, name: &str) -> Option<i32> {
    match registry::read_value(hive, path, name).ok()?? {
        RegData::Dword(v) => Some(v as i32),
        RegData::Qword(v) => Some(v as i32),
        RegData::Sz(s) | RegData::ExpandSz(s) => s.trim().parse().ok(),
    }
}

fn broadcast_setting_change(area: Option<&str>) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let wide: Option<Vec<u16>> = area.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect());
    let lparam = wide.as_ref().map_or(0, |w| w.as_ptr() as isize);
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}

fn run_post(post: Post) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_SETMENUSHOWDELAY, SPI_SETMOUSE, SPIF_SENDCHANGE, SystemParametersInfoW,
    };
    match post {
        Post::None => {}
        Post::Theme => broadcast_setting_change(Some("ImmersiveColorSet")),
        Post::Settings => broadcast_setting_change(None),
        Post::Mouse => {
            let p = r"Control Panel\Mouse";
            let mut v = [
                reg_number(Hive::Hkcu, p, "MouseThreshold1").unwrap_or(6),
                reg_number(Hive::Hkcu, p, "MouseThreshold2").unwrap_or(10),
                reg_number(Hive::Hkcu, p, "MouseSpeed").unwrap_or(1),
            ];
            unsafe {
                let _ = SystemParametersInfoW(SPI_SETMOUSE, 0, Some(v.as_mut_ptr().cast()), SPIF_SENDCHANGE);
            }
        }
        Post::MenuDelay => {
            let delay = reg_number(Hive::Hkcu, r"Control Panel\Desktop", "MenuShowDelay").unwrap_or(400);
            unsafe {
                let _ = SystemParametersInfoW(SPI_SETMENUSHOWDELAY, delay.max(0) as u32, None, SPIF_SENDCHANGE);
            }
        }
        Post::TimeSync => actions::resync_quiet(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tweaks::backup::temp_file;
    use crate::tweaks::regspec::Sandbox;

    fn ctx(faceit: bool, vanguard: bool) -> LockCtx {
        LockCtx {
            anticheat: AntiCheatStatus {
                faceit,
                vanguard,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Toda chave `"tweaks.*"` citada no motor de tweaks existe no `tweaks.yml` nos dois idiomas
    /// (o rust-i18n não reclama de chave inexistente: mostraria a própria chave na tela).
    #[test]
    fn every_used_key_is_translated() {
        let sources = [
            include_str!("mod.rs"),
            include_str!("custom.rs"),
            include_str!("conflicts.rs"),
            include_str!("satisfied.rs"),
            include_str!("regspec.rs"),
            include_str!("actions.rs"),
            include_str!("gpu.rs"),
        ];
        let re = regex::Regex::new(r#""(tweaks\.[A-Za-z0-9_.]+)""#).unwrap();
        let mut found = 0;
        for src in sources {
            for key in re.captures_iter(src).map(|c| c[1].to_string()) {
                found += 1;
                for locale in crate::i18n::SUPPORTED_LOCALES {
                    let has = |k: &str| crate::_rust_i18n_try_translate(locale, k).is_some();
                    // Base de plural (`plural_key`): basta `_one` + `_other`.
                    let ok = has(&key) || (has(&format!("{key}_one")) && has(&format!("{key}_other")));
                    assert!(ok, "falta `{key}` em {locale} no locales/tweaks.yml");
                }
            }
        }
        assert!(found > 50, "regex não achou as chaves ({found})");
    }

    #[test]
    fn revert_all_includes_the_driver_result() {
        let tweaks = |reverted| RevertAllReport {
            ok: true,
            message: "tweaks".into(),
            reverted,
            ..Default::default()
        };
        let none = with_driver_revert(tweaks(0), None);
        assert_eq!((none.message.as_str(), none.reverted), ("tweaks", 0));
        let only = with_driver_revert(tweaks(0), Some(ActionResult::ok("driver")));
        assert_eq!((only.message.as_str(), only.reverted, only.ok), ("driver", 1, true));
        let both = with_driver_revert(tweaks(2), Some(ActionResult::fail("driver")));
        assert_eq!(
            (both.message.as_str(), both.reverted, both.ok),
            ("tweaks driver", 2, false)
        );
    }

    #[test]
    fn revert_all_plural_in_portuguese() {
        assert_eq!(
            t!("tweaks.revertAll.reverted_one", locale = "pt-BR", count = 1),
            "1 otimização revertida."
        );
        assert_eq!(
            t!("tweaks.revertAll.reverted_other", locale = "pt-BR", count = 3),
            "3 otimizações revertidas."
        );
    }

    #[test]
    fn core_isolation_locked_only_with_faceit() {
        assert_eq!(lock_reason("core-isolation", &ctx(false, false)), None);
        // Vanguard sem FACEIT: liberado (o aviso vem pelos conflitos).
        assert_eq!(lock_reason("core-isolation", &ctx(false, true)), None);
        for c in [ctx(true, false), ctx(true, true)] {
            // O texto vem de `anticheat.rs` (traduzido lá): só confere que cita a FACEIT.
            let reason = lock_reason("core-isolation", &c).expect("deveria travar");
            assert!(
                reason.contains("FACEIT AC requires") && reason.contains("Memory Integrity"),
                "{reason}"
            );
        }
        // Só o HVCI é travado pelo anti-cheat: os outros tweaks (inclusive o Defender) continuam livres.
        for def in catalog::catalog().iter().filter(|d| d.id != "core-isolation") {
            assert_eq!(lock_reason(def.id, &ctx(true, true)), None, "{}", def.id);
        }
    }

    #[test]
    fn unavailable_features_are_locked() {
        let unsupported = LockCtx {
            hags: Some(gpu::HagsCaps::from_bits(0)),
            ..Default::default()
        };
        assert!(lock_reason("hags", &unsupported).is_some());
        let supported = LockCtx {
            hags: Some(gpu::HagsCaps::from_bits(1)),
            ..Default::default()
        };
        assert_eq!(lock_reason("hags", &supported), None);
        let win10 = LockCtx {
            windows_build: Some(19045),
            ..Default::default()
        };
        assert!(lock_reason("end-task", &win10).is_some());
        assert_eq!(lock_reason("dark-mode", &win10), None);
        // 22H2 atualizado (22621.2361+, Moment 4) libera o "Finalizar tarefa".
        let w22h2 = |ubr| LockCtx {
            windows_build: Some(22621),
            windows_ubr: Some(ubr),
            ..Default::default()
        };
        assert!(lock_reason("end-task", &w22h2(2360)).is_some());
        assert_eq!(lock_reason("end-task", &w22h2(2361)), None);
    }

    #[test]
    fn core_isolation_texts_say_keep_hvci_on() {
        let defs = catalog::catalog();
        let def = find(&defs, "core-isolation").unwrap();
        // Testes rodam em inglês; o texto em pt-BR é conferido em `catalog::tests`.
        assert!(def.anticheat_warning.as_deref().unwrap().contains("must stay ON"));
        assert!(def.details.contains("must stay ON"));
        assert!(def.details.contains("Windows Security"));
        assert_eq!(def.risk, RiskLevel::Dangerous);
        // O estado vem do HVCI real (Enabled ausente = desligado), e religar fica com a tela da Microsoft:
        // nada de spec de registro que gravaria Enabled=1 (ou apagaria o valor) ao desligar o tweak.
        assert!(matches!(def.imp, Imp::Custom(catalog::Custom::CoreIsolation)));
        assert!(def.requires_admin() && def.requires_restart);
    }

    #[test]
    fn toggle_off_restores_backup_and_reports_changes() {
        let sb = Sandbox::new("toggle");
        let bp = temp_file("toggle");
        let def = catalog::test_reg_def("t-toggle", vec![sb.dw("A", 1, Some(0))], true);
        sb.set("A", Some(RegData::Dword(5)));

        let on = toggle_in(&def, true, &bp).unwrap();
        assert!(on.changed && on.pending.is_none());
        assert_eq!(sb.get("A"), Some(RegData::Dword(1)));
        // Ligar de novo o que já está ligado: nada muda (e não pede reinício).
        assert!(!toggle_in(&def, true, &bp).unwrap().changed);

        let off = toggle_in(&def, false, &bp).unwrap();
        assert!(off.changed);
        assert_eq!(sb.get("A"), Some(RegData::Dword(5)), "volta ao valor salvo no backup");
        assert!(BackupStore::load(&bp).unwrap().get("t-toggle").is_none());
        // Desligar o que já está desligado: nada muda.
        assert!(!toggle_in(&def, false, &bp).unwrap().changed);
        let _ = std::fs::remove_file(&bp);
    }

    #[test]
    fn hardening_revert_refuses_unknown_ids_and_extra_values() {
        let sb = Sandbox::new("refused");
        let bp = temp_file("refused");
        let defs = [catalog::test_reg_def("known", vec![sb.dw("A", 1, None)], false)];
        let mut store = BackupStore::default();
        for id in ["unknown", "known"] {
            // Ausente e portanto já alterado. Mesmo assim o destino inválido precisa ser reportado.
            store
                .entry(id)
                .record_reg_applied(Hive::Hkcu, &sb.path, "B", None, Some(RegData::Dword(1)));
        }
        store.save(&bp).unwrap();
        let result = revert_all_in(&defs, &bp, false, &mut Reporter::new("test", None)).unwrap();
        let saved = BackupStore::load(&bp).unwrap();
        let _ = std::fs::remove_file(&bp);
        assert!(!result.ok, "{}", result.message);
        assert!(result.message.contains("unknown") && result.message.contains("Test"));
        assert_eq!(result.reverted, 0);
        assert_eq!(saved, store);
    }

    #[test]
    fn revert_all_restores_only_what_is_still_applied() {
        let sb = Sandbox::new("revertall");
        let bp = temp_file("revertall");
        let a = catalog::test_reg_def("t-a", vec![sb.dw("A", 1, Some(0))], true);
        let b = catalog::test_reg_def("t-b", vec![sb.dw("B", 1, Some(0))], false);
        let mut defs = vec![a, b];

        // Nada aplicado: sem descrição redundante (o título do toast já diz "Nada para reverter").
        let empty = revert_all_in(&defs, &bp, false, &mut Reporter::new("test", None)).unwrap();
        assert!(empty.ok && empty.reverted == 0 && !empty.restart_required);
        assert!(empty.message.is_empty());

        sb.set("A", Some(RegData::Dword(3)));
        for d in &defs {
            toggle_in(d, true, &bp).unwrap();
        }
        // O usuário desfez A por conta própria depois (o backup de A ficou desatualizado).
        sb.set("A", Some(RegData::Dword(7)));
        // Outro tweak conhecido, ainda como o FreeBoost deixou.
        defs.push(catalog::test_reg_def("t-c", vec![sb.dw("C", 1, None)], false));
        let mut store = BackupStore::load(&bp).unwrap();
        store
            .entry("t-c")
            .record_reg_applied(Hive::Hkcu, &sb.path, "C", None, Some(RegData::Dword(1)));
        store.save(&bp).unwrap();
        sb.set("C", Some(RegData::Dword(1)));

        let r = revert_all_in(&defs, &bp, false, &mut Reporter::new("test", None)).unwrap();
        assert!(r.ok, "{}", r.message);
        assert_eq!(r.reverted, 2, "A já tinha sido desfeito: não conta");
        assert_eq!(
            sb.get("A"),
            Some(RegData::Dword(7)),
            "a escolha posterior do usuário fica"
        );
        assert_eq!(sb.get("B"), None);
        assert_eq!(sb.get("C"), None);
        // Só A pede reinício, e A não mudou: nada de "Reinicie".
        let restart = t!("tweaks.revertAll.restart");
        assert!(!r.restart_required);
        assert!(!r.message.contains(&*restart), "{}", r.message);
        assert_eq!(r.message, t!("tweaks.revertAll.reverted_other", count = 2));
        assert!(BackupStore::load(&bp).unwrap().ids().is_empty());

        // Agora com A ainda aplicado: pede reinício.
        toggle_in(&defs[0], true, &bp).unwrap();
        let r = revert_all_in(&defs, &bp, false, &mut Reporter::new("test", None)).unwrap();
        assert!(r.restart_required && r.message.contains(&*restart), "{}", r.message);
        assert_eq!(r.reverted, 1);
        assert_eq!(sb.get("A"), Some(RegData::Dword(7)));

        // Tudo já desfeito pelo usuário: o backup é descartado e nada conta como revertido.
        toggle_in(&defs[1], true, &bp).unwrap();
        sb.set("B", None);
        let r = revert_all_in(&defs, &bp, false, &mut Reporter::new("test", None)).unwrap();
        assert!(r.ok && r.reverted == 0 && !r.restart_required, "{}", r.message);
        assert_eq!(r.message, t!("tweaks.revertAll.alreadyUndone"));
        assert!(BackupStore::load(&bp).unwrap().ids().is_empty());
        let _ = std::fs::remove_file(&bp);
    }
}
