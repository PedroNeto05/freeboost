//! Monta as verificações a partir dos dados coletados. Os textos ficam em `locales/hardware.yml`
//! (en/pt-BR) e são traduzidos com `t!` no idioma atual, a cada análise.
//! Cada verificação é independente: se o dado dela falhou, ela vira `Unknown` com passos manuais.

use rust_i18n::t;

use super::parse::{
    self, ChannelLayout, Date, GpuVendor, SMBIOS_DDR3, SMBIOS_DDR4, SMBIOS_DDR5, analyze_channels, fmt_age, fmt_gb,
    gpu_vendor, is_discrete_gpu, nvidia_friendly_version, parse_nvidia_smi_memory, parse_wmi_date,
    rated_speed_from_part, rebar_supported,
};
use super::probe::{Cim, DisplayInfo, Firmware, GpuInfo, MemModule, Probe};
use super::{CheckStatus, FixLocation, HardwareCategory, HardwareCheck, HardwareReport, Impact};

use CheckStatus::{Improve, Ok as Fine, Tip, Unknown};
use FixLocation::{Bios, Driver, Hardware, Windows};
use HardwareCategory as Cat;
use Impact::{High, Low, Medium};
/// Não muda o FPS (conforto/organização). Sem `use Impact::None`, que esconderia o `Option::None`.
const NO_FPS: Impact = Impact::None;

/// Texto traduzido (idioma atual) já como `String`. Mesma sintaxe do `t!`.
macro_rules! tr {
    ($($arg:tt)*) => {
        t!($($arg)*).into_owned()
    };
}

#[path = "bios_checks.rs"]
mod bios_checks;

// ---------------------------------------------------------------------------
// Construção
// ---------------------------------------------------------------------------

impl HardwareCheck {
    fn new(
        id: impl Into<String>,
        category: HardwareCategory,
        title: impl Into<String>,
        status: CheckStatus,
        impact: Impact,
        location: FixLocation,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            title: title.into(),
            status,
            impact,
            location,
            current: None,
            recommended: None,
            summary: String::new(),
            steps: Vec::new(),
            warning: None,
            refresh_actions: Vec::new(),
        }
    }
    fn current(mut self, v: impl Into<String>) -> Self {
        self.current = Some(v.into());
        self
    }
    fn recommended(mut self, v: impl Into<String>) -> Self {
        self.recommended = Some(v.into());
        self
    }
    fn summary(mut self, v: impl Into<String>) -> Self {
        self.summary = v.into();
        self
    }
    fn steps(mut self, v: Vec<String>) -> Self {
        self.steps = v;
        self
    }
    fn warning(mut self, v: impl Into<String>) -> Self {
        self.warning = Some(v.into());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoardVendor {
    Asus,
    Msi,
    Gigabyte,
    Asrock,
    Other,
}

impl BoardVendor {
    fn detect(manufacturer: &str) -> Self {
        let m = manufacturer.to_ascii_lowercase();
        if m.contains("asus") {
            Self::Asus
        } else if m.contains("micro-star") || m.starts_with("msi") {
            Self::Msi
        } else if m.contains("gigabyte") {
            Self::Gigabyte
        } else if m.contains("asrock") {
            Self::Asrock
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuVendor {
    Amd,
    Intel,
    Other,
}

/// Contexto comum a todas as verificações.
struct Ctx<'a> {
    probe: &'a Probe,
    cim: Option<&'a Cim>,
    vendor: BoardVendor,
    cpu: CpuVendor,
    laptop: bool,
    on_battery: bool,
    win11: bool,
    today: Date,
}

/// Caminhos de menu por fabricante: (ASUS, MSI, Gigabyte, ASRock). Só para caminhos sem texto a
/// traduzir (nomes de menu da BIOS, sempre em inglês); os outros vêm de [`tr_paths`].
type Paths<'a> = [&'a str; 4];

/// Sufixos das chaves de caminho por fabricante, na ordem de [`Paths`].
const VENDOR_KEYS: [&str; 4] = ["asus", "msi", "gigabyte", "asrock"];

/// Os 4 caminhos de menu traduzidos de `<prefix>.asus`, `.msi`, `.gigabyte` e `.asrock` (hardware.yml).
fn tr_paths(prefix: &str) -> [String; 4] {
    VENDOR_KEYS.map(|v| tr!(format!("{prefix}.{v}")))
}

impl Ctx<'_> {
    /// `HypervisorPresent` do Windows (`None` = o CIM não respondeu).
    fn hypervisor(&self) -> Option<bool> {
        self.cim.and_then(|c| c.system.as_ref()).map(|s| s.hypervisor)
    }

    /// Uma linha por fabricante — ou só a da placa do usuário, se reconhecida.
    fn by_vendor<S: AsRef<str>>(&self, paths: [S; 4]) -> Vec<String> {
        let labels = ["ASUS", "MSI", "Gigabyte", "ASRock"];
        let idx = match self.vendor {
            BoardVendor::Asus => Some(0),
            BoardVendor::Msi => Some(1),
            BoardVendor::Gigabyte => Some(2),
            BoardVendor::Asrock => Some(3),
            BoardVendor::Other => None,
        };
        match idx {
            Some(i) => vec![tr!(
                "hardware.bios.yourBoard",
                vendor = labels[i],
                path = paths[i].as_ref()
            )],
            None => labels
                .iter()
                .zip(paths)
                .map(|(l, p)| format!("{l}: {}", p.as_ref()))
                .collect(),
        }
    }

    fn enter_bios(&self) -> String {
        let advanced = match self.vendor {
            BoardVendor::Asus | BoardVendor::Msi => Some(("EZ Mode", "F7")),
            BoardVendor::Gigabyte => Some(("Easy Mode", "F2")),
            BoardVendor::Asrock => Some(("Easy Mode", "F6")),
            BoardVendor::Other => None,
        };
        let key = if self.laptop {
            t!("hardware.bios.enterKeyLaptop")
        } else {
            t!("hardware.bios.enterKeyDesktop")
        };
        let mut s = tr!("hardware.bios.enter", key = key);
        if let Some((mode, key)) = advanced {
            s.push(' ');
            s.push_str(&t!("hardware.bios.enterAdvanced", mode = mode, key = key));
        }
        s
    }

    fn save_exit(&self) -> String {
        tr!("hardware.bios.saveExit")
    }

    fn amd(&self) -> bool {
        self.cpu == CpuVendor::Amd
    }
}

// ---------------------------------------------------------------------------
// Relatório
// ---------------------------------------------------------------------------

fn short_vendor(manufacturer: &str) -> String {
    let m = manufacturer.trim();
    let l = m.to_ascii_lowercase();
    let short = if l.contains("asustek") || l == "asus" {
        "ASUS"
    } else if l.contains("micro-star") {
        "MSI"
    } else if l.contains("gigabyte") {
        "Gigabyte"
    } else if l.contains("asrock") {
        "ASRock"
    } else if l.contains("american megatrends") {
        "American Megatrends"
    } else if l.contains("hewlett") || l == "hp" {
        "HP"
    } else if l.starts_with("dell") {
        "Dell"
    } else if l.starts_with("lenovo") {
        "Lenovo"
    } else if l.contains("insyde") {
        "Insyde"
    } else if l.contains("phoenix") {
        "Phoenix"
    } else {
        return m
            .trim_end_matches(['.', ','])
            .replace(" Corporation", "")
            .replace(" Co., Ltd", "")
            .replace(" Inc", "")
            .trim_end_matches(['.', ','])
            .to_string();
    };
    short.to_string()
}

pub fn build_report(probe: &Probe, today: Date) -> HardwareReport {
    let cim = probe.cim.as_ref();
    let board = cim.and_then(|c| c.board.as_ref());
    let system = cim.and_then(|c| c.system.as_ref());

    let laptop = system.is_some_and(|s| s.pc_type == 2) || cim.is_some_and(|c| !c.battery.is_empty());
    let on_battery = cim.is_some_and(|c| c.battery.contains(&1));
    let vendor_name = board
        .map(|b| b.manufacturer.as_str())
        .filter(|m| !m.is_empty())
        .or(system.map(|s| s.manufacturer.as_str()))
        .unwrap_or("");
    let cpu = {
        let v = probe.cpu_vendor.to_ascii_lowercase();
        if v.contains("amd") {
            CpuVendor::Amd
        } else if v.contains("intel") {
            CpuVendor::Intel
        } else {
            CpuVendor::Other
        }
    };
    let ctx = Ctx {
        probe,
        cim,
        vendor: BoardVendor::detect(vendor_name),
        cpu,
        laptop,
        on_battery,
        win11: probe.windows_build.is_some_and(|b| b >= 22000),
        today,
    };

    let motherboard = match (board, system) {
        (Some(b), _) if !b.product.is_empty() => format!("{} {}", short_vendor(&b.manufacturer), b.product)
            .trim()
            .to_string(),
        (_, Some(s)) if !s.model.is_empty() => format!("{} {}", short_vendor(&s.manufacturer), s.model)
            .trim()
            .to_string(),
        _ => String::new(),
    };
    let bios = cim
        .and_then(|c| c.bios.as_ref())
        .map(|b| {
            let date = b.date.as_deref().and_then(parse_wmi_date);
            let mut s = format!("{} {}", short_vendor(&b.manufacturer), b.version)
                .trim()
                .to_string();
            if let Some(d) = date {
                s.push_str(&format!(" ({})", d.fmt()));
            }
            s
        })
        .unwrap_or_default();

    let mut checks = Vec::new();
    checks.push(ram_speed(&ctx));
    checks.push(dual_channel(&ctx));
    checks.push(resizable_bar(&ctx));
    checks.extend(displays(&ctx));
    checks.push(secure_boot(&ctx));
    checks.extend(dual_boot(&ctx));
    checks.push(tpm(&ctx));
    checks.push(hvci(&ctx));
    checks.push(uefi(&ctx));
    checks.push(virtualization(&ctx));
    checks.push(bios_age(&ctx));
    checks.extend(gpu_drivers(&ctx));
    checks.extend(storage(&ctx));
    checks.extend(cpu_tips(&ctx));
    checks.extend(bios_tips(&ctx));

    bios_checks::extend(&ctx, &mut checks);
    parse::sort_checks(&mut checks);
    HardwareReport {
        motherboard,
        bios,
        checks,
    }
}

// ---------------------------------------------------------------------------
// Memória
// ---------------------------------------------------------------------------

const XMP_PATHS: &str = "hardware.xmp.paths";

fn memory_modules<'a>(ctx: &Ctx<'a>) -> Vec<&'a MemModule> {
    ctx.cim
        .map(|c| c.mem.iter().filter(|m| m.capacity_mb > 0 || m.speed > 0).collect())
        .unwrap_or_default()
}

