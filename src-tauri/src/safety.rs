//! Proteção anti-cheat.
//!
//! O FreeBoost NUNCA pode interferir em anti-cheats (FACEIT, Gamers Club, Vanguard,
//! Easy Anti-Cheat, BattlEye, ESEA) nem nos arquivos de jogos como o CS2.
//! Todo módulo que mexe em serviços, processos, arquivos ou registro DEVE passar
//! pelos checks deste arquivo antes de agir.
//!
//! Fechar processo só existe em Limpeza > Memória RAM (`memory`) e passa por
//! `ensure_process_close_allowed`: só apps comuns da sessão do usuário; anti-cheats, jogos,
//! launchers, antivírus, Windows, drivers/periféricos e o próprio FreeBoost são recusados.

use rust_i18n::t;

use crate::error::{AppError, AppResult};

/// Serviços/drivers de anti-cheat (e da Steam): o FreeBoost não mexe neles de jeito nenhum,
/// nem para iniciar. Comparação exata (sem diferenciar maiúsculas); variantes de nome são
/// cobertas por `ANTICHEAT_SERVICE_FRAGMENTS` e `ANTICHEAT_SERVICE_PREFIXES`.
pub const ANTICHEAT_SERVICES: &[&str] = &[
    "FACEIT",
    "FACEITService",
    "GCSecure",
    "GamersClub",
    "gcac",
    "vgc",
    "vgk",
    "EasyAntiCheat",
    "EasyAntiCheat_EOS",
    "BEService",
    "BEDaisy",
    "BattlEye",
    "ESEADriver2",
    "PnkBstrA",
    "PnkBstrB",
    "Steam Client Service",
];

/// Trechos longos e inconfundíveis: protegem o serviço em qualquer posição do nome.
const ANTICHEAT_SERVICE_FRAGMENTS: &[&str] = &[
    "faceit",
    "gamersclub",
    "gamers club",
    "gcsecure",
    "vanguard",
    "easyanticheat",
    "battleye",
    "bedaisy",
    "pnkbstr",
];

/// Trechos curtos: só valem no INÍCIO do nome (assim "esea" não casa com "ResearchSvc").
const ANTICHEAT_SERVICE_PREFIXES: &[&str] = &["esea", "vgc", "vgk", "gcac", "beservice", "steam"];

/// Serviços do Windows dos quais anti-cheats, jogos e a Steam dependem: jamais podem ser parados,
/// desativados ou ter o tipo de inicialização alterado. Iniciar um deles (se estiver parado) ou
/// pedir uma operação não destrutiva é permitido via `ensure_service_start_allowed`.
pub const PROTECTED_SERVICES: &[&str] = &[
    "BFE",
    "mpssvc",
    "CryptSvc",
    "KeyIso",
    "Winmgmt",
    "RpcSs",
    "RpcEptMapper",
    "DcomLaunch",
    "EventLog",
    "Schedule",
    "ProfSvc",
    "Power",
    "PlugPlay",
    "Dhcp",
    "Dnscache",
    "nsi",
    "LanmanWorkstation",
    "W32Time",
    "AppIDSvc",
    "BITS",
    "wuauserv",
    "TrustedInstaller",
    "VaultSvc",
    "SamSs",
];

/// Trechos de caminho (minúsculos) que jamais podem ser apagados/alterados.
pub const PROTECTED_PATH_FRAGMENTS: &[&str] = &[
    "faceit",
    "gamersclub",
    "gamers club",
    "gcsecure",
    "riot vanguard",
    "\\vanguard",
    "easyanticheat",
    "battleye",
    // Com barra: "esea" sozinho casaria com "research".
    "\\esea",
    "\\steam\\",
    "\\steamapps\\",
    "counter-strike global offensive",
    "counter-strike 2",
    "\\cs2\\",
    // Pastas de jogos/launchers detectados pela aba Jogos (só leitura).
    "\\riot games\\",
    "\\valorant\\",
    "\\league of legends\\",
    "\\epic games\\",
    "\\epic\\epicgameslauncher\\",
    // Barra final: não pode casar com System32\DriverStore.
    "\\windows\\system32\\drivers\\",
];

/// Trechos de chave de registro (minúsculos) que jamais podem ser apagados/alterados.
pub const PROTECTED_REGISTRY_FRAGMENTS: &[&str] = &[
    "faceit",
    "gamersclub",
    "gcsecure",
    "vanguard",
    "vgk",
    "vgc",
    "easyanticheat",
    "battleye",
    "beservice",
    "\\esea",
    "valve\\steam",
    "\\steam",
    "image file execution options\\cs2.exe",
    "image file execution options\\csgo.exe",
];

fn eq_ci(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Serviço de anti-cheat ou da Steam (nome exato, trecho inconfundível ou prefixo curto).
pub fn is_anticheat_service(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    ANTICHEAT_SERVICES.iter().any(|s| eq_ci(s, &n))
        || ANTICHEAT_SERVICE_FRAGMENTS.iter().any(|f| n.contains(f))
        || ANTICHEAT_SERVICE_PREFIXES.iter().any(|p| n.starts_with(p))
}

/// Serviço que não pode ser parado, desativado nem reconfigurado (anti-cheat ou dependência).
pub fn is_protected_service(name: &str) -> bool {
    is_anticheat_service(name) || PROTECTED_SERVICES.iter().any(|s| eq_ci(s, name.trim()))
}

pub fn is_protected_path(path: &str) -> bool {
    let has_fragment = |s: &str| {
        let p = s.to_ascii_lowercase().replace('/', "\\");
        PROTECTED_PATH_FRAGMENTS.iter().any(|f| p.contains(f))
    };
    // Nomes curtos 8.3 (`C:\PROGRA~2\STEAM~1\...`) escondem os trechos: compara também o nome longo.
    has_fragment(path) || (has_short_name(path) && long_path_name(path).is_some_and(|l| has_fragment(&l)))
}

/// Algum componente parece nome 8.3 gerado (`USUARI~1`, `STEAM~1.EXE`): `~` seguido de dígito.
fn has_short_name(path: &str) -> bool {
    path.split(['\\', '/']).any(|c| {
        c.len() <= 12
            && c.find('~')
                .is_some_and(|i| c[i + 1..].starts_with(|ch: char| ch.is_ascii_digit()))
    })
}

/// Nome longo de `path` (`GetLongPathNameW`). Se o fim do caminho não existir, expande a maior parte
/// inicial que existe e mantém o resto como veio.
pub(crate) fn long_path_name(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    let expand = |s: &str| -> Option<String> {
        let wide = windows::core::HSTRING::from(s);
        let mut buf = vec![0u16; 512];
        loop {
            // SAFETY: string terminada em zero e buffer do tamanho informado.
            let n = unsafe { GetLongPathNameW(&wide, Some(&mut buf)) } as usize;
            if n == 0 {
                return None;
            }
            if n < buf.len() {
                return Some(String::from_utf16_lossy(&buf[..n]));
            }
            buf.resize(n + 1, 0);
        }
    };
    let path = path.replace('/', "\\");
    let mut cut = path.len();
    loop {
        if let Some(head) = expand(&path[..cut]) {
            return Some(format!("{head}{}", &path[cut..]));
        }
        // Para antes da raiz da unidade (`C:`).
        cut = path[..cut].rfind('\\').filter(|&i| i > 2)?;
    }
}

pub fn is_protected_registry(key_path: &str) -> bool {
    let k = key_path.to_ascii_lowercase().replace('/', "\\");
    let parts: Vec<_> = k.split('\\').filter(|p| !p.is_empty()).collect();
    PROTECTED_REGISTRY_FRAGMENTS.iter().any(|f| k.contains(f))
        || parts.windows(4).any(|p| {
            p[0] == "system"
                && (p[1] == "currentcontrolset"
                    || p[1]
                        .strip_prefix("controlset")
                        .is_some_and(|n| n.len() == 3 && n.bytes().all(|c| c.is_ascii_digit())))
                && p[2] == "services"
                && is_anticheat_service(p[3])
        })
}

pub fn ensure_service_allowed(name: &str) -> AppResult<()> {
    if is_protected_service(name) {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.service", name = name).into_owned(),
        ))
    } else {
        Ok(())
    }
}

/// Para operações NÃO destrutivas (iniciar um serviço parado, pedir uma ressincronização):
/// liberadas para as dependências do Windows (ex.: `W32Time`), nunca para anti-cheats.
/// Parar, desativar ou mudar o tipo de inicialização continua exigindo `ensure_service_allowed`.
pub fn ensure_service_start_allowed(name: &str) -> AppResult<()> {
    if is_anticheat_service(name) {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.service", name = name).into_owned(),
        ))
    } else {
        Ok(())
    }
}

pub fn ensure_path_allowed(path: &str) -> AppResult<()> {
    if is_protected_path(path) {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.path", path = path).into_owned(),
        ))
    } else {
        Ok(())
    }
}

/// Nome que o FreeBoost gera: `<prefixo>-AAAAMMDD-HHMMSS[-n]<extensão>`.
pub fn is_generated_backup_name(name: &str, folder: crate::restore::BackupFolder) -> bool {
    use crate::restore::BackupFolder;
    let kinds: &[(&str, &str)] = match folder {
        BackupFolder::Registry => &[("deepscan", ".reg")],
        BackupFolder::Cs2bench => &[
            (crate::cs2bench::VIDEO_BACKUP_PREFIX, ".txt"),
            (crate::cs2bench::CONVARS_BACKUP_PREFIX, ".vcfg"),
            (crate::cs2bench::autoexec::BACKUP_PREFIX, ".cfg"),
        ],
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    kinds.iter().any(|(prefix, ext)| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
            .and_then(|rest| rest.strip_suffix(ext))
            .is_some_and(|stamp| {
                let parts: Vec<&str> = stamp.split('-').collect();
                matches!(parts.len(), 2 | 3)
                    && parts.iter().all(|p| digits(p))
                    && parts[0].len() == 8
                    && parts[1].len() == 6
            })
    })
}

/// Só um backup do próprio FreeBoost pode sair: nome gerado pelo app, direto em `dir`, e `dir` é uma
/// pasta de verdade (sem junção ou link no caminho).
pub fn ensure_backup_delete_allowed(
    dir: &std::path::Path,
    name: &str,
    folder: crate::restore::BackupFolder,
) -> AppResult<()> {
    ensure_path_allowed(&dir.join(name).to_string_lossy())?;
    let real = crate::cleanup::fsutil::canonical(dir)
        .is_some_and(|real| real.to_string_lossy().eq_ignore_ascii_case(&dir.to_string_lossy()));
    if real && is_generated_backup_name(name, folder) {
        Ok(())
    } else {
        Err(AppError::Msg(t!("restore.backupNotOurs", name = name).into_owned()))
    }
}

