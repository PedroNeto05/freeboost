//! Tela do CS2 no `cs2_video.txt`: modo de exibição, resolução e taxa de atualização.
//!
//! Cada perfil tem a sua tela (`video::ScreenPreset`), que o usuário pode trocar ou manter como está. Só o
//! Aplicar grava, e só modos que o monitor informa ao Windows. As chaves andam em grupos (`safety::CS2_SCREEN_KEYS`): resolução com proporção e
//! taxa, e modo com borda e foco.
//!
//! De onde vêm os valores (arquivos que o jogo gravou):
//! - tela cheia e janela: provados no PC do dono (dez/2026). Também abriram certo, com os valores do app:
//!   tela cheia 1280x960, tela cheia em janela 1920x1080 (16:9) e janela 1440x900 (16:10);
//! - tela cheia em janela (`fullscreen 0`, `coop_fullscreen 1`, `nowindowborder 1`): `cs2_video.txt`
//!   publicados no GitHub, o CS Demo Manager e o script do AveYo;
//! - `aspectratiomode`: 0 = 4:3 provado; 1 = 16:9 e 2 = 16:10 pelos arquivos publicados.

use serde::{Deserialize, Serialize};

use super::kv;
use crate::safety::{CS2_SCREEN_KEYS, cs2_refresh_rate_allowed, cs2_screen_value_allowed};

const WIDTH: &str = "setting.defaultres";
const HEIGHT: &str = "setting.defaultresheight";
const ASPECT: &str = "setting.aspectratiomode";
const RATE_NUM: &str = "setting.refreshrate_numerator";
const RATE_DEN: &str = "setting.refreshrate_denominator";
const FULLSCREEN: &str = "setting.fullscreen";
const COOP: &str = "setting.coop_fullscreen";
const NO_BORDER: &str = "setting.nowindowborder";
const FOCUS: &str = "setting.fullscreen_min_on_focus_loss";
/// Só leitura: qual monitor o jogo usa.
const MONITOR: &str = "setting.monitor_index";

const MODE_GROUP: &[&str] = &[FULLSCREEN, COOP, NO_BORDER, FOCUS];
const SIZE_GROUP: &[&str] = &[WIDTH, HEIGHT, ASPECT, RATE_NUM, RATE_DEN];

/// Diferença (Hz) até onde a taxa do arquivo e a do monitor são a mesma (144 e 143,98; não 60 e 59,94).
pub(super) const SAME_RATE: f64 = 0.05;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DisplayMode {
    Windowed,
    Fullscreen,
    FullscreenWindowed,
}

impl DisplayMode {
    fn edits(self) -> [(&'static str, &'static str); 4] {
        let (fullscreen, coop, no_border, focus) = match self {
            Self::Windowed => ("0", "0", "0", "0"),
            Self::Fullscreen => ("1", "0", "1", "1"),
            Self::FullscreenWindowed => ("0", "1", "1", "0"),
        };
        [
            (FULLSCREEN, fullscreen),
            (COOP, coop),
            (NO_BORDER, no_border),
            (FOCUS, focus),
        ]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// O que mudar na tela: a do perfil com as escolhas do usuário (`None` = manter o valor atual).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ScreenEdit {
    pub display_mode: Option<DisplayMode>,
    pub resolution: Option<Size>,
    /// `Rate::value` de uma das opções da resolução.
    pub refresh_rate: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RoundScreen {
    pub display_mode: DisplayMode,
    pub width: u32,
    pub height: u32,
    pub aspect: u8,
    /// Fração gravada no relatório; 0/0 para a taxa do Windows.
    pub refresh_rate: String,
}

impl ScreenEdit {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rate {
    /// Fração exata, como o jogo grava: `numerador/denominador`.
    pub value: String,
    pub hz: f64,
}

impl Rate {
    fn new(numerator: u32, denominator: u32) -> Option<Self> {
        (numerator > 0 && denominator > 0).then(|| Self {
            value: format!("{numerator}/{denominator}"),
            hz: f64::from(numerator) / f64::from(denominator),
        })
    }
}

/// Resolução que o monitor aceita, com as taxas (da maior para a menor).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
    /// `aspectratiomode` desta resolução.
    pub aspect: u8,
    pub rates: Vec<Rate>,
}

/// A tela no arquivo agora e o que dá para escolher.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    pub display_mode: DisplayMode,
    pub width: u32,
    pub height: u32,
    pub aspect: u8,
    /// `None` = 0/0: em janela, quem manda é o Windows.
    pub refresh_rate: Option<Rate>,
    /// Vazio = não deu para saber os modos do monitor.
    pub resolutions: Vec<Resolution>,
    #[serde(skip)]
    highest_resolution: Option<Size>,
    #[serde(skip)]
    pub(super) native_resolution: Option<Size>,
    #[serde(skip)]
    pub(super) current_refresh_hz: Option<f64>,
}

impl Screen {
    pub(super) fn highest_resolution(&self) -> Option<Size> {
        self.highest_resolution
    }

