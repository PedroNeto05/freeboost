//! Private, real-time SystemTraceProvider session with a QPC clock. No ETL file or shared logger.
mod events;

use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, ERROR_WMI_INSTANCE_NOT_FOUND, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{GUID, PCWSTR, PWSTR, w};

use super::{Block, TraceReading, TraceState};

const NAME: PCWSTR = w!("FreeBoost.HardwareDiagnostics");
const MUTEX_NAME: PCWSTR = w!("Global\\FreeBoost.HardwareDiagnostics.3eef83de");
const SESSION_GUID: GUID = GUID::from_u128(0x3eef83de_6464_4a02_b3fa_9a55c7e603a6);
const CAPTURE_TIME: Duration = Duration::from_secs(15);
// Check again only while the user-requested trace runs. Toolhelp and SCM are snapshots.
const SAFETY_INTERVAL: Duration = Duration::from_millis(200);
const CONSUMER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(super) enum Stop {
    Blocked(Block),
    Skipped(TraceState),
}

fn unavailable() -> Stop {
    Stop::Skipped(TraceState::Unavailable)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DriverTiming {
    pub driver: String,
    pub max_us: f64,
    pub total_us: f64,
}

struct Ownership(HANDLE);

impl Ownership {
    fn acquire() -> Result<Self, Stop> {
        // SAFETY: a private named mutex serializes this code across FreeBoost processes. We never wait on a peer.
        let mutex = unsafe { CreateMutexW(None, false, MUTEX_NAME) }.map_err(|_| unavailable())?;
        match unsafe { WaitForSingleObject(mutex, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(mutex)),
            _ => {
                let _ = unsafe { CloseHandle(mutex) };
                Err(unavailable())
            }
        }
    }
}

impl Drop for Ownership {
    fn drop(&mut self) {
        // SAFETY: release from the same controller thread that acquired this mutex.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[repr(C)]
struct Properties {
    props: EVENT_TRACE_PROPERTIES,
    name: [u16; 1024],
    log_file: [u16; 1024],
}

impl Properties {
    fn query() -> Self {
        let mut out = Self {
            props: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 1024],
            log_file: [0; 1024],
        };
        out.props.Wnode.BufferSize = size_of::<Self>() as u32;
        out.props.LoggerNameOffset = offset_of!(Self, name) as u32;
        out.props.LogFileNameOffset = offset_of!(Self, log_file) as u32;
        out
    }

    fn start() -> Self {
        let mut out = Self::query();
        out.props.LogFileNameOffset = 0;
        out.props.Wnode.Guid = SESSION_GUID;
        out.props.Wnode.ClientContext = 1; // QPC, required for raw DPC/ISR InitialTime.
        out.props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        out.props.LogFileMode = EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_REAL_TIME_MODE;
        out.props.FlushTimer = 1;
        out.props.BufferSize = 16; // KiB, per buffer. ETW chooses the number of buffers for the machine.
        out
    }
}

fn stop_owned(handle: CONTROLTRACE_HANDLE) -> Option<bool> {
    let mut props = Properties::query();
    // SAFETY: stop by the handle returned by StartTrace or by a query whose GUID was verified.
    match unsafe { ControlTraceW(handle, PCWSTR::null(), &mut props.props, EVENT_TRACE_CONTROL_STOP) } {
        ERROR_SUCCESS => Some(props.props.EventsLost != 0 || props.props.RealTimeBuffersLost != 0),
        ERROR_WMI_INSTANCE_NOT_FOUND => Some(true),
        _ => None,
    }
}

fn reap_orphan(_ownership: &Ownership) -> Result<(), Stop> {
    let mut props = Properties::query();
    // SAFETY: query by the private name. Query leaves other sessions untouched.
    match unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            NAME,
            &mut props.props,
            EVENT_TRACE_CONTROL_QUERY,
        )
    } {
        ERROR_WMI_INSTANCE_NOT_FOUND => Ok(()),
        ERROR_SUCCESS if props.props.Wnode.Guid == SESSION_GUID => {
            // SAFETY: ControlTrace QUERY sets HistoricalContext to the session handle.
            let value = unsafe { props.props.Wnode.Anonymous1.HistoricalContext };
            if value == 0 || stop_owned(CONTROLTRACE_HANDLE { Value: value }).is_none() {
                return Err(unavailable());
            }
            Ok(())
        }
        _ => Err(unavailable()),
    }
}

