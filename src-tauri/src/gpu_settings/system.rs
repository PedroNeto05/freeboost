use std::ffi::CStr;
use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::{ERROR_MOD_NOT_FOUND, FreeLibrary, HMODULE};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, PCWSTR};

use super::{DriverSettingsReader, State, Vendor, VendorReport, amd, nvidia};

pub(super) struct WindowsReader;

pub(super) struct Adapter {
    pub vendor: u32,
    pub device: u32,
    pub dedicated_bytes: u64,
    pub name: String,
}

pub(super) fn adapters() -> Result<Vec<Adapter>, State> {
    // SAFETY: DXGI creates an owned COM interface. The windows crate releases the factory and adapters.
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().map_err(|_| State::ApiError)?;
        let mut adapters = Vec::new();
        for index in 0.. {
            let adapter = match factory.EnumAdapters1(index) {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => return Err(State::ApiError),
            };
            let description = adapter.GetDesc1().map_err(|_| State::ApiError)?;
            if description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                let name = crate::util::from_wide_nul(&description.Description);
                adapters.push(Adapter {
                    vendor: description.VendorId,
                    device: description.DeviceId,
                    dedicated_bytes: description.DedicatedVideoMemory as u64,
                    name,
                });
            }
        }
        Ok(adapters)
    }
}

impl DriverSettingsReader for WindowsReader {
    fn adapters(&self) -> Result<Vec<(u32, String)>, State> {
        Ok(adapters()?.into_iter().map(|a| (a.vendor, a.name)).collect())
    }

    fn read(&self, vendor: Vendor, report: &mut VendorReport) -> Result<(), State> {
        match vendor {
            Vendor::Amd => amd::read(report),
            Vendor::Nvidia => nvidia::read(report),
        }
    }
}

pub(super) type Export = unsafe extern "system" fn() -> isize;

pub(super) struct DriverLibrary(HMODULE);

impl DriverLibrary {
    pub(super) fn load(name: &str) -> Result<Self, State> {
        let path = crate::util::system_directory().map_err(|_| State::ApiError)?.join(name);
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the absolute system-directory path is NUL-terminated and lives through the call.
        // Dependency lookup is restricted to System32.
        unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map(Self)
            .map_err(|error| {
                if error.code() == ERROR_MOD_NOT_FOUND.to_hresult() {
                    State::MissingLibrary
                } else {
                    State::ApiError
                }
            })
    }

    pub(super) fn symbol(&self, name: &CStr) -> Result<Export, State> {
        // SAFETY: this handle is owned and the symbol name is NUL-terminated.
        unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr().cast())) }.ok_or(State::OldDriver)
    }
}

impl Drop for DriverLibrary {
    fn drop(&mut self) {
        // SAFETY: this is the owned reference from LoadLibraryExW, released exactly once.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}
