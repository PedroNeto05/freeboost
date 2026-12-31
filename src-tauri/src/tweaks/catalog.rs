//! Catálogo de tweaks (dados). Os textos (nome, descrição, detalhes, aviso de anti-cheat) ficam em
//! `locales/catalog.yml` e são traduzidos com `t!` a cada chamada de `catalog()`, no idioma atual.

use rust_i18n::t;
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};

use crate::util::registry::Hive::{self, Hkcu, Hklm};

use super::regspec::{RegSpec, dw, sz};
use super::{RiskLevel, TweakCategory as C, TweakKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Custom {
    WindowedOpt,
    UltimatePower,
    ServicesManual,
    Hibernation,
    DefenderRealtime,
    ClassicContextMenu,
    CoreIsolation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    FlushDns,
    PurgeStandby,
    DiskCleanup,
    SsdTrim,
    RepairSystem,
    NetworkReset,
    RemoveOneDrive,
    SyncTime,
}

/// Efeito "ao vivo" depois de aplicar/reverter (para não precisar reiniciar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Post {
    None,
    /// WM_SETTINGCHANGE "ImmersiveColorSet" (tema claro/escuro, transparência).
    Theme,
    /// WM_SETTINGCHANGE genérico (Explorer relê configurações).
    Settings,
    /// SPI_SETMOUSE com os valores do registro.
    Mouse,
    /// SPI_SETMENUSHOWDELAY com o valor do registro.
    MenuDelay,
    /// Ressincroniza o relógio com o servidor de horário (w32tm), sem falhar se não der.
    TimeSync,
}

#[derive(Debug, Clone)]
pub enum Imp {
    Reg(Vec<RegSpec>),
    Custom(Custom),
    Action(Action),
}

/// Um tweak/ferramenta. Os textos já vêm traduzidos no idioma do momento em que `catalog()` rodou
/// (o catálogo é montado a cada chamada; nunca guarde um `Def` em cache).
#[derive(Debug, Clone)]
pub struct Def {
    pub id: &'static str,
    pub name: String,
    pub description: String,
    pub details: String,
    pub categories: Vec<C>,
    pub risk: RiskLevel,
    pub anticheat_warning: Option<String>,
    pub requires_restart: bool,
    pub recommended: bool,
    admin: bool,
    pub post: Post,
    pub imp: Imp,
}

/// Campos de texto de cada tweak em `locales/catalog.yml`.
const TEXT_FIELDS: [&str; 3] = ["name", "description", "details"];

/// Chave de um texto do tweak: `catalog.<id em camelCase>.<campo>` ("game-mode" -> `catalog.gameMode.name`).
fn text_key(id: &str, field: &str) -> String {
    let mut camel = String::with_capacity(id.len());
    let mut upper = false;
    for c in id.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            camel.extend(c.to_uppercase());
            upper = false;
        } else {
            camel.push(c);
        }
    }
    format!("catalog.{camel}.{field}")
}

impl Def {
    /// Textos de `locales/catalog.yml` (ver `text_key`), no idioma atual.
    fn new(id: &'static str, cats: &[C], imp: Imp) -> Self {
        let [name, description, details] = TEXT_FIELDS.map(|f| t!(text_key(id, f)).into_owned());
        Self::with_texts(id, name, description, details, cats, imp)
    }

    /// Sem descrição na linha: a explicação fica só no popover de informações (`details`).
    fn new_without_description(id: &'static str, cats: &[C], imp: Imp) -> Self {
        let name = t!(text_key(id, "name")).into_owned();
        let details = t!(text_key(id, "details")).into_owned();
        Self::with_texts(id, name, String::new(), details, cats, imp)
    }

