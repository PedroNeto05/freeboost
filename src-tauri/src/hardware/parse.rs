//! Parsers puros (sem I/O) usados pelo diagnóstico de hardware. Todos têm testes.

/// Tipo de memória segundo o SMBIOS (`Win32_PhysicalMemory.SMBIOSMemoryType`).
pub const SMBIOS_DDR3: u32 = 24;
pub const SMBIOS_DDR4: u32 = 26;
pub const SMBIOS_DDR5: u32 = 34;

// ---------------------------------------------------------------------------
// Velocidade nominal da memória a partir do part number
// ---------------------------------------------------------------------------

/// Converte um "código de velocidade" de 2–4 dígitos na velocidade em MT/s.
/// Ex.: `32` → 3200, `26` → 2666, `266` → 2666, `240` → 2400, `3600` → 3600.
fn code_to_speed(code: &str) -> Option<u32> {
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = code.parse().ok()?;
    match code.len() {
        2 => Some(match n {
            13 => 1333,
            18 => 1866,
            21 => 2133,
            26 => 2666,
            29 => 2933,
            33 => 3333,
            34 => 3466,
            37 => 3733,
            41 => 4133,
            42 => 4266,
            53 => 5333,
            _ => n * 100,
        }),
        3 => Some(match n {
            213 => 2133,
            266 => 2666,
            293 => 2933,
            333 => 3333,
            346 => 3466,
            373 => 3733,
            413 => 4133,
            426 => 4266,
            _ => n * 10,
        }),
        4 => Some(n),
        _ => None,
    }
}

/// Faixa plausível de velocidade para o tipo de memória (0 = desconhecido).
pub fn plausible_speed(speed: u32, mem_type: u32) -> bool {
    // Velocidades reais terminam em 00, 33, 66 ou 67 (ex.: 2133, 2666, 3733).
    if !matches!(speed % 100, 0 | 33 | 66 | 67) {
        return false;
    }
    let (min, max) = match mem_type {
        SMBIOS_DDR3 => (1600, 2400),
        SMBIOS_DDR4 => (1600, 5600),
        SMBIOS_DDR5 => (4000, 9000),
        _ => (1600, 9000),
    };
    (min..=max).contains(&speed)
}

/// Sequência de dígitos que começa em `s[start..]`.
fn digits_at(s: &str, start: usize) -> &str {
    let rest = &s[start..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    &rest[..end]
}

/// Todas as sequências máximas de dígitos, com a posição onde terminam.
fn digit_runs(s: &str) -> Vec<(usize, &str)> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            out.push((start, &s[start..i]));
        } else {
            i += 1;
        }
    }
    out
}

