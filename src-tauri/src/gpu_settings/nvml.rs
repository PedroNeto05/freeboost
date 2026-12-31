//! NVML C ABI from the driver-installed nvml.dll (System32 only).
use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

use crate::hardware::diagnostics::GpuReading;

use super::State;
use super::system::DriverLibrary;

type Device = *mut c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

pub(super) struct Nvml {
    shutdown: Lifecycle,
    dll: DriverLibrary,
}

impl Nvml {
    pub(super) fn start() -> Result<Self, State> {
        let dll = DriverLibrary::load("nvml.dll")?;
        // SAFETY: both exports are documented NVML lifecycle functions.
        let (init, shutdown) = unsafe {
            (
                symbol::<Lifecycle>(&dll, c"nvmlInit_v2")?,
                symbol(&dll, c"nvmlShutdown")?,
            )
        };
        // SAFETY: the library remains loaded throughout initialization and shutdown.
        if unsafe { init() } != 0 {
            return Err(State::ApiError);
        }
        Ok(Self { shutdown, dll })
    }

    // SAFETY: the caller supplies an export with the signature (nvmlDevice_t, T*) -> nvmlReturn_t.
    unsafe fn value<T: Default>(&self, name: &CStr, device: Device) -> Option<T> {
        let mut value = T::default();
        let call: unsafe extern "C" fn(Device, *mut T) -> i32 = unsafe { symbol(&self.dll, name) }.ok()?;
        (unsafe { call(device, &mut value) } == 0).then_some(value)
    }

    // SAFETY: the caller supplies an export with the signature (nvmlDevice_t, enum, u32*) -> nvmlReturn_t.
    unsafe fn indexed(&self, name: &CStr, device: Device, index: i32) -> Option<u32> {
        let mut value = 0;
        let call: unsafe extern "C" fn(Device, i32, *mut u32) -> i32 = unsafe { symbol(&self.dll, name) }.ok()?;
        (unsafe { call(device, index, &mut value) } == 0).then_some(value)
    }

    fn temperature(&self, device: Device, sensor: i32) -> Option<f64> {
        #[repr(C)]
        struct Temperature {
            version: u32,
            sensor: i32,
            temperature: i32,
        }

        // NVML 13 has GetTemperatureV. Older drivers may report the die via GetTemperature.
        // Sensor 1 (GPU_MAX) only returns a value on hardware/drivers with a hotspot sensor.
        unsafe {
            if let Ok(call) =
                symbol::<unsafe extern "C" fn(Device, *mut Temperature) -> i32>(&self.dll, c"nvmlDeviceGetTemperatureV")
            {
                let mut value = Temperature {
                    version: (1 << 24) | size_of::<Temperature>() as u32,
                    sensor,
                    temperature: 0,
                };
                return (call(device, &mut value) == 0).then_some(f64::from(value.temperature));
            }
            self.indexed(c"nvmlDeviceGetTemperature", device, sensor).map(f64::from)
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: balances successful nvmlInit_v2 before unloading the library.
        unsafe { (self.shutdown)() };
    }
}

// SAFETY: use only with the declared C ABI of the named export.
unsafe fn symbol<T: Copy>(dll: &DriverLibrary, name: &CStr) -> Result<T, State> {
    let address = dll.symbol(name)?;
    assert_eq!(size_of::<T>(), size_of_val(&address));
    Ok(unsafe { std::mem::transmute_copy(&address) })
}

pub(super) fn read(allowed: &dyn Fn() -> bool) -> Result<Vec<GpuReading>, State> {
    let api = Nvml::start()?;
    sample(&api, allowed)
}

pub(super) fn sample(api: &Nvml, allowed: &dyn Fn() -> bool) -> Result<Vec<GpuReading>, State> {
    // SAFETY: ABI and enum values are from nvml.h. Every device and output comes from this library.
    unsafe {
        let count: unsafe extern "C" fn(*mut u32) -> i32 = symbol(&api.dll, c"nvmlDeviceGetCount_v2")?;
        let at: unsafe extern "C" fn(u32, *mut Device) -> i32 = symbol(&api.dll, c"nvmlDeviceGetHandleByIndex_v2")?;
        let name: unsafe extern "C" fn(Device, *mut c_char, u32) -> i32 = symbol(&api.dll, c"nvmlDeviceGetName")?;
        let mut size = 0;
        if count(&mut size) != 0 {
            return Err(State::ApiError);
        }
        let mut readings = Vec::new();
        for index in 0..size {
            if !allowed() {
                break;
            }
            let mut device = std::ptr::null_mut();
            if at(index, &mut device) != 0 || NonNull::new(device).is_none() {
                continue;
            }
            let mut label = [0_u8; 96]; // NVML_DEVICE_NAME_V2_BUFFER_SIZE
            if name(device, label.as_mut_ptr().cast(), label.len() as u32) != 0 {
                continue;
            }
            let Ok(label) = CStr::from_bytes_until_nul(&label) else {
                continue;
            };
            readings.push(GpuReading {
                name: label.to_string_lossy().into_owned(),
                temperature_c: api.temperature(device, 0), // NVML_TEMPERATURE_GPU
                hotspot_c: api.temperature(device, 1),     // NVML_TEMPERATURE_GPU_MAX
                power_w: api
                    .value::<u32>(c"nvmlDeviceGetPowerUsage", device)
                    .map(|mw| f64::from(mw) / 1000.0),
                usage_percent: api
                    .value::<Utilization>(c"nvmlDeviceGetUtilizationRates", device)
                    .filter(|usage| usage.gpu <= 100)
                    .map(|usage| f64::from(usage.gpu)),
                clock_mhz: api.indexed(c"nvmlDeviceGetClockInfo", device, 0), // NVML_CLOCK_GRAPHICS
                fan_percent: api.value(c"nvmlDeviceGetFanSpeed", device),
                memory_used_bytes: api
                    .value::<Memory>(c"nvmlDeviceGetMemoryInfo", device)
                    .map(|memory| memory.used),
                ..GpuReading::default()
            });
        }
        Ok(readings)
    }
}