pub(super) fn cleanup_orphan() {
    if crate::util::is_elevated()
        && let Ok(ownership) = Ownership::acquire()
    {
        let _ = reap_orphan(&ownership);
    }
}

struct Session<F: FnMut() -> Option<bool>>(Option<F>);

impl<F: FnMut() -> Option<bool>> Session<F> {
    fn finish(&mut self) -> Option<bool> {
        let lost = self.0.as_mut()?()?;
        self.0 = None;
        Some(lost)
    }
}

impl<F: FnMut() -> Option<bool>> Drop for Session<F> {
    fn drop(&mut self) {
        // Retry if the explicit stop failed. Also runs on early return and unwind.
        let _ = self.finish();
    }
}

fn start_session(_ownership: &Ownership) -> Result<(CONTROLTRACE_HANDLE, Session<impl FnMut() -> Option<bool>>), Stop> {
    let mut handle = CONTROLTRACE_HANDLE::default();
    let mut props = Properties::start();
    // SAFETY: the properties and its trailing string storage are writable for the entire call.
    if unsafe { StartTraceW(&mut handle, NAME, &mut props.props) } != ERROR_SUCCESS {
        return Err(unavailable());
    }
    Ok((handle, Session(Some(move || stop_owned(handle)))))
}

fn enable_kernel_events(handle: CONTROLTRACE_HANDLE) -> Result<(), Stop> {
    let flags = EVENT_TRACE_FLAG_DPC | EVENT_TRACE_FLAG_INTERRUPT | EVENT_TRACE_FLAG_IMAGE_LOAD;
    let mask = u64::from(flags.0);
    // Enable legacy kernel flags on our system logger, as in PerfView's TraceEventSession.
    // Attach the real-time consumer first so it can receive the initial image rundown.
    // SAFETY: TraceSystemTraceEnableFlagsInfo takes a pointer to an eight-byte mask.
    let result = unsafe {
        TraceSetInformation(
            handle,
            TraceSystemTraceEnableFlagsInfo,
            std::ptr::from_ref(&mask).cast(),
            size_of::<u64>() as u32,
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(unavailable())
    }
}

fn qpc() -> Result<i64, Stop> {
    let mut value = 0;
    // SAFETY: QueryPerformanceCounter writes an i64 to this valid output.
    unsafe { QueryPerformanceCounter(&mut value) }.map_err(|_| unavailable())?;
    Ok(value)
}

fn capture_window<F: FnMut() -> Option<bool>>(
    mut session: Session<F>,
    duration: Duration,
    safety: impl Fn() -> Result<(), Stop>,
) -> Result<(i64, i64, bool), Stop> {
    let start = qpc()?;
    let deadline = Instant::now() + duration;
    loop {
        safety()?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        thread::sleep(remaining.min(SAFETY_INTERVAL));
    }
    let end = qpc()?;
    let lost = session.finish().ok_or_else(unavailable)?;
    Ok((start, end, lost))
}

struct Consumer {
    abort: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<events::Events, Stop>>,
    worker: Option<JoinHandle<()>>,
}

impl Consumer {
    fn open() -> Result<Self, Stop> {
        let abort = Arc::new(AtomicBool::new(false));
        let reader_abort = Arc::clone(&abort);
        let (ready, opened) = mpsc::sync_channel(1);
        let (send, result) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("freeboost-etw-reader".into())
            .spawn(move || {
                let outcome = consume(reader_abort, ready);
                let _ = send.send(outcome);
            })
            .map_err(|_| unavailable())?;
        let reader = Self {
            abort,
            result,
            worker: Some(worker),
        };
        opened.recv_timeout(CONSUMER_TIMEOUT).map_err(|_| unavailable())??;
        Ok(reader)
    }

    fn finish(mut self) -> Result<events::Events, Stop> {
        let result = self.result.recv_timeout(CONSUMER_TIMEOUT).map_err(|_| unavailable())?;
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| unavailable())?;
        }
        result
    }

    fn check(&self) -> Result<(), Stop> {
        if self.abort.load(Ordering::Relaxed) || self.worker.as_ref().is_some_and(|worker| worker.is_finished()) {
            return Err(unavailable());
        }
        Ok(())
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        // The thread owns its trace handle and callback storage until ProcessTrace returns.
        // A buffer callback also stops consumption if the controller times out or unwinds.
        self.abort.store(true, Ordering::Relaxed);
    }
}

