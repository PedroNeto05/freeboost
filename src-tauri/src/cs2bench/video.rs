//! Perfis de vídeo do CS2 (Equilibrado / Desempenho / Competitivo / Skins) e edição do `cs2_video.txt`.
//!
//! Aqui, só chaves de qualidade gráfica (`safety::CS2_VIDEO_KEYS`). A tela (resolução, taxa e modo) fica em
//! `screen.rs`: o perfil diz qual usar e só o Aplicar grava. O contraste dos jogadores e o limite de FPS no jogo
//! (999) são de `convars.rs` (outro arquivo), mas aparecem aqui como configurações dos perfis. O limite
//! dos menus nenhum perfil muda.
//! Mapa número -> opção do menu, visto no jogo (dez/2026): sombras dinâmicas 1, texturas 1, sombras 0,
//! partículas 0, shaders 0, filtragem 0, oclusão 0, paralaxe 0, FSR 0 e MSAA 0. Para HDR, 3 é
//! Desempenho e -1 é Qualidade (valor recomendado pelo jogo).

use rust_i18n::t;
use serde::Serialize;

use super::screen::{DisplayMode, Screen, Size};
use super::{convars, kv};
use crate::safety::CS2_VIDEO_KEYS;

/// `VendorID` da NVIDIA (0x10DE) no `cs2_video.txt`: o Reflex só existe nelas.
const NVIDIA_VENDOR_ID: &str = "4318";
const REFLEX_KEY: &str = "setting.r_low_latency";
const MSAA_KEY: &str = "setting.msaa_samples";
const CMAA2_KEY: &str = "setting.r_csgo_cmaa_enable";
const PARALLAX_KEY: &str = "setting.videocfg_parallax_detail";
const HDR_KEY: &str = "setting.videocfg_hdr_detail";
const AO_KEY: &str = "setting.videocfg_ao_detail";
const FSR_KEY: &str = "setting.videocfg_fsr_detail";

enum PresetResolution {
    Fixed(u32, u32),
    Highest,
}

struct Def {
    id: &'static str,
    /// Chaves de `cs2bench.yml` (traduzidas na hora de montar a resposta).
    name_key: &'static str,
    description_key: &'static str,
    /// Modo de exibição e resolução (decisão do dono).
    screen: (DisplayMode, PresetResolution),
    /// Perfil de otimizações do Windows (`tweaks::profiles`) aplicado junto. **Provisório.**
    windows_profile: &'static str,
    /// Algum valor sem apoio na amostra dos pros.
    provisional: bool,
    settings: &'static [(&'static str, &'static str)],
}