fn ram_speed(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.xmp.title");
    let base = |status| HardwareCheck::new("ram-xmp", Cat::Memory, title.clone(), status, High, Bios);
    let modules = memory_modules(ctx);

    let manual_steps = || {
        vec![
            tr!("hardware.xmp.manualTaskManager"),
            tr!("hardware.xmp.manualCompare"),
            tr!("hardware.xmp.manualEnable"),
        ]
    };

    if modules.is_empty() {
        let mut steps = manual_steps();
        steps.push(ctx.enter_bios());
        steps.extend(ctx.by_vendor(tr_paths(XMP_PATHS)));
        return base(Unknown).summary(t!("hardware.xmp.unreadableSummary")).steps(steps);
    }

    let mem_type = modules.iter().map(|m| m.mem_type).find(|&t| t != 0).unwrap_or(0);
    let configured = modules
        .iter()
        .map(|m| if m.configured > 0 { m.configured } else { m.speed })
        .filter(|&s| s > 0)
        .min()
        .unwrap_or(0);
    let jedec = modules.iter().map(|m| m.speed).max().unwrap_or(0);
    let parsed = modules
        .iter()
        .filter_map(|m| rated_speed_from_part(&m.part_number, mem_type))
        .max();
    let target = parsed.unwrap_or(0).max(jedec);
    let ddr5 = mem_type == SMBIOS_DDR5;
    let profile = if ddr5 && ctx.amd() { "EXPO" } else { "XMP" };
    let part = modules
        .iter()
        .map(|m| m.part_number.trim())
        .find(|p| !p.is_empty() && !p.eq_ignore_ascii_case("unknown"))
        .unwrap_or("");

    if configured == 0 {
        return base(Unknown)
            .summary(t!("hardware.xmp.noSpeedSummary"))
            .steps(manual_steps());
    }

    let bios_steps = |target: Option<u32>| {
        let mut s = vec![ctx.enter_bios()];
        s.extend(ctx.by_vendor(tr_paths(XMP_PATHS)));
        if ctx.vendor == BoardVendor::Other {
            s.push(tr!("hardware.xmp.otherBrands"));
        }
        match target {
            Some(t) => s.push(tr!("hardware.xmp.selectProfileSpeed", speed = t)),
            None => s.push(tr!("hardware.xmp.selectProfile")),
        }
        s.push(ctx.save_exit());
        s.push(match target {
            Some(t) => tr!("hardware.xmp.verifySpeed", speed = t),
            None => tr!("hardware.xmp.verifyKit"),
        });
        if ctx.cpu == CpuVendor::Intel && !ctx.laptop {
            s.push(tr!("hardware.xmp.intelLocked"));
        }
        s
    };
    let mut warning = tr!("hardware.xmp.warning");
    if ctx.laptop {
        warning.push(' ');
        warning.push_str(&t!("hardware.xmp.warningLaptop"));
    }

    if (configured as f64) < target as f64 * 0.95 {
        return base(Improve)
            .current(format!("{configured} MT/s"))
            .recommended(format!("{target} MT/s"))
            .summary(t!("hardware.xmp.improveSummary", profile = profile))
            .steps(bios_steps(Some(target)))
            .warning(warning);
    }

    let jedec_default = match mem_type {
        SMBIOS_DDR5 => configured <= 4800,
        SMBIOS_DDR4 => configured <= 2666,
        SMBIOS_DDR3 => configured <= 1600,
        _ => false,
    };
    if parsed.is_none() && jedec_default {
        let code = if part.is_empty() {
            String::new()
        } else {
            format!(" ({part})")
        };
        let mut steps = vec![
            tr!("hardware.xmp.findKitSpeed", code = code),
            tr!("hardware.xmp.ifFaster", configured = configured),
        ];
        steps.extend(bios_steps(None));
        return base(Unknown)
            .current(format!("{configured} MT/s"))
            .recommended(t!("hardware.xmp.labelSpeed"))
            .summary(t!("hardware.xmp.defaultSummary", configured = configured))
            .steps(steps)
            .warning(warning);
    }

    let summary = if parsed.is_some() {
        t!("hardware.xmp.okRatedSummary", configured = configured)
    } else {
        t!("hardware.xmp.okSameSummary", configured = configured)
    };
    base(Fine).current(format!("{configured} MT/s")).summary(summary)
}

fn dual_channel(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.dualChannel.title");
    let base =
        |status, impact| HardwareCheck::new("ram-dual-channel", Cat::Memory, title.clone(), status, impact, Hardware);
    let modules = memory_modules(ctx);
    let n = modules.len();
    let slots = ctx.cim.and_then(|c| c.slots).filter(|&s| s as usize > n && s <= 16);
    let slot_info = slots
        .map(|s| format!(" ({})", t!("hardware.dualChannel.slots", used = n, total = s)))
        .unwrap_or_default();
    let verify = tr!("hardware.dualChannel.verify");

    let layout = analyze_channels(
        &modules
            .iter()
            .map(|m| (m.locator.as_str(), m.bank.as_str()))
            .collect::<Vec<_>>(),
    );
    match layout {
        ChannelLayout::Empty => base(Unknown, High)
            .summary(t!("hardware.dualChannel.emptySummary"))
            .steps(vec![tr!("hardware.dualChannel.slotsUsed"), verify]),
        ChannelLayout::Single => {
            let m = modules[0];
            let gb = m.capacity_mb / 1024;
            let speed = if m.speed > 0 {
                format!(" ({})", t!("hardware.dualChannel.speedOrFaster", speed = m.speed))
            } else {
                String::new()
            };
            let part = if m.part_number.trim().is_empty() {
                String::new()
            } else {
                format!(" ({})", m.part_number.trim())
            };
            let mut steps = vec![
                tr!("hardware.dualChannel.buySecond", gb = gb, speed = speed, part = part),
                tr!("hardware.dualChannel.install"),
                tr!("hardware.dualChannel.xmpStillOn"),
                verify,
            ];
            if ctx.laptop {
                steps.insert(0, tr!("hardware.dualChannel.laptopSlot"));
            }
            base(Improve, High)
                .current(t!("hardware.dualChannel.singleCurrent", gb = gb))
                .recommended(t!("hardware.dualChannel.singleRecommended", gb = gb))
                .summary(t!("hardware.dualChannel.singleSummary", slots = slot_info))
                .steps(steps)
        }
        ChannelLayout::SameChannel(ch) => {
            let locs: Vec<String> = modules.iter().map(|m| m.locator.trim().to_string()).collect();
            base(Improve, High)
                .current(t!("hardware.dualChannel.sameCurrent", count = n, channel = ch))
                .recommended(t!("hardware.dualChannel.sameRecommended"))
                .summary(t!(
                    "hardware.dualChannel.sameSummary",
                    count = n,
                    locations = locs.join(", ")
                ))
                .steps(vec![
                    tr!("hardware.dualChannel.powerOff"),
                    tr!("hardware.dualChannel.move"),
                    tr!("hardware.dualChannel.firstBoot"),
                    verify,
                ])
        }
        ChannelLayout::Multi(chs) => {
            let mode = match chs.len() {
                2 => "dual channel",
                3 => "triple channel",
                4 => "quad channel",
                _ => "multi channel",
            };
            base(Fine, High)
                .current(t!("hardware.dualChannel.multiCurrent", count = n, mode = mode))
                .summary(t!(
                    "hardware.dualChannel.multiSummary",
                    channels = chs.join(" + "),
                    slots = slot_info
                ))
        }
        ChannelLayout::Unknown => base(Unknown, Medium)
            .current(t!("hardware.dualChannel.unknownCurrent", count = n))
            .summary(t!("hardware.dualChannel.unknownSummary", count = n))
            .steps(vec![verify, tr!("hardware.dualChannel.unknownMove")]),
    }
}

// ---------------------------------------------------------------------------
// Placa de vídeo
// ---------------------------------------------------------------------------

const REBAR_PATHS: &str = "hardware.rebar.paths";