struct ReaderHandle(PROCESSTRACE_HANDLE);

impl Drop for ReaderHandle {
    fn drop(&mut self) {
        // SAFETY: this owned consumer handle is closed only after ProcessTrace has returned.
        let _ = unsafe { CloseTrace(self.0) };
    }
}

fn consume(abort: Arc<AtomicBool>, ready: mpsc::SyncSender<Result<(), Stop>>) -> Result<events::Events, Stop> {
    let mut context = events::Context::new(abort);
    // SAFETY: `NAME` é um literal UTF-16 estático terminado em NUL.
    let mut name = unsafe { NAME.as_wide() }.to_vec();
    name.push(0);
    let mut log = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(name.as_mut_ptr()),
        Anonymous1: EVENT_TRACE_LOGFILEW_0 {
            ProcessTraceMode: PROCESS_TRACE_MODE_REAL_TIME
                | PROCESS_TRACE_MODE_EVENT_RECORD
                | PROCESS_TRACE_MODE_RAW_TIMESTAMP,
        },
        Anonymous2: EVENT_TRACE_LOGFILEW_1 {
            EventRecordCallback: Some(events::event_callback),
        },
        BufferCallback: Some(events::buffer_callback),
        Context: std::ptr::from_mut(&mut context).cast(),
        ..Default::default()
    };
    // SAFETY: log, name and callback context live until after ProcessTrace and CloseTrace.
    let handle = unsafe { OpenTraceW(&mut log) };
    if handle.Value == u64::MAX {
        let _ = ready.send(Err(unavailable()));
        return Err(unavailable());
    }
    let handle = ReaderHandle(handle);
    if ready.send(Ok(())).is_err() {
        return Err(unavailable());
    }
    // SAFETY: ProcessTrace invokes the callbacks serially on this thread; no other code accesses context.
    let result = unsafe { ProcessTrace(&[handle.0], None, None) };
    if result != ERROR_SUCCESS && result != ERROR_CANCELLED {
        return Err(unavailable());
    }
    drop(handle);
    context.finish().ok_or_else(unavailable)
}

pub(super) fn capture(safety: impl Fn() -> Result<(), Stop>) -> Result<TraceReading, Stop> {
    if !crate::util::is_elevated() {
        return Err(Stop::Skipped(TraceState::AdminRequired));
    }
    let ownership = Ownership::acquire()?;
    reap_orphan(&ownership)?;
    let mut frequency = 0;
    // SAFETY: QueryPerformanceFrequency writes an i64 to this valid output.
    unsafe { QueryPerformanceFrequency(&mut frequency) }.map_err(|_| unavailable())?;
    if frequency <= 0 {
        return Err(unavailable());
    }
    safety()?;
    let (handle, session) = start_session(&ownership)?;
    let consumer = Consumer::open()?;
    safety()?;
    enable_kernel_events(handle)?;
    let (start, end, lost) = capture_window(session, CAPTURE_TIME, || {
        safety()?;
        consumer.check()
    })?;
    let events = consumer.finish()?;
    safety()?;
    let end = end.min(start.saturating_add(frequency.saturating_mul(CAPTURE_TIME.as_secs() as i64)));
    Ok(events.summarize(start, end, frequency, lost))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn stopping_is_guaranteed_on_success_error_cancellation_and_unwind() {
        for reason in [None, Some(Stop::Blocked(Block::Cancelled)), Some(unavailable())] {
            let stopped = Cell::new(0);
            let session = Session(Some(|| {
                stopped.set(stopped.get() + 1);
                Some(false)
            }));
            let expected_error = reason.is_some();
            let take_reason = Cell::new(reason);
            let result = capture_window(session, Duration::ZERO, || take_reason.take().map_or(Ok(()), Err));
            assert_eq!(result.is_err(), expected_error);
            assert_eq!(stopped.get(), 1);
        }
        let stopped = Cell::new(false);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let session = Session(Some(|| {
                stopped.set(true);
                Some(false)
            }));
            let _ = capture_window(session, Duration::ZERO, || panic!("capture panicked"));
        }));
        assert!(result.is_err());
        assert!(stopped.get());
    }
}
