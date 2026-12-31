//! Local CIM and PCI device properties. No firmware variables or vendor providers.

use serde::Deserialize;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
    CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{DEVPROP_TYPE_UINT32, DEVPROPTYPE};
use windows::Win32::Foundation::DEVPROPKEY;
use windows::core::{GUID, PCWSTR};

pub(super) const CIM_CPU: &str = r#"
try {
  $r.Processors = @(Get-CimInstance Win32_Processor -Property NumberOfEnabledCore,NumberOfLogicalProcessors -ErrorAction Stop |
    ForEach-Object { [pscustomobject]@{ EnabledCores = [uint32]$_.NumberOfEnabledCore; LogicalProcessors = [uint32]$_.NumberOfLogicalProcessors } })
} catch {}
"#;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(super) struct Processor {
    pub enabled_cores: u32,
    pub logical_processors: u32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct PcieLink {
    pub speed: Option<u32>,
    pub width: Option<u32>,
    pub max_speed: Option<u32>,
    pub max_width: Option<u32>,
}

pub(super) fn pcie_link(pnp: &str) -> PcieLink {
    if !pnp.starts_with("PCI\\") || pnp.contains('\0') {
        return PcieLink::default();
    }
    let instance: Vec<u16> = pnp.encode_utf16().chain([0]).collect();
    let mut node = 0;
    // The instance ID is NUL-terminated and the output is a writable DEVINST.
    let located = unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(instance.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    if located != CR_SUCCESS {
        return PcieLink::default();
    }
    let Some(node) = link_node(node, pnp, parent) else {
        return PcieLink::default();
    };

    // PCI device property IDs from Windows SDK pciprop.h.
    let read = |pid| {
        let key = DEVPROPKEY {
            fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62),
            pid,
        };
        let mut ty = DEVPROPTYPE::default();
        let mut bytes = [0u8; 4];
        let mut size = 4;
        // ConfigMgr may write at most the supplied buffer size.
        let result = unsafe { CM_Get_DevNode_PropertyW(node, &key, &mut ty, Some(bytes.as_mut_ptr()), &mut size, 0) };
        (result == CR_SUCCESS && ty == DEVPROP_TYPE_UINT32 && size == 4).then(|| u32::from_le_bytes(bytes))
    };
    PcieLink {
        speed: read(9).filter(|v| (1..=6).contains(v)),
        width: read(10).filter(valid_width),
        max_speed: read(11).filter(|v| (1..=6).contains(v)),
        max_width: read(12).filter(valid_width),
    }
}

/// Which device reports the link to the slot. AMD cards with an internal PCIe switch report the
/// internal link on the GPU itself, so climb to the card's upstream port (AMD CPU root ports are
/// VEN_1022, never VEN_1002). Intel Arc reports placeholder values there and the right bridge can't
/// be told apart from the motherboard's ports, so it is not read at all.
fn link_node(mut node: u32, pnp: &str, parent: impl Fn(u32) -> Option<(u32, String)>) -> Option<u32> {
    let is = |id: &str, prefix: &str| id.to_ascii_uppercase().starts_with(prefix);
    if is(pnp, "PCI\\VEN_8086") {
        return None;
    }
    if is(pnp, "PCI\\VEN_1002") {
        while let Some((up, _)) = parent(node).filter(|(_, id)| is(id, "PCI\\VEN_1002")) {
            node = up;
        }
    }
    Some(node)
}

fn parent(node: u32) -> Option<(u32, String)> {
    let mut up = 0;
    // Output DEVINST is writable for the duration of the call.
    if unsafe { CM_Get_Parent(&mut up, node, 0) } != CR_SUCCESS {
        return None;
    }
    let mut id = [0u16; 201]; // MAX_DEVICE_ID_LEN + NUL
    // ConfigMgr writes at most the slice length.
    if unsafe { CM_Get_Device_IDW(up, &mut id, 0) } != CR_SUCCESS {
        return None;
    }
    Some((up, crate::util::from_wide_nul(&id)))
}

fn valid_width(value: &u32) -> bool {
    matches!(value, 1 | 2 | 4 | 8 | 12 | 16 | 32)
}

#[cfg(test)]
mod tests {
    #[test]
    fn link_is_read_where_the_slot_link_is_reported() {
        // 10 = GPU, 11 = internal downstream port, 12 = card's upstream port, 13 = CPU root port.
        let tree = |node| match node {
            10 => Some((11, r"PCI\VEN_1002&DEV_1479\A".to_string())),
            11 => Some((12, r"PCI\VEN_1002&DEV_1478\A".to_string())),
            12 => Some((13, r"PCI\VEN_1022&DEV_1483\A".to_string())),
            _ => None,
        };
        assert_eq!(super::link_node(10, r"PCI\VEN_1002&DEV_73BF", tree), Some(12));
        assert_eq!(super::link_node(10, r"PCI\VEN_10DE&DEV_2882", tree), Some(10));
        assert_eq!(super::link_node(10, r"PCI\VEN_8086&DEV_56A0", tree), None);
    }

    #[test]
    #[ignore = "read-only diagnostic for the coordinator's Windows PC"]
    fn live_bios_readings() {
        let start = std::time::Instant::now();
        let probe = crate::hardware::probe::collect();
        println!("Probe: {:?}", start.elapsed());
        if let Some(cim) = &probe.cim {
            println!("CPU: {} / {:?}", probe.cpu_name, cim.processors);
            println!("Board: {:?}; system: {:?}; BIOS: {:?}", cim.board, cim.system, cim.bios);
            for module in &cim.mem {
                println!("Memory: {module:?}");
            }
            for gpu in &cim.gpus {
                println!("PCIe: {} / {:?}", gpu.name, gpu.link);
            }
        } else {
            println!("CIM unavailable");
        }
        for check in crate::hardware::checks::build_report(&probe, crate::hardware::parse::Date::today()).checks {
            println!(
                "{}: {:?} / {:?} / {}",
                check.id, check.status, check.current, check.summary
            );
        }
    }
}
