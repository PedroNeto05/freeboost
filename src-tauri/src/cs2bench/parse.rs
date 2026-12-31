//! Resultado do mapa de benchmark: as linhas `[VProf]` que o CS2 imprime no console ao desconectar.
//!
//! ```text
//! [VProf] Summary of 54846 frames. (0 frames excluded from analysis.)
//! [VProf] FPS: Avg=187.5, P1=104.7
//! [VProf] VProfLite stopped.
//! ```

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Exige o fim da linha depois do número: o log é lido enquanto o jogo escreve, e uma linha pela
/// metade (`P1=10` de `P1=104.7`) daria um resultado errado.
static FPS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[VProf\] FPS: Avg=([\d.]+), P1=([\d.]+)[ \t]*\r?\n").expect("regex válida"));
static FRAMES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[VProf\] Summary of (\d+) frames").expect("regex válida"));

/// Uma rodada do benchmark.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VProfResult {
    /// FPS médio.
    pub avg_fps: f64,
    /// 1% low (média do 1% de quadros mais lentos).
    pub p1_fps: f64,
    /// Quadros analisados (quando o resumo vem junto).
    pub frames: Option<u64>,
}

/// Último resultado `[VProf] FPS:` do texto (o trecho novo do `console.log`).
pub fn parse_vprof(text: &str) -> Option<VProfResult> {
    let caps = FPS_RE.captures_iter(text).last()?;
    let avg_fps: f64 = caps[1].parse().ok()?;
    let p1_fps: f64 = caps[2].parse().ok()?;
    if !avg_fps.is_finite() || !p1_fps.is_finite() || avg_fps <= 0.0 {
        return None;
    }
    // Resumo de quadros: o último que aparece antes da linha de FPS.
    let fps_at = caps.get(0).map_or(0, |m| m.start());
    let frames = FRAMES_RE
        .captures_iter(&text[..fps_at])
        .last()
        .and_then(|c| c[1].parse().ok());
    Some(VProfResult {
        avg_fps,
        p1_fps,
        frames,
    })
}

/// Média das rodadas (FPS médio e 1% low). `None` sem rodadas.
pub fn average(rounds: &[VProfResult]) -> Option<VProfResult> {
    if rounds.is_empty() {
        return None;
    }
    let n = rounds.len() as f64;
    let frames: Option<u64> = rounds.iter().map(|r| r.frames).sum();
    Some(VProfResult {
        avg_fps: round1(rounds.iter().map(|r| r.avg_fps).sum::<f64>() / n),
        p1_fps: round1(rounds.iter().map(|r| r.p1_fps).sum::<f64>() / n),
        frames,
    })
}

/// Diferença percentual de `before` para `after` (1 casa decimal).
pub fn delta_pct(before: f64, after: f64) -> f64 {
    if before <= 0.0 {
        0.0
    } else {
        round1((after - before) / before * 100.0)
    }
}

/// 1 casa decimal, sem "-0".
fn round1(v: f64) -> f64 {
    let r = (v * 10.0).round() / 10.0;
    if r == 0.0 { 0.0 } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
CSGO_Game: ChangeGameUIState: CSGO_GAME_UI_STATE_INGAME -> CSGO_GAME_UI_STATE_MAINMENU
[VProf] Summary of 54846 frames. (0 frames excluded from analysis.)
[VProf] FPS: Avg=187.5, P1=104.7
[VProf] VProfLite stopped.
Disconnect: Disconnect.
";

    #[test]
    fn parses_real_summary() {
        let r = parse_vprof(LOG).unwrap();
        assert_eq!(
            r,
            VProfResult {
                avg_fps: 187.5,
                p1_fps: 104.7,
                frames: Some(54846)
            }
        );
    }

    #[test]
    fn uses_last_occurrence_and_tolerates_extra_lines() {
        let text = format!(
            "[VProf] Summary of 100 frames.\n[VProf] FPS: Avg=50.0, P1=20.0\nlixo\n{LOG}\n[VProf] Frametime detail: 1.2 ms\n"
        );
        let r = parse_vprof(&text).unwrap();
        assert_eq!(r.avg_fps, 187.5);
        assert_eq!(r.frames, Some(54846));
        // Linha de FPS sem resumo antes (CRLF também vale).
        let r = parse_vprof("[VProf] FPS: Avg=300, P1=150.25\r\n").unwrap();
        assert_eq!((r.avg_fps, r.p1_fps, r.frames), (300.0, 150.25, None));
    }

    #[test]
    fn ignores_a_line_still_being_written() {
        // O jogo ainda não terminou de escrever a linha: nada de resultado (nem um P1 cortado).
        assert_eq!(parse_vprof("[VProf] FPS: Avg=187.5, P1=10"), None);
        assert_eq!(parse_vprof("[VProf] FPS: Avg=187.5, P1="), None);
        assert_eq!(parse_vprof("[VProf] FPS: Avg=18"), None);
        // Linha anterior completa + nova pela metade: fica a completa até a nova terminar.
        let text = "[VProf] FPS: Avg=100.0, P1=50.0\n[VProf] FPS: Avg=187.5, P1=10";
        assert_eq!(parse_vprof(text).unwrap().avg_fps, 100.0);
        let done = format!("{text}4.7\n");
        assert_eq!(parse_vprof(&done).unwrap().p1_fps, 104.7);
        // Lixo grudado no número não é fim de linha.
        assert_eq!(parse_vprof("[VProf] FPS: Avg=187.5, P1=104.7x\n"), None);
    }

    #[test]
    fn rejects_incomplete_or_garbage() {
        assert_eq!(parse_vprof(""), None);
        assert_eq!(parse_vprof("[VProf] Summary of 10 frames."), None);
        assert_eq!(parse_vprof("[VProf] FPS: Avg=, P1=1"), None);
        assert_eq!(parse_vprof("[VProf] FPS: Avg=0, P1=0"), None);
    }

    #[test]
    fn averages_and_deltas() {
        let a = VProfResult {
            avg_fps: 200.0,
            p1_fps: 100.0,
            frames: Some(10),
        };
        let b = VProfResult {
            avg_fps: 210.0,
            p1_fps: 101.0,
            frames: Some(20),
        };
        let m = average(&[a, b]).unwrap();
        assert_eq!((m.avg_fps, m.p1_fps, m.frames), (205.0, 100.5, Some(30)));
        assert_eq!(average(&[]), None);
        // Sem contagem de quadros em alguma rodada: soma desconhecida.
        assert_eq!(average(&[a, VProfResult { frames: None, ..b }]).unwrap().frames, None);
        assert_eq!(delta_pct(200.0, 230.0), 15.0);
        assert_eq!(delta_pct(200.0, 190.0), -5.0);
        assert_eq!(delta_pct(0.0, 100.0), 0.0);
        // Queda minúscula arredonda para 0, nunca "-0".
        assert!(delta_pct(200.0, 199.99).is_sign_positive());
    }
}
