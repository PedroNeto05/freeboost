//! Coleta de dados (somente leitura): uma chamada PowerShell/CIM + leituras de registro e WinAPI.
//! Nada aqui altera o sistema. Cada fonte pode falhar isoladamente (vira `None`).

use std::path::PathBuf;

use serde::{Deserialize, Deserializer};

use super::bios_probe::{CIM_CPU, PcieLink, Processor, pcie_link};

use crate::util::from_wide_nul;
use crate::util::registry::{Hive, RegData, read_value};

/// Script único que junta todos os dados CIM. Sem aspas duplas (evita problemas de escape na linha
/// de comando); cada bloco tem seu próprio try/catch para uma falha não derrubar o resto.
const CIM_SCRIPT: &str = r#"
$inv = [Globalization.CultureInfo]::InvariantCulture
function D($v) { if ($v) { $v.ToUniversalTime().ToString('yyyy-MM-dd', $inv) } }
function S($v) { if ($null -eq $v) { '' } else { ([string]$v).Trim() } }
$r = [ordered]@{}
try { $r.Mem = @(Get-CimInstance Win32_PhysicalMemory | ForEach-Object { [pscustomobject]@{ PartNumber = S $_.PartNumber; Manufacturer = S $_.Manufacturer; Speed = [int]$_.Speed; Configured = [int]$_.ConfiguredClockSpeed; ConfiguredMv = [int]$_.ConfiguredVoltage; MemType = [int]$_.SMBIOSMemoryType; Locator = S $_.DeviceLocator; Bank = S $_.BankLabel; CapacityMb = [int64]($_.Capacity / 1MB) } }) } catch {}
try { $r.Slots = [int](Get-CimInstance Win32_PhysicalMemoryArray | Where-Object { $_.Use -eq 3 } | Measure-Object -Property MemoryDevices -Sum).Sum } catch {}
try { $b = Get-CimInstance Win32_BIOS | Select-Object -First 1; $r.Bios = [pscustomobject]@{ Manufacturer = S $b.Manufacturer; Version = S $b.SMBIOSBIOSVersion; Date = D $b.ReleaseDate } } catch {}
try { $bb = Get-CimInstance Win32_BaseBoard | Select-Object -First 1; $r.Board = [pscustomobject]@{ Manufacturer = S $bb.Manufacturer; Product = S $bb.Product } } catch {}
try { $cs = Get-CimInstance Win32_ComputerSystem; $r.System = [pscustomobject]@{ Manufacturer = S $cs.Manufacturer; Model = S $cs.Model; PcType = [int]$cs.PCSystemType; Hypervisor = [bool]$cs.HypervisorPresent } } catch {}
try { $r.Battery = @(Get-CimInstance Win32_Battery | ForEach-Object { [int]$_.BatteryStatus }) } catch {}
function PciBusId($pnp) {
  if ($pnp -notlike 'PCI\VEN_10DE&*') { return '' }
  try {
    $props = @{}
    Get-PnpDeviceProperty -InstanceId $pnp -KeyName 'DEVPKEY_Device_BusNumber','DEVPKEY_Device_Address' -ErrorAction Stop |
      ForEach-Object { $props[$_.KeyName] = $_.Data }
    $bus = $props['DEVPKEY_Device_BusNumber']
    $address = $props['DEVPKEY_Device_Address']
    if ($null -ne $bus -and $null -ne $address -and $bus -le 0xffffff -and
        ($address -shr 16) -le 31 -and ($address -band 0xffff) -le 7) {
      # BusNumber inclui o segmento acima dos 8 bits do barramento PCI.
      return ('{0:X8}:{1:X2}:{2:X2}.{3:X1}' -f ($bus -shr 8), ($bus -band 0xff), ($address -shr 16), ($address -band 7))
    }
  } catch {}
  return ''
}
try { $r.Gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object { $vc = $_; $max = 0; try { Get-CimAssociatedInstance -InputObject $vc -ResultClassName Win32_DeviceMemoryAddress | ForEach-Object { $sz = [math]::Floor(([double]$_.EndingAddress - [double]$_.StartingAddress + 1) / 1MB); if ($sz -gt $max) { $max = $sz } } } catch {}; [pscustomobject]@{ Name = S $vc.Name; Pnp = S $vc.PNPDeviceID; PciBusId = PciBusId $vc.PNPDeviceID; DriverVersion = S $vc.DriverVersion; DriverDate = D $vc.DriverDate; MaxRangeMb = [int64]$max } }) } catch {}
try { $r.Tpm = @(Get-CimInstance Win32_PnPEntity -Filter 'Name LIKE ''%Trusted Platform Module%''' | ForEach-Object { [pscustomobject]@{ Name = S $_.Name; Error = [int]$_.ConfigManagerErrorCode } }) } catch {}
try {
  $sd = $env:SystemDrive
  $ld = Get-CimInstance Win32_LogicalDisk -Filter ('DeviceID=''' + $sd + '''')
  $disk = [ordered]@{ Drive = $sd; SizeBytes = [int64]$ld.Size; FreeBytes = [int64]$ld.FreeSpace }
  try {
    $letter = $sd.TrimEnd(':')
    $part = Get-CimInstance -Namespace root\Microsoft\Windows\Storage -ClassName MSFT_Partition | Where-Object { (S $_.DriveLetter) -eq $letter } | Select-Object -First 1
    if ($part) {
      $pd = Get-CimInstance -Namespace root\Microsoft\Windows\Storage -ClassName MSFT_PhysicalDisk | Where-Object { (S $_.DeviceId) -eq (S $part.DiskNumber) } | Select-Object -First 1
      if ($pd) { $disk.MediaType = [int]$pd.MediaType; $disk.BusType = [int]$pd.BusType; $disk.Model = S $pd.FriendlyName }
    }
  } catch {}
  $r.Disk = [pscustomobject]$disk
} catch {}
"#;

/// Aceita objeto único ou array (o `ConvertTo-Json` às vezes "achata" arrays de 1 item).
fn one_or_many<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany<T> {
        Many(Vec<T>),
        One(T),
        Null(()),
    }
    Ok(match OneOrMany::<T>::deserialize(d)? {
        OneOrMany::Many(v) => v,
        OneOrMany::One(x) => vec![x],
        OneOrMany::Null(()) => Vec::new(),
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct MemModule {
    pub part_number: String,
    pub manufacturer: String,
    pub speed: u32,
    pub configured: u32,
    pub configured_mv: u32,
    pub mem_type: u32,
    pub locator: String,
    pub bank: String,
    pub capacity_mb: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BiosInfo {
    pub manufacturer: String,
    pub version: String,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct BoardInfo {
    pub manufacturer: String,
    pub product: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SystemInfo {
    pub manufacturer: String,
    pub model: String,
    /// 1 = desktop, 2 = notebook, 3 = workstation...
    pub pc_type: u32,
    pub hypervisor: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GpuInfo {
    pub name: String,
    pub pnp: String,
    pub pci_bus_id: String,
    /// Link PCIe lido das propriedades do dispositivo (preenchido depois do CIM).
    #[serde(skip)]
    pub link: PcieLink,
    pub driver_version: String,
    pub driver_date: Option<String>,
    /// Maior faixa de memória (MiB) alocada para a GPU — ≥ 1 GiB indica Resizable BAR ativo.
    pub max_range_mb: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TpmDevice {
    pub name: String,
    pub error: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct DiskInfo {
    pub drive: String,
    pub size_bytes: u64,
    pub free_bytes: u64,
    /// MSFT_PhysicalDisk.MediaType: 3 = HDD, 4 = SSD, 5 = SCM, 0 = não especificado.
    pub media_type: Option<u32>,
    /// MSFT_PhysicalDisk.BusType: 17 = NVMe, 11 = SATA, 7 = USB, 8 = RAID...
    pub bus_type: Option<u32>,
    pub model: Option<String>,
}

/// Saída do script CIM. Campos ausentes = aquela consulta falhou.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Cim {
    #[serde(deserialize_with = "one_or_many")]
    pub mem: Vec<MemModule>,
    pub slots: Option<u32>,
    pub bios: Option<BiosInfo>,
    pub board: Option<BoardInfo>,
    pub system: Option<SystemInfo>,
    #[serde(deserialize_with = "one_or_many")]
    pub battery: Vec<u32>,
    #[serde(deserialize_with = "one_or_many")]
    pub gpus: Vec<GpuInfo>,
    /// `None` = a consulta falhou; `Some(vec![])` = nenhum TPM encontrado.
    pub tpm: Option<TpmList>,
    pub disk: Option<DiskInfo>,
    #[serde(deserialize_with = "one_or_many")]
    pub processors: Vec<Processor>,
}

#[derive(Debug, Clone, Default)]
pub struct TpmList(pub Vec<TpmDevice>);

impl<'de> Deserialize<'de> for TpmList {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        one_or_many(d).map(TpmList)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Firmware {
    Uefi,
    Legacy,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct DisplayInfo {
    /// Nome amigável (EDID) ou "Monitor 1".
    pub name: String,
    pub number: usize,
    pub width: u32,
    pub height: u32,
    pub current_hz: u32,
    pub max_hz: u32,
    pub refresh_actions: Vec<super::refresh::RefreshAction>,
    /// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY` (5 = HDMI, 10 = DisplayPort, 4 = DVI, 0 = VGA...).
    pub output: Option<i32>,
    /// Tela embutida (notebook).
    pub internal: bool,
    /// Placa de vídeo à qual o monitor está ligado (ex.: "AMD Radeon RX 580 2048SP").
    pub adapter: String,
}

/// Tudo que o diagnóstico precisa. Cada campo pode ter falhado de forma independente.
#[derive(Debug, Clone)]
pub struct Probe {
    pub cim: Option<Cim>,
    /// Saída de `nvidia-smi -q -d MEMORY` (só existe com GPU NVIDIA).
    pub nvidia_smi: Option<String>,
    pub displays: Option<Vec<DisplayInfo>>,
    pub firmware: Firmware,
    /// `UEFISecureBootEnabled` do registro.
    pub secure_boot: Option<bool>,
    pub windows_build: Option<u32>,
    /// `IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED)`.
    pub virt_firmware: bool,
    /// Nome e fabricante do processador (registro).
    pub cpu_name: String,
    pub cpu_vendor: String,
    /// Linux/macOS instalado em outro disco ou partição (nome para exibir), se houver.
    pub dual_boot: Option<String>,
    /// Integridade de Memória (HVCI) rodando agora (`None` = não deu para ler).
    pub hvci_running: Option<bool>,
    /// HVCI ligado no registro (`Enabled=1`): passa a valer no próximo boot.
    pub hvci_enabled: bool,
}

/// Roda todas as coletas (PowerShell e nvidia-smi em paralelo). Bloqueante: chame em `spawn_blocking`.
pub fn collect() -> Probe {
    std::thread::scope(|s| {
        let cim = s.spawn(run_cim);
        let smi = s.spawn(run_nvidia_smi);
        let dual = s.spawn(|| crate::dualboot::get().utc_label());

        let displays = displays();
        let firmware = firmware_type();
        let secure_boot = match read_value(
            Hive::Hklm,
            r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
            "UEFISecureBootEnabled",
        ) {
            Ok(Some(RegData::Dword(v))) => Some(v == 1),
            _ => None,
        };
        let windows_build = match read_value(
            Hive::Hklm,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuild",
        ) {
            Ok(Some(RegData::Sz(v))) => v.trim().parse().ok(),
            _ => None,
        };
        let cpu_key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        let reg_str = |name: &str| match read_value(Hive::Hklm, cpu_key, name) {
            Ok(Some(RegData::Sz(v))) => v.trim().to_string(),
            _ => String::new(),
        };
        let cpu_name = reg_str("ProcessorNameString");
        let cpu_vendor = reg_str("VendorIdentifier");
        let virt_firmware = unsafe {
            use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};
            IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool()
        };

        Probe {
            cim: cim.join().ok().flatten(),
            nvidia_smi: smi.join().ok().flatten(),
            displays,
            firmware,
            secure_boot,
            windows_build,
            virt_firmware,
            cpu_name,
            cpu_vendor,
            dual_boot: dual.join().ok().flatten(),
            hvci_running: crate::anticheat::hvci_running(),
            hvci_enabled: crate::anticheat::hvci_enabled(),
        }
    })
}

fn run_cim() -> Option<Cim> {
    let script = format!("{CIM_SCRIPT}{CIM_CPU}\n$r | ConvertTo-Json -Compress -Depth 4");
    let out = crate::util::run_powershell(&script).ok()?;
    let json = out.trim();
    let start = json.find('{')?;
    let mut cim: Cim = serde_json::from_str(&json[start..]).ok()?;
    for gpu in &mut cim.gpus {
        gpu.link = pcie_link(&gpu.pnp);
    }
    Some(cim)
}

fn run_nvidia_smi() -> Option<String> {
    let exe = nvidia_smi_candidates().into_iter().find(|p| p.is_file())?;
    crate::util::run_cmd(exe.to_str()?, &["-q", "-d", "MEMORY"]).ok()
}

fn nvidia_smi_candidates() -> Vec<PathBuf> {
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let in_system = crate::util::system_directory().ok().map(|d| d.join("nvidia-smi.exe"));
    let in_program_files = PathBuf::from(program_files).join(r"NVIDIA Corporation\NVSMI\nvidia-smi.exe");
    in_system.into_iter().chain([in_program_files]).collect()
}

fn firmware_type() -> Firmware {
    use windows::Win32::System::SystemInformation::{
        FIRMWARE_TYPE, FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType,
    };
    let mut ty = FIRMWARE_TYPE::default();
    if unsafe { GetFirmwareType(&mut ty) }.is_err() {
        return Firmware::Unknown;
    }
    if ty == FirmwareTypeUefi {
        Firmware::Uefi
    } else if ty == FirmwareTypeBios {
        Firmware::Legacy
    } else {
        Firmware::Unknown
    }
}

fn wide_to_string(w: &[u16]) -> String {
    from_wide_nul(w).trim().to_string()
}

/// Caminhos ativos, identificados pelo mesmo nome GDI que o DXGI informa.
fn active_display_paths() -> Vec<(String, windows::Win32::Devices::Display::DISPLAYCONFIG_PATH_TARGET_INFO)> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
        QDC_ONLY_ACTIVE_PATHS,
    };

    let Ok((paths, _)) = super::refresh::win32::paths(QDC_ONLY_ACTIVE_PATHS) else {
        return Vec::new();
    };
    paths
        .into_iter()
        .filter_map(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            // SAFETY: só consulta; o cabeçalho informa o tipo e o tamanho do buffer.
            (unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } == 0)
                .then(|| (wide_to_string(&source.viewGdiDeviceName), path.targetInfo))
        })
        .collect()
}

/// Nome amigável (EDID) e tipo de conexão por dispositivo GDI.
fn display_config_names() -> std::collections::HashMap<String, (String, i32)> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    };

    active_display_paths()
        .into_iter()
        .filter_map(|(device, path)| {
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.adapterId;
            target.header.id = path.id;
            // SAFETY: o cabeçalho identifica o tipo e o tamanho do buffer de saída.
            (unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } == 0).then(|| {
                (
                    device,
                    (
                        wide_to_string(&target.monitorFriendlyDeviceName),
                        target.outputTechnology.0,
                    ),
                )
            })
        })
        .collect()
}

/// Modo preferido pelo monitor. Se a saída for clonada, o nome GDI não distingue os monitores.
pub(crate) fn preferred_display_size(device_name: &[u16]) -> Option<(u32, u32)> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE, DISPLAYCONFIG_ROTATION_ROTATE90,
        DISPLAYCONFIG_ROTATION_ROTATE270, DISPLAYCONFIG_TARGET_PREFERRED_MODE, DisplayConfigGetDeviceInfo,
    };

    let device_name = wide_to_string(device_name);
    let paths = active_display_paths();
    let mut targets = paths.iter().filter(|(name, _)| name.eq_ignore_ascii_case(&device_name));
    let (_, path) = targets.next()?;
    if targets.next().is_some() {
        return None;
    }

    let mut preferred = DISPLAYCONFIG_TARGET_PREFERRED_MODE::default();
    preferred.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE;
    preferred.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>() as u32;
    preferred.header.adapterId = path.adapterId;
    preferred.header.id = path.id;
    // SAFETY: o cabeçalho identifica o tipo e o tamanho do buffer de saída.
    if unsafe { DisplayConfigGetDeviceInfo(&mut preferred.header) } != 0
        || preferred.width == 0
        || preferred.height == 0
    {
        return None;
    }
    Some(
        if matches!(
            path.rotation,
            DISPLAYCONFIG_ROTATION_ROTATE90 | DISPLAYCONFIG_ROTATION_ROTATE270
        ) {
            (preferred.height, preferred.width)
        } else {
            (preferred.width, preferred.height)
        },
    )
}

/// Taxa de atualização atual do Windows no monitor `device_name` (para janela/sem borda).
/// `None` se clonado ou sem taxa confiável (nunca chuta 60).
pub(crate) fn current_display_refresh_hz(device_name: &[u16]) -> Option<f64> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    use windows::core::PCWSTR;

    let gdi = wide_to_string(device_name);
    if gdi.is_empty() {
        return None;
    }
    if let Ok((paths, timings)) = super::refresh::win32::paths(QDC_ONLY_ACTIVE_PATHS) {
        let mut matched = paths.iter().filter(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            // SAFETY: só consulta; o cabeçalho informa o tipo e o tamanho do buffer.
            let status = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
            status == 0 && wide_to_string(&source.viewGdiDeviceName).eq_ignore_ascii_case(&gdi)
        });
        if let Some(path) = matched.next() {
            if matched.next().is_some() {
                return None;
            }
            if let Some(timing) = timings.iter().find(|t| {
                t.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
                    && t.id == path.targetInfo.id
                    && t.adapterId == path.targetInfo.adapterId
            }) {
                // SAFETY: `infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET` seleciona `targetMode`.
                let freq = unsafe { timing.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq };
                if freq.Numerator > 0 && freq.Denominator > 0 {
                    let hz = f64::from(freq.Numerator) / f64::from(freq.Denominator);
                    if hz.is_finite() && (10.0..=2000.0).contains(&hz) {
                        return Some(hz);
                    }
                }
            }
        }
    }
    let wide: Vec<u16> = gdi.encode_utf16().chain([0]).collect();
    let mut cur = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `wide` termina em NUL e `cur` tem `dmSize` inicializado.
    if unsafe { EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut cur) }.as_bool() {
        let hz = f64::from(cur.dmDisplayFrequency);
        if (10.0..=2000.0).contains(&hz) {
            return Some(hz);
        }
    }
    None
}

/// Monitores ativos: taxa atual vs. a maior disponível na mesma resolução.
fn displays() -> Option<Vec<DisplayInfo>> {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW,
        ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplayDevicesW, EnumDisplaySettingsW,
    };
    use windows::core::PCWSTR;

    let names = display_config_names();
    let mut actions = super::refresh::actions();
    let mut out = Vec::new();
    unsafe {
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0).as_bool() {
                break;
            }
            idx += 1;
            let flags = dd.StateFlags.0;
            if flags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 == 0 || flags & DISPLAY_DEVICE_MIRRORING_DRIVER.0 != 0 {
                continue;
            }
            let device = PCWSTR(dd.DeviceName.as_ptr());
            let mut cur = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut cur).as_bool() {
                continue;
            }
            let (w, h, hz) = (cur.dmPelsWidth, cur.dmPelsHeight, cur.dmDisplayFrequency);
            let gdi = wide_to_string(&dd.DeviceName);
            let refresh_actions = actions.remove(&gdi);
            let mut max_hz = hz;
            let mut mode = 0u32;
            while refresh_actions.is_none() {
                let mut dm = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                if !EnumDisplaySettingsW(device, ENUM_DISPLAY_SETTINGS_MODE(mode), &mut dm).as_bool() {
                    break;
                }
                mode += 1;
                if dm.dmPelsWidth == w
                    && dm.dmPelsHeight == h
                    && dm.dmBitsPerPel == cur.dmBitsPerPel
                    && dm.Anonymous2.dmDisplayFlags == cur.Anonymous2.dmDisplayFlags
                    && dm.dmDisplayFrequency > hz.saturating_add(1)
                    && dm.dmDisplayFrequency > max_hz
                {
                    max_hz = dm.dmDisplayFrequency;
                }
                if mode > 10_000 {
                    break;
                }
            }

            let refresh_actions = refresh_actions.unwrap_or_default();
            if let Some(offer) = refresh_actions.iter().find(|offer| !offer.restore) {
                max_hz = offer.rate;
            }
            let number = gdi
                .strip_prefix(r"\\.\DISPLAY")
                .and_then(|n| n.parse().ok())
                .unwrap_or(out.len() + 1);
            let (friendly, output) = match names.get(&gdi) {
                Some((name, tech)) => (name.clone(), Some(*tech)),
                None => (String::new(), None),
            };
            // 6 = LVDS, 11 = DisplayPort embutido, 13 = UDI embutido, 0x80000000 = interno.
            let internal = matches!(output, Some(6 | 11 | 13 | i32::MIN));
            let name = if !friendly.is_empty() {
                friendly
            } else if internal {
                rust_i18n::t!("hardware.display.laptopScreen").into_owned()
            } else {
                rust_i18n::t!("hardware.display.numbered", number = number).into_owned()
            };
            out.push(DisplayInfo {
                name,
                number,
                width: w,
                height: h,
                current_hz: hz,
                max_hz,
                refresh_actions,
                output,
                internal,
                adapter: wide_to_string(&dd.DeviceString),
            });
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    /// Regressão: o `nvidia-smi.exe` do System32 era achado pela variável `SystemRoot`, que quem abre o app
    /// controla. Roda num processo filho para não mexer no ambiente dos outros testes.
    #[test]
    fn nvidia_smi_ignores_the_system_root_variable() {
        const CHILD: &str = "FREEBOOST_TEST_FAKE_SYSTEM_ROOT";
        if std::env::var_os(CHILD).is_some() {
            let candidates = super::nvidia_smi_candidates();
            assert!(!candidates.iter().any(|p| p.starts_with(r"Z:\fake")), "{candidates:?}");
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hardware::probe::tests::nvidia_smi_ignores_the_system_root_variable",
            ])
            .env(CHILD, "1")
            .env("SystemRoot", r"Z:\fake")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && stdout.contains("1 passed"), "{stdout}");
    }

    use super::*;

    #[test]
    fn parses_cim_json() {
        let json = r#"{"Mem":[{"PartNumber":"HKED4081CAA2F2HB1","Manufacturer":"Unknown","Speed":3200,"Configured":3200,"MemType":26,"Locator":"DIMM 0","Bank":"P0 CHANNEL A","CapacityMb":8192}],"Slots":2,"Bios":{"Manufacturer":"American Megatrends International, LLC.","Version":"2.J0","Date":"2026-11-16"},"Board":{"Manufacturer":"Micro-Star International Co., Ltd.","Product":"B550M-A PRO (MS-7C96)"},"System":{"Manufacturer":"MSI","Model":"MS-7C96","PcType":1,"Hypervisor":true},"Battery":[],"Gpus":{"Name":"AMD Radeon RX 580 2048SP","Pnp":"PCI\\VEN_1002","DriverVersion":"31.0.21925.1001","DriverDate":"2026-05-20","MaxRangeMb":2},"Tpm":[],"Disk":{"Drive":"C:","SizeBytes":479053475840,"FreeBytes":236583211008,"MediaType":4,"BusType":11,"Model":"KINGSTON SA400S37480G"}}"#;
        let cim: Cim = serde_json::from_str(json).unwrap();
        assert_eq!(cim.mem.len(), 1);
        assert_eq!(cim.mem[0].configured, 3200);
        assert_eq!(cim.gpus.len(), 1);
        assert_eq!(cim.slots, Some(2));
        assert!(cim.tpm.as_ref().unwrap().0.is_empty());
        assert_eq!(cim.disk.unwrap().media_type, Some(4));

        // Consulta que falhou (campo ausente) ≠ lista vazia.
        let cim: Cim = serde_json::from_str(r#"{"Battery":null}"#).unwrap();
        assert!(cim.tpm.is_none());
        assert!(cim.battery.is_empty());
    }

    /// Roda a coleta real nesta máquina (somente leitura). `cargo test hardware -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_probe() {
        let t = std::time::Instant::now();
        let p = collect();
        println!("{p:#?}\nprobe em {:?}", t.elapsed());
    }
}
