//! ADLX 1.0 C ABI. Slot numbers follow ISystem.h, I3DSettings.h, IDisplays.h
//! and IDisplaySettings.h. Writes are limited to the SETTERS table (docs/graphics-driver.md).
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{NonNull, null_mut};

use super::apply::{Driver, Gpu, Key, Values};
use super::system::DriverLibrary;
use super::{Group, Reading, Scope, State, VendorReport};

pub(super) mod telemetry;

#[cfg(target_pointer_width = "64")]
const DLL: &str = "amdadlx64.dll";
#[cfg(target_pointer_width = "32")]
const DLL: &str = "amdadlx32.dll";

type Terminate = unsafe extern "C" fn() -> i32;
type Release = unsafe extern "system" fn(*mut c_void) -> i32;

struct Runtime(Terminate);

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: initialization succeeded and all acquired ADLX interfaces have been released.
        unsafe { (self.0)() };
    }
}

#[derive(Clone, Copy)]
struct Interface(NonNull<c_void>);

struct OwnedInterface(Interface, Release);

impl Drop for OwnedInterface {
    fn drop(&mut self) {
        // SAFETY: this reference was acquired from ADLX, which is still initialized.
        unsafe { (self.1)(self.0.0.as_ptr()) };
    }
}

fn status(result: i32) -> Result<(), State> {
    match result {
        0 => Ok(()),
        5 => Err(State::OldDriver),        // ADLX_BAD_VER
        9 | 12 => Err(State::Unsupported), // ADLX_NOT_FOUND / ADLX_NOT_SUPPORTED
        _ => Err(State::ApiError),
    }
}

impl OwnedInterface {
    fn new(output: *mut c_void) -> Result<Self, State> {
        let interface = Interface(NonNull::new(output).ok_or(State::ApiError)?);
        // SAFETY: all owned interfaces inherit IADLXInterface, whose slot 1 is Release.
        let release = unsafe { std::mem::transmute::<NonNull<c_void>, Release>(interface.method(1)?) };
        Ok(Self(interface, release))
    }
}

impl Interface {
    fn method(self, slot: usize) -> Result<NonNull<c_void>, State> {
        // SAFETY: pointers originate from checked ADLX outputs. The first word is the vtable;
        // callers use only slots in the original public ABI for the specific returned interface.
        unsafe {
            let vtable = *self.0.cast::<*const *mut c_void>().as_ptr();
            if vtable.is_null() {
                return Err(State::ApiError);
            }
            NonNull::new(*vtable.add(slot)).ok_or(State::ApiError)
        }
    }

    fn get<T>(self, slot: usize, initial: T) -> Result<T, State> {
        let mut value = initial;
        // SAFETY: each caller selects a documented getter with this exact out-parameter ABI.
        unsafe {
            let get = std::mem::transmute::<NonNull<c_void>, unsafe extern "system" fn(*mut c_void, *mut T) -> i32>(
                self.method(slot)?,
            );
            status(get(self.0.as_ptr(), &mut value))?;
        }
        Ok(value)
    }

    fn interface(self, slot: usize) -> Result<OwnedInterface, State> {
        OwnedInterface::new(self.get(slot, null_mut::<c_void>())?)
    }

    fn at(self, index: u32) -> Result<OwnedInterface, State> {
        let mut output = null_mut();
        // SAFETY: slot 11 is the typed At method on both ADLX GPU and display lists.
        unsafe {
            let at = std::mem::transmute::<
                NonNull<c_void>,
                unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
            >(self.method(11)?);
            status(at(self.0.as_ptr(), index, &mut output))?;
        }
        OwnedInterface::new(output)
    }

    fn size(self) -> Result<u32, State> {
        // SAFETY: slot 3 on both list interfaces is Size and returns an unsigned 32-bit count.
        unsafe {
            let size =
                std::mem::transmute::<NonNull<c_void>, unsafe extern "system" fn(*mut c_void) -> u32>(self.method(3)?);
            Ok(size(self.0.as_ptr()))
        }
    }

    fn name(self, slot: usize) -> Option<String> {
        let name = self.get(slot, std::ptr::null::<c_char>()).ok()?;
        if name.is_null() {
            return None;
        }
        // SAFETY: Name returns a borrowed NUL-terminated string valid while its interface is alive.
        let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        (!name.is_empty()).then(|| name.into_owned())
    }

    fn feature(self, target: Interface, slot: usize) -> Result<OwnedInterface, State> {
        let mut output = null_mut();
        // SAFETY: the selected 3D and display service slots accept a target and return an owned interface.
        unsafe {
            let get = std::mem::transmute::<
                NonNull<c_void>,
                unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32,
            >(self.method(slot)?);
            status(get(self.0.as_ptr(), target.0.as_ptr(), &mut output))?;
        }
        OwnedInterface::new(output)
    }
}

