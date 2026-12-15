//! KWin-specific global cursor input. The overlay never accepts pointer focus.
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader},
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
/// Owns the cursor helper process and the most recently received sample.
pub struct Cursor {
    child: Child,
    latest: Arc<Mutex<Option<(Point, Instant)>>>,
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
        let latest = Arc::new(Mutex::new(None));
        let shared = latest.clone();
        std::thread::Builder::new()
            .name("cursor-input".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if let Ok(point) = serde_json::from_str::<Point>(&line)
                        && point.x.is_finite()
                        && point.y.is_finite()
                    {
                        *shared.lock().unwrap() = Some((point, Instant::now()));
                    }
                }
            })?;
        Ok(Self { child, latest })
    }
    /// Returns the latest cursor sample only while it remains within the freshness deadline.
    pub fn point(&self) -> Option<Point> {
        self.latest
            .lock()
            .unwrap()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .map(|(p, _)| p)
    }
}
impl Drop for Cursor {
    fn drop(&mut self) {
        self.child.stdin.take();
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
