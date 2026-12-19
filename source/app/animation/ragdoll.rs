//! Procedural 2.5D scruff suspension and 2-link FK-gravity pendulum ragdoll for dragging.

use super::{Rig, matrix, parent_matrix, position, rotate_towards};
use bevy::{
    math::{EulerRot, Quat, Vec2, Vec3},
    prelude::{Transform, World},
};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;

// Held-pose pitch is distributed over the torso so it reads as a curl rather
// than a single rigid lean. Negative pitch rotates the torso toward +Z/front.
const HELD_HIP_CURL: f32 = -0.22;
const HELD_SPINE_CURL: [f32; 3] = [-0.24, -0.20, -0.15];
const HELD_HEAD_COUNTER: f32 = 0.14;
const HELD_ARM_UPPER_FORWARD: f32 = 0.55;
const HELD_ARM_LOWER_FORWARD: f32 = 1.45;
const HELD_LEG_UPPER_FORWARD: f32 = 0.55;
const HELD_LEG_LOWER_FORWARD: f32 = 1.45;

fn hanging_direction(fwd: Vec3, right: Vec3, swing: Vec2, forward: f32) -> Vec3 {
    (Vec3::NEG_Y + right * swing.x + fwd * (forward + swing.y)).normalize_or(Vec3::NEG_Y)
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    angle: Vec2,
    velocity: Vec2,
}

impl Spring {
    fn advance(
        &mut self,
        target: Vec2,
        impulse: Vec2,
        stiffness: f32,
        damping: f32,
        max_angle: f32,
        dt: f32,
    ) -> Vec2 {
        if dt <= 0.0 {
            return Vec2::ZERO;
        }
        let step = dt.min(0.05);
        let accel = -stiffness * (self.angle - target) - damping * self.velocity + impulse;
        self.velocity += accel * step;
        self.angle += self.velocity * step;
        let len = self.angle.length();
        if len > max_angle && len > 1e-6 {
            let normal = self.angle / len;
            self.angle = normal * max_angle;
            let outward = self.velocity.dot(normal);
            if outward > 0.0 {
                self.velocity -= normal * outward;
            }
        }
        accel
    }

    fn reset(&mut self) {
        self.angle = Vec2::ZERO;
        self.velocity = Vec2::ZERO;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct LimbChain {
    upper: Spring,
    lower: Spring,
}

impl LimbChain {
    fn advance(&mut self, drag_impulse: Vec2, is_arm: bool, dt: f32) {
        let upper_accel = self
            .upper
            .advance(Vec2::ZERO, drag_impulse * 0.9, 14.0, 5.2, 0.85, dt);
        // Child link feels gravity toward straight down, drag impulse, and parent whip.
        let lower_impulse = drag_impulse * 1.15 - upper_accel * 0.35;
        self.lower
            .advance(Vec2::ZERO, lower_impulse, 16.0, 4.8, 1.05, dt);

        // Anatomical joint limits: elbows bend forward (+y), knees bend backward (-y).
        if is_arm {
            let min_y = self.upper.angle.y - 0.05;
            if self.lower.angle.y < min_y {
                self.lower.angle.y = min_y;
                if self.lower.velocity.y < 0.0 {
                    self.lower.velocity.y = 0.0;
                }
            }
        } else {
            let max_y = self.upper.angle.y + 0.05;
            if self.lower.angle.y > max_y {
                self.lower.angle.y = max_y;
                if self.lower.velocity.y > 0.0 {
                    self.lower.velocity.y = 0.0;
                }
            }
        }
    }

    fn reset(&mut self) {
        self.upper.reset();
        self.lower.reset();
    }
}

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
    prev_drag_vel: Vec2,
    torso: Spring,
    head: Spring,
    arms: [LimbChain; 2],
    legs: [LimbChain; 2],
}

impl Ragdoll {
    pub(crate) fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle) || self.weight > 0.001
    }

    /// Advances the ragdoll state machine, 2-link limb pendulums, and optional release gravity.
    /// `drag_delta` is the frame-to-frame pointer/grab movement in meters (`x` right, `y` down).
    /// `drop_offset` is the host's vertical offset in pixels (`0.0` at floor, negative above floor).
    /// `gravity` is in multiples of Earth gravity (`0.0` = no falling, `1.0` = 9.81 m/s²).
    pub(crate) fn step(
        &mut self,
        held: bool,
        drag_delta: Vec2,
        dt: f32,
        drop_offset: &mut f32,
        pixels_per_meter: f32,
        gravity: f32,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let gravity = gravity.max(0.0);
        let vel = if held && dt > 1e-4 {
            (drag_delta / dt).clamp_length_max(5.5)
        } else {
            Vec2::ZERO
        };
        let accel = if held && dt > 1e-4 {
            ((vel - self.prev_drag_vel) / dt).clamp_length_max(22.0)
        } else {
            Vec2::ZERO
        };
        self.prev_drag_vel = vel;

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
                    self.torso.reset();
                    self.head.reset();
                    for arm in &mut self.arms {
                        arm.reset();
                    }
                    for leg in &mut self.legs {
                        leg.reset();
                    }
                }
            }
        }

        let goal = match self.phase {
            Phase::Held | Phase::Falling { .. } => 1.0,
            Phase::Recovering | Phase::Idle => 0.0,
        };
        let rate = if goal > self.weight { 14.0 } else { 10.0 };
        self.weight += (goal - self.weight) * (1.0 - (-rate * dt).exp());

        // Pendulum impulse opposite to drag acceleration.
        let swing_impulse = Vec2::new(-accel.x * 0.75, -accel.y * 0.40);
        self.torso
            .advance(Vec2::ZERO, swing_impulse * 0.85, 18.0, 7.2, 0.55, dt);
        self.head
            .advance(Vec2::new(0.0, 0.20), swing_impulse * 0.45, 24.0, 8.0, 0.45, dt);

        for arm in &mut self.arms {
            arm.advance(swing_impulse, true, dt);
        }
        for leg in &mut self.legs {
            leg.advance(swing_impulse * 1.05, false, dt);
        }
    }
}

