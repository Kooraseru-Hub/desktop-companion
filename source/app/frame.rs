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
#[cfg(target_os = "linux")]
impl Frame {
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
/// User-owned roaming preferences in logical pixels and seconds. Clip timing is separate.
#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    pub speed: f32,
    pub idle_min: f32,
    pub idle_max: f32,
    pub distance_min: f32,
    pub distance_max: f32,
    pub turn_seconds: f32,
    pub blend_seconds: f32,
}
impl Default for Behavior {
    fn default() -> Self {
        Self {
            speed: 200.0,
            idle_min: 10.0,
            idle_max: 20.0,
            distance_min: 250.0,
            distance_max: 550.0,
            turn_seconds: 1.0,
            blend_seconds: 0.5,
        }
    }
}
impl Behavior {
    /// Rejects non-finite values and impossible timing/range combinations before simulation.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            [
                self.speed,
                self.idle_min,
                self.idle_max,
                self.distance_min,
                self.distance_max,
                self.turn_seconds,
                self.blend_seconds
            ]
            .iter()
            .all(|v| v.is_finite()),
            "locomotion values must be finite"
        );
        anyhow::ensure!(
            (1.0..=2000.0).contains(&self.speed)
                && self.idle_min >= 0.1
                && self.idle_max >= self.idle_min
                && self.idle_max <= 3600.0,
            "invalid roaming speed or idle interval"
        );
        anyhow::ensure!(
            self.distance_min >= 1.0
                && self.distance_max >= self.distance_min
                && self.distance_max <= 8192.0,
            "invalid roaming distance range"
        );
        anyhow::ensure!(
            (0.1..=5.0).contains(&self.turn_seconds) && (0.1..=5.0).contains(&self.blend_seconds),
            "transition timing must be 0.1–5 seconds"
        );
        Ok(())
    }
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
    yaw_velocity: f32,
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
            yaw_velocity: 0.0,
            blend: 0.0,
            cycle: 0.0,
            initialized: false,
            phase: Phase::Idle(0.5),
            random: 0x18a5b70c6e341f29,
            behavior: Behavior::default(),
            scale: 1.0,
            period: None,
            forced: None,
        }
    }
}
impl Walk {
    /// Rebases world placement when visual scale changes, keeping the logical
    /// horizontal center fixed unless the new frame bounds require clipping.
    #[cfg(any(target_os = "linux", test))]
    pub fn rescale(&mut self, old_scale: f32, new_scale: f32, vertical: f32, frame_width: f32) {
        let old_ppm = 560.0 * old_scale / vertical;
        let new_ppm = 560.0 * new_scale / vertical;
        let center = self.x * old_ppm + 240.0 * old_scale;
        let left =
            (center - 240.0 * new_scale).clamp(0.0, (frame_width - 480.0 * new_scale).max(0.0));
        self.x = left / new_ppm;
    }
    pub fn configure_motion(&mut self, pixels_per_meter: f32, duration: f32) {
        self.scale = 1.0 / pixels_per_meter;
        self.period = Some(duration);
    }
    /// Applies validated preferences without resetting the current path, pose phase, or turn velocity.
    pub fn configure_behavior(&mut self, behavior: Behavior) -> anyhow::Result<()> {
        behavior.validate()?;
        self.behavior = behavior;
        Ok(())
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
        if span < 40.0 * self.scale {
            self.phase = Phase::Returning;
        }
        match self.phase {
            Phase::Idle(time) if time <= dt && span >= 40.0 * self.scale => {
                let edge = 12.0 * self.scale; // Mate's 12 logical pixel edge threshold.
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
        let target = self.direction * std::f32::consts::FRAC_PI_2 * self.blend;
        // Keep angular velocity through enter/exit reversals rather than directly
        // assigning the root angle from a changing animation blend weight.
        let omega = 18.0;
        let offset = self.yaw - target;
        let change = (self.yaw_velocity + omega * offset) * dt;
        let decay = (-omega * dt).exp();
        self.yaw = target + (offset + change) * decay;
        self.yaw_velocity = (self.yaw_velocity - omega * change) * decay;
        if self.blend > 0.0 {
            self.cycle = (self.cycle + dt / self.period.unwrap_or(1.0)).rem_euclid(1.0);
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
        pixels_per_meter: f32,
        duration: f32,
    }
    #[derive(Deserialize)]
    struct ScaleCase {
        x: f32,
        old: f32,
        new: f32,
        vertical: f32,
        width: f32,
        bounded: bool,
    }
    #[test]
    fn scaling_preserves_horizontal_center_until_frame_bounds_require_clamping() {
        let cases: Vec<ScaleCase> = serde_json::from_str(include_str!("tests/scale.json")).unwrap();
        for case in cases {
            let mut walk = Walk {
                x: case.x,
                ..Default::default()
            };
            let before = walk.x * 560.0 * case.old / case.vertical + 240.0 * case.old;
            walk.rescale(case.old, case.new, case.vertical, case.width);
            let after = walk.x * 560.0 * case.new / case.vertical + 240.0 * case.new;
            if !case.bounded {
                assert!((after - before).abs() < 0.001);
            }
            assert!(walk.x >= 0.0);
            assert!(walk.x * 560.0 * case.new / case.vertical + 480.0 * case.new <= case.width);
        }
    }
    #[test]
    fn walking_stays_inside_resized_frames() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("tests/frames.json")).unwrap();
        let mut walk = Walk::default();
        let mut idle_frames = 0;
        let mut walking_frames = 0;
        let mut turning_frames = 0;
        for case in cases {
            walk.configure_motion(case.pixels_per_meter, case.duration);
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
                        assert!(walk.yaw.is_finite() && walk.yaw_velocity.is_finite());
                        assert!(walk.yaw.abs() <= std::f32::consts::FRAC_PI_2 + 0.001);
                        if previous.2 && !walk.reset {
                            assert!((walk.yaw - previous.1).abs() < 0.15);
                        }
                    }
                }
                assert!(walk.x >= 0.0 && walk.x <= case.width);
                assert!(walk.distance.is_finite());
            }
        }
        assert!(idle_frames > 0 && walking_frames > 0 && turning_frames > 0);
    }
}