    fn with_texts(id: &'static str, name: String, description: String, details: String, cats: &[C], imp: Imp) -> Self {
        Self {
            id,
            name,
            description,
            details,
            categories: cats.to_vec(),
            risk: RiskLevel::Safe,
            anticheat_warning: None,
            requires_restart: false,
            recommended: false,
            admin: false,
            post: Post::None,
            imp,
        }
    }
    fn rec(mut self) -> Self {
        self.recommended = true;
        self
    }
    fn restart(mut self) -> Self {
        self.requires_restart = true;
        self
    }
    fn admin(mut self) -> Self {
        self.admin = true;
        self
    }
    fn caution(mut self) -> Self {
        self.risk = RiskLevel::Caution;
        self
    }
    /// `warning_key`: chave do aviso de anti-cheat (`WARN_*`).
    fn dangerous(mut self, warning_key: &'static str) -> Self {
        self.risk = RiskLevel::Dangerous;
        self.anticheat_warning = Some(t!(warning_key).into_owned());
        self
    }
    fn post(mut self, p: Post) -> Self {
        self.post = p;
        self
    }

    pub fn kind(&self) -> TweakKind {
        match self.imp {
            Imp::Action(_) => TweakKind::Action,
            _ => TweakKind::Toggle,
        }
    }

    /// Admin se marcado explicitamente ou se alguma spec escreve em HKLM.
    pub fn requires_admin(&self) -> bool {
        self.admin || matches!(&self.imp, Imp::Reg(specs) if specs.iter().any(|s| s.hive == Hive::Hklm))
    }
}

fn reg(specs: Vec<RegSpec>) -> Imp {
    Imp::Reg(specs)
}

const MMCSS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const MMCSS_GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const TCPIP_IFACES: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
const SERIALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize";
const POLICIES_SYSTEM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const WU_POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
/// Galeria e Início do painel de navegação do Explorer (Windows 11), sobrepostos no usuário atual.
const CLSID_GALLERY: &str = r"Software\Classes\CLSID\{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}";
const CLSID_HOME: &str = r"Software\Classes\CLSID\{f874310e-b6b7-47dc-bc84-b9e6b38f5903}";

/// Avisos de anti-cheat (`anticheat_warning`): chaves de `locales/catalog.yml`.
const WARN_HVCI: &str = "catalog.warnings.hvci";
const WARN_DEFENDER: &str = "catalog.warnings.defender";
#[cfg(test)]
const WARNINGS: [&str; 2] = [WARN_HVCI, WARN_DEFENDER];

/// A mesma definição serve para a interface ativa e para validar o backup depois que ela sumir.
fn interface_values(name: &str) -> Option<[RegSpec; 2]> {
    let guid = name.strip_prefix('{')?.strip_suffix('}')?;
    if guid.len() != 36 || super::custom::find_guid(guid).is_none() {
        return None;
    }
    let path = format!(r"{TCPIP_IFACES}\{name}");
    Some(["TcpAckFrequency", "TCPNoDelay"].map(|v| dw(Hklm, &path, v, 1, None).optional()))
}

/// Destinos que o mesmo tweak pode ter usado em outra versão do Windows ou com outro adaptador.
pub(super) fn allows_inactive(id: &str, b: &super::backup::RegBackup) -> bool {
    match id {
        "network-optimization" => b
            .path
            .rsplit_once('\\')
            .and_then(|(_, name)| interface_values(name))
            .is_some_and(|specs| specs.iter().any(|s| s.matches_destination(b))),
        "widgets" => [true, false]
            .into_iter()
            .any(|win11| widgets_spec(win11).matches_destination(b)),
        _ => false,
    }
}

/// Valores TcpAckFrequency/TCPNoDelay para cada interface de rede ativa (com IP).
fn interface_specs() -> Vec<RegSpec> {
    let Ok(root) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(TCPIP_IFACES, KEY_READ) else {
        return Vec::new();
    };
    let has_ip = |k: &RegKey| -> bool {
        let valid = |ip: &str| {
            let ip = ip.trim();
            !ip.is_empty() && ip != "0.0.0.0"
        };
        let dhcp: Option<String> = k.get_value("DhcpIPAddress").ok();
        let static_ips: Option<Vec<String>> = k.get_value("IPAddress").ok();
        dhcp.as_deref().is_some_and(valid) || static_ips.is_some_and(|v| v.iter().any(|s| valid(s)))
    };
    let mut out = Vec::new();
    for name in root.enum_keys().filter_map(Result::ok) {
        let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else {
            continue;
        };
        if !has_ip(&k) {
            continue;
        }
        if let Some(values) = interface_values(&name) {
            out.extend(values);
        }
    }
    out
}