/// Decisões do dono (dez/2026):
/// - Competitivo: imagem limpa e FPS alto, com todas as sombras dinâmicas e tela cheia em 1280x960.
/// - Desempenho: FPS acima de tudo, com sombras dinâmicas só do sol e tela cheia em 1024x768.
/// - Equilibrado: mantém os valores anteriores, baseados na amostra de 31 profissionais do
///   ProSettings (`tests::SAMPLE`), com MSAA 4x e sem ajustar a paralaxe.
/// - Skins: qualidade do preset Muito alto e tela cheia em janela na maior resolução do monitor.
const DEFS: &[Def] = &[
    Def {
        id: "balanced",
        name_key: "cs2bench.profile.balanced.name",
        description_key: "cs2bench.profile.balanced.description",
        screen: (DisplayMode::FullscreenWindowed, PresetResolution::Fixed(1920, 1080)),
        windows_profile: "balanced",
        provisional: false,
        settings: &[
            ("setting.mat_vsync", "0"),
            ("setting.r_low_latency", "1"),
            ("setting.msaa_samples", "4"),
            ("setting.r_csgo_cmaa_enable", "0"),
            ("setting.videocfg_shadow_quality", "2"),
            ("setting.videocfg_dynamic_shadows", "1"),
            ("setting.videocfg_texture_detail", "0"),
            ("setting.r_texturefilteringquality", "3"),
            ("setting.shaderquality", "1"),
            ("setting.videocfg_particle_detail", "0"),
            (AO_KEY, "1"),
            (HDR_KEY, "3"),
            ("setting.videocfg_fsr_detail", "0"),
        ],
    },
    Def {
        id: "performance",
        name_key: "cs2bench.profile.performance.name",
        description_key: "cs2bench.profile.performance.description",
        screen: (DisplayMode::Fullscreen, PresetResolution::Fixed(1024, 768)),
        windows_profile: "cs2-competitive",
        provisional: false,
        settings: &[
            ("setting.mat_vsync", "0"),
            ("setting.r_low_latency", "1"),
            ("setting.msaa_samples", "0"),
            ("setting.r_csgo_cmaa_enable", "0"),
            ("setting.videocfg_shadow_quality", "0"),
            ("setting.videocfg_dynamic_shadows", "0"),
            ("setting.videocfg_texture_detail", "0"),
            ("setting.r_texturefilteringquality", "0"),
            ("setting.shaderquality", "0"),
            ("setting.videocfg_particle_detail", "0"),
            (AO_KEY, "0"),
            (PARALLAX_KEY, "0"),
            (HDR_KEY, "3"),
            ("setting.videocfg_fsr_detail", "0"),
        ],
    },
    Def {
        id: "competitive",
        name_key: "cs2bench.profile.competitive.name",
        description_key: "cs2bench.profile.competitive.description",
        screen: (DisplayMode::Fullscreen, PresetResolution::Fixed(1280, 960)),
        windows_profile: "cs2-competitive",
        provisional: false,
        settings: &[
            ("setting.mat_vsync", "0"),
            ("setting.r_low_latency", "1"),
            ("setting.msaa_samples", "0"),
            ("setting.r_csgo_cmaa_enable", "0"),
            ("setting.videocfg_shadow_quality", "0"),
            ("setting.videocfg_dynamic_shadows", "1"),
            ("setting.videocfg_texture_detail", "0"),
            ("setting.r_texturefilteringquality", "0"),
            ("setting.shaderquality", "0"),
            ("setting.videocfg_particle_detail", "0"),
            (AO_KEY, "0"),
            (PARALLAX_KEY, "0"),
            (HDR_KEY, "3"),
            ("setting.videocfg_fsr_detail", "0"),
        ],
    },
    Def {
        id: "skins",
        name_key: "cs2bench.profile.skins.name",
        description_key: "cs2bench.profile.skins.description",
        screen: (DisplayMode::FullscreenWindowed, PresetResolution::Highest),
        windows_profile: "balanced",
        provisional: false,
        // Valores gravados pelo preset Muito alto no jogo do dono (28/12/2026).
        // MSAA 8x, sombras e partículas Muito alto, sombras dinâmicas Todas,
        // texturas e sombreadores Alto, filtragem 16x, oclusão Alta e paralaxe ligada.
        // HDR em Qualidade e FSR desligado preservam a qualidade. V-Sync, Reflex e
        // CMAA2 seguem as escolhas do dono (CMAA2 é alternativa ao MSAA).
        settings: &[
            ("setting.mat_vsync", "0"),
            (REFLEX_KEY, "1"),
            (MSAA_KEY, "8"),
            (CMAA2_KEY, "0"),
            ("setting.videocfg_shadow_quality", "3"),
            ("setting.videocfg_dynamic_shadows", "1"),
            ("setting.videocfg_texture_detail", "2"),
            ("setting.r_texturefilteringquality", "5"),
            ("setting.shaderquality", "1"),
            ("setting.videocfg_particle_detail", "3"),
            (AO_KEY, "3"),
            (PARALLAX_KEY, "1"),
            (HDR_KEY, "-1"),
            ("setting.videocfg_fsr_detail", "0"),
        ],
    },
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2VideoSetting {
    pub key: String,
    /// Nome no menu do jogo (no idioma atual).
    pub label: String,
    pub value: String,
    pub value_label: String,
    pub options: Vec<VideoOption>,
    pub current_value_label: Option<String>,
    /// Só é gravado com GPU NVIDIA (Reflex).
    pub nvidia_only: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VideoOption {
    pub value: &'static str,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoOverride {
    pub key: String,
    /// `None` deixa o valor atual intacto.
    pub value: Option<String>,
}

pub(super) fn recorded_settings(text: &str) -> Vec<VideoOverride> {
    let nvidia = is_nvidia(text);
    CS2_VIDEO_KEYS
        .iter()
        .copied()
        .filter(|key| nvidia || *key != REFLEX_KEY)
        .map(|key| VideoOverride {
            key: key.into(),
            value: kv::get_value(text, key).filter(|_| kv::values(text, key).count() == 1),
        })
        .collect()
}

/// A tela do perfil. A taxa não entra: é a atual ou, se a resolução não aceitar, a maior dela.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenPreset {
    pub display_mode: DisplayMode,
    /// Ausente quando a lista de modos é desconhecida: mantém a resolução atual.
    pub resolution: Option<Size>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cs2Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Perfil de otimizações do Windows aplicado junto (id de `TweakProfile`).
    pub windows_profile_id: String,
    pub provisional: bool,
    pub screen: ScreenPreset,
    pub settings: Vec<Cs2VideoSetting>,
}

/// Uma linha alterada no `cs2_video.txt` (para o resultado).
///
/// Em disco (`state.json`, `results\`) fica só o código: `key` e os valores crus em `from`/`to`, sem
/// `label`. A tela recebe a versão de `localized()` (rótulos no idioma atual). Arquivos antigos não têm
/// `key` e guardam os rótulos já em português em `label`/`from`/`to`: esses passam como estão.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoChange {
    /// Chave do `cs2_video.txt` (vazia em arquivos antigos).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Nome da configuração: só na resposta para a tela (e em arquivos antigos).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub from: Option<String>,
    pub to: String,
}

impl VideoChange {
    /// Com nome e valores no idioma atual (para a tela; nunca salve o resultado em disco).
    pub fn localized(&self) -> Self {
        if self.key.is_empty() {
            return self.clone();
        }
        Self {
            key: self.key.clone(),
            label: setting_label(&self.key),
            from: self.from.as_deref().map(|v| value_label(&self.key, v)),
            to: value_label(&self.key, &self.to),
        }
    }
}