/// Candidatos de velocidade (em ordem de confiança) extraídos de um part number.
fn speed_candidates(p: &str) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut push = |v: Option<u32>| {
        if let Some(v) = v {
            out.push(v);
        }
    };

    // G.Skill: F4-3600C16D-16GTZNC, F5-6000J3038F16GX2-TZ5RK
    for prefix in ["F3-", "F4-", "F5-"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            let d = digits_at(rest, 0);
            if d.len() == 4 {
                push(code_to_speed(d));
            }
        }
    }

    // Kingston: KF432C16BB/8, KF560C40BBK2-32, HX432C16PB3/8, KVR32N22S8/8, KCP432NS8/8, KSM32RD8/16
    for prefix in [
        "KF3", "KF4", "KF5", "HX3", "HX4", "HX5", "KCP3", "KCP4", "KCP5", "KVR", "KSM",
    ] {
        if let Some(rest) = p.strip_prefix(prefix) {
            let d = digits_at(rest, 0);
            if d.len() == 2 {
                push(code_to_speed(d));
            }
        }
    }
    // Kingston HyperX antigo: KHX3200C16D4/8GX
    if let Some(rest) = p.strip_prefix("KHX") {
        let d = digits_at(rest, 0);
        if d.len() == 4 {
            push(code_to_speed(d));
        }
    }
    // Kingston OEM: ACR26D4S9S8ME-8, ACR32D4U2S1ME-8
    if let Some(rest) = p.strip_prefix("ACR") {
        let d = digits_at(rest, 0);
        if d.len() == 2 {
            push(code_to_speed(d));
        }
    }

    // ADATA / XPG: AX4U32008G16A-SR10, AD4U26668G19-SGN, AX5U6000C3016G-DCLARBK, AD5U48008G-B
    for prefix in [
        "AX4U", "AX4S", "AX4B", "AD4U", "AD4S", "AD4B", "AX5U", "AX5S", "AD5U", "AD5S",
    ] {
        if let Some(rest) = p.strip_prefix(prefix) {
            let d = digits_at(rest, 0);
            if d.len() >= 4 {
                push(code_to_speed(&d[..4]));
            }
        }
    }

    // Crucial Ballistix: BL2K8G32C16U4B, BL16G36C16U4R, BLS8G4D240FSB, BLS16G4D32AESC, BLS16G4S240FSD
    if p.starts_with("BL") {
        for (start, d) in digit_runs(p) {
            let before = &p[..start];
            if (before.ends_with("4D") || before.ends_with("4S")) && (d.len() == 2 || d.len() == 3) {
                push(code_to_speed(d));
            }
            if before.ends_with('G') && d.len() == 2 && p[start + 2..].starts_with('C') {
                push(code_to_speed(d));
            }
        }
    }

    // Crucial: CT16G48C40U5, CP16G60C36U5B (DDR5) · CT8G4DFS832A, CT16G4DFRA32A, CT16G4SFRA266, CT8G4DFS8266
    if p.starts_with("CT") || p.starts_with("CP") {
        let runs = digit_runs(p);
        for (i, (start, d)) in runs.iter().enumerate() {
            let before = &p[..*start];
            let after = &p[start + d.len()..];
            // DDR5: <cap>G<speed>C<cl>
            if before.ends_with('G') && d.len() == 2 && after.starts_with('C') {
                push(code_to_speed(d));
            }
            // DDR4: <cap>G4<letras><[8]speed><sufixo>
            if *d == "4"
                && before.ends_with('G')
                && let Some((_, next)) = runs.get(i + 1)
            {
                let code = match next.len() {
                    4 | 3 if next.starts_with('8') => &next[1..],
                    _ => next,
                };
                if code.len() == 2 || code.len() == 3 {
                    push(code_to_speed(code));
                }
            }
        }
    }

    // Patriot: PVS416G320C6K, PVB416G360C8K, PVV532G600C36K, PSD416G32002, PSD48G266681
    if p.starts_with("PV") || p.starts_with("PS") {
        for (start, d) in digit_runs(p) {
            if start > 0 && p.as_bytes()[start - 1] == b'G' {
                match d.len() {
                    3 => push(code_to_speed(d)),
                    n if n >= 4 => push(code_to_speed(&d[..4])),
                    _ => {}
                }
            }
        }
    }

    // Samsung / SK Hynix / Micron (módulos OEM JEDEC): sufixo de velocidade.
    const OEM_SUFFIXES: &[(&str, u32)] = &[
        ("-CPB", 2133),
        ("-CRC", 2400),
        ("-CTD", 2666),
        ("-CVF", 2933),
        ("-CWE", 3200),
        ("-CQK", 4800),
        ("-CWM", 5600),
        ("-TF", 2133),
        ("-UH", 2400),
        ("-VK", 2666),
        ("-WM", 2933),
        ("-XN", 3200),
        ("-2G1", 2133),
        ("-2G4", 2400),
        ("-2G6", 2666),
        ("-2G9", 2933),
        ("-3G2", 3200),
    ];
    for (suffix, speed) in OEM_SUFFIXES {
        if let Some(idx) = p.rfind(suffix) {
            // O sufixo pode ter letras de revisão depois (ex.: -2G6E1, -CTDOD).
            let tail = &p[idx + suffix.len()..];
            if tail.chars().all(|c| c.is_ascii_alphanumeric()) && tail.len() <= 3 {
                push(Some(*speed));
            }
        }
    }

    // Genérico (Corsair, TeamGroup, XPG, G.Skill...): <velocidade>[H]C<cl>, <velocidade>J<cl>, <velocidade>Z<cl>
    // Ex.: CMK16GX4M2B3200C16, TLZGD416G3200HC16CDC01, CMK32GX5M2B6000Z30, TED48G2666C1901
    for (start, d) in digit_runs(p) {
        if d.len() != 4 {
            continue;
        }
        let after = &p[start + 4..];
        let after = after.strip_prefix('H').unwrap_or(after);
        let mut chars = after.chars();
        if let (Some(c), Some(d1), Some(d2)) = (chars.next(), chars.next(), chars.next())
            && matches!(c, 'C' | 'J' | 'Z' | 'U')
            && d1.is_ascii_digit()
            && d2.is_ascii_digit()
        {
            push(code_to_speed(d));
        }
    }

    // Último recurso: qualquer sequência de exatamente 4 dígitos (filtrada pela plausibilidade).
    for (_, d) in digit_runs(p) {
        if d.len() == 4 {
            push(code_to_speed(d));
        }
    }

    out
}

/// Velocidade nominal (MT/s) do kit a partir do part number, se reconhecível.
/// `mem_type` é o `SMBIOSMemoryType` (24 = DDR3, 26 = DDR4, 34 = DDR5, 0 = desconhecido).
pub fn rated_speed_from_part(part: &str, mem_type: u32) -> Option<u32> {
    let p = part.trim().to_ascii_uppercase();
    if p.len() < 6 {
        return None;
    }
    speed_candidates(&p).into_iter().find(|&s| plausible_speed(s, mem_type))
}

// ---------------------------------------------------------------------------
// Datas
// ---------------------------------------------------------------------------

/// Data civil simples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        ((1990..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)).then_some(Self {
            year,
            month,
            day,
        })
    }

    /// Data curta no idioma atual (`16/11/2026` em pt-BR, `11/16/2026` em inglês).
    pub fn fmt(self) -> String {
        self.fmt_in(&rust_i18n::locale())
    }

    /// Igual a [`Date::fmt`], com o idioma explícito.
    pub fn fmt_in(self, locale: &str) -> String {
        if locale == "pt-BR" {
            format!("{:02}/{:02}/{:04}", self.day, self.month, self.year)
        } else {
            format!("{:02}/{:02}/{:04}", self.month, self.day, self.year)
        }
    }

    /// Meses completos entre `self` e `later` (0 se `later` for anterior).
    pub fn months_until(self, later: Date) -> u32 {
        let mut months = (later.year - self.year) * 12 + later.month as i32 - self.month as i32;
        if later.day < self.day {
            months -= 1;
        }
        months.max(0) as u32
    }

    /// Data (UTC) a partir de dias desde 1970-01-01.
    pub fn from_unix_days(z: i64) -> Self {
        let (year, month, day) = crate::util::civil_from_days(z);
        Self {
            year: year as i32,
            month,
            day,
        }
    }

    /// Hoje (UTC).
    pub fn today() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self::from_unix_days((secs / 86_400) as i64)
    }
}