/// No Windows 11 o Aero Shake já vem desligado: sem o valor, conta como aplicado.
/// Ao reverter grava 0 (sacudir ligado), senão no Windows 11 nada mudaria.
fn aero_shake_spec(win11: bool) -> RegSpec {
    let spec = dw(Hkcu, ADVANCED, "DisallowShaking", 1, Some(0));
    if win11 { spec.absent_is_applied() } else { spec }
}

/// Windows 11: política "Permitir widgets". Windows 10: política "Notícias e interesses".
fn widgets_spec(win11: bool) -> RegSpec {
    if win11 {
        dw(
            Hklm,
            r"SOFTWARE\Policies\Microsoft\Dsh",
            "AllowNewsAndInterests",
            0,
            None,
        )
    } else {
        dw(
            Hklm,
            r"SOFTWARE\Policies\Microsoft\Windows\Windows Feeds",
            "EnableFeeds",
            0,
            None,
        )
    }
}

/// HAGS: com `HwSchMode` gravado, vale o registro (mesmo antes de reiniciar). Sem o valor, vale o
/// padrão do driver: em placas novas o HAGS já vem ligado, e aí conta como aplicado.
fn hags_spec(caps: Option<super::gpu::HagsCaps>) -> RegSpec {
    let spec = dw(
        Hklm,
        r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
        "HwSchMode",
        2,
        Some(1),
    );
    if caps.is_some_and(|c| c.enabled || c.enabled_by_default) {
        spec.absent_is_applied()
    } else {
        spec
    }
}

/// Tweak de registro avulso para testes de ponta a ponta (specs na chave descartável do HKCU).
#[cfg(test)]
pub fn test_reg_def(id: &'static str, specs: Vec<RegSpec>, restart: bool) -> Def {
    let text = || "Test".to_string();
    let d = Def::with_texts(id, text(), text(), text(), &[C::General], reg(specs));
    if restart { d.restart() } else { d }
}