pub fn ensure_registry_allowed(key_path: &str) -> AppResult<()> {
    if is_protected_registry(key_path) {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.registry", key = key_path).into_owned(),
        ))
    } else if is_appx_system_app_data(key_path) {
        // Estado dos apps da Store: só a porta restrita `ensure_appx_startup_state_allowed` grava lá.
        Err(AppError::Msg(
            t!("safety.appx.onlyFromStartupTab", key = key_path).into_owned(),
        ))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Inicialização de apps da Microsoft Store (StartupTask do manifesto AppX)
// ---------------------------------------------------------------------------
//
// O estado de cada `StartupTask` fica em
// `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\
// <PackageFamilyName>\<TaskId>`, valor DWORD `State`, com os números do enum WinRT `StartupTaskState`
// (0 desligado, 1 desligado pelo usuário, 2 ligado, 3 desligado por política, 4 ligado por política).
// `ensure_registry_allowed` recusa a subárvore inteira; a única escrita liberada é a de baixo.

/// Subárvore (relativa ao HKCU) com os dados de sistema dos pacotes AppX.
pub const APPX_SYSTEM_APP_DATA: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
/// Único valor que o FreeBoost grava em `SystemAppData\<família>\<tarefa>`.
pub const APPX_STARTUP_STATE_VALUE: &str = "State";
/// `StartupTaskState::DisabledByUser`: o que gravamos ao desligar (o app não pode se religar sozinho).
pub const APPX_STARTUP_DISABLED_BY_USER: u32 = 1;
/// `StartupTaskState::Enabled`: o que gravamos ao ligar.
pub const APPX_STARTUP_ENABLED: u32 = 2;

/// Trecho comum às duas visões da subárvore (`HKCU\Software\Classes\...` e `HKCR\...`).
const APPX_SYSTEM_APP_DATA_TAIL: &str =
    r"local settings\software\microsoft\windows\currentversion\appmodel\systemappdata";

/// A chave fica dentro de `AppModel\SystemAppData` (por `HKCU\Software\Classes` ou pelo `HKCR`)?
pub fn is_appx_system_app_data(key_path: &str) -> bool {
    // Barras repetidas (`a\\b`) também abrem a mesma chave: compara sem componentes vazios.
    let k = key_path.to_ascii_lowercase().replace('/', "\\");
    let k: Vec<&str> = k.split('\\').map(str::trim).filter(|c| !c.is_empty()).collect();
    k.join("\\").contains(APPX_SYSTEM_APP_DATA_TAIL)
}

/// `PackageFamilyName`: `<Nome>_<PublisherId>`, só letras, dígitos, `.` e `-` em cada parte.
pub fn is_valid_package_family_name(family: &str) -> bool {
    let ok_part = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    family.len() <= 128 && family.split_once('_').is_some_and(|(n, p)| ok_part(n) && ok_part(p))
}

/// `TaskId` do manifesto: texto curto sem barras, sem `..` e sem caracteres de controle.
pub fn is_valid_startup_task_id(task: &str) -> bool {
    !task.trim().is_empty()
        && task.len() <= 255
        && task != "."
        && task != ".."
        && !task.chars().any(|c| c.is_control() || matches!(c, '\\' | '/'))
}

/// Única escrita liberada em `SystemAppData`: HKCU, exatamente `SystemAppData\<família>\<tarefa>`,
/// só o valor `State` e só os estados 1 (desligado pelo usuário) e 2 (ligado). Os estados de política
/// (3/4) nunca são gravados, e anti-cheat/Steam continuam bloqueados.
pub fn ensure_appx_startup_state_allowed(
    hive: crate::util::registry::Hive,
    key_path: &str,
    value_name: &str,
    state: u32,
) -> AppResult<()> {
    // `why` = chave de tradução do motivo (`safety.appx.*`).
    let deny = |why: &str| AppError::Msg(t!("safety.appx.denied", key = key_path, reason = t!(why)).into_owned());
    if is_protected_registry(key_path) {
        return Err(AppError::AntiCheatProtected(
            t!("safety.protected.registry", key = key_path).into_owned(),
        ));
    }
    if hive != crate::util::registry::Hive::Hkcu {
        return Err(deny("safety.appx.hkcuOnly"));
    }
    let rest = key_path
        .get(..APPX_SYSTEM_APP_DATA.len())
        .filter(|head| head.eq_ignore_ascii_case(APPX_SYSTEM_APP_DATA))
        .and_then(|_| key_path[APPX_SYSTEM_APP_DATA.len()..].strip_prefix('\\'))
        .ok_or_else(|| deny("safety.appx.outsideSystemAppData"))?;
    let (family, task) = rest.split_once('\\').ok_or_else(|| deny("safety.appx.incompleteKey"))?;
    if !is_valid_package_family_name(family) || !is_valid_startup_task_id(task) {
        return Err(deny("safety.appx.invalidKey"));
    }
    if !value_name.eq_ignore_ascii_case(APPX_STARTUP_STATE_VALUE) {
        return Err(deny("safety.appx.stateValueOnly"));
    }
    if state != APPX_STARTUP_DISABLED_BY_USER && state != APPX_STARTUP_ENABLED {
        return Err(deny("safety.appx.allowedStates"));
    }
    Ok(())
}

/// Chave descartável usada pelos testes de ponta a ponta dos tweaks (`HKCU\Software\FreeBoostTest`).
#[cfg(test)]
pub const TEST_REGISTRY_SANDBOX: &str = r"Software\FreeBoostTest";

/// Só nos testes: qualquer escrita de registro dos tweaks fora de `HKCU\Software\FreeBoostTest` falha.
/// Os testes rodam no PC real do dono (com FACEIT AC): nada fora da chave descartável pode ser tocado.
#[cfg(test)]
pub fn ensure_test_registry_sandbox(hive: crate::util::registry::Hive, key_path: &str) -> AppResult<()> {
    let p = key_path.to_ascii_lowercase();
    let root = TEST_REGISTRY_SANDBOX.to_ascii_lowercase();
    let inside = p == root || p.starts_with(&format!("{root}\\"));
    if hive == crate::util::registry::Hive::Hkcu && inside {
        Ok(())
    } else {
        Err(AppError::Msg(format!(
            "Teste tentou gravar fora da chave descartável: {} {key_path}",
            hive.short()
        )))
    }
}

// ---------------------------------------------------------------------------
// Exceção aprovada pelo dono (2026-12-25): benchmark do CS2
// ---------------------------------------------------------------------------
//
// `ensure_path_allowed` continua recusando TUDO dentro da Steam e do CS2. O benchmark (`cs2bench`)
// usa só as checagens abaixo, que liberam exatamente:
// - escrita em `<Steam>\userdata\<id>\730\local\cfg\cs2_video.txt`, só nas linhas de `CS2_VIDEO_KEYS`
//   e, desde 2026-12-28 (aprovado pelo dono), de `CS2_SCREEN_KEYS`, quando o usuário escolhe mudar a tela;
// - escrita em `...\cfg\cs2_machine_convars.vcfg`, só nas linhas de `CS2_MACHINE_CONVARS_KEYS`: `fps_max`
//   (o benchmark restaura o valor original), desde 2026-12-28 (aprovado pelo dono), contraste dos
//   jogadores e limites de FPS, quando o usuário escolhe mudar, e desde 2026-12-30 (aprovado pelo dono),
//   `cl_hud_telemetry_frametime_show` (só para o benchmark desfazer o 0 gravado pelo mapa, em linha existente);
// - leitura de `<CS2>\game\csgo\console.log`;
// - a tarefa agendada temporária `\FreeBoost\ResumeBenchmark`, que só abre o próprio FreeBoost.
// Nunca: binários, VPK, `cs2_user_*` (sincronizados na Steam Cloud), outro app id. O `autoexec.cfg` fica fora
// do benchmark: só `ensure_cs2_autoexec_edit_allowed`, mais abaixo.

/// Arquivo de configuração do CS2 que o benchmark pode editar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cs2ConfigFile {
    /// `cs2_video.txt`: qualidade gráfica do perfil e, se o usuário escolher, a tela.
    Video,
    /// `cs2_machine_convars.vcfg`: só as linhas de `CS2_MACHINE_CONVARS_KEYS`.
    MachineConvars,
}

/// Chaves de qualidade gráfica de `cs2_video.txt` que os perfis podem gravar. As da tela ficam em
/// `CS2_SCREEN_KEYS`; monitor, versão, DPI e identificação da GPU nunca são tocados.
pub const CS2_VIDEO_KEYS: &[&str] = &[
    "setting.mat_vsync",
    "setting.r_low_latency",
    "setting.msaa_samples",
    "setting.r_csgo_cmaa_enable",
    "setting.videocfg_shadow_quality",
    "setting.videocfg_dynamic_shadows",
    "setting.videocfg_texture_detail",
    "setting.r_texturefilteringquality",
    "setting.shaderquality",
    "setting.videocfg_particle_detail",
    "setting.videocfg_ao_detail",
    "setting.videocfg_hdr_detail",
    "setting.videocfg_fsr_detail",
    "setting.videocfg_parallax_detail",
];

/// Chaves da tela em `cs2_video.txt` (resolução, taxa e modo de exibição). Só trocam de valor numa linha
/// que já existe, e só para valores de `cs2_screen_value_allowed`.
pub const CS2_SCREEN_KEYS: &[&str] = &[
    "setting.defaultres",
    "setting.defaultresheight",
    "setting.aspectratiomode",
    "setting.refreshrate_numerator",
    "setting.refreshrate_denominator",
    "setting.fullscreen",
    "setting.coop_fullscreen",
    "setting.nowindowborder",
    "setting.fullscreen_min_on_focus_loss",
];

/// Valor aceito para uma chave de `CS2_SCREEN_KEYS`: só dígitos, na faixa que faz sentido para ela.
/// As duas partes da taxa ainda passam por `cs2_refresh_rate_allowed`.
pub fn cs2_screen_value_allowed(key: &str, value: &str) -> bool {
    let Ok(n) = value.parse::<u32>() else { return false };
    if n.to_string() != value {
        return false;
    }
    match key {
        "setting.defaultres" => (320..=16_384).contains(&n),
        "setting.defaultresheight" => (200..=16_384).contains(&n),
        "setting.aspectratiomode" => n <= 2,
        "setting.refreshrate_numerator" | "setting.refreshrate_denominator" => true,
        "setting.fullscreen"
        | "setting.coop_fullscreen"
        | "setting.nowindowborder"
        | "setting.fullscreen_min_on_focus_loss" => n <= 1,
        _ => false,
    }
}

/// Taxa de atualização: 0/0 (a do Windows, que o jogo grava em janela) ou uma fração entre 10 e 2000 Hz.
pub fn cs2_refresh_rate_allowed(numerator: u32, denominator: u32) -> bool {
    match (numerator, denominator) {
        (0, 0) => true,
        (_, 0) => false,
        (n, d) => (10.0..=2000.0).contains(&(f64::from(n) / f64::from(d))),
    }
}

/// As linhas da tela são as mesmas em `old` e `new`, trocando no máximo o valor por outro permitido.
fn screen_lines_allowed(old: &str, new: &str) -> bool {
    let lines = |text: &'_ str| -> Vec<Vec<String>> {
        text.split('\n')
            .filter(|l| kv_line_key(l).is_some_and(|k| CS2_SCREEN_KEYS.iter().any(|a| a.eq_ignore_ascii_case(k))))
            // [antes, chave, separador, valor, depois]
            .map(|l| l.split('"').map(str::to_string).collect())
            .collect()
    };
    let (old, new) = (lines(old), lines(new));
    let mut rate_changed = false;
    let same_lines = old.len() == new.len()
        && old.iter().zip(&new).all(|(a, b)| {
            if a == b {
                return true;
            }
            if a.len() != 5 || b.len() != 5 {
                return false;
            }
            let key = b[1].to_ascii_lowercase();
            rate_changed |= key.starts_with("setting.refreshrate_");
            [0, 1, 2, 4].iter().all(|i| a[*i] == b[*i]) && cs2_screen_value_allowed(&key, &b[3])
        });
    if !same_lines || !rate_changed {
        return same_lines;
    }
    let value = |key: &str| {
        new.iter()
            .find(|l| l[1].eq_ignore_ascii_case(key))
            .and_then(|l| l.get(3)?.parse::<u32>().ok())
    };
    matches!(
        (value("setting.refreshrate_numerator"), value("setting.refreshrate_denominator")),
        (Some(n), Some(d)) if cs2_refresh_rate_allowed(n, d)
    )
}

/// Chaves de `cs2_machine_convars.vcfg` que o app pode gravar: limites de FPS no jogo e nos menus (o `$2`
/// faz parte da chave), "Aumentar contraste dos jogadores" e, desde 2026-12-30 (aprovado pelo dono),
/// `cl_hud_telemetry_frametime_show` (só troca de valor em linha existente, para o benchmark desfazer o 0
/// do mapa). O brilho nunca é tocado.
pub const CS2_MACHINE_CONVARS_KEYS: &[&str] = &[
    "fps_max",
    "fps_max_ui$2",
    "r_player_visibility_mode",
    "cl_hud_telemetry_frametime_show",
];

/// Valor aceito para uma chave de `CS2_MACHINE_CONVARS_KEYS`: FPS de 0 (sem limite) a 10000, com até 6
/// casas (o jogo grava `400` ou `356.674164`), 0/1 para o contraste ou 0/1/2 para a telemetria de tempo de
/// quadro (aprovado pelo dono em 2026-12-30).
pub fn cs2_convar_value_allowed(key: &str, value: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "fps_max" | "fps_max_ui$2" => {
            let (whole, fraction) = value.split_once('.').unwrap_or((value, "0"));
            let digits = |s: &str, max: usize| (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
            digits(whole, 5) && digits(fraction, 6) && value.parse::<f64>().is_ok_and(|n| n <= 10_000.0)
        }
        "r_player_visibility_mode" => matches!(value, "0" | "1"),
        "cl_hud_telemetry_frametime_show" => matches!(value, "0" | "1" | "2"),
        _ => false,
    }
}

