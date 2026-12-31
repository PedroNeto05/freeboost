use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED};
use windows::Win32::Graphics::Gdi::*;
use windows::core::PCWSTR;

use super::{DisplayApi, Failure, Mode, Monitor, Operation, Result, Shape};
use crate::util::from_wide_nul;

pub(super) struct WindowsDisplay;

// wingdi.h: the path is currently using Windows 11 Dynamic Refresh Rate.
const DISPLAYCONFIG_PATH_BOOST_REFRESH_RATE: u32 = 0x10;

pub(in crate::hardware) fn paths(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
) -> std::result::Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), u32> {
    // The topology can change between the size request and the query.
    for _ in 0..3 {
        let (mut paths, mut modes) = (0, 0);
        // SAFETY: counts and arrays are writable for the sizes passed to Windows.
        unsafe {
            let code = GetDisplayConfigBufferSizes(flags, &mut paths, &mut modes);
            if code.0 != 0 {
                return Err(code.0);
            }
            let mut active = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut timings = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let code = QueryDisplayConfig(
                flags,
                &mut paths,
                active.as_mut_ptr(),
                &mut modes,
                timings.as_mut_ptr(),
                None,
            );
            if code == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if code.0 != 0 {
                return Err(code.0);
            }
            active.truncate(paths as usize);
            timings.truncate(modes as usize);
            return Ok((active, timings));
        }
    }
    Err(ERROR_INSUFFICIENT_BUFFER.0)
}

fn device_name(source: &str) -> Vec<u16> {
    source.encode_utf16().chain([0]).collect()
}

fn read_mode(device: &[u16], index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: device is NUL-terminated; mode is initialized with the size of its buffer.
    unsafe {
        EnumDisplaySettingsExW(
            PCWSTR(device.as_ptr()),
            index,
            &mut mode,
            ENUM_DISPLAY_SETTINGS_FLAGS(0),
        )
        .as_bool()
        .then_some(mode)
    }
}

fn shape(mode: &DEVMODEW) -> Shape {
    // SAFETY: EnumDisplaySettingsExW initializes the display members of these unions.
    let (display, flags) = unsafe { (mode.Anonymous1.Anonymous2, mode.Anonymous2.dmDisplayFlags) };
    Shape {
        width: mode.dmPelsWidth,
        height: mode.dmPelsHeight,
        bits: mode.dmBitsPerPel,
        orientation: display.dmDisplayOrientation.0,
        fixed_output: display.dmDisplayFixedOutput.0,
        flags,
    }
}

fn source(path: &DISPLAYCONFIG_PATH_INFO) -> Result<String> {
    let mut info = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    info.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    info.header.adapterId = path.sourceInfo.adapterId;
    info.header.id = path.sourceInfo.id;
    // SAFETY: the header describes the enclosing buffer.
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } != 0 {
        return Err(Failure::Changed);
    }
    Ok(from_wide_nul(&info.viewGdiDeviceName))
}

fn target(path: &DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<String> {
    let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    info.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    info.header.adapterId = path.adapterId;
    info.header.id = path.id;
    // SAFETY: the header describes the enclosing buffer.
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } != 0 {
        return None;
    }
    let id = from_wide_nul(&info.monitorDevicePath).to_ascii_lowercase();
    (!id.is_empty()).then_some(id)
}

fn color(path: &DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<(u32, i32, u32)> {
    let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
    info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
    info.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
    info.header.adapterId = path.adapterId;
    info.header.id = path.id;
    // SAFETY: the header describes the enclosing buffer. value is the raw flags word.
    match unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } as u32 {
        0 => Some((
            unsafe { info.Anonymous.value },
            info.colorEncoding.0,
            info.bitsPerColorChannel,
        )),
        code if code == ERROR_NOT_SUPPORTED.0 => Some((0, 0, 0)),
        _ => None,
    }
}

fn normalized(mut numerator: u32, mut denominator: u32) -> (u32, u32) {
    let original = (numerator, denominator);
    while denominator != 0 {
        (numerator, denominator) = (denominator, numerator % denominator);
    }
    if numerator == 0 {
        return original;
    }
    (original.0 / numerator, original.1 / numerator)
}

fn active_paths() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    paths(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE)
        .or_else(|code| {
            if code == ERROR_INVALID_PARAMETER.0 {
                // O sinalizador de taxa virtual só existe a partir do Windows 11.
                paths(QDC_ONLY_ACTIVE_PATHS)
            } else {
                Err(code)
            }
        })
        .map_err(|_| Failure::Changed)
}

fn ensure_source_owner(monitor: &Monitor, allow_vacant: bool) -> Result<()> {
    let (active, _) = active_paths()?;
    let mut verified = false;
    for path in &active {
        if !source(path)?.eq_ignore_ascii_case(&monitor.source) {
            continue;
        }
        let available = path.targetInfo.targetAvailable.as_bool();
        if allow_vacant && !available {
            continue;
        }
        // Usa a topologia sem filtrar os alvos que não puderam ser identificados.
        if verified || !available || target(&path.targetInfo).as_deref() != Some(monitor.id.as_str()) {
            return Err(Failure::Changed);
        }
        verified = true;
    }
    (verified || allow_vacant).then_some(()).ok_or(Failure::Changed)
}

