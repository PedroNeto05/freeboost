//! Application-side DXGI presents from a dedicated real-time ETW session.

use std::mem::{offset_of, size_of};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, ERROR_WMI_INSTANCE_NOT_FOUND, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT_TEST;
use windows::Win32::System::Diagnostics::Etw::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{GUID, PCWSTR, PWSTR, w};

const NAME: PCWSTR = w!("FreeBoost.Cs2Benchmark.Frames");
const MUTEX_NAME: PCWSTR = w!("Global\\FreeBoost.Cs2Benchmark.Frames.d479c3d4");
const SESSION_GUID: GUID = GUID::from_u128(0xd479c3d4_f509_4765_b092_af28a675859b);
// Microsoft-Windows-DXGI manifest and PresentMon's PresentData/ETW/Microsoft_Windows_DXGI.h.
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT_START: u16 = 42;
const MPO_START: u16 = 55;
const PRESENT_KEYWORD: u64 = 0x8000_0000_0000_0002;
const LOG_ALWAYS: u8 = 0;
const MIN_SECONDS: usize = 15;
const MAX_SECONDS: usize = super::super::launch::ROUND_TIMEOUT.as_secs() as usize;
const READER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fps {
    pub max_fps: u32,
    pub min_fps: u32,
}

#[derive(Debug)]
struct Measured {
    fps: Fps,
    mean: f64,
}

fn coherent(measured: Measured, cs2_avg_fps: f64) -> Option<Fps> {
    (cs2_avg_fps.is_finite() && cs2_avg_fps > 0.0 && (measured.mean - cs2_avg_fps).abs() <= 0.15 * cs2_avg_fps)
        .then_some(measured.fps)
}

enum Command {
    Opened,
    End(i64),
    Cancel,
}

pub(super) struct Frames {
    pid: u32,
    clock: Arc<Clock>,
    abort: Arc<AtomicBool>,
    control: Sender<Command>,
    result: Receiver<Option<Measured>>,
    map_start: Option<usize>,
    last_active: Option<i64>,
    ended: bool,
}

#[derive(Default)]
struct Clock {
    ready: AtomicI64,
    start: AtomicI64,
}

impl Frames {
    /// Start preparing the session as soon as the round owns a verified CS2 PID.
    pub(super) fn start(pid: u32) -> Option<Self> {
        if pid == 0 || !crate::util::is_elevated() {
            return None;
        }
        let clock = Arc::new(Clock::default());
        let worker_clock = Arc::clone(&clock);
        let abort = Arc::new(AtomicBool::new(false));
        let worker_abort = Arc::clone(&abort);
        let (control, commands) = mpsc::channel();
        let reader_control = control.clone();
        let (send, result) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("freeboost-frames-control".into())
            .spawn(move || {
                let _ = send.send(capture(
                    pid,
                    worker_clock,
                    ReaderAbort(worker_abort),
                    &commands,
                    reader_control,
                ));
            })
            .ok()?;
        Some(Self {
            pid,
            clock,
            abort,
            control,
            result,
            map_start: None,
            last_active: None,
            ended: false,
        })
    }

    /// Record active ticks and stop at the last one. On failure the caller drops the capture.
    pub(super) fn observe(&mut self, stamp: Option<i64>, active: bool, map_start: Option<usize>) -> Option<()> {
        if let (Some(original), Some(current)) = (self.map_start, map_start)
            && original != current
        {
            return None;
        }
        if active {
            if self.ended {
                return None;
            }
            let stamp = stamp?;
            let map_start = map_start?;
            if self.map_start.is_none() {
                let ready = self.clock.ready.load(Ordering::Relaxed);
                if ready == 0 || ready > stamp {
                    return None;
                }
                self.map_start = Some(map_start);
                self.clock.start.store(stamp, Ordering::Relaxed);
            }
            self.last_active = Some(stamp);
        } else if let Some(end) = self.last_active.take() {
            self.ended = true;
            self.control.send(Command::End(end)).ok()?;
        }
        Some(())
    }

