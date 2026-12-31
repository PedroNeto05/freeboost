//! Read-only subset of NVIDIA's public NVAPI DRS ABI (nvapi.h and nvapi_interface.h).
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{NonNull, null_mut};

use super::system::DriverLibrary;
use super::{Group, Reading, Scope, State, VendorReport};

#[cfg(target_pointer_width = "64")]
const DLL: &str = "nvapi64.dll";
#[cfg(target_pointer_width = "32")]
const DLL: &str = "nvapi.dll";

type Handle = NonNull<c_void>;
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;
type SessionCall = unsafe extern "C" fn(*mut c_void) -> i32;
type GetSetting = unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut SettingV1) -> i32;

const WIDE_LEN: usize = 2048; // NVAPI_UNICODE_STRING_MAX
const SETTING_NOT_FOUND: i32 = -160;
const EXECUTABLE_NOT_FOUND: i32 = -166;

const PROFILE_SETTINGS: &[(&str, u32)] = &[
    ("powerMode", 0x1057eb71),
    ("vsync", 0x00a879cf),
    ("maxFrameRate", 0x10835002),
    ("textureQuality", 0x00ce2691),
    ("threaded", 0x20c1221e),
];
const VRR_MODE: u32 = 0x1194f158;
const SHADER_CACHE_ENABLE: u32 = 0x00198fff;
const SHADER_CACHE_SIZE: u32 = 0x00ac8497;

#[repr(C)]
struct ApplicationV4 {
    version: u32,
    is_predefined: u32,
    app_name: [u16; WIDE_LEN],
    friendly_name: [u16; WIDE_LEN],
    launcher: [u16; WIDE_LEN],
    file_in_folder: [u16; WIDE_LEN],
    flags: u32,
    command_line: [u16; WIDE_LEN],
}

// The largest union member is NVDRS_BINARY_SETTING (u32 length plus 4096 bytes).
// NVDRS_SETTING_V1 uses #pragma pack(4). Only the DWORD member is read after checking setting_type.
#[repr(C)]
struct SettingV1 {
    version: u32,
    setting_name: [u16; WIDE_LEN],
    setting_id: u32,
    setting_type: u32,
    setting_location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u32; 1025],
    current: [u32; 1025],
}

const _: () = assert!(size_of::<ApplicationV4>() == 20492);
const _: () = assert!(size_of::<SettingV1>() == 12320);
const _: () = assert!(std::mem::offset_of!(SettingV1, current) == 8220);

fn status(result: i32) -> Result<(), State> {
    match result {
        0 => Ok(()),
        -2 => Err(State::MissingLibrary),
        -3 | -9 => Err(State::OldDriver), // No implementation / incompatible struct
        -6 => Err(State::Unsupported),    // No accessible NVIDIA device
        -104 | SETTING_NOT_FOUND | EXECUTABLE_NOT_FOUND => Err(State::Unsupported),
        _ => Err(State::ApiError),
    }
}

struct Api {
    query: Query,
    unload: Lifecycle,
}

impl Api {
    fn address(query: Query, id: u32) -> Result<NonNull<c_void>, State> {
        // SAFETY: query comes from the NVAPI export and only SDK interface IDs are passed.
        NonNull::new(unsafe { query(id) }.cast_mut()).ok_or(State::OldDriver)
    }

    fn start(dll: &DriverLibrary) -> Result<Self, State> {
        // SAFETY: the documented NVAPI C export resolves the two SDK lifecycle functions.
        unsafe {
            let query = std::mem::transmute::<super::system::Export, Query>(dll.symbol(c"nvapi_QueryInterface")?);
            let init = std::mem::transmute::<NonNull<c_void>, Lifecycle>(Self::address(query, 0x0150e828)?);
            let unload = std::mem::transmute::<NonNull<c_void>, Lifecycle>(Self::address(query, 0xd22bdd7e)?);
            status(init())?;
            Ok(Self { query, unload })
        }
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: the initialized API is still loaded and the session has been destroyed.
        unsafe { (self.unload)() };
    }
}

struct Session<'a> {
    handle: Handle,
    api: &'a Api,
    destroy: SessionCall,
    get: GetSetting,
}

impl<'a> Session<'a> {
    fn open(api: &'a Api) -> Result<Self, State> {
        // SAFETY: these public IDs select the declared DRS signatures. The handle is checked
        // before use, and the guard also destroys it if LoadSettings fails.
        unsafe {
            let create = std::mem::transmute::<NonNull<c_void>, unsafe extern "C" fn(*mut *mut c_void) -> i32>(
                Api::address(api.query, 0x0694d52e)?,
            );
            let destroy = std::mem::transmute::<NonNull<c_void>, SessionCall>(Api::address(api.query, 0xdad9cff8)?);
            let load = std::mem::transmute::<NonNull<c_void>, SessionCall>(Api::address(api.query, 0x375dbd6b)?);
            let get = std::mem::transmute::<NonNull<c_void>, GetSetting>(Api::address(api.query, 0x73bf8338)?);
            let mut raw = null_mut();
            status(create(&mut raw))?;
            let session = Self {
                handle: NonNull::new(raw).ok_or(State::ApiError)?,
                api,
                destroy,
                get,
            };
            status(load(session.handle.as_ptr()))?;
            Ok(session)
        }
    }