/// `current` = `cs2_video.txt`; `machine_convars` = `cs2_machine_convars.vcfg` (contraste e `fps_max`).
pub(super) fn profiles(
    current: Option<&str>,
    machine_convars: Option<&str>,
    screen: Option<&Screen>,
) -> Vec<Cs2Profile> {
    DEFS.iter()
        .map(|d| Cs2Profile {
            id: d.id.into(),
            name: t!(d.name_key).into_owned(),
            description: t!(d.description_key).into_owned(),
            windows_profile_id: d.windows_profile.into(),
            provisional: d.provisional,
            screen: ScreenPreset {
                display_mode: d.screen.0,
                resolution: match d.screen.1 {
                    PresetResolution::Fixed(width, height) => Some(Size { width, height }),
                    PresetResolution::Highest => screen.and_then(Screen::highest_resolution),
                },
            },
            settings: d
                .settings
                .iter()
                .map(|(k, v)| Cs2VideoSetting {
                    key: (*k).into(),
                    label: setting_label(k),
                    value: (*v).into(),
                    value_label: value_label(k, v),
                    options: supported_values(k)
                        .iter()
                        .map(|value| VideoOption {
                            value,
                            label: value_label(k, value),
                        })
                        .collect(),
                    current_value_label: current
                        .and_then(|text| kv::get_value(text, k))
                        .map(|value| value_label(k, &value)),
                    nvidia_only: *k == REFLEX_KEY,
                })
                .chain(convars::profile_settings(machine_convars))
                .collect(),
        })
        .collect()
}

fn find(id: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.id == id)
}

pub(super) fn benchmark_quality(high: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
    let id = if high { "skins" } else { "performance" };
    find(id)
        .into_iter()
        .flat_map(|def| def.settings.iter().copied())
        .filter(|(key, _)| !matches!(*key, "setting.mat_vsync" | REFLEX_KEY))
}

/// Nome do perfil no idioma atual.
pub fn profile_name(id: &str) -> Option<String> {
    find(id).map(|d| t!(d.name_key).into_owned())
}

pub fn windows_profile(id: &str) -> Option<&'static str> {
    find(id).map(|d| d.windows_profile)
}

/// GPU NVIDIA segundo o próprio CS2 (`VendorID` do `cs2_video.txt`).
pub fn is_nvidia(video_text: &str) -> bool {
    kv::get_value(video_text, "VendorID").is_some_and(|v| v.trim() == NVIDIA_VENDOR_ID)
}

/// Edições do perfil para este PC (sem Reflex fora da NVIDIA: mantém o valor que já existe). Contraste e
/// `fps_max` ficam no outro arquivo: `convars::edits_for` confere e grava.
pub fn edits_for<'a>(
    profile_id: &str,
    current: &str,
    overrides: &'a [VideoOverride],
) -> Option<Vec<(&'static str, &'a str)>> {
    let def = find(profile_id)?;
    let nvidia = is_nvidia(current);
    let mut values = std::collections::HashMap::new();
    for edit in overrides.iter().filter(|o| !convars::is_profile_key(&o.key)) {
        let key = edit.key.as_str();
        let value = edit.value.as_deref();
        if !def.settings.iter().any(|(allowed, _)| *allowed == key)
            || value.is_some_and(|v| !supported_values(key).contains(&v) || (key == REFLEX_KEY && !nvidia))
            || values.insert(key, value).is_some()
        {
            return None;
        }
    }
    let edits: Vec<_> = def
        .settings
        .iter()
        .copied()
        .filter(|(key, _)| nvidia || *key != REFLEX_KEY)
        .filter_map(|(key, default)| values.get(key).copied().unwrap_or(Some(default)).map(|v| (key, v)))
        .collect();
    compatible_anti_aliasing(current, &edits).then_some(edits)
}

pub(super) fn round_edits<'a>(current: &str, settings: &'a [VideoOverride]) -> Option<Vec<(&'static str, &'a str)>> {
    let nvidia = is_nvidia(current);
    let mut seen = std::collections::HashSet::new();
    let mut edits = Vec::new();
    for setting in settings {
        let key = *CS2_VIDEO_KEYS.iter().find(|&&key| key == setting.key)?;
        if (key == REFLEX_KEY && !nvidia) || !seen.insert(key) {
            return None;
        }
        // O relatório usa null quando não conseguiu ler um valor único da rodada.
        let Some(value) = setting.value.as_deref() else {
            continue;
        };
        // Inclui os valores dos presets antigos e as opções do menu de oclusão e FSR.
        if !supported_values(key).contains(&value)
            && !DEFS.iter().any(|def| def.settings.contains(&(key, value)))
            && !matches!((key, value), (AO_KEY, "2") | (FSR_KEY, "1" | "2" | "3" | "4"))
        {
            return None;
        }
        edits.push((key, value));
    }
    (!edits.is_empty() && compatible_anti_aliasing(current, &edits)).then_some(edits)
}

fn compatible_anti_aliasing(current: &str, edits: &[(&str, &str)]) -> bool {
    let aa_value = |key: &str| edits.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let msaa = aa_value(MSAA_KEY);
    let cmaa2 = aa_value(CMAA2_KEY);
    // MSAA e CMAA2 são alternativas da mesma opção no menu do jogo.
    !((msaa.is_some() || cmaa2.is_some())
        && msaa
            .map(str::to_owned)
            .or_else(|| kv::get_value(current, MSAA_KEY))
            .is_some_and(|v| matches!(v.trim(), "2" | "4" | "8"))
        && cmaa2
            .map(str::to_owned)
            .or_else(|| kv::get_value(current, CMAA2_KEY))
            .is_some_and(|v| v.trim() == "1"))
}

