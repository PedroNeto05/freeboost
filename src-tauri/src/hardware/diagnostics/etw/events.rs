//! Windows classic ETW payloads: PerfInfo DPC/ISR and Image_Load v2.
//! See Microsoft Learn's DPC, ISR and Image_Load MOF schemas and PerfView's KernelTraceEventParser.
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::System::Diagnostics::Etw::{
    EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_HEADER_FLAG_64_BIT_HEADER, EVENT_RECORD, EVENT_TRACE_LOGFILEW,
};
use windows::core::GUID;

use super::{DriverTiming, TraceReading, TraceState};

const PERF_INFO: GUID = GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc);
const IMAGE: GUID = GUID::from_u128(0x2cb15d1d_5fc1_11d2_abe1_00a0c911f518);
const MAX_SAMPLES: usize = 500_000;
const MAX_IMAGE_EVENTS: usize = 4096;

#[derive(Clone, Copy)]
struct Sample {
    routine: u64,
    start: i64,
    end: i64,
}

struct Image {
    size: u64,
    name: String,
}

enum ImageChange {
    Load(Image),
    Unload,
    StartRundown(Image),
    EndRundown(Image),
}

struct ImageEvent {
    base: u64,
    time: i64,
    change: ImageChange,
}

#[derive(Default)]
pub(super) struct Events {
    samples: Vec<Sample>,
    images: Vec<ImageEvent>,
    incomplete: bool,
}

fn address(bytes: &[u8], offset: usize, pointer_bytes: usize) -> Option<u64> {
    match pointer_bytes {
        4 => Some(u64::from(u32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))),
        8 => Some(u64::from_le_bytes(bytes.get(offset..offset + 8)?.try_into().ok()?)),
        _ => None,
    }
}

fn sample(bytes: &[u8], pointer_bytes: usize, end: i64) -> Option<Sample> {
    let start = i64::from_le_bytes(bytes.get(..8)?.try_into().ok()?);
    let routine = address(bytes, 8, pointer_bytes)?;
    (start > 0 && end >= start && routine != 0).then_some(Sample { routine, start, end })
}

fn driver_name(bytes: &[u8]) -> Option<String> {
    let mut name = Vec::new();
    for &chunk in bytes.as_chunks::<2>().0 {
        let c = u16::from_le_bytes(chunk);
        match c {
            0 => {
                let name = String::from_utf16(&name).ok()?.to_ascii_lowercase();
                return (name.ends_with(".sys") && name.len() > 4).then_some(name);
            }
            47 | 92 => name.clear(), // Only keep the basename.
            _ => name.push(c),
        }
    }
    None
}

fn image_event(bytes: &[u8], pointer_bytes: usize, opcode: u8, time: i64) -> Option<ImageEvent> {
    let base = address(bytes, 0, pointer_bytes)?;
    // Kernel virtual addresses only. Avoid even decoding user-mode image names.
    if base < (1 << (pointer_bytes * 8 - 1)) {
        return None;
    }
    if pointer_bytes == 4 {
        let offset = pointer_bytes * 2;
        let pid = u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?);
        if !matches!(pid, 0 | 4) {
            return None;
        }
    }
    let change = if opcode == 2 {
        ImageChange::Unload
    } else {
        let size = address(bytes, pointer_bytes, pointer_bytes)?;
        let name = driver_name(bytes.get(32 + 3 * pointer_bytes..)?)?;
        if size == 0 || base.checked_add(size).is_none() {
            return None;
        }
        let image = Image { size, name };
        match opcode {
            3 => ImageChange::StartRundown(image),
            4 => ImageChange::EndRundown(image),
            10 => ImageChange::Load(image),
            _ => return None,
        }
    };
    Some(ImageEvent { base, time, change })
}

fn resolve(images: &BTreeMap<u64, Image>, routine: u64) -> Option<&str> {
    let (&base, image) = images.range(..=routine).next_back()?;
    (routine - base < image.size).then_some(&image.name)
}

