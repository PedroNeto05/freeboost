use sysinfo::{CpuRefreshKind, RefreshKind, System};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{PCWSTR, w};

use super::analysis::Reading;
use crate::gpu_settings::benchmark;

struct MemoryCounters {
    query: PDH_HQUERY,
    committed: Option<PDH_HCOUNTER>,
    page_reads: Option<PDH_HCOUNTER>,
}

impl MemoryCounters {
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: local real-time data source and writable handle/counter outputs.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |path| {
                let mut handle = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, path, 0, &mut handle) == 0).then_some(handle)
            };
            Some(Self {
                query,
                committed: add(w!(r"\Memory\Committed Bytes")),
                page_reads: add(w!(r"\Memory\Page Reads/sec")),
            })
        }
    }

    fn collect(&self, reading: &mut Reading, primed: bool) {
        // SAFETY: the handles belong to this live query. PDH_FMT_DOUBLE selects doubleValue.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return;
            }
            let get = |counter: Option<PDH_HCOUNTER>| {
                let mut value = PDH_FMT_COUNTERVALUE::default();
                if PdhGetFormattedCounterValue(counter?, PDH_FMT_DOUBLE, None, &mut value) != 0
                    || !matches!(value.CStatus, 0 | 1)
                {
                    return None;
                }
                let raw = value.Anonymous.doubleValue;
                (raw.is_finite() && raw >= 0.0).then_some(raw)
            };
            reading.committed = get(self.committed);
            if primed {
                reading.page_reads = get(self.page_reads);
            }
        }
    }
}

impl Drop for MemoryCounters {
    fn drop(&mut self) {
        // SAFETY: balances PdhOpenQueryW, including both owned counter handles.
        unsafe { PdhCloseQuery(self.query) };
    }
}

pub(super) struct Sampler {
    cpu: Option<System>,
    memory: Option<MemoryCounters>,
    gpu: Option<benchmark::Session>,
    primed: bool,
}

impl Sampler {
    pub(super) fn open(adapter: Option<(u32, u32)>, allowed: &dyn Fn() -> bool) -> Self {
        Self {
            // Refreshing only CPU usage never opens game/process handles.
            cpu: System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing().with_usage()))
                .ok(),
            memory: MemoryCounters::open(),
            gpu: adapter.and_then(|(vendor, device)| benchmark::Session::open(vendor, device, allowed)),
            primed: false,
        }
    }

    pub(super) fn sample(&mut self, allowed: &dyn Fn() -> bool) -> Reading {
        let mut reading = Reading::default();
        if self.primed
            && let Some(cpu) = &mut self.cpu
        {
            cpu.refresh_cpu_usage();
            if !cpu.cpus().is_empty() {
                reading.cpu_percent = Some(f64::from(cpu.global_cpu_usage()));
                reading.cpu_threads = cpu.cpus().iter().map(|core| f64::from(core.usage())).collect();
            }
        }
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: Windows writes the system-wide memory status into this initialized structure.
        if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
            reading.ram_free = Some(status.ullAvailPhys as f64);
        }
        if let Some(memory) = &self.memory {
            memory.collect(&mut reading, self.primed);
        }
        self.primed = true;
        if let Some((gpu, total)) = self.gpu.as_ref().and_then(|gpu| gpu.sample(allowed)) {
            reading.gpu_percent = gpu.usage_percent;
            reading.gpu_temperature = gpu.temperature_c;
            reading.gpu_hotspot = gpu.hotspot_c;
            reading.gpu_clock = gpu.clock_mhz.map(f64::from);
            reading.gpu_power = gpu.power_w;
            reading.vram_total_bytes = (total > 0).then_some(total as f64);
            reading.vram_used_bytes = gpu.memory_used_bytes.map(|used| used as f64);
            reading.vram_percent = reading
                .vram_used_bytes
                .zip(reading.vram_total_bytes)
                .map(|(used, total)| (100.0 * used / total).min(100.0));
        }
        reading
    }
}