    /// Take the result after the round's existing game-close step. Never wait for ETW.
    pub(super) fn finish(self, pid: u32, cs2_avg_fps: f64) -> Option<Fps> {
        if pid != self.pid || !self.ended {
            return None;
        }
        coherent(self.result.try_recv().ok()??, cs2_avg_fps)
    }

    /// Request teardown immediately when the caller's safety or cancellation check trips.
    pub(super) fn cancel(&self) {
        if !self.abort.swap(true, Ordering::Relaxed) {
            let _ = self.control.send(Command::Cancel);
        }
    }

    /// Recheck ownership and anti-cheats before each driver call made during a capture.
    pub(super) fn allow_sample(capture: Option<&Self>, snapshot: &[(u32, String)], pid: u32) -> bool {
        let allowed = matches!(crate::cs2bench::procs::round_pid(snapshot, Some(pid)), Ok(Some(_)));
        if !allowed && let Some(capture) = capture {
            capture.cancel();
        }
        allowed
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(super) fn qpc() -> Option<i64> {
    let mut value = 0;
    // SAFETY: QPC writes an i64 to the provided storage.
    unsafe { QueryPerformanceCounter(&mut value) }.ok()?;
    (value > 0).then_some(value)
}

struct Ownership(HANDLE);

impl Ownership {
    fn acquire() -> Option<Self> {
        // SAFETY: the private named mutex is acquired without waiting for another controller.
        let handle = unsafe { CreateMutexW(None, false, MUTEX_NAME) }.ok()?;
        match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Some(Self(handle)),
            _ => {
                let _ = unsafe { CloseHandle(handle) };
                None
            }
        }
    }
}

impl Drop for Ownership {
    fn drop(&mut self) {
        // SAFETY: this guard stays on the controller thread that acquired the mutex.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[repr(C)]
struct Properties {
    trace: EVENT_TRACE_PROPERTIES,
    name: [u16; 1024],
    file: [u16; 1024],
}

impl Properties {
    fn query() -> Self {
        let mut properties = Self {
            trace: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 1024],
            file: [0; 1024],
        };
        properties.trace.Wnode.BufferSize = size_of::<Self>() as u32;
        properties.trace.LoggerNameOffset = offset_of!(Self, name) as u32;
        properties.trace.LogFileNameOffset = offset_of!(Self, file) as u32;
        properties
    }
}

struct Session(Option<CONTROLTRACE_HANDLE>);

impl Session {
    fn start(_ownership: &Ownership) -> Option<Self> {
        let mut properties = Properties::query();
        // SAFETY: the properties provide writable storage for the queried session and name.
        match unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                NAME,
                &mut properties.trace,
                EVENT_TRACE_CONTROL_QUERY,
            )
        } {
            ERROR_WMI_INSTANCE_NOT_FOUND => {}
            ERROR_SUCCESS if properties.trace.Wnode.Guid == SESSION_GUID => {
                // SAFETY: a successful query outputs the control handle in HistoricalContext.
                let value = unsafe { properties.trace.Wnode.Anonymous1.HistoricalContext };
                if value == 0 {
                    return None;
                }
                Self(Some(CONTROLTRACE_HANDLE { Value: value })).stop()?;
            }
            _ => return None,
        }

        let mut properties = Properties::query();
        properties.trace.Wnode.Guid = SESSION_GUID;
        properties.trace.Wnode.ClientContext = 1; // QPC
        properties.trace.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        properties.trace.LogFileNameOffset = 0;
        properties.trace.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        properties.trace.FlushTimer = 1;
        properties.trace.BufferSize = 16; // KiB per buffer
        properties.trace.MinimumBuffers = 4;
        properties.trace.MaximumBuffers = 16;
        let mut handle = CONTROLTRACE_HANDLE::default();
        // SAFETY: the properties and handle are writable, and the logger name is a static literal.
        (unsafe { StartTraceW(&mut handle, NAME, &mut properties.trace) } == ERROR_SUCCESS).then(|| Self(Some(handle)))
    }

