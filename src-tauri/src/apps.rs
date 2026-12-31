//! Apps: remoção de bloatware (Appx) e gerenciamento de inicialização.
//! DONO: agente "sistema". Contrato público NÃO deve mudar sem atualizar o frontend.

use std::path::PathBuf;

use rust_i18n::t;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use winreg::enums::*;
use winreg::types::FromRegValue;
use winreg::{RegKey, RegValue};

use crate::error::{AppError, AppResult};
use crate::progress::{Reporter, Update};
use crate::repair::tool_output::{Line, stream};
use crate::safety;
use crate::util::registry::{self, APPX_REPO, RUN, RUN_WOW};
use crate::util::{
    ActionResult, FILETIME_UNIX_DIFF_SECS, blocking, expand_env, from_wide_nul, is_guid_like, powershell_command,
    run_powershell_json,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppxApp {
    /// PackageFullName (usado para remover).
    pub id: String,
    pub name: String,
    pub publisher: String,
    /// Pré-selecionado como bloatware seguro de remover.
    pub recommended_remove: bool,
    /// Última abertura registrada pelo Windows (segundos Unix), se houver.
    pub last_used: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub command: String,
    /// Ex.: "HKCU Run", "HKLM Run", "Startup folder", "Microsoft Store" (já no idioma atual).
    pub location: String,
    pub enabled: bool,
    /// Itens de anti-cheat/Steam não podem ser desativados.
    pub protected: bool,
    /// Definido por política (empresa/escola): só o administrador muda (apps da Store).
    pub managed_by_policy: bool,
}

#[tauri::command]
pub async fn apps_list() -> AppResult<Vec<AppxApp>> {
    blocking(list_apps).await
}

#[tauri::command]
pub async fn apps_remove(ids: Vec<String>, progress: Channel<Update>) -> AppResult<ActionResult> {
    blocking(move || remove_apps(&ids, &mut Reporter::new("apps_remove", Some(progress)))).await
}

#[tauri::command]
pub async fn startup_list() -> AppResult<Vec<StartupItem>> {
    blocking(|| Ok(list_startup())).await
}

#[tauri::command]
pub async fn startup_set_enabled(id: String, enabled: bool) -> AppResult<StartupItem> {
    blocking(move || set_startup_enabled(&id, enabled)).await
}

// ===========================================================================
// Appx (bloatware)
// ===========================================================================

/// Pacotes que nunca são listados nem removidos (infraestrutura do Windows, loja,
/// winget, runtimes e serviços Xbox dos quais jogos/anti-cheats dependem).
/// Entradas terminadas em `*` são prefixos.
const NEVER_REMOVE: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.StorePurchaseApp",
    "Microsoft.DesktopAppInstaller",
    "Microsoft.Winget.Source",
    "Microsoft.Services.Store.Engagement",
    "Microsoft.SecHealthUI",
    "Microsoft.Windows.SecHealthUI",
    "Microsoft.Windows.ShellExperienceHost",
    "Microsoft.Windows.StartMenuExperienceHost",
    "Microsoft.Windows.CloudExperienceHost",
    "Microsoft.Windows.Search",
    "Microsoft.AAD.BrokerPlugin",
    "Microsoft.AccountsControl",
    "Microsoft.LockApp",
    "Microsoft.ApplicationCompatibilityEnhancements",
    "Microsoft.MicrosoftEdge",
    "Microsoft.MicrosoftEdge.Stable",
    "Microsoft.MicrosoftEdgeDevToolsClient",
    "Microsoft.Advertising.Xaml",
    "Microsoft.XboxIdentityProvider",
    "Microsoft.GamingServices",
    "Microsoft.VCLibs*",
    "Microsoft.UI.Xaml*",
    "Microsoft.NET.*",
    "Microsoft.WindowsAppRuntime*",
    "Microsoft.WinAppRuntime*",
    "Microsoft.Ink.Handwriting*",
    "Microsoft.LanguageExperiencePack*",
    "Microsoft.Windows.Ai.*",
    "MicrosoftWindows.Client.CBS",
    "MicrosoftWindows.Client.Core",
    "MicrosoftWindows.Client.FileExp",
    "MicrosoftWindows.Client.LKG",
    "MicrosoftWindows.Client.OOBE",
    "MicrosoftWindows.Client.AIX",
    "MicrosoftWindows.Client.Photon",
    "MicrosoftWindows.Client.CoreAI",
    "MicrosoftWindows.UndockedDevKit",
    "MicrosoftWindows.LKG.*",
    "windows.immersivecontrolpanel",
    "Windows.PrintDialog",
    "Windows.CBSPreview",
    // Painéis de drivers (vídeo, áudio, touchpad): tirar quebra configurações de hardware.
    "AdvancedMicroDevicesInc*",
    "NVIDIACorp.*",
    "AppUp.Intel*",
    "RealtekSemiconductorCorp.*",
    "WavesAudio.*",
    "DolbyLaboratories.*",
    "SynapticsIncorporated.*",
    "ELANMicroelectronics*",
    "Microsoft.MicrosoftSurfaceApp*",
];

