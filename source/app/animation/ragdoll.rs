//! Drag lifecycle and optional release gravity.
//!
//! The held pose is authored in the user's PET_DRAGGING VRMA. This module only
//! tracks the held/falling/recovery lifecycle; it does not steer limb joints.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Held,
    Falling {
        velocity_y: f32,
    },
    Recovering,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Ragdoll {
    pub(crate) phase: Phase,
    pub(crate) weight: f32,
    pub(crate) sway: [f32; 2],
    drag_target: Option<(f32, f32)>,
}

impl Ragdoll {
    pub(crate) fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle) || self.weight > 0.001
    }

    pub(crate) fn sample_pointer(&mut self, target: Option<(f32, f32)>, dt: f32) {
        let goal = match (target, self.drag_target) {
            (Some((x, y)), Some((previous_x, previous_y))) if dt > 0.0 => {
                let dt = dt.max(1.0 / 240.0);
                [
                    ((previous_x - x) / dt * 0.00035).clamp(-0.20, 0.20),
                    ((y - previous_y) / dt * 0.00025).clamp(-0.13, 0.13),
                ]
            }
            _ => [0.0, 0.0],
        };
        self.drag_target = target;
        for (current, target) in self.sway.iter_mut().zip(goal) {
            *current += (target - *current) * (1.0 - (-11.0 * dt.clamp(0.0, 0.1)).exp());
        }
    }

    /// Advances held/recovery state and optional release gravity for the avatar root.
    /// `drop_offset` is the host's vertical offset in pixels (`0.0` at floor, negative above it).
    pub(crate) fn step(
        &mut self,
        held: bool,
        dt: f32,
        drop_offset: &mut f32,
        pixels_per_meter: f32,
        gravity: f32,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let gravity = gravity.max(0.0);

        match self.phase {
            Phase::Idle => {
                if held {
                    self.phase = Phase::Held;
                }
            }
            Phase::Held => {
                if !held {
                    self.phase = if gravity > 0.001 && *drop_offset < -0.5 {
                        Phase::Falling { velocity_y: 0.0 }
                    } else {
                        Phase::Recovering
                    };
                }
            }
            Phase::Falling { mut velocity_y } => {
                if held {
                    self.phase = Phase::Held;
                } else if gravity <= 0.001 {
                    self.phase = Phase::Recovering;
                } else {
                    velocity_y += gravity * 9.81 * pixels_per_meter.max(1.0) * dt;
                    *drop_offset += velocity_y * dt;
                    if *drop_offset >= 0.0 {
                        *drop_offset = 0.0;
                        self.phase = Phase::Recovering;
                    } else {
                        self.phase = Phase::Falling { velocity_y };
                    }
                }
            }
            Phase::Recovering => {
                if held {
                    self.phase = Phase::Held;
                } else if self.weight <= 0.005 {
                    self.weight = 0.0;
                    self.phase = Phase::Idle;
                }
            }
        }

        let goal = match self.phase {
            Phase::Held | Phase::Falling { .. } => 1.0,
            Phase::Recovering | Phase::Idle => 0.0,
        };
        let rate = if goal > self.weight { 14.0 } else { 10.0 };
        self.weight += (goal - self.weight) * (1.0 - (-rate * dt).exp());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_gravity_stays_at_drop_offset_and_recovers() {
        let mut ragdoll = Ragdoll::default();
        let mut drop_offset = -120.0;
        let ppm = 200.0;

        ragdoll.step(true, 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        assert_eq!(ragdoll.phase, Phase::Held);

        ragdoll.step(false, 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        assert_eq!(ragdoll.phase, Phase::Recovering);

        for _ in 0..120 {
            ragdoll.step(false, 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        }
        assert_eq!(drop_offset, -120.0);
        assert_eq!(ragdoll.phase, Phase::Idle);
    }

    #[test]
    fn positive_gravity_falls_to_floor_and_recovers() {
        let mut ragdoll = Ragdoll::default();
        let mut drop_offset = -120.0;
        let ppm = 200.0;

        ragdoll.step(true, 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        assert_eq!(ragdoll.phase, Phase::Held);

        ragdoll.step(false, 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        assert!(matches!(ragdoll.phase, Phase::Falling { .. }));

        for _ in 0..180 {
            ragdoll.step(false, 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        }
        assert_eq!(drop_offset, 0.0);
        assert_eq!(ragdoll.phase, Phase::Idle);
        assert_eq!(ragdoll.weight, 0.0);
    }
}