fn num<T: std::str::FromStr>(s: &str) -> Option<T> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Lê datas nos formatos que o WMI/PowerShell costumam devolver:
/// `2026-11-16`, `2026-11-16T00:00:00`, DMTF `20261116000000.000000+000`,
/// JSON do PowerShell `/Date(1763251200000)/` e `11/16/2026` (mês/dia/ano do WMI).
pub fn parse_wmi_date(s: &str) -> Option<Date> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // /Date(1763251200000)/ (ms desde a época, pode ter fuso: /Date(1763251200000-0300)/)
    if let Some(rest) = s.strip_prefix("/Date(").or_else(|| s.strip_prefix("\\/Date(")) {
        let digits: String = rest
            .chars()
            .enumerate()
            .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-'))
            .map(|(_, c)| c)
            .collect();
        let ms: i64 = digits.parse().ok()?;
        let d = Date::from_unix_days(ms.div_euclid(86_400_000));
        return Date::new(d.year, d.month, d.day);
    }
    // ISO: 2026-11-16[T...]
    if s.len() >= 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
        return Date::new(num(&s[0..4])?, num(&s[5..7])?, num(s.get(8..10)?)?);
    }
    // DMTF: 20261116000000.000000+000 (ou só 20261116)
    if s.len() >= 8 && s[..8].bytes().all(|b| b.is_ascii_digit()) {
        return Date::new(num(&s[0..4])?, num(&s[4..6])?, num(&s[6..8])?);
    }
    // MM/DD/YYYY
    let parts: Vec<&str> = s.split(['/', ' ']).collect();
    if parts.len() >= 3 && parts[2].len() == 4 {
        return Date::new(num(parts[2])?, num(parts[0])?, num(parts[1])?);
    }
    None
}

// ---------------------------------------------------------------------------
// Canais de memória
// ---------------------------------------------------------------------------

/// Identifica o canal de um pente a partir de `BankLabel` + `DeviceLocator`.
/// Exemplos: `P0 CHANNEL A` → "A"; `ChannelB-DIMM1` → "B"; `DIMM_A2` → "A";
/// `P0_Node0_Channel1_Dimm0` → "1"; `Controller1-ChannelA-DIMM0` → "1A".
pub fn channel_of(locator: &str, bank: &str) -> Option<String> {
    let s = format!("{bank} {locator}").to_ascii_uppercase();
    let is_sep = |c: char| matches!(c, ' ' | '_' | '-' | ':');

    // Controladora (DDR5/Intel 12ª+: Controller0-ChannelA e Controller1-ChannelA são canais diferentes).
    let controller = s.find("CONTROLLER").and_then(|i| {
        s[i + "CONTROLLER".len()..]
            .trim_start_matches(is_sep)
            .chars()
            .next()
            .filter(|c| c.is_ascii_digit())
    });
    let with_ctrl = |ch: char| match controller {
        Some(c) => format!("{c}{ch}"),
        None => ch.to_string(),
    };

    // 1) "CHANNEL A", "ChannelA", "Channel_1"
    if let Some(i) = s.find("CHANNEL")
        && let Some(c) = s[i + "CHANNEL".len()..].trim_start_matches(is_sep).chars().next()
        && c.is_ascii_alphanumeric()
    {
        return Some(with_ctrl(c));
    }

    // 2) Tokens tipo "A1", "DIMM_B2", "DIMMA1", "DDR4_A1", "CHA"
    for token in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut t = token;
        for prefix in ["DIMM", "DDR5", "DDR4", "DDR"] {
            if let Some(rest) = t.strip_prefix(prefix) {
                t = rest;
                break;
            }
        }
        let b = t.as_bytes();
        if b.len() == 2 && (b'A'..=b'H').contains(&b[0]) && b[1].is_ascii_digit() {
            return Some(with_ctrl(b[0] as char));
        }
        if b.len() == 3 && b[0] == b'C' && b[1] == b'H' && (b'A'..=b'H').contains(&b[2]) {
            return Some(with_ctrl(b[2] as char));
        }
    }
    None
}

/// Resultado da análise de canais.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelLayout {
    /// Nenhum pente detectado.
    Empty,
    /// Só um pente instalado.
    Single,
    /// 2+ pentes, todos no mesmo canal (ex.: A1 + A2).
    SameChannel(String),
    /// Pentes em 2+ canais (dual/quad channel). Canais em ordem.
    Multi(Vec<String>),
    /// Não deu para identificar os canais pelos nomes dos slots.
    Unknown,
}