impl Events {
    pub(super) fn summarize(mut self, start: i64, end: i64, frequency: i64, lost: bool) -> TraceReading {
        // Rundown lists modules already there. An end-rundown entry can fill in a missing
        // start-rundown entry only if no load/unload was observed at that base.
        let changed: HashSet<_> = self
            .images
            .iter()
            .filter_map(|event| {
                matches!(event.change, ImageChange::Load(_) | ImageChange::Unload).then_some(event.base)
            })
            .collect();
        self.images.sort_by_key(|event| event.time);
        let mut images = BTreeMap::new();
        let mut updates = Vec::new();
        for event in self.images {
            match event.change {
                ImageChange::StartRundown(image) => {
                    images.insert(event.base, image);
                }
                ImageChange::EndRundown(image) if !changed.contains(&event.base) => {
                    images.entry(event.base).or_insert(image);
                }
                ImageChange::EndRundown(_) => {}
                _ => updates.push(event),
            }
        }
        let image_data_present = !images.is_empty() || updates.iter().any(|e| matches!(e.change, ImageChange::Load(_)));
        self.samples.sort_unstable_by_key(|sample| sample.start);
        let mut updates = updates.into_iter().peekable();
        let mut stats: BTreeMap<String, (i64, u64)> = BTreeMap::new();
        for sample in self.samples.into_iter().filter(|s| s.start >= start && s.end <= end) {
            while let Some(event) = updates.next_if(|event| event.time <= sample.start) {
                match event.change {
                    ImageChange::Load(image) => {
                        images.insert(event.base, image);
                    }
                    ImageChange::Unload => {
                        images.remove(&event.base);
                    }
                    _ => {}
                }
            }
            if let Some(name) = resolve(&images, sample.routine) {
                let ticks = sample.end - sample.start;
                if let Some((max, total)) = stats.get_mut(name) {
                    *max = (*max).max(ticks);
                    *total = total.saturating_add(ticks as u64);
                } else {
                    stats.insert(name.into(), (ticks, ticks as u64));
                }
            }
        }
        let us_per_tick = 1_000_000.0 / frequency as f64;
        let mut drivers: Vec<_> = stats
            .into_iter()
            .map(|(driver, (max, total))| DriverTiming {
                driver,
                max_us: max as f64 * us_per_tick,
                total_us: total as f64 * us_per_tick,
            })
            .collect();
        drivers.sort_by(|a, b| {
            b.max_us
                .total_cmp(&a.max_us)
                .then_with(|| b.total_us.total_cmp(&a.total_us))
        });
        TraceReading {
            state: TraceState::Measured,
            drivers,
            incomplete: self.incomplete || lost || !image_data_present,
        }
    }
}

pub(super) struct Context {
    abort: Arc<AtomicBool>,
    events: Events,
}

impl Context {
    pub(super) fn new(abort: Arc<AtomicBool>) -> Self {
        Self {
            abort,
            events: Events::default(),
        }
    }

    pub(super) fn finish(self) -> Option<Events> {
        (!self.abort.load(Ordering::Relaxed)).then_some(self.events)
    }

    fn record(&mut self, record: &EVENT_RECORD) {
        let header = &record.EventHeader;
        let opcode = header.EventDescriptor.Opcode;
        let perf = header.ProviderId == PERF_INFO && matches!(opcode, 50 | 66..=69);
        let image = header.ProviderId == IMAGE && matches!(opcode, 2..=4 | 10);
        if (!perf && !image) || self.abort.load(Ordering::Relaxed) {
            return;
        }
        let flags = u32::from(header.Flags);
        let pointer_bytes = match flags & (EVENT_HEADER_FLAG_32_BIT_HEADER | EVENT_HEADER_FLAG_64_BIT_HEADER) {
            EVENT_HEADER_FLAG_32_BIT_HEADER => 4,
            EVENT_HEADER_FLAG_64_BIT_HEADER => 8,
            _ => 0,
        };
        if pointer_bytes == 0 || header.EventDescriptor.Version < 2 || record.UserData.is_null() {
            self.events.incomplete = true;
            return;
        }
        // SAFETY: ETW owns this payload for the duration of the callback and supplies its byte count.
        let bytes =
            unsafe { std::slice::from_raw_parts(record.UserData.cast::<u8>(), usize::from(record.UserDataLength)) };
        if perf {
            if self.events.samples.len() == MAX_SAMPLES {
                self.events.incomplete = true;
            } else if let Some(sample) = sample(bytes, pointer_bytes, header.TimeStamp) {
                self.events.samples.push(sample);
            } else {
                self.events.incomplete = true;
            }
        } else if let Some(image) = image_event(bytes, pointer_bytes, opcode, header.TimeStamp) {
            if self.events.images.len() == MAX_IMAGE_EVENTS {
                self.events.incomplete = true;
            } else {
                self.events.images.push(image);
            }
        }
    }
}