fn supported_values(key: &str) -> &'static [&'static str] {
    match key {
        "setting.mat_vsync"
        | "setting.r_csgo_cmaa_enable"
        | PARALLAX_KEY
        | "setting.videocfg_dynamic_shadows"
        | "setting.shaderquality" => &["0", "1"],
        REFLEX_KEY | "setting.videocfg_texture_detail" => &["0", "1", "2"],
        // Os presets antigos ainda usam 0 e 1. Falta confirmar no jogo os rótulos de 0, 1 e 2.
        AO_KEY => &["3"],
        "setting.msaa_samples" => &["0", "2", "4", "8"],
        "setting.videocfg_shadow_quality" | "setting.videocfg_particle_detail" => &["0", "1", "2", "3"],
        "setting.r_texturefilteringquality" => &["0", "1", "2", "3", "4", "5"],
        HDR_KEY => &["3", "-1"],
        "setting.videocfg_fsr_detail" => &["0"],
        _ => &[],
    }
}

/// Aplica as edições (insere as chaves que faltam antes do `}` final). Devolve o texto novo e o que
/// mudou (chaves e valores crus, para salvar; a tela usa `VideoChange::localized`).
pub fn apply(text: &str, edits: &[(&str, &str)]) -> (String, Vec<VideoChange>) {
    let changes = edits
        .iter()
        .filter_map(|(k, v)| {
            let from = kv::get_value(text, k);
            (from.as_deref() != Some(*v)).then(|| VideoChange {
                key: (*k).into(),
                label: String::new(),
                from,
                to: (*v).into(),
            })
        })
        .collect();
    (kv::set_values(text, edits, true), changes)
}

/// Volta as chaves permitidas aos valores do backup, linha a linha, sem copiar o arquivo inteiro
/// (o jogo pode ter reescrito outras linhas desde então, ex.: o usuário mudou a resolução).
/// Chave que não existia no backup (o app inseriu) é removida.
pub fn restore_from_backup(current: &str, backup: &str) -> String {
    let mut text = current.to_string();
    let mut edits: Vec<(&str, String)> = Vec::new();
    for key in CS2_VIDEO_KEYS {
        match kv::get_value(backup, key) {
            Some(v) => edits.push((key, v)),
            None => text = kv::remove_key(&text, key),
        }
    }
    let refs: Vec<(&str, &str)> = edits.iter().map(|(k, v)| (*k, v.as_str())).collect();
    kv::set_values(&text, &refs, true)
}

/// Nome da configuração como o jogo mostra, no idioma atual.
fn setting_label(key: &str) -> String {
    let key = match key {
        convars::CONTRAST | convars::FPS_MAX => return convars::label(key),
        "setting.mat_vsync" => "cs2bench.video.setting.vsync",
        "setting.r_low_latency" => "cs2bench.video.setting.reflex",
        "setting.msaa_samples" => "cs2bench.video.setting.msaa",
        // Nomes próprios: iguais em todos os idiomas.
        "setting.r_csgo_cmaa_enable" => return "CMAA2".into(),
        "setting.videocfg_fsr_detail" => return "FidelityFX Super Resolution".into(),
        "setting.videocfg_shadow_quality" => "cs2bench.video.setting.shadowQuality",
        "setting.videocfg_dynamic_shadows" => "cs2bench.video.setting.dynamicShadows",
        "setting.videocfg_texture_detail" => "cs2bench.video.setting.textureDetail",
        "setting.r_texturefilteringquality" => "cs2bench.video.setting.textureFiltering",
        "setting.shaderquality" => "cs2bench.video.setting.shaderDetail",
        "setting.videocfg_particle_detail" => "cs2bench.video.setting.particleDetail",
        AO_KEY => "cs2bench.video.setting.ambientOcclusion",
        HDR_KEY => "cs2bench.video.setting.hdr",
        PARALLAX_KEY => "cs2bench.video.setting.parallax",
        _ => "cs2bench.video.setting.unknown",
    };
    t!(key).into_owned()
}