/// Analisa a distribuição dos pentes pelos canais. Cada item é `(DeviceLocator, BankLabel)`.
pub fn analyze_channels(modules: &[(&str, &str)]) -> ChannelLayout {
    match modules.len() {
        0 => return ChannelLayout::Empty,
        1 => return ChannelLayout::Single,
        _ => {}
    }
    let mut channels = Vec::with_capacity(modules.len());
    for (locator, bank) in modules {
        match channel_of(locator, bank) {
            Some(c) => channels.push(c),
            None => return ChannelLayout::Unknown,
        }
    }
    channels.sort();
    channels.dedup();
    if channels.len() == 1 {
        ChannelLayout::SameChannel(channels.remove(0))
    } else {
        ChannelLayout::Multi(channels)
    }
}

// ---------------------------------------------------------------------------
// nvidia-smi e GPUs
// ---------------------------------------------------------------------------

/// Lê o endereço PCI e os totais de VRAM e BAR1 (MiB) de cada GPU em `nvidia-smi -q -d MEMORY`.
pub fn parse_nvidia_smi_memory(out: &str) -> Vec<(&str, Option<(u64, u64)>)> {
    let first_gpu = out.strip_prefix("GPU ");
    first_gpu
        .unwrap_or(out)
        .split("\nGPU ")
        .skip(usize::from(first_gpu.is_none()))
        .map(|block| {
            let (pci_bus_id, memory) = block.split_once('\n').unwrap_or((block, ""));
            (pci_bus_id.trim(), parse_gpu_memory(memory))
        })
        .collect()
}

fn parse_gpu_memory(out: &str) -> Option<(u64, u64)> {
    let mut section = "";
    let mut fb = None;
    let mut bar1 = None;
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("FB Memory Usage") {
            section = "fb";
        } else if t.starts_with("BAR1 Memory Usage") {
            section = "bar1";
        } else if t.ends_with("Memory Usage") {
            section = "";
        } else if let Some((key, value)) = t.split_once(':')
            && key.trim() == "Total"
        {
            let mib = value.split_whitespace().next().and_then(|v| v.parse::<u64>().ok());
            match section {
                "fb" if fb.is_none() => fb = mib,
                "bar1" if bar1.is_none() => bar1 = mib,
                _ => {}
            }
        }
        if fb.is_some() && bar1.is_some() {
            break;
        }
    }
    Some((fb?, bar1?))
}

