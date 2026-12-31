//! Onde estão a Steam, o CS2, o `console.log`, a config do usuário ativo e o mapa da Workshop.
//! Tudo somente leitura. Nunca mostra nem grava o SteamID/nome da conta.

use std::path::{Path, PathBuf};

use crate::util::registry::{Hive, RegData, read_value};

/// "CS2 FPS BENCHMARK DUST2" (Workshop, autor FPS Heaven).
pub const MAP_ID: &str = "3240880604";
pub const MAP_URL: &str = "steam://url/CommunityFilePage/3240880604";
pub const CS2_APP_ID: u32 = 730;

const ACTIVE_PROCESS: &str = r"Software\Valve\Steam\ActiveProcess";

#[derive(Debug, Clone)]
pub struct Paths {
    pub steam_exe: PathBuf,
    pub console_log: PathBuf,
    /// `userdata\<id>\730\local\cfg` do usuário logado (se achou).
    pub cfg_dir: Option<PathBuf>,
    pub active_user: Option<u32>,
    /// Pasta `steamapps\workshop` de cada biblioteca (o mapa fica numa delas).
    pub workshop_dirs: Vec<PathBuf>,
    /// O `appmanifest_730.acf` diz que o CS2 precisa atualizar (ou está atualizando).
    pub update_pending: bool,
}

/// Bits do `StateFlags` do appmanifest que indicam atualização pendente ou em andamento
/// (UpdateRequired, UpdateRunning, UpdatePaused, UpdateStarted, Validating, AddingFiles,
/// Preallocating, Downloading, Staging, Committing).
const UPDATE_FLAGS: u64 = (1 << 1) | (1 << 8) | (1 << 9) | (1 << 10) | (0b11_1111 << 17);

/// O CS2 precisa atualizar antes de abrir (puro, para testar). Sem o dado, não bloqueia.
pub fn needs_update(state_flags: Option<u64>) -> bool {
    state_flags.is_some_and(|f| f & UPDATE_FLAGS != 0)
}

impl Paths {
    pub fn video(&self) -> Option<PathBuf> {
        self.cfg_dir.as_ref().map(|d| d.join("cs2_video.txt"))
    }
    pub fn machine_convars(&self) -> Option<PathBuf> {
        self.cfg_dir.as_ref().map(|d| d.join("cs2_machine_convars.vcfg"))
    }
}

fn reg_dword(name: &str) -> Option<u32> {
    match read_value(Hive::Hkcu, ACTIVE_PROCESS, name).ok()?? {
        RegData::Dword(v) => Some(v),
        _ => None,
    }
}

/// Conta logada na Steam agora (`ActiveUser`; 0 = ninguém).
pub fn active_user() -> Option<u32> {
    reg_dword("ActiveUser").filter(|v| *v != 0)
}

/// A Steam registrou um processo ativo (`pid` != 0). Conferir com a lista de processos.
pub fn steam_pid() -> Option<u32> {
    reg_dword("pid").filter(|v| *v != 0)
}

/// Localiza tudo (somente leitura). `None` se a Steam ou o CS2 não estiverem instalados.
pub fn locate() -> Option<Paths> {
    let steam = steamlocate::SteamDir::locate().ok()?;
    let (app, library) = steam.find_app(CS2_APP_ID).ok()??;
    let cs2_dir = library.resolve_app_dir(&app);
    if !cs2_dir.is_dir() {
        return None;
    }
    let workshop_dirs = steam
        .libraries()
        .map(|libs| libs.flatten().map(|l| l.path().join(r"steamapps\workshop")).collect())
        .unwrap_or_default();
    let active_user = active_user();
    let cfg_dir = pick_cfg_dir(&steam.path().join("userdata"), active_user);
    Some(Paths {
        steam_exe: steam.path().join("steam.exe"),
        console_log: cs2_dir.join(r"game\csgo\console.log"),
        cfg_dir,
        active_user,
        workshop_dirs,
        update_pending: needs_update(app.state_flags.map(|f| f.0)),
    })
}

