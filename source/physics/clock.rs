//! Deterministic fixed-step simulation clock with explicit lifecycle events.
//!
//! Render frame delta never drives physics integration directly. Presentation
//! rates (30 / 60 / 144 Hz), jitter and stalls converge onto the same discrete
//! simulation ticks.

use serde::{Deserialize, Serialize};

/// Default fixed simulation tick rate in Hz (matches A5.1 starting gate).
pub const DEFAULT_HZ: u32 = 60;
/// Maximum wall-clock frame delta accepted per advance call (guards 100 ms+ stalls).
pub const DEFAULT_MAX_FRAME_DT: f64 = 0.1;
/// Hard ceiling on physics ticks executed during a single advance call.
pub const DEFAULT_MAX_SUBSTEPS: u32 = 8;

/// Explicit simulation lifecycle event.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum StepEvent {
    /// Pause integration without losing accumulator phase or body momentum.
    Pause,
    /// Resume integration after a pause.
    Resume,
    /// Discontinuous timeline seek; clears momentum and pending accumulator.
    Seek,
    /// Timeline loop wrap; clears pending accumulator while optionally keeping momentum.
    Loop { retain_momentum: bool },
    /// True desktop relocation/teleport; resets spring velocities so actors do not snap.
    Relocate,
    /// Full state reset (e.g. actor removal or explicit reset).
    Reset,
    /// Physics parameter change; preserves phase and momentum.
    SettingsChanged,
    /// Model/asset replacement; requires full state rebuild.
    AssetChanged,
}

/// Result of advancing the clock for one presentation frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepOutcome {
    /// Number of fixed ticks to execute this frame.
    pub ticks: u32,
    /// Fixed duration of each tick in seconds.
    pub fixed_dt: f32,
    /// First simulation tick index executed (`None` when `ticks == 0`).
    pub first_tick: Option<u64>,
    /// True when the frame delta exceeded `max_frame_dt` or `max_substeps` capped work.
    pub clamped: bool,
    /// True when callers must reset spring velocities before integrating.
    pub reset_velocity: bool,
    /// True when callers must discard cached bone/collider state and rebuild.
    pub rebuild_state: bool,
    /// Remainder interpolation alpha in `[0, 1)`.
    pub alpha: f32,
}

/// Fixed-step accumulator decoupled from presentation refresh rates.
#[derive(Clone, Debug)]
pub struct FixedStepClock {
    fixed_dt: f64,
    max_frame_dt: f64,
    max_substeps: u32,
    accumulator: f64,
    tick_index: u64,
    paused: bool,
    dropped_seconds: f64,
}

impl Default for FixedStepClock {
    fn default() -> Self {
        Self::new(DEFAULT_HZ, DEFAULT_MAX_FRAME_DT, DEFAULT_MAX_SUBSTEPS)
    }
}

impl FixedStepClock {
    /// Creates a fixed-step clock running at `hz` ticks per second.
    ///
    /// # Panics
    /// Panics if `hz == 0` or `max_substeps == 0`.
    pub fn new(hz: u32, max_frame_dt: f64, max_substeps: u32) -> Self {
        assert!(hz > 0, "fixed-step clock requires hz > 0");
        assert!(
            max_substeps > 0,
            "fixed-step clock requires max_substeps > 0"
        );
        Self {
            fixed_dt: 1.0 / f64::from(hz),
            max_frame_dt: max_frame_dt.max(1.0 / f64::from(hz)),
            max_substeps,
            accumulator: 0.0,
            tick_index: 0,
            paused: false,
            dropped_seconds: 0.0,
        }
    }

    pub fn fixed_dt(&self) -> f32 {
        self.fixed_dt as f32
    }