    /// Taxa de referência usada pelo CS2 nesta tela: em tela cheia exclusiva, a do arquivo de vídeo;
    /// em janela ou sem borda, a atual do Windows no monitor do jogo. Nunca chuta 60.
    pub(super) fn effective_refresh_hz(&self) -> Option<f64> {
        let hz = match self.display_mode {
            DisplayMode::Fullscreen => self.refresh_rate.as_ref().map(|r| r.hz),
            DisplayMode::Windowed | DisplayMode::FullscreenWindowed => self.current_refresh_hz,
        }?;
        (hz.is_finite() && (10.0..=2000.0).contains(&hz)).then_some(hz)
    }
}

#[derive(Debug, Default)]
pub(super) struct MonitorModes {
    pub(super) resolutions: Vec<Resolution>,
    pub(super) preferred_size: Option<(u32, u32)>,
    pub(super) current_refresh_hz: Option<f64>,
}

impl MonitorModes {
    fn highest_resolution(&self) -> Option<Size> {
        self.resolutions
            .iter()
            .max_by_key(|r| {
                let (width, height) = (u64::from(r.width), u64::from(r.height));
                let native_aspect = self
                    .preferred_size
                    .is_some_and(|(w, h)| width * u64::from(h) == height * u64::from(w));
                (native_aspect, width * height)
            })
            .map(|r| Size {
                width: r.width,
                height: r.height,
            })
    }
}

/// Proporção mais próxima (0 = 4:3, 1 = 16:9, 2 = 16:10), como o menu do jogo agrupa.
fn aspect_mode(width: u32, height: u32) -> u8 {
    let ratio = f64::from(width) / f64::from(height.max(1));
    let distance = |target: f64| (ratio - target).abs();
    [(0, 4.0 / 3.0), (1, 16.0 / 9.0), (2, 16.0 / 10.0)]
        .into_iter()
        .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
        .map_or(0, |(mode, _)| mode)
}

/// Lê a tela do arquivo. `None` se faltar uma chave ou houver um valor que o safety.rs não deixaria
/// gravar: sem poder voltar ao original, a tela não é editável.
pub(super) fn read(text: &str, modes: impl FnOnce(u32) -> MonitorModes) -> Option<Screen> {
    let get = |key: &str| kv::get_value(text, key).filter(|v| cs2_screen_value_allowed(key, v));
    if CS2_SCREEN_KEYS.iter().any(|key| get(key).is_none()) {
        return None;
    }
    let number = |key: &str| get(key)?.parse::<u32>().ok();
    let (width, height) = (number(WIDTH)?, number(HEIGHT)?);
    let (numerator, denominator) = (number(RATE_NUM)?, number(RATE_DEN)?);
    if !cs2_refresh_rate_allowed(numerator, denominator) {
        return None;
    }
    let monitor = kv::get_value(text, MONITOR).map_or(Some(0), |v| v.trim().parse().ok());
    let modes = monitor.map(modes).unwrap_or_default();
    Some(Screen {
        display_mode: match (number(FULLSCREEN)?, number(COOP)?) {
            (1, _) => DisplayMode::Fullscreen,
            (_, 1) => DisplayMode::FullscreenWindowed,
            _ => DisplayMode::Windowed,
        },
        width,
        height,
        aspect: get(ASPECT)?.parse().ok()?,
        refresh_rate: Rate::new(numerator, denominator),
        highest_resolution: modes.highest_resolution(),
        native_resolution: modes.preferred_size.map(|(width, height)| Size { width, height }),
        current_refresh_hz: modes.current_refresh_hz,
        resolutions: modes.resolutions,
    })
}

/// Resolve a tela gravada contra os modos do monitor atual, preservando a fração do arquivo.
pub(super) fn round_edits(screen: &Screen, round: &RoundScreen) -> Option<Vec<(&'static str, String)>> {
    let resolution = screen
        .resolutions
        .iter()
        .find(|r| (r.width, r.height, r.aspect) == (round.width, round.height, round.aspect))?;
    let parts = |value: &str| {
        let (n, d) = value.split_once('/')?;
        Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?))
    };
    let (n, d) = parts(&round.refresh_rate)?;
    if round.refresh_rate != format!("{n}/{d}") || !cs2_refresh_rate_allowed(n, d) {
        return None;
    }
    let rate = if round.display_mode == DisplayMode::Fullscreen {
        if d == 0 {
            return None;
        }
        Some(
            resolution
                .rates
                .iter()
                .find(|r| (r.hz - f64::from(n) / f64::from(d)).abs() < SAME_RATE)?
                .value
                .clone(),
        )
    } else {
        if (n, d) != (0, 0) {
            return None;
        }
        None
    };
    let mut edits = edits_for(
        screen,
        &ScreenEdit {
            display_mode: (screen.display_mode != round.display_mode).then_some(round.display_mode),
            resolution: Some(Size {
                width: round.width,
                height: round.height,
            }),
            refresh_rate: rate,
        },
    )?;
    edits.retain(|(key, _)| !matches!(*key, RATE_NUM | RATE_DEN));
    edits.extend([(RATE_NUM, n.to_string()), (RATE_DEN, d.to_string())]);
    Some(edits)
}