/// Nome amigável de um app conhecido: nome de produto (igual em todo idioma) ou chave de tradução
/// em `locales/apps.yml` (traduzida na hora de montar a resposta, nunca guardada).
#[derive(Debug, Clone, Copy)]
enum Friendly {
    Product(&'static str),
    Key(&'static str),
}

use Friendly::{Key as K, Product as P};

impl Friendly {
    fn text(self) -> String {
        match self {
            P(name) => name.to_string(),
            K(key) => t!(key).into_owned(),
        }
    }
}

/// (nome do pacote, nome amigável, recomendado remover). `*` no fim = prefixo.
const KNOWN_APPS: &[(&str, Friendly, bool)] = &[
    // --- Bloatware seguro de remover ---
    ("Microsoft.BingNews", K("apps.known.bingNews"), true),
    ("Microsoft.BingWeather", K("apps.known.bingWeather"), true),
    ("Microsoft.BingFinance", K("apps.known.bingFinance"), true),
    ("Microsoft.BingSports", K("apps.known.bingSports"), true),
    ("Microsoft.BingSearch", K("apps.known.bingSearch"), true),
    ("Microsoft.News", K("apps.known.news"), true),
    ("Microsoft.GetHelp", K("apps.known.getHelp"), true),
    ("Microsoft.Getstarted", K("apps.known.tips"), true),
    ("Microsoft.MicrosoftOfficeHub", P("Microsoft 365 (Office)"), true),
    (
        "Microsoft.MicrosoftSolitaireCollection",
        P("Microsoft Solitaire Collection"),
        true,
    ),
    ("Microsoft.People", K("apps.known.people"), true),
    ("Microsoft.PowerAutomateDesktop", P("Power Automate"), true),
    ("Microsoft.Todos", P("Microsoft To Do"), true),
    ("Microsoft.WindowsFeedbackHub", K("apps.known.feedbackHub"), true),
    ("Microsoft.WindowsMaps", K("apps.known.maps"), true),
    // Media Player é o player padrão de músicas e vídeos do Windows 11: não vem marcado.
    ("Microsoft.ZuneMusic", K("apps.known.mediaPlayer"), false),
    ("Microsoft.ZuneVideo", K("apps.known.moviesTv"), true),
    ("Clipchamp.Clipchamp", K("apps.known.clipchamp"), true),
    ("MicrosoftTeams", K("apps.known.teamsPersonal"), true),
    // Teams novo: muita gente usa no trabalho/escola.
    ("MSTeams", P("Microsoft Teams"), false),
    ("Microsoft.YourPhone", K("apps.known.phoneLink"), true),
    ("Microsoft.549981C3F5F10", P("Cortana"), true),
    ("Microsoft.Copilot", P("Copilot"), true),
    ("Microsoft.Windows.DevHome", P("Dev Home"), true),
    ("Microsoft.DevHome", P("Dev Home"), true),
    ("Microsoft.XboxApp", K("apps.known.xboxConsoleCompanion"), true),
    ("Microsoft.Microsoft3DViewer", K("apps.known.viewer3d"), true),
    ("Microsoft.MixedReality.Portal", K("apps.known.mixedReality"), true),
    ("Microsoft.Print3D", P("Print 3D"), true),
    ("Microsoft.MSPaint", P("Paint 3D"), true),
    ("Microsoft.SkypeApp", P("Skype"), true),
    ("Microsoft.Office.OneNote", K("apps.known.oneNote10"), true),
    ("Microsoft.Messaging", K("apps.known.messaging"), true),
    ("Microsoft.OneConnect", K("apps.known.mobilePlans"), true),
    ("Microsoft.Wallet", P("Microsoft Pay"), true),
    ("Microsoft.MicrosoftJournal", P("Microsoft Journal"), true),
    (
        "MicrosoftCorporationII.MicrosoftFamily",
        P("Microsoft Family Safety"),
        true,
    ),
    ("MicrosoftWindows.Client.WebExperience", K("apps.known.widgets"), true),
    ("king.com.*", K("apps.known.kingGame"), true),
    ("Disney.*", K("apps.known.disney"), true),
    ("BytedancePte.Ltd.TikTok", K("apps.known.tiktok"), true),
    ("Facebook.*", K("apps.known.facebook"), true),
    // --- Conhecidos, mas não recomendados (úteis ou usados por jogos) ---
    ("Microsoft.XboxGamingOverlay", P("Xbox Game Bar"), false),
    ("Microsoft.XboxGameOverlay", P("Xbox Game Overlay"), false),
    (
        "Microsoft.XboxSpeechToTextOverlay",
        K("apps.known.xboxSpeechToText"),
        false,
    ),
    ("Microsoft.Xbox.TCUI", K("apps.known.xboxTcui"), false),
    ("Microsoft.GamingApp", P("Xbox"), false),
    ("Microsoft.WindowsCalculator", K("apps.known.calculator"), false),
    ("Microsoft.WindowsCamera", K("apps.known.camera"), false),
    ("Microsoft.WindowsAlarms", K("apps.known.clock"), false),
    ("Microsoft.WindowsNotepad", K("apps.known.notepad"), false),
    ("Microsoft.WindowsTerminal", K("apps.known.terminal"), false),
    ("Microsoft.Paint", P("Paint"), false),
    ("Microsoft.Windows.Photos", K("apps.known.photos"), false),
    ("Microsoft.ScreenSketch", K("apps.known.snippingTool"), false),
    ("Microsoft.WindowsSoundRecorder", K("apps.known.soundRecorder"), false),
    ("Microsoft.MicrosoftStickyNotes", K("apps.known.stickyNotes"), false),
    ("Microsoft.OutlookForWindows", K("apps.known.outlookNew"), false),
    (
        "microsoft.windowscommunicationsapps",
        K("apps.known.mailCalendar"),
        false,
    ),
    ("Microsoft.PowerShell", P("PowerShell"), false),
    ("MicrosoftWindows.CrossDevice", K("apps.known.crossDevice"), false),
    ("MicrosoftCorporationII.QuickAssist", K("apps.known.quickAssist"), false),
    ("Microsoft.HEVCVideoExtension", K("apps.known.hevc"), false),
    ("Microsoft.AV1VideoExtension", K("apps.known.av1"), false),
    ("Microsoft.AVCEncoderVideoExtension", K("apps.known.avcEncoder"), false),
    ("Microsoft.MPEG2VideoExtension", K("apps.known.mpeg2"), false),
    ("Microsoft.VP9VideoExtensions", K("apps.known.vp9"), false),
    ("Microsoft.HEIFImageExtension", K("apps.known.heif"), false),
    ("Microsoft.WebpImageExtension", K("apps.known.webp"), false),
    ("Microsoft.RawImageExtension", K("apps.known.raw"), false),
    ("Microsoft.WebMediaExtensions", K("apps.known.webMedia"), false),
    ("SpotifyAB.SpotifyMusic", P("Spotify"), false),
    ("4DF9E0F8.Netflix", P("Netflix"), false),
    ("AmazonVideo.PrimeVideo", P("Prime Video"), false),
];

fn pattern_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix)),
        None => pattern.eq_ignore_ascii_case(name),
    }
}

fn is_never_remove(name: &str) -> bool {
    NEVER_REMOVE.iter().any(|p| pattern_matches(p, name))
}

/// (nome amigável, recomendado remover)
fn classify_app(name: &str) -> (String, bool) {
    match KNOWN_APPS.iter().find(|(p, _, _)| pattern_matches(p, name)) {
        Some((_, friendly, rec)) => (friendly.text(), *rec),
        None => (name.to_string(), false),
    }
}