    fn stop(&mut self) -> Option<bool> {
        let handle = self.0?;
        let mut properties = Properties::query();
        // SAFETY: the handle is ours or was obtained from a query with our session GUID.
        let status = unsafe { ControlTraceW(handle, PCWSTR::null(), &mut properties.trace, EVENT_TRACE_CONTROL_STOP) };
        match status {
            ERROR_SUCCESS => {
                self.0 = None;
                Some(properties.trace.EventsLost != 0 || properties.trace.RealTimeBuffersLost != 0)
            }
            ERROR_WMI_INSTANCE_NOT_FOUND => {
                self.0 = None;
                Some(true)
            }
            _ => None, // Drop retries a failed stop.
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[repr(C)]
struct EventIdFilter {
    include: u8,
    reserved: u8,
    count: u16,
    ids: [u16; 2],
}

fn enable_dxgi(handle: CONTROLTRACE_HANDLE, pid: u32) -> Option<()> {
    // EVENT_FILTER_EVENT_ID has a variable-length Events array.
    let ids = EventIdFilter {
        include: 1,
        reserved: 0,
        count: 2,
        ids: [PRESENT_START, MPO_START],
    };
    let mut filters = [
        EVENT_FILTER_DESCRIPTOR {
            Ptr: std::ptr::from_ref(&pid) as u64,
            Size: size_of::<u32>() as u32,
            Type: EVENT_FILTER_TYPE_PID,
        },
        EVENT_FILTER_DESCRIPTOR {
            Ptr: std::ptr::from_ref(&ids) as u64,
            Size: size_of::<EventIdFilter>() as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        },
    ];
    let parameters = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableFilterDesc: filters.as_mut_ptr(),
        FilterDescCount: filters.len() as u32,
        ..Default::default()
    };
    // SAFETY: both filters and parameters live through the call. Only our logger is configured.
    let status = unsafe {
        EnableTraceEx2(
            handle,
            &DXGI,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            LOG_ALWAYS,
            PRESENT_KEYWORD,
            PRESENT_KEYWORD,
            500,
            Some(&parameters),
        )
    };
    (status == ERROR_SUCCESS).then_some(())
}

fn capture(
    pid: u32,
    clock: Arc<Clock>,
    reader: ReaderAbort,
    commands: &Receiver<Command>,
    reader_control: Sender<Command>,
) -> Option<Measured> {
    let mut frequency = 0;
    // SAFETY: Windows writes an i64 to the provided storage.
    unsafe { QueryPerformanceFrequency(&mut frequency) }.ok()?;
    if frequency <= 0 || !matches!(commands.try_recv(), Err(TryRecvError::Empty)) {
        return None;
    }
    let ownership = Ownership::acquire()?;
    if reader.0.load(Ordering::Relaxed) {
        return None;
    }
    let mut session = Session::start(&ownership)?;
    let (report, buckets) = mpsc::sync_channel(1);
    let reader_clock = Arc::clone(&clock);
    let abort = Arc::clone(&reader.0);
    thread::Builder::new()
        .name("freeboost-frames-reader".into())
        .spawn(move || {
            let context = Context {
                pid,
                frequency,
                clock: reader_clock,
                abort,
                seconds: vec![Second::default(); MAX_SECONDS],
                failed: false,
            };
            let result = std::panic::catch_unwind(|| consume(context, &reader_control))
                .ok()
                .flatten();
            let _ = report.send(result);
            // If the reader exits before the end marker, stop the logger too.
            let _ = reader_control.send(Command::Cancel);
        })
        .ok()?;
    let Command::Opened = commands.recv_timeout(READER_TIMEOUT).ok()? else {
        return None;
    };
    if !matches!(commands.try_recv(), Err(TryRecvError::Empty)) {
        return None;
    }
    enable_dxgi(session.0?, pid)?;
    clock.ready.store(qpc()?, Ordering::Relaxed);
    let request = commands.recv().ok()?;
    let lost = session.stop()?;
    let Command::End(end) = request else { return None };
    let start = clock.start.load(Ordering::Relaxed);
    if start == 0 || reader.0.load(Ordering::Relaxed) {
        return None;
    }
    let ticks = end.checked_sub(start)?;
    let counts = buckets.recv_timeout(READER_TIMEOUT).ok()??;
    summarize(&counts, ticks, frequency, lost)
}

struct ReaderAbort(Arc<AtomicBool>);

impl Drop for ReaderAbort {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct ReaderHandle(PROCESSTRACE_HANDLE);

impl Drop for ReaderHandle {
    fn drop(&mut self) {
        // SAFETY: the consumer owns this handle and releases it after ProcessTrace returns.
        let _ = unsafe { CloseTrace(self.0) };
    }
}

fn consume(mut context: Context, control: &Sender<Command>) -> Option<Vec<Second>> {
    // SAFETY: NAME is a static, NUL-terminated UTF-16 literal.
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
            EventRecordCallback: Some(event_callback),
        },
        BufferCallback: Some(buffer_callback),
        Context: std::ptr::from_mut(&mut context).cast(),
        ..Default::default()
    };
    // SAFETY: log, name and context stay valid for OpenTrace and ProcessTrace.
    let handle = unsafe { OpenTraceW(&mut log) };
    if handle.Value == u64::MAX {
        return None;
    }
    let handle = ReaderHandle(handle);
    control.send(Command::Opened).ok()?;
    // SAFETY: callbacks run serially on this thread and access our live context.
    let status = unsafe { ProcessTrace(&[handle.0], None, None) };
    (status == ERROR_SUCCESS && !context.failed).then_some(context.seconds)
}

#[derive(Clone, Copy, Default)]
struct Second {
    swap_chain: u64,
    count: u32,
    invalid: bool,
}

impl Second {
    fn record(&mut self, payload: Option<(u64, u32)>) {
        let Some((chain, flags)) = payload else {
            self.invalid = true;
            return;
        };
        if flags & DXGI_PRESENT_TEST.0 != 0 {
            return;
        }
        if chain == 0 || (self.swap_chain != 0 && self.swap_chain != chain) || self.count == u32::MAX {
            self.invalid = true;
            return;
        }
        self.swap_chain = chain;
        self.count += 1;
    }
}

fn summarize(counts: &[Second], ticks: i64, frequency: i64, lost: bool) -> Option<Measured> {
    let full_seconds = usize::try_from(ticks.checked_div(frequency)?).ok()?;
    if lost || full_seconds < MIN_SECONDS {
        return None;
    }
    let seconds = counts.get(1..full_seconds)?;
    let first = seconds.iter().position(|second| second.count != 0)?;
    let last = seconds.iter().rposition(|second| second.count != 0)?;
    let swap_chain = seconds[first].swap_chain;
    if seconds
        .iter()
        .any(|second| second.invalid || (second.count != 0 && second.swap_chain != swap_chain))
    {
        return None;
    }
    // Only gaps bracketed by presents in retained seconds are part of the sample.
    let active = &seconds[first..=last];
    let (min_fps, max_fps, sum) = active.iter().fold((u32::MAX, 0, 0_u64), |(min, max, sum), second| {
        (
            min.min(second.count),
            max.max(second.count),
            sum + u64::from(second.count),
        )
    });
    Some(Measured {
        fps: Fps { max_fps, min_fps },
        mean: sum as f64 / active.len() as f64,
    })
}

struct Context {
    pid: u32,
    frequency: i64,
    clock: Arc<Clock>,
    abort: Arc<AtomicBool>,
    seconds: Vec<Second>,
    failed: bool,
}

impl Context {
    fn bucket(&mut self, header: &EVENT_HEADER) -> Option<&mut Second> {
        if header.ProcessId != self.pid
            || !matches!(header.EventDescriptor.Id, PRESENT_START | MPO_START)
            || header.ProviderId != DXGI
        {
            return None;
        }
        let start = self.clock.start.load(Ordering::Relaxed);
        let elapsed = header.TimeStamp.checked_sub(start)?;
        if start == 0 || elapsed < self.frequency {
            return None;
        }
        self.seconds.get_mut(usize::try_from(elapsed / self.frequency).ok()?)
    }
}

fn present_payload(header: &EVENT_HEADER, data: &[u8]) -> Option<(u64, u32)> {
    if header.EventDescriptor.Version != 0 {
        return None;
    }
    let ptr_flag = u32::from(header.Flags) & (EVENT_HEADER_FLAG_32_BIT_HEADER | EVENT_HEADER_FLAG_64_BIT_HEADER);
    // The v0 templates for both start events begin with pIDXGISwapChain and Flags.
    let (chain, offset) = match ptr_flag {
        EVENT_HEADER_FLAG_32_BIT_HEADER => (u64::from(u32::from_le_bytes(data.get(..4)?.try_into().ok()?)), 4),
        EVENT_HEADER_FLAG_64_BIT_HEADER => (u64::from_le_bytes(data.get(..8)?.try_into().ok()?), 8),
        _ => return None,
    };
    Some((
        chain,
        u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?),
    ))
}