/// Pasta de instalação do CS2 (só leitura). `None` se a Steam ou o CS2 não estiverem instalados.
pub fn install_dir() -> Option<PathBuf> {
    let steam = steamlocate::SteamDir::locate().ok()?;
    let (app, library) = steam.find_app(CS2_APP_ID).ok()??;
    Some(library.resolve_app_dir(&app)).filter(|d| d.is_dir())
}

fn cfg_dir_for(userdata: &Path, id: u32) -> PathBuf {
    userdata.join(id.to_string()).join(r"730\local\cfg")
}

/// Config da conta logada. O fallback (única conta com `cs2_video.txt`) só vale quando a Steam não
/// informa conta nenhuma: com uma conta logada, nunca usa a config de outra.
fn pick_cfg_dir(userdata: &Path, active: Option<u32>) -> Option<PathBuf> {
    match active {
        Some(id) => Some(cfg_dir_for(userdata, id)).filter(|d| d.join("cs2_video.txt").is_file()),
        None => single_cfg_dir(userdata),
    }
}

/// Fallback: se só uma conta deste PC tem `cs2_video.txt`, é ela.
fn single_cfg_dir(userdata: &Path) -> Option<PathBuf> {
    let found: Vec<PathBuf> = std::fs::read_dir(userdata)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|c| c.is_ascii_digit()))
        .map(|e| e.path().join(r"730\local\cfg"))
        .filter(|d| d.join("cs2_video.txt").is_file())
        .collect();
    (found.len() == 1).then(|| found.into_iter().next()).flatten()
}

/// Pasta do mapa baixado (com algum `.vpk`), em qualquer biblioteca.
pub fn map_dir(workshop_dirs: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    workshop_dirs.iter().find_map(|w| {
        let dir = w.join(r"content\730").join(MAP_ID);
        let has_vpk = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("vpk")));
        has_vpk.then(|| (w.clone(), dir))
    })
}

/// Data de atualização do mapa (segundos Unix): `timeupdated` do `appworkshop_730.acf`, ou
/// `publish_time` do `publish_data.txt` da pasta do item.
pub fn map_version(workshop_dirs: &[PathBuf]) -> Option<u64> {
    let (workshop, item) = map_dir(workshop_dirs)?;
    std::fs::read_to_string(workshop.join("appworkshop_730.acf"))
        .ok()
        .and_then(|t| parse_workshop_acf(&t, MAP_ID))
        .or_else(|| {
            std::fs::read_to_string(item.join("publish_data.txt"))
                .ok()
                .and_then(|t| parse_publish_data(&t))
        })
}

fn parse_kv(text: &str) -> Option<keyvalues_parser::Vdf<'_>> {
    keyvalues_parser::Parser::new()
        .literal_special_chars(true)
        .parse(text)
        .ok()
        .map(Into::into)
}

fn first_str<'a>(obj: &'a keyvalues_parser::Obj<'_>, key: &str) -> Option<&'a str> {
    obj.get(key)?.first()?.get_str()
}

/// `AppWorkshop > WorkshopItemsInstalled > <id> > timeupdated`.
pub fn parse_workshop_acf(text: &str, item: &str) -> Option<u64> {
    let vdf = parse_kv(text)?;
    let installed = vdf.value.get_obj()?.get("WorkshopItemsInstalled")?.first()?.get_obj()?;
    let entry = installed.get(item)?.first()?.get_obj()?;
    first_str(entry, "timeupdated")?.trim().parse().ok()
}