/// `CN=Microsoft Corporation, O=...` -> `Microsoft Corporation`; CN com GUID usa o prefixo do nome.
fn short_publisher(publisher: &str, package_name: &str) -> String {
    let cn = publisher
        .find("CN=")
        .map(|i| &publisher[i + 3..])
        .map(|rest| {
            if let Some(q) = rest.strip_prefix('"') {
                q.split('"').next().unwrap_or("")
            } else {
                rest.split(',').next().unwrap_or("")
            }
        })
        .map(str::trim)
        .unwrap_or("");
    if cn.is_empty() || is_guid_like(cn) {
        package_name
            .split('.')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(package_name)
            .to_string()
    } else {
        cn.to_string()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawAppx {
    name: String,
    package_full_name: String,
    publisher: Option<String>,
    #[serde(default)]
    package_family_name: Option<String>,
}

/// Pacotes do usuário atual que não são framework/recurso/sistema nem não-removíveis.
fn raw_appx() -> AppResult<Vec<RawAppx>> {
    let mut raw: Vec<RawAppx> = run_powershell_json(
        "Get-AppxPackage | Where-Object { -not $_.IsFramework -and -not $_.NonRemovable -and \
         -not $_.IsResourcePackage -and $_.SignatureKind -ne 'System' } | \
         Select-Object Name, PackageFullName, Publisher, PackageFamilyName | ConvertTo-Json -Compress",
    )?;
    raw.retain(|r| !is_never_remove(&r.name));
    Ok(raw)
}

fn list_apps() -> AppResult<Vec<AppxApp>> {
    let usage = crate::usage::UsageIndex::collect_userassist();
    let mut apps: Vec<AppxApp> = raw_appx()?
        .into_iter()
        .map(|r| {
            let (name, recommended_remove) = classify_app(&r.name);
            AppxApp {
                id: r.package_full_name,
                publisher: short_publisher(r.publisher.as_deref().unwrap_or(""), &r.name),
                last_used: r.package_family_name.as_deref().and_then(|f| usage.last_for_family(f)),
                name,
                recommended_remove,
            }
        })
        .collect();
    apps.sort_by(|a, b| {
        b.recommended_remove
            .cmp(&a.recommended_remove)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    apps.dedup_by(|a, b| a.id == b.id);
    Ok(apps)
}

/// PackageFullName só tem letras, dígitos e `._-~` (evita injeção no script).
fn is_valid_package_full_name(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 256
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'))
}

const REMOVE_OUTCOME_PREFIX: &str = "FREEBOOST_APPX_OUTCOME ";

/// Remove cada pacote com o comando fornecido em `$removePackage`. Os IDs já foram validados.
fn remove_script(ids: &[&str]) -> String {
    let list = ids
        .iter()
        .map(|id| format!("'{}'", id.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "$index = 0; foreach ($id in @({list})) {{ \
           $outcome = @{{ index = $index; id = $id; ok = $true; error = $null }}; \
           try {{ $null = & $removePackage -Package $id -ErrorAction Stop }} \
           catch {{ $outcome.ok = $false; $outcome.error = $_.Exception.Message }}; \
           [Console]::WriteLine(('{REMOVE_OUTCOME_PREFIX}' + (ConvertTo-Json -InputObject $outcome -Compress))); \
           $index += 1; }}"
    )
}

#[derive(Deserialize)]
struct RemoveOutcome {
    index: usize,
    id: String,
    ok: bool,
    error: Option<String>,
}

fn format_remove_result(removed: usize, failures: &[String], unconfirmed: &[String]) -> ActionResult {
    if failures.is_empty() && unconfirmed.is_empty() {
        return ActionResult::ok(t!(
            crate::i18n::plural_key("apps.remove.summaryOk", removed as u64),
            removed = removed
        ));
    }
    let summary = if unconfirmed.is_empty() {
        t!("apps.remove.summary", removed = removed, failed = failures.len())
    } else {
        t!(
            "apps.remove.summaryUnconfirmed",
            removed = removed,
            failed = failures.len(),
            unconfirmed = unconfirmed.len()
        )
    };
    let details: Vec<_> = failures.iter().chain(unconfirmed).map(String::as_str).collect();
    let msg = format!("{summary}. {}", details.join("; "));
    if removed > 0 {
        ActionResult::ok(msg)
    } else {
        ActionResult::fail(msg)
    }
}

fn run_remove_script(
    script: &str,
    packages: &[(&str, String)],
    mut failures: Vec<String>,
    progress: &mut Reporter,
) -> AppResult<ActionResult> {
    let total = packages.len();
    let mut outcomes = Vec::new();
    outcomes.resize_with(total, || None);
    let mut done = 0;
    progress.items(0, total);
    let output = stream(&mut powershell_command(script, &[]), |line, _| {
        if let Some(json) = line.strip_prefix(REMOVE_OUTCOME_PREFIX)
            && let Ok(outcome) = serde_json::from_str::<RemoveOutcome>(json)
            && let Some((id, _)) = packages.get(outcome.index)
            && *id == outcome.id
            && let Some(slot @ None) = outcomes.get_mut(outcome.index)
        {
            *slot = Some(outcome);
            done += 1;
            progress.items(done, total);
        }
        Line::Discard
    });
    // A process exit can leave a partial batch. Only the streamed records confirm its outcomes.
    if done == 0 {
        output?;
    }

    let mut removed = 0;
    let mut unconfirmed = Vec::new();
    for ((_, friendly), outcome) in packages.iter().zip(outcomes) {
        match outcome {
            Some(o) if o.ok => removed += 1,
            Some(o) => {
                let error = match o.error.as_deref() {
                    Some(e) => e.trim().to_string(),
                    None => t!("apps.remove.unknownError").into_owned(),
                };
                failures.push(format!("{friendly}: {error}"));
            }
            None => unconfirmed.push(t!("apps.remove.notConfirmed", name = friendly).into_owned()),
        }
    }
    Ok(format_remove_result(removed, &failures, &unconfirmed))
}

fn remove_apps(ids: &[String], progress: &mut Reporter) -> AppResult<ActionResult> {
    if ids.is_empty() {
        return Ok(ActionResult::fail(t!("apps.remove.noneSelected")));
    }
    let installed = raw_appx()?;
    let mut to_remove: Vec<(&str, String)> = Vec::new(); // (id, nome amigável)
    let mut failures: Vec<String> = Vec::new();

    for id in ids {
        match installed.iter().find(|r| &r.package_full_name == id) {
            Some(r) if is_valid_package_full_name(id) && !is_never_remove(&r.name) => {
                to_remove.push((id.as_str(), classify_app(&r.name).0));
            }
            Some(r) => failures.push(t!("apps.remove.notAllowed", name = classify_app(&r.name).0).into_owned()),
            None => failures.push(t!("apps.remove.notFound", name = id).into_owned()),
        }
    }

    if to_remove.is_empty() {
        return Ok(format_remove_result(0, &failures, &[]));
    }
    let ids: Vec<_> = to_remove.iter().map(|(id, _)| *id).collect();
    let script = format!(
        "$removePackage = Get-Command Remove-AppxPackage -CommandType Cmdlet; {}",
        remove_script(&ids)
    );
    run_remove_script(&script, &to_remove, failures, progress)
}

// ===========================================================================
// Inicialização
// ===========================================================================

const APPROVED_BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Loc {
    HkcuRun,
    HklmRun,
    HklmRun32,
    UserFolder,
    CommonFolder,
}

const ALL_LOCS: [Loc; 5] = [
    Loc::HkcuRun,
    Loc::HklmRun,
    Loc::HklmRun32,
    Loc::UserFolder,
    Loc::CommonFolder,
];

impl Loc {
    fn key(self) -> &'static str {
        match self {
            Loc::HkcuRun => "hkcu_run",
            Loc::HklmRun => "hklm_run",
            Loc::HklmRun32 => "hklm_run32",
            Loc::UserFolder => "user_folder",
            Loc::CommonFolder => "common_folder",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        ALL_LOCS.into_iter().find(|l| l.key() == k)
    }

    /// Origem exibida ao usuário, no idioma atual.
    fn label(self) -> String {
        match self {
            Loc::HkcuRun => "HKCU Run".into(),
            Loc::HklmRun => "HKLM Run".into(),
            Loc::HklmRun32 => t!("apps.startup.location.hklmRun32").into_owned(),
            Loc::UserFolder => t!("apps.startup.location.userFolder").into_owned(),
            Loc::CommonFolder => t!("apps.startup.location.commonFolder").into_owned(),
        }
    }

    fn is_machine(self) -> bool {
        matches!(self, Loc::HklmRun | Loc::HklmRun32 | Loc::CommonFolder)
    }

    fn approved_root(self) -> RegKey {
        RegKey::predef(if self.is_machine() {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        })
    }

    /// Subchave de `StartupApproved` usada pelo Gerenciador de Tarefas.
    fn approved_path(self) -> String {
        let sub = match self {
            Loc::HkcuRun | Loc::HklmRun => "Run",
            Loc::HklmRun32 => "Run32",
            Loc::UserFolder | Loc::CommonFolder => "StartupFolder",
        };
        format!(r"{APPROVED_BASE}\{sub}")
    }

    fn folder(self) -> Option<PathBuf> {
        let (var, rel) = match self {
            Loc::UserFolder => ("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Startup"),
            Loc::CommonFolder => ("ProgramData", r"Microsoft\Windows\Start Menu\Programs\StartUp"),
            _ => return None,
        };
        std::env::var(var).ok().map(|base| PathBuf::from(base).join(rel))
    }
}

fn make_id(loc: Loc, entry: &str) -> String {
    format!("{}|{entry}", loc.key())
}

fn parse_id(id: &str) -> Option<(Loc, &str)> {
    let (loc, entry) = id.split_once('|')?;
    if entry.is_empty() {
        return None;
    }
    Some((Loc::from_key(loc)?, entry))
}

/// Byte 0 do valor StartupApproved: par (0x02/0x06) = ativado, ímpar (0x03) = desativado.
/// Valor ausente/vazio = ativado.
fn approved_bytes_enabled(bytes: Option<&[u8]>) -> bool {
    match bytes.and_then(|b| b.first()) {
        Some(b0) => b0 & 1 == 0,
        None => true,
    }
}

/// 12 bytes: [0x02|0x03, 0, 0, 0, FILETIME (só quando desativado)].
fn approved_bytes_for(enabled: bool, filetime: u64) -> Vec<u8> {
    let mut v = vec![0u8; 12];
    if enabled {
        v[0] = 0x02;
    } else {
        v[0] = 0x03;
        v[4..12].copy_from_slice(&filetime.to_le_bytes());
    }
    v
}

fn now_filetime() -> u64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() / 100)
        .unwrap_or(0) as u64;
    secs + FILETIME_UNIX_DIFF_SECS * 10_000_000
}

const PROTECTED_NAME_FRAGMENTS: &[&str] = &[
    "faceit",
    "gamersclub",
    "gamers club",
    "gcsecure",
    "vanguard",
    "vgtray",
    "riot",
    "steam",
    "easyanticheat",
    "battleye",
];

fn is_protected_startup(name: &str, command: &str) -> bool {
    let n = name.to_ascii_lowercase();
    PROTECTED_NAME_FRAGMENTS.iter().any(|f| n.contains(f))
        || safety::is_protected_path(command)
        || safety::is_protected_registry(command)
        || safety::is_protected_path(name)
}

fn read_approved(loc: Loc, entry: &str) -> Option<Vec<u8>> {
    let key = loc
        .approved_root()
        .open_subkey_with_flags(loc.approved_path(), KEY_READ)
        .ok()?;
    key.get_raw_value(entry).ok().map(|v| v.bytes.to_vec())
}

fn run_key(loc: Loc) -> Option<RegKey> {
    let (root, path) = match loc {
        Loc::HkcuRun => (HKEY_CURRENT_USER, RUN),
        Loc::HklmRun => (HKEY_LOCAL_MACHINE, RUN),
        Loc::HklmRun32 => (HKEY_LOCAL_MACHINE, RUN_WOW),
        _ => return None,
    };
    RegKey::predef(root)
        .open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
        .ok()
}

fn is_startup_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".lnk", ".exe", ".bat", ".cmd", ".vbs", ".url"]
        .iter()
        .any(|e| lower.ends_with(e))
}

fn make_item(loc: Loc, entry: &str, name: String, command: String) -> StartupItem {
    let enabled = approved_bytes_enabled(read_approved(loc, entry).as_deref());
    StartupItem {
        id: make_id(loc, entry),
        protected: is_protected_startup(&name, &command),
        name,
        command,
        location: loc.label(),
        enabled,
        managed_by_policy: false,
    }
}

/// Junta alvo + argumentos de um atalho no formato de linha de comando (alvo entre aspas se tiver
/// espaço). `None` se o alvo estiver vazio (atalho sem caminho de arquivo, ex.: item do shell).
fn format_lnk_target(target: &str, args: &str) -> Option<String> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    let target = if target.contains(char::is_whitespace) && !target.starts_with('"') {
        format!("\"{target}\"")
    } else {
        target.to_string()
    };
    let args = args.trim();
    Some(if args.is_empty() {
        target
    } else {
        format!("{target} {args}")
    })
}

