//! Per-invocation progress. Dropped webviews and failed sends never affect the work.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::Webview;
use tauri::ipc::{Channel, JavaScriptChannelId};

const INTERVAL: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Update {
    operation: &'static str,
    stage_index: usize,
    stage_total: usize,
    stage: Option<&'static str>,
    percent: Option<f32>,
    items_done: Option<usize>,
    items_total: Option<usize>,
    files_done: Option<u64>,
}

pub(crate) struct Reporter {
    channel: Option<Channel<Update>>,
    update: Update,
    last: Option<(Instant, Update)>,
}

impl Reporter {
    pub(crate) fn new(operation: &'static str, channel: Option<Channel<Update>>) -> Self {
        Self {
            channel,
            update: Update {
                operation,
                stage_index: 1,
                stage_total: 1,
                stage: None,
                percent: None,
                items_done: None,
                items_total: None,
                files_done: None,
            },
            last: None,
        }
    }

    pub(crate) fn optional(operation: &'static str, channel: Option<JavaScriptChannelId>, webview: Webview) -> Self {
        Self::new(operation, channel.map(|id| id.channel_on(webview)))
    }

    pub(crate) fn stage(&mut self, index: usize, total: usize, name: &'static str) {
        if self.update.stage_index == index && self.update.stage_total == total && self.update.stage == Some(name) {
            return;
        }
        self.update = Update {
            stage_index: index,
            stage_total: total,
            stage: Some(name),
            percent: None,
            items_done: None,
            items_total: None,
            files_done: None,
            ..self.update
        };
        self.publish(true);
    }

    pub(crate) fn percent(&mut self, value: f32) {
        if (0.0..=100.0).contains(&value) && self.update.percent.is_none_or(|old| value >= old) {
            self.update.percent = Some(value);
            self.publish(self.last.is_none_or(|(_, update)| update.percent.is_none()));
        }
    }

    pub(crate) fn items(&mut self, done: usize, total: usize) {
        self.update.items_done = Some(done);
        self.update.items_total = Some(total);
        self.publish(done == total || self.last.is_none_or(|(_, update)| update.items_total.is_none()));
    }

    pub(crate) fn files(&mut self, count: u64) {
        let done = self.update.files_done.unwrap_or(0);
        self.update.files_done = Some(done + count);
        self.publish(self.last.is_none_or(|(_, update)| update.files_done.is_none()));
    }

    #[cfg(test)]
    pub(crate) fn item_counts(&self) -> (Option<usize>, Option<usize>) {
        (self.update.items_done, self.update.items_total)
    }

    fn publish(&mut self, force: bool) {
        if self.channel.is_some()
            && let Some(update) = self.take_update(Instant::now(), force)
        {
            let _ = self.channel.as_ref().unwrap().send(update);
        }
    }

    fn take_update(&mut self, now: Instant, force: bool) -> Option<Update> {
        if self
            .last
            .is_some_and(|(time, value)| value == self.update || (!force && now.duration_since(time) < INTERVAL))
        {
            return None;
        }
        self.last = Some((now, self.update));
        Some(self.update)
    }
}

#[cfg(test)]
type CapturedUpdates = std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>;

#[cfg(test)]
pub(crate) fn capture() -> (Reporter, CapturedUpdates) {
    let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = received.clone();
    let channel = Channel::new(move |body| {
        let tauri::ipc::InvokeResponseBody::Json(json) = body else {
            panic!("expected JSON")
        };
        captured.lock().unwrap().push(serde_json::from_str(&json).unwrap());
        Ok(())
    });
    (Reporter::new("test", Some(channel)), received)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttles_changes_and_never_sends_duplicates() {
        let mut reporter = Reporter::new("cleanup", None);
        let now = Instant::now();
        reporter.items(0, 40);
        assert_eq!(reporter.take_update(now, false).unwrap().items_done, Some(0));
        reporter.items(11, 40);
        assert_eq!(reporter.take_update(now, false), None);
        reporter.items(12, 40);
        assert_eq!(
            reporter.take_update(now + INTERVAL, false).unwrap().items_done,
            Some(12)
        );
        assert_eq!(reporter.take_update(now + INTERVAL * 2, true), None);
    }

    #[test]
    fn stage_changes_reset_percent_and_old_readings_cannot_move_it_backwards() {
        let mut reporter = Reporter::new("repair", None);
        reporter.stage(1, 2, "dism");
        reporter.percent(81.3);
        reporter.percent(40.0);
        reporter.percent(101.0);
        assert_eq!(reporter.update.percent, Some(81.3));
        reporter.stage(2, 2, "sfc");
        assert_eq!(reporter.update.percent, None);
        reporter.percent(12.0);
        assert_eq!(reporter.update.percent, Some(12.0));
    }

    #[test]
    fn repeated_percent_publishes_a_throttled_reading_after_the_interval() {
        let (mut reporter, updates) = capture();
        reporter.percent(80.0);
        let (_, published) = reporter.last.unwrap();
        reporter.last = Some((Instant::now() + Duration::from_secs(60), published));
        reporter.percent(90.0);
        assert_eq!(updates.lock().unwrap().len(), 1);

        reporter.last = Some((Instant::now() - INTERVAL, published));
        reporter.percent(90.0);
        reporter.percent(90.0);
        let updates = updates.lock().unwrap();
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0]["percent"], 80.0);
        assert_eq!(updates[1]["percent"], 90.0);
    }

    #[test]
    fn send_failure_cannot_interrupt_a_reporter() {
        let channel = Channel::new(|_| Err(std::io::Error::other("gone").into()));
        let mut reporter = Reporter::new("repair", Some(channel));
        reporter.stage(1, 2, "dism");
        reporter.percent(20.0);
        reporter.stage(2, 2, "sfc");
        assert_eq!(reporter.update.stage_index, 2);
    }
}
