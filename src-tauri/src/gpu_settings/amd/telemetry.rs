//! Read-only ADLX snapshot. Slots and output types are from ISystem.h and IPerformanceMonitoring.h
//! (ADLX SDK 58f816d). GetCurrentGPUMetrics requires no changes to tracking or sampling settings.
use crate::hardware::diagnostics::GpuReading;

use super::{Interface, NAME, Session, State};

const DISCRETE_GPU: i32 = 2; // ADLXDefines.h, GPUTYPE_DISCRETE
const CURRENT_GPU_METRICS: usize = 18;
const SUPPORTED_GPU_METRICS: usize = 21;

fn metrics(services: Interface, gpu: Interface, row: &mut GpuReading) -> Result<(), State> {
    let support = services.feature(gpu, SUPPORTED_GPU_METRICS)?;
    let values = services.feature(gpu, CURRENT_GPU_METRICS)?;
    let supported = |slot| support.0.get(slot, 0_u8).is_ok_and(|value| value != 0);
    let decimal = |support_slot, value_slot| {
        supported(support_slot)
            .then(|| values.0.get(value_slot, f64::NAN).ok())
            .flatten()
            .filter(|value| value.is_finite())
    };
    let integer = |support_slot, value_slot| {
        supported(support_slot)
            .then(|| values.0.get(value_slot, -1_i32).ok())
            .flatten()
            .and_then(|value| u32::try_from(value).ok())
    };
    row.usage_percent = decimal(3, 4).filter(|value| (0.0..=100.0).contains(value));
    row.clock_mhz = integer(4, 5);
    row.temperature_c = decimal(6, 7);
    row.hotspot_c = decimal(7, 8);
    row.power_w = decimal(9, 10).or_else(|| decimal(8, 9)).filter(|value| *value >= 0.0);
    row.fan_rpm = integer(10, 11);
    row.memory_used_bytes = integer(11, 12).map(|mib| u64::from(mib) * 1024 * 1024);
    Ok(())
}

pub(in crate::gpu_settings) fn read(allowed: &dyn Fn() -> bool) -> Result<Vec<GpuReading>, State> {
    let session = Session::open()?;
    sample(&session, allowed)
}

pub(in crate::gpu_settings) fn sample(session: &Session, allowed: &dyn Fn() -> bool) -> Result<Vec<GpuReading>, State> {
    let list = session.system.interface(1)?;
    let services = session.system.interface(9).ok();
    let mut readings = Vec::new();
    for index in 0..list.0.size()? {
        if !allowed() {
            break;
        }
        let Ok(gpu) = list.0.at(index) else { continue };
        let Some(name) = gpu.0.name(NAME) else { continue };
        let mut row = GpuReading {
            name,
            ..GpuReading::default()
        };
        if gpu.0.get(5, 0_i32) == Ok(DISCRETE_GPU)
            && let Some(services) = &services
        {
            let _ = metrics(services.0, gpu.0, &mut row);
        }
        readings.push(row);
    }
    Ok(readings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::NonNull;

    #[repr(C)]
    struct Fake<'a> {
        table: *const *const c_void,
        support: &'a *const *const c_void,
        values: &'a *const *const c_void,
    }

    unsafe extern "system" fn supported(this: *mut c_void, _: *mut c_void, output: *mut *mut c_void) -> i32 {
        // SAFETY: Interface dispatches with the Fake as pThis and a writable output.
        unsafe { *output = std::ptr::from_ref((*this.cast::<Fake<'_>>()).support).cast_mut().cast() };
        0
    }

    unsafe extern "system" fn current(this: *mut c_void, _: *mut c_void, output: *mut *mut c_void) -> i32 {
        // SAFETY: Interface dispatches with the Fake as pThis and a writable output.
        unsafe { *output = std::ptr::from_ref((*this.cast::<Fake<'_>>()).values).cast_mut().cast() };
        0
    }

    unsafe extern "system" fn release(_: *mut c_void) -> i32 {
        0
    }

    unsafe extern "system" fn yes(_: *mut c_void, output: *mut u8) -> i32 {
        unsafe { *output = 1 };
        0
    }

    unsafe extern "system" fn temp(_: *mut c_void, output: *mut f64) -> i32 {
        unsafe { *output = 53.5 };
        0
    }

    unsafe extern "system" fn fan(_: *mut c_void, output: *mut i32) -> i32 {
        unsafe { *output = 0 }; // A stopped fan is a real reading.
        0
    }

    #[test]
    fn dispatches_to_the_sdk_metric_slots_and_keeps_unsupported_values_missing() {
        let mut support = [std::ptr::null(); 13];
        support[1] = release as *const c_void;
        support[6] = yes as *const c_void;
        support[10] = yes as *const c_void;
        let mut values = [std::ptr::null(); 13];
        values[1] = release as *const c_void;
        values[7] = temp as *const c_void;
        values[11] = fan as *const c_void;
        let mut services = [std::ptr::null(); 23];
        services[18] = current as *const c_void;
        services[21] = supported as *const c_void;
        let mut fake = Fake {
            table: services.as_ptr(),
            support: &support.as_ptr(),
            values: &values.as_ptr(),
        };
        let service = Interface(NonNull::from(&mut fake).cast());
        let mut row = GpuReading::default();
        metrics(service, service, &mut row).unwrap();
        assert_eq!(row.temperature_c, Some(53.5));
        assert_eq!(row.fan_rpm, Some(0));
        assert_eq!(row.hotspot_c, None);
        assert_eq!(row.memory_used_bytes, None);
    }
}