/// Intervalo de índices de linhas dentro do bloco `"convars" { ... }` de `cs2_machine_convars.vcfg`.
fn convars_block_range(lines: &[&str]) -> Option<std::ops::Range<usize>> {
    let open = lines
        .windows(2)
        .position(|pair| pair[0].trim().eq_ignore_ascii_case("\"convars\"") && pair[1].trim() == "{")
        .map(|name| name + 1)?;
    let mut depth = 1usize;
    for (close, line) in lines.iter().enumerate().skip(open + 1) {
        match line.trim() {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some((open + 1)..close);
        }
    }
    None
}

/// Intervalo de linhas dentro do único bloco `{ ... }` de topo de um arquivo antigo sem `"convars"`.
fn single_top_level_block_range(lines: &[&str]) -> Option<std::ops::Range<usize>> {
    let mut depth = 0usize;
    let mut open = None;
    let mut range = None;
    for (i, line) in lines.iter().enumerate() {
        match line.trim() {
            "{" => {
                if depth == 0 {
                    if range.is_some() {
                        return None;
                    }
                    open = Some(i);
                }
                depth += 1;
            }
            "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    range = Some((open? + 1)..i);
                }
            }
            _ => {}
        }
    }
    (depth == 0).then_some(range).flatten()
}

struct ConvarLine<'a> {
    raw: &'a str,
    parts: Vec<&'a str>,
    in_convars: bool,
    in_top_level: bool,
}

fn convar_lines(text: &str) -> (bool, Vec<ConvarLine<'_>>) {
    let all: Vec<&str> = text.split('\n').collect();
    let convars_block = convars_block_range(&all);
    let top_block = if convars_block.is_none() {
        single_top_level_block_range(&all)
    } else {
        None
    };
    let lines = all
        .into_iter()
        .enumerate()
        .filter(|(_, l)| {
            kv_line_key(l).is_some_and(|k| CS2_MACHINE_CONVARS_KEYS.iter().any(|a| a.eq_ignore_ascii_case(k)))
        })
        .map(|(i, raw)| ConvarLine {
            raw,
            parts: raw.split('"').collect(),
            in_convars: convars_block.as_ref().is_some_and(|r| r.contains(&i)),
            in_top_level: top_block.as_ref().is_some_and(|r| r.contains(&i)),
        })
        .collect();
    (convars_block.is_some(), lines)
}

/// As linhas liberadas do `cs2_machine_convars.vcfg` só trocam de valor, por outro permitido. Só a
/// `fps_max` pode sumir (o benchmark volta ao arquivo que não tinha a linha); quando falta, as chaves
/// dos perfis/limites (`fps_max`, `fps_max_ui$2` e `r_player_visibility_mode`) podem ser inseridas uma
/// vez dentro do bloco `"convars"` (ou só `fps_max` dentro do único bloco `{ }` de topo em arquivos
/// antigos sem `"convars"`). `cl_hud_telemetry_frametime_show` nunca é inserida nem removida.
fn convar_lines_allowed(old: &str, new: &str) -> bool {
    let ((_, old), (has_convars_block, new)) = (convar_lines(old), convar_lines(new));
    let has_key = |list: &[ConvarLine<'_>], key: &str| list.iter().any(|l| l.parts[1].eq_ignore_ascii_case(key));
    let (new_existing, new_inserted): (Vec<_>, Vec<_>) = new.iter().partition(|l| has_key(&old, l.parts[1]));
    let new_has_fps = new_existing.iter().any(|l| l.parts[1].eq_ignore_ascii_case("fps_max"));
    let old_kept: Vec<_> = old
        .iter()
        .filter(|l| !l.parts[1].eq_ignore_ascii_case("fps_max") || new_has_fps)
        .collect();

    let existing_ok = old_kept.len() == new_existing.len()
        && old_kept.iter().zip(&new_existing).all(|(a, b)| {
            a.raw == b.raw
                || (a.parts.len() == 5
                    && b.parts.len() == 5
                    && [0, 1, 2, 4].iter().all(|i| a.parts[*i] == b.parts[*i])
                    && cs2_convar_value_allowed(b.parts[1], b.parts[3]))
        });

    let inserted_ok = new_inserted.iter().enumerate().all(|(i, l)| {
        let placement_ok = !l.parts[1].eq_ignore_ascii_case("cl_hud_telemetry_frametime_show")
            && if has_convars_block {
                l.in_convars
            } else {
                l.in_top_level && l.parts[1].eq_ignore_ascii_case("fps_max")
            };
        placement_ok
            && l.parts.len() == 5
            && l.parts[0].trim().is_empty()
            && l.parts[2].trim().is_empty()
            && l.parts[4].trim().is_empty()
            && cs2_convar_value_allowed(l.parts[1], l.parts[3])
            && !new_inserted[..i]
                .iter()
                .any(|prev| prev.parts[1].eq_ignore_ascii_case(l.parts[1]))
    });

    existing_ok && inserted_ok
}

/// Nome fixo da tarefa agendada de retomada do benchmark (a única que o app cria).
pub const RESUME_TASK_NAME: &str = r"\FreeBoost\ResumeBenchmark";
/// Único argumento que a tarefa passa ao FreeBoost.
pub const RESUME_TASK_ARG: &str = "--resume-benchmark";

/// Normaliza para comparação: `/` -> `\`, minúsculas, sem o prefixo `\\?\` do `canonicalize`.
fn normalize_path(path: &str) -> String {
    let p = path.replace('/', "\\");
    let p = p.strip_prefix(r"\\?\").unwrap_or(&p);
    p.to_ascii_lowercase()
}

/// Caminho absoluto com letra de unidade e sem componentes `.`/`..`/vazios.
fn plain_absolute(p: &str) -> Option<Vec<&str>> {
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let parts: Vec<&str> = p[3..].split('\\').collect();
    let bad = parts
        .iter()
        .any(|c| c.is_empty() || *c == "." || *c == ".." || c.contains(':'));
    (!bad).then_some(parts)
}

/// Qual arquivo de configuração do CS2 é `path`, se for exatamente
/// `<unidade>:\...\userdata\<só dígitos>\730\local\cfg\(cs2_video.txt|cs2_machine_convars.vcfg)`.
pub fn cs2_config_kind(path: &str) -> Option<Cs2ConfigFile> {
    let p = normalize_path(path);
    let parts = plain_absolute(&p)?;
    let n = parts.len();
    if n < 6 {
        return None;
    }
    let tail = &parts[n - 6..];
    let id_ok = !tail[1].is_empty() && tail[1].bytes().all(|c| c.is_ascii_digit());
    if tail[0] != "userdata" || !id_ok || tail[2] != "730" || tail[3] != "local" || tail[4] != "cfg" {
        return None;
    }
    match tail[5] {
        "cs2_video.txt" => Some(Cs2ConfigFile::Video),
        "cs2_machine_convars.vcfg" => Some(Cs2ConfigFile::MachineConvars),
        _ => None,
    }
}

/// Chave de uma linha `"chave"  "valor"` de KeyValues (`None` para `{`, `}`, linhas vazias...).
pub fn kv_line_key(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    // Só conta como par chave/valor se houver um valor entre aspas depois da chave.
    rest[end + 1..].trim_start().starts_with('"').then(|| &rest[..end])
}

/// `true` se `old` e `new` só diferem em linhas cujas chaves estão em `keys` (alteradas, inseridas
/// ou removidas). Todas as outras linhas têm que continuar idênticas e na mesma ordem.
pub fn only_keys_changed(old: &str, new: &str, keys: &[&str]) -> bool {
    let others = |text: &'_ str| -> Vec<String> {
        text.split('\n')
            .filter(|l| !kv_line_key(l).is_some_and(|k| keys.iter().any(|a| a.eq_ignore_ascii_case(k))))
            .map(str::to_string)
            .collect()
    };
    others(old) == others(new)
}

/// O próprio arquivo é um reparse point (link simbólico, junção...)? Erro de leitura conta como sim.
fn is_reparse_point(path: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    !matches!(std::fs::symlink_metadata(path), Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

/// O caminho existente não pode ser link simbólico/junção apontando para outro lugar (o
/// `canonicalize` resolve links e junções em qualquer pasta do caminho, via `GetFinalPathNameByHandleW`).
fn same_after_canonicalize(path: &str) -> bool {
    match std::fs::canonicalize(path) {
        Ok(real) => normalize_path(&real.to_string_lossy()) == normalize_path(path),
        // Arquivo inexistente: o benchmark nunca cria esses arquivos, então recusa.
        Err(_) => false,
    }
}

/// Só o nome do arquivo (as mensagens nunca mostram `userdata\<SteamID>`).
fn file_name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Checagem só de caminho (sem conteúdo), para avisar ANTES das rodadas: `path` é um dos dois
/// arquivos liberados e o caminho real é ele mesmo (sem link simbólico, junção ou unidade `subst`
/// em nenhuma pasta). É a mesma regra que `ensure_cs2_config_edit_allowed` aplica ao gravar.
pub fn cs2_config_path_is_real(path: &str) -> bool {
    cs2_config_kind(path).is_some() && !is_reparse_point(path) && same_after_canonicalize(path)
}

/// Única porta de escrita do benchmark do CS2: o caminho tem que ser um dos dois arquivos
/// liberados (sem link/junção) e a edição só pode mexer nas linhas permitidas daquele arquivo.
/// O `cs2bench` chama de novo imediatamente antes de trocar o arquivo (escrita atômica: temporário
/// `<nome>.freeboost-<pid>.tmp` na mesma pasta + `MoveFileExW`), para encurtar a janela de TOCTOU.
pub fn ensure_cs2_config_edit_allowed(path: &str, old: &str, new: &str) -> AppResult<Cs2ConfigFile> {
    // `why` = chave de tradução do motivo (`safety.cs2.*`).
    let deny = |why: &str| {
        // Caminho completo só no log (a mensagem da tela não mostra o SteamID).
        eprintln!("cs2bench: escrita recusada em {path} ({why})");
        AppError::AntiCheatProtected(format!("{} ({})", file_name_of(path), t!(why)))
    };
    let kind = cs2_config_kind(path).ok_or_else(|| deny("safety.cs2.onlyUserConfigFiles"))?;
    if is_reparse_point(path) || !same_after_canonicalize(path) {
        return Err(deny("safety.cs2.realPathDiffers"));
    }
    let allowed = match kind {
        Cs2ConfigFile::Video => {
            only_keys_changed(old, new, &[CS2_VIDEO_KEYS, CS2_SCREEN_KEYS].concat()) && screen_lines_allowed(old, new)
        }
        Cs2ConfigFile::MachineConvars => {
            only_keys_changed(old, new, CS2_MACHINE_CONVARS_KEYS) && convar_lines_allowed(old, new)
        }
    };
    if !allowed {
        return Err(deny("safety.cs2.disallowedLines"));
    }
    Ok(kind)
}

// ---------------------------------------------------------------------------
// Exceção aprovada pelo dono (2026-12-28): autoexec.cfg do CS2
// ---------------------------------------------------------------------------
//
// Só o arquivo `autoexec.cfg` da pasta `game\csgo\cfg` do CS2 instalado, e só o bloco marcado do FreeBoost
// dentro dele (o resto do arquivo não muda). Quem chama ainda exige o CS2 fechado.

/// Caminho do único arquivo que a exceção libera, para a instalação em `cs2_dir`.
pub fn cs2_autoexec_path(cs2_dir: &std::path::Path) -> std::path::PathBuf {
    cs2_dir.join("game").join("csgo").join("cfg").join("autoexec.cfg")
}

/// `path` é exatamente o `autoexec.cfg` da instalação `cs2_dir` e o caminho real é ele mesmo: unidade local
/// (nada de UNC), sem `..`, fluxo alternativo (ADS), link simbólico, junção ou `subst`.
pub fn cs2_autoexec_path_is_real(cs2_dir: &std::path::Path, path: &str) -> bool {
    // `cs2_dir` vem da libraryfolders.vdf, que pode usar `/`: os dois lados são normalizados.
    let expected = normalize_path(&cs2_autoexec_path(cs2_dir).to_string_lossy());
    let given = normalize_path(path);
    if given != expected || plain_absolute(&given).is_none() {
        return false;
    }
    let Some((folder, _)) = given.rsplit_once('\\') else {
        return false;
    };
    if !same_after_canonicalize(folder) {
        return false;
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) => m.is_file() && !is_reparse_point(path) && same_after_canonicalize(path),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Única porta de escrita do `autoexec.cfg`. `old`/`new` = `None` quando o arquivo não existe (criar) ou
/// vai deixar de existir (apagar). Fora do bloco do FreeBoost, nenhum byte pode mudar.
pub fn ensure_cs2_autoexec_edit_allowed(
    cs2_dir: &std::path::Path,
    path: &str,
    old: Option<&[u8]>,
    new: Option<&[u8]>,
) -> AppResult<()> {
    let deny = |why: &str| {
        eprintln!("autoexec: escrita recusada em {path} ({why})");
        AppError::AntiCheatProtected(format!("{} ({})", file_name_of(path), t!(why)))
    };
    if !cs2_autoexec_path_is_real(cs2_dir, path) {
        return Err(deny("safety.cs2.onlyAutoexec"));
    }
    if !crate::cs2bench::autoexec::only_block_changed(old.unwrap_or_default(), new.unwrap_or_default()) {
        return Err(deny("safety.cs2.disallowedLines"));
    }
    Ok(())
}

/// Leitura do `console.log` do CS2 (`-condebug`): só `<...>\game\csgo\console.log`.
pub fn ensure_cs2_console_read_allowed(path: &str) -> AppResult<()> {
    let p = normalize_path(path);
    let ok = plain_absolute(&p).is_some_and(|parts| parts.ends_with(&["game", "csgo", "console.log"]));
    if ok {
        Ok(())
    } else {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.read", path = path).into_owned(),
        ))
    }
}

/// Tarefa agendada de retomada: só o nome fixo, só o executável atual do FreeBoost e só o argumento
/// de retomada. `current_exe` vem de `std::env::current_exe()` (parâmetro para testar).
pub fn check_resume_task(name: &str, command: &str, args: &str, current_exe: &str) -> AppResult<()> {
    let ok = name == RESUME_TASK_NAME
        && args == RESUME_TASK_ARG
        && plain_absolute(&normalize_path(command)).is_some()
        && normalize_path(command) == normalize_path(current_exe)
        && normalize_path(command).ends_with(".exe");
    if ok {
        Ok(())
    } else {
        Err(AppError::AntiCheatProtected(
            t!("safety.protected.scheduledTask", name = name).into_owned(),
        ))
    }
}

/// `check_resume_task` com o executável atual de verdade.
pub fn ensure_resume_task_allowed(name: &str, command: &str, args: &str) -> AppResult<()> {
    let exe = std::env::current_exe()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    check_resume_task(name, command, args, &exe.to_string_lossy())
}

// ---------------------------------------------------------------------------
// Fechar processos (Limpeza > Memória RAM)
// ---------------------------------------------------------------------------
//
// Só apps comuns do usuário atual podem ser listados e fechados. Na dúvida, o processo é recusado
// (e nem aparece na tela). `memory` chama estas funções ao listar e de novo na hora de fechar.

/// O que se sabe de um processo sem abrir handle nele.
#[derive(Debug, Clone, Copy)]
pub struct ProcessFacts<'a> {
    /// Nome do executável no snapshot do kernel.
    pub name: &'a str,
    pub session_id: u32,
    /// Sessão do FreeBoost.
    pub own_session: u32,
    /// É o FreeBoost, um pai ou um filho dele.
    pub own_family: bool,
    /// Nomes dos processos pais ainda vivos.
    pub ancestors: &'a [&'a str],
    /// Caminho do executável. `None` = não deu para saber (recusado).
    pub image_path: Option<&'a str>,
    /// `CompanyName` do arquivo, se houver.
    pub company: Option<&'a str>,
}