const CSM_PATHS: Paths = [
    "Boot > CSM (Compatibility Support Module) > Launch CSM = Disabled",
    "Settings > Advanced > Windows OS Configuration > BIOS UEFI/CSM Mode = UEFI",
    "Boot > CSM Support = Disabled",
    "Boot > CSM (Compatibility Support Module) > CSM = Disabled",
];

/// GPUs físicas (PCI), ignorando adaptadores virtuais/remotos e o "Vídeo Básico da Microsoft".
fn real_gpus<'a>(ctx: &Ctx<'a>) -> Vec<&'a GpuInfo> {
    ctx.cim
        .map(|c| {
            c.gpus
                .iter()
                .filter(|g| g.pnp.to_ascii_uppercase().starts_with("PCI\\"))
                .filter(|g| !g.name.to_ascii_lowercase().contains("microsoft basic"))
                .collect()
        })
        .unwrap_or_default()
}

fn primary_gpu<'a>(gpus: &[&'a GpuInfo]) -> Option<(&'a GpuInfo, GpuVendor)> {
    gpus.iter()
        .map(|g| (*g, gpu_vendor(&g.pnp)))
        .find(|(g, v)| is_discrete_gpu(&g.name, *v))
}

fn resizable_bar(ctx: &Ctx) -> HardwareCheck {
    let title = "Resizable BAR / Smart Access Memory";
    let gpus = real_gpus(ctx);
    let dgpu = primary_gpu(&gpus);
    let arc = dgpu.is_some_and(|(_, v)| v == GpuVendor::Intel);
    let impact = if arc { High } else { Medium };
    let base = |status| HardwareCheck::new("gpu-rebar", Cat::Gpu, title, status, impact, Bios);

    let what = t!("hardware.rebar.what");
    let enable_steps = |ctx: &Ctx| {
        let mut s = vec![ctx.enter_bios()];
        s.extend(ctx.by_vendor(tr_paths(REBAR_PATHS)));
        s.push(tr!("hardware.rebar.needsUefi"));
        s.extend(ctx.by_vendor(CSM_PATHS));
        s.push(tr!("hardware.readings.bootRecovery"));
        s.push(ctx.save_exit());
        s.push(tr!("hardware.rebar.verify"));
        s
    };

    // Sem nenhuma GPU lida (consulta falhou ou só o "Vídeo Básico da Microsoft", sem driver), não dá
    // para afirmar que o PC não tem placa dedicada.
    if ctx.cim.is_none() || gpus.is_empty() {
        return base(Unknown)
            .summary(t!("hardware.rebar.noGpuSummary", what = what))
            .steps(enable_steps(ctx));
    }
    let Some((gpu, vendor)) = dgpu else {
        return base(Fine)
            .current(t!("hardware.value.notApplicable"))
            .summary(t!("hardware.rebar.integratedSummary"));
    };
    let support = rebar_supported(&gpu.name, vendor);
    if support == Some(false) {
        return base(Fine)
            .current(t!("hardware.rebar.unsupported"))
            .summary(t!("hardware.rebar.unsupportedSummary", gpu = gpu.name));
    }
    if ctx.probe.firmware == Firmware::Legacy {
        return base(Improve)
            .current(t!("hardware.value.legacyUnavailable"))
            .recommended(t!("hardware.value.enabled"))
            .summary(t!("hardware.rebar.legacySummary", what = what))
            .steps(
                vec![tr!("hardware.uefi.convertFirst"), tr!("hardware.rebar.legacyThen")]
                    .into_iter()
                    .chain(enable_steps(ctx))
                    .collect(),
            );
    }

    // Os totais do nvidia-smi precisam pertencer à GPU que o relatório nomeia.
    let smi_gpus = ctx
        .probe
        .nvidia_smi
        .as_deref()
        .filter(|_| vendor == GpuVendor::Nvidia)
        .map(parse_nvidia_smi_memory)
        .unwrap_or_default();
    let multiple_nvidia = vendor == GpuVendor::Nvidia
        && (smi_gpus.len() > 1 || gpus.iter().filter(|g| gpu_vendor(&g.pnp) == GpuVendor::Nvidia).count() > 1);
    let smi_memory = if multiple_nvidia {
        // O domínio pode vir com 4 ou 8 dígitos, dependendo da versão do driver.
        let pci_bus_id = gpu.pci_bus_id.trim_start_matches('0');
        let mut matches = smi_gpus
            .iter()
            .filter(|(id, _)| !pci_bus_id.is_empty() && id.trim_start_matches('0').eq_ignore_ascii_case(pci_bus_id));
        matches
            .next()
            .filter(|_| matches.next().is_none())
            .and_then(|(_, memory)| *memory)
    } else {
        smi_gpus.first().and_then(|(_, memory)| *memory)
    };
    if let Some((fb, bar1)) = smi_memory {
        if bar1 > 512 || (fb > 0 && bar1 >= fb * 9 / 10) {
            return base(Fine).current(t!("hardware.rebar.onBar1", size = bar1)).summary(t!(
                "hardware.rebar.activeSummary",
                what = what,
                gpu = gpu.name
            ));
        }
        return base(Improve)
            .current(t!("hardware.rebar.offBar1", size = bar1))
            .recommended(t!("hardware.rebar.recommendedSize", size = fb))
            .summary(t!("hardware.rebar.offSummary", what = what, gpu = gpu.name))
            .steps(enable_steps(ctx))
            .warning(t!("hardware.rebar.offWarning"));
    }

    // Qualquer fabricante: uma faixa de memória ≥ 1 GiB alocada para a GPU indica BAR redimensionado.
    if !multiple_nvidia && gpu.max_range_mb >= 1024 {
        return base(Fine).current(t!("hardware.value.enabled")).summary(t!(
            "hardware.rebar.activeSummary",
            what = what,
            gpu = gpu.name
        ));
    }

    base(Unknown)
        .recommended(t!("hardware.value.enabled"))
        .summary(t!("hardware.rebar.unknownSummary", what = what, gpu = gpu.name))
        .steps(enable_steps(ctx))
}