/// Texto exibido para um arquivo da pasta Inicializar: o alvo do atalho quando resolvido,
/// senão o caminho do próprio arquivo.
fn startup_file_command(path: &std::path::Path, resolved: Option<String>) -> String {
    resolved.unwrap_or_else(|| path.to_string_lossy().to_string())
}

/// Lê alvo/argumentos de atalhos `.lnk` via IShellLinkW (somente leitura: `IPersistFile::Load`
/// com STGM_READ, sem `Resolve`, que poderia procurar/regravar o atalho).
pub(crate) struct LnkReader {
    com_initialized: bool,
}

impl LnkReader {
    pub(crate) fn new() -> Self {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
        // SAFETY: inicialização COM da thread atual; desfeita no Drop se tiver sucesso.
        // RPC_E_CHANGED_MODE (COM já iniciado em outro modo) ainda permite usar o objeto.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self {
            com_initialized: hr.is_ok(),
        }
    }

    /// Linha de comando do alvo (com variáveis expandidas) ou `None` se não der para resolver.
    fn target(&self, lnk: &std::path::Path) -> Option<String> {
        let (path, args) = self.read(lnk)?;
        format_lnk_target(&path, &args)
    }

    /// Só o caminho do alvo (variáveis expandidas), sem argumentos.
    pub(crate) fn target_path(&self, lnk: &std::path::Path) -> Option<String> {
        self.read(lnk).map(|(p, _)| p).filter(|p| !p.trim().is_empty())
    }

    /// (alvo, argumentos), ambos com variáveis expandidas.
    fn read(&self, lnk: &std::path::Path) -> Option<(String, String)> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};

        // SAFETY: chamadas COM com buffers do tamanho informado; erros viram `None`.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).ok()?;

            let mut path = vec![0u16; 32_768];
            link.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
            let mut args = vec![0u16; 32_768];
            // Sem argumentos não é erro: segue só com o alvo.
            let args = if link.GetArguments(&mut args).is_ok() {
                from_wide_nul(&args)
            } else {
                String::new()
            };

            Some((expand_env(&from_wide_nul(&path)), expand_env(&args)))
        }
    }
}

impl Drop for LnkReader {
    fn drop(&mut self) {
        if self.com_initialized {
            // SAFETY: pareado com o CoInitializeEx bem-sucedido em `new`, na mesma thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// Itens de uma origem (valor do Run ou arquivo da pasta Inicializar).
fn list_loc(loc: Loc) -> Vec<StartupItem> {
    let mut items = Vec::new();
    if let Some(dir) = loc.folder() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return items;
        };
        let mut lnk_reader: Option<LnkReader> = None;
        for e in entries.flatten() {
            let file_name = e.file_name().to_string_lossy().to_string();
            if !is_startup_file(&file_name) || !e.path().is_file() {
                continue;
            }
            let stem = e
                .path()
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| file_name.clone());
            let path = e.path();
            let resolved = if file_name.to_ascii_lowercase().ends_with(".lnk") {
                lnk_reader.get_or_insert_with(LnkReader::new).target(&path)
            } else {
                None
            };
            let command = startup_file_command(&path, resolved);
            let mut item = make_item(loc, &file_name, stem, command);
            // Mantém a checagem antiga sobre o caminho do próprio atalho.
            item.protected |= safety::is_protected_path(&path.to_string_lossy());
            items.push(item);
        }
    } else if let Some(key) = run_key(loc) {
        for (name, value) in key.enum_values().flatten() {
            if name.is_empty() {
                continue;
            }
            let command = String::from_reg_value(&value).unwrap_or_default();
            items.push(make_item(loc, &name, name.clone(), command.trim().to_string()));
        }
    }
    items
}

fn list_startup() -> Vec<StartupItem> {
    let mut items: Vec<StartupItem> = ALL_LOCS.into_iter().flat_map(list_loc).collect();
    items.extend(list_store_startup());
    items.sort_by_cached_key(|i| i.name.to_lowercase());
    items
}

/// (nome, comando) de cada item de inicialização (Run do usuário e da máquina e pastas Inicializar, com
/// os atalhos resolvidos). Só leitura; usado pelo Deep Scan para saber o que ainda está instalado.
pub(crate) fn startup_entries() -> Vec<(String, String)> {
    ALL_LOCS
        .into_iter()
        .flat_map(list_loc)
        .map(|i| (i.name, i.command))
        .collect()
}

/// (nome do pacote, `DisplayName` cru) dos apps da Store instalados para o usuário, lidos do registro
/// (`Repository\Packages`, sem PowerShell). Só leitura; usado pelo Deep Scan.
pub(crate) fn store_package_names() -> Vec<(String, Option<String>)> {
    read_packages(&RegKey::predef(HKEY_CURRENT_USER), APPX_REPO)
        .into_values()
        .map(|p| (p.name, p.display))
        .collect()
}

fn find_item(loc: Loc, entry: &str) -> Option<StartupItem> {
    let id = make_id(loc, entry);
    list_loc(loc).into_iter().find(|i| i.id == id)
}

/// O item mudou desde que a lista foi lida (o id interno, ex. `hkcu_run|Nome`, não diz nada ao usuário).
fn item_not_found() -> AppError {
    AppError::Msg(t!("apps.startup.itemNotFound").into_owned())
}

fn set_startup_enabled(id: &str, enabled: bool) -> AppResult<StartupItem> {
    if let Some(rest) = id.strip_prefix(STORE_ID_PREFIX) {
        return set_store_startup_enabled(rest, enabled);
    }
    let (loc, entry) = parse_id(id).ok_or_else(item_not_found)?;
    let item = find_item(loc, entry).ok_or_else(item_not_found)?;
    if item.enabled == enabled {
        return Ok(item);
    }
    // Itens de anti-cheat/Steam: nunca desativar. Reativar é permitido (só ajuda o anti-cheat).
    if item.protected && !enabled {
        return Err(AppError::AntiCheatProtected(
            t!("apps.startup.protectedDetail", name = item.name).into_owned(),
        ));
    }
    if loc.is_machine() {
        crate::util::require_admin()?;
    }
    let path = loc.approved_path();
    safety::ensure_registry_allowed(&path)?;

    let (key, _) = loc.approved_root().create_subkey(&path).map_err(registry::map_err)?;
    let value = RegValue {
        bytes: approved_bytes_for(enabled, now_filetime()).into(),
        vtype: REG_BINARY,
    };
    key.set_raw_value(entry, &value).map_err(registry::map_err)?;

    find_item(loc, entry).ok_or_else(item_not_found)
}

// ===========================================================================
// Inicialização de apps da Microsoft Store (StartupTask do manifesto AppX)
// ===========================================================================
//
// Apps empacotados (Spotify, Discord, Teams da Store...) declaram `StartupTask` no manifesto. O estado
// fica em `HKCU\...\AppModel\SystemAppData\<PackageFamilyName>\<TaskId>`, DWORD `State`, com os valores
// do enum WinRT `StartupTaskState`. Ligar grava 2 (Enabled), desligar grava 1 (DisabledByUser: o app
// não consegue se religar sozinho pela API). Estados de política (3/4) nunca são alterados.

const STORE_ID_PREFIX: &str = "appx|";
const STORE_LABEL: &str = "Microsoft Store";

/// `StartupTaskState`: 0 Disabled, 1 DisabledByUser, 2 Enabled, 3 DisabledByPolicy, 4 EnabledByPolicy.
const TASK_STATE_MAX: u32 = 4;
const TASK_DISABLED_BY_POLICY: u32 = 3;
const TASK_ENABLED_BY_POLICY: u32 = 4;