pub(super) unsafe extern "system" fn event_callback(record: *mut EVENT_RECORD) {
    // SAFETY: ProcessTrace supplies EVENT_RECORD and the context set in the logfile.
    let Some(record) = (unsafe { record.as_ref() }) else {
        return;
    };
    let Some(context) = (unsafe { record.UserContext.cast::<Context>().as_mut() }) else {
        return;
    };
    // Never unwind through the Windows ABI. The controller sees abort and stops the logger.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| context.record(record))).is_err() {
        context.abort.store(true, Ordering::Relaxed);
    }
}

pub(super) unsafe extern "system" fn buffer_callback(log: *mut EVENT_TRACE_LOGFILEW) -> u32 {
    // SAFETY: ProcessTrace supplies EVENT_TRACE_LOGFILEW and the context set in it.
    let Some(log) = (unsafe { log.as_ref() }) else { return 0 };
    let Some(context) = (unsafe { log.Context.cast::<Context>().as_mut() }) else {
        return 0;
    };
    context.events.incomplete |= log.EventsLost != 0;
    u32::from(!context.abort.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classic_image_rundown_and_dpc_payloads() {
        let base = 0xffff_f801_0010_0000_u64;
        let mut image = vec![0; 56];
        image[..8].copy_from_slice(&base.to_le_bytes());
        image[8..16].copy_from_slice(&8192_u64.to_le_bytes());
        image.extend(
            r"\SystemRoot\System32\drivers\Net.SYS"
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
        let mut dpc = 105_i64.to_le_bytes().to_vec();
        dpc.extend((base + 8191).to_le_bytes());
        let events = Events {
            samples: vec![sample(&dpc, 8, 120).unwrap()],
            images: vec![image_event(&image, 8, 3, 100).unwrap()],
            incomplete: false,
        };
        let result = events.summarize(100, 150, 1_000_000, false);
        assert_eq!(result.drivers[0].driver, "net.sys");
        assert_eq!(result.drivers[0].max_us, 15.0);
        assert_eq!(result.drivers[0].total_us, 15.0);
        assert!(!result.incomplete);
        assert!(sample(&dpc[..10], 8, 120).is_none());
        image[..8].copy_from_slice(&0x1000_u64.to_le_bytes());
        assert!(image_event(&image, 8, 3, 100).is_none(), "user-mode image");
    }

    #[test]
    fn maps_half_open_ranges_and_does_not_attribute_unloaded_or_reused_addresses() {
        let image = |name: &str| Image {
            size: 16,
            name: name.into(),
        };
        let image_event = |time, change| ImageEvent {
            base: 100,
            time,
            change,
        };
        let sample = |routine, start, end| Sample { routine, start, end };
        let events = Events {
            images: vec![
                image_event(10, ImageChange::StartRundown(image("old.sys"))),
                image_event(25, ImageChange::Unload),
                image_event(35, ImageChange::Load(image("new.sys"))),
                image_event(50, ImageChange::EndRundown(image("new.sys"))),
            ],
            samples: vec![
                sample(115, 40, 43),
                sample(100, 15, 20),
                sample(116, 13, 24),
                sample(103, 27, 34),
                sample(110, 45, 49),
            ],
            incomplete: false,
        };
        let result = events.summarize(10, 50, 1_000_000, false);
        let rows: Vec<_> = result
            .drivers
            .iter()
            .map(|d| (d.driver.as_str(), d.max_us, d.total_us))
            .collect();
        assert_eq!(rows, [("old.sys", 5.0, 5.0), ("new.sys", 4.0, 7.0)]);
    }
}
