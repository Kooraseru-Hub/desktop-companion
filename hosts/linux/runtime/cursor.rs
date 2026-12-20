//! KWin-specific global cursor input. The overlay never accepts pointer focus.
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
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
}

/// Owns the cursor helper process and the most recently received sample.
pub struct Cursor {
    child: Child,
    input: Option<std::process::ChildStdin>,
    always_on_top: Option<bool>,
    latest: Arc<Mutex<Option<(Sample, Instant)>>>,
}
impl Cursor {
    /// Starts the installed cursor helper without giving the avatar pointer focus.
    ///
    /// # Errors
    /// Reports missing helper, pipe creation or reader-thread startup failure.
    pub fn start() -> Result<Self> {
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
        let latest = Arc::new(Mutex::new(None));
        let shared = latest.clone();
        std::thread::Builder::new()
            .name("cursor-input".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if let Ok(sample) = serde_json::from_str::<Sample>(&line) {
                        *shared.lock().unwrap() = Some((sample, Instant::now()));
                    }
                }
            })?;
        Ok(Self {
            child,
            input: Some(input),
            always_on_top: None,
            latest,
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
    pub(super) fn windows(&self) -> Option<Vec<super::panels::WindowRect>> {
        self.latest
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .and_then(|(sample, _)| sample.windows.clone())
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
