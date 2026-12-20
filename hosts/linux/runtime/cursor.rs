//! KWin-specific global cursor input. The overlay never accepts pointer focus.
use anyhow::{Context, Result};
use calloop::ping::Ping;
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
/// Finite global cursor coordinates supplied by the KDE integration.
#[derive(Clone, Copy, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
#[derive(Deserialize)]
struct Sample {
    x: Option<f32>,
    y: Option<f32>,
    #[serde(default)]
    windows: Option<Vec<super::panels::WindowRect>>,
    #[serde(default, rename = "windowsUpdatedAt")]
    windows_updated_at: Option<u64>,
    #[serde(default, rename = "windowsReceivedAt")]
    windows_received_at: Option<u64>,
    #[serde(default, rename = "windowsRevision")]
    windows_revision: Option<u64>,
    #[serde(skip)]
    windows_accepted_at: Option<Instant>,
}

pub(super) struct WindowSnapshot {
    pub(super) windows: Vec<super::panels::WindowRect>,
    pub(super) revision: Option<u64>,
    updated_at: Option<u64>,
    helper_received_at: Option<u64>,
    accepted_at: Option<Instant>,
    consumed_at: Instant,
}

/// Owns the cursor helper process and the most recently received sample.
pub struct Cursor {
    child: Child,
    input: Option<std::process::ChildStdin>,
    always_on_top: Option<bool>,
    latest: Arc<Mutex<Option<(Sample, Instant)>>>,
    trace_enabled: bool,
    last_traced_window_revision: Option<u64>,
}
impl Cursor {
    /// Starts the installed cursor helper without giving the avatar pointer focus.
    ///
    /// # Errors
    /// Reports missing helper, pipe creation or reader-thread startup failure.
    pub fn start(wake: Option<Ping>) -> Result<Self> {
        let helper = std::env::current_exe()?
            .parent()
            .context("executable directory missing")?
            .join("companion-cursor");
        let helper = if helper.is_file() {
            helper
        } else {
            crate::app::preferences::root()?.join("installation/bin/companion-cursor")
        };
        let mut child = Command::new(helper)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("starting KWin cursor bridge")?;
        let output = child.stdout.take().context("cursor pipe missing")?;
        let input = child.stdin.take().context("cursor command pipe missing")?;
        let latest: Arc<Mutex<Option<(Sample, Instant)>>> = Arc::new(Mutex::new(None));
        let shared = latest.clone();
        std::thread::Builder::new()
            .name("cursor-input".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if let Ok(mut sample) = serde_json::from_str::<Sample>(&line) {
                        let now = Instant::now();
                        sample.windows_accepted_at = sample.windows.as_ref().map(|_| now);
                        let mut latest = shared.lock().unwrap();
                        if let Some((current, received_at)) = latest.as_mut() {
                            if sample.x.is_some() {
                                current.x = sample.x;
                            }
                            if sample.y.is_some() {
                                current.y = sample.y;
                            }
                            let accepts_windows = sample.windows.is_some()
                                && sample.windows_revision.is_none_or(|revision| {
                                    revision > current.windows_revision.unwrap_or_default()
                                });
                            if accepts_windows {
                                if let Some(wake) = &wake
                                    && current.windows.as_deref().zip(sample.windows.as_deref()).is_none_or(|(previous, next)| {
                                        previous.len() != next.len()
                                            || previous.iter().zip(next).any(|(a, b)| !a.same_desktop_state(b))
                                    })
                                {
                                    wake.ping();
                                }
                                current.windows = sample.windows;
                                current.windows_updated_at = sample.windows_updated_at;
                                current.windows_received_at = sample.windows_received_at;
                                current.windows_revision = sample.windows_revision;
                                current.windows_accepted_at = sample.windows_accepted_at;
                            }
                            *received_at = now;
                        } else {
                            if let Some(wake) = &wake && sample.windows.is_some() {
                                wake.ping();
                            }
                            *latest = Some((sample, now));
                        }
                    }
                }
            })?;
        Ok(Self {
            child,
            input: Some(input),
            always_on_top: None,
            latest,
            trace_enabled: std::env::var_os("DESKTOP_COMPANION_TRACE_WINDOW_FOLLOW").is_some(),
            last_traced_window_revision: None,
        })
    }
    /// Applies KWin's Keep Above Others property to the renderer surface.
    pub fn set_always_on_top(&mut self, enabled: bool) -> Result<()> {
        if self.always_on_top == Some(enabled) {
            return Ok(());
        }
        let input = self.input.as_mut().context("cursor command pipe closed")?;
        writeln!(input, "{{\"alwaysOnTop\":{enabled}}}")?;
        input.flush()?;
        self.always_on_top = Some(enabled);
        Ok(())
    }
    /// Returns the latest cursor sample only while it remains within the freshness deadline.
    pub fn point(&self) -> Option<Point> {
        self.latest
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .and_then(|(sample, _)| {
                let (x, y) = (sample.x?, sample.y?);
                (x.is_finite() && y.is_finite()).then_some(Point { x, y })
            })
    }
    pub(super) fn windows(&self) -> Option<WindowSnapshot> {
        let latest = self.latest.lock().unwrap();
        let (sample, at) = latest.as_ref()?;
        if at.elapsed() >= Duration::from_secs(2) {
            return None;
        }
        Some(WindowSnapshot {
            windows: sample.windows.clone()?,
            revision: sample.windows_revision,
            updated_at: sample.windows_updated_at,
            helper_received_at: sample.windows_received_at,
            accepted_at: sample.windows_accepted_at,
            consumed_at: Instant::now(),
        })
    }

    /// Logs the revision used for attachment and clipping on this submission.
    pub(super) fn trace_window_submission(
        &mut self,
        snapshot: &WindowSnapshot,
        window_id: &str,
        submitted_at: Instant,
        update_elapsed: Duration,
        acquire_elapsed: Duration,
    ) {
        if !self.trace_enabled {
            return;
        }
        let (Some(revision), Some(event_ms), Some(helper_ms), Some(accepted_at)) = (
            snapshot.revision,
            snapshot.updated_at,
            snapshot.helper_received_at,
            snapshot.accepted_at,
        ) else {
            return;
        };
        if self.last_traced_window_revision == Some(revision) {
            return;
        }
        self.last_traced_window_revision = Some(revision);
        let submitted_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .saturating_sub(submitted_at.elapsed().as_millis());
        let target_event_ms = snapshot.windows.iter().find(|window| window.id == window_id)
            .and_then(|window| window.updated_at);
        let target_helper_ms = snapshot.windows.iter().find(|window| window.id == window_id)
            .and_then(|window| window.received_at);
        eprintln!(
            "Window follow trace: window={window_id} revision={revision} event_unix_ms={event_ms} helper_unix_ms={helper_ms} submit_unix_ms={submitted_unix_ms} target_event_unix_ms={target_event_ms:?} target_helper_unix_ms={target_helper_ms:?} accept_to_consume_us={} consume_to_submit_us={} scene_update_us={} surface_acquire_us={} early_acquire={}",
            (snapshot.consumed_at - accepted_at).as_micros(),
            (submitted_at - snapshot.consumed_at).as_micros(),
            update_elapsed.as_micros(),
            acquire_elapsed.as_micros(),
            std::env::var_os("DESKTOP_COMPANION_EXPERIMENT_EARLY_ACQUIRE").is_some(),
        );
    }
}
impl Drop for Cursor {
    fn drop(&mut self) {
        self.input.take();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_samples_keep_revision_and_stage_timestamps() {
        let sample: Sample = serde_json::from_str(
            r#"{"windowsRevision":7,"windowsUpdatedAt":100,"windowsReceivedAt":104,"windows":[{"id":"window-1","x":12,"y":34,"width":500,"height":300,"updatedAt":100,"receivedAt":104}]}"#,
        )
        .unwrap();

        assert_eq!(sample.windows_revision, Some(7));
        assert_eq!(sample.windows_updated_at, Some(100));
        assert_eq!(sample.windows_received_at, Some(104));
        let windows = sample.windows.unwrap();
        let window = &windows[0];
        assert_eq!(window.id, "window-1");
        assert_eq!(window.updated_at, Some(100));
        assert_eq!(window.received_at, Some(104));
    }
}