/// Por que um processo não pode ser fechado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessBlock {
    Unreadable,
    OtherSession,
    OwnProcess,
    AntiCheat,
    Game,
    Launcher,
    Security,
    Windows,
    Hardware,
}

/// Trechos de nome de anti-cheat, além dos de `is_anticheat_service`.
const ANTICHEAT_PROCESS_FRAGMENTS: &[&str] = &[
    "anticheat",
    "anti-cheat",
    "gclauncher",
    "vgtray",
    "eac_",
    "equ8",
    "xigncode",
    "gameguard",
    "gamemon",
    "sguard",
    "ace-guard",
    "mhyprot",
];

/// Launchers de jogos (nome sem `.exe`, exato).
const LAUNCHER_PROCESSES: &[&str] = &[
    "steam",
    "steamwebhelper",
    "steamservice",
    "gameoverlayui",
    "gameoverlayui64",
    "epicgameslauncher",
    "epicwebhelper",
    "eosoverlayrenderer-win64-shipping",
    "riotclientservices",
    "riotclientux",
    "riotclientuxrender",
    "riotclientcrashhandler",
    "riot client",
    "leagueclient",
    "leagueclientux",
    "leagueclientuxrender",
    "battle.net",
    "eadesktop",
    "eabackgroundservice",
    "ealauncher",
    "origin",
    "originwebhelperservice",
    "ubisoftconnect",
    "upc",
    "uplaywebcore",
    "galaxyclient",
    "galaxyclient helper",
    "galaxycommunication",
    "rockstarservice",
    "socialclubhelper",
    "xboxapp",
    "xboxpcapp",
    "gamingservices",
    "gamingservicesnet",
    "gamebar",
    "gamebarpresencewriter",
    "gamebarftserver",
    "playnite.desktopapp",
    "playnite.fullscreenapp",
    "overwolf",
];

/// Jogos cujo executável pode não estar em `games.rs`.
const EXTRA_GAME_PROCESSES: &[&str] = &["csgo", "hl2"];

/// Antivírus e Segurança do Windows (prefixo do nome).
const SECURITY_PREFIXES: &[&str] = &[
    "msmpeng",
    "mssense",
    "mpcmdrun",
    "mpdefender",
    "nissrv",
    "securityhealth",
    "sechealth",
    "smartscreen",
    "avast",
    "avg",
    "avp",
    "avira",
    "kaspersky",
    "bdagent",
    "bdservice",
    "bitdefender",
    "ekrn",
    "egui",
    "eset",
    "mcafee",
    "mfe",
    "norton",
    "mbam",
    "malwarebytes",
    "sophos",
    "trendmicro",
    "psanhost",
    "fsecure",
    "f-secure",
    "csfalcon",
    "sentinel",
];

/// Processos do Windows (nome sem `.exe`, exato). O que está em `\Windows\` é recusado pelo caminho.
const WINDOWS_PROCESSES: &[&str] = &[
    "explorer",
    "dwm",
    "csrss",
    "winlogon",
    "wininit",
    "lsass",
    "services",
    "svchost",
    "smss",
    "sihost",
    "ctfmon",
    "audiodg",
    "fontdrvhost",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "shellhost",
    "searchhost",
    "searchapp",
    "searchui",
    "searchindexer",
    "runtimebroker",
    "textinputhost",
    "taskhostw",
    "taskmgr",
    "applicationframehost",
    "systemsettings",
    "lockapp",
    "logonui",
    "conhost",
    "openconsole",
    "dllhost",
    "spoolsv",
    "wudfhost",
    "wmiprvse",
    "backgroundtaskhost",
    "useroobebroker",
    "widgets",
    "widgetservice",
    "msedgewebview2",
    "cmd",
    "powershell",
    "pwsh",
];

/// Drivers e painéis de GPU, áudio e periféricos (prefixo do nome).
const HARDWARE_PREFIXES: &[&str] = &[
    "nvidia",
    "nvcontainer",
    "nvdisplay",
    "nvoverlay",
    "nvsphelper",
    "nvbroadcast",
    "amd",
    "radeon",
    "cncmd",
    "cnext",
    "atiecl",
    "atiesr",
    "aticlx",
    "igfx",
    "intelgraphics",
    "intelaudio",
    "intelcp",
    "rtk",
    "realtek",
    "ravbg",
    "ravcpl",
    "nahimic",
    "steelseries",
    "lghub",
    "logi",
    "lcore",
    "razer",
    "rz",
    "icue",
    "corsair",
    "armourycrate",
    "armoury",
    "asus",
    "msiafterburner",
    "msicenter",
    "rtss",
    "voicemeeter",
    "equalizerapo",
    "goxlr",
    "wavelink",
    "wave link",
    "streamdeck",
    "wacom",
    "syntp",
    "synaptics",
    "etdctrl",
    "dolby",
    "dts",
    "hyperx",
    "ngenuity",
];