/// Opção do menu para o valor gravado, no idioma atual (valor cru se não for conhecido).
fn value_label(key: &str, value: &str) -> String {
    if convars::is_profile_key(key) {
        return convars::value_label(key, value);
    }
    let v = value.trim();
    let named = match (key, v) {
        ("setting.mat_vsync" | "setting.r_csgo_cmaa_enable" | PARALLAX_KEY, "0") => "cs2bench.video.value.off",
        ("setting.mat_vsync" | PARALLAX_KEY, "1") => "cs2bench.video.value.on",
        ("setting.r_csgo_cmaa_enable", "1") => "cs2bench.video.value.on",
        ("setting.r_low_latency", "0") => "cs2bench.video.value.off",
        ("setting.r_low_latency", "1") => "cs2bench.video.value.on",
        ("setting.r_low_latency", "2") => "cs2bench.video.value.onBoost",
        ("setting.msaa_samples", "0") => "cs2bench.video.value.none",
        ("setting.msaa_samples", "2" | "4" | "8") => {
            return t!("cs2bench.video.value.msaa", level = v).into_owned();
        }
        // Termos técnicos: iguais em todos os idiomas.
        ("setting.r_texturefilteringquality", "0") => return "Bilinear".into(),
        ("setting.r_texturefilteringquality", "1") => return "Trilinear".into(),
        ("setting.r_texturefilteringquality", "2" | "3" | "4" | "5") => {
            let level = match v {
                "2" => 2,
                "3" => 4,
                "4" => 8,
                _ => 16,
            };
            return t!("cs2bench.video.value.anisotropic", level = level).into_owned();
        }
        ("setting.videocfg_shadow_quality", "0") => "cs2bench.video.value.lowF",
        ("setting.videocfg_shadow_quality", "1") => "cs2bench.video.value.mediumF",
        ("setting.videocfg_shadow_quality", "2") => "cs2bench.video.value.highF",
        ("setting.videocfg_shadow_quality", "3") => "cs2bench.video.value.veryHighF",
        ("setting.videocfg_particle_detail", "0") => "cs2bench.video.value.low",
        ("setting.videocfg_particle_detail", "1") => "cs2bench.video.value.medium",
        ("setting.videocfg_particle_detail", "2") => "cs2bench.video.value.high",
        ("setting.videocfg_particle_detail", "3") => "cs2bench.video.value.veryHigh",
        ("setting.videocfg_dynamic_shadows", "0") => "cs2bench.video.value.sunOnly",
        ("setting.videocfg_dynamic_shadows", "1") => "cs2bench.video.value.all",
        ("setting.videocfg_texture_detail" | "setting.shaderquality", "0") => "cs2bench.video.value.low",
        ("setting.videocfg_texture_detail", "1") => "cs2bench.video.value.medium",
        ("setting.videocfg_texture_detail", "2") => "cs2bench.video.value.high",
        ("setting.shaderquality", "1") => "cs2bench.video.value.high",
        (AO_KEY, "3") => "cs2bench.video.value.highF",
        (HDR_KEY, "-1") => "cs2bench.video.value.hdrRecommended",
        (HDR_KEY, "3") => "cs2bench.video.value.hdrPerformance",
        ("setting.videocfg_fsr_detail", "0") => "cs2bench.video.value.fsrOff",
        _ => return v.to_string(),
    };
    t!(named).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::{CS2_VIDEO_KEYS, only_keys_changed};

    const VIDEO_AMD: &str = "\"video.cfg\"\n{\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.mat_vsync\"\t\t\"0\"\n\t\"VendorID\"\t\t\"4098\"\n\t\"setting.msaa_samples\"\t\t\"0\"\n\t\"setting.r_low_latency\"\t\t\"0\"\n\t\"setting.aspectratiomode\"\t\t\"0\"\n}\n";

    #[test]
    fn profiles_only_use_allowed_keys_and_known_windows_profiles() {
        let windows = crate::tweaks::profiles::catalog();
        assert_eq!(
            DEFS.iter().map(|d| d.id).collect::<Vec<_>>(),
            ["balanced", "performance", "competitive", "skins"]
        );
        for d in DEFS {
            assert!(
                windows.iter().any(|p| p.id == d.windows_profile),
                "{}: {}",
                d.id,
                d.windows_profile
            );
            for (k, v) in d.settings {
                assert!(CS2_VIDEO_KEYS.contains(k), "{}: chave proibida {k}", d.id);
                if !matches!((*k, *v), (AO_KEY, "0" | "1")) {
                    assert!(supported_values(k).contains(v), "{}: opção inválida {k}={v}", d.id);
                    assert_ne!(value_label(k, v), *v, "{}: {k}={v} sem rótulo", d.id);
                }
            }
        }
    }

    #[test]
    fn skins_matches_the_very_high_preset() {
        let nvidia = VIDEO_AMD.replace("4098", "4318");
        let expected = [
            ("setting.mat_vsync", "0"),
            (REFLEX_KEY, "1"),
            (MSAA_KEY, "8"),
            (CMAA2_KEY, "0"),
            ("setting.videocfg_shadow_quality", "3"),
            ("setting.videocfg_dynamic_shadows", "1"),
            ("setting.videocfg_texture_detail", "2"),
            ("setting.r_texturefilteringquality", "5"),
            ("setting.shaderquality", "1"),
            ("setting.videocfg_particle_detail", "3"),
            (AO_KEY, "3"),
            (PARALLAX_KEY, "1"),
            (HDR_KEY, "-1"),
            ("setting.videocfg_fsr_detail", "0"),
        ];
        let overrides: Vec<_> = expected.iter().map(|(key, value)| choice(key, Some(value))).collect();
        assert_eq!(edits_for("skins", &nvidia, &[]).unwrap(), expected);
        assert_eq!(edits_for("skins", &nvidia, &overrides).unwrap(), expected);
        assert_eq!(windows_profile("skins"), windows_profile("balanced"));
    }

    #[test]
    fn ambient_occlusion_only_offers_the_confirmed_label() {
        assert_eq!(supported_values(AO_KEY), &["3"]);
        assert_eq!(value_label(AO_KEY, "3"), "High");
        assert_eq!(t!("cs2bench.video.value.highF", locale = "pt-BR"), "Alta");
        for value in ["0", "1", "2"] {
            assert_eq!(value_label(AO_KEY, value), value);
        }
        assert!(edits_for("skins", VIDEO_AMD, &[choice(AO_KEY, Some("2"))]).is_none());
        assert_eq!(
            edits_for("balanced", VIDEO_AMD, &[])
                .unwrap()
                .iter()
                .find(|(key, _)| *key == AO_KEY),
            Some(&(AO_KEY, "1"))
        );
    }

    #[test]
    fn competitive_and_performance_match_the_owner_presets() {
        let nvidia = VIDEO_AMD.replace("4098", "4318");
        for (id, shadows) in [("competitive", "1"), ("performance", "0")] {
            let edits = edits_for(id, &nvidia, &[]).unwrap();
            let expected = [
                ("setting.mat_vsync", "0"),
                (REFLEX_KEY, "1"),
                (MSAA_KEY, "0"),
                (CMAA2_KEY, "0"),
                ("setting.videocfg_shadow_quality", "0"),
                ("setting.videocfg_dynamic_shadows", shadows),
                ("setting.videocfg_texture_detail", "0"),
                ("setting.r_texturefilteringquality", "0"),
                ("setting.shaderquality", "0"),
                ("setting.videocfg_particle_detail", "0"),
                (AO_KEY, "0"),
                (PARALLAX_KEY, "0"),
                (HDR_KEY, "3"),
                ("setting.videocfg_fsr_detail", "0"),
            ];
            assert_eq!(edits.len(), expected.len(), "{id}");
            for edit in expected {
                assert!(edits.contains(&edit), "{id}: {edit:?}");
            }
        }
    }

    /// Contagens registradas da amostra, por chave, da opção mais leve para a mais pesada.
    /// MSAA e CMAA2 são um item só no menu: `msaa_samples` 0 junta "nenhum" (1) e CMAA2 (1), que
    /// ficam abaixo do mínimo de 3 mesmo somados.
    const SAMPLE: &[(&str, &[(&str, u32)])] = &[
        ("setting.mat_vsync", &[("0", 31)]),
        ("setting.r_low_latency", &[("0", 14), ("1", 16)]),
        ("setting.msaa_samples", &[("0", 2), ("2", 3), ("4", 13), ("8", 13)]),
        ("setting.r_csgo_cmaa_enable", &[("0", 30), ("1", 1)]),
        (
            "setting.videocfg_shadow_quality",
            &[("0", 5), ("1", 2), ("2", 22), ("3", 2)],
        ),
        ("setting.videocfg_dynamic_shadows", &[("1", 31)]),
        ("setting.videocfg_texture_detail", &[("0", 24), ("1", 3), ("2", 4)]),
        (
            "setting.r_texturefilteringquality",
            &[("0", 13), ("1", 2), ("2", 3), ("3", 7), ("4", 2), ("5", 4)],
        ),
        ("setting.shaderquality", &[("0", 22), ("1", 9)]),
        ("setting.videocfg_particle_detail", &[("0", 25), ("2", 5)]),
        (AO_KEY, &[("0", 13), ("1", 14), ("2", 3)]),
        ("setting.videocfg_fsr_detail", &[("0", 30)]),
    ];

    #[test]
    fn balanced_keeps_its_original_settings() {
        let balanced = find("balanced").unwrap();
        assert_eq!(balanced.settings.len(), SAMPLE.len() + 1);
        assert!(balanced.settings.contains(&(HDR_KEY, "3")));
        for (key, options) in SAMPLE {
            // `max_by_key` fica com o último empatado: invertido, é o mais leve.
            let mode = options.iter().rev().max_by_key(|(_, n)| *n).unwrap().0;
            let follows_mode = matches!(*key, "setting.mat_vsync" | REFLEX_KEY);
            let richest = options.iter().rev().find(|(_, n)| *n >= 7).unwrap().0;
            // Empate 4x x 8x decidido pelo dono em 4x.
            let richest = if *key == MSAA_KEY { "4" } else { richest };
            let expected = if follows_mode { mode } else { richest };
            assert!(balanced.settings.contains(&(*key, expected)), "{key}");
        }
    }

    #[test]
    fn reflex_only_on_nvidia() {
        assert!(!is_nvidia(VIDEO_AMD));
        assert!(is_nvidia(&VIDEO_AMD.replace("4098", "4318")));
        assert!(
            edits_for("competitive", VIDEO_AMD, &[])
                .unwrap()
                .iter()
                .all(|(k, _)| *k != REFLEX_KEY)
        );
        assert!(
            edits_for("competitive", &VIDEO_AMD.replace("4098", "4318"), &[])
                .unwrap()
                .iter()
                .any(|(k, _)| *k == REFLEX_KEY)
        );
        assert!(edits_for("nao-existe", VIDEO_AMD, &[]).is_none());
    }

    fn choice(key: &str, value: Option<&str>) -> VideoOverride {
        VideoOverride {
            key: key.into(),
            value: value.map(str::to_owned),
        }
    }

    #[test]
    fn overrides_can_select_cmaa2_and_keep_the_current_shadows() {
        let shadow = "setting.videocfg_shadow_quality";
        let current = kv::set_values(VIDEO_AMD, &[(shadow, "3")], true);
        let overrides = [
            choice(MSAA_KEY, Some("0")),
            choice(CMAA2_KEY, Some("1")),
            choice(shadow, None),
        ];
        let edits = edits_for("competitive", &current, &overrides).unwrap();
        let (after, changes) = apply(&current, &edits);
        assert_eq!(kv::get_value(&after, MSAA_KEY).as_deref(), Some("0"));
        assert_eq!(kv::get_value(&after, CMAA2_KEY).as_deref(), Some("1"));
        assert_eq!(kv::get_value(&after, shadow).as_deref(), Some("3"));
        assert!(changes.iter().all(|c| c.key != shadow));
        assert!(only_keys_changed(&current, &after, CS2_VIDEO_KEYS));
    }

    /// Rótulos conferidos no menu do jogo em português (dez/2026).
    #[test]
    fn labels_match_the_game_menu() {
        assert_eq!(value_label(HDR_KEY, "3"), "Performance");
        assert_eq!(value_label(HDR_KEY, "-1"), "Quality (recommended by the game)");
        let quality = [choice(HDR_KEY, Some("-1"))];
        assert!(
            edits_for("competitive", VIDEO_AMD, &quality)
                .unwrap()
                .contains(&(HDR_KEY, "-1"))
        );
        let change = VideoChange {
            key: HDR_KEY.into(),
            label: String::new(),
            from: Some("-1".into()),
            to: "3".into(),
        };
        let shown = change.localized();
        assert_eq!(shown.from.as_deref(), Some("Quality (recommended by the game)"));
        assert_eq!(shown.to, "Performance");
        for (key, pt) in [
            ("value.hdrPerformance", "Desempenho"),
            ("value.hdrRecommended", "Qualidade (recomendado pelo jogo)"),
            ("value.off", "Desativado"),
            ("value.fsrOff", "Desativado (maior qualidade)"),
            ("setting.msaa", "Antisserrilhado de múltiplas amostras"),
            ("setting.shaderDetail", "Detalhe dos sombreadores"),
            ("setting.particleDetail", "Detalhe das partículas"),
        ] {
            assert_eq!(t!(format!("cs2bench.video.{key}"), locale = "pt-BR"), pt);
        }
    }

    #[test]
    fn overrides_reject_incompatible_values_and_unapproved_keys() {
        for overrides in [
            vec![choice(MSAA_KEY, Some("16"))],
            vec![choice(MSAA_KEY, Some("4\""))],
            vec![choice(MSAA_KEY, Some("4")), choice(MSAA_KEY, None)],
            // A tela não passa por aqui (`screen.rs`), e o monitor não é liberado em lugar nenhum.
            vec![choice("setting.defaultres", Some("640"))],
            vec![choice("setting.monitor_index", Some("1"))],
            vec![choice(convars::TELEMETRY, Some("1"))],
            vec![choice(convars::TELEMETRY, None)],
            vec![choice(PARALLAX_KEY, Some("2"))],
            vec![choice(REFLEX_KEY, Some("2"))],
            vec![choice(MSAA_KEY, Some("4")), choice(CMAA2_KEY, Some("1"))],
        ] {
            assert!(
                edits_for("competitive", VIDEO_AMD, &overrides).is_none(),
                "{overrides:?}"
            );
        }
        assert!(round_edits(VIDEO_AMD, &[choice(convars::TELEMETRY, Some("1"))]).is_none());
        let cmaa_current = kv::set_values(VIDEO_AMD, &[(CMAA2_KEY, "1")], true);
        let overrides = [choice(MSAA_KEY, Some("4")), choice(CMAA2_KEY, None)];
        assert!(edits_for("competitive", &cmaa_current, &overrides).is_none());
    }

    #[test]
    fn previews_list_the_default_options_and_the_current_value() {
        let profiles = profiles(Some(VIDEO_AMD), Some(convars::tests::FILE), None);
        for p in &profiles {
            let contrast = p.settings.iter().find(|s| s.key == convars::CONTRAST).unwrap();
            assert_eq!((contrast.value.as_str(), contrast.options.len()), ("1", 2), "{}", p.id);
        }
        let msaa = profiles[2].settings.iter().find(|s| s.key == MSAA_KEY).unwrap();
        assert_eq!(msaa.current_value_label.as_deref(), Some("None"));
        assert_eq!(
            msaa.options.iter().map(|o| o.value).collect::<Vec<_>>(),
            ["0", "2", "4", "8"]
        );
        assert_eq!(msaa.value, "0");
        assert_eq!(msaa.value_label, "None");
    }

    /// Competitivo e Desempenho em tela cheia 4:3; Equilibrado em tela cheia em janela 16:9 (pedido do dono).
    #[test]
    fn profiles_bring_their_own_screen() {
        use crate::cs2bench::screen;
        let text = screen::tests::windowed_file();
        let now = screen::read(&text, screen::tests::modes).unwrap();
        for p in profiles(None, None, Some(&now)) {
            let preset = serde_json::to_value(&p.screen).unwrap();
            let (mode, width, height, aspect, rate) = match p.id.as_str() {
                "balanced" | "skins" => ("fullscreenWindowed", 1920, 1080, "1", None),
                "competitive" => ("fullscreen", 1280, 960, "0", Some("143981/1000")),
                "performance" => ("fullscreen", 1024, 768, "0", Some("60/1")),
                _ => panic!("perfil inesperado: {}", p.id),
            };
            assert_eq!(
                preset,
                serde_json::json!({"displayMode": mode, "resolution": {"width": width, "height": height}}),
                "{}",
                p.id
            );
            // O que a tela manda no Aplicar é aceito e grava a proporção certa.
            let edit = screen::ScreenEdit {
                display_mode: Some(p.screen.display_mode),
                resolution: p.screen.resolution,
                refresh_rate: rate.map(Into::into),
            };
            let edits = screen::edits_for(&now, &edit).unwrap();
            assert!(edits.contains(&("setting.aspectratiomode", aspect.into())), "{}", p.id);
        }
    }

    #[test]
    fn apply_then_restore_round_trip() {
        let original = kv::set_values(VIDEO_AMD, &[(MSAA_KEY, "4")], false);
        let edits = edits_for("competitive", &original, &[]).unwrap();
        let (applied, changes) = apply(&original, &edits);
        assert!(only_keys_changed(&original, &applied, CS2_VIDEO_KEYS));
        assert_eq!(kv::get_value(&applied, MSAA_KEY).as_deref(), Some("0"));
        assert_eq!(
            kv::get_value(&applied, "setting.r_low_latency").as_deref(),
            Some("0"),
            "AMD: Reflex intacto"
        );
        assert_eq!(kv::get_value(&applied, "setting.defaultres").as_deref(), Some("1280"));
        // V-Sync já estava desligado: não aparece como mudança.
        assert!(changes.iter().all(|c| c.key != "setting.mat_vsync"));
        // O que vai para o disco: chave e valores crus, sem rótulo traduzido.
        let msaa = changes.iter().find(|c| c.key == "setting.msaa_samples").unwrap();
        assert_eq!(
            (msaa.label.as_str(), msaa.from.as_deref(), msaa.to.as_str()),
            ("", Some("4"), "0")
        );
        // Para a tela: rótulos no idioma atual (testes rodam em inglês).
        let shown = msaa.localized();
        assert_eq!(shown.label, "Anti-Aliasing Mode (MSAA)");
        assert_eq!((shown.from.as_deref(), shown.to.as_str()), (Some("4x MSAA"), "None"));
        kv::validate(&applied).unwrap();

        // O jogo reescreveu a resolução depois: reverter não desfaz isso, só as chaves do perfil.
        let later = applied.replace("\"1280\"", "\"1920\"");
        let restored = restore_from_backup(&later, &original);
        assert_eq!(restored, original.replace("\"1280\"", "\"1920\""));
        assert!(only_keys_changed(&later, &restored, CS2_VIDEO_KEYS));
    }

    #[test]
    fn parallax_is_restored_whether_or_not_it_was_present() {
        let with_parallax = kv::set_values(VIDEO_AMD, &[(PARALLAX_KEY, "1")], true);
        for original in [VIDEO_AMD, with_parallax.as_str()] {
            for id in ["competitive", "performance"] {
                let edits = edits_for(id, original, &[]).unwrap();
                let (applied, _) = apply(original, &edits);
                assert_eq!(kv::get_value(&applied, PARALLAX_KEY).as_deref(), Some("0"));
                assert_eq!(restore_from_backup(&applied, original), original);
            }
        }
    }

    #[test]
    fn video_changes_are_saved_as_codes_and_old_files_still_load() {
        let raw = VideoChange {
            key: AO_KEY.into(),
            label: String::new(),
            from: Some("0".into()),
            to: "1".into(),
        };
        let json = serde_json::to_string(&raw).unwrap();
        assert_eq!(json, r#"{"key":"setting.videocfg_ao_detail","from":"0","to":"1"}"#);
        assert_eq!(serde_json::from_str::<VideoChange>(&json).unwrap(), raw);
        let shown = raw.localized();
        assert_eq!(
            (shown.label.as_str(), shown.from.as_deref(), shown.to.as_str()),
            ("Ambient Occlusion", Some("0"), "1")
        );
        // Resultado salvo por versões antigas: só rótulos (em português), sem chave. Passa como está.
        let old: VideoChange =
            serde_json::from_str(r#"{"label":"Oclusão de ambiente","from":"Desligada","to":"Média"}"#).unwrap();
        assert!(old.key.is_empty());
        assert_eq!(old.localized(), old);
    }

    #[test]
    fn profile_texts_exist_in_both_languages() {
        for d in DEFS {
            for key in [d.name_key, d.description_key] {
                for locale in crate::i18n::SUPPORTED_LOCALES {
                    assert!(
                        crate::_rust_i18n_try_translate(locale, key).is_some(),
                        "{key} sem tradução em {locale}"
                    );
                }
            }
        }
        assert_eq!(profile_name("competitive").as_deref(), Some("Competitive"));
        assert_eq!(t!("cs2bench.profile.competitive.name", locale = "pt-BR"), "Competitivo");
        // Toda chave de vídeo dos perfis tem nome próprio (não cai no genérico).
        let generic = t!("cs2bench.video.setting.unknown");
        for d in DEFS {
            for (k, _) in d.settings {
                assert_ne!(setting_label(k), generic, "{k} sem nome");
            }
        }
    }
}