/// Edições do arquivo para `edit`, ou `None` se o monitor não aceita a combinação. Em tela cheia, a
/// resolução e a taxa que vão valer têm que existir no monitor (inclusive as mantidas). Em janela, a
/// taxa é a do Windows: o jogo grava 0/0 e não deixa escolher.
pub fn edits_for(screen: &Screen, edit: &ScreenEdit) -> Option<Vec<(&'static str, String)>> {
    if edit.is_empty() {
        return Some(Vec::new());
    }
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mode = edit.display_mode.unwrap_or(screen.display_mode);
    if let Some(mode) = edit.display_mode {
        out.extend(mode.edits().map(|(k, v)| (k, v.to_string())));
    }
    let size = edit.resolution.unwrap_or(Size {
        width: screen.width,
        height: screen.height,
    });
    let supported = screen
        .resolutions
        .iter()
        .find(|r| (r.width, r.height) == (size.width, size.height));
    if edit.resolution.is_some() {
        out.push((WIDTH, size.width.to_string()));
        out.push((HEIGHT, size.height.to_string()));
        out.push((ASPECT, supported?.aspect.to_string()));
    }
    let mut set_rate = |value: &str| {
        let (numerator, denominator) = value.split_once('/')?;
        out.push((RATE_NUM, numerator.to_string()));
        out.push((RATE_DEN, denominator.to_string()));
        Some(())
    };
    if mode == DisplayMode::Fullscreen {
        let rates = &supported?.rates;
        match &edit.refresh_rate {
            Some(value) => set_rate(&rates.iter().find(|r| r.value == *value)?.value)?,
            None => {
                let kept = screen.refresh_rate.as_ref()?.hz;
                rates.iter().find(|r| (r.hz - kept).abs() < SAME_RATE)?;
            }
        }
    } else if edit.refresh_rate.is_some() {
        return None;
    } else if edit.display_mode.is_some() {
        set_rate("0/0")?;
    }
    Some(out)
}