/// `publish_data > publish_time`.
pub fn parse_publish_data(text: &str) -> Option<u64> {
    let vdf = parse_kv(text)?;
    first_str(vdf.value.get_obj()?, "publish_time")?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACF: &str = r#""AppWorkshop"
{
	"appid"		"730"
	"WorkshopItemsInstalled"
	{
		"3240880604"
		{
			"size"		"27205697"
			"timeupdated"		"1796867694"
			"manifest"		"3974953488153044500"
		}
		"3245740485"
		{
			"timeupdated"		"1758907999"
		}
	}
	"WorkshopItemDetails"
	{
		"3240880604"
		{
			"timeupdated"		"1"
		}
	}
}
"#;

    #[test]
    fn reads_map_version() {
        assert_eq!(parse_workshop_acf(ACF, MAP_ID), Some(1_796_867_694));
        assert_eq!(parse_workshop_acf(ACF, "1"), None);
        assert_eq!(parse_workshop_acf("lixo {", MAP_ID), None);
        let publish =
            "\"publish_data\"\n{\n\t\"title\"\t\"CS2 FPS BENCHMARK DUST2\"\n\t\"publish_time\"\t\"1796867693\"\n}\n";
        assert_eq!(parse_publish_data(publish), Some(1_796_867_693));
        assert_eq!(parse_publish_data("\"publish_data\"\n{\n}\n"), None);
    }

    #[test]
    fn update_flags_from_the_appmanifest() {
        assert!(!needs_update(None));
        assert!(!needs_update(Some(4)), "FullyInstalled");
        assert!(!needs_update(Some(4 | 64)), "FullyInstalled + AppRunning");
        assert!(needs_update(Some(6)), "UpdateRequired");
        assert!(needs_update(Some(4 | 1026)), "UpdateStarted");
        assert!(needs_update(Some(4 | (1 << 20))), "Downloading");
        assert!(needs_update(Some(4 | (1 << 22))), "Committing");
        assert!(!needs_update(Some(4 | (1 << 23))), "UpdateStopping não está na lista");
    }

    #[test]
    fn cfg_fallback_only_without_a_logged_in_account() {
        let base = crate::cleanup::fsutil::tests::TempDir::new("locate");
        let userdata = base.join("userdata");
        let only = cfg_dir_for(&userdata, 111);
        std::fs::create_dir_all(&only).unwrap();
        std::fs::write(only.join("cs2_video.txt"), "\"video.cfg\"\n{\n}\n").unwrap();
        // Pasta sem CS2 e pasta que não é de conta: ignoradas.
        std::fs::create_dir_all(cfg_dir_for(&userdata, 222)).unwrap();
        std::fs::create_dir_all(userdata.join("anonymous")).unwrap();

        assert_eq!(pick_cfg_dir(&userdata, Some(111)), Some(only.clone()));
        // Ninguém logado: a única conta com config vale.
        assert_eq!(pick_cfg_dir(&userdata, None), Some(only.clone()));
        // Outra conta logada (sem config): nunca cai na config da 111.
        assert_eq!(pick_cfg_dir(&userdata, Some(222)), None);
        assert_eq!(pick_cfg_dir(&userdata, Some(333)), None);
        // Duas contas com config e ninguém logado: ambíguo.
        let second = cfg_dir_for(&userdata, 444);
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("cs2_video.txt"), "\"video.cfg\"\n{\n}\n").unwrap();
        assert_eq!(pick_cfg_dir(&userdata, None), None);
    }

    /// Mostra o que foi localizado nesta máquina (somente leitura; sem SteamID).
    /// `cargo test cs2bench::locate::tests::live_locate -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_locate() {
        let p = locate().expect("CS2 não encontrado");
        println!("console.log existe: {}", p.console_log.is_file());
        println!("cfg encontrado: {}", p.cfg_dir.is_some());
        println!("mapa: {:?}", map_dir(&p.workshop_dirs).is_some());
        println!("versão do mapa: {:?}", map_version(&p.workshop_dirs));
        println!("steam ativa: {}", steam_pid().is_some());
        if let Some(v) = p.video() {
            let text = std::fs::read_to_string(v).unwrap();
            super::super::kv::validate(&text).unwrap();
            println!("nvidia: {}", super::super::video::is_nvidia(&text));
        }
        if let Some(m) = p.machine_convars() {
            let text = std::fs::read_to_string(m).unwrap();
            super::super::kv::validate(&text).unwrap();
            println!("fps_max atual: {:?}", super::super::kv::get_value(&text, "fps_max"));
        }
    }
}