pub fn catalog() -> Vec<Def> {
    let mut network = vec![
        dw(Hklm, MMCSS, "NetworkThrottlingIndex", 0xffff_ffff, Some(10)),
        dw(Hklm, MMCSS, "SystemResponsiveness", 10, Some(20)),
    ];
    network.extend(interface_specs());
    // Build desconhecida: assume Windows 11 (o caso mais comum).
    let win11 = super::conflicts::windows_build().is_none_or(|b| b >= super::satisfied::WIN11);

    vec![
        // ------------------------------------------------------------------ Jogos
        Def::new(
            "game-mode",
            &[C::Gaming, C::Performance],
            reg(vec![
                dw(Hkcu, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1, Some(0)).absent_is_applied(),
            ]),
        )
        .rec(),
        Def::new(
            "hags",
            &[C::Gpu, C::Gaming],
            reg(vec![hags_spec(super::gpu::hags_caps())]),
        )
        .rec()
        .restart(),
        Def::new(
            "windowed-optimizations",
            &[C::Gpu, C::Gaming],
            Imp::Custom(Custom::WindowedOpt),
        )
        .rec(),
        Def::new(
            "game-priority",
            &[C::Gaming, C::Performance],
            reg(vec![
                dw(Hklm, MMCSS_GAMES, "GPU Priority", 8, Some(8)),
                dw(Hklm, MMCSS_GAMES, "Priority", 6, Some(2)),
                sz(Hklm, MMCSS_GAMES, "Scheduling Category", "High", Some("Medium")),
                sz(Hklm, MMCSS_GAMES, "SFIO Priority", "High", Some("Normal")),
            ]),
        )
        .rec()
        .restart(),
        Def::new(
            "win32-priority",
            &[C::Performance, C::Gaming],
            reg(vec![dw(
                Hklm,
                r"SYSTEM\CurrentControlSet\Control\PriorityControl",
                "Win32PrioritySeparation",
                0x26,
                Some(2),
            )]),
        )
        .rec(),
        Def::new(
            "mouse-acceleration",
            &[C::Gaming],
            reg(vec![
                sz(Hkcu, r"Control Panel\Mouse", "MouseSpeed", "0", Some("1")),
                sz(Hkcu, r"Control Panel\Mouse", "MouseThreshold1", "0", Some("6")),
                sz(Hkcu, r"Control Panel\Mouse", "MouseThreshold2", "0", Some("10")),
            ]),
        )
        .rec()
        .post(Post::Mouse),
        Def::new(
            "game-dvr",
            &[C::Gaming, C::Performance],
            reg(vec![
                dw(Hkcu, r"System\GameConfigStore", "GameDVR_Enabled", 0, Some(1)),
                dw(
                    Hklm,
                    r"SOFTWARE\Policies\Microsoft\Windows\GameDVR",
                    "AllowGameDVR",
                    0,
                    None,
                ),
            ]),
        )
        .rec(),
        Def::new(
            "sticky-keys",
            &[C::Gaming, C::General],
            reg(vec![sz(
                Hkcu,
                r"Control Panel\Accessibility\StickyKeys",
                "Flags",
                "506",
                Some("510"),
            )]),
        )
        .rec()
        .restart(),
        Def::new(
            "filter-keys",
            &[C::Gaming, C::General],
            reg(vec![sz(
                Hkcu,
                r"Control Panel\Accessibility\Keyboard Response",
                "Flags",
                "122",
                Some("126"),
            )]),
        )
        .restart(),
        Def::new(
            "toggle-keys",
            &[C::Gaming, C::General],
            reg(vec![sz(
                Hkcu,
                r"Control Panel\Accessibility\ToggleKeys",
                "Flags",
                "58",
                Some("62"),
            )]),
        )
        .restart(),
        // ------------------------------------------------------------------ Desempenho
        Def::new(
            "ultimate-power",
            &[C::Performance, C::Gaming],
            Imp::Custom(Custom::UltimatePower),
        )
        .rec()
        .admin(),
        Def::new(
            "menu-delay",
            &[C::Performance, C::General],
            reg(vec![sz(
                Hkcu,
                r"Control Panel\Desktop",
                "MenuShowDelay",
                "0",
                Some("400"),
            )]),
        )
        .post(Post::MenuDelay),
        Def::new(
            "startup-delay",
            &[C::Performance, C::General],
            reg(vec![
                dw(Hkcu, SERIALIZE, "StartupDelayInMSec", 0, None),
                dw(Hkcu, SERIALIZE, "WaitForIdleState", 0, None).optional(),
            ]),
        ),
        Def::new(
            "fast-startup",
            &[C::General, C::Performance],
            reg(vec![dw(
                Hklm,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
                "HiberbootEnabled",
                0,
                Some(1),
            )]),
        )
        .rec(),
        Def::new(
            "hibernation",
            &[C::Performance, C::General],
            Imp::Custom(Custom::Hibernation),
        )
        .admin(),
        Def::new(
            "transparency",
            &[C::Appearance, C::Performance],
            reg(vec![dw(Hkcu, PERSONALIZE, "EnableTransparency", 0, Some(1))]),
        )
        .post(Post::Theme),
        Def::new(
            "background-apps",
            &[C::Performance, C::Privacy],
            reg(vec![dw(
                Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy",
                "LetAppsRunInBackground",
                2,
                None,
            )]),
        )
        .caution(),
        Def::new(
            "services-manual",
            &[C::Performance],
            Imp::Custom(Custom::ServicesManual),
        )
        .caution()
        .admin()
        .restart(),
        Def::new(
            "core-isolation",
            &[C::Performance, C::Gaming],
            Imp::Custom(Custom::CoreIsolation),
        )
        .admin()
        .restart()
        .dangerous(WARN_HVCI),
        Def::new(
            "defender-realtime",
            &[C::Performance],
            Imp::Custom(Custom::DefenderRealtime),
        )
        .admin()
        .dangerous(WARN_DEFENDER),
        // ------------------------------------------------------------------ Rede
        Def::new("network-optimization", &[C::Network, C::Gaming], reg(network))
            .rec()
            .restart(),
        Def::new(
            "wifi-sense",
            &[C::Privacy, C::Network],
            reg(vec![
                dw(
                    Hklm,
                    r"SOFTWARE\Microsoft\PolicyManager\default\WiFi\AllowWiFiHotSpotReporting",
                    "Value",
                    0,
                    Some(1),
                ),
                dw(
                    Hklm,
                    r"SOFTWARE\Microsoft\PolicyManager\default\WiFi\AllowAutoConnectToWiFiSenseHotspots",
                    "Value",
                    0,
                    Some(1),
                ),
            ]),
        ),
        Def::new(
            "delivery-optimization",
            &[C::Network, C::Privacy],
            reg(vec![dw(
                Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
                "DODownloadMode",
                0,
                None,
            )]),
        ),
        // ------------------------------------------------------------------ Privacidade
        Def::new(
            "telemetry",
            &[C::Privacy],
            reg(vec![dw(
                Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
                "AllowTelemetry",
                0,
                None,
            )]),
        )
        .rec(),
        Def::new(
            "location-tracking",
            &[C::Privacy],
            reg(vec![
                sz(
                    Hklm,
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location",
                    "Value",
                    "Deny",
                    Some("Allow"),
                ),
                dw(Hklm, r"SYSTEM\Maps", "AutoUpdateEnabled", 0, Some(1)),
            ]),
        ),
        Def::new(
            "lockscreen-tips",
            &[C::Privacy, C::Appearance],
            reg(vec![
                dw(Hkcu, CDM, "RotatingLockScreenOverlayEnabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-338387Enabled", 0, Some(1)),
            ]),
        ),
        Def::new(
            "windows-suggestions",
            &[C::Privacy, C::General],
            reg(vec![
                dw(Hkcu, CDM, "SystemPaneSuggestionsEnabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-338388Enabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-338389Enabled", 0, Some(1)),
                dw(Hkcu, CDM, "SoftLandingEnabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-310093Enabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-338393Enabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-353694Enabled", 0, Some(1)),
                dw(Hkcu, CDM, "SubscribedContent-353696Enabled", 0, Some(1)),
            ]),
        ),
        Def::new(
            "finish-setup-screen",
            &[C::Privacy, C::General],
            reg(vec![dw(
                Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
                0,
                None,
            )]),
        ),
        Def::new_without_description(
            "copilot",
            &[C::Privacy, C::General],
            reg(vec![
                dw(
                    Hkcu,
                    r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                    "TurnOffWindowsCopilot",
                    1,
                    None,
                ),
                dw(
                    Hklm,
                    r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot",
                    "TurnOffWindowsCopilot",
                    1,
                    None,
                ),
            ]),
        ),
        Def::new(
            "bing-search",
            &[C::Privacy, C::General],
            reg(vec![
                dw(
                    Hkcu,
                    r"Software\Policies\Microsoft\Windows\Explorer",
                    "DisableSearchBoxSuggestions",
                    1,
                    None,
                ),
                dw(
                    Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\Search",
                    "BingSearchEnabled",
                    0,
                    None,
                )
                .optional(),
            ]),
        )
        .restart(),
        // ------------------------------------------------------------------ Aparência
        Def::new(
            "dark-mode",
            &[C::Appearance],
            reg(vec![
                dw(Hkcu, PERSONALIZE, "AppsUseLightTheme", 0, Some(1)),
                dw(Hkcu, PERSONALIZE, "SystemUsesLightTheme", 0, Some(1)),
            ]),
        )
        .post(Post::Theme),
        Def::new(
            "file-extensions",
            &[C::General, C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "HideFileExt", 0, Some(1))]),
        )
        .post(Post::Settings),
        Def::new(
            "taskbar-left",
            &[C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "TaskbarAl", 0, Some(1))]),
        )
        .post(Post::Settings),
        Def::new(
            "classic-context-menu",
            &[C::Appearance, C::General],
            Imp::Custom(Custom::ClassicContextMenu),
        )
        .restart(),
        Def::new(
            "hidden-files",
            &[C::General, C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "Hidden", 1, Some(2))]),
        )
        .post(Post::Settings),
        Def::new(
            "explorer-this-pc",
            &[C::General, C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "LaunchTo", 1, None)]),
        ),
        Def::new(
            "hide-gallery-home",
            &[C::Appearance, C::General],
            reg(vec![
                dw(Hkcu, CLSID_GALLERY, "System.IsPinnedToNameSpaceTree", 0, None),
                dw(Hkcu, CLSID_HOME, "System.IsPinnedToNameSpaceTree", 0, None),
            ]),
        ),
        Def::new("aero-shake", &[C::General], reg(vec![aero_shake_spec(win11)])).post(Post::Settings),
        Def::new(
            "taskbar-search",
            &[C::Appearance],
            reg(vec![dw(Hkcu, SEARCH, "SearchboxTaskbarMode", 0, None)]),
        )
        .post(Post::Settings),
        Def::new(
            "task-view-button",
            &[C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "ShowTaskViewButton", 0, Some(1))]),
        )
        .post(Post::Settings),
        Def::new(
            "widgets",
            &[C::Appearance, C::Performance],
            reg(vec![widgets_spec(win11)]),
        )
        .restart(),
        Def::new(
            "taskbar-never-combine",
            &[C::Appearance],
            reg(vec![
                dw(Hkcu, ADVANCED, "TaskbarGlomLevel", 2, None),
                dw(Hkcu, ADVANCED, "MMTaskbarGlomLevel", 2, None).optional(),
            ]),
        )
        .post(Post::Settings),
        Def::new_without_description(
            "clock-seconds",
            &[C::Appearance],
            reg(vec![dw(Hkcu, ADVANCED, "ShowSecondsInSystemClock", 1, None)]),
        )
        .post(Post::Settings),
        Def::new(
            "start-recommendations",
            &[C::Appearance, C::Privacy],
            reg(vec![dw(Hkcu, ADVANCED, "Start_IrisRecommendations", 0, None)]),
        )
        .post(Post::Settings),
        // ------------------------------------------------------------------ Geral
        Def::new(
            "end-task",
            &[C::General],
            reg(vec![dw(
                Hkcu,
                &format!(r"{ADVANCED}\TaskbarDeveloperSettings"),
                "TaskbarEndTask",
                1,
                None,
            )]),
        )
        .post(Post::Settings),
        Def::new(
            "verbose-bsod",
            &[C::General],
            reg(vec![dw(
                Hklm,
                r"SYSTEM\CurrentControlSet\Control\CrashControl",
                "DisplayParameters",
                1,
                None,
            )]),
        )
        .restart(),
        Def::new(
            "verbose-status",
            &[C::General],
            reg(vec![dw(Hklm, POLICIES_SYSTEM, "VerboseStatus", 1, None)]),
        ),
        Def::new(
            "no-lock-screen",
            &[C::General],
            reg(vec![dw(
                Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\Personalization",
                "NoLockScreen",
                1,
                None,
            )]),
        ),
        Def::new(
            "wu-no-auto-reboot",
            &[C::General, C::Gaming],
            reg(vec![dw(
                Hklm,
                &format!(r"{WU_POLICY}\AU"),
                "NoAutoRebootWithLoggedOnUsers",
                1,
                None,
            )]),
        ),
        Def::new(
            "wu-no-drivers",
            &[C::Gpu, C::General],
            reg(vec![dw(Hklm, WU_POLICY, "ExcludeWUDriversInQualityUpdate", 1, None)]),
        )
        .caution(),
        Def::new(
            "utc-time",
            &[C::General],
            reg(vec![dw(
                Hklm,
                r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
                "RealTimeIsUniversal",
                1,
                None,
            )]),
        )
        .caution()
        .restart()
        .post(Post::TimeSync),
        // ------------------------------------------------------------------ Ações
        Def::new("flush-dns", &[C::Network], Imp::Action(Action::FlushDns)),
        Def::new(
            "purge-standby",
            &[C::Performance, C::Gaming],
            Imp::Action(Action::PurgeStandby),
        )
        .rec()
        .admin(),
        Def::new("disk-cleanup", &[C::General], Imp::Action(Action::DiskCleanup)),
        Def::new("ssd-trim", &[C::Performance], Imp::Action(Action::SsdTrim)).admin(),
        Def::new("repair-system", &[C::General], Imp::Action(Action::RepairSystem)).admin(),
        Def::new("network-reset", &[C::Network], Imp::Action(Action::NetworkReset))
            .caution()
            .admin()
            .restart(),
        Def::new(
            "remove-onedrive",
            &[C::General, C::Performance],
            Imp::Action(Action::RemoveOneDrive),
        )
        .caution(),
        Def::new("sync-time", &[C::General, C::Network], Imp::Action(Action::SyncTime)).admin(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_consistent() {
        let defs = catalog();
        let mut ids = std::collections::HashSet::new();
        for d in &defs {
            assert!(ids.insert(d.id), "id duplicado: {}", d.id);
            assert!(!d.name.is_empty() && !d.details.is_empty(), "{}", d.id);
            assert_eq!(
                d.description.is_empty(),
                matches!(d.id, "clock-seconds" | "copilot"),
                "{}",
                d.id
            );
            assert!(!d.categories.is_empty(), "{}", d.id);
            if d.risk == RiskLevel::Dangerous {
                assert!(d.anticheat_warning.is_some(), "{} sem aviso de anti-cheat", d.id);
                assert!(!d.recommended, "{} perigoso não pode ser recomendado", d.id);
            }
            if let Imp::Reg(specs) = &d.imp {
                assert!(specs.iter().any(|s| !s.optional), "{} sem valor obrigatório", d.id);
                for s in specs {
                    assert!(
                        crate::safety::ensure_registry_allowed(&s.path).is_ok(),
                        "{}: {}",
                        d.id,
                        s.path
                    );
                }
            }
        }
        for id in ["core-isolation", "defender-realtime"] {
            let d = defs.iter().find(|d| d.id == id).unwrap();
            assert_eq!(d.risk, RiskLevel::Dangerous);
            assert!(d.requires_admin());
        }
        // HKLM => admin.
        let hags = defs.iter().find(|d| d.id == "hags").unwrap();
        assert!(hags.requires_admin());
        let dark = defs.iter().find(|d| d.id == "dark-mode").unwrap();
        assert!(!dark.requires_admin());
        assert_eq!(dark.kind(), TweakKind::Toggle);
        let dns = defs.iter().find(|d| d.id == "flush-dns").unwrap();
        assert_eq!(dns.kind(), TweakKind::Action);
        // Toda regra de conflito aponta para um tweak que existe.
        for id in super::super::conflicts::rule_tweak_ids() {
            assert!(
                defs.iter().any(|d| d.id == id),
                "regra de conflito para id inexistente: {id}"
            );
        }
    }

    #[test]
    fn text_keys_are_camel_case() {
        assert_eq!(text_key("game-mode", "name"), "catalog.gameMode.name");
        assert_eq!(text_key("hags", "details"), "catalog.hags.details");
        assert_eq!(
            text_key("wu-no-auto-reboot", "description"),
            "catalog.wuNoAutoReboot.description"
        );
    }

    /// Todo tweak tem nome/descrição/detalhes em en e pt-BR, e `catalog.yml` não tem chave sobrando.
    #[test]
    fn every_tweak_has_texts_in_both_languages() {
        let mut expected: std::collections::BTreeSet<String> = WARNINGS.iter().map(|k| k.to_string()).collect();
        for d in catalog() {
            expected.insert(text_key(d.id, "name"));
            if !d.description.is_empty() {
                expected.insert(text_key(d.id, "description"));
            }
            expected.insert(text_key(d.id, "details"));
        }
        for key in &expected {
            for locale in crate::i18n::SUPPORTED_LOCALES {
                assert!(
                    crate::_rust_i18n_try_translate(locale, key).is_some(),
                    "catalog.yml: falta `{key}` em {locale}"
                );
            }
        }
        let re = regex::Regex::new(r"(?m)^(catalog\.[A-Za-z0-9_.]+):").unwrap();
        let in_file: std::collections::BTreeSet<String> = re
            .captures_iter(include_str!("../../locales/catalog.yml"))
            .map(|c| c[1].to_string())
            .collect();
        let unused: Vec<_> = in_file.difference(&expected).collect();
        assert!(unused.is_empty(), "catalog.yml: chaves sem tweak: {unused:?}");
    }

    #[test]
    fn core_isolation_texts_in_both_languages() {
        let tr = |key: &str, locale: &str| t!(key, locale = locale).into_owned();
        let details = text_key("core-isolation", "details");
        assert!(tr(WARN_HVCI, "pt-BR").contains("precisa ficar LIGADA"));
        assert!(tr(WARN_HVCI, "en").contains("must stay ON"));
        assert!(tr(&details, "pt-BR").contains("deve ficar LIGADA"));
        assert!(tr(&details, "pt-BR").contains("Segurança do Windows"));
        assert!(tr(&details, "en").contains("must stay ON"));
        assert!(tr(&details, "en").contains("Windows Security"));
        // Sem `set_locale` (testes), o catálogo sai em inglês.
        let defs = catalog();
        let def = defs.iter().find(|d| d.id == "core-isolation").unwrap();
        assert_eq!(def.name, "Disable Core Isolation");
        assert_eq!(def.anticheat_warning.as_deref(), Some(tr(WARN_HVCI, "en").as_str()));
    }

    #[test]
    fn windows_tweaks() {
        let defs = catalog();
        let get = |id: &str| {
            defs.iter()
                .find(|d| d.id == id)
                .unwrap_or_else(|| panic!("{id} não existe"))
        };
        // Ajustes do usuário (HKCU) não pedem admin; políticas em HKLM pedem.
        for id in [
            "hidden-files",
            "explorer-this-pc",
            "hide-gallery-home",
            "aero-shake",
            "taskbar-search",
            "task-view-button",
            "taskbar-never-combine",
            "clock-seconds",
            "start-recommendations",
            "windows-suggestions",
            "finish-setup-screen",
            "startup-delay",
            "filter-keys",
            "toggle-keys",
        ] {
            let d = get(id);
            assert!(!d.requires_admin(), "{id}");
            assert_eq!(d.kind(), TweakKind::Toggle, "{id}");
        }
        for id in [
            "widgets",
            "no-lock-screen",
            "verbose-status",
            "wu-no-auto-reboot",
            "wu-no-drivers",
            "delivery-optimization",
        ] {
            assert!(get(id).requires_admin(), "{id}");
        }
        assert_eq!(get("wu-no-drivers").risk, RiskLevel::Caution);
    }

    #[test]
    fn build_dependent_specs() {
        use crate::util::registry::RegData;
        // Aero Shake: no Windows 11 a ausência do valor já é "desligado"; reverter grava 0 (ligado).
        let w11 = aero_shake_spec(true);
        let w10 = aero_shake_spec(false);
        assert!(w11.absent_is_applied && !w10.absent_is_applied);
        assert!(matches!(w11.default, Some(RegData::Dword(0))));
        // Widgets: política do Windows 11 (Dsh) x Notícias e interesses do Windows 10.
        assert_eq!(widgets_spec(true).name, "AllowNewsAndInterests");
        assert_eq!(widgets_spec(false).name, "EnableFeeds");
        for s in [widgets_spec(true), widgets_spec(false)] {
            assert_eq!(s.hive, Hklm);
            assert!(crate::safety::ensure_registry_allowed(&s.path).is_ok());
        }
    }
}