unsafe extern "system" fn event_callback(record: *mut EVENT_RECORD) {
    // SAFETY: ProcessTrace supplies the event and the Context pointer passed to OpenTraceW.
    let Some(record) = (unsafe { record.as_ref() }) else {
        return;
    };
    let Some(context) = (unsafe { record.UserContext.cast::<Context>().as_mut() }) else {
        return;
    };
    // Never unwind across the Windows callback boundary.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(bucket) = context.bucket(&record.EventHeader) else {
            return;
        };
        let data = if record.UserData.is_null() {
            &[]
        } else {
            // SAFETY: ETW supplies the payload pointer and length for this callback.
            unsafe { std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength.into()) }
        };
        bucket.record(present_payload(&record.EventHeader, data));
    }))
    .is_err()
    {
        context.failed = true;
    }
}

unsafe extern "system" fn buffer_callback(log: *mut EVENT_TRACE_LOGFILEW) -> u32 {
    // SAFETY: ProcessTrace supplies the logfile and its original Context pointer.
    let Some(log) = (unsafe { log.as_ref() }) else { return 0 };
    let Some(context) = (unsafe { log.Context.cast::<Context>().as_mut() }) else {
        return 0;
    };
    context.failed |= log.EventsLost != 0;
    u32::from(!context.failed && !context.abort.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PID: u32 = 1234;
    const START: i64 = 100;
    const FREQUENCY: i64 = 10;
    const CHAIN: u64 = 0x123400;

    fn context() -> Context {
        Context {
            pid: PID,
            frequency: FREQUENCY,
            clock: Arc::new(Clock {
                start: AtomicI64::new(START),
                ..Clock::default()
            }),
            abort: Arc::new(AtomicBool::new(false)),
            seconds: vec![Second::default(); MAX_SECONDS],
            failed: false,
        }
    }

    fn header() -> EVENT_HEADER {
        EVENT_HEADER {
            ProviderId: DXGI,
            ProcessId: PID,
            EventDescriptor: EVENT_DESCRIPTOR {
                Id: PRESENT_START,
                ..Default::default()
            },
            TimeStamp: START + FREQUENCY,
            Flags: EVENT_HEADER_FLAG_64_BIT_HEADER as u16,
            ..Default::default()
        }
    }

    fn just_count(count: u32) -> Second {
        Second {
            count,
            swap_chain: CHAIN,
            invalid: false,
        }
    }

    fn fake_capture() -> (Frames, Receiver<Command>, mpsc::SyncSender<Option<Measured>>) {
        let (control, commands) = mpsc::channel();
        let (send, result) = mpsc::sync_channel(1);
        let frames = Frames {
            pid: PID,
            clock: Arc::new(Clock {
                ready: AtomicI64::new(START - 1),
                ..Clock::default()
            }),
            abort: Arc::new(AtomicBool::new(false)),
            control,
            result,
            map_start: None,
            last_active: None,
            ended: false,
        };
        (frames, commands, send)
    }

    #[test]
    fn the_last_active_tick_excludes_map_exit_presents() {
        let (mut frames, commands, send) = fake_capture();
        let mut trace = context();
        trace.clock = Arc::clone(&frames.clock);
        let last_active = START + 15 * FREQUENCY + 5;
        let exit_tick = last_active + FREQUENCY;
        frames.observe(Some(START), true, Some(42)).unwrap();
        frames.observe(Some(last_active), true, Some(42)).unwrap();
        frames.observe(Some(exit_tick), false, Some(42)).unwrap();
        let Command::End(end) = commands.try_recv().unwrap() else {
            panic!("leaving the map must stop the capture");
        };
        assert_eq!(end, last_active);

        trace.seconds[1..15].fill(just_count(100));
        let mut event = header();
        event.TimeStamp = last_active + 1;
        trace.bucket(&event).unwrap().record(Some((CHAIN, 0)));
        let start = frames.clock.start.load(Ordering::Relaxed);
        assert_eq!(
            summarize(&trace.seconds, exit_tick - start, FREQUENCY, false)
                .unwrap()
                .fps
                .min_fps,
            1
        );
        send.send(summarize(&trace.seconds, end - start, FREQUENCY, false))
            .unwrap();
        assert_eq!(
            frames.finish(PID, 100.0),
            Some(Fps {
                max_fps: 100,
                min_fps: 100
            })
        );
    }

    #[test]
    fn a_new_map_window_invalidates_capture_even_if_it_starts_between_ticks() {
        for (observed_inactive, next_start) in [(false, 84), (true, 42), (true, 84)] {
            let (mut frames, commands, _send) = fake_capture();
            frames.observe(Some(START), true, Some(42)).unwrap();
            if observed_inactive {
                frames.observe(Some(START + 1), false, Some(42)).unwrap();
                assert!(matches!(commands.try_recv(), Ok(Command::End(START))));
            }
            assert!(frames.observe(Some(START + 2), true, Some(next_start)).is_none());
            drop(frames);
            assert!(matches!(commands.try_recv(), Ok(Command::Cancel)));
        }
    }

    #[test]
    fn the_session_must_be_ready_by_the_first_active_tick() {
        for ready in [0, START + 1] {
            let (mut frames, commands, _send) = fake_capture();
            frames.clock.ready.store(ready, Ordering::Relaxed);
            assert!(frames.observe(Some(START), true, Some(42)).is_none());
            drop(frames);
            assert!(matches!(commands.try_recv(), Ok(Command::Cancel)));
        }
    }

    #[test]
    fn an_unsafe_snapshot_cancels_capture_immediately() {
        for snapshot in [
            vec![(PID, "cs2.exe".to_owned()), (1, "faceitservice.exe".to_owned())],
            vec![(PID + 1, "cs2.exe".to_owned())],
            vec![(PID, "cs2.exe".to_owned()), (PID + 1, "cs2.exe".to_owned())],
            Vec::new(),
        ] {
            let (mut frames, commands, _send) = fake_capture();
            frames.observe(Some(START), true, Some(42)).unwrap();
            assert!(!Frames::allow_sample(Some(&frames), &snapshot, PID));
            assert!(frames.abort.load(Ordering::Relaxed));
            assert!(matches!(commands.try_recv(), Ok(Command::Cancel)));
        }
    }

    #[test]
    fn full_seconds_discard_the_first_second_and_fractional_tail() {
        let mut trace = context();
        let mut event = header();
        let end = START + 15 * FREQUENCY + 5;
        for time in [START - 1, START, START + FREQUENCY - 1] {
            event.TimeStamp = time;
            assert!(trace.bucket(&event).is_none());
        }
        // Deliberately out of timestamp order.
        for time in [
            end - 1,
            START + 2 * FREQUENCY,
            START + FREQUENCY,
            START + 2 * FREQUENCY - 1,
        ] {
            event.TimeStamp = time;
            trace.bucket(&event).unwrap().record(Some((CHAIN, 0)));
        }
        let measured = summarize(&trace.seconds, end - START, FREQUENCY, false).unwrap();
        assert_eq!(measured.fps, Fps { max_fps: 2, min_fps: 1 });
        assert_eq!(measured.mean, 1.5);
        assert!(summarize(&trace.seconds, 15 * FREQUENCY - 1, FREQUENCY, false).is_none());
        assert!(summarize(&trace.seconds, MAX_SECONDS as i64 + 1, 1, false).is_none());
    }

    #[test]
    fn only_zeros_between_retained_presents_count() {
        let mut counts = [Second::default(); 15];
        counts[3] = just_count(25);
        counts[5] = just_count(50);
        let measured = summarize(&counts, 15, 1, false).unwrap();
        assert_eq!(
            measured.fps,
            Fps {
                max_fps: 50,
                min_fps: 0
            }
        );
        assert_eq!(measured.mean, 25.0);
        assert!(
            summarize(&counts, 15, 1, true).is_none(),
            "ETW loss invalidates the run"
        );
        counts[5] = Second::default();
        assert_eq!(summarize(&counts, 15, 1, false).unwrap().fps.min_fps, 25);
        counts[3] = Second::default();
        assert!(summarize(&counts, 15, 1, false).is_none());
    }

    #[test]
    fn filters_by_pid_provider_and_start_event() {
        let mut trace = context();
        let mut event = header();
        event.ProcessId += 1;
        assert!(trace.bucket(&event).is_none());
        event.ProcessId = PID;
        event.EventDescriptor.Id = 43; // Present_Stop
        assert!(trace.bucket(&event).is_none());
        event.EventDescriptor.Id = 56; // PresentMultiplaneOverlay_Stop
        assert!(trace.bucket(&event).is_none());
        event.EventDescriptor.Id = MPO_START;
        event.ProviderId = GUID::zeroed();
        assert!(trace.bucket(&event).is_none());
        event.ProviderId = DXGI;
        assert!(trace.bucket(&event).is_some());
    }

    #[test]
    fn decodes_32_and_64_bit_payloads_and_excludes_present_test() {
        let mut trace = context();
        let mut event = header();
        let mut data = [0; 12];
        data[..8].copy_from_slice(&CHAIN.to_le_bytes());
        trace.bucket(&event).unwrap().record(present_payload(&event, &data));

        event.EventDescriptor.Id = MPO_START;
        event.Flags = EVENT_HEADER_FLAG_32_BIT_HEADER as u16;
        data[..4].copy_from_slice(&(CHAIN as u32).to_le_bytes());
        data[4..8].copy_from_slice(&DXGI_PRESENT_TEST.0.to_le_bytes());
        let bucket = trace.bucket(&event).unwrap();
        bucket.record(present_payload(&event, &data[..8]));
        assert_eq!(bucket.count, 1);

        data[4..8].fill(0);
        bucket.record(present_payload(&event, &data[..8]));
        assert_eq!(bucket.count, 2);
        assert!(present_payload(&event, &data[..7]).is_none());
        event.EventDescriptor.Version = 1;
        assert!(present_payload(&event, &data).is_none());
    }

    #[test]
    fn ambiguous_swap_chains_and_invalid_payloads_reject_the_result() {
        let mut counts = [just_count(100); 15];
        counts[0].record(Some((CHAIN + 1, 0)));
        assert!(
            summarize(&counts, 15, 1, false).is_some(),
            "the first second is discarded"
        );
        counts[5].record(Some((CHAIN + 1, 0)));
        assert!(
            summarize(&counts, 15, 1, false).is_none(),
            "two chains in the same second"
        );
        counts[5] = Second {
            swap_chain: CHAIN + 1,
            ..just_count(100)
        };
        assert!(
            summarize(&counts, 15, 1, false).is_none(),
            "chains change across seconds"
        );
        counts[5] = just_count(100);
        counts[5].record(None);
        assert!(summarize(&counts, 15, 1, false).is_none());
    }

    #[test]
    fn coherence_uses_the_cs2_average_as_denominator_and_includes_the_boundary() {
        for (count, accepted) in [(84, false), (85, true), (100, true), (115, true), (116, false)] {
            let measured = summarize(&[just_count(count); 15], 15, 1, false).unwrap();
            assert_eq!(coherent(measured, 100.0).is_some(), accepted, "ETW mean {count}");
        }
        for average in [0.0, -100.0, f64::INFINITY, f64::NAN] {
            let measured = summarize(&[just_count(100); 15], 15, 1, false).unwrap();
            assert!(coherent(measured, average).is_none());
        }
    }

    #[test]
    fn finish_rejects_a_changed_pid_or_an_unavailable_result_without_waiting() {
        let (mut frames, _commands, send) = fake_capture();
        frames.ended = true;
        send.send(summarize(&[just_count(100); 15], 15, 1, false)).unwrap();
        assert!(frames.finish(PID + 1, 100.0).is_none());

        let (mut frames, _commands, _send) = fake_capture();
        frames.ended = true;
        assert!(frames.finish(PID, 100.0).is_none());
    }

    #[test]
    fn cancel_and_unwind_signal_the_controller() {
        for unwind in [false, true] {
            let (frames, commands, _send) = fake_capture();
            let stopped = std::panic::catch_unwind(move || {
                assert!(!unwind, "simulated round panic");
                frames.cancel();
            });
            assert_eq!(stopped.is_err(), unwind);
            assert!(matches!(commands.try_recv(), Ok(Command::Cancel)));
        }
    }

    /// Manual Windows smoke test in an elevated shell with anti-cheats closed.
    /// Set FREEBOOST_DXGI_PID and FREEBOOST_DXGI_AVG_FPS for an already-running
    /// single-swap-chain D3D11 workload with a known, stable FPS for 18 seconds.
    /// Run `cargo test --lib live_dxgi_frames -- --ignored --nocapture`.
    /// The test only listens to ETW and launches no workload.
    #[test]
    #[ignore = "requires elevation and an already-running D3D11 workload"]
    fn live_dxgi_frames() {
        let pid = std::env::var("FREEBOOST_DXGI_PID").unwrap().parse().unwrap();
        let avg = std::env::var("FREEBOOST_DXGI_AVG_FPS").unwrap().parse().unwrap();
        let mut frames = Frames::start(pid).expect("start DXGI capture");
        let wait = std::time::Instant::now();
        while frames.clock.ready.load(Ordering::Relaxed) == 0 {
            assert!(
                wait.elapsed() < Duration::from_secs(3),
                "DXGI capture never became ready"
            );
            thread::sleep(Duration::from_millis(10));
        }
        frames.observe(qpc(), true, Some(0)).unwrap();
        for _ in 0..18 {
            thread::sleep(Duration::from_secs(1));
            frames.observe(qpc(), true, Some(0)).unwrap();
        }
        frames.observe(qpc(), false, Some(0)).unwrap();
        let measured = frames.result.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
        let fps = coherent(measured, avg).expect("DXGI average within 15% of the workload average");
        println!("{fps:?}");
    }
}
