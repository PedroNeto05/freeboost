use serde::Serialize;

use super::disks::{DiskHealth, DiskKind, DiskReading};
use super::{GpuReading, TraceReading, TraceState};

const GPU_EDGE_C: f64 = 85.0; // Estimate for reviewing cooling with games closed, not a hardware limit.
const GPU_HOTSPOT_C: f64 = 100.0; // Estimate. Hotspot limits vary by model.
const HDD_WARM_C: u8 = 60; // Estimate. See the disk manufacturer's operating range.
const SSD_WARM_C: u8 = 75; // Estimate. SSD/NVMe limits and sensor position vary.
const DISK_WEAR_PERCENT: u8 = 90; // Estimate for replacement planning. MSFT_StorageReliabilityCounter defines 100% as its estimated wear limit.
const UNCORRECTED_ERRORS: u64 = 1; // Estimate. Any reported uncorrected error merits reviewing backups.
const LONG_ROUTINE_US: f64 = 1000.0; // Estimate for flagging a pronounced DPC/ISR time in a short trace.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum Severity {
    Advisory,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    GpuTemperature,
    DiskHealth,
    DiskWear,
    DiskErrors,
    DiskTemperature,
    DriverTime,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Finding {
    kind: Kind,
    severity: Severity,
    subject: Option<String>,
    disk_number: Option<usize>,
}

pub(super) fn recommend(gpus: &[GpuReading], disks: &[DiskReading], trace: &TraceReading) -> Vec<Finding> {
    let mut findings = Vec::new();
    for gpu in gpus {
        if gpu.temperature_c.is_some_and(|value| value >= GPU_EDGE_C)
            || gpu.hotspot_c.is_some_and(|value| value >= GPU_HOTSPOT_C)
        {
            findings.push(Finding {
                kind: Kind::GpuTemperature,
                severity: Severity::Advisory,
                subject: Some(gpu.name.clone()),
                disk_number: None,
            });
        }
    }
    for disk in disks {
        let mut add = |kind, severity| {
            findings.push(Finding {
                kind,
                severity,
                subject: disk.model.clone(),
                disk_number: Some(disk.number),
            });
        };
        match disk.health {
            Some(DiskHealth::Unhealthy) => add(Kind::DiskHealth, Severity::Critical),
            Some(DiskHealth::Warning) => add(Kind::DiskHealth, Severity::Warning),
            _ => {}
        }
        if disk.wear_percent.is_some_and(|v| v >= DISK_WEAR_PERCENT) {
            add(Kind::DiskWear, Severity::Warning);
        }
        if [disk.read_errors_uncorrected, disk.write_errors_uncorrected]
            .into_iter()
            .flatten()
            .any(|count| count >= UNCORRECTED_ERRORS)
        {
            add(Kind::DiskErrors, Severity::Warning);
        }
        let warm = match disk.kind {
            Some(DiskKind::Hdd) => Some(HDD_WARM_C),
            Some(DiskKind::Ssd | DiskKind::Nvme) => Some(SSD_WARM_C),
            _ => None,
        };
        if disk
            .temperature_c
            .zip(warm)
            .is_some_and(|(value, limit)| value >= limit)
        {
            add(Kind::DiskTemperature, Severity::Advisory);
        }
    }
    if trace.state == TraceState::Measured && !trace.incomplete {
        for timing in trace.drivers.iter().filter(|timing| timing.max_us >= LONG_ROUTINE_US) {
            findings.push(Finding {
                kind: Kind::DriverTime,
                severity: Severity::Advisory,
                subject: Some(timing.driver.clone()),
                disk_number: None,
            });
        }
    }
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::diagnostics::etw::DriverTiming;

    fn disk() -> DiskReading {
        DiskReading {
            number: 1,
            model: None,
            kind: None,
            health: None,
            temperature_c: None,
            wear_percent: None,
            read_errors_total: None,
            write_errors_total: None,
            read_errors_uncorrected: None,
            write_errors_uncorrected: None,
        }
    }

    #[test]
    fn missing_or_below_threshold_measurements_do_not_make_findings() {
        let trace = TraceReading::skipped(TraceState::AdminRequired);
        assert!(recommend(&[GpuReading::default()], &[disk()], &trace).is_empty());
        let gpu = GpuReading {
            temperature_c: Some(GPU_EDGE_C - 0.1),
            hotspot_c: Some(GPU_HOTSPOT_C - 0.1),
            ..GpuReading::default()
        };
        let disk = DiskReading {
            temperature_c: Some(96), // Disk type is unknown.
            health: Some(DiskHealth::Healthy),
            wear_percent: Some(DISK_WEAR_PERCENT - 1),
            read_errors_total: Some(10), // Corrected or uncorrected is unknown.
            write_errors_uncorrected: Some(0),
            ..disk()
        };
        assert!(recommend(&[gpu], &[disk], &trace).is_empty());
    }

    #[test]
    fn applies_thresholds_and_sorts_by_severity() {
        let gpu = GpuReading {
            hotspot_c: Some(GPU_HOTSPOT_C),
            ..GpuReading::default()
        };
        let disk = DiskReading {
            kind: Some(DiskKind::Hdd),
            temperature_c: Some(HDD_WARM_C),
            health: Some(DiskHealth::Unhealthy),
            wear_percent: Some(DISK_WEAR_PERCENT),
            write_errors_uncorrected: Some(UNCORRECTED_ERRORS),
            ..disk()
        };
        let mut trace = TraceReading {
            state: TraceState::Measured,
            drivers: vec![
                DriverTiming {
                    driver: "slow.sys".into(),
                    max_us: LONG_ROUTINE_US,
                    total_us: LONG_ROUTINE_US,
                },
                DriverTiming {
                    driver: "other.sys".into(),
                    max_us: LONG_ROUTINE_US - 1.0,
                    total_us: 9000.0,
                },
            ],
            incomplete: false,
        };
        let rows = recommend(&[gpu], &[disk], &trace);
        let kinds: Vec<_> = rows.into_iter().map(|row| (row.kind, row.severity)).collect();
        assert_eq!(
            kinds,
            [
                (Kind::DiskHealth, Severity::Critical),
                (Kind::DiskWear, Severity::Warning),
                (Kind::DiskErrors, Severity::Warning),
                (Kind::GpuTemperature, Severity::Advisory),
                (Kind::DiskTemperature, Severity::Advisory),
                (Kind::DriverTime, Severity::Advisory),
            ]
        );
        trace.incomplete = true;
        assert!(recommend(&[], &[], &trace).is_empty());
    }
}
