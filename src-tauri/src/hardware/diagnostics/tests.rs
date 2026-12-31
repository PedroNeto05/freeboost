use super::*;

#[test]
fn refuses_game_and_unreadable_snapshot_before_sampling() {
    for game in ["CS2.EXE", "VALORANT-Win64-Shipping.exe"] {
        assert_eq!(safe_processes(false, || vec![game.into()]), Err(Block::GameOpen));
    }
    assert_eq!(safe_processes(false, Vec::new), Err(Block::ProcessListUnavailable));
    crate::util::processes::UNREADABLE_SNAPSHOT.set(true);
    let result = measure(&mut Reporter::new("test", None));
    crate::util::processes::UNREADABLE_SNAPSHOT.set(false);
    assert!(matches!(result, Err(Block::ProcessListUnavailable)));
    assert_eq!(
        safe_processes(true, || panic!("already cancelled")),
        Err(Block::Cancelled)
    );
}

#[test]
fn guards_kernel_capture_with_active_processes_services_admin_and_readability() {
    assert_eq!(
        trace_gate(&[], false, || panic!("no SCM read needed")),
        Err(TraceState::AdminRequired)
    );
    for exe in [
        "FACEITService.exe",
        "vgc.exe",
        "GCSecure.exe",
        "EasyAntiCheat_EOS.exe",
        "BEService.exe",
    ] {
        assert_eq!(
            trace_gate(&[exe.into()], true, || panic!("already blocked")),
            Err(TraceState::AntiCheat),
            "{exe}"
        );
    }
    assert_eq!(trace_gate(&[], true, || Some(true)), Err(TraceState::AntiCheat));
    assert_eq!(trace_gate(&[], true, || None), Err(TraceState::AntiCheatUnknown));
    assert_eq!(trace_gate(&["steam.exe".into()], true, || Some(false)), Ok(()));
}

fn live_with_deadline<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> T {
    let (send, result) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = send.send(read());
    });
    result
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("live diagnostic timed out or panicked")
}

#[test]
#[ignore]
fn live_gpu() {
    let gpus = live_with_deadline(|| {
        current_processes().expect("close games for the GPU snapshot");
        crate::gpu_settings::diagnostic_gpu(|| current_processes().is_ok())
    });
    println!("{gpus:#?}");
    assert!(!gpus.is_empty(), "DXGI did not find an adapter");
}

#[test]
#[ignore]
fn live_disks() {
    let disks = live_with_deadline(|| {
        current_processes().expect("close games for the disk snapshot");
        disks::read()
    });
    println!("{disks:#?}");
    assert!(!disks.is_empty(), "Windows did not return any disks");
}

#[test]
#[ignore]
fn live_etw() {
    // The trace itself is bounded to 15 s, with up to 2 s each for consumer setup and draining.
    // Keep its controller on the test thread so all early exits synchronously release the session.
    assert!(crate::util::is_elevated(), "run as administrator for ETW");
    let started = std::time::Instant::now();
    let report = etw::capture(trace_safety).expect("capture failed; close games and active anti-cheats");
    assert!(started.elapsed() <= std::time::Duration::from_secs(20));
    println!("{report:#?}");
    assert!(
        !report.drivers.is_empty(),
        "no DPC/ISR samples could be matched to drivers"
    );
}