    pub fn tick_index(&self) -> u64 {
        self.tick_index
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Total time discarded due to stall clamping or substep saturation.
    pub fn dropped_seconds(&self) -> f64 {
        self.dropped_seconds
    }

    /// Applies an explicit simulation lifecycle event.
    pub fn apply_event(&mut self, event: StepEvent) -> StepOutcome {
        let mut outcome = StepOutcome {
            fixed_dt: self.fixed_dt(),
            alpha: (self.accumulator / self.fixed_dt).clamp(0.0, 1.0) as f32,
            ..Default::default()
        };
        match event {
            StepEvent::Pause => {
                self.paused = true;
            }
            StepEvent::Resume => {
                self.paused = false;
            }
            StepEvent::Seek => {
                self.accumulator = 0.0;
                outcome.alpha = 0.0;
                outcome.reset_velocity = true;
            }
            StepEvent::Loop { retain_momentum } => {
                self.accumulator = 0.0;
                outcome.alpha = 0.0;
                outcome.reset_velocity = !retain_momentum;
            }
            StepEvent::Relocate => {
                self.accumulator = 0.0;
                outcome.alpha = 0.0;
                outcome.reset_velocity = true;
            }
            StepEvent::Reset => {
                self.accumulator = 0.0;
                self.tick_index = 0;
                self.dropped_seconds = 0.0;
                outcome.alpha = 0.0;
                outcome.reset_velocity = true;
                outcome.rebuild_state = true;
            }
            StepEvent::SettingsChanged => {
                // Keep phase and momentum intact.
            }
            StepEvent::AssetChanged => {
                self.accumulator = 0.0;
                outcome.alpha = 0.0;
                outcome.reset_velocity = true;
                outcome.rebuild_state = true;
            }
        }
        outcome
    }

    /// Advances the accumulator by `frame_dt` seconds and returns the ticks to execute.
    pub fn advance(&mut self, frame_dt: f64) -> StepOutcome {
        if self.paused || !frame_dt.is_finite() || frame_dt <= 0.0 {
            return StepOutcome {
                fixed_dt: self.fixed_dt(),
                alpha: (self.accumulator / self.fixed_dt).clamp(0.0, 1.0) as f32,
                ..Default::default()
            };
        }
        let mut clamped = false;
        let accepted = if frame_dt > self.max_frame_dt {
            self.dropped_seconds += frame_dt - self.max_frame_dt;
            clamped = true;
            self.max_frame_dt
        } else {
            frame_dt
        };
        self.accumulator += accepted;

        let mut ticks = 0u32;
        let first_tick = (self.accumulator + 1.0e-12 >= self.fixed_dt).then_some(self.tick_index);
        while self.accumulator + 1.0e-12 >= self.fixed_dt && ticks < self.max_substeps {
            self.accumulator = (self.accumulator - self.fixed_dt).max(0.0);
            self.tick_index += 1;
            ticks += 1;
        }
        if self.accumulator + 1.0e-12 >= self.fixed_dt {
            let max_carry = self.fixed_dt * 0.5;
            self.dropped_seconds += (self.accumulator - max_carry).max(0.0);
            self.accumulator = max_carry;
            clamped = true;
        }
        StepOutcome {
            ticks,
            fixed_dt: self.fixed_dt(),
            first_tick,
            clamped,
            reset_velocity: false,
            rebuild_state: false,
            alpha: (self.accumulator / self.fixed_dt).clamp(0.0, 1.0) as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total_ticks(schedule: &[f64]) -> (u64, bool) {
        let mut clock = FixedStepClock::default();
        let mut ticks = 0u64;
        let mut clamped = false;
        for &dt in schedule {
            let out = clock.advance(dt);
            ticks += u64::from(out.ticks);
            clamped |= out.clamped;
        }
        (ticks, clamped)
    }

    #[test]
    fn presentation_rates_converge_to_identical_common_ticks() {
        let at_30 = vec![1.0 / 30.0; 30];
        let at_60 = vec![1.0 / 60.0; 60];
        let at_144 = vec![1.0 / 144.0; 144];
        assert_eq!(total_ticks(&at_30), (60, false));
        assert_eq!(total_ticks(&at_60), (60, false));
        assert_eq!(total_ticks(&at_144), (60, false));
    }

    #[test]
    fn jitter_and_stall_remain_bounded_and_report_clamping() {
        let mut clock = FixedStepClock::default();
        let stalled = clock.advance(0.25);
        assert!(stalled.clamped);
        assert!(stalled.ticks <= DEFAULT_MAX_SUBSTEPS);
        assert!((clock.dropped_seconds() - 0.15).abs() < 1.0e-9);
    }

    #[test]
    fn pause_seek_loop_relocate_and_asset_events_are_explicit() {
        let mut clock = FixedStepClock::default();
        clock.apply_event(StepEvent::Pause);
        assert_eq!(clock.advance(1.0 / 60.0).ticks, 0);
        clock.apply_event(StepEvent::Resume);
        assert_eq!(clock.advance(1.0 / 60.0).ticks, 1);

        let keep = clock.apply_event(StepEvent::Loop {
            retain_momentum: true,
        });
        assert!(!keep.reset_velocity);
        let seek = clock.apply_event(StepEvent::Seek);
        assert!(seek.reset_velocity);
        let reloc = clock.apply_event(StepEvent::Relocate);
        assert!(reloc.reset_velocity);
        let asset = clock.apply_event(StepEvent::AssetChanged);
        assert!(asset.rebuild_state && asset.reset_velocity);
        assert_eq!(clock.advance(f64::NAN).ticks, 0);
    }
}