/// Versão "amigável" do driver NVIDIA a partir da versão do Windows: `31.0.15.5222` → `552.22`.
pub fn nvidia_friendly_version(driver_version: &str) -> Option<String> {
    let parts: Vec<&str> = driver_version.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let tail = format!("{}{:0>4}", parts[2], parts[3]);
    if tail.len() < 5 || !tail.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let last5 = &tail[tail.len() - 5..];
    Some(format!("{}.{}", &last5[..3], &last5[3..]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

/// Fabricante pelo `PNPDeviceID` (`PCI\VEN_10DE&...`).
pub fn gpu_vendor(pnp_id: &str) -> GpuVendor {
    let p = pnp_id.to_ascii_uppercase();
    if p.contains("VEN_10DE") {
        GpuVendor::Nvidia
    } else if p.contains("VEN_1002") || p.contains("VEN_1022") {
        GpuVendor::Amd
    } else if p.contains("VEN_8086") {
        GpuVendor::Intel
    } else {
        GpuVendor::Other
    }
}

/// Primeiro número de modelo que aparece depois de `marker` (ex.: "RTX 4070 Ti" → 4070).
fn model_number_after(name: &str, marker: &str) -> Option<(u32, usize)> {
    let i = name.find(marker)? + marker.len();
    let rest = name[i..].trim_start();
    let d = digits_at(rest, 0);
    Some((d.parse().ok()?, d.len()))
}

/// `true` se é uma placa de vídeo dedicada (não o vídeo integrado do processador).
pub fn is_discrete_gpu(name: &str, vendor: GpuVendor) -> bool {
    let n = name.to_ascii_uppercase();
    match vendor {
        GpuVendor::Nvidia => true,
        GpuVendor::Amd => {
            n.contains("RX ")
                || n.contains("RX-")
                || n.contains("RADEON PRO")
                || n.contains("VEGA 56")
                || n.contains("VEGA 64")
                || n.contains(" R9 ")
                || n.contains("RADEON VII")
        }
        GpuVendor::Intel => {
            n.contains("ARC")
                && n.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| {
                    let b = t.as_bytes();
                    b.len() == 4 && (b[0] == b'A' || b[0] == b'B') && b[1..].iter().all(u8::is_ascii_digit)
                })
        }
        GpuVendor::Other => false,
    }
}

/// A GPU suporta Resizable BAR / Smart Access Memory? `None` = não sabemos.
pub fn rebar_supported(name: &str, vendor: GpuVendor) -> Option<bool> {
    let n = name.to_ascii_uppercase();
    match vendor {
        GpuVendor::Nvidia => {
            if n.contains("GTX") || n.contains("GT ") || n.contains("MX") {
                return Some(false);
            }
            if n.contains("RTX A") || n.contains("RTX PRO") {
                return Some(true);
            }
            match model_number_after(&n, "RTX") {
                Some((num, 4)) => Some(num >= 3000),
                _ => None,
            }
        }
        GpuVendor::Amd => {
            if n.contains("VEGA") || n.contains(" R9 ") || n.contains(" R7 ") || n.contains("RADEON VII") {
                return Some(false);
            }
            match model_number_after(&n, "RX") {
                Some((num, 4)) => Some(num >= 5000),
                Some((_, 3)) => Some(false), // RX 470/480/570/580/590
                _ => None,
            }
        }
        GpuVendor::Intel => is_discrete_gpu(name, vendor).then_some(true),
        GpuVendor::Other => None,
    }
}

// ---------------------------------------------------------------------------
// Ordenação
// ---------------------------------------------------------------------------

use super::{CheckStatus, HardwareCheck, Impact};

fn status_rank(s: CheckStatus) -> u8 {
    match s {
        CheckStatus::Improve => 0,
        CheckStatus::Unknown => 1,
        CheckStatus::Ok => 2,
        CheckStatus::Tip => 3,
    }
}

fn impact_rank(i: Impact) -> u8 {
    match i {
        Impact::High => 0,
        Impact::Medium => 1,
        Impact::Low => 2,
        Impact::None => 3,
    }
}

/// Ordena: "Pode melhorar" (por impacto) → "Verificar" → "Tudo certo" → dicas. Estável.
pub fn sort_checks(checks: &mut [HardwareCheck]) {
    checks.sort_by_key(|c| (status_rank(c.status), impact_rank(c.impact)));
}

// ---------------------------------------------------------------------------
// Formatação
// ---------------------------------------------------------------------------

/// Bytes em "GB" no estilo do Explorer (base 1024), com o separador decimal do idioma atual.
pub fn fmt_gb(bytes: u64) -> String {
    fmt_gb_in(bytes, &rust_i18n::locale())
}

/// Igual a [`fmt_gb`], com o idioma explícito.
pub fn fmt_gb_in(bytes: u64, locale: &str) -> String {
    let gb = bytes as f64 / 1024f64.powi(3);
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else if locale == "pt-BR" {
        format!("{gb:.1} GB").replace('.', ",")
    } else {
        format!("{gb:.1} GB")
    }
}

/// "7 months ago" / "há 7 meses", "1 year and 2 months ago" / "há 1 ano e 2 meses" (idioma atual).
pub fn fmt_age(months: u32) -> String {
    fmt_age_in(months, &rust_i18n::locale())
}

/// Igual a [`fmt_age`], com o idioma explícito.
pub fn fmt_age_in(months: u32, locale: &str) -> String {
    use crate::i18n::plural_key;
    use rust_i18n::t;

    let (y, m) = (months / 12, months % 12);
    let years = || t!(plural_key("hardware.age.years", y.into()), locale = locale, count = y);
    let months = || t!(plural_key("hardware.age.months", m.into()), locale = locale, count = m);
    let span = match (y, m) {
        (0, 0) => return t!("hardware.age.thisMonth", locale = locale).into_owned(),
        (0, _) => months(),
        (_, 0) => years(),
        _ => t!(
            "hardware.age.yearsAndMonths",
            locale = locale,
            years = years(),
            months = months()
        ),
    };
    t!("hardware.age.ago", locale = locale, span = span).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{FixLocation, HardwareCategory};

    fn rated(part: &str, ty: u32) -> Option<u32> {
        rated_speed_from_part(part, ty)
    }

    #[test]
    fn part_numbers_corsair() {
        assert_eq!(rated("CMK16GX4M2B3200C16", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CMK32GX4M2D3600C18", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("CMW16GX4M2Z3600C18", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("CMV8GX4M1A2400C16", SMBIOS_DDR4), Some(2400));
        assert_eq!(rated("CMSX16GX4M2A3200C22", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CMT32GX4M2C3200C16", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CMK32GX5M2B5600C36", SMBIOS_DDR5), Some(5600));
        assert_eq!(rated("CMH32GX5M2D6000C36", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("CMK32GX5M2B6000Z30", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("CMT32GX5M2X6200C36", SMBIOS_DDR5), Some(6200));
    }

    #[test]
    fn part_numbers_gskill() {
        assert_eq!(rated("F4-3600C16D-16GTZNC", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("F4-3200C16D-16GIS", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("F4-2400C15S-8GNT", SMBIOS_DDR4), Some(2400));
        assert_eq!(rated("F4-3600C18D-32GTZN", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("F4-4000C18D-16GTZR", SMBIOS_DDR4), Some(4000));
        assert_eq!(rated("F5-6000J3038F16GX2-TZ5RK", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("F5-6400J3239G16GX2-TZ5RK", SMBIOS_DDR5), Some(6400));
        assert_eq!(rated("F5-5600J3636C16GX2-FX5", SMBIOS_DDR5), Some(5600));
    }

    #[test]
    fn part_numbers_kingston() {
        assert_eq!(rated("KF432C16BB/8", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("KF432C16BBK2/16", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("KF436C17BBK2/16", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("KF426C16BB/8", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("KF432S20IB/8", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("KF560C40BBK2-32", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("KF552C40BBK2-32", SMBIOS_DDR5), Some(5200));
        assert_eq!(rated("KF556C40BBK2-32", SMBIOS_DDR5), Some(5600));
        assert_eq!(rated("KF564C32RSK2-32", SMBIOS_DDR5), Some(6400));
        assert_eq!(rated("HX432C16PB3/8", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("HX426C16FB3/8", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("KHX3200C16D4/8GX", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("KVR32N22S8/8", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("KVR26N19S8/8", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("KVR48U40BS8-16", SMBIOS_DDR5), Some(4800));
        assert_eq!(rated("KCP432NS8/8", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("ACR26D4S9S8ME-8", SMBIOS_DDR4), Some(2666));
        // Com espaços à direita, como o WMI devolve.
        assert_eq!(rated("KF3200C16D4/8GX     ", SMBIOS_DDR4), Some(3200));
    }

    #[test]
    fn part_numbers_crucial() {
        assert_eq!(rated("BL2K8G32C16U4B", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("BL8G32C16U4B.M8FE1", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("BL16G36C16U4R", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("BLM2K8G36C16U4B", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("BLS8G4D240FSB", SMBIOS_DDR4), Some(2400));
        assert_eq!(rated("BLS16G4D32AESC", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("BLS8G4D26BFSE", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("BLS16G4S240FSD", SMBIOS_DDR4), Some(2400));
        assert_eq!(rated("CT8G4DFS832A", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CT16G4DFRA32A", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CT16G4SFRA266", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("CT8G4DFS8266.M8FE", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("CT16G4DFD8213", SMBIOS_DDR4), Some(2133));
        assert_eq!(rated("CT8G4DFS824A", SMBIOS_DDR4), Some(2400));
        assert_eq!(rated("CP16G4DFRA32A", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("CT16G48C40U5.M8A1", SMBIOS_DDR5), Some(4800));
        assert_eq!(rated("CT32G56C46U5", SMBIOS_DDR5), Some(5600));
        assert_eq!(rated("CP16G60C36U5B.M8D1", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("CT16G56C46S5.M8G1", SMBIOS_DDR5), Some(5600));
    }

    #[test]
    fn part_numbers_team_xpg_patriot() {
        assert_eq!(rated("TLZGD416G3200HC16CDC01", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("TF3D416G3600HC18JDC01", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("TED48G2666C1901", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("FF3D532G6000HC38ADC01", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("CTCED532G5600HC46A01", SMBIOS_DDR5), Some(5600));
        assert_eq!(rated("AX4U32008G16A-SR10", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("AX4U320038G16A-ST41", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("AD4U26668G19-SGN", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("AX5U6000C3016G-DCLARBK", SMBIOS_DDR5), Some(6000));
        assert_eq!(rated("AD5U48008G-B", SMBIOS_DDR5), Some(4800));
        assert_eq!(rated("PVS416G320C6K", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("PVB416G360C8K", SMBIOS_DDR4), Some(3600));
        assert_eq!(rated("PV416G320C6K", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("PSD416G32002", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("PSD48G266681", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("PVV532G600C36K", SMBIOS_DDR5), Some(6000));
    }

    #[test]
    fn part_numbers_oem_and_garbage() {
        assert_eq!(rated("M378A1K43CB2-CTD", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("M378A1K43DB2-CWE", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("HMA81GU6CJR8N-VK", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("HMA851U6DJR6N-XN", SMBIOS_DDR4), Some(3200));
        assert_eq!(rated("MTA8ATF1G64AZ-2G6E1", SMBIOS_DDR4), Some(2666));
        assert_eq!(rated("MTA16ATF2G64AZ-3G2J1", SMBIOS_DDR4), Some(3200));
        // Não reconhecíveis: não podem inventar velocidade.
        assert_eq!(rated("HKED4081CAA2F2HB1", SMBIOS_DDR4), None);
        assert_eq!(rated("99U5474-028.A00LF", SMBIOS_DDR4), None);
        assert_eq!(rated("Unknown", 0), None);
        assert_eq!(rated("", SMBIOS_DDR4), None);
        assert_eq!(rated("0000000000", SMBIOS_DDR4), None);
        // Inconsistente com o tipo: DDR5-6000 não pode ser DDR4.
        assert_eq!(rated("KF560C40BBK2-32", SMBIOS_DDR4), None);
        assert_eq!(rated("CMK16GX4M2B3200C16", SMBIOS_DDR5), None);
    }

    #[test]
    fn code_conversion() {
        assert_eq!(code_to_speed("32"), Some(3200));
        assert_eq!(code_to_speed("26"), Some(2666));
        assert_eq!(code_to_speed("21"), Some(2133));
        assert_eq!(code_to_speed("266"), Some(2666));
        assert_eq!(code_to_speed("240"), Some(2400));
        assert_eq!(code_to_speed("600"), Some(6000));
        assert_eq!(code_to_speed("3600"), Some(3600));
        assert_eq!(code_to_speed("3x"), None);
        assert!(plausible_speed(2666, SMBIOS_DDR4));
        assert!(!plausible_speed(4081, SMBIOS_DDR4));
        assert!(!plausible_speed(6000, SMBIOS_DDR4));
        assert!(!plausible_speed(1200, 0));
    }

    #[test]
    fn wmi_dates() {
        let d = |y, m, d| {
            Some(Date {
                year: y,
                month: m,
                day: d,
            })
        };
        assert_eq!(parse_wmi_date("2026-11-16"), d(2026, 11, 16));
        assert_eq!(parse_wmi_date("2023-12-03T00:00:00"), d(2023, 12, 3));
        assert_eq!(parse_wmi_date("20231203000000.000000+000"), d(2023, 12, 3));
        assert_eq!(parse_wmi_date("20260520"), d(2026, 5, 20));
        assert_eq!(parse_wmi_date("/Date(1701561600000)/"), d(2023, 12, 3));
        assert_eq!(parse_wmi_date("\\/Date(1701561600000)\\/"), d(2023, 12, 3));
        assert_eq!(parse_wmi_date("12/03/2023"), d(2023, 12, 3));
        assert_eq!(parse_wmi_date(""), None);
        assert_eq!(parse_wmi_date("abc"), None);
        assert_eq!(parse_wmi_date("2023-13-40"), None);
    }

    #[test]
    fn date_math() {
        let a = Date {
            year: 2025,
            month: 5,
            day: 20,
        };
        assert_eq!(
            a.months_until(Date {
                year: 2026,
                month: 12,
                day: 20
            }),
            19
        );
        assert_eq!(
            a.months_until(Date {
                year: 2026,
                month: 12,
                day: 19
            }),
            18
        );
        assert_eq!(
            a.months_until(Date {
                year: 2024,
                month: 1,
                day: 1
            }),
            0
        );
        assert_eq!(
            Date::from_unix_days(0),
            Date {
                year: 1970,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            Date::from_unix_days(20_000),
            Date {
                year: 2024,
                month: 10,
                day: 4
            }
        );
        assert_eq!(a.fmt_in("pt-BR"), "20/05/2025");
        assert_eq!(a.fmt_in("en"), "05/20/2025");
        assert_eq!(fmt_age_in(7, "pt-BR"), "há 7 meses");
        assert_eq!(fmt_age_in(1, "pt-BR"), "há 1 mês");
        assert_eq!(fmt_age_in(14, "pt-BR"), "há 1 ano e 2 meses");
        assert_eq!(fmt_age_in(24, "pt-BR"), "há 2 anos");
        assert_eq!(fmt_age_in(0, "pt-BR"), "este mês");
        assert_eq!(fmt_age_in(7, "en"), "7 months ago");
        assert_eq!(fmt_age_in(1, "en"), "1 month ago");
        assert_eq!(fmt_age_in(14, "en"), "1 year and 2 months ago");
        assert_eq!(fmt_age_in(25, "en"), "2 years and 1 month ago");
        assert_eq!(fmt_age_in(12, "en"), "1 year ago");
        assert_eq!(fmt_age_in(0, "en"), "this month");
    }

    #[test]
    fn channels() {
        assert_eq!(channel_of("DIMM 0", "P0 CHANNEL A"), Some("A".into()));
        assert_eq!(channel_of("DIMM 1", "P0 CHANNEL B"), Some("B".into()));
        assert_eq!(channel_of("ChannelA-DIMM1", "BANK 1"), Some("A".into()));
        assert_eq!(channel_of("ChannelB-DIMM0", "BANK 2"), Some("B".into()));
        assert_eq!(channel_of("DIMM_A2", "BANK 0"), Some("A".into()));
        assert_eq!(channel_of("DIMMB1", ""), Some("B".into()));
        assert_eq!(channel_of("A1_DIMM0", "A1_BANK0"), Some("A".into()));
        assert_eq!(channel_of("DDR4_B2", ""), Some("B".into()));
        assert_eq!(channel_of("DIMM 0", "P0_Node0_Channel1_Dimm0"), Some("1".into()));
        assert_eq!(channel_of("Controller0-ChannelA-DIMM1", "BANK 0"), Some("0A".into()));
        assert_eq!(channel_of("Controller1-ChannelA-DIMM1", "BANK 0"), Some("1A".into()));
        assert_eq!(channel_of("DIMM1", ""), None);
        assert_eq!(channel_of("Bottom-Slot 1(left)", "BANK 0"), None);
        assert_eq!(channel_of("DIMM 0", "BANK 0"), None);
    }

    #[test]
    fn channel_layouts() {
        assert_eq!(analyze_channels(&[]), ChannelLayout::Empty);
        assert_eq!(analyze_channels(&[("DIMM 0", "P0 CHANNEL A")]), ChannelLayout::Single);
        assert_eq!(
            analyze_channels(&[("DIMM 0", "P0 CHANNEL A"), ("DIMM 0", "P0 CHANNEL B")]),
            ChannelLayout::Multi(vec!["A".into(), "B".into()])
        );
        assert_eq!(
            analyze_channels(&[("DIMM_A1", ""), ("DIMM_A2", "")]),
            ChannelLayout::SameChannel("A".into())
        );
        assert_eq!(
            analyze_channels(&[
                ("Controller0-ChannelA-DIMM1", "BANK 0"),
                ("Controller1-ChannelA-DIMM1", "BANK 0")
            ]),
            ChannelLayout::Multi(vec!["0A".into(), "1A".into()])
        );
        assert_eq!(
            analyze_channels(&[("DIMM1", ""), ("DIMM2", "")]),
            ChannelLayout::Unknown
        );
    }

    const NVSMI_ON: &str = "
==============NVSMI LOG==============

Timestamp                                 : Sat Dec 20 10:00:00 2026
Driver Version                            : 566.36
CUDA Version                              : 12.7

Attached GPUs                             : 1
GPU 00000000:01:00.0
    FB Memory Usage
        Total                             : 12282 MiB
        Reserved                          : 247 MiB
        Used                              : 1180 MiB
        Free                              : 10856 MiB
    BAR1 Memory Usage
        Total                             : 16384 MiB
        Used                              : 1 MiB
        Free                              : 16383 MiB
    Conf Compute Protected Memory Usage
        Total                             : 0 MiB
";

    #[test]
    fn nvidia_smi() {
        assert_eq!(
            parse_nvidia_smi_memory(NVSMI_ON),
            [("00000000:01:00.0", Some((12282, 16384)))]
        );
        let off = NVSMI_ON.replace("16384 MiB", "256 MiB");
        assert_eq!(
            parse_nvidia_smi_memory(&off),
            [("00000000:01:00.0", Some((12282, 256)))]
        );
        assert!(parse_nvidia_smi_memory("NVIDIA-SMI has failed").is_empty());
        assert_eq!(nvidia_friendly_version("31.0.15.5222").as_deref(), Some("552.22"));
        assert_eq!(nvidia_friendly_version("32.0.15.6636").as_deref(), Some("566.36"));
        assert_eq!(nvidia_friendly_version("abc"), None);
    }

    #[test]
    fn gpu_classification() {
        let amd = "PCI\\VEN_1002&DEV_6FDF&SUBSYS_0B311002";
        assert_eq!(gpu_vendor(amd), GpuVendor::Amd);
        assert_eq!(gpu_vendor("PCI\\VEN_10DE&DEV_2484"), GpuVendor::Nvidia);
        assert_eq!(gpu_vendor("ROOT\\BasicDisplay"), GpuVendor::Other);

        assert!(is_discrete_gpu("AMD Radeon RX 580 2048SP", GpuVendor::Amd));
        assert!(!is_discrete_gpu("AMD Radeon(TM) Graphics", GpuVendor::Amd));
        assert!(is_discrete_gpu("Intel(R) Arc(TM) A770 Graphics", GpuVendor::Intel));
        assert!(!is_discrete_gpu("Intel(R) Arc(TM) Graphics", GpuVendor::Intel));
        assert!(!is_discrete_gpu("Intel(R) UHD Graphics 770", GpuVendor::Intel));

        assert_eq!(
            rebar_supported("NVIDIA GeForce RTX 3060", GpuVendor::Nvidia),
            Some(true)
        );
        assert_eq!(
            rebar_supported("NVIDIA GeForce RTX 4070 Ti SUPER", GpuVendor::Nvidia),
            Some(true)
        );
        assert_eq!(
            rebar_supported("NVIDIA GeForce RTX 2060", GpuVendor::Nvidia),
            Some(false)
        );
        assert_eq!(
            rebar_supported("NVIDIA GeForce GTX 1660 SUPER", GpuVendor::Nvidia),
            Some(false)
        );
        assert_eq!(rebar_supported("AMD Radeon RX 580 2048SP", GpuVendor::Amd), Some(false));
        assert_eq!(rebar_supported("AMD Radeon RX 6600", GpuVendor::Amd), Some(true));
        assert_eq!(rebar_supported("AMD Radeon RX 9070 XT", GpuVendor::Amd), Some(true));
        assert_eq!(rebar_supported("Radeon RX Vega 64", GpuVendor::Amd), Some(false));
        assert_eq!(
            rebar_supported("Intel(R) Arc(TM) B580 Graphics", GpuVendor::Intel),
            Some(true)
        );
    }

    fn check(id: &str, status: CheckStatus, impact: Impact) -> HardwareCheck {
        HardwareCheck {
            id: id.into(),
            category: HardwareCategory::Memory,
            title: id.into(),
            status,
            impact,
            location: FixLocation::Bios,
            current: None,
            recommended: None,
            summary: String::new(),
            steps: Vec::new(),
            warning: None,
            refresh_actions: Vec::new(),
        }
    }

    #[test]
    fn sorting() {
        let mut v = vec![
            check("tip-none", CheckStatus::Tip, Impact::None),
            check("tip", CheckStatus::Tip, Impact::High),
            check("ok", CheckStatus::Ok, Impact::High),
            check("unk", CheckStatus::Unknown, Impact::Low),
            check("imp-low", CheckStatus::Improve, Impact::Low),
            check("imp-high", CheckStatus::Improve, Impact::High),
            check("imp-med", CheckStatus::Improve, Impact::Medium),
            check("imp-high-2", CheckStatus::Improve, Impact::High),
        ];
        sort_checks(&mut v);
        let ids: Vec<&str> = v.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "imp-high",
                "imp-high-2",
                "imp-med",
                "imp-low",
                "unk",
                "ok",
                "tip",
                "tip-none"
            ]
        );
        // "Sem efeito no FPS" vira "none" no JSON (o frontend traduz o selo a partir do código).
        assert_eq!(serde_json::to_string(&Impact::None).unwrap(), "\"none\"");
    }

    #[test]
    fn formatting() {
        let gb16_5 = 16 * 1024 * 1024 * 1024 + 512 * 1024 * 1024;
        assert_eq!(fmt_gb_in(479_053_475_840, "pt-BR"), "446 GB");
        assert_eq!(fmt_gb_in(479_053_475_840, "en"), "446 GB");
        assert_eq!(fmt_gb_in(gb16_5, "pt-BR"), "16,5 GB");
        assert_eq!(fmt_gb_in(gb16_5, "en"), "16.5 GB");
    }
}
