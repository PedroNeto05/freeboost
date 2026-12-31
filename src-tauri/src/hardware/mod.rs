//! Hardware & BIOS: diagnóstico do que o FreeBoost NÃO pode mudar sozinho
//! (BIOS/UEFI, hardware, configurações do monitor), com orientação passo a passo.
//! Contrato público NÃO deve mudar sem atualizar o frontend.
//!
//! Os diagnósticos são somente leitura. O módulo refresh gerencia a prévia de frequência.
//!
//! - `probe`  — coleta (uma chamada PowerShell/CIM + registro + WinAPI + nvidia-smi).
//! - `parse`  — parsers puros com testes (part number da RAM, datas WMI, canais, nvidia-smi).
//! - `checks` — monta cada verificação a partir dos dados coletados. Textos em `locales/hardware.yml`
//!   (en/pt-BR), traduzidos com `t!` a cada análise: o relatório nunca fica guardado já traduzido.

mod bios_probe;
mod checks;
pub(crate) mod diagnostics;
mod parse;
mod probe;
pub(crate) mod refresh;

pub(crate) use probe::{current_display_refresh_hz, preferred_display_size};

use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HardwareCategory {
    Memory,
    Cpu,
    Gpu,
    Display,
    Storage,
    Bios,
    Security,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CheckStatus {
    /// Já está no ideal.
    Ok,
    /// Detectado que dá para melhorar.
    Improve,
    /// Não foi possível detectar automaticamente (usuário deve conferir).
    Unknown,
    /// Dica manual genérica (checklist), sem detecção.
    Tip,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Impact {
    High,
    Medium,
    Low,
    /// Não muda o FPS (conforto/organização, ex.: Fast Boot). A tela mostra "Sem efeito no FPS".
    None,
}

/// Onde o usuário precisa ir para fazer a mudança.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FixLocation {
    Bios,
    Windows,
    Hardware,
    Driver,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareCheck {
    pub id: String,
    pub category: HardwareCategory,
    pub title: String,
    pub status: CheckStatus,
    pub impact: Impact,
    pub location: FixLocation,
    /// Valor atual detectado (ex.: "2400 MT/s").
    pub current: Option<String>,
    /// Valor ideal/possível (ex.: "3200 MT/s").
    pub recommended: Option<String>,
    /// 1–2 frases: o que é e por que importa.
    pub summary: String,
    /// Passo a passo de como fazer (no idioma atual).
    pub steps: Vec<String>,
    /// Aviso opcional (riscos, ex.: estabilidade, anti-cheat).
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refresh_actions: Vec<refresh::RefreshAction>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HardwareReport {
    /// Ex.: "ASUS ROG STRIX B550-F GAMING".
    pub motherboard: String,
    /// Ex.: "American Megatrends 2803 (12/03/2023)".
    pub bios: String,
    pub checks: Vec<HardwareCheck>,
}

/// Roda todo o diagnóstico (somente leitura). Pode levar 1–3 s.
#[tauri::command]
pub async fn hardware_scan() -> AppResult<HardwareReport> {
    tauri::async_runtime::spawn_blocking(scan)
        .await
        .map_err(|e| AppError::Msg(e.to_string()))
}

fn scan() -> HardwareReport {
    let probe = probe::collect();
    checks::build_report(&probe, parse::Date::today())
}

#[cfg(test)]
mod tests {
    /// Roda o diagnóstico completo nesta máquina (somente leitura) e imprime o resultado.
    /// `cargo test hardware::tests::live_scan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_scan() {
        let t = std::time::Instant::now();
        let report = super::scan();
        let elapsed = t.elapsed();
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        println!("scan em {elapsed:?}");
    }
}
