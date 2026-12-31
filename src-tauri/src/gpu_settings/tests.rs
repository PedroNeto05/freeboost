use std::cell::RefCell;

use super::*;

struct FakeReader {
    adapters: Result<Vec<(u32, String)>, State>,
    state: State,
    calls: RefCell<Vec<Vendor>>,
}

impl DriverSettingsReader for FakeReader {
    fn adapters(&self) -> Result<Vec<(u32, String)>, State> {
        self.adapters.clone()
    }

    fn read(&self, vendor: Vendor, _: &mut VendorReport) -> Result<(), State> {
        self.calls.borrow_mut().push(vendor);
        match self.state {
            State::Ok => Ok(()),
            state => Err(state),
        }
    }
}

fn fake(ids: &[u32], state: State) -> FakeReader {
    FakeReader {
        adapters: Ok(ids.iter().map(|id| (*id, format!("GPU {id}"))).collect()),
        state,
        calls: RefCell::default(),
    }
}

#[test]
fn opens_only_detected_vendor_apis_once_even_with_multiple_adapters() {
    let reader = fake(&[0x1002, 0x10de, 0x1002], State::Ok);
    let report = snapshot(&reader);
    assert!(report.hybrid);
    assert_eq!(*reader.calls.borrow(), [Vendor::Amd, Vendor::Nvidia]);
    assert_eq!(report.vendors[0].adapters.len(), 2);
    assert_eq!(report.vendors[1].adapters.len(), 1);

    let amd_only = fake(&[0x1002], State::Ok);
    assert!(!snapshot(&amd_only).hybrid);
    assert_eq!(*amd_only.calls.borrow(), [Vendor::Amd]);
}

#[test]
fn distinguishes_detection_failure_no_supported_adapter_and_driver_errors() {
    let no_vendor = fake(&[0x8086], State::Ok);
    let report = snapshot(&no_vendor);
    assert!(report.vendors.is_empty());
    assert!(!report.detection_failed);
    assert!(no_vendor.calls.borrow().is_empty());

    let failed = FakeReader {
        adapters: Err(State::ApiError),
        ..no_vendor
    };
    assert!(snapshot(&failed).detection_failed);
    assert!(failed.calls.borrow().is_empty());

    for state in [
        State::MissingLibrary,
        State::OldDriver,
        State::Unsupported,
        State::ApiError,
    ] {
        let report = snapshot(&fake(&[0x10de], state));
        assert_eq!(report.vendors[0].state, state);
        assert!(report.vendors[0].groups.is_empty());
    }
    assert!(matches!(Reading::from(Err(State::Unsupported)), Reading::Unsupported));
    assert!(matches!(Reading::from(Err(State::ApiError)), Reading::ApiError));
}

#[test]
fn only_the_listed_commands_nvapi_entry_points_and_amd_setters_are_reachable() {
    let module = include_str!("mod.rs");
    assert_eq!(module.matches("#[tauri::command]").count(), 5);
    let nvidia = include_str!("nvidia.rs");
    let lookup = regex::Regex::new(r"(?:Api|Self)::address\(\s*[^,]+,\s*0x([0-9a-f]{8})").unwrap();
    let ids: Vec<_> = lookup
        .captures_iter(nvidia)
        .map(|capture| capture.get(1).unwrap().as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "0150e828", "d22bdd7e", "0694d52e", "dad9cff8", "375dbd6b", "73bf8338", "617bff9f", "eee566b2",
        ],
    );

    use apply::Key::*;
    // (setting, IADLX3DSettingsServices slot, setter slot), checked against I3DSettings.h.
    assert_eq!(
        amd::SETTERS,
        [
            (AntiLag, 3, 5),
            (Chill, 4, 8),
            (ChillMin, 4, 9),
            (ChillMax, 4, 10),
            (Boost, 5, 7),
            (Sharpening, 6, 7),
            (Sharpness, 6, 8),
            (EnhancedSync, 7, 5),
            (FrameRateTarget, 9, 7),
            (FrameRateTargetFps, 9, 8),
        ],
    );
    let amd = include_str!("amd.rs");
    // One transmute per setter type, both inside `write`, which only reads SETTERS.
    assert_eq!(amd.matches("fn(*mut c_void, u8) -> i32").count(), 1);
    assert_eq!(amd.matches("fn(*mut c_void, i32) -> i32").count(), 1);
    for source in [amd, include_str!("apply.rs"), module, include_str!("system.rs")] {
        for forbidden in [
            "Tuning",
            "Overclock",
            "Fan",
            "PowerLimit",
            "Voltage",
            "I2C",
            "PerformanceMonitoring",
            "EnableLog",
            "SetMode",
            "SetLevel",
            "SetResolution",
            "ResetShaderCache",
            "winreg",
            "RegSetValue",
            "RegCreateKey",
            "HKEY",
            "crate::util::registry",
        ] {
            assert!(!source.contains(forbidden), "{forbidden}");
        }
    }
}

#[test]
fn an_unreadable_process_list_counts_as_cs2_open() {
    let process = |name: &str| crate::util::processes::ProcessEntry {
        pid: 1,
        parent_pid: 0,
        name: name.into(),
    };
    assert!(cs2_open(&[]));
    assert!(cs2_open(&[process("explorer.exe"), process("CS2.exe")]));
    assert!(!cs2_open(&[process("explorer.exe")]));
}

#[test]
#[ignore = "reads the driver settings on real hardware"]
fn live_gpu_settings_read() {
    let report = snapshot(&system::WindowsReader);
    println!(
        "detection failed: {}, hybrid: {}",
        report.detection_failed, report.hybrid
    );
    for vendor in &report.vendors {
        println!("{:?} {:?}", vendor.vendor, vendor.adapters);
        println!("  state: {:?}, CS2 profile: {:?}", vendor.state, vendor.profile_state);
        for group in &vendor.groups {
            println!("  {:?} {}", group.scope, group.name.as_deref().unwrap_or(""));
            for (setting, reading) in &group.readings {
                println!("    {setting}: {reading:?}");
            }
        }
    }
}

/// Reads what would change. Writes only with FREEBOOST_GPU_WRITE=1, then reverts.
#[test]
#[ignore = "uses the real AMD driver"]
fn live_gpu_settings_apply_and_revert() {
    use apply::Driver;
    let session = amd::Session::open().expect("ADLX");
    let cards = session.gpus().expect("GPUs");
    for card in &cards {
        println!("{card:?}: {:?}", session.read(&card.id));
    }
    let plan = apply::plan(&session).expect("plan");
    println!("plan: {plan:?}");
    if std::env::var("FREEBOOST_GPU_WRITE").as_deref() != Ok("1") || plan.is_empty() {
        return;
    }
    let path = std::env::temp_dir().join("freeboost-live-gpu-backup.json");
    assert!(!path.exists(), "revert or remove {path:?} first");
    apply::apply(&session, &path, &plan, &game_running).expect("apply");
    for card in &cards {
        println!("applied {:?}", session.read(&card.id));
    }
    let result = apply::revert(&session, &path, &game_running).expect("revert");
    println!("{} {}", result.ok, result.message);
    for card in &cards {
        println!("reverted {:?}", session.read(&card.id));
    }
}