fn task_state_enabled(state: u32) -> bool {
    state == safety::APPX_STARTUP_ENABLED || state == TASK_ENABLED_BY_POLICY
}

fn task_state_by_policy(state: u32) -> bool {
    state == TASK_DISABLED_BY_POLICY || state == TASK_ENABLED_BY_POLICY
}

/// Valor a gravar para ligar/desligar (nunca um estado de política).
fn task_state_for(enabled: bool) -> u32 {
    if enabled {
        safety::APPX_STARTUP_ENABLED
    } else {
        safety::APPX_STARTUP_DISABLED_BY_USER
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RawTask {
    family: String,
    task: String,
    state: u32,
}

/// Pacote principal de uma família (sem `ResourceId`), lido do `Repository\Packages`.
#[derive(Debug, Clone)]
struct PackageInfo {
    full_name: String,
    name: String,
    display: Option<String>,
    main: bool,
}

fn task_key_path(base: &str, family: &str, task: &str) -> String {
    format!(r"{base}\{family}\{task}")
}

/// `Nome_Versão_Arquitetura_RecursoId_PublisherId` -> (nome, recurso, publisherId).
fn split_full_name(full: &str) -> Option<(&str, &str, &str)> {
    let parts: Vec<&str> = full.split('_').collect();
    match parts.as_slice() {
        [name, _, _, resource, publisher] if !name.is_empty() && !publisher.is_empty() => {
            Some((name, resource, publisher))
        }
        _ => None,
    }
}

/// Tarefas de inicialização em `base\<família>\<tarefa>` (só as com `State` DWORD válido).
fn read_tasks(root: &RegKey, base: &str) -> Vec<RawTask> {
    let Ok(base_key) = root.open_subkey_with_flags(base, KEY_READ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for family in base_key.enum_keys().flatten() {
        if !safety::is_valid_package_family_name(&family) {
            continue;
        }
        let Ok(fam_key) = base_key.open_subkey_with_flags(&family, KEY_READ) else {
            continue;
        };
        for task in fam_key.enum_keys().flatten() {
            if !safety::is_valid_startup_task_id(&task) {
                continue;
            }
            let state = fam_key
                .open_subkey_with_flags(&task, KEY_READ)
                .ok()
                .and_then(|k| k.get_value::<u32, _>(safety::APPX_STARTUP_STATE_VALUE).ok());
            if let Some(state) = state.filter(|s| *s <= TASK_STATE_MAX) {
                out.push(RawTask {
                    family: family.clone(),
                    task,
                    state,
                });
            }
        }
    }
    out
}

fn read_task_state(root: &RegKey, path: &str) -> Option<u32> {
    root.open_subkey_with_flags(path, KEY_READ)
        .ok()?
        .get_value::<u32, _>(safety::APPX_STARTUP_STATE_VALUE)
        .ok()
        .filter(|s| *s <= TASK_STATE_MAX)
}

/// Grava `State` numa chave de tarefa que JÁ existe (nunca cria chave). Sem checagem de segurança:
/// quem chama passa antes por `safety::ensure_appx_startup_state_allowed`.
fn write_task_state(root: &RegKey, path: &str, state: u32) -> AppResult<()> {
    let key = root
        .open_subkey_with_flags(path, KEY_READ | KEY_SET_VALUE)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => item_not_found(),
            _ => registry::map_err(e),
        })?;
    key.set_value(safety::APPX_STARTUP_STATE_VALUE, &state)
        .map_err(registry::map_err)
}

/// Família (minúsculas) -> pacote principal instalado.
fn read_packages(root: &RegKey, base: &str) -> std::collections::HashMap<String, PackageInfo> {
    let mut map: std::collections::HashMap<String, PackageInfo> = std::collections::HashMap::new();
    let Ok(repo) = root.open_subkey_with_flags(base, KEY_READ) else {
        return map;
    };
    for full in repo.enum_keys().flatten() {
        let Some((name, resource, publisher)) = split_full_name(&full) else {
            continue;
        };
        let family = format!("{name}_{publisher}").to_ascii_lowercase();
        let main = resource.is_empty();
        if map.get(&family).is_some_and(|p| p.main || !main) {
            continue;
        }
        let name = name.to_string();
        let display = repo
            .open_subkey_with_flags(&full, KEY_READ)
            .ok()
            .and_then(|k| k.get_value::<String, _>("DisplayName").ok());
        map.insert(
            family,
            PackageInfo {
                full_name: full,
                name,
                display,
                main,
            },
        );
    }
    map
}

/// Fonte para `SHLoadIndirectString` (`@{PackageFullName?ms-resource://...}`); `None` = texto comum.
fn indirect_source(display: &str, full_name: &str, name: &str) -> Option<String> {
    if display.starts_with("@{") {
        return Some(display.to_string());
    }
    let res = display
        .get(..12)
        .filter(|p| p.eq_ignore_ascii_case("ms-resource:"))
        .map(|_| &display[12..])?;
    let uri = if res.starts_with("//") {
        format!("ms-resource:{res}")
    } else if let Some(abs) = res.strip_prefix('/') {
        format!("ms-resource://{name}/{abs}")
    } else if res.contains('/') {
        format!("ms-resource://{name}/{res}")
    } else {
        format!("ms-resource://{name}/Resources/{res}")
    };
    Some(format!("@{{{full_name}?{uri}}}"))
}

fn load_indirect_string(source: &str) -> Option<String> {
    use windows::Win32::UI::Shell::SHLoadIndirectString;
    use windows::core::HSTRING;
    let mut buf = vec![0u16; 1024];
    // SAFETY: string terminada em zero e buffer do tamanho informado; erro vira `None`.
    unsafe { SHLoadIndirectString(&HSTRING::from(source), &mut buf, None) }.ok()?;
    let s = from_wide_nul(&buf);
    let s = s.trim();
    (!s.is_empty() && !s.starts_with("ms-resource:") && !s.starts_with("@{")).then(|| s.to_string())
}

/// Nome do app: o amigável conhecido (`KNOWN_APPS`, no idioma atual), senão o `DisplayName` do pacote, senão o nome do pacote.
fn store_app_name(pkg: &PackageInfo) -> String {
    if let Some((_, friendly, _)) = KNOWN_APPS.iter().find(|(p, _, _)| pattern_matches(p, &pkg.name)) {
        return friendly.text();
    }
    pkg.display
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .and_then(|d| match indirect_source(d, &pkg.full_name, &pkg.name) {
            Some(src) => load_indirect_string(&src),
            None => Some(d.to_string()),
        })
        .unwrap_or_else(|| pkg.name.clone())
}

fn store_item(t: &RawTask, pkg: &PackageInfo) -> StartupItem {
    store_item_named(t, store_app_name(pkg))
}

fn store_item_named(t: &RawTask, name: String) -> StartupItem {
    let command = t!("apps.startup.storeTask", family = t.family, task = t.task).into_owned();
    let key = task_key_path(safety::APPX_SYSTEM_APP_DATA, &t.family, &t.task);
    StartupItem {
        id: format!("{STORE_ID_PREFIX}{}\\{}", t.family, t.task),
        // Mesmo critério dos outros itens + o da porta de escrita (que recusaria a chave).
        protected: is_protected_startup(&name, &command)
            || is_protected_startup(&t.family, "")
            || safety::is_protected_registry(&key),
        name,
        command,
        location: STORE_LABEL.to_string(),
        enabled: task_state_enabled(t.state),
        managed_by_policy: task_state_by_policy(t.state),
    }
}

/// Só tarefas de pacotes instalados (chaves órfãs de apps removidos ficam de fora).
fn store_items(tasks: &[RawTask], packages: &std::collections::HashMap<String, PackageInfo>) -> Vec<StartupItem> {
    tasks
        .iter()
        .filter_map(|t| packages.get(&t.family.to_ascii_lowercase()).map(|p| store_item(t, p)))
        .collect()
}

fn list_store_startup() -> Vec<StartupItem> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let tasks = read_tasks(&hkcu, safety::APPX_SYSTEM_APP_DATA);
    if tasks.is_empty() {
        return Vec::new();
    }
    store_items(&tasks, &read_packages(&hkcu, APPX_REPO))
}