/// Valores atuais das chaves ligadas às que `edits` muda: o "Reverter" volta o grupo inteiro, para
/// nunca juntar a resolução de um modo com a taxa de outro.
pub fn originals(text: &str, edits: &[(&'static str, String)]) -> Vec<(String, String)> {
    [MODE_GROUP, SIZE_GROUP]
        .into_iter()
        .filter(|group| edits.iter().any(|(key, _)| group.contains(key)))
        .flatten()
        .filter_map(|key| Some(((*key).to_string(), kv::get_value(text, key)?)))
        .collect()
}

/// Modos (largura, altura, numerador, denominador) agrupados por resolução, da maior para a menor.
fn group(modes: impl IntoIterator<Item = (u32, u32, u32, u32)>) -> Vec<Resolution> {
    let mut out: Vec<Resolution> = Vec::new();
    for (width, height, numerator, denominator) in modes {
        let size_ok = cs2_screen_value_allowed(WIDTH, &width.to_string())
            && cs2_screen_value_allowed(HEIGHT, &height.to_string());
        if !size_ok || !cs2_refresh_rate_allowed(numerator, denominator) {
            continue;
        }
        let Some(rate) = Rate::new(numerator, denominator) else {
            continue;
        };
        let i = out
            .iter()
            .position(|r| (r.width, r.height) == (width, height))
            .unwrap_or_else(|| {
                out.push(Resolution {
                    width,
                    height,
                    aspect: aspect_mode(width, height),
                    rates: Vec::new(),
                });
                out.len() - 1
            });
        let rates = &mut out[i].rates;
        // O mesmo modo vem repetido (uma vez por tipo de escala).
        if !rates.iter().any(|r| (r.hz - rate.hz).abs() < 0.005) {
            rates.push(rate);
        }
    }
    for r in &mut out {
        r.rates.sort_by(|a, b| b.hz.total_cmp(&a.hz));
    }
    out.sort_by_key(|r| std::cmp::Reverse((r.width, r.height)));
    out
}

/// Modos do monitor `index` (`setting.monitor_index`), só leitura. Pelo DXGI, e não pelo
/// `EnumDisplaySettings`, que arredonda a taxa (59,94 vira 59 ou 60): o jogo grava a fração exata.
/// O principal vem primeiro; a ordem dos outros está **[a testar]**.
pub(super) fn monitor_modes(index: u32) -> MonitorModes {
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ENUM_MODES_SCALING, IDXGIFactory1, IDXGIOutput};

    // SAFETY: só consultas do DXGI; o buffer tem o tamanho informado em `count`.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return MonitorModes::default();
        };
        let mut outputs: Vec<(bool, _, IDXGIOutput)> = Vec::new();
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let Ok(desc) = output.GetDesc() else { continue };
                if desc.AttachedToDesktop.as_bool() {
                    let area = desc.DesktopCoordinates;
                    outputs.push((area.left != 0 || area.top != 0, desc.DeviceName, output));
                }
            }
        }
        outputs.sort_by_key(|(secondary, _, _)| *secondary);
        let Some((_, device_name, output)) = outputs.get(index as usize) else {
            return MonitorModes::default();
        };
        let mut count = 0u32;
        if output
            .GetDisplayModeList(DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_ENUM_MODES_SCALING, &mut count, None)
            .is_err()
        {
            return MonitorModes::default();
        }
        let mut modes = vec![DXGI_MODE_DESC::default(); count as usize];
        if output
            .GetDisplayModeList(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                DXGI_ENUM_MODES_SCALING,
                &mut count,
                Some(modes.as_mut_ptr()),
            )
            .is_err()
        {
            return MonitorModes::default();
        }
        modes.truncate(count as usize);
        MonitorModes {
            resolutions: group(
                modes
                    .iter()
                    .map(|m| (m.Width, m.Height, m.RefreshRate.Numerator, m.RefreshRate.Denominator)),
            ),
            preferred_size: crate::hardware::preferred_display_size(device_name),
            current_refresh_hz: crate::hardware::current_display_refresh_hz(device_name),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Tela cheia no PC do dono.
    pub const FILE: &str = "\"video.cfg\"\n{\n\t\"Version\"\t\t\"17\"\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.defaultresheight\"\t\t\"960\"\n\t\"setting.refreshrate_numerator\"\t\t\"144\"\n\t\"setting.refreshrate_denominator\"\t\t\"1\"\n\t\"setting.fullscreen\"\t\t\"1\"\n\t\"setting.coop_fullscreen\"\t\t\"0\"\n\t\"setting.nowindowborder\"\t\t\"1\"\n\t\"setting.mat_vsync\"\t\t\"0\"\n\t\"setting.fullscreen_min_on_focus_loss\"\t\t\"1\"\n\t\"setting.high_dpi\"\t\t\"0\"\n\t\"setting.monitor_index\"\t\t\"0\"\n\t\"setting.aspectratiomode\"\t\t\"0\"\n}\n";

    /// O que o jogo gravou em janela no mesmo PC.
    pub fn windowed_file() -> String {
        kv::set_values(
            FILE,
            &[
                (FULLSCREEN, "0"),
                (NO_BORDER, "0"),
                (FOCUS, "0"),
                (RATE_NUM, "0"),
                (RATE_DEN, "0"),
            ],
            false,
        )
    }

    pub(in crate::cs2bench) fn mode_list(sizes: &[(u32, u32)], preferred_size: Option<(u32, u32)>) -> MonitorModes {
        MonitorModes {
            resolutions: group(sizes.iter().map(|&(w, h)| (w, h, 60, 1))),
            preferred_size,
            current_refresh_hz: None,
        }
    }

    pub(in crate::cs2bench) fn modes(_: u32) -> MonitorModes {
        MonitorModes {
            preferred_size: Some((1920, 1080)),
            current_refresh_hz: Some(144.0),
            resolutions: group([
                (1920, 1080, 144_001, 1000),
                (1920, 1080, 60_000, 1001),
                (1920, 1080, 60, 1),
                (1280, 960, 143_981, 1000),
                (1280, 960, 143_981, 1000),
                (1280, 960, 60, 1),
                (1680, 1050, 60, 1),
                (1024, 768, 60, 1),
            ]),
        }
    }

    fn edit(json: &str) -> ScreenEdit {
        serde_json::from_str(json).unwrap()
    }

    fn apply(text: &str, json: &str) -> Option<String> {
        let edits = edits_for(&read(text, modes).unwrap(), &edit(json))?;
        let refs: Vec<(&str, &str)> = edits.iter().map(|(k, v)| (*k, v.as_str())).collect();
        Some(kv::set_values(text, &refs, false))
    }

    /// Listas do menu do jogo no PC do dono (dez/2026).
    #[test]
    fn groups_resolutions_by_the_nearest_ratio_like_the_game() {
        let four_three = [
            (640, 480),
            (1024, 768),
            (1152, 864),
            (1152, 870),
            (1280, 960),
            (1280, 1024),
        ];
        let wide = [
            (720, 400),
            (1128, 634),
            (1280, 720),
            (1366, 768),
            (1600, 900),
            (1760, 990),
            (1834, 786),
            (1920, 1080),
        ];
        let sixteen_ten = [(720, 480), (1280, 800), (1440, 900), (1440, 960), (1680, 1050)];
        for (aspect, sizes) in [(0, &four_three[..]), (1, &wide[..]), (2, &sixteen_ten[..])] {
            for (w, h) in sizes {
                assert_eq!(aspect_mode(*w, *h), aspect, "{w}x{h}");
            }
        }
    }

    #[test]
    fn reads_the_current_screen_and_the_exact_rates() {
        let screen = read(FILE, modes).unwrap();
        assert_eq!(screen.display_mode, DisplayMode::Fullscreen);
        assert_eq!((screen.width, screen.height, screen.aspect), (1280, 960, 0));
        assert_eq!(screen.refresh_rate.unwrap().value, "144/1");
        let full_hd = &screen.resolutions[0];
        assert_eq!((full_hd.width, full_hd.aspect), (1920, 1));
        // 59,94 e 60 Hz são opções diferentes, com a fração exata.
        let values: Vec<_> = full_hd.rates.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values, ["144001/1000", "60/1", "60000/1001"]);
        let four_three = screen.resolutions.iter().find(|r| r.height == 960).unwrap();
        assert_eq!(four_three.rates.len(), 2, "modos repetidos viram um só");

        let windowed = read(&windowed_file(), modes).unwrap();
        assert_eq!(
            (windowed.display_mode, windowed.refresh_rate),
            (DisplayMode::Windowed, None)
        );
        let borderless = kv::set_values(&windowed_file(), &[(COOP, "1"), (NO_BORDER, "1")], false);
        assert_eq!(
            read(&borderless, modes).unwrap().display_mode,
            DisplayMode::FullscreenWindowed
        );
        // Sem uma chave ou com um valor que não daria para gravar de volta: não é editável.
        assert!(read(&kv::remove_key(FILE, ASPECT), modes).is_none());
        for (key, value) in [(WIDTH, "-1"), (ASPECT, "3"), (RATE_DEN, "0")] {
            assert!(
                read(&kv::set_values(FILE, &[(key, value)], false), modes).is_none(),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn linked_keys_change_together() {
        assert_eq!(apply(FILE, "{}").unwrap(), FILE);
        let out = apply(
            FILE,
            r#"{"resolution":{"width":1920,"height":1080},"refreshRate":"60000/1001"}"#,
        )
        .unwrap();
        let get = |k| kv::get_value(&out, k).unwrap();
        assert_eq!([get(WIDTH), get(HEIGHT), get(ASPECT)], ["1920", "1080", "1"]);
        assert_eq!([get(RATE_NUM), get(RATE_DEN)], ["60000", "1001"]);
        // Taxa mantida que o monitor aceita na resolução nova (144 e 144,001): fica como está.
        let kept = apply(FILE, r#"{"resolution":{"width":1920,"height":1080}}"#).unwrap();
        assert_eq!(kv::get_value(&kept, RATE_NUM).as_deref(), Some("144"));
        // Janela e de volta para tela cheia: iguais ao que o jogo grava.
        let windowed = apply(FILE, r#"{"displayMode":"windowed"}"#).unwrap();
        assert_eq!(windowed, windowed_file());
        let back = apply(&windowed, r#"{"displayMode":"fullscreen","refreshRate":"143981/1000"}"#).unwrap();
        assert_eq!(
            back,
            kv::set_values(FILE, &[(RATE_NUM, "143981"), (RATE_DEN, "1000")], false)
        );
    }

    #[test]
    fn refuses_what_the_monitor_does_not_support() {
        for json in [
            r#"{"resolution":{"width":1234,"height":567}}"#,
            r#"{"resolution":{"width":1280,"height":960},"refreshRate":"240/1"}"#,
            r#"{"refreshRate":"144/1"}"#,
            r#"{"refreshRate":"60\" \"x"}"#,
            // 1680x1050 só tem 60 Hz: manter 144 Hz não vale.
            r#"{"resolution":{"width":1680,"height":1050}}"#,
            r#"{"displayMode":"windowed","refreshRate":"60/1"}"#,
        ] {
            assert_eq!(apply(FILE, json), None, "{json}");
        }
        // De janela (0/0) para tela cheia: a taxa tem que ser escolhida.
        assert_eq!(apply(&windowed_file(), r#"{"displayMode":"fullscreen"}"#), None);
        // Monitor desconhecido: nada de resolução.
        let blind = read(FILE, |_| MonitorModes::default()).unwrap();
        assert!(edits_for(&blind, &edit(r#"{"resolution":{"width":1280,"height":960}}"#)).is_none());
        assert!(serde_json::from_str::<ScreenEdit>(r#"{"monitorIndex":1}"#).is_err());
    }

    /// Só consulta o Windows; sem monitor (CI), a lista fica vazia.
    #[test]
    fn monitor_modes_are_sorted_and_unique() {
        let list = monitor_modes(0).resolutions;
        println!("{list:?}");
        assert!(
            list.windows(2)
                .all(|w| (w[0].width, w[0].height) > (w[1].width, w[1].height))
        );
        assert!(list.iter().all(|r| !r.rates.is_empty()));
        assert!(monitor_modes(99).resolutions.is_empty());
    }
}
