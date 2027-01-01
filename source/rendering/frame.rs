//! Linux output selection and validated runtime frame messages.
use crate::app::navigation::Behavior;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde::Serialize;
use std::path::PathBuf;

/// Validated output-local roaming region and native control settings in logical pixels.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Frame {
    pub output: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub enabled: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub foot_ik: Option<bool>,
    #[serde(default)]
    pub drag_gravity: Option<f32>,
    #[serde(default)]
    pub dance_lock_x: bool,
    #[serde(default)]
    pub dance_lock_y: bool,
    #[serde(default)]
    pub dance_lock_z: bool,
    #[serde(default)]
    pub debug_ik: bool,
    #[serde(default)]
    pub debug_skeleton: bool,
    #[serde(default)]
    pub debug_gaze: bool,
    #[serde(default)]
    pub avatar_scale: Option<f32>,
    #[serde(default)]
    pub locomotion: Option<Behavior>,
    #[serde(default)]
    pub mouse_tracking: Option<bool>,
    #[serde(default)]
    pub look_transition: Option<f32>,
}
impl Frame {
    /// Checks region dimensions, output identity and optional control ranges.
    ///
    /// # Errors
    /// Rejects malformed regions or unusable control values.
    pub fn validate(&self) -> Result<()> {
        if let Some(behavior) = &self.locomotion {
            behavior.validate()?;
        }
        ensure!(
            self.avatar_scale
                .is_none_or(|v| v.is_finite() && (0.25..=2.0).contains(&v)),
            "avatar scale must be 0.25–2.0"
        );
        ensure!(
            self.look_transition
                .is_none_or(|v| v.is_finite() && (0.2..=3.0).contains(&v)),
            "look transition must be 0.2–3.0 seconds"
        );
        ensure!(
            self.drag_gravity
                .is_none_or(|v| v.is_finite() && (0.0..=3.0).contains(&v)),
            "drag gravity must be 0.0–3.0"
        );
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
    /// Resolves the low-frequency frame message in the current user runtime directory.
    pub fn path() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
                .join("desktop-companion/frame.json"),
        )
    }
    /// Reads and validates an optional runtime frame update.
    ///
    /// # Errors
    /// Reports I/O errors, oversized messages or invalid frame values.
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