/// Pastas cujo conteúdo nunca é fechado (caminho em minúsculas, com `\`).
const BLOCKED_PATHS: &[(&str, ProcessBlock)] = &[
    (r"\windows defender", ProcessBlock::Security),
    (r"\windows\", ProcessBlock::Windows),
    (r"\windowsapps\microsoftwindows.", ProcessBlock::Windows),
    (r"\windowsapps\microsoft.windows", ProcessBlock::Windows),
    (r"\windowsapps\microsoft.sechealthui", ProcessBlock::Security),
    (r"\windowsapps\microsoft.xbox", ProcessBlock::Launcher),
    (r"\windowsapps\microsoft.gaming", ProcessBlock::Launcher),
    (r"\microsoft\edgewebview\", ProcessBlock::Windows),
    (r"\microsoft\edgeupdate\", ProcessBlock::Windows),
    (r"\common files\", ProcessBlock::Windows),
    (r"\steamapps\", ProcessBlock::Game),
    (r"\steam\", ProcessBlock::Launcher),
    (r"\riot games\", ProcessBlock::Game),
    (r"\epic games\", ProcessBlock::Game),
    (r"\xboxgames\", ProcessBlock::Game),
    (r"\ea games\", ProcessBlock::Game),
    (r"\electronic arts\", ProcessBlock::Game),
    (r"\origin games\", ProcessBlock::Game),
    (r"\ubisoft\", ProcessBlock::Game),
    (r"\ubisoft game launcher\", ProcessBlock::Game),
    (r"\gog galaxy\", ProcessBlock::Game),
    (r"\gog games\", ProcessBlock::Game),
    (r"\battle.net\", ProcessBlock::Launcher),
    (r"\blizzard", ProcessBlock::Game),
    (r"\rockstar games\", ProcessBlock::Game),
    (r"\games\", ProcessBlock::Game),
    (r"\jogos\", ProcessBlock::Game),
];

/// Empresas (trecho do `CompanyName`, minúsculas) cujos programas ficam de fora.
const BLOCKED_COMPANIES: &[(&str, ProcessBlock)] = &[
    ("easy anti-cheat", ProcessBlock::AntiCheat),
    ("easyanticheat", ProcessBlock::AntiCheat),
    ("battleye", ProcessBlock::AntiCheat),
    ("faceit", ProcessBlock::AntiCheat),
    ("gamers club", ProcessBlock::AntiCheat),
    ("gamersclub", ProcessBlock::AntiCheat),
    ("valve", ProcessBlock::Launcher),
    ("riot games", ProcessBlock::Launcher),
    ("epic games", ProcessBlock::Launcher),
    ("electronic arts", ProcessBlock::Launcher),
    ("ubisoft", ProcessBlock::Launcher),
    ("blizzard", ProcessBlock::Launcher),
    ("activision", ProcessBlock::Launcher),
    ("rockstar", ProcessBlock::Launcher),
    ("gog sp", ProcessBlock::Launcher),
    ("overwolf", ProcessBlock::Launcher),
    ("avast", ProcessBlock::Security),
    ("avg technologies", ProcessBlock::Security),
    ("avira", ProcessBlock::Security),
    ("kaspersky", ProcessBlock::Security),
    ("bitdefender", ProcessBlock::Security),
    ("eset", ProcessBlock::Security),
    ("mcafee", ProcessBlock::Security),
    ("nortonlifelock", ProcessBlock::Security),
    ("gen digital", ProcessBlock::Security),
    ("symantec", ProcessBlock::Security),
    ("malwarebytes", ProcessBlock::Security),
    ("sophos", ProcessBlock::Security),
    ("trend micro", ProcessBlock::Security),
    ("crowdstrike", ProcessBlock::Security),
    ("nvidia", ProcessBlock::Hardware),
    ("advanced micro devices", ProcessBlock::Hardware),
    ("intel corporation", ProcessBlock::Hardware),
    ("intel(r)", ProcessBlock::Hardware),
    ("realtek", ProcessBlock::Hardware),
    ("logitech", ProcessBlock::Hardware),
    ("razer", ProcessBlock::Hardware),
    ("corsair", ProcessBlock::Hardware),
    ("steelseries", ProcessBlock::Hardware),
    ("asustek", ProcessBlock::Hardware),
    ("micro-star", ProcessBlock::Hardware),
    ("gigabyte", ProcessBlock::Hardware),
    ("giga-byte", ProcessBlock::Hardware),
    ("synaptics", ProcessBlock::Hardware),
    ("elan micro", ProcessBlock::Hardware),
    ("wacom", ProcessBlock::Hardware),
    ("nahimic", ProcessBlock::Hardware),
    ("a-volute", ProcessBlock::Hardware),
    ("dolby", ProcessBlock::Hardware),
    ("elgato", ProcessBlock::Hardware),
    ("corsair memory", ProcessBlock::Hardware),
    ("hp inc", ProcessBlock::Hardware),
    ("hewlett", ProcessBlock::Hardware),
    ("dell inc", ProcessBlock::Hardware),
    ("lenovo", ProcessBlock::Hardware),
];

/// Nome sem `.exe`, em minúsculas. `None` = vazio, ilegível ou não é um executável.
fn process_stem(name: &str) -> Option<String> {
    if name.chars().any(|c| c.is_control() || c == char::REPLACEMENT_CHARACTER) {
        return None;
    }
    let lower = name.trim().to_lowercase();
    let stem = lower.strip_suffix(".exe")?;
    (!stem.is_empty()).then(|| stem.to_string())
}

fn is_anticheat_process(stem: &str) -> bool {
    is_anticheat_service(stem) || ANTICHEAT_PROCESS_FRAGMENTS.iter().any(|f| stem.contains(f))
}

/// Categoria do nome (serve para o processo e para os pais dele).
fn process_name_block(stem: &str) -> Option<ProcessBlock> {
    let exe = format!("{stem}.exe");
    let has_prefix = |list: &[&str]| list.iter().any(|p| stem.starts_with(p));
    // Antes do anti-cheat: "steam*" também casa com os prefixos de serviço protegidos.
    if LAUNCHER_PROCESSES.contains(&stem) {
        Some(ProcessBlock::Launcher)
    } else if is_anticheat_process(stem) {
        Some(ProcessBlock::AntiCheat)
    } else if EXTRA_GAME_PROCESSES.contains(&stem) || crate::games::running_game(&[exe]).is_some() {
        Some(ProcessBlock::Game)
    } else if has_prefix(SECURITY_PREFIXES) {
        Some(ProcessBlock::Security)
    } else if WINDOWS_PROCESSES.contains(&stem) {
        Some(ProcessBlock::Windows)
    } else if has_prefix(HARDWARE_PREFIXES) {
        Some(ProcessBlock::Hardware)
    } else {
        None
    }
}

/// Classifies snapshot names without looking at process handles, paths or parents.
pub(crate) fn diagnostic_process_block(name: &str) -> Option<ProcessBlock> {
    process_name_block(&process_stem(name)?)
}

/// Categoria de um programa instalado, pelo que o registro diz dele (mesmas listas dos processos).
/// `None` = programa comum. Usado para decidir se a desinstalação completa pode procurar restos.
pub(crate) fn program_block(name: &str, publisher: &str, exe: Option<&str>, dir: Option<&str>) -> Option<ProcessBlock> {
    let name = name.to_lowercase();
    let publisher = publisher.to_lowercase();
    if is_anticheat_process(&name) {
        return Some(ProcessBlock::AntiCheat);
    }
    if let Some((_, block)) = BLOCKED_COMPANIES
        .iter()
        .find(|(part, _)| name.starts_with(part) || publisher.contains(part))
    {
        return Some(*block);
    }
    if SECURITY_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return Some(ProcessBlock::Security);
    }
    if publisher.contains("microsoft") || name.contains("microsoft") || name.starts_with("windows ") {
        return Some(ProcessBlock::Windows);
    }
    exe.and_then(diagnostic_process_block).or_else(|| {
        let dir = format!(
            "{}\\",
            dir?.trim_end_matches(['\\', '/']).to_lowercase().replace('/', "\\")
        );
        BLOCKED_PATHS
            .iter()
            .find(|(part, _)| dir.contains(part))
            .map(|(_, block)| *block)
    })
}

/// Recusa decidida só com o que o snapshot traz (antes de perguntar o caminho do executável).
pub fn process_identity_block(f: &ProcessFacts) -> Option<ProcessBlock> {
    let Some(stem) = process_stem(f.name) else {
        return Some(ProcessBlock::Unreadable);
    };
    if f.session_id == 0 || f.session_id != f.own_session {
        return Some(ProcessBlock::OtherSession);
    }
    if f.own_family || stem == "freeboost" {
        return Some(ProcessBlock::OwnProcess);
    }
    process_name_block(&stem).or_else(|| {
        // Filho de jogo, launcher ou anti-cheat (ex.: jogo de fora aberto pela Steam).
        f.ancestors
            .iter()
            .filter_map(|a| process_name_block(&process_stem(a)?))
            .find(|b| matches!(b, ProcessBlock::AntiCheat | ProcessBlock::Game | ProcessBlock::Launcher))
    })
}

/// Todas as regras. `None` = app comum, pode ser listado e fechado.
pub fn process_block(f: &ProcessFacts) -> Option<ProcessBlock> {
    if let Some(block) = process_identity_block(f) {
        return Some(block);
    }
    let Some(path) = f.image_path.filter(|p| !p.trim().is_empty()) else {
        return Some(ProcessBlock::Unreadable);
    };
    let lower = path.to_lowercase().replace('/', "\\");
    if let Some((_, block)) = BLOCKED_PATHS.iter().find(|(part, _)| lower.contains(part)) {
        return Some(*block);
    }
    // Pastas protegidas do app inteiro (anti-cheats, Steam, CS2, drivers).
    if is_protected_path(path) {
        return Some(ProcessBlock::AntiCheat);
    }
    let company = f.company?.to_lowercase();
    BLOCKED_COMPANIES
        .iter()
        .find(|(part, _)| company.contains(part))
        .map(|(_, block)| *block)
}

/// Porta de todo fechamento de processo da tela de memória.
pub fn ensure_process_close_allowed(f: &ProcessFacts) -> AppResult<()> {
    match process_block(f) {
        None => Ok(()),
        Some(ProcessBlock::AntiCheat) => Err(AppError::AntiCheatProtected(
            t!("safety.protected.process", name = f.name).into_owned(),
        )),
        Some(_) => Err(AppError::Msg(t!("safety.process.refused", name = f.name).into_owned())),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn facts<'a>(name: &'a str, path: &'a str) -> ProcessFacts<'a> {
        ProcessFacts {
            name,
            session_id: 1,
            own_session: 1,
            own_family: false,
            ancestors: &[],
            image_path: Some(path),
            company: None,
        }
    }

    const APP_PATH: &str = r"C:\Program Files\App\app.exe";

    #[test]
    fn ordinary_apps_can_be_closed() {
        for (name, path) in [
            ("chrome.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            ("Discord.exe", r"C:\Users\x\AppData\Local\Discord\app-1\Discord.exe"),
            ("Spotify.exe", r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe"),
            (
                "msedge.exe",
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            ),
            ("obs64.exe", r"C:\Program Files\obs-studio\bin\64bit\obs64.exe"),
        ] {
            assert_eq!(process_block(&facts(name, path)), None, "{name}");
            assert!(ensure_process_close_allowed(&facts(name, path)).is_ok(), "{name}");
        }
    }

    #[track_caller]
    fn blocked_names(block: ProcessBlock, names: &[&str]) {
        for name in names {
            let f = facts(name, APP_PATH);
            assert_eq!(process_block(&f), Some(block), "{name}");
            assert!(ensure_process_close_allowed(&f).is_err(), "{name}");
        }
    }

    #[test]
    fn refuses_every_anticheat() {
        blocked_names(
            ProcessBlock::AntiCheat,
            &[
                "FACEIT.exe",
                "faceitclient.exe",
                "faceitservice.exe",
                "GamersClub.exe",
                "GCSecure.exe",
                "GCAC.exe",
                "gclauncher.exe",
                "vgc.exe",
                "vgk.exe",
                "vgtray.exe",
                "EasyAntiCheat.exe",
                "EasyAntiCheat_EOS.exe",
                "eac_launcher.exe",
                "BEService.exe",
                "BEDaisy.exe",
                "BattlEyeLauncher.exe",
                "ESEADriver2.exe",
                "PnkBstrA.exe",
                "SGuard64.exe",
                "GameMon.exe",
            ],
        );
        for service in ANTICHEAT_SERVICES {
            let name = format!("{service}.exe");
            assert!(process_block(&facts(&name, APP_PATH)).is_some(), "{name}");
        }
    }

    #[test]
    fn refuses_games_and_launchers() {
        blocked_names(
            ProcessBlock::Game,
            &[
                "cs2.exe",
                "csgo.exe",
                "VALORANT-Win64-Shipping.exe",
                "r5apex.exe",
                "RocketLeague.exe",
            ],
        );
        blocked_names(
            ProcessBlock::Launcher,
            &[
                "steam.exe",
                "steamwebhelper.exe",
                "EpicGamesLauncher.exe",
                "RiotClientServices.exe",
                "Battle.net.exe",
                "EADesktop.exe",
                "upc.exe",
                "GalaxyClient.exe",
                "GameBar.exe",
            ],
        );
    }

    #[test]
    fn refuses_antivirus_and_windows_security() {
        blocked_names(
            ProcessBlock::Security,
            &[
                "MsMpEng.exe",
                "SecurityHealthSystray.exe",
                "smartscreen.exe",
                "AvastUI.exe",
                "avp.exe",
                "bdagent.exe",
                "ekrn.exe",
                "mbamtray.exe",
                "NortonUI.exe",
            ],
        );
    }

    #[test]
    fn refuses_windows_processes() {
        blocked_names(
            ProcessBlock::Windows,
            &[
                "explorer.exe",
                "dwm.exe",
                "csrss.exe",
                "winlogon.exe",
                "lsass.exe",
                "services.exe",
                "svchost.exe",
                "sihost.exe",
                "ctfmon.exe",
                "audiodg.exe",
                "fontdrvhost.exe",
                "ShellExperienceHost.exe",
                "StartMenuExperienceHost.exe",
                "SearchHost.exe",
                "RuntimeBroker.exe",
                "TextInputHost.exe",
                "msedgewebview2.exe",
            ],
        );
    }

    #[test]
    fn refuses_gpu_audio_and_peripheral_software() {
        blocked_names(
            ProcessBlock::Hardware,
            &[
                "nvcontainer.exe",
                "NVIDIA Overlay.exe",
                "RadeonSoftware.exe",
                "AMDRSServ.exe",
                "igfxEM.exe",
                "RtkAudUService64.exe",
                "lghub_agent.exe",
                "LogiOptionsPlus.exe",
                "RazerAppEngine.exe",
                "iCUE.exe",
                "SteelSeriesGG.exe",
                "ArmouryCrate.exe",
                "RTSS.exe",
                "voicemeeter.exe",
            ],
        );
    }

    #[test]
    fn refuses_other_sessions_own_tree_and_unreadable_names() {
        let ok = facts("app.exe", APP_PATH);
        for (session_id, own_session) in [(0, 0), (0, 1), (2, 1)] {
            let f = ProcessFacts {
                session_id,
                own_session,
                ..ok
            };
            assert_eq!(process_block(&f), Some(ProcessBlock::OtherSession));
        }
        let own = ProcessFacts { own_family: true, ..ok };
        assert_eq!(process_block(&own), Some(ProcessBlock::OwnProcess));
        assert_eq!(
            process_block(&facts("FreeBoost.exe", APP_PATH)),
            Some(ProcessBlock::OwnProcess)
        );
        for name in ["", "   ", ".exe", "Registry", "a\u{FFFD}.exe", "a\n.exe"] {
            assert_eq!(
                process_block(&facts(name, APP_PATH)),
                Some(ProcessBlock::Unreadable),
                "{name:?}"
            );
        }
        for image_path in [None, Some(""), Some("  ")] {
            let f = ProcessFacts { image_path, ..ok };
            assert_eq!(process_block(&f), Some(ProcessBlock::Unreadable));
        }
    }

    #[test]
    fn refuses_by_parent_folder_and_company() {
        let ok = facts("app.exe", APP_PATH);
        for parent in ["steam.exe", "cs2.exe", "faceit.exe"] {
            let parents = [parent];
            let f = ProcessFacts {
                ancestors: &parents,
                ..ok
            };
            assert!(process_block(&f).is_some(), "{parent}");
        }
        // Filho do Explorer (o normal de um app aberto pelo usuário) segue liberado.
        let f = ProcessFacts {
            ancestors: &["explorer.exe", "userinit.exe"],
            ..ok
        };
        assert_eq!(process_block(&f), None);
        for path in [
            r"C:\Windows\System32\notepad.exe",
            r"C:\Program Files\WindowsApps\MicrosoftWindows.Client.WebExperience_1\Dashboard\app.exe",
            r"C:\ProgramData\Microsoft\Windows Defender\Platform\1\app.exe",
            r"D:\SteamLibrary\steamapps\common\Game\app.exe",
            r"C:\Program Files (x86)\Steam\bin\app.exe",
            r"C:\Riot Games\VALORANT\live\app.exe",
            r"C:\Program Files\Epic Games\Game\app.exe",
            r"C:\XboxGames\Game\app.exe",
            r"D:\Games\Game\app.exe",
            r"C:\Program Files\FACEIT AC\app.exe",
            r"C:\Program Files\Common Files\Vendor\app.exe",
        ] {
            assert!(process_block(&facts("app.exe", path)).is_some(), "{path}");
        }
        for company in [
            "NVIDIA Corporation",
            "Intel Corporation",
            "Logitech",
            "Avast Software s.r.o.",
            "Valve Corporation",
            "EasyAntiCheat Oy",
        ] {
            let f = ProcessFacts {
                company: Some(company),
                ..ok
            };
            assert!(process_block(&f).is_some(), "{company}");
        }
        let f = ProcessFacts {
            company: Some("Google LLC"),
            ..ok
        };
        assert_eq!(process_block(&f), None);
    }

    #[test]
    fn hardening_service_keys_cover_all_anticheats() {
        for name in ANTICHEAT_SERVICES {
            for path in [
                format!(r"SYSTEM\CurrentControlSet\Services\{name}"),
                format!(
                    r"HKLM\\SyStEm//CONTROLSET001\\SERVICES\\{}\Parameters",
                    name.to_lowercase()
                ),
                format!(
                    r"HKEY_LOCAL_MACHINE\SYSTEM\ControlSet123\Services\{}",
                    name.to_uppercase()
                ),
            ] {
                assert!(is_protected_registry(&path), "{path}");
                assert!(ensure_registry_allowed(&path).is_err());
            }
        }
        for service in ["Tcpip", "W32Time", "ResearchSvc"] {
            assert!(ensure_registry_allowed(&format!(r"SYSTEM\CurrentControlSet\Services\{service}")).is_ok());
        }
    }

    #[test]
    fn blocks_anticheat() {
        assert!(is_protected_service("vgk"));
        assert!(is_protected_service("FACEIT"));
        assert!(is_protected_path(r"C:\Program Files\FACEIT AC\faceit.sys"));
        assert!(is_protected_path(
            r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\cs2.exe"
        ));
        assert!(is_protected_registry(
            r"SYSTEM\CurrentControlSet\Services\EasyAntiCheat"
        ));
        assert!(!is_protected_path(r"C:\Users\x\AppData\Local\Temp\abc.tmp"));
        assert!(!is_protected_service("DiagTrack"));
    }

    #[test]
    fn refusal_messages_are_translated() {
        // Sem set_locale (testes) o idioma é en.
        let err = ensure_service_allowed("vgk").unwrap_err();
        assert!(
            matches!(&err, AppError::AntiCheatProtected(d) if d == "service vgk"),
            "{err}"
        );
        assert_eq!(
            t!("safety.protected.service", locale = "pt-BR", name = "vgk"),
            "serviço vgk"
        );
        let task = format!(r"{APPX_SYSTEM_APP_DATA}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify");
        let err = ensure_appx_startup_state_allowed(crate::util::registry::Hive::Hklm, &task, "State", 2).unwrap_err();
        assert!(err.to_string().ends_with("(HKCU only)."), "{err}");
    }

    #[test]
    fn short_8dot3_names_are_expanded_before_comparing() {
        assert!(has_short_name(r"C:\PROGRA~2\STEAM~1\x.exe"));
        assert!(!has_short_name(r"C:\Users\x\AppData\Local\Temp\~DF1234.tmp"));
        assert!(!has_short_name(r"C:\Users\x\Documents\~$relatorio.docx"));
        let t = crate::cleanup::fsutil::tests::TempDir::new("safety-short");
        // "\riot games\" vira "RIOTGA~1" no nome curto: o trecho só aparece no nome longo.
        let long = t.file(r"Riot Games\driver.sys", 1);
        assert!(is_protected_path(&long.to_string_lossy()));
        let dir = long.parent().unwrap();
        let Some(short) = crate::cleanup::fsutil::tests::short_path(dir) else {
            println!("volume sem nomes 8.3: teste pulado");
            return;
        };
        let short_s = short.to_string_lossy().into_owned();
        assert!(
            !PROTECTED_PATH_FRAGMENTS
                .iter()
                .any(|f| format!(r"{short_s}\driver.sys").to_ascii_lowercase().contains(f)),
            "{short_s}"
        );
        assert!(is_protected_path(&format!(r"{short_s}\driver.sys")));
        // O fim do caminho não existe: expande a parte que existe.
        assert!(is_protected_path(&format!(r"{short_s}\nao-existe\x.sys")));
        assert!(!is_protected_path(&t.0.join(r"Outra\x.tmp").to_string_lossy()));
    }

    #[test]
    fn test_sandbox_only_allows_the_disposable_key() {
        use crate::util::registry::Hive;
        assert!(ensure_test_registry_sandbox(Hive::Hkcu, r"Software\FreeBoostTest").is_ok());
        assert!(ensure_test_registry_sandbox(Hive::Hkcu, r"software\freeboosttest\a\b").is_ok());
        assert!(ensure_test_registry_sandbox(Hive::Hkcu, r"Software\FreeBoostTester").is_err());
        assert!(ensure_test_registry_sandbox(Hive::Hklm, r"Software\FreeBoostTest\x").is_err());
        assert!(ensure_test_registry_sandbox(Hive::Hkcu, r"Control Panel\Desktop").is_err());
    }

    #[test]
    fn appx_startup_state_is_the_only_write_in_system_app_data() {
        use crate::util::registry::Hive;
        let task = format!(r"{APPX_SYSTEM_APP_DATA}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify");
        // Escrita genérica: a subárvore inteira é recusada (pelo HKCU\Software\Classes e pelo HKCR).
        for k in [
            task.clone(),
            APPX_SYSTEM_APP_DATA.to_string(),
            task.to_ascii_uppercase(),
            task.replace('\\', "/"),
            task.replace(r"AppModel\", r"AppModel\\"),
            r"Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\X_y\T".into(),
        ] {
            assert!(is_appx_system_app_data(&k), "{k}");
            assert!(ensure_registry_allowed(&k).is_err(), "{k}");
        }
        // Vizinhas continuam como antes.
        for k in [
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            r"Software\FreeBoostTest\SystemAppData\X_y\T",
        ] {
            assert!(!is_appx_system_app_data(k), "{k}");
            assert!(ensure_registry_allowed(k).is_ok(), "{k}");
        }

        // A porta restrita: só HKCU, só <família>\<tarefa>, só State, só 1 ou 2.
        assert!(ensure_appx_startup_state_allowed(Hive::Hkcu, &task, "State", APPX_STARTUP_ENABLED).is_ok());
        assert!(ensure_appx_startup_state_allowed(Hive::Hkcu, &task, "state", APPX_STARTUP_DISABLED_BY_USER).is_ok());
        let lower = task.to_ascii_lowercase();
        assert!(ensure_appx_startup_state_allowed(Hive::Hkcu, &lower, "State", 2).is_ok());
        for state in [0, 3, 4, 5, u32::MAX] {
            assert!(
                ensure_appx_startup_state_allowed(Hive::Hkcu, &task, "State", state).is_err(),
                "{state}"
            );
        }
        for value in ["UserEnabledStartupOnce", "ShowNotification", "", "State2"] {
            assert!(
                ensure_appx_startup_state_allowed(Hive::Hkcu, &task, value, 2).is_err(),
                "{value}"
            );
        }
        assert!(ensure_appx_startup_state_allowed(Hive::Hklm, &task, "State", 2).is_err());
        assert!(ensure_appx_startup_state_allowed(Hive::Hkcr, &task, "State", 2).is_err());
        for k in [
            APPX_SYSTEM_APP_DATA.to_string(),
            format!(r"{APPX_SYSTEM_APP_DATA}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0"),
            format!(r"{APPX_SYSTEM_APP_DATA}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify\Sub"),
            format!(r"{APPX_SYSTEM_APP_DATA}\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\.."),
            format!(r"{APPX_SYSTEM_APP_DATA}\..\Repository\Spotify"),
            format!(r"{APPX_SYSTEM_APP_DATA}\semPublisher\Spotify"),
            format!(r"{APPX_SYSTEM_APP_DATA}X\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify"),
            format!(r"{APPX_SYSTEM_APP_DATA}\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0\Spotify"),
            r"Software\Microsoft\Windows\CurrentVersion\Run\X_y\T".into(),
            r"Software\FreeBoostTest\X_y\T".into(),
        ] {
            assert!(
                ensure_appx_startup_state_allowed(Hive::Hkcu, &k, "State", 2).is_err(),
                "{k}"
            );
        }
        // Anti-cheat/Steam: nem pela porta restrita.
        for fam in ["Steam.Client_abc123", "FACEIT.Client_abc123", "Riot.Vanguard_abc123"] {
            let k = format!(r"{APPX_SYSTEM_APP_DATA}\{fam}\Startup");
            let err = ensure_appx_startup_state_allowed(Hive::Hkcu, &k, "State", 1).unwrap_err();
            assert!(matches!(err, AppError::AntiCheatProtected(_)), "{fam}");
        }
        assert!(is_valid_package_family_name("Microsoft.WindowsTerminal_8wekyb3d8bbwe"));
        assert!(!is_valid_package_family_name("a_b_c"));
        assert!(!is_valid_package_family_name("a b_c"));
        assert!(is_valid_startup_task_id("StartTerminalOnLoginTask"));
        assert!(!is_valid_startup_task_id(" "));
        assert!(!is_valid_startup_task_id("a\\b"));
    }

    #[test]
    fn service_names_match_precisely() {
        // Anti-cheats e variantes de nome continuam protegidos.
        for s in [
            "FACEIT",
            "faceit",
            "FACEITService",
            "faceit_ac",
            "GCSecure",
            "GamersClubAC",
            "gcac",
            "vgc",
            "VGK",
            "EasyAntiCheat",
            "EasyAntiCheat_EOS",
            "EasyAntiCheat_EOSSys",
            "BEService",
            "BEService_x64",
            "BEDaisy",
            "BattlEye",
            "ESEADriver2",
            "ESEAClient",
            "PnkBstrA",
            "Steam Client Service",
            "SteamService",
        ] {
            assert!(is_protected_service(s), "deveria ser protegido: {s}");
            assert!(is_anticheat_service(s), "deveria ser anti-cheat: {s}");
        }
        // Trecho curto no meio do nome não conta ("esea" em "ResearchSvc", "vgc" em "AVGCtl"...).
        for s in [
            "ResearchSvc",
            "AVGCtl",
            "MyVgkTool",
            "TrkWks",
            "MapsBroker",
            "XblAuthManager",
            "PcaSvc",
            "Fax",
        ] {
            assert!(!is_protected_service(s), "não deveria ser protegido: {s}");
        }
        // Dependências do Windows: protegidas contra mudança, mas não são anti-cheat.
        assert!(is_protected_service("W32Time"));
        assert!(is_protected_service("w32time"));
        assert!(!is_anticheat_service("W32Time"));
    }

    #[test]
    fn non_destructive_service_ops() {
        // Iniciar/ressincronizar o relógio é permitido; parar/desativar continua bloqueado.
        assert!(ensure_service_start_allowed("W32Time").is_ok());
        assert!(ensure_service_allowed("W32Time").is_err());
        assert!(ensure_service_start_allowed("BFE").is_ok());
        assert!(ensure_service_allowed("BFE").is_err());
        // Anti-cheat: nem iniciar.
        for s in [
            "vgk",
            "FACEIT",
            "EasyAntiCheat",
            "BEService",
            "ESEADriver2",
            "Steam Client Service",
        ] {
            assert!(ensure_service_start_allowed(s).is_err(), "{s}");
        }
    }

    const CFG: &str = r"C:\Program Files (x86)\Steam\userdata\123456\730\local\cfg";

    #[test]
    fn cs2_benchmark_allows_only_its_two_files() {
        assert_eq!(
            cs2_config_kind(&format!(r"{CFG}\cs2_video.txt")),
            Some(Cs2ConfigFile::Video)
        );
        assert_eq!(
            cs2_config_kind(&format!(r"{CFG}\cs2_machine_convars.vcfg")),
            Some(Cs2ConfigFile::MachineConvars)
        );
        // Maiúsculas, barras normais e o prefixo do canonicalize não mudam nada.
        assert_eq!(
            cs2_config_kind(r"\\?\D:/STEAM/userdata/9/730/local/cfg/CS2_VIDEO.TXT"),
            Some(Cs2ConfigFile::Video)
        );
        for p in [
            format!(r"{CFG}\cs2_user_convars_0_slot0.vcfg"),
            format!(r"{CFG}\cs2_user_keys_0_slot0.vcfg"),
            format!(r"{CFG}\cs2_video.txt.bak"),
            format!(r"{CFG}\..\cfg\cs2_video.txt"),
            format!(r"{CFG}\.\cs2_video.txt"),
            r"C:\Program Files (x86)\Steam\userdata\123\570\local\cfg\cs2_video.txt".into(),
            r"C:\Program Files (x86)\Steam\userdata\abc\730\local\cfg\cs2_video.txt".into(),
            r"C:\Program Files (x86)\Steam\userdata\123\config\localconfig.vdf".into(),
            r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\cfg\autoexec.cfg"
                .into(),
            r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\pak01_dir.vpk"
                .into(),
            r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"
                .into(),
            r"C:\Program Files (x86)\Steam\steamapps\workshop\content\730\3240880604\3240880604_dir.vpk".into(),
            r"\\server\share\userdata\1\730\local\cfg\cs2_video.txt".into(),
            r"cs2_video.txt".into(),
        ] {
            assert_eq!(cs2_config_kind(&p), None, "deveria recusar: {p}");
        }
        // A trava geral continua bloqueando os mesmos arquivos para o resto do app.
        assert!(ensure_path_allowed(&format!(r"{CFG}\cs2_video.txt")).is_err());
        assert!(ensure_path_allowed(&format!(r"{CFG}\cs2_machine_convars.vcfg")).is_err());
    }

    #[test]
    fn cs2_edit_only_touches_allowed_lines() {
        let video = "\"video.cfg\"\n{\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.msaa_samples\"\t\t\"0\"\n}\n";
        let ok = video.replace("\"setting.msaa_samples\"\t\t\"0\"", "\"setting.msaa_samples\"\t\t\"4\"");
        assert!(only_keys_changed(video, &ok, CS2_VIDEO_KEYS));
        // Inserir/remover uma chave permitida também vale.
        let inserted = video.replace("}\n", "\t\"setting.shaderquality\"\t\t\"0\"\n}\n");
        assert!(only_keys_changed(video, &inserted, CS2_VIDEO_KEYS));
        assert!(only_keys_changed(&inserted, video, CS2_VIDEO_KEYS));
        // A tela não é qualidade gráfica: tem a própria lista e a própria checagem.
        let res = video.replace("\"1280\"", "\"1920\"");
        assert!(!only_keys_changed(video, &res, CS2_VIDEO_KEYS));
        // Reescrever o arquivo (outra formatação) também não.
        assert!(!only_keys_changed(video, &video.replace('\t', "    "), CS2_VIDEO_KEYS));

        let convars = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"fps_max\"\t\t\"0\"\n\t\t\"r_fullscreen_gamma\"\t\t\"2.2\"\n\t}\n}\n";
        let restored = convars.replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"400\"");
        assert!(only_keys_changed(convars, &restored, CS2_MACHINE_CONVARS_KEYS));
        let other = convars.replace("\"2.2\"", "\"2\"");
        assert!(
            !only_keys_changed(convars, &other, CS2_MACHINE_CONVARS_KEYS),
            "o brilho não é liberado"
        );
        // Chave de vídeo no arquivo de convars não vale (cada arquivo tem a sua lista).
        assert!(!only_keys_changed(video, &ok, CS2_MACHINE_CONVARS_KEYS));
    }

    #[test]
    fn cs2_edit_check_refuses_other_paths_before_reading_anything() {
        let err = ensure_cs2_config_edit_allowed(r"C:\Windows\win.ini", "a", "a").unwrap_err();
        assert!(matches!(err, AppError::AntiCheatProtected(_)));
        // Caminho certo, mas inexistente (o benchmark nunca cria esses arquivos).
        let missing = r"Z:\nao\existe\userdata\1\730\local\cfg\cs2_video.txt";
        assert!(ensure_cs2_config_edit_allowed(missing, "a", "a").is_err());
    }

    /// Pasta `%TEMP%\freeboost-test-*` com o caminho real (sem nomes curtos `~1`).
    pub(crate) fn real_temp_dir(tag: &str) -> crate::cleanup::fsutil::tests::TempDir {
        crate::cleanup::fsutil::tests::TempDir::new(tag)
    }

    /// Junção `link` -> `target` (`mklink /J` não pede administrador). Só dentro de `%TEMP%\freeboost-test-*`.
    pub(crate) fn make_junction(link: &std::path::Path, target: &std::path::Path) {
        assert!(link.to_string_lossy().contains("freeboost-test-"));
        let out = crate::util::hidden_command("cmd.exe")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn cs2_edit_check_with_real_files_and_junction() {
        let base = real_temp_dir("safety");
        let video = "\"video.cfg\"\n{\n\t\"setting.mat_vsync\"\t\t\"1\"\n\t\"setting.defaultres\"\t\t\"1920\"\n}\n";
        let ok_new = video.replace("\"setting.mat_vsync\"\t\t\"1\"", "\"setting.mat_vsync\"\t\t\"0\"");
        let screen_new = video.replace("1920", "1280");

        let cfg = base.join(r"userdata\123\730\local\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cfg.join("cs2_video.txt");
        std::fs::write(&file, video).unwrap();
        let path = file.to_string_lossy().into_owned();
        assert_eq!(
            ensure_cs2_config_edit_allowed(&path, video, &ok_new).unwrap(),
            Cs2ConfigFile::Video
        );
        assert!(ensure_cs2_config_edit_allowed(&path, video, &screen_new).is_ok());
        let line = "\t\"setting.defaultres\"\t\t\"1920\"\n";
        for bad in [
            // Valor fora do permitido, linha removida, duplicada ou reformatada, e chaves de fora da lista.
            video.replace("1920", "0"),
            video.replace("1920", "1280x"),
            video.replace("1920", "01280"),
            video.replace(line, ""),
            video.replace(line, &format!("{line}{line}")),
            video.replace(line, "\t\"setting.defaultres\" \"1280\"\n"),
            video.replace("}\n", "\t\"setting.monitor_index\"\t\t\"1\"\n}\n"),
            video.replace("}\n", "\t\"setting.high_dpi\"\t\t\"1\"\n}\n"),
        ] {
            assert!(ensure_cs2_config_edit_allowed(&path, video, &bad).is_err(), "{bad}");
        }

        // Conta "456" é uma junção para outra pasta: recusa, mesmo com o nome certo.
        let elsewhere = base.join(r"outro\730\local\cfg");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("cs2_video.txt"), video).unwrap();
        make_junction(&base.join(r"userdata\456"), &base.join("outro"));
        let via_junction = base.join(r"userdata\456\730\local\cfg\cs2_video.txt");
        assert!(via_junction.is_file());
        let err = ensure_cs2_config_edit_allowed(&via_junction.to_string_lossy(), video, &ok_new).unwrap_err();
        assert!(matches!(err, AppError::AntiCheatProtected(_)), "{err}");
        // A mensagem mostra só o nome do arquivo (nunca `userdata\<id>`).
        assert!(
            !err.to_string().contains("userdata") && err.to_string().contains("cs2_video.txt"),
            "{err}"
        );
        // A checagem só de caminho (usada antes das rodadas) dá o mesmo veredito.
        assert!(cs2_config_path_is_real(&path));
        assert!(!cs2_config_path_is_real(&via_junction.to_string_lossy()));
        assert!(!cs2_config_path_is_real(r"C:\Windows\win.ini"));

        // Junção no lugar da pasta `cfg`.
        let cfg2 = base.join(r"userdata\789\730\local");
        std::fs::create_dir_all(&cfg2).unwrap();
        make_junction(&cfg2.join("cfg"), &elsewhere);
        let err = ensure_cs2_config_edit_allowed(&cfg2.join(r"cfg\cs2_video.txt").to_string_lossy(), video, &ok_new);
        assert!(err.is_err());
        assert!(!cs2_config_path_is_real(
            &cfg2.join(r"cfg\cs2_video.txt").to_string_lossy()
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cs2_convar_values_are_strict() {
        for (key, value) in [
            ("fps_max", "0"),
            ("fps_max", "0.000000"),
            ("fps_max", "356.674164"),
            ("fps_max", "999"),
            ("fps_max_ui$2", "10000"),
            ("r_player_visibility_mode", "0"),
        ] {
            assert!(cs2_convar_value_allowed(key, value), "{key}={value}");
        }
        for (key, value) in [
            ("fps_max", ""),
            ("fps_max", "-1"),
            ("fps_max", "+60"),
            ("fps_max", "1e3"),
            ("fps_max", "60."),
            ("fps_max", "inf"),
            ("fps_max", "10001"),
            ("fps_max", "999999"),
            ("fps_max", "999 "),
            ("fps_max", "60; quit"),
            ("r_player_visibility_mode", "2"),
            ("fps_max_ui", "60"),
            ("r_fullscreen_gamma", "2"),
        ] {
            assert!(!cs2_convar_value_allowed(key, value), "{key}={value}");
        }
        let old = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"cl_radar_scale\"\t\"1\"\n\t\t\"fps_max\"\t\"0\"\n\t\t\"fps_max_ui$2\"\t\"60\"\n\t\t\"r_player_visibility_mode\"\t\"1\"\n\t}\n}\n";
        let ok = |base: &str, new: &str| {
            only_keys_changed(base, new, CS2_MACHINE_CONVARS_KEYS) && convar_lines_allowed(base, new)
        };
        let swap = |a: &str, b: &str| {
            let new = old.replace(a, b);
            assert_ne!(new, old);
            new
        };
        assert!(
            ok(old, old) && ok(old, &swap("\"60\"", "\"240\"")) && ok(old, &swap("mode\"\t\"1\"", "mode\"\t\"0\""))
        );
        // Só a `fps_max` pode sumir; qualquer chave permitida pode ser reinserida dentro do bloco `"convars"`.
        let without_fps = swap("\t\t\"fps_max\"\t\"0\"\n", "");
        assert!(ok(old, &without_fps) && ok(&without_fps, old));
        let without_ui = swap("\t\t\"fps_max_ui$2\"\t\"60\"\n", "");
        let without_vis = swap("\t\t\"r_player_visibility_mode\"\t\"1\"\n", "");
        let without_both = without_ui.replace("\t\t\"r_player_visibility_mode\"\t\"1\"\n", "");
        assert!(ok(&without_ui, old));
        assert!(ok(&without_vis, old));
        assert!(ok(&without_both, old));
        for bad in [
            without_ui.clone(),
            without_vis.clone(),
            swap("\"60\"", "\"-1\""),
            swap("\"60\"", "\"60\" // x"),
            swap("mode\"\t\"1\"", "mode\"\t\"9\""),
            swap("\"1\"\n\t\t\"fps_max\"", "\"2\"\n\t\t\"fps_max\""),
            swap("\t}\n}", "\t\t\"r_player_visibility_mode\"\t\"0\"\n\t}\n}"),
            swap("\t\"convars\"", "\t\"r_player_visibility_mode\"\t\"0\"\n\t\"convars\""),
            format!("{old}\t\"fps_max\"\t\"0\"\n"),
        ] {
            assert!(!ok(old, &bad), "{bad}");
        }
        // Inserções inválidas quando a chave falta: fora do bloco, duplicada, valor inválido, ou outra chave.
        assert!(!ok(
            &without_vis,
            &without_vis.replace("\t\"convars\"", "\t\"r_player_visibility_mode\"\t\"1\"\n\t\"convars\"")
        ));
        assert!(!ok(
            &without_vis,
            &format!("{without_vis}\t\"r_player_visibility_mode\"\t\"1\"\n")
        ));
        assert!(!ok(
            &without_vis,
            &without_vis.replace(
                "\t}\n}",
                "\t\t\"r_player_visibility_mode\"\t\"1\"\n\t\t\"r_player_visibility_mode\"\t\"0\"\n\t}\n}"
            )
        ));
        assert!(!ok(
            &without_vis,
            &without_vis.replace("\t}\n}", "\t\t\"r_player_visibility_mode\"\t\"9\"\n\t}\n}")
        ));
        assert!(!ok(
            &without_vis,
            &without_vis.replace("\t}\n}", "\t\t\"r_player_visibility_mode\"\t\"1\" // x\n\t}\n}")
        ));
        assert!(!ok(
            &without_vis,
            &without_vis.replace("\t}\n}", "\t\t\"r_fullscreen_gamma\"\t\"2\"\n\t}\n}")
        ));
        // Sem bloco `"convars"`, só `fps_max` pode ser inserida e só dentro do único bloco `{ }`.
        let no_convars = "\"config\"\n{\n\t\"cl_radar_scale\"\t\"1\"\n}\n";
        assert!(ok(no_convars, &no_convars.replace("}\n", "\t\"fps_max\"\t\"0\"\n}\n")));
        assert!(!ok(no_convars, &format!("{no_convars}\t\"fps_max\"\t\"0\"\n")));
        assert!(!ok(no_convars, &format!("\t\"fps_max\"\t\"0\"\n{no_convars}")));
        assert!(!ok(
            no_convars,
            &no_convars.replace("}\n", "\t\"fps_max_ui$2\"\t\"60\"\n}\n")
        ));
        assert!(!ok(
            no_convars,
            &no_convars.replace("}\n", "\t\"r_player_visibility_mode\"\t\"1\"\n}\n")
        ));
    }

    #[test]
    fn cs2_telemetry_allows_only_in_place_0_1_2_edits() {
        const KEY: &str = "cl_hud_telemetry_frametime_show";
        for value in ["0", "1", "2"] {
            assert!(cs2_convar_value_allowed(KEY, value), "{value}");
        }
        for value in ["", "-1", "3", "0.0", "1.0", "1 ", "2; quit"] {
            assert!(!cs2_convar_value_allowed(KEY, value), "{value}");
        }
        assert!(!cs2_convar_value_allowed("cl_hud_telemetry_fps_show", "1"));
        assert!(!cs2_convar_value_allowed("cl_hud_telemetry_ping_show", "1"));

        let base = real_temp_dir("safety-telemetry");
        let cfg = base.join(r"userdata\123\730\local\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cfg.join("cs2_machine_convars.vcfg");
        let old = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"cl_hud_telemetry_frametime_show\"\t\t\"0\"\n\t\t\"fps_max\"\t\t\"0\"\n\t\t\"r_fullscreen_gamma\"\t\t\"2.2\"\n\t}\n}\n";
        std::fs::write(&file, old).unwrap();
        let path = file.to_string_lossy().into_owned();

        let line0 = "\t\t\"cl_hud_telemetry_frametime_show\"\t\t\"0\"\n";
        for value in ["0", "1", "2"] {
            let new = old.replace(line0, &format!("\t\t\"{KEY}\"\t\t\"{value}\"\n"));
            assert_eq!(
                ensure_cs2_config_edit_allowed(&path, old, &new).unwrap(),
                Cs2ConfigFile::MachineConvars,
                "{value}"
            );
        }
        let both = old
            .replace(line0, &format!("\t\t\"{KEY}\"\t\t\"1\"\n"))
            .replace("\"fps_max\"\t\t\"0\"", "\"fps_max\"\t\t\"400\"");
        assert!(ensure_cs2_config_edit_allowed(&path, old, &both).is_ok());

        let without = old.replace(line0, "");
        for bad in [
            without.clone(),
            old.replace(line0, &format!("\t\t\"{KEY}\"\t\t\"3\"\n")),
            old.replace(line0, &format!("\t\t\"{KEY}\"\t\t\"-1\"\n")),
            old.replace(line0, &format!("\t\t\"{KEY}\" \"1\"\n")),
            old.replace(line0, &format!("\t\t\"{KEY}\"\t\t\"1\" // x\n")),
            old.replace(line0, &format!("{line0}\t\t\"{KEY}\"\t\t\"1\"\n")),
            old.replace("\"2.2\"", "\"2.0\""),
            old.replace("\t}\n}", "\t\t\"cl_hud_telemetry_fps_show\"\t\t\"1\"\n\t}\n}"),
        ] {
            assert!(ensure_cs2_config_edit_allowed(&path, old, &bad).is_err(), "{bad}");
        }

        // Inserir quando a linha não existe: recusado (com e sem bloco "convars").
        std::fs::write(&file, &without).unwrap();
        assert!(ensure_cs2_config_edit_allowed(&path, &without, old).is_err());
        let inserted = old.replace(line0, &format!("\t\t\"{KEY}\"\t\t\"1\"\n"));
        assert!(ensure_cs2_config_edit_allowed(&path, &without, &inserted).is_err());
        let no_convars = "\"config\"\n{\n\t\"fps_max\"\t\t\"0\"\n}\n";
        std::fs::write(&file, no_convars).unwrap();
        let no_convars_inserted = no_convars.replace("}\n", &format!("\t\"{KEY}\"\t\t\"1\"\n}}\n"));
        assert!(ensure_cs2_config_edit_allowed(&path, no_convars, &no_convars_inserted).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cs2_screen_values_are_strict() {
        let rate = |n: &str, d: &str| {
            format!(
                "{{\n\t\"setting.refreshrate_numerator\"\t\t\"{n}\"\n\t\"setting.refreshrate_denominator\"\t\t\"{d}\"\n}}\n"
            )
        };
        let old = rate("144", "1");
        for (n, d) in [("0", "0"), ("60000", "1001"), ("310470000", "2587200")] {
            assert!(screen_lines_allowed(&old, &rate(n, d)), "{n}/{d}");
        }
        for (n, d) in [("144", "0"), ("0", "1"), ("144001", "1"), ("60", "1000"), ("-60", "1")] {
            assert!(!screen_lines_allowed(&old, &rate(n, d)), "{n}/{d}");
        }
        assert!(cs2_screen_value_allowed("setting.fullscreen", "1"));
        for (key, value) in [
            ("setting.fullscreen", "2"),
            ("setting.aspectratiomode", "3"),
            ("setting.defaultresheight", "99999"),
            ("setting.monitor_index", "0"),
        ] {
            assert!(!cs2_screen_value_allowed(key, value), "{key}={value}");
        }
    }

    #[test]
    fn autoexec_guard_accepts_only_that_file_of_that_install() {
        let base = real_temp_dir("safety-autoexec");
        let cs2 = base.join(r"steamapps\common\Counter-Strike Global Offensive");
        let cfg = cs2.join(r"game\csgo\cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let file = cs2_autoexec_path(&cs2);
        let path = file.to_string_lossy().into_owned();
        let block = b"// FreeBoost: inicio\r\nexec \"a\"\r\n// FreeBoost: fim\r\n";
        // Criar (ainda não existe) e, com a barra trocada, o mesmo arquivo.
        assert!(ensure_cs2_autoexec_edit_allowed(&cs2, &path, None, Some(block)).is_ok());
        assert!(ensure_cs2_autoexec_edit_allowed(&cs2, &path.replace('\\', "/"), None, Some(block)).is_ok());
        // A trava geral continua recusando o mesmo arquivo para o resto do app.
        assert!(ensure_path_allowed(&path).is_err());
        let dir = cfg.to_string_lossy();
        for bad in [
            format!(r"{dir}\config.cfg"),
            format!(r"{dir}\autoexec.cfg.bak"),
            format!(r"{dir}\autoexec.cfg."),
            format!(r"{dir}\autoexec.cfg:stream"),
            format!(r"{dir}\..\cfg\autoexec.cfg"),
            format!(r"{dir}\sub\autoexec.cfg"),
            format!(r"{}\game\csgo\autoexec.cfg", cs2.display()),
            format!(r"{}\outro\game\csgo\cfg\autoexec.cfg", base.display()),
            format!(r"\\localhost\c$\{}", &path[3..]),
            "autoexec.cfg".to_string(),
        ] {
            let err = ensure_cs2_autoexec_edit_allowed(&cs2, &bad, None, Some(block)).unwrap_err();
            assert!(matches!(err, AppError::AntiCheatProtected(_)), "{bad}");
        }
        // Fora do bloco nada muda: nem reescrever, nem apagar o que é do usuário.
        std::fs::write(&file, "bind x y\r\n").unwrap();
        let old: &[u8] = b"bind x y\r\n";
        let added = [old, block].concat();
        assert!(ensure_cs2_autoexec_edit_allowed(&cs2, &path, Some(old), Some(&added)).is_ok());
        for bad in [Some(b"bind x z\r\n".as_slice()), Some(b"".as_slice()), None] {
            assert!(ensure_cs2_autoexec_edit_allowed(&cs2, &path, Some(old), bad).is_err());
        }
        // Uma pasta chamada autoexec.cfg não é o arquivo.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!cs2_autoexec_path_is_real(&cs2, &path));
        std::fs::remove_dir(&file).unwrap();

        // Junção no lugar de `cfg`, e a instalação inteira atrás de uma junção.
        let linked = base.join("linked");
        std::fs::create_dir_all(linked.join(r"game\csgo")).unwrap();
        make_junction(&linked.join(r"game\csgo\cfg"), &cfg);
        assert!(!cs2_autoexec_path_is_real(
            &linked,
            &cs2_autoexec_path(&linked).to_string_lossy()
        ));
        let via = base.join("whole");
        make_junction(&via, &cs2);
        assert!(!cs2_autoexec_path_is_real(
            &via,
            &cs2_autoexec_path(&via).to_string_lossy()
        ));
        // O próprio arquivo como link para outro (criar link pede permissão; sem ela, fica de fora).
        let other = base.join("other.cfg");
        std::fs::write(&other, "x").unwrap();
        match std::os::windows::fs::symlink_file(&other, &file) {
            Ok(()) => assert!(!cs2_autoexec_path_is_real(&cs2, &path)),
            Err(e) => println!("sem permissão para criar link simbólico: {e}"),
        }
        for link in [via, linked.join(r"game\csgo\cfg")] {
            let _ = std::fs::remove_dir(link);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cs2_console_log_read_only() {
        let base = r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\csgo";
        assert!(ensure_cs2_console_read_allowed(&format!(r"{base}\console.log")).is_ok());
        assert!(ensure_cs2_console_read_allowed(&format!(r"{base}\cfg\config.cfg")).is_err());
        assert!(ensure_cs2_console_read_allowed(&format!(r"{base}\..\csgo\console.log")).is_err());
        assert!(ensure_cs2_console_read_allowed("console.log").is_err());
    }

    #[test]
    fn resume_task_is_fixed() {
        let exe = r"C:\Program Files\FreeBoost\freeboost.exe";
        assert!(check_resume_task(RESUME_TASK_NAME, exe, RESUME_TASK_ARG, exe).is_ok());
        assert!(
            check_resume_task(
                RESUME_TASK_NAME,
                r"C:/PROGRAM FILES/FreeBoost/FreeBoost.exe",
                RESUME_TASK_ARG,
                exe
            )
            .is_ok()
        );
        assert!(check_resume_task(r"\FreeBoost\Outra", exe, RESUME_TASK_ARG, exe).is_err());
        assert!(check_resume_task(r"\ResumeBenchmark", exe, RESUME_TASK_ARG, exe).is_err());
        assert!(check_resume_task(RESUME_TASK_NAME, r"C:\Windows\System32\cmd.exe", RESUME_TASK_ARG, exe).is_err());
        assert!(
            check_resume_task(
                RESUME_TASK_NAME,
                r"C:\Steam\steamapps\common\cs2.exe",
                RESUME_TASK_ARG,
                exe
            )
            .is_err()
        );
        assert!(check_resume_task(RESUME_TASK_NAME, exe, "--resume-benchmark & calc", exe).is_err());
        assert!(check_resume_task(RESUME_TASK_NAME, exe, "", exe).is_err());
    }
}
