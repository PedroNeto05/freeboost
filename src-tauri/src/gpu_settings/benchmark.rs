//! A read-only driver session owned by a single in-map benchmark round.
use std::sync::MutexGuard;

use crate::hardware::diagnostics::GpuReading;

use super::{DRIVER, amd, nvml, system};

enum Driver {
    Amd(amd::Session),
    Nvidia(nvml::Nvml),
}

pub(crate) struct Session {
    driver: Driver,
    adapter: system::Adapter,
    unique_vendor: bool,
    _lock: MutexGuard<'static, ()>,
}

impl Session {
    pub(crate) fn open(vendor: u32, device: u32, allowed: &dyn Fn() -> bool) -> Option<Self> {
        // A driver settings operation may be finishing. Don't delay the frame run waiting for it.
        let lock = DRIVER.try_lock().ok()?;
        if !allowed() {
            return None;
        }
        let adapters = system::adapters().ok()?;
        let unique_vendor = adapters.iter().filter(|a| a.vendor == vendor).count() == 1;
        let mut selected = adapters
            .into_iter()
            .filter(|a| a.vendor == vendor && a.device == device);
        let adapter = selected.next()?;
        if selected.next().is_some() || !allowed() {
            return None;
        }
        let driver = match vendor {
            0x1002 => Driver::Amd(amd::Session::open().ok()?),
            0x10de => Driver::Nvidia(nvml::Nvml::start().ok()?),
            _ => return None,
        };
        Some(Self {
            driver,
            adapter,
            unique_vendor,
            _lock: lock,
        })
    }

    pub(crate) fn sample(&self, allowed: &dyn Fn() -> bool) -> Option<(GpuReading, u64)> {
        if !allowed() {
            return None;
        }
        let mut rows = match &self.driver {
            Driver::Amd(api) => amd::telemetry::sample(api, allowed),
            Driver::Nvidia(api) => nvml::sample(api, allowed),
        }
        .ok()?;
        if self.unique_vendor && rows.len() == 1 {
            return Some((rows.pop()?, self.adapter.dedicated_bytes));
        }
        let mut matching = rows
            .into_iter()
            .filter(|gpu| gpu.name.eq_ignore_ascii_case(&self.adapter.name));
        let reading = matching.next()?;
        matching
            .next()
            .is_none()
            .then_some((reading, self.adapter.dedicated_bytes))
    }
}