enum ValueKind {
    Toggle,
    Mode(usize),
    FrameLimit,
}

use ValueKind::{FrameLimit, Mode, Toggle};

const GRAPHICS: &[(&str, usize, ValueKind)] = &[
    ("antiLag", 3, Toggle),
    ("chill", 4, Toggle),
    ("boost", 5, Toggle),
    ("sharpening", 6, Toggle),
    ("enhancedSync", 7, Toggle),
    ("waitForRefresh", 8, Mode(5)),
    ("frameRateTarget", 9, FrameLimit),
    ("antiAliasing", 10, Mode(4)),
    ("anisotropic", 12, Toggle),
    ("tessellation", 13, Mode(4)),
];
const DISPLAYS: &[(&str, usize, ValueKind)] = &[
    ("freeSync", 9, Toggle),
    ("gpuScaling", 11, Toggle),
    ("scalingMode", 12, Mode(4)),
    ("integerScaling", 13, Toggle),
];

fn read_feature(feature: Interface, kind: &ValueKind) -> Result<u32, State> {
    // All feature interfaces listed above have IsSupported at slot 3.
    if feature.get(3, 0_u8)? == 0 {
        return Err(State::Unsupported);
    }
    match kind {
        Toggle => feature.get(4, 0_u8).map(u32::from),
        Mode(slot) => feature.get(*slot, 0_u32),
        FrameLimit => {
            if feature.get(4, 0_u8)? == 0 {
                return Ok(0);
            }
            let fps = feature.get(6, 0_i32)?;
            u32::try_from(fps).ok().filter(|fps| *fps > 0).ok_or(State::ApiError)
        }
    }
}