impl DisplayApi for WindowsDisplay {
    fn active(&self) -> Result<Vec<Monitor>> {
        let (active, timings) = active_paths()?;
        let sources = active.iter().map(source).collect::<Result<Vec<_>>>()?;
        let devmodes = sources
            .iter()
            .map(|source| read_mode(&device_name(source), ENUM_CURRENT_SETTINGS).ok_or(Failure::Changed))
            .collect::<Result<Vec<_>>>()?;
        // SAFETY: these modes were read from display sources.
        let positions: Vec<_> = devmodes
            .iter()
            .map(|mode| unsafe { mode.Anonymous1.Anonymous2.dmPosition })
            .collect();
        Ok(active
            .iter()
            .enumerate()
            .filter_map(|(i, path)| {
                let target_info = &path.targetInfo;
                if !target_info.targetAvailable.as_bool() {
                    return None;
                }
                let position = positions[i];
                let cloned = sources
                    .iter()
                    .enumerate()
                    .any(|(j, source)| j != i && (*source == sources[i] || positions[j] == position));
                let timing = timings.iter().find(|timing| {
                    timing.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
                        && timing.id == target_info.id
                        && timing.adapterId == target_info.adapterId
                })?;
                // SAFETY: infoType identifies the target mode union member.
                let signal = unsafe { timing.Anonymous.targetMode.targetVideoSignalInfo };
                let mode = &devmodes[i];
                let geometry = shape(mode);
                let progressive = geometry.flags & DM_INTERLACED.0 == 0
                    && target_info.scanLineOrdering.0 <= 1
                    && signal.scanLineOrdering.0 <= 1;
                let saved = read_mode(&device_name(&sources[i]), ENUM_REGISTRY_SETTINGS).map(|mode| {
                    // SAFETY: this is the stored DEVMODE of a display source.
                    let position = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
                    (shape(&mode), mode.dmDisplayFrequency, (position.x, position.y))
                });
                Some(Monitor {
                    id: target(target_info)?,
                    source: sources[i].clone(),
                    mode: Mode {
                        shape: geometry,
                        position: (position.x, position.y),
                        scaling: target_info.scaling.0,
                        rotation: target_info.rotation.0,
                        color: color(target_info)?,
                        signal_size: (signal.activeSize.cx, signal.activeSize.cy),
                        nominal: mode.dmDisplayFrequency,
                        signal: normalized(signal.vSyncFreq.Numerator, signal.vSyncFreq.Denominator),
                    },
                    cloned,
                    dynamic: path.flags & DISPLAYCONFIG_PATH_BOOST_REFRESH_RATE != 0,
                    progressive,
                    saved,
                })
            })
            .collect())
    }

    fn modes(&self, monitor: &Monitor) -> Vec<(Shape, u32)> {
        let device = device_name(&monitor.source);
        (0..)
            .map_while(|index| read_mode(&device, ENUM_DISPLAY_SETTINGS_MODE(index)))
            .map(|mode| (shape(&mode), mode.dmDisplayFrequency))
            .collect()
    }

    fn change(&self, monitor: &Monitor, to: u32, operation: Operation) -> Result<()> {
        let current = super::find(self, &monitor.id)?
            .filter(|current| {
                !current.cloned
                    && current.source == monitor.source
                    && current.mode == monitor.mode
                    && current.saved == monitor.saved
            })
            .ok_or(Failure::Changed)?;
        if !super::rates(self, &current).any(|candidate| candidate == to) {
            return Err(Failure::Rejected);
        }
        let device = device_name(&current.source);
        let mut mode = read_mode(&device, ENUM_CURRENT_SETTINGS).ok_or(Failure::Changed)?;
        // SAFETY: this is the current DEVMODE of a display source.
        let position = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
        if shape(&mode) != monitor.mode.shape
            || mode.dmDisplayFrequency != monitor.mode.nominal
            || (position.x, position.y) != monitor.mode.position
        {
            return Err(Failure::Changed);
        }
        mode.dmDriverExtra = 0;
        mode.dmDisplayFrequency = to;
        mode.dmFields &= DM_POSITION
            | DM_DISPLAYORIENTATION
            | DM_DISPLAYFIXEDOUTPUT
            | DM_DISPLAYFLAGS
            | DM_BITSPERPEL
            | DM_PELSWIDTH
            | DM_PELSHEIGHT;
        mode.dmFields |= DM_DISPLAYFREQUENCY;
        let flag = match operation {
            Operation::Test => CDS_TEST,
            // "Temporary in nature" (ChangeDisplaySettingsExW): never saved, and Windows is expected to drop it
            // if this worker process dies before it can undo.
            Operation::Temporary => CDS_FULLSCREEN,
            Operation::Restore => CDS_TYPE(0),
            // The confirmed mode is already active. Save it without applying it a second time.
            Operation::Save => CDS_UPDATEREGISTRY | CDS_NORESET,
        };
        ensure_source_owner(monitor, false)?;
        // SAFETY: mode is a fresh display DEVMODE for this device; only its rate was modified.
        let result = unsafe { ChangeDisplaySettingsExW(PCWSTR(device.as_ptr()), Some(&mode), None, flag, None) };
        if result == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(Failure::Rejected)
        }
    }

    fn reset(&self, monitor: &Monitor, allow_vacant: bool) -> Result<()> {
        let device = device_name(&monitor.source);
        ensure_source_owner(monitor, allow_vacant)?;
        // SAFETY: o nome termina em NUL; DEVMODE nulo e sem flags aplica o modo salvo.
        let result = unsafe { ChangeDisplaySettingsExW(PCWSTR(device.as_ptr()), None, None, CDS_TYPE(0), None) };
        if result == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(Failure::Rejected)
        }
    }

    fn game_running(&self) -> bool {
        crate::cs2bench::game_running()
    }
}