fn gpu_drivers(ctx: &Ctx) -> Vec<HardwareCheck> {
    let gpus = real_gpus(ctx);
    if gpus.is_empty() {
        return vec![
            HardwareCheck::new(
                "gpu-driver",
                Cat::Gpu,
                t!("hardware.gpuDriver.title"),
                Unknown,
                Medium,
                Driver,
            )
            .summary(t!("hardware.gpuDriver.unreadableSummary"))
            .steps(vec![
                tr!("hardware.gpuDriver.genericNvidia"),
                tr!("hardware.gpuDriver.genericAmd"),
                tr!("hardware.gpuDriver.genericIntel"),
            ]),
        ];
    }
    let has_dgpu = primary_gpu(&gpus).is_some();
    gpus.iter()
        .enumerate()
        .map(|(i, gpu)| {
            let vendor = gpu_vendor(&gpu.pnp);
            let discrete = is_discrete_gpu(&gpu.name, vendor);
            let impact = if discrete || !has_dgpu { Medium } else { Low };
            let title = tr!("hardware.gpuDriver.titleFor", gpu = gpu.name);
            let base = |status| {
                HardwareCheck::new(
                    format!("gpu-driver-{i}"),
                    Cat::Gpu,
                    title.clone(),
                    status,
                    impact,
                    Driver,
                )
            };
            let update_steps = match vendor {
                GpuVendor::Nvidia => vec![
                    tr!("hardware.gpuDriver.nvidiaApp"),
                    tr!("hardware.gpuDriver.nvidiaInstall"),
                ],
                GpuVendor::Amd => vec![tr!("hardware.gpuDriver.amdApp"), tr!("hardware.gpuDriver.amdSite")],
                GpuVendor::Intel => vec![tr!("hardware.gpuDriver.intel")],
                GpuVendor::Other => vec![tr!("hardware.gpuDriver.other")],
            };
            let ddu = tr!("hardware.gpuDriver.ddu");

            let Some(date) = gpu.driver_date.as_deref().and_then(parse_wmi_date) else {
                return base(Unknown)
                    .current(if gpu.driver_version.is_empty() {
                        tr!("hardware.gpuDriver.unknownVersion")
                    } else {
                        gpu.driver_version.clone()
                    })
                    .summary(t!("hardware.gpuDriver.noDateSummary"))
                    .steps(update_steps);
            };
            let months = date.months_until(ctx.today);
            let version = match vendor {
                GpuVendor::Nvidia => nvidia_friendly_version(&gpu.driver_version),
                _ => None,
            };
            let current = match &version {
                Some(v) => format!("{v} · {}", date.fmt()),
                None => date.fmt(),
            };
            let age = fmt_age(months);
            if months > 6 {
                let mut steps = update_steps;
                steps.push(ddu);
                base(Improve)
                    .current(format!("{current} ({age})"))
                    .recommended(t!("hardware.gpuDriver.latest"))
                    .summary(t!(
                        "hardware.gpuDriver.oldSummary",
                        gpu = gpu.name,
                        date = date.fmt(),
                        age = age
                    ))
                    .steps(steps)
            } else {
                base(Fine)
                    .current(current)
                    .summary(t!("hardware.gpuDriver.okSummary", gpu = gpu.name, age = age))
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Monitor
// ---------------------------------------------------------------------------

fn output_name(output: Option<i32>) -> Option<&'static str> {
    match output? {
        0 => Some("VGA"),
        4 => Some("DVI"),
        5 => Some("HDMI"),
        10 => Some("DisplayPort"),
        _ => None,
    }
}

fn displays(ctx: &Ctx) -> Vec<HardwareCheck> {
    let Some(list) = ctx.probe.displays.as_ref().filter(|l| !l.is_empty()) else {
        return vec![
            HardwareCheck::new(
                "display-refresh",
                Cat::Display,
                t!("hardware.display.refreshTitle"),
                Unknown,
                High,
                Windows,
            )
            .summary(t!("hardware.display.unreadableSummary"))
            .steps(vec![
                tr!("hardware.display.openSettings"),
                tr!("hardware.display.chooseHighest"),
            ]),
        ];
    };
    let multi = list.len() > 1;
    let gpus = real_gpus(ctx);
    let dgpu = primary_gpu(&gpus).map(|(g, _)| g);

    let mut out = Vec::new();
    for (i, d) in list.iter().enumerate() {
        let duplicate = list.iter().filter(|other| other.name == d.name).count() > 1;
        out.push(display_refresh(i, d, multi, duplicate));
        // Monitor ligado no vídeo integrado (placa-mãe) com placa dedicada instalada: erro clássico.
        if let Some(dgpu) = dgpu {
            let adapter = d.adapter.to_ascii_lowercase();
            let on_igpu = !adapter.is_empty()
                && !adapter.contains(&dgpu.name.to_ascii_lowercase())
                && gpus
                    .iter()
                    .any(|g| g.name.eq_ignore_ascii_case(&d.adapter) && !is_discrete_gpu(&g.name, gpu_vendor(&g.pnp)));
            if on_igpu && !ctx.laptop && !d.internal {
                out.push(
                    HardwareCheck::new(
                        format!("display-igpu-{i}"),
                        Cat::Display,
                        t!("hardware.display.igpuTitle", name = d.name),
                        Improve,
                        High,
                        Hardware,
                    )
                    .current(t!("hardware.display.connectedTo", adapter = d.adapter))
                    .recommended(t!("hardware.display.connectedTo", adapter = dgpu.name))
                    .summary(t!("hardware.display.igpuSummary", gpu = dgpu.name))
                    .steps(vec![
                        tr!("hardware.display.igpuMoveCable"),
                        tr!("hardware.display.igpuDisable"),
                    ]),
                );
            }
        }
    }
    out
}

fn display_refresh(i: usize, d: &DisplayInfo, multi: bool, duplicate: bool) -> HardwareCheck {
    let title = if duplicate {
        tr!(
            "hardware.display.refreshTitleNumbered",
            name = d.name,
            number = d.number
        )
    } else if multi {
        tr!("hardware.display.refreshTitleFor", name = d.name)
    } else {
        tr!("hardware.display.refreshTitle")
    };
    let base = |status| {
        let mut check = HardwareCheck::new(
            format!("display-refresh-{i}"),
            Cat::Display,
            title.clone(),
            status,
            High,
            Windows,
        );
        check.refresh_actions.clone_from(&d.refresh_actions);
        check
    };
    let res = format!("{}×{}", d.width, d.height);
    let conn = output_name(d.output);
    let cable = match conn {
        Some("HDMI") => tr!("hardware.display.cableHdmi"),
        Some(c @ ("VGA" | "DVI")) => tr!("hardware.display.cableOld", connection = c),
        _ => tr!("hardware.display.cableGeneric"),
    };

    if d.max_hz > d.current_hz {
        let mut steps = vec![tr!("hardware.display.openSettings")];
        if multi {
            steps.push(tr!("hardware.display.selectMonitor", name = d.name));
        }
        steps.push(tr!("hardware.display.selectHz", hz = d.max_hz));
        steps.push(tr!("hardware.display.gameHz", hz = d.max_hz));
        steps.push(tr!("hardware.display.adaptiveSync"));
        steps.push(cable);
        return base(Improve)
            .current(format!("{} Hz", d.current_hz))
            .recommended(format!("{} Hz", d.max_hz))
            .summary(t!("hardware.display.improveSummary", name = d.name, resolution = res))
            .steps(steps);
    }

    let mut check = base(Fine).current(format!("{} Hz", d.current_hz)).summary(t!(
        "hardware.display.okSummary",
        name = d.name,
        resolution = res,
        hz = d.current_hz
    ));
    if d.current_hz <= 75 && !d.internal {
        check = check.steps(vec![
            tr!("hardware.display.lowHzHint"),
            cable,
            tr!("hardware.display.lowHzPlug"),
        ]);
    }
    check
}

// ---------------------------------------------------------------------------
// Segurança / anti-cheat
// ---------------------------------------------------------------------------

const SECURE_BOOT_PATHS: &str = "hardware.secureBoot.paths";
const TPM_PATHS_AMD: &str = "hardware.tpm.pathsAmd";
const TPM_PATHS_INTEL: &str = "hardware.tpm.pathsIntel";

fn secure_boot(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.secureBoot.title");
    let base = |status| HardwareCheck::new("security-secure-boot", Cat::Security, title.clone(), status, High, Bios);
    let req = t!("hardware.antiCheatReq");
    let why = if ctx.win11 {
        tr!("hardware.secureBoot.whyWin11", req = req)
    } else {
        tr!("hardware.secureBoot.whyWin10", req = req)
    };
    let verify = tr!("hardware.secureBoot.verify");
    let enable_steps = || {
        let mut s = vec![ctx.enter_bios()];
        s.push(tr!("hardware.secureBoot.needsUefi"));
        s.extend(ctx.by_vendor(CSM_PATHS));
        s.extend(ctx.by_vendor(tr_paths(SECURE_BOOT_PATHS)));
        s.push(ctx.save_exit());
        s.push(verify.clone());
        s
    };

    match (ctx.probe.secure_boot, ctx.probe.firmware) {
        (Some(true), _) => base(Fine).current(t!("hardware.value.enabled")).summary(why),
        (_, Firmware::Legacy) => base(Improve)
            .current(t!("hardware.value.legacyUnavailable"))
            .recommended(t!("hardware.value.enabled"))
            .summary(t!("hardware.secureBoot.legacySummary", why = why))
            .steps(
                std::iter::once(tr!("hardware.uefi.convertFirst"))
                    .chain(enable_steps())
                    .collect(),
            )
            .warning(t!("hardware.secureBoot.legacyWarning")),
        (Some(false), _) => base(Improve)
            .current(t!("hardware.value.disabled"))
            .recommended(t!("hardware.value.enabled"))
            .summary(why)
            .steps(enable_steps())
            .warning(t!("hardware.secureBoot.offWarning")),
        (None, _) => base(Unknown)
            .recommended(t!("hardware.value.enabled"))
            .summary(t!("hardware.cantReadState", why = why))
            .steps(
                std::iter::once(verify.clone())
                    .chain(std::iter::once(tr!("hardware.secureBoot.ifOff")))
                    .chain({
                        // Sem o último passo ("Confira..."), que já abre a lista.
                        let mut s = enable_steps();
                        s.pop();
                        s
                    })
                    .collect(),
            ),
    }
}

/// Só aparece com Linux/macOS instalado: Secure Boot ligado e dual boot convivem.
fn dual_boot(ctx: &Ctx) -> Option<HardwareCheck> {
    let os = ctx.probe.dual_boot.as_deref()?;
    let title = tr!("hardware.dualBoot.title");
    let base = |status| HardwareCheck::new("security-dual-boot", Cat::Security, title.clone(), status, Medium, Bios);
    let summary = tr!("hardware.dualBoot.summary", os = os);
    let steps = vec![
        tr!("hardware.dualBoot.enrollKey"),
        tr!("hardware.dualBoot.bootMenu"),
        tr!("hardware.dualBoot.clockFix"),
    ];
    Some(match ctx.probe.secure_boot {
        Some(true) => base(Fine)
            .current(t!("hardware.dualBoot.on"))
            .summary(summary)
            .steps(steps),
        Some(false) => base(Improve)
            .current(t!("hardware.dualBoot.off"))
            .recommended(t!("hardware.dualBoot.recommended"))
            .summary(t!("hardware.dualBoot.offSummary", summary = summary))
            .steps(steps)
            .warning(t!("hardware.dualBoot.offWarning")),
        None => base(Tip).summary(summary).steps(steps),
    })
}

fn tpm(ctx: &Ctx) -> HardwareCheck {
    let title = "TPM 2.0 (fTPM / Intel PTT)";
    let base = |status| HardwareCheck::new("security-tpm", Cat::Security, title, status, High, Bios);
    let why = tr!("hardware.tpm.why", req = t!("hardware.antiCheatReq"));
    let verify = tr!("hardware.tpm.verify");
    let paths = match ctx.cpu {
        CpuVendor::Amd => ctx.by_vendor(tr_paths(TPM_PATHS_AMD)),
        CpuVendor::Intel => ctx.by_vendor(tr_paths(TPM_PATHS_INTEL)),
        CpuVendor::Other => {
            let mut v = vec!["AMD:".to_string()];
            v.extend(ctx.by_vendor(tr_paths(TPM_PATHS_AMD)));
            v.push("Intel:".into());
            v.extend(ctx.by_vendor(tr_paths(TPM_PATHS_INTEL)));
            v
        }
    };
    let enable_steps = || {
        let mut s = vec![ctx.enter_bios()];
        s.extend(paths.clone());
        if ctx.vendor == BoardVendor::Other {
            s.push(tr!("hardware.tpm.otherBrands"));
        }
        s.push(ctx.save_exit());
        s.push(verify.clone());
        s
    };

    let Some(list) = ctx.cim.and_then(|c| c.tpm.as_ref()) else {
        return base(Unknown)
            .recommended(t!("hardware.tpm.active"))
            .summary(t!("hardware.tpm.unknownSummary", why = why))
            .steps(std::iter::once(verify.clone()).chain(enable_steps()).collect());
    };
    let dev = list.0.iter().find(|d| d.name.contains("2.0")).or(list.0.first());
    match dev {
        Some(d) if d.name.contains("2.0") && d.error == 0 => base(Fine).current(t!("hardware.tpm.active")).summary(why),
        Some(d) if d.name.contains("2.0") => base(Improve)
            .current(t!("hardware.tpm.errorCurrent", code = d.error))
            .recommended(t!("hardware.tpm.active"))
            .summary(t!("hardware.tpm.errorSummary", why = why))
            .steps(vec![
                tr!("hardware.tpm.errorDeviceManager"),
                tr!("hardware.tpm.errorUpdateBios"),
                verify,
            ]),
        Some(_) => base(Improve)
            .current("TPM 1.2")
            .recommended("TPM 2.0")
            .summary(t!("hardware.tpm.oldSummary", why = why))
            .steps(enable_steps())
            .warning(t!("hardware.tpm.oldWarning")),
        None => base(Improve)
            .current(t!("hardware.tpm.notDetected"))
            .recommended(t!("hardware.tpm.active"))
            .summary(t!("hardware.tpm.missingSummary", why = why))
            .steps(enable_steps())
            .warning(t!("hardware.tpm.missingWarning")),
    }
}

fn hvci(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.hvci.title");
    let base = |status| HardwareCheck::new("security-hvci", Cat::Security, title.clone(), status, High, Windows);
    let why = tr!("hardware.hvci.why", req = t!("hardware.hvciReq"));
    let verify = tr!("hardware.hvci.verify");
    let hypervisor = ctx.hypervisor() == Some(true);
    let mut enable_steps = Vec::new();
    if !ctx.probe.virt_firmware && !hypervisor {
        enable_steps.push(tr!("hardware.hvci.virtFirst"));
    }
    enable_steps.extend([
        tr!("hardware.hvci.openSecurity"),
        tr!("hardware.hvci.turnOn"),
        tr!("hardware.hvci.incompatibleDrivers"),
        tr!("hardware.hvci.restart"),
        verify.clone(),
    ]);
    let warning = tr!("hardware.hvci.warning");

    match (ctx.probe.hvci_running, ctx.probe.hvci_enabled) {
        (Some(true), true) => base(Fine).current(t!("hardware.value.enabledFem")).summary(why),
        (Some(true), false) => base(Improve)
            .current(t!("hardware.hvci.pendingOff"))
            .recommended(t!("hardware.value.enabledFem"))
            .summary(t!("hardware.hvci.pendingOffSummary", why = why))
            .steps(vec![
                tr!("hardware.hvci.openSecurity"),
                tr!("hardware.hvci.turnOnAgain"),
                verify,
            ])
            .warning(warning),
        (Some(false), true) => base(Improve)
            .current(t!("hardware.hvci.pendingOn"))
            .recommended(t!("hardware.value.enabledFem"))
            .summary(t!("hardware.hvci.pendingOnSummary", why = why))
            .steps(vec![tr!("hardware.hvci.restart"), verify]),
        (Some(false), false) => base(Improve)
            .current(t!("hardware.value.disabledFem"))
            .recommended(t!("hardware.value.enabledFem"))
            .summary(why)
            .steps(enable_steps)
            .warning(warning),
        (None, _) => base(Unknown)
            .recommended(t!("hardware.value.enabledFem"))
            .summary(t!("hardware.cantReadState", why = why))
            .steps(enable_steps)
            .warning(warning),
    }
}

fn uefi(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.uefi.title");
    let base = |status| HardwareCheck::new("security-uefi", Cat::Security, title.clone(), status, Medium, Bios);
    let why = tr!("hardware.uefi.why");
    match ctx.probe.firmware {
        Firmware::Uefi => base(Fine).current("UEFI").summary(why),
        Firmware::Legacy => base(Improve)
            .current("Legacy (BIOS/CSM)")
            .recommended("UEFI")
            .summary(t!("hardware.uefi.legacySummary", why = why))
            .steps(
                vec![
                    tr!("hardware.uefi.backup"),
                    tr!("hardware.uefi.validate"),
                    tr!("hardware.uefi.convert"),
                    ctx.enter_bios(),
                ]
                .into_iter()
                .chain(ctx.by_vendor(CSM_PATHS))
                .chain([ctx.save_exit(), tr!("hardware.uefi.verify")])
                .collect(),
            )
            .warning(t!("hardware.uefi.warning")),
        Firmware::Unknown => base(Unknown)
            .recommended("UEFI")
            .summary(why)
            .steps(vec![tr!("hardware.uefi.unknownStep")]),
    }
}

// ---------------------------------------------------------------------------
// Processador
// ---------------------------------------------------------------------------

const VIRT_PATHS_AMD: Paths = [
    "Advanced > CPU Configuration > SVM Mode = Enabled",
    "OC > Advanced CPU Configuration > SVM Mode = Enabled",
    "Tweaker > Advanced CPU Settings > SVM Mode = Enabled",
    "Advanced > CPU Configuration > SVM Mode = Enabled",
];

const VIRT_PATHS_INTEL: Paths = [
    "Advanced > CPU Configuration > Intel Virtualization Technology = Enabled",
    "OC > Advanced CPU Configuration > Intel Virtualization Tech = Enabled",
    "Tweaker > Advanced CPU Settings > Intel Virtualization Technology = Enabled",
    "Advanced > CPU Configuration > Intel Virtualization Technology = Enabled",
];

const CSTATE_PATHS: Paths = [
    "Advanced > AMD CBS > Global C-State Control = Auto",
    "OC > Advanced CPU Configuration > Global C-State Control = Auto",
    "Tweaker > Advanced CPU Settings > Global C-State Control = Auto",
    "Advanced > AMD CBS > Global C-State Control = Auto",
];

const PBO_PATHS: &str = "hardware.cpu.pboPaths";
const TURBO_PATHS: &str = "hardware.cpu.turboPaths";

fn virtualization(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.virt.title");
    let hypervisor = ctx.hypervisor() == Some(true);
    let enabled = ctx.probe.virt_firmware || hypervisor;
    let summary = tr!("hardware.virt.summary");
    if enabled {
        return HardwareCheck::new("cpu-virtualization", Cat::Cpu, title, Fine, NO_FPS, Bios)
            .current(t!("hardware.value.enabledFem"))
            .summary(summary);
    }
    let paths = if ctx.amd() { VIRT_PATHS_AMD } else { VIRT_PATHS_INTEL };
    let mut steps = vec![ctx.enter_bios()];
    steps.extend(ctx.by_vendor(paths));
    steps.push(ctx.save_exit());
    HardwareCheck::new("cpu-virtualization", Cat::Cpu, title, Tip, NO_FPS, Bios)
        .current(t!("hardware.value.disabledFem"))
        .summary(t!("hardware.virt.offSummary", summary = summary))
        .steps(steps)
}

fn cpu_tips(ctx: &Ctx) -> Vec<HardwareCheck> {
    let name = ctx.probe.cpu_name.to_ascii_uppercase();
    let mut out = Vec::new();

    if ctx.laptop {
        let mut c = HardwareCheck::new(
            "cpu-laptop-power",
            Cat::Cpu,
            t!("hardware.cpu.laptopTitle"),
            Tip,
            Medium,
            Windows,
        )
        .summary(t!("hardware.cpu.laptopSummary"))
        .steps(vec![
            tr!("hardware.cpu.laptopCharger"),
            tr!("hardware.cpu.laptopMode"),
            tr!("hardware.cpu.laptopMux"),
            tr!("hardware.cpu.laptopAirflow"),
        ]);
        if ctx.on_battery {
            c = c
                .current(t!("hardware.cpu.onBattery"))
                .recommended(t!("hardware.cpu.pluggedIn"));
        }
        out.push(c);
        return out;
    }

    match ctx.cpu {
        CpuVendor::Amd => {
            let x3d = name.contains("X3D");
            let mut steps = vec![ctx.enter_bios()];
            steps.extend(ctx.by_vendor(tr_paths(PBO_PATHS)));
            steps.push(tr!("hardware.cpu.pboEnable"));
            steps.push(tr!("hardware.cpu.pboCurve"));
            steps.push(ctx.save_exit());
            steps.push(tr!("hardware.cpu.pboTest"));
            let mut summary = tr!("hardware.cpu.pboSummary");
            if x3d {
                summary.push(' ');
                summary.push_str(&t!("hardware.cpu.pboX3d"));
            }
            out.push(
                HardwareCheck::new(
                    "cpu-amd-pbo",
                    Cat::Cpu,
                    "PBO + Curve Optimizer (Ryzen)",
                    Tip,
                    Medium,
                    Bios,
                )
                .summary(summary)
                .steps(steps)
                .warning(t!("hardware.cpu.pboWarning")),
            );

            let mut steps = vec![ctx.enter_bios()];
            steps.extend(ctx.by_vendor(CSTATE_PATHS));
            out.push(
                HardwareCheck::new(
                    "cpu-amd-cstates",
                    Cat::Cpu,
                    t!("hardware.cpu.cstatesTitle"),
                    Tip,
                    Low,
                    Bios,
                )
                .summary(t!("hardware.cpu.cstatesSummary"))
                .steps(steps),
            );
        }
        CpuVendor::Intel => {
            let raptor = is_intel_13_14_gen(&name);
            let mut steps = vec![ctx.enter_bios()];
            steps.extend(ctx.by_vendor(tr_paths(TURBO_PATHS)));
            steps.push(tr!("hardware.cpu.turboLimits"));
            steps.push(ctx.save_exit());
            steps.push(tr!("hardware.cpu.turboTest"));
            let warning = if raptor {
                t!("hardware.cpu.turboWarningRaptor")
            } else {
                t!("hardware.cpu.turboWarning")
            };
            out.push(
                HardwareCheck::new(
                    "cpu-intel-turbo",
                    Cat::Cpu,
                    t!("hardware.cpu.turboTitle"),
                    Tip,
                    Medium,
                    Bios,
                )
                .summary(t!("hardware.cpu.turboSummary"))
                .steps(steps)
                .warning(warning),
            );
        }
        CpuVendor::Other => {}
    }
    out
}

/// Core i3/i5/i7/i9 de 13ª ou 14ª geração (ex.: "i7-13700K", "i9-14900KF").
fn is_intel_13_14_gen(name_upper: &str) -> bool {
    name_upper.split_ascii_whitespace().any(|token| {
        let Some((family, sku)) = token.split_once('-') else {
            return false;
        };
        matches!(family, "I3" | "I5" | "I7" | "I9")
            && (sku.starts_with("13") || sku.starts_with("14"))
            && sku.get(..5).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            && matches!(sku.get(5..), Some("" | "F" | "K" | "KF" | "KS" | "T"))
    })
}

// ---------------------------------------------------------------------------
// BIOS
// ---------------------------------------------------------------------------

const BIOS_UPDATE_PATHS: &str = "hardware.biosAge.paths";
const FAN_PATHS: &str = "hardware.fans.paths";
const UNUSED_DEVICE_PATHS: &str = "hardware.unusedDevices.paths";

const FAST_BOOT_PATHS: Paths = [
    "Boot > Fast Boot = Enabled",
    "Settings > Advanced > Windows OS Configuration > MSI Fast Boot / Fast Boot = Enabled",
    "Boot > Fast Boot = Enabled",
    "Boot > Fast Boot = Fast",
];

fn bios_age(ctx: &Ctx) -> HardwareCheck {
    let title = tr!("hardware.biosAge.title");
    let base = |status| HardwareCheck::new("bios-age", Cat::Bios, title.clone(), status, Medium, Bios);
    let board = ctx.cim.and_then(|c| c.board.as_ref());
    let model = board.map(|b| b.product.trim()).filter(|p| !p.is_empty());
    let update_steps = || {
        let mut s = vec![match model {
            Some(model) => tr!("hardware.biosAge.noteModel", model = model),
            None => tr!("hardware.biosAge.noteModelUnknown"),
        }];
        s.extend(ctx.by_vendor(tr_paths(BIOS_UPDATE_PATHS)));
        if ctx.vendor == BoardVendor::Other {
            s.push(tr!("hardware.biosAge.otherBrands"));
        }
        s.push(tr!("hardware.biosAge.changelog"));
        s.push(tr!("hardware.biosAge.afterUpdate"));
        s
    };
    let warning = tr!("hardware.biosAge.warning");

    let Some(bios) = ctx.cim.and_then(|c| c.bios.as_ref()) else {
        return base(Unknown)
            .summary(t!("hardware.biosAge.unreadableSummary"))
            .steps(
                std::iter::once(tr!("hardware.biosAge.checkVersion"))
                    .chain(update_steps())
                    .collect(),
            )
            .warning(warning);
    };
    let version = bios.version.trim();
    let Some(date) = bios.date.as_deref().and_then(parse_wmi_date) else {
        return base(Unknown)
            .current(version)
            .summary(t!("hardware.biosAge.noDateSummary"))
            .steps(update_steps())
            .warning(warning);
    };
    let months = date.months_until(ctx.today);
    let current = format!("{version} · {}", date.fmt());
    let age = fmt_age(months);
    if months > 18 {
        base(Improve)
            .current(format!("{current} ({age})"))
            .recommended(t!("hardware.biosAge.latest"))
            .summary(t!("hardware.biosAge.oldSummary", date = date.fmt(), age = age))
            .steps(update_steps())
            .warning(warning)
    } else {
        base(Fine)
            .current(current)
            .summary(t!("hardware.biosAge.okSummary", age = age))
    }
}

fn bios_tips(ctx: &Ctx) -> Vec<HardwareCheck> {
    let mut out = Vec::new();

    // Ventoinhas/temperatura: vale para desktop e notebook (no notebook, via app do fabricante).
    let mut steps = vec![tr!("hardware.fans.measure")];
    if ctx.laptop {
        steps.push(tr!("hardware.fans.laptop"));
    } else {
        steps.push(ctx.enter_bios());
        steps.extend(ctx.by_vendor(tr_paths(FAN_PATHS)));
        steps.push(tr!("hardware.fans.curve"));
        steps.push(ctx.save_exit());
    }
    steps.push(tr!("hardware.fans.clean"));
    out.push(
        HardwareCheck::new(
            "bios-fan-curves",
            Cat::Bios,
            t!("hardware.fans.title"),
            Tip,
            Medium,
            Bios,
        )
        .summary(t!("hardware.fans.summary"))
        .steps(steps),
    );

    if ctx.laptop {
        return out;
    }

    let mut steps = vec![ctx.enter_bios()];
    steps.extend(ctx.by_vendor(FAST_BOOT_PATHS));
    steps.push(ctx.save_exit());
    out.push(
        HardwareCheck::new(
            "bios-fast-boot",
            Cat::Bios,
            t!("hardware.fastBoot.title"),
            Tip,
            NO_FPS,
            Bios,
        )
        .summary(t!("hardware.fastBoot.summary"))
        .steps(steps)
        .warning(t!("hardware.fastBoot.warning")),
    );

    let mut steps = vec![ctx.enter_bios()];
    steps.extend(ctx.by_vendor(tr_paths(UNUSED_DEVICE_PATHS)));
    steps.push(tr!("hardware.unusedDevices.disable"));
    steps.push(ctx.save_exit());
    steps.push(tr!("hardware.unusedDevices.rgb"));
    out.push(
        HardwareCheck::new(
            "bios-unused-devices",
            Cat::Bios,
            t!("hardware.unusedDevices.title"),
            Tip,
            NO_FPS,
            Bios,
        )
        .summary(t!("hardware.unusedDevices.summary"))
        .steps(steps)
        .warning(t!("hardware.unusedDevices.warning")),
    );
    out
}

// ---------------------------------------------------------------------------
// Armazenamento
// ---------------------------------------------------------------------------

fn storage(ctx: &Ctx) -> Vec<HardwareCheck> {
    let disk = ctx.cim.and_then(|c| c.disk.as_ref());
    let drive = disk.map(|d| d.drive.as_str()).filter(|d| !d.is_empty()).unwrap_or("C:");
    let mut out = Vec::new();

    // Tipo do disco do sistema
    let kind = HardwareCheck::new(
        "storage-system-ssd",
        Cat::Storage,
        t!("hardware.storage.ssdTitle"),
        Unknown,
        High,
        Hardware,
    );
    let model = disk.and_then(|d| d.model.clone()).filter(|m| !m.is_empty());
    let with_model = |s: &str| match &model {
        Some(m) => format!("{s} ({m})"),
        None => s.to_string(),
    };
    out.push(match disk.and_then(|d| d.media_type) {
        Some(3) => HardwareCheck {
            status: Improve,
            ..kind
        }
        .current(with_model(&t!("hardware.storage.hdd")))
        .recommended(t!("hardware.storage.nvmeSsd"))
        .summary(t!("hardware.storage.hddSummary", drive = drive))
        .steps(vec![
            tr!("hardware.storage.buySsd"),
            tr!("hardware.storage.clone"),
            tr!("hardware.storage.games"),
        ]),
        Some(4) | Some(5) => {
            let nvme = disk.and_then(|d| d.bus_type) == Some(17);
            HardwareCheck { status: Fine, ..kind }
                .current(if nvme {
                    with_model(&t!("hardware.storage.nvmeSsd"))
                } else {
                    with_model("SSD")
                })
                .summary(if nvme {
                    t!("hardware.storage.nvmeSummary", drive = drive)
                } else {
                    t!("hardware.storage.sataSummary", drive = drive)
                })
        }
        _ => kind
            .summary(t!("hardware.storage.unknownSummary", drive = drive))
            .steps(vec![
                tr!("hardware.storage.checkType"),
                tr!("hardware.storage.hddUpgrade"),
            ]),
    });

    // Espaço livre
    let free = HardwareCheck::new(
        "storage-free-space",
        Cat::Storage,
        t!("hardware.storage.freeTitle", drive = drive),
        Unknown,
        Medium,
        Windows,
    );
    out.push(match disk.filter(|d| d.size_bytes > 0) {
        Some(d) => {
            let pct = d.free_bytes as f64 * 100.0 / d.size_bytes as f64;
            let current = tr!(
                "hardware.storage.freeCurrent",
                pct = format!("{pct:.0}"),
                free = fmt_gb(d.free_bytes),
                total = fmt_gb(d.size_bytes)
            );
            if pct < 15.0 {
                HardwareCheck {
                    status: Improve,
                    ..free
                }
                .current(current)
                .recommended(t!("hardware.storage.freeRecommended"))
                .summary(t!("hardware.storage.freeLowSummary"))
                .steps(vec![
                    tr!("hardware.storage.freeCleanup"),
                    tr!("hardware.storage.freeUninstall"),
                    tr!("hardware.storage.freeMoveGames"),
                    tr!("hardware.storage.freeStorageSense"),
                ])
            } else {
                HardwareCheck { status: Fine, ..free }
                    .current(current)
                    .summary(t!("hardware.storage.freeOkSummary"))
            }
        }
        None => free
            .summary(t!("hardware.storage.freeUnreadableSummary"))
            .steps(vec![tr!("hardware.storage.freeExplorer")]),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::probe::{BiosInfo, BoardInfo, DiskInfo, SystemInfo, TpmDevice, TpmList};

    fn module(part: &str, speed: u32, configured: u32, bank: &str) -> MemModule {
        MemModule {
            part_number: part.into(),
            manufacturer: String::new(),
            speed,
            configured,
            mem_type: 26,
            locator: "DIMM 0".into(),
            bank: bank.into(),
            capacity_mb: 8192,
            configured_mv: 0,
        }
    }

    pub(super) fn probe(cim: Cim) -> Probe {
        Probe {
            cim: Some(cim),
            nvidia_smi: None,
            displays: Some(vec![DisplayInfo {
                name: "LG ULTRAGEAR".into(),
                width: 1920,
                height: 1080,
                current_hz: 60,
                max_hz: 144,
                number: 1,
                refresh_actions: Vec::new(),
                output: Some(10),
                internal: false,
                adapter: "NVIDIA GeForce RTX 3060".into(),
            }]),
            firmware: Firmware::Uefi,
            secure_boot: Some(false),
            windows_build: Some(26100),
            virt_firmware: false,
            cpu_name: "AMD Ryzen 5 5600X 6-Core Processor".into(),
            cpu_vendor: "AuthenticAMD".into(),
            dual_boot: None,
            hvci_running: Some(false),
            hvci_enabled: false,
        }
    }

    const TODAY: Date = Date {
        year: 2026,
        month: 12,
        day: 20,
    };

    fn find<'a>(r: &'a HardwareReport, id: &str) -> &'a HardwareCheck {
        r.checks
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("sem check {id}"))
    }

    fn nvidia_rebar_fixture() -> Probe {
        // As duas placas têm o mesmo modelo, mas aparecem em ordem inversa no nvidia-smi.
        let cim = serde_json::from_str(
            r#"{"Gpus":[
                {"Name":"NVIDIA GeForce RTX 3060","Pnp":"PCI\\VEN_10DE&DEV_2504\\A","PciBusId":"00000000:0A:00.0"},
                {"Name":"NVIDIA GeForce RTX 3060","Pnp":"PCI\\VEN_10DE&DEV_2504\\B","PciBusId":"00000000:01:00.0"}
            ]}"#,
        )
        .unwrap();
        let mut p = probe(cim);
        p.nvidia_smi = Some(
            "Attached GPUs : 2\nGPU 00000000:01:00.0\n    FB Memory Usage\n        Total : 8192 MiB\n    BAR1 Memory Usage\n        Total : 8192 MiB\nGPU 0000:0a:00.0\n    FB Memory Usage\n        Total : 12282 MiB\n    BAR1 Memory Usage\n        Total : 256 MiB\n"
                .into(),
        );
        p
    }

    #[test]
    fn rebar_nvidia_matches_reordered_cards_by_pci_address() {
        let report = build_report(&nvidia_rebar_fixture(), TODAY);
        let check = find(&report, "gpu-rebar");
        assert_eq!(check.status, Improve);
        assert_eq!(
            check.current.as_deref(),
            Some(&*t!("hardware.rebar.offBar1", size = 256))
        );
        assert_eq!(
            check.recommended.as_deref(),
            Some(&*t!("hardware.rebar.recommendedSize", size = 12282))
        );
    }

    #[test]
    fn rebar_nvidia_is_unknown_without_unique_match() {
        let mut p = nvidia_rebar_fixture();
        let smi = p.nvidia_smi.clone().unwrap();
        for output in [
            smi.replace("0000:0a:00.0", "00000001:0a:00.0"),
            smi.replace("00000000:01:00.0", "00000000:0A:00.0"),
            smi.replace("256 MiB", "N/A"),
            smi.split("\nGPU 0000:0a").next().unwrap().into(),
        ] {
            p.nvidia_smi = Some(output);
            let report = build_report(&p, TODAY);
            assert_eq!(find(&report, "gpu-rebar").status, Unknown);
        }
    }

    #[test]
    fn rebar_nvidia_single_card_still_works_with_or_without_integrated_gpu() {
        let mut p = nvidia_rebar_fixture();
        p.nvidia_smi = Some(p.nvidia_smi.unwrap().split("\nGPU 0000:0a").next().unwrap().into());
        p.cim.as_mut().unwrap().gpus = vec![GpuInfo {
            name: "NVIDIA GeForce RTX 3060".into(),
            pnp: r"PCI\VEN_10DE&DEV_2504".into(),
            ..Default::default()
        }];
        assert_eq!(find(&build_report(&p, TODAY), "gpu-rebar").status, Fine);

        p.cim.as_mut().unwrap().gpus.insert(
            0,
            GpuInfo {
                name: "Intel(R) UHD Graphics 770".into(),
                pnp: r"PCI\VEN_8086&DEV_4680".into(),
                ..Default::default()
            },
        );
        assert_eq!(find(&build_report(&p, TODAY), "gpu-rebar").status, Fine);
    }

    #[test]
    fn detects_problems() {
        let cim = Cim {
            mem: vec![module("CMK16GX4M2B3200C16", 2133, 2133, "P0 CHANNEL A")],
            slots: Some(4),
            bios: Some(BiosInfo {
                manufacturer: "American Megatrends Inc.".into(),
                version: "1205".into(),
                date: Some("2021-03-10".into()),
            }),
            board: Some(BoardInfo {
                manufacturer: "ASUSTeK COMPUTER INC.".into(),
                product: "TUF GAMING B550M-PLUS".into(),
            }),
            system: Some(SystemInfo {
                pc_type: 1,
                ..Default::default()
            }),
            battery: vec![],
            gpus: vec![GpuInfo {
                name: "NVIDIA GeForce RTX 3060".into(),
                pnp: "PCI\\VEN_10DE&DEV_2504".into(),
                driver_version: "31.0.15.5222".into(),
                driver_date: Some("2024-03-20".into()),
                max_range_mb: 256,
                ..Default::default()
            }],
            tpm: Some(TpmList(vec![])),
            disk: Some(DiskInfo {
                drive: "C:".into(),
                size_bytes: 1000,
                free_bytes: 50,
                media_type: Some(3),
                bus_type: Some(11),
                model: None,
            }),
            ..Default::default()
        };
        let r = build_report(&probe(cim), TODAY);

        assert_eq!(r.motherboard, "ASUS TUF GAMING B550M-PLUS");
        assert_eq!(r.bios, "American Megatrends 1205 (03/10/2021)");

        let xmp = find(&r, "ram-xmp");
        assert_eq!(xmp.status, Improve);
        assert_eq!(xmp.current.as_deref(), Some("2133 MT/s"));
        assert_eq!(xmp.recommended.as_deref(), Some("3200 MT/s"));
        assert!(xmp.steps.iter().any(|s| s.contains("Ai Overclock Tuner")));

        assert_eq!(find(&r, "ram-dual-channel").status, Improve);
        assert_eq!(find(&r, "display-refresh-0").status, Improve);
        assert_eq!(find(&r, "security-secure-boot").status, Improve);
        assert_eq!(find(&r, "security-tpm").status, Improve);
        assert_eq!(find(&r, "security-uefi").status, Fine);
        assert_eq!(find(&r, "bios-age").status, Improve);
        assert_eq!(find(&r, "gpu-driver-0").status, Improve);
        assert!(
            find(&r, "gpu-driver-0")
                .current
                .as_deref()
                .unwrap()
                .starts_with("552.22")
        );
        assert_eq!(find(&r, "gpu-rebar").status, Unknown);
        assert_eq!(find(&r, "storage-system-ssd").status, Improve);
        assert_eq!(find(&r, "storage-free-space").status, Improve);
        assert_eq!(find(&r, "cpu-virtualization").status, Tip);
        assert!(r.checks.iter().any(|c| c.id == "cpu-amd-pbo"));

        // Ordenação: todos os Improve antes dos demais.
        let first_non_improve = r.checks.iter().position(|c| c.status != Improve).unwrap();
        assert!(r.checks[first_non_improve..].iter().all(|c| c.status != Improve));
        // Textos nunca vazios.
        assert!(r.checks.iter().all(|c| !c.title.is_empty() && !c.summary.is_empty()));
        assert!(
            r.checks
                .iter()
                .filter(|c| c.status == Improve)
                .all(|c| !c.steps.is_empty())
        );
    }

    #[test]
    fn healthy_system() {
        let mut p = probe(Cim {
            mem: vec![
                module("F4-3600C16D-16GTZNC", 2133, 3600, "P0 CHANNEL A"),
                module("F4-3600C16D-16GTZNC", 2133, 3600, "P0 CHANNEL B"),
            ],
            tpm: Some(TpmList(vec![TpmDevice {
                name: "Trusted Platform Module 2.0".into(),
                error: 0,
            }])),
            ..Default::default()
        });
        p.secure_boot = Some(true);
        p.displays.as_mut().unwrap()[0].current_hz = 144;
        let r = build_report(&p, TODAY);
        assert_eq!(find(&r, "ram-xmp").status, Fine);
        assert_eq!(find(&r, "ram-dual-channel").status, Fine);
        assert_eq!(find(&r, "display-refresh-0").status, Fine);
        assert_eq!(find(&r, "security-secure-boot").status, Fine);
        assert_eq!(find(&r, "security-tpm").status, Fine);
        // Nenhuma GPU lida: não afirma "sem placa dedicada".
        assert_eq!(find(&r, "gpu-rebar").status, Unknown);
        // Só vídeo integrado: aí sim "Não se aplica".
        let mut integrated = p.clone();
        if let Some(cim) = integrated.cim.as_mut() {
            cim.gpus = vec![GpuInfo {
                name: "Intel(R) UHD Graphics 770".into(),
                pnp: "PCI\\VEN_8086&DEV_4680".into(),
                driver_version: "31.0.101.5186".into(),
                driver_date: Some("2024-01-10".into()),
                max_range_mb: 256,
                ..Default::default()
            }];
        }
        let report = build_report(&integrated, TODAY);
        let rebar = find(&report, "gpu-rebar");
        assert_eq!(rebar.status, Fine);
        assert_eq!(rebar.current.as_deref(), Some(&*t!("hardware.value.notApplicable")));

        p.dual_boot = Some("Ubuntu".into());
        let r = build_report(&p, TODAY);
        assert_eq!(find(&r, "security-dual-boot").status, Fine);
        p.secure_boot = Some(false);
        let r = build_report(&p, TODAY);
        assert_eq!(find(&r, "security-dual-boot").status, Improve);
        assert!(find(&r, "security-dual-boot").summary.starts_with("Ubuntu "));
    }

    #[test]
    fn everything_failed_is_unknown_not_panic() {
        let p = Probe {
            cim: None,
            nvidia_smi: None,
            displays: None,
            firmware: Firmware::Unknown,
            secure_boot: None,
            windows_build: None,
            virt_firmware: false,
            cpu_name: String::new(),
            cpu_vendor: String::new(),
            dual_boot: None,
            hvci_running: None,
            hvci_enabled: false,
        };
        let r = build_report(&p, TODAY);
        assert!(
            r.checks.iter().all(|c| c.id != "security-dual-boot"),
            "dica de dual boot sem Linux"
        );
        for id in [
            "ram-xmp",
            "ram-dual-channel",
            "gpu-rebar",
            "display-refresh",
            "security-secure-boot",
            "security-tpm",
            "security-hvci",
            "security-uefi",
            "bios-age",
            "gpu-driver",
            "storage-system-ssd",
            "storage-free-space",
        ] {
            assert_eq!(find(&r, id).status, Unknown, "{id}");
            assert!(!find(&r, id).steps.is_empty(), "{id} sem passos");
        }
    }

    #[test]
    fn hvci_states() {
        let mut p = probe(Cim::default());

        // Desligada, sem virtualização: Improve, com o passo da BIOS antes e a tela da Microsoft.
        let r = build_report(&p, TODAY);
        let c = find(&r, "security-hvci");
        assert_eq!((c.status, c.impact, c.location), (Improve, High, Windows));
        assert_eq!(c.current.as_deref(), Some(&*t!("hardware.value.disabledFem")));
        assert_eq!(c.steps[0], t!("hardware.hvci.virtFirst"));
        assert!(c.steps.iter().any(|s| s.contains("windowsdefender://coreisolation")));
        assert!(c.warning.is_some());
        assert!(c.summary.contains("(HVCI)"), "requisito de anti-cheat cita o HVCI");

        // Com virtualização ligada, o passo da BIOS some.
        p.virt_firmware = true;
        let r = build_report(&p, TODAY);
        assert_ne!(find(&r, "security-hvci").steps[0], t!("hardware.hvci.virtFirst"));

        // Ligada no registro, mas ainda não rodando: falta reiniciar.
        p.hvci_enabled = true;
        let r = build_report(&p, TODAY);
        let c = find(&r, "security-hvci");
        assert_eq!(c.status, Improve);
        assert_eq!(c.current.as_deref(), Some(&*t!("hardware.hvci.pendingOn")));
        assert_eq!(c.steps[0], t!("hardware.hvci.restart"));

        // Rodando.
        p.hvci_running = Some(true);
        let r = build_report(&p, TODAY);
        assert_eq!(find(&r, "security-hvci").status, Fine);
        assert_eq!(
            find(&r, "security-hvci").current.as_deref(),
            Some(&*t!("hardware.value.enabledFem"))
        );

        // Rodando, mas desligada no registro: some no próximo reinício.
        p.hvci_enabled = false;
        let r = build_report(&p, TODAY);
        let c = find(&r, "security-hvci");
        assert_eq!(c.status, Improve);
        assert_eq!(c.current.as_deref(), Some(&*t!("hardware.hvci.pendingOff")));
        assert_eq!(c.recommended.as_deref(), Some(&*t!("hardware.value.enabledFem")));
        assert!(c.steps.iter().any(|s| s.contains("windowsdefender://coreisolation")));
    }

    /// Dicas que não mudam o FPS levam `Impact::None` (selo "Sem efeito no FPS", não "Ganho baixo").
    #[test]
    fn tips_without_fps_effect_are_marked() {
        let mut p = probe(Cim::default());
        let r = build_report(&p, TODAY);
        for id in ["bios-fast-boot", "bios-unused-devices", "cpu-virtualization"] {
            assert_eq!(find(&r, id).impact, Impact::None, "{id}");
        }
        // Virtualização ligada: continua sem efeito no FPS.
        p.virt_firmware = true;
        assert_eq!(
            find(&build_report(&p, TODAY), "cpu-virtualization").impact,
            Impact::None
        );
        // Quem muda o FPS (mesmo pouco) continua com ganho.
        assert_eq!(find(&r, "cpu-amd-cstates").impact, Low);
        assert_eq!(find(&r, "bios-fan-curves").impact, Medium);
        // Só dicas/itens sem pendência usam o "sem efeito": nada "Pode melhorar" fica sem ganho.
        assert!(
            r.checks
                .iter()
                .filter(|c| c.impact == Impact::None)
                .all(|c| matches!(c.status, Tip | Fine))
        );
    }

    #[test]
    fn intel_gen_detection() {
        assert!(is_intel_13_14_gen("13TH GEN INTEL(R) CORE(TM) I7-13700K"));
        assert!(is_intel_13_14_gen("INTEL(R) CORE(TM) I9-14900KF"));
        assert!(!is_intel_13_14_gen("INTEL(R) CORE(TM) I5-12400F"));
        assert!(!is_intel_13_14_gen("INTEL(R) CORE(TM) I7-1365U"));
        assert!(!is_intel_13_14_gen("INTEL(R) CORE(TM) I9-14900HX"));
        assert!(!is_intel_13_14_gen("INTEL(R) CORE(TM) I9-13€"));
    }

    /// Todo texto do relatório vem traduzido: nenhuma chave `hardware.*` sem tradução (chaves dinâmicas
    /// dos caminhos de menu incluídas), em vários cenários (desktop AMD/Intel/outro, notebook, tudo falhando).
    #[test]
    fn every_text_is_translated() {
        for prefix in [
            XMP_PATHS,
            REBAR_PATHS,
            SECURE_BOOT_PATHS,
            TPM_PATHS_AMD,
            TPM_PATHS_INTEL,
            PBO_PATHS,
            TURBO_PATHS,
            BIOS_UPDATE_PATHS,
            FAN_PATHS,
            UNUSED_DEVICE_PATHS,
        ] {
            for path in tr_paths(prefix) {
                assert!(!path.starts_with("hardware."), "sem tradução: {path}");
            }
        }
        let assert_translated = |r: &HardwareReport| {
            for c in &r.checks {
                let texts = [
                    Some(&c.title),
                    Some(&c.summary),
                    c.current.as_ref(),
                    c.recommended.as_ref(),
                    c.warning.as_ref(),
                ];
                for text in texts.into_iter().flatten().chain(c.steps.iter()) {
                    assert!(!text.contains("hardware."), "{}: chave sem tradução em {text:?}", c.id);
                }
            }
        };
        let mut p = probe(Cim {
            mem: vec![module("CMK16GX4M2B3200C16", 2133, 2133, "P0 CHANNEL A")],
            slots: Some(4),
            ..Default::default()
        });
        assert_translated(&build_report(&p, TODAY));
        p.cpu_vendor = "GenuineIntel".into();
        p.firmware = Firmware::Legacy;
        assert_translated(&build_report(&p, TODAY));
        p.cpu_vendor = String::new();
        p.secure_boot = None;
        if let Some(cim) = p.cim.as_mut() {
            cim.battery = vec![1];
        }
        assert_translated(&build_report(&p, TODAY));
        p.cim = None;
        p.displays = None;
        assert_translated(&build_report(&p, TODAY));
    }

    #[test]
    fn translates_to_portuguese() {
        assert_eq!(t!("hardware.hvci.restart", locale = "pt-BR"), "Reinicie o PC.");
        assert_eq!(t!("hardware.value.notApplicable", locale = "pt-BR"), "Não se aplica");
        assert_eq!(
            t!("hardware.bios.yourBoard", locale = "pt-BR", vendor = "MSI", path = "x"),
            "Na sua placa (MSI): x"
        );
    }
}