fn read_groups(
    system: Interface,
    scope: Scope,
    features: &[(&'static str, usize, ValueKind)],
) -> Result<Vec<Group>, State> {
    let (services, list, name_slot) = match scope {
        Scope::Global => (system.interface(7)?, system.interface(1)?, 7),
        Scope::Display => {
            let services = system.interface(3)?;
            let displays = services.0.interface(4)?;
            (services, displays, 6)
        }
        Scope::Cs2 => return Err(State::Unsupported),
    };
    (0..list.0.size()?)
        .map(|index| {
            let target = list.0.at(index)?;
            let readings = features
                .iter()
                .map(|&(id, slot, ref kind)| {
                    let reading = services
                        .0
                        .feature(target.0, slot)
                        .and_then(|feature| read_feature(feature.0, kind));
                    (id, Reading::from(reading))
                })
                .collect();
            Ok(Group {
                scope,
                name: target.0.name(name_slot),
                readings,
            })
        })
        .collect()
}

/// An initialized ADLX runtime. Field order matters: terminate before unloading the library.
pub(super) struct Session {
    system: Interface,
    _runtime: Runtime,
    _dll: DriverLibrary,
}

impl Session {
    pub(super) fn open() -> Result<Self, State> {
        let dll = DriverLibrary::load(DLL)?;
        let mut version = 0;
        let mut system = null_mut();
        // SAFETY: these exports and C signatures are defined in ADLX.h. The driver receives valid
        // out-parameters, and the runtime guard terminates before the library is unloaded.
        let runtime = unsafe {
            let query = std::mem::transmute::<super::system::Export, unsafe extern "C" fn(*mut u64) -> i32>(
                dll.symbol(c"ADLXQueryFullVersion")?,
            );
            let init = std::mem::transmute::<super::system::Export, unsafe extern "C" fn(u64, *mut *mut c_void) -> i32>(
                dll.symbol(c"ADLXInitialize")?,
            );
            let terminate = std::mem::transmute::<super::system::Export, Terminate>(dll.symbol(c"ADLXTerminate")?);
            status(query(&mut version))?;
            if version == 0 {
                return Err(State::OldDriver);
            }
            status(init(version, &mut system))?;
            Runtime(terminate)
        };
        // The system interface is a singleton owned by the runtime, with no Release slot.
        let system = Interface(NonNull::new(system).ok_or(State::ApiError)?);
        Ok(Self {
            system,
            _runtime: runtime,
            _dll: dll,
        })
    }

    fn target(&self, id: &str) -> Result<OwnedInterface, State> {
        let list = self.system.interface(1)?;
        for index in 0..list.0.size()? {
            let target = list.0.at(index)?;
            if target.0.name(PNP_STRING).as_deref() == Some(id) {
                return Ok(target);
            }
        }
        Err(State::Unsupported)
    }
}

/// IADLXGPU slots.
const NAME: usize = 7;
const PNP_STRING: usize = 9;

/// Getter for each backed-up value: service slot, value getter slot.
const GETTERS: &[(Key, usize, usize)] = &[
    (Key::AntiLag, 3, 4),
    (Key::Chill, 4, 4),
    (Key::ChillMin, 4, 6),
    (Key::ChillMax, 4, 7),
    (Key::Boost, 5, 4),
    (Key::Sharpening, 6, 4),
    (Key::Sharpness, 6, 6),
    (Key::EnhancedSync, 7, 4),
    (Key::WaitForRefresh, 8, 5),
    (Key::FrameRateTarget, 9, 4),
    (Key::FrameRateTargetFps, 9, 6),
];

/// The only writes FreeBoost can make: service slot, setter slot.
pub(super) const SETTERS: &[(Key, usize, usize)] = &[
    (Key::AntiLag, 3, 5),
    (Key::Chill, 4, 8),
    (Key::ChillMin, 4, 9),
    (Key::ChillMax, 4, 10),
    (Key::Boost, 5, 7),
    (Key::Sharpening, 6, 7),
    (Key::Sharpness, 6, 8),
    (Key::EnhancedSync, 7, 5),
    (Key::FrameRateTarget, 9, 7),
    (Key::FrameRateTargetFps, 9, 8),
];

impl Driver for Session {
    fn gpus(&self) -> Result<Vec<Gpu>, State> {
        let list = self.system.interface(1)?;
        (0..list.0.size()?)
            .map(|index| {
                let target = list.0.at(index)?;
                Ok(Gpu {
                    id: target.0.name(PNP_STRING).ok_or(State::ApiError)?,
                    name: target.0.name(NAME).unwrap_or_else(|| "AMD Radeon".into()),
                })
            })
            .collect()
    }

    fn read(&self, id: &str) -> Result<Values, State> {
        let target = self.target(id)?;
        let services = self.system.interface(7)?;
        let mut values = Values::new();
        for &(key, service, getter) in GETTERS {
            let feature = match services.0.feature(target.0, service) {
                Ok(feature) => feature,
                Err(State::Unsupported) => continue,
                Err(state) => return Err(state),
            };
            if feature.0.get(3, 0_u8)? == 0 {
                continue;
            }
            if key.is_switch() {
                values.insert(key, i32::from(feature.0.get(getter, 0_u8)? != 0));
            } else if let Ok(value) = feature.0.get(getter, 0_i32) {
                // Some values can't be read while their feature is off.
                values.insert(key, value);
            }
        }
        Ok(values)
    }

    fn write(&self, id: &str, key: Key, value: i32) -> Result<(), State> {
        let &(_, service, setter) = SETTERS
            .iter()
            .find(|(setting, ..)| *setting == key)
            .ok_or(State::Unsupported)?;
        let target = self.target(id)?;
        let services = self.system.interface(7)?;
        let feature = services.0.feature(target.0, service)?;
        if feature.0.get(3, 0_u8)? == 0 {
            return Err(State::Unsupported);
        }
        let method = feature.0.method(setter)?;
        let this = feature.0.0.as_ptr();
        // SAFETY: SETTERS pairs each switch with a SetEnabled(adlx_bool) slot and each value with a
        // setter taking adlx_int, on the interface returned by that service slot.
        let result = unsafe {
            if key.is_switch() {
                let set =
                    std::mem::transmute::<NonNull<c_void>, unsafe extern "system" fn(*mut c_void, u8) -> i32>(method);
                set(this, u8::from(value != 0))
            } else {
                let set =
                    std::mem::transmute::<NonNull<c_void>, unsafe extern "system" fn(*mut c_void, i32) -> i32>(method);
                set(this, value)
            }
        };
        status(result)
    }
}

pub(super) fn read(report: &mut VendorReport) -> Result<(), State> {
    let session = Session::open()?;
    let system = session.system;
    let graphics = read_groups(system, Scope::Global, GRAPHICS);
    let displays = read_groups(system, Scope::Display, DISPLAYS);
    for (scope, result) in [(Scope::Global, graphics), (Scope::Display, displays)] {
        match result {
            Ok(groups) if !groups.is_empty() => report.groups.extend(groups),
            result => {
                let state = result.err().unwrap_or(State::Unsupported);
                let features = if scope == Scope::Global { GRAPHICS } else { DISPLAYS };
                let readings = features
                    .iter()
                    .map(|&(id, _, _)| (id, Reading::from(Err(state))))
                    .collect();
                report.groups.push(Group {
                    scope,
                    name: None,
                    readings,
                });
            }
        }
    }
    Ok(())
}
