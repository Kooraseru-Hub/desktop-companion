//! User-selected logical output coordinates; never inferred as the whole desktop.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Frame {
    pub output: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub enabled: bool,
}
impl Frame {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.x >= 0 && self.y >= 0,
            "frame origin must be output-local and nonnegative"
        );
        ensure!(
            (64..=8192).contains(&self.width) && (64..=8192).contains(&self.height),
            "frame dimensions must be 64..8192 logical pixels"
        );
        ensure!(
            !self.output.is_empty() && self.output.len() < 256,
            "frame needs an output name"
        );
        Ok(())
    }
    pub fn path() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
                .join("desktop-companion/frame.json"),
        )
    }
    pub fn read() -> Result<Option<Self>> {
        let Some(path) = Self::path() else {
            return Ok(None);
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(bytes.len() < 4096, "frame message too large");
        let frame: Self = serde_json::from_slice(&bytes)?;
        frame.validate()?;
        Ok(Some(frame))
    }
}

/// Continuous, distance-driven travel. Resizing clamps the body into the new
/// range immediately; the next gait sample replants its feet after that warp.
#[derive(Default)]
pub struct Walk {
    pub x: f32,
    pub distance: f32,
    pub direction: f32,
    pub moving: bool,
    pub reset: bool,
    initialized: bool,
}
impl Walk {
    pub fn advance(&mut self, dt: f32, span: f32) {
        self.reset = false;
        if !self.initialized {
            self.x = span * 0.5;
            self.direction = 1.0;
            self.initialized = true;
            self.reset = true;
        }
        let clamped = self.x.clamp(0.0, span.max(0.0));
        if (clamped - self.x).abs() > 0.0001 {
            self.reset = true;
            self.x = clamped;
        }
        self.moving = span > 0.12;
        if !self.moving {
            return;
        }
        let travel = dt.clamp(0.0, 0.1) * 0.16;
        let next = self.x + self.direction * travel;
        if next > span || next < 0.0 {
            self.x = next.clamp(0.0, span);
            self.direction = -self.direction;
            self.reset = true;
        } else {
            self.x = next;
        }
        self.distance += travel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Deserialize)]
    struct Case {
        width: f32,
        steps: usize,
    }
    #[test]
    fn walking_stays_inside_resized_frames() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("../tests/frames.json")).unwrap();
        let mut walk = Walk::default();
        for case in cases {
            for _ in 0..case.steps {
                walk.advance(1.0 / 30.0, case.width);
                assert!(walk.x >= 0.0 && walk.x <= case.width);
                assert!(walk.distance.is_finite());
            }
        }
    }
}