fn find_store_item(hkcu: &RegKey, family: &str, task: &str) -> Option<StartupItem> {
    let path = task_key_path(safety::APPX_SYSTEM_APP_DATA, family, task);
    let raw = RawTask {
        family: family.to_string(),
        task: task.to_string(),
        state: read_task_state(hkcu, &path)?,
    };
    let packages = read_packages(hkcu, APPX_REPO);
    packages.get(&family.to_ascii_lowercase()).map(|p| store_item(&raw, p))
}

fn set_store_startup_enabled(rest: &str, enabled: bool) -> AppResult<StartupItem> {
    let (family, task) = rest.split_once('\\').ok_or_else(item_not_found)?;
    if !safety::is_valid_package_family_name(family) || !safety::is_valid_startup_task_id(task) {
        return Err(item_not_found());
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let item = find_store_item(&hkcu, family, task).ok_or_else(item_not_found)?;
    if item.enabled == enabled {
        return Ok(item);
    }
    if item.managed_by_policy {
        return Err(AppError::Msg(
            t!("apps.startup.managedByPolicy", name = item.name).into_owned(),
        ));
    }
    // Itens de anti-cheat/Steam: nunca desativar. Reativar é permitido (só ajuda o anti-cheat).
    if item.protected && !enabled {
        return Err(AppError::AntiCheatProtected(
            t!("apps.startup.protectedDetail", name = item.name).into_owned(),
        ));
    }
    let path = task_key_path(safety::APPX_SYSTEM_APP_DATA, family, task);
    let state = task_state_for(enabled);
    safety::ensure_appx_startup_state_allowed(
        crate::util::registry::Hive::Hkcu,
        &path,
        safety::APPX_STARTUP_STATE_VALUE,
        state,
    )?;
    write_task_state(&hkcu, &path, state)?;
    find_store_item(&hkcu, family, task).ok_or_else(item_not_found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_parsing() {
        assert!(approved_bytes_enabled(None));
        assert!(approved_bytes_enabled(Some(&[])));
        assert!(approved_bytes_enabled(Some(&[0x02, 0, 0, 0])));
        assert!(approved_bytes_enabled(Some(&[0x06, 0, 0, 0])));
        assert!(!approved_bytes_enabled(Some(&[0x03, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8])));
        assert!(!approved_bytes_enabled(Some(&[0x07])));
    }

    #[test]
    fn approved_writing() {
        let on = approved_bytes_for(true, 123);
        assert_eq!(on.len(), 12);
        assert_eq!(on[0], 0x02);
        assert!(on[1..].iter().all(|b| *b == 0));
        let off = approved_bytes_for(false, 0x0102030405060708);
        assert_eq!(off[0], 0x03);
        assert_eq!(&off[4..12], &0x0102030405060708u64.to_le_bytes());
        assert!(approved_bytes_enabled(Some(&on)));
        assert!(!approved_bytes_enabled(Some(&off)));
    }

    #[test]
    fn startup_files_and_approved_keys() {
        for f in ["App.lnk", "a.EXE", "run.bat", "x.cmd", "script.vbs", "site.url"] {
            assert!(is_startup_file(f), "{f}");
        }
        assert!(!is_startup_file("desktop.ini"));
        assert!(!is_startup_file("notes.txt"));
        let base = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
        assert_eq!(Loc::HkcuRun.approved_path(), format!(r"{base}\Run"));
        assert_eq!(Loc::HklmRun.approved_path(), format!(r"{base}\Run"));
        assert_eq!(Loc::HklmRun32.approved_path(), format!(r"{base}\Run32"));
        assert_eq!(Loc::UserFolder.approved_path(), format!(r"{base}\StartupFolder"));
        assert_eq!(Loc::CommonFolder.approved_path(), format!(r"{base}\StartupFolder"));
        // Máquina (HKLM) x usuário (HKCU).
        for loc in ALL_LOCS {
            let machine = matches!(loc, Loc::HklmRun | Loc::HklmRun32 | Loc::CommonFolder);
            assert_eq!(loc.is_machine(), machine, "{loc:?}");
            let expected = if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
            assert_eq!(loc.approved_root().raw_handle(), expected, "{loc:?}");
        }
    }

    #[test]
    fn ids_roundtrip() {
        let id = make_id(Loc::HklmRun32, "Foo|Bar");
        assert_eq!(parse_id(&id), Some((Loc::HklmRun32, "Foo|Bar")));
        assert_eq!(parse_id("nope|x"), None);
        assert_eq!(parse_id("hkcu_run|"), None);
        assert_eq!(parse_id("hkcu_run"), None);
    }

    #[test]
    fn bloat_classification() {
        // Sem set_locale, os testes rodam em inglês.
        assert_eq!(
            classify_app("Microsoft.BingNews"),
            ("News (Microsoft Start)".into(), true)
        );
        assert_eq!(
            classify_app("Microsoft.GamingApp").0,
            "Xbox",
            "nome de produto não muda"
        );
        assert!(classify_app("Microsoft.549981C3F5F10").1);
        assert!(classify_app("king.com.CandyCrushSaga").1);
        assert!(!classify_app("Microsoft.XboxGamingOverlay").1);
        assert!(!classify_app("Microsoft.GamingApp").1);
        assert_eq!(classify_app("Some.Unknown"), ("Some.Unknown".into(), false));
        assert!(is_never_remove("Microsoft.XboxIdentityProvider"));
        assert!(is_never_remove("Microsoft.GamingServices"));
        assert!(is_never_remove("Microsoft.VCLibs.140.00.UWPDesktop"));
        assert!(is_never_remove("Microsoft.DesktopAppInstaller"));
        assert!(is_never_remove("microsoft.windowsstore"));
        assert!(!is_never_remove("Microsoft.BingNews"));
        assert!(is_never_remove("AdvancedMicroDevicesInc-RSXCM"));
        assert!(is_never_remove("AdvancedMicroDevicesInc-2.AMDRadeonSoftware"));
        assert!(is_never_remove("NVIDIACorp.NVIDIAControlPanel"));
        assert!(is_never_remove("AppUp.IntelGraphicsExperience"));
        assert!(is_never_remove("RealtekSemiconductorCorp.RealtekAudioControl"));
        assert!(!classify_app("MSTeams").1);
        assert!(!classify_app("Microsoft.ZuneMusic").1);
        // Nenhum item recomendado pode estar na lista de nunca remover.
        for (p, _, rec) in KNOWN_APPS {
            if *rec {
                assert!(!is_never_remove(p.trim_end_matches('*')), "{p}");
            }
        }
    }

    #[test]
    fn publisher_short() {
        assert_eq!(
            short_publisher(
                "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond",
                "Microsoft.BingNews"
            ),
            "Microsoft Corporation"
        );
        assert_eq!(
            short_publisher("CN=\"Anthropic, PBC\", O=\"Anthropic, PBC\"", "Claude"),
            "Anthropic, PBC"
        );
        assert_eq!(
            short_publisher("CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B", "OpenAI.Codex"),
            "OpenAI"
        );
    }

    #[test]
    fn remove_summary_omits_zero_failures_on_full_success() {
        let single = format_remove_result(1, &[], &[]);
        assert!(single.ok);
        assert_eq!(single.message, "1 removed.");
        assert_eq!(
            t!("apps.remove.summaryOk_one", locale = "pt-BR", removed = 1),
            "1 removido."
        );

        let many = format_remove_result(3, &[], &[]);
        assert!(many.ok);
        assert_eq!(many.message, "3 removed.");
        assert_eq!(
            t!("apps.remove.summaryOk_other", locale = "pt-BR", removed = 3),
            "3 removidos."
        );

        let partial = format_remove_result(2, &["News: error".into()], &[]);
        assert!(partial.ok);
        assert_eq!(partial.message, "2 removed, 1 failed. News: error");

        let failed = format_remove_result(0, &["News: error".into()], &[]);
        assert!(!failed.ok);
        assert_eq!(failed.message, "0 removed, 1 failed. News: error");
    }

    #[test]
    fn appx_script_reports_failure_then_success_with_progress() {
        let packages = [("Fake.Fail", "First".into()), ("Fake.Success", "Second".into())];
        let (mut progress, received) = crate::progress::capture();
        let result = run_remove_script(&fake_remove_script(&packages), &packages, vec![], &mut progress).unwrap();
        assert!(result.ok);
        assert_eq!(result.message, "1 removed, 1 failed. First: fake failure");
        let updates = received.lock().unwrap();
        let steps: Vec<_> = updates
            .iter()
            .map(|event| (event["itemsDone"].as_u64(), event["itemsTotal"].as_u64()))
            .collect();
        assert_eq!(steps, [(Some(0), Some(2)), (Some(1), Some(2)), (Some(2), Some(2))]);
    }

    #[test]
    fn appx_script_keeps_completed_outcomes_when_powershell_exits() {
        let packages = [
            ("Fake.Fail", "First".into()),
            ("Fake.Success", "Second".into()),
            ("Fake.Exit", "Third".into()),
            ("Fake.Success", "Fourth".into()),
        ];
        let mut progress = Reporter::new("test", None);
        let result = run_remove_script(&fake_remove_script(&packages), &packages, vec![], &mut progress).unwrap();
        assert!(result.ok);
        assert_eq!(
            result.message,
            "1 removed, 1 failed, 2 not confirmed. First: fake failure; Third: removal not confirmed; Fourth: removal not confirmed"
        );
        assert_eq!(progress.item_counts(), (Some(2), Some(4)));
    }

    fn fake_remove_script(packages: &[(&str, String)]) -> String {
        let ids: Vec<_> = packages.iter().map(|(id, _)| *id).collect();
        // Invoke the function's script block directly, without command lookup or module autoloading.
        format!(
            r#"Import-Module Microsoft.PowerShell.Utility
            $PSModuleAutoLoadingPreference = 'None'
            function Remove-AppxPackage {{
                [CmdletBinding()]
                param([string] $Package)
                switch ($Package) {{
                    'Fake.Fail' {{
                        Start-Sleep -Milliseconds 200
                        Write-Error 'fake failure'
                    }}
                    'Fake.Success' {{ return }}
                    'Fake.Exit' {{ exit 23 }}
                    default {{ throw "Unexpected package $Package" }}
                }}
            }}
            $removePackage = ${{function:Remove-AppxPackage}}
            if ($null -eq $removePackage) {{ throw 'Missing fake Remove-AppxPackage function' }}
            {}"#,
            remove_script(&ids)
        )
    }

    #[test]
    fn package_name_validation() {
        assert!(is_valid_package_full_name(
            "Microsoft.BingNews_4.55.62231.0_x64__8wekyb3d8bbwe"
        ));
        assert!(!is_valid_package_full_name("x'; Remove-Item C:\\ -Recurse; '"));
        assert!(!is_valid_package_full_name(""));
    }

    #[test]
    fn startup_protection() {
        assert!(is_protected_startup(
            "Steam",
            r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#
        ));
        assert!(is_protected_startup("FACEIT", r"C:\Program Files\FACEIT\faceit.exe"));
        assert!(is_protected_startup(
            "RiotClient",
            r"C:\Riot Games\RiotClientServices.exe"
        ));
        assert!(is_protected_startup(
            "Tray",
            r"C:\Program Files\Riot Vanguard\vgtray.exe"
        ));
        assert!(!is_protected_startup(
            "Discord",
            r"C:\Users\x\AppData\Local\Discord\Update.exe --processStart Discord.exe"
        ));
    }

    #[test]
    fn lnk_target_formatting() {
        assert_eq!(
            format_lnk_target(r"C:\Tools\app.exe", ""),
            Some(r"C:\Tools\app.exe".into())
        );
        assert_eq!(
            format_lnk_target(r"C:\Program Files\App\app.exe", " --minimized "),
            Some(r#""C:\Program Files\App\app.exe" --minimized"#.into())
        );
        assert_eq!(
            format_lnk_target(r#""C:\Program Files\App\app.exe""#, "-x"),
            Some(r#""C:\Program Files\App\app.exe" -x"#.into())
        );
        assert_eq!(format_lnk_target("  ", "--flag"), None);
        assert_eq!(format_lnk_target("", ""), None);
    }

    #[test]
    fn startup_file_fallback() {
        let lnk = std::path::Path::new(r"C:\Users\x\Startup\App.lnk");
        assert_eq!(startup_file_command(lnk, None), r"C:\Users\x\Startup\App.lnk");
        assert_eq!(
            startup_file_command(lnk, Some(r"C:\App\app.exe".into())),
            r"C:\App\app.exe"
        );
        // Arquivo inexistente/inválido: não resolve e não entra em pânico.
        let reader = LnkReader::new();
        assert_eq!(
            reader.target(std::path::Path::new(r"C:\definitely\missing\nope.lnk")),
            None
        );
        let not_lnk = crate::cleanup::fsutil::tests::TempFile::new("not-lnk", "not-a-shortcut.lnk");
        std::fs::write(&not_lnk, b"not a shortcut").unwrap();
        assert_eq!(reader.target(&not_lnk), None);
    }

    /// Cria um .lnk temporário (pasta temp) e confere que o alvo + argumentos são lidos.
    #[test]
    fn lnk_roundtrip_temp() {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};

        let reader = LnkReader::new();
        let dir = crate::cleanup::fsutil::tests::TempDir::new("lnk");
        let lnk = dir.join("Test App.lnk");
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(r"%SystemRoot%\System32\notepad.exe"))
                .unwrap();
            link.SetArguments(&HSTRING::from("/A \"some file.txt\"")).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(lnk.as_os_str()), true).unwrap();
        }
        let target = reader.target(&lnk);
        let target = target.expect("alvo resolvido");
        assert!(!target.contains('%'), "{target}");
        assert!(
            target.to_ascii_lowercase().contains(r"\system32\notepad.exe"),
            "{target}"
        );
        assert!(target.ends_with(" /A \"some file.txt\""), "{target}");
    }

    /// Toda chave de `KNOWN_APPS` existe nos dois idiomas (um erro de digitação mostraria a chave crua).
    #[test]
    fn known_app_keys_are_translated() {
        for (pattern, friendly, _) in KNOWN_APPS {
            if let K(key) = friendly {
                for locale in crate::i18n::SUPPORTED_LOCALES {
                    assert!(
                        crate::_rust_i18n_try_translate(locale, key).is_some(),
                        "{pattern}: falta `{key}` em {locale}"
                    );
                }
            }
        }
        assert_eq!(K("apps.known.calculator").text(), "Calculator", "padrão dos testes: en");
        assert_eq!(t!("apps.known.calculator", locale = "pt-BR"), "Calculadora");
        assert_eq!(
            Loc::UserFolder.label(),
            "Startup folder",
            "origem traduzida (en nos testes)"
        );
        assert_eq!(
            t!("apps.startup.location.userFolder", locale = "pt-BR"),
            "Pasta Inicializar"
        );
    }

    #[test]
    fn store_task_states() {
        // StartupTaskState: 0 Disabled, 1 DisabledByUser, 2 Enabled, 3 DisabledByPolicy, 4 EnabledByPolicy.
        let enabled: Vec<bool> = (0..=4).map(task_state_enabled).collect();
        assert_eq!(enabled, [false, false, true, false, true]);
        let policy: Vec<bool> = (0..=4).map(task_state_by_policy).collect();
        assert_eq!(policy, [false, false, false, true, true]);
        assert_eq!(task_state_for(true), 2);
        assert_eq!(task_state_for(false), 1, "desligar = desligado pelo usuário");
    }

    #[test]
    fn store_names_and_items() {
        assert_eq!(
            split_full_name("Microsoft.WindowsTerminal_1.24.11911.0_x64__8wekyb3d8bbwe"),
            Some(("Microsoft.WindowsTerminal", "", "8wekyb3d8bbwe"))
        );
        assert_eq!(
            split_full_name("Microsoft.WindowsTerminal_1.24.11911.0_neutral_split.scale-100_8wekyb3d8bbwe"),
            Some(("Microsoft.WindowsTerminal", "split.scale-100", "8wekyb3d8bbwe"))
        );
        assert_eq!(split_full_name("semPartes"), None);
        assert_eq!(split_full_name("_1_x64__pub"), None);

        let full = "Microsoft.WindowsTerminal_1.24.11911.0_x64__8wekyb3d8bbwe";
        let name = "Microsoft.WindowsTerminal";
        assert_eq!(indirect_source("Terminal", full, name), None);
        assert_eq!(
            indirect_source("ms-resource:AppStoreName", full, name).unwrap(),
            format!("@{{{full}?ms-resource://{name}/Resources/AppStoreName}}")
        );
        assert_eq!(
            indirect_source("ms-resource:Strings/AppName", full, name).unwrap(),
            format!("@{{{full}?ms-resource://{name}/Strings/AppName}}")
        );
        assert_eq!(
            indirect_source("ms-resource://Outro/Resources/X", full, name).unwrap(),
            format!("@{{{full}?ms-resource://Outro/Resources/X}}")
        );
        assert_eq!(
            indirect_source("@{x?ms-resource://y/z}", full, name).as_deref(),
            Some("@{x?ms-resource://y/z}")
        );

        let pkg = |name: &str, display: Option<&str>| PackageInfo {
            full_name: format!("{name}_1.0.0.0_x64__abc"),
            name: name.into(),
            display: display.map(String::from),
            main: true,
        };
        // Nome amigável conhecido > DisplayName > nome do pacote.
        assert_eq!(
            store_app_name(&pkg("SpotifyAB.SpotifyMusic", Some("Spotify Music"))),
            "Spotify"
        );
        assert_eq!(store_app_name(&pkg("Foo.Bar", Some(" Meu App "))), "Meu App");
        assert_eq!(store_app_name(&pkg("Foo.Bar", None)), "Foo.Bar");
        assert_eq!(store_app_name(&pkg("Foo.Bar", Some(""))), "Foo.Bar");

        let raw = |family: &str, state: u32| RawTask {
            family: family.into(),
            task: "Startup".into(),
            state,
        };
        let item = store_item_named(&raw("Foo.Bar_abc", 2), "Meu App".into());
        assert_eq!(item.id, r"appx|Foo.Bar_abc\Startup");
        assert_eq!(item.location, "Microsoft Store");
        assert!(item.enabled && !item.managed_by_policy && !item.protected);
        let off = store_item_named(&raw("Foo.Bar_abc", 1), "Meu App".into());
        assert!(!off.enabled && !off.managed_by_policy);
        let pol = store_item_named(&raw("Foo.Bar_abc", 4), "Meu App".into());
        assert!(pol.enabled && pol.managed_by_policy);
        // Anti-cheat/Steam: pelo nome ou pela família.
        assert!(store_item_named(&raw("Foo.Bar_abc", 2), "FACEIT".into()).protected);
        assert!(store_item_named(&raw("Valve.Steam_abc", 2), "Cliente".into()).protected);
        assert!(store_item_named(&raw("Riot.Vanguard_abc", 2), "Tray".into()).protected);
    }

    #[test]
    fn store_ids_are_validated_before_touching_anything() {
        for rest in [
            "",
            "semBarra",
            r"a b_c\Startup",
            r"Foo_abc\..",
            r"Foo_abc\",
            r"\Startup",
        ] {
            let err = set_store_startup_enabled(rest, false).unwrap_err();
            assert_eq!(err.to_string(), t!("apps.startup.itemNotFound"), "{rest}");
        }
        // Formato válido, mas a tarefa não existe neste PC (só leitura).
        assert!(set_startup_enabled(r"appx|FreeBoost.Inexistente_0000000000000\Nada", true).is_err());
    }

    /// Lê e grava tarefas numa cópia falsa da estrutura em `HKCU\Software\FreeBoostTest` (nunca no real).
    #[test]
    fn store_tasks_sandbox_roundtrip() {
        use crate::util::registry::Hive;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let base = format!(r"{}\appx-{}", safety::TEST_REGISTRY_SANDBOX, std::process::id());
        let apps = format!(r"{base}\SystemAppData");
        let repo = format!(r"{base}\Packages");
        let mk = |path: &str| {
            safety::ensure_test_registry_sandbox(Hive::Hkcu, path).unwrap();
            hkcu.create_subkey(path).unwrap().0
        };
        mk(&format!(r"{apps}\Foo.App_abc\Startup"))
            .set_value("State", &0u32)
            .unwrap();
        mk(&format!(r"{apps}\Pol.App_abc\Task"))
            .set_value("State", &4u32)
            .unwrap();
        mk(&format!(r"{apps}\Old.App_abc\Task"))
            .set_value("State", &2u32)
            .unwrap(); // desinstalado
        mk(&format!(r"{apps}\Foo.App_abc\Schemas"))
            .set_value("Other", &1u32)
            .unwrap();
        mk(&format!(r"{apps}\Bad.App_abc\Weird"))
            .set_value("State", &9u32)
            .unwrap();
        mk(&format!(r"{apps}\SemPublisher\Task"))
            .set_value("State", &2u32)
            .unwrap();
        mk(&format!(r"{apps}\Txt.App_abc\Task"))
            .set_value("State", &"2")
            .unwrap();
        mk(&format!(r"{repo}\Foo.App_1.0.0.0_x64__abc"))
            .set_value("DisplayName", &"Meu App")
            .unwrap();
        mk(&format!(r"{repo}\Foo.App_1.0.0.0_neutral_split.scale-100_abc"))
            .set_value("DisplayName", &"Errado")
            .unwrap();
        mk(&format!(r"{repo}\Pol.App_2.0.0.0_x64__abc"))
            .set_value("DisplayName", &"Política")
            .unwrap();

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut tasks = read_tasks(&hkcu, &apps);
            tasks.sort_by(|a, b| a.family.cmp(&b.family));
            let got: Vec<(&str, &str, u32)> = tasks
                .iter()
                .map(|t| (t.family.as_str(), t.task.as_str(), t.state))
                .collect();
            assert_eq!(
                got,
                [
                    ("Foo.App_abc", "Startup", 0),
                    ("Old.App_abc", "Task", 2),
                    ("Pol.App_abc", "Task", 4)
                ]
            );

            let packages = read_packages(&hkcu, &repo);
            assert_eq!(
                packages["foo.app_abc"].display.as_deref(),
                Some("Meu App"),
                "pacote principal"
            );
            let items = store_items(&tasks, &packages);
            let names: Vec<(&str, bool, bool)> = items
                .iter()
                .map(|i| (i.name.as_str(), i.enabled, i.managed_by_policy))
                .collect();
            assert_eq!(names, [("Meu App", false, false), ("Política", true, true)]);

            // Grava só o State de uma chave que já existe.
            let task = format!(r"{apps}\Foo.App_abc\Startup");
            for state in [task_state_for(true), task_state_for(false)] {
                write_task_state(&hkcu, &task, state).unwrap();
                assert_eq!(read_task_state(&hkcu, &task), Some(state));
            }
            let missing = format!(r"{apps}\Foo.App_abc\NaoExiste");
            assert!(write_task_state(&hkcu, &missing, 2).is_err());
            assert!(hkcu.open_subkey(&missing).is_err(), "nunca cria chave");
            // A porta de segurança recusa a mesma escrita fora do SystemAppData real.
            assert!(safety::ensure_appx_startup_state_allowed(Hive::Hkcu, &task, "State", 2).is_err());
        }));

        let _ = hkcu.delete_subkey_all(&base);
        let _ = hkcu.delete_subkey(safety::TEST_REGISTRY_SANDBOX);
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
    }

    /// Só faz o parse do script de remoção no PowerShell (não executa nada).
    #[test]
    #[ignore]
    fn live_remove_script_parses() {
        let script = remove_script(&["A.B_1.0.0.0_x64__abc", "C.D_2.0.0.0_neutral_~_xyz"]);
        let check = format!(
            "$e = $null; $null = [System.Management.Automation.Language.Parser]::ParseInput('{}', [ref]$null, [ref]$e); $e.Count",
            script.replace('\'', "''")
        );
        assert_eq!(crate::util::run_powershell(&check).unwrap().trim(), "0");
    }

    /// Somente leitura: lista apps e itens de inicialização desta máquina.
    #[test]
    #[ignore]
    fn live_lists() {
        let t = std::time::Instant::now();
        let apps = list_apps().unwrap();
        println!("{} apps em {:?}", apps.len(), t.elapsed());
        for a in &apps {
            println!(
                "  [{}] {} | {} | {}",
                if a.recommended_remove { "x" } else { " " },
                a.name,
                a.publisher,
                a.id
            );
        }
        let t = std::time::Instant::now();
        let items = list_startup();
        println!("{} itens de inicialização em {:?}", items.len(), t.elapsed());
        for i in &items {
            println!(
                "  {} | {} | on={} prot={} | {} | {}",
                i.name, i.location, i.enabled, i.protected, i.id, i.command
            );
        }
    }
}
