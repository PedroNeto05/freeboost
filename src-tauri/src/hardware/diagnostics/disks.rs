use serde::{Deserialize, Serialize};

// Storage management lets the provider resolve the counter for each physical disk. Never project
// SerialNumber, FriendlyName, ObjectId or UniqueId into the JSON returned to the app.
// The Storage module turns enum properties into localized text ("SSD", "Healthy") once it loads, so
// enums are read from CimInstanceProperties, which keeps the documented numbers.
const QUERY: &str = r"
function Read-Number($item, $name) { $item.CimInstanceProperties[$name].Value }
$rows = @()
$timer = [Diagnostics.Stopwatch]::StartNew()
try {
  $storage = 'root\Microsoft\Windows\Storage'
  $physical = @(Get-CimInstance -Namespace $storage -ClassName MSFT_PhysicalDisk -OperationTimeoutSec 3)
  foreach ($disk in $physical) {
    $r = $null
    if ($timer.Elapsed.TotalSeconds -lt 12) {
      try { $r = Get-StorageReliabilityCounter -PhysicalDisk $disk -ErrorAction Stop } catch {}
    }
    $rows += [pscustomobject]@{
      model = $disk.Model; media = Read-Number $disk 'MediaType'
      bus = Read-Number $disk 'BusType'; health = Read-Number $disk 'HealthStatus'
      temperature = $r.Temperature; wear = $r.Wear
      readErrorsTotal = $r.ReadErrorsTotal; writeErrorsTotal = $r.WriteErrorsTotal
      readErrorsUncorrected = $r.ReadErrorsUncorrected; writeErrorsUncorrected = $r.WriteErrorsUncorrected
    }
  }
} catch {}
if ($rows.Count -eq 0) {
  try {
    $rows = @(Get-CimInstance -Namespace $storage -ClassName MSFT_Disk -Property Model,BusType,HealthStatus -OperationTimeoutSec 3 |
      ForEach-Object { [pscustomobject]@{ model = $_.Model; bus = Read-Number $_ 'BusType'; health = Read-Number $_ 'HealthStatus' } })
  } catch {}
}
if ($rows.Count -eq 0) {
  $rows = @(Get-CimInstance -ClassName Win32_DiskDrive -Property Model -OperationTimeoutSec 3 |
    ForEach-Object { [pscustomobject]@{ model = $_.Model } })
}
ConvertTo-Json -InputObject $rows -Compress
";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDisk {
    model: Option<String>,
    media: Option<u16>,
    bus: Option<u16>,
    health: Option<u16>,
    temperature: Option<u8>,
    wear: Option<u8>,
    read_errors_total: Option<u64>,
    write_errors_total: Option<u64>,
    read_errors_uncorrected: Option<u64>,
    write_errors_uncorrected: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum DiskKind {
    Hdd,
    Ssd,
    Nvme,
    Scm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum DiskHealth {
    Healthy,
    Warning,
    Unhealthy,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiskReading {
    pub number: usize,
    pub model: Option<String>,
    pub kind: Option<DiskKind>,
    pub health: Option<DiskHealth>,
    pub temperature_c: Option<u8>,
    pub wear_percent: Option<u8>,
    pub read_errors_total: Option<u64>,
    pub write_errors_total: Option<u64>,
    pub read_errors_uncorrected: Option<u64>,
    pub write_errors_uncorrected: Option<u64>,
}

// MSFT_PhysicalDisk: BusType 17 = NVMe, MediaType 3/4/5 = HDD/SSD/SCM; HealthStatus 0/1/2 as below.
fn reading(number: usize, raw: RawDisk) -> DiskReading {
    let kind = match (raw.media, raw.bus) {
        (_, Some(17)) => Some(DiskKind::Nvme),
        (Some(3), _) => Some(DiskKind::Hdd),
        (Some(4), _) => Some(DiskKind::Ssd),
        (Some(5), _) => Some(DiskKind::Scm),
        _ => None,
    };
    let health = match raw.health {
        Some(0) => Some(DiskHealth::Healthy),
        Some(1) => Some(DiskHealth::Warning),
        Some(2) => Some(DiskHealth::Unhealthy),
        _ => None,
    };
    DiskReading {
        number,
        model: raw.model.filter(|model| !model.trim().is_empty()),
        kind,
        health,
        // Providers can return zero when there is no temperature sensor.
        temperature_c: raw.temperature.filter(|&value| (1..=127).contains(&value)),
        // Windows documents 100 as the estimated wear limit. 255 is not a meaningful value.
        wear_percent: raw.wear.filter(|&value| value != u8::MAX),
        read_errors_total: raw.read_errors_total,
        write_errors_total: raw.write_errors_total,
        read_errors_uncorrected: raw.read_errors_uncorrected,
        write_errors_uncorrected: raw.write_errors_uncorrected,
    }
}

pub(super) fn read() -> Vec<DiskReading> {
    crate::util::run_powershell_json::<RawDisk>(QUERY)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, raw)| reading(index + 1, raw))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: with adapted properties, Windows returned "SSD" and "Healthy", the JSON was rejected
    /// and no disk was shown.
    #[test]
    fn query_reads_enums_as_numbers_and_never_adapted_text() {
        for name in ["MediaType", "BusType", "HealthStatus"] {
            assert!(!QUERY.contains(&format!("$disk.{name}")), "{name}");
            assert!(!QUERY.contains(&format!("$_.{name}")), "{name}");
            assert!(QUERY.contains(&format!("Read-Number $disk '{name}'")), "{name}");
        }
        assert!(serde_json::from_str::<RawDisk>(r#"{"model":"SSD","media":"SSD"}"#).is_err());
        let raw = serde_json::from_str(r#"{"model":"SSD","media":4,"bus":11,"health":0}"#).unwrap();
        let row = reading(1, raw);
        assert_eq!((row.kind, row.health), (Some(DiskKind::Ssd), Some(DiskHealth::Healthy)));
    }
    #[test]
    fn unknown_values_and_serials_are_not_returned() {
        let raw =
            serde_json::from_str(r#"{"model":"SSD","health":5,"temperature":0,"wear":255,"serialNumber":"secret"}"#)
                .unwrap();
        let row = serde_json::to_value(reading(1, raw)).unwrap();
        assert!(row["kind"].is_null());
        assert!(row["health"].is_null());
        assert!(row["temperatureC"].is_null());
        assert!(row["wearPercent"].is_null());
        assert!(row["readErrorsUncorrected"].is_null());
        assert!(!row.to_string().contains("secret"));
    }
}