    fn global_profile(&self) -> Result<Handle, State> {
        let mut profile = null_mut();
        // SAFETY: this is DRS_GetCurrentGlobalProfile with a loaded session and a writable output.
        unsafe {
            let get = std::mem::transmute::<NonNull<c_void>, unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32>(
                Api::address(self.api.query, 0x617bff9f)?,
            );
            status(get(self.handle.as_ptr(), &mut profile))?;
        }
        NonNull::new(profile).ok_or(State::ApiError)
    }

    fn cs2_profile(&self) -> Result<Handle, State> {
        let mut name = [0; WIDE_LEN];
        for (slot, character) in name.iter_mut().zip("cs2.exe".encode_utf16()) {
            *slot = character;
        }
        let mut profile = null_mut();
        // SAFETY: all fields in the SDK struct are integers, so zero is a valid initial value.
        let mut application: ApplicationV4 = unsafe { std::mem::zeroed() };
        application.version = (4 << 16) | size_of::<ApplicationV4>() as u32;
        // SAFETY: the signature is DRS_FindApplicationByName. The session, UTF-16 buffer and
        // versioned output struct are valid for the duration of the call.
        unsafe {
            let find = std::mem::transmute::<
                NonNull<c_void>,
                unsafe extern "C" fn(*mut c_void, *mut u16, *mut *mut c_void, *mut ApplicationV4) -> i32,
            >(Api::address(self.api.query, 0xeee566b2)?);
            status(find(
                self.handle.as_ptr(),
                name.as_mut_ptr(),
                &mut profile,
                &mut application,
            ))?;
        }
        NonNull::new(profile).ok_or(State::ApiError)
    }

    fn setting(&self, profile: Handle, id: u32) -> Result<u32, State> {
        // SAFETY: all fields in this struct are integers and arrays of integers.
        let mut setting: SettingV1 = unsafe { std::mem::zeroed() };
        setting.version = (1 << 16) | size_of::<SettingV1>() as u32;
        // SAFETY: the profile belongs to the loaded session and the output uses the SDK's V1 layout.
        let result = unsafe { (self.get)(self.handle.as_ptr(), profile.as_ptr(), id, &mut setting) };
        status(result)?;
        decode_dword(&setting, id)
    }

    fn group(&self, profile: Handle, scope: Scope) -> Group {
        let mut readings: std::collections::BTreeMap<_, _> = PROFILE_SETTINGS
            .iter()
            .map(|&(key, id)| (key, Reading::from(self.setting(profile, id))))
            .collect();
        if scope == Scope::Global {
            readings.insert("gSyncMode", Reading::from(self.setting(profile, VRR_MODE)));
            let size = match self.setting(profile, SHADER_CACHE_ENABLE) {
                Ok(0) => Ok(0),
                Ok(1) => self.setting(profile, SHADER_CACHE_SIZE).and_then(|size| {
                    if size == 0 || size == u32::MAX {
                        Err(State::Unsupported)
                    } else {
                        Ok(size)
                    }
                }),
                Ok(_) => Err(State::Unsupported),
                Err(state) => Err(state),
            };
            readings.insert("shaderCache", Reading::from(size));
        }
        Group {
            scope,
            name: None,
            readings,
        }
    }
}

fn decode_dword(setting: &SettingV1, id: u32) -> Result<u32, State> {
    if setting.setting_type != 0 || setting.setting_id != id {
        return Err(State::Unsupported);
    }
    // GetSetting fills CurrentValue with the value at setting_location, including inheritance.
    Ok(setting.current[0])
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        // SAFETY: this live DRS session is owned by the guard and the API is still initialized.
        unsafe { (self.destroy)(self.handle.as_ptr()) };
    }
}

pub(super) fn read(report: &mut VendorReport) -> Result<(), State> {
    let dll = DriverLibrary::load(DLL)?;
    let api = Api::start(&dll)?;
    let session = Session::open(&api)?;
    let global = session.global_profile();
    if let Ok(profile) = global {
        report.groups.push(session.group(profile, Scope::Global));
    }
    match session.cs2_profile() {
        Ok(profile) => report.groups.push(session.group(profile, Scope::Cs2)),
        Err(state) => report.profile_state = Some(state),
    }
    global.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_matching_dword_and_respects_inherited_current_value() {
        // SAFETY: the ABI struct contains integers only.
        let mut setting: SettingV1 = unsafe { std::mem::zeroed() };
        setting.setting_id = 42;
        setting.setting_location = 1; // global profile
        setting.predefined[0] = 30;
        setting.current[0] = 144;
        assert_eq!(decode_dword(&setting, 42), Ok(144));
        assert_eq!(decode_dword(&setting, 43), Err(State::Unsupported));
        setting.setting_type = 2;
        assert_eq!(decode_dword(&setting, 42), Err(State::Unsupported));
    }
}
