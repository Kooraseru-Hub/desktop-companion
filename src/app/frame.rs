//! User-selected logical output coordinates; never inferred as the whole desktop.
#[cfg(target_os = "linux")]
use anyhow::{Result, ensure};
use serde::Deserialize;
#[cfg(target_os = "linux")]
use serde::Serialize;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Frame {
    pub output: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub enabled: bool,
    #[serde(default)]
    pub foot_ik: Option<bool>,
    #[serde(default)]
    pub mouse_tracking: Option<bool>,
    #[serde(default)]
    pub look_transition: Option<f32>,
}
#[cfg(target_os = "linux")]
impl Frame {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.look_transition
                .is_none_or(|v| v.is_finite() && (0.2..=3.0).contains(&v)),
            "look transition must be 0.2–3.0 seconds"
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
    #[cfg(target_os = "linux")]
    pub fn path() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
                .join("desktop-companion/frame.json"),
        )
    }
    #[cfg(target_os = "linux")]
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

/// Independent behavior state: animation consumes its blend, heading and phase;
/// optional IK never determines whether or how the character walks.
#[derive(Deserialize)]
struct Behavior {
    speed: f32,
    stride: f32,
    idle_min: f32,
    idle_max: f32,
    distance_min: f32,
    distance_max: f32,
    turn_seconds: f32,
    blend_seconds: f32,
    minimum_span: f32,
    reference_pixels_per_meter: f32,
}
#[derive(Clone, Copy, Debug)]
enum Phase {
    Idle(f32),
    Walking(f32),
    Returning,
}
pub struct Walk {
    pub x: f32,
    pub distance: f32,
    pub direction: f32,
    pub moving: bool,
    pub reset: bool,
    pub yaw: f32,
    pub blend: f32,
    pub cycle: f32,
    initialized: bool,
    phase: Phase,
    random: u64,
    behavior: Behavior,
    scale: f32,
    period: Option<f32>,
    forced: Option<f32>,
}
impl Default for Walk {
    fn default() -> Self {
        Self {
            x: 0.0,
            distance: 0.0,
            direction: 1.0,
            moving: false,
            reset: false,
            yaw: 0.0,
            blend: 0.0,
            cycle: 0.0,
            initialized: false,
            phase: Phase::Idle(0.5),
            random: 0x18a5b70c6e341f29,
            behavior: serde_json::from_str(include_str!("../assets/locomotion.json"))
                .expect("locomotion settings"),
            scale: 1.0,
            period: None,
            forced: None,
        }
    }
}
impl Walk {
    pub fn configure_motion(&mut self, pixels_per_meter: f32, duration: f32) {
        self.scale = self.behavior.reference_pixels_per_meter / pixels_per_meter;
        self.period = Some(duration);
    }
    pub fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Idle(_) => "idle",
            Phase::Walking(_) if self.blend >= 1.0 => "walking",
            _ => "turning",
        }
    }
    fn random_between(&mut self, min: f32, max: f32) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        min + (max - min) * ((self.random >> 40) as f32 / 16777216.0)
    }
    pub fn advance(&mut self, dt: f32, span: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let span = span.max(0.0);
        self.reset = false;
        self.moving = false;
        if !self.initialized {
            self.x = span * 0.5;
            self.initialized = true;
            self.reset = true;
        }
        let clamped = self.x.clamp(0.0, span);
        if clamped != self.x {
            self.x = clamped;
            self.reset = true;
            self.phase = Phase::Returning;
        }
        if span < self.behavior.minimum_span {
            self.phase = Phase::Returning;
        }
        match self.phase {
            Phase::Idle(time) if time <= dt && span >= self.behavior.minimum_span => {
                let edge = 0.048 * self.scale; // Mate's 12 logical pixel edge threshold.
                self.direction = if let Some(direction) = self.forced.take() {
                    direction
                } else if self.x <= edge {
                    1.0
                } else if self.x >= span - edge || self.random_between(0.0, 1.0) < 0.5 {
                    -1.0
                } else {
                    1.0
                };
                let length = self
                    .random_between(self.behavior.distance_min, self.behavior.distance_max)
                    * self.scale;
                self.cycle = 0.0;
                self.phase = Phase::Walking(length);
            }
            Phase::Idle(time) => self.phase = Phase::Idle((time - dt).max(0.0)),
            Phase::Walking(remaining) => {
                let available = if self.direction > 0.0 {
                    span - self.x
                } else {
                    self.x
                };
                let travel = (dt * self.behavior.speed * self.scale)
                    .min(remaining)
                    .min(available)
                    .max(0.0);
                self.x = (self.x + self.direction * travel).clamp(0.0, span);
                self.distance += travel;
                self.moving = travel > 0.0;
                if available <= travel + 0.0001 {
                    self.forced = Some(-self.direction);
                }
                if remaining <= travel + 0.0001 || available <= travel + 0.0001 {
                    self.phase = Phase::Returning;
                } else {
                    self.phase = Phase::Walking(remaining - travel);
                }
            }
            Phase::Returning => {
                if self.blend <= 0.0 {
                    let delay = self.random_between(self.behavior.idle_min, self.behavior.idle_max);
                    self.phase = Phase::Idle(delay);
                }
            }
        }
        if matches!(self.phase, Phase::Walking(_)) {
            self.blend = (self.blend + dt / self.behavior.turn_seconds).min(1.0);
        } else {
            self.blend = (self.blend - dt / self.behavior.blend_seconds).max(0.0);
        }
        // Source controller transitions blend the directional root pose, not a
        // separate frozen pivot. Window/path movement starts with WalkLeft/Right.
        self.yaw = self.direction * std::f32::consts::FRAC_PI_2 * self.blend;
        if self.blend > 0.0 {
            self.cycle = (self.cycle
                + dt / self
                    .period
                    .unwrap_or(self.behavior.stride / self.behavior.speed))
            .rem_euclid(1.0);
        }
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
        let mut idle_frames = 0;
        let mut walking_frames = 0;
        let mut turning_frames = 0;
        for case in cases {
            for _ in 0..case.steps {
                let previous = (walk.x, walk.yaw, walk.initialized, walk.cycle);
                walk.advance(1.0 / 30.0, case.width);
                match walk.phase {
                    Phase::Idle(_) => {
                        idle_frames += 1;
                        if previous.2 && !walk.reset {
                            assert_eq!(walk.x, previous.0);
                        }
                    }
                    Phase::Returning => {
                        turning_frames += 1;
                        if walk.blend > 0.0 && !walk.reset {
                            assert_ne!(
                                walk.cycle, previous.3,
                                "stepping must continue through turns"
                            );
                        }
                        if previous.2 && !walk.reset {
                            assert!((walk.yaw - previous.1).abs() < 0.15);
                        }
                    }
                    Phase::Walking(_) => {
                        walking_frames += 1;
                        assert!(
                            (walk.yaw - walk.direction * std::f32::consts::FRAC_PI_2 * walk.blend)
                                .abs()
                                < 0.001
                        );
                    }
                }
                assert!(walk.x >= 0.0 && walk.x <= case.width);
                assert!(walk.distance.is_finite());
            }
        }
        assert!(idle_frames > 0 && walking_frames > 0 && turning_frames > 0);
    }
}