/// Applies screen-relative 2.5D scruff suspension and gravity-driven 2-link limb physics.
pub(super) fn apply(ragdoll: &Ragdoll, world: &mut World, rig: &Rig, facing: Quat) {
    let w = ragdoll.weight;
    if w <= 0.001 {
        return;
    }

    let neck_anchor = rig
        .joints
        .get(&Bone::Neck)
        .or_else(|| rig.joints.get(&Bone::Head))
        .map(|joint| position(world, joint.entity));

    // Orient toward screen-facing + subtle 2.5D three-quarter angle (~22 deg),
    // independent of whichever direction the character was walking before grab.
    let yaw_sign = if facing.to_euler(EulerRot::YXZ).0 >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let target_facing = Quat::from_rotation_y(0.38 * yaw_sign);
    let turn_to_screen = Quat::IDENTITY.slerp(target_facing * facing.inverse(), w);
    let body_facing = turn_to_screen * facing;
    let fwd = body_facing * Vec3::Z;
    let right = body_facing * Vec3::X;

    let torso_swing = Quat::from_axis_angle(fwd, (-ragdoll.torso.angle.x + 0.05 * yaw_sign) * w)
        * Quat::from_axis_angle(right, (HELD_HIP_CURL + ragdoll.torso.angle.y * 0.45) * w);

    if let Some(hips) = rig.joints.get(&Bone::Hips) {
        let (_, parent_rot, _) = parent_matrix(world, hips.entity).to_scale_rotation_translation();
        if let Some(mut local) = world.get_mut::<Transform>(hips.entity) {
            let world_rot = parent_rot * local.rotation;
            local.rotation =
                (parent_rot.inverse() * torso_swing * turn_to_screen * world_rot).normalize();
        }
    }

    for (spine_bone, held_curl) in [
        (Bone::Spine, HELD_SPINE_CURL[0]),
        (Bone::Chest, HELD_SPINE_CURL[1]),
        (Bone::UpperChest, HELD_SPINE_CURL[2]),
    ] {
        if let Some(spine) = rig.joints.get(&spine_bone) {
            let (_, parent_rot, _) =
                parent_matrix(world, spine.entity).to_scale_rotation_translation();
            let bend = Quat::from_axis_angle(fwd, -ragdoll.torso.angle.x * 0.14 * w)
                * Quat::from_axis_angle(right, (held_curl + ragdoll.torso.angle.y * 0.18) * w);
            if let Some(mut local) = world.get_mut::<Transform>(spine.entity) {
                let world_rot = parent_rot * local.rotation;
                local.rotation = (parent_rot.inverse() * bend * world_rot).normalize();
            }
        }
    }

    if let Some(head) = rig.joints.get(&Bone::Head) {
        let (_, parent_rot, _) = parent_matrix(world, head.entity).to_scale_rotation_translation();
        let head_rot = Quat::from_axis_angle(fwd, -ragdoll.head.angle.x * 0.3 * w)
            * Quat::from_axis_angle(right, (HELD_HEAD_COUNTER + ragdoll.head.angle.y) * w);
        if let Some(mut local) = world.get_mut::<Transform>(head.entity) {
            let world_rot = parent_rot * local.rotation;
            local.rotation = (parent_rot.inverse() * head_rot * world_rot).normalize();
        }
    }

    // Forearms hang forward of the torso with a visible elbow bend, while drag
    // impulses continue to swing both links around the held-pose targets.
    for (side, (upper_bone, lower_bone, hand_bone)) in [
        (Bone::LeftUpperArm, Bone::LeftLowerArm, Bone::LeftHand),
        (Bone::RightUpperArm, Bone::RightLowerArm, Bone::RightHand),
    ]
    .into_iter()
    .enumerate()
    {
        let chain = ragdoll.arms[side];
        let upper_dir = hanging_direction(fwd, right, chain.upper.angle, HELD_ARM_UPPER_FORWARD);
        let lower_dir = hanging_direction(fwd, right, chain.lower.angle, HELD_ARM_LOWER_FORWARD);
        dangle_limb(
            world, rig, upper_bone, lower_bone, hand_bone, upper_dir, lower_dir, w,
        );
    }

    // Thighs and shins angle progressively forward to keep both leg segments
    // visible in front of the body while retaining spring-driven motion.
    for (side, (upper_bone, lower_bone, foot_bone)) in [
        (Bone::LeftUpperLeg, Bone::LeftLowerLeg, Bone::LeftFoot),
        (Bone::RightUpperLeg, Bone::RightLowerLeg, Bone::RightFoot),
    ]
    .into_iter()
    .enumerate()
    {
        let chain = ragdoll.legs[side];
        let upper_dir = hanging_direction(fwd, right, chain.upper.angle, HELD_LEG_UPPER_FORWARD);
        let lower_dir = hanging_direction(fwd, right, chain.lower.angle, HELD_LEG_LOWER_FORWARD);
        dangle_limb(
            world, rig, upper_bone, lower_bone, foot_bone, upper_dir, lower_dir, w,
        );
    }

    // Pin the Neck/scruff anchor so the body hangs from the neck rather than pivoting at the hips.
    if let (Some(anchor), Some(hips)) = (neck_anchor, rig.joints.get(&Bone::Hips))
        && let Some(neck_now) = rig
            .joints
            .get(&Bone::Neck)
            .or_else(|| rig.joints.get(&Bone::Head))
            .map(|joint| position(world, joint.entity))
    {
        let correction = (anchor - neck_now) * w;
        let (_, _, hips_world_pos) = matrix(world, hips.entity).to_scale_rotation_translation();
        let parent = parent_matrix(world, hips.entity);
        if let Some(mut local) = world.get_mut::<Transform>(hips.entity) {
            local.translation = parent.inverse().transform_point3(hips_world_pos + correction);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dangle_limb(
    world: &mut World,
    rig: &Rig,
    upper_bone: Bone,
    lower_bone: Bone,
    end_bone: Bone,
    upper_target_dir: Vec3,
    lower_target_dir: Vec3,
    weight: f32,
) {
    let Some(upper) = rig.joints.get(&upper_bone) else {
        return;
    };
    let Some(lower) = rig.joints.get(&lower_bone) else {
        return;
    };
    let upper_pos = position(world, upper.entity);
    let lower_pos = position(world, lower.entity);
    if let Some(from) = (lower_pos - upper_pos).try_normalize() {
        let blended = from.lerp(upper_target_dir, weight).normalize_or(from);
        rotate_towards(world, upper.entity, from, blended);
    }
    if let Some(end) = rig.joints.get(&end_bone) {
        let lower_pos = position(world, lower.entity);
        let end_pos = position(world, end.entity);
        if let Some(from) = (end_pos - lower_pos).try_normalize() {
            let blended = from.lerp(lower_target_dir, weight).normalize_or(from);
            rotate_towards(world, lower.entity, from, blended);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_pose_curls_the_torso_forward_across_the_spine() {
        let torso_pitch = HELD_HIP_CURL + HELD_SPINE_CURL.into_iter().sum::<f32>();
        assert!(HELD_HIP_CURL < 0.0);
        assert!(HELD_SPINE_CURL.iter().all(|angle| *angle < 0.0));
        assert!(torso_pitch < -0.75);
        assert!(HELD_HEAD_COUNTER > 0.0);
    }

    #[test]
    fn held_limb_segments_dangle_forward_with_visible_bends() {
        let upper_arm = hanging_direction(Vec3::Z, Vec3::X, Vec2::ZERO, HELD_ARM_UPPER_FORWARD);
        let lower_arm = hanging_direction(Vec3::Z, Vec3::X, Vec2::ZERO, HELD_ARM_LOWER_FORWARD);
        let upper_leg = hanging_direction(Vec3::Z, Vec3::X, Vec2::ZERO, HELD_LEG_UPPER_FORWARD);
        let lower_leg = hanging_direction(Vec3::Z, Vec3::X, Vec2::ZERO, HELD_LEG_LOWER_FORWARD);

        for (upper, lower) in [(upper_arm, lower_arm), (upper_leg, lower_leg)] {
            assert!(upper.z > 0.0 && lower.z > upper.z);
            assert!(upper.y < 0.0 && lower.y < 0.0);
            assert!(upper.distance(lower) > 0.2);
        }
    }

    #[test]
    fn limb_chain_converges_and_enforces_joint_limits() {
        let mut arm = LimbChain::default();
        let mut leg = LimbChain::default();
        for _ in 0..20 {
            arm.advance(Vec2::new(25.0, -25.0), true, 1.0 / 60.0);
            leg.advance(Vec2::new(25.0, 25.0), false, 1.0 / 60.0);
        }
        assert!(arm.lower.angle.y >= arm.upper.angle.y - 0.05 - 1e-5);
        assert!(leg.lower.angle.y <= leg.upper.angle.y + 0.05 + 1e-5);

        for _ in 0..300 {
            arm.advance(Vec2::ZERO, true, 1.0 / 60.0);
            leg.advance(Vec2::ZERO, false, 1.0 / 60.0);
        }
        assert!(arm.upper.angle.length() < 0.02);
        assert!(arm.lower.angle.length() < 0.02);
        assert!(leg.upper.angle.length() < 0.02);
        assert!(leg.lower.angle.length() < 0.02);
    }

    #[test]
    fn zero_gravity_stays_at_drop_offset_and_recovers() {
        let mut ragdoll = Ragdoll::default();
        let mut drop_offset = -120.0;
        let ppm = 200.0;

        ragdoll.step(true, Vec2::new(0.05, 0.0), 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        assert_eq!(ragdoll.phase, Phase::Held);

        ragdoll.step(false, Vec2::ZERO, 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        assert_eq!(ragdoll.phase, Phase::Recovering);

        for _ in 0..120 {
            ragdoll.step(false, Vec2::ZERO, 1.0 / 60.0, &mut drop_offset, ppm, 0.0);
        }
        assert_eq!(drop_offset, -120.0);
        assert_eq!(ragdoll.phase, Phase::Idle);
    }

    #[test]
    fn positive_gravity_falls_to_floor_and_recovers() {
        let mut ragdoll = Ragdoll::default();
        let mut drop_offset = -120.0;
        let ppm = 200.0;

        ragdoll.step(true, Vec2::new(0.05, 0.0), 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        assert_eq!(ragdoll.phase, Phase::Held);

        ragdoll.step(false, Vec2::ZERO, 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        assert!(matches!(ragdoll.phase, Phase::Falling { .. }));

        for _ in 0..180 {
            ragdoll.step(false, Vec2::ZERO, 1.0 / 60.0, &mut drop_offset, ppm, 1.0);
        }
        assert_eq!(drop_offset, 0.0);
        assert_eq!(ragdoll.phase, Phase::Idle);
        assert_eq!(ragdoll.weight, 0.0);
    }
}
