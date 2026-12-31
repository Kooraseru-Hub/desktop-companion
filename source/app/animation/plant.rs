//! Contact analysis and desktop-space foot anchors for managed walk clips.

use super::{Bone, Clip, Rig, sample};
use bevy::{
    math::{Mat4, Quat, Vec3},
    prelude::{ChildOf, Transform, World},
};
use std::{collections::HashMap, sync::Arc};

const FOOT: [Bone; 2] = [Bone::LeftFoot, Bone::RightFoot];
const TOE: [Bone; 2] = [Bone::LeftToes, Bone::RightToes];
const ENGAGE_SECONDS: f32 = 0.10;
const RELEASE_SECONDS: f32 = 0.16;

/// Heel and forefoot contact points in ankle-local space. If a rig lacks
/// toes, both points coincide below the ankle.
#[derive(Clone, Copy)]
pub(super) struct Footprint(pub(super) [Vec3; 2]);

pub(super) fn support_weight([heel, forefoot]: [Vec3; 2]) -> f32 {
    let span = heel.distance(forefoot);
    if span <= 0.00001 {
        return 0.5;
    }
    smoothstep((0.5 + (heel.y - forefoot.y) / (span * 0.4)).clamp(0.0, 1.0))
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

pub(super) struct WalkContacts {
    clip: Arc<Clip>,
    feet: [Vec<bool>; 2],
    pub(super) stride: Option<f32>,
    pub(super) footprints: [Footprint; 2],
}

impl WalkContacts {
    pub(super) fn matches(&self, clip: &Arc<Clip>) -> bool {
        Arc::ptr_eq(&self.clip, clip)
    }

    pub(super) fn analyze(clip: Arc<Clip>, rig: &Rig, world: &World) -> Self {
        let samples = ((clip.duration * 60.0).ceil() as usize).clamp(24, 480);
        let bones: HashMap<_, _> = rig
            .joints
            .iter()
            .map(|(&bone, joint)| (joint.entity, bone))
            .collect();
        let paths = FOOT.map(|foot| {
            let mut current = Some(rig.joints[&foot].entity);
            let mut path = Vec::new();
            while let Some(entity) = current {
                if rig.bind_root.is_some_and(|(root, _)| entity == root) {
                    break;
                }
                if let Some(local) = world.get::<Transform>(entity) {
                    let bone = bones.get(&entity).copied();
                    path.push((bone, bone.map_or(*local, |bone| rig.joints[&bone].rest)));
                }
                current = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            path.reverse();
            path
        });
        let footprints = std::array::from_fn(|side| {
            let ankle_bind = rig.joints[&FOOT[side]].world;
            let ankle = ankle_bind.transform_point3(Vec3::ZERO);
            let root_y = rig
                .bind_root
                .map_or(0.0, |(_, bind)| bind.transform_point3(Vec3::ZERO).y);
            let toe = rig
                .joints
                .get(&TOE[side])
                .map_or(ankle, |toe| toe.world.transform_point3(Vec3::ZERO));
            let forward = Vec3::new(toe.x - ankle.x, 0.0, toe.z - ankle.z);
            let floor = Vec3::Y * -(ankle.y - root_y).max(0.0);
            let inverse = ankle_bind.inverse();
            Footprint(
                [floor - forward * 0.45, floor + forward]
                    .map(|offset| inverse.transform_vector3(offset)),
            )
        });
        let mut positions = [Vec::with_capacity(samples), Vec::with_capacity(samples)];
        for frame in 0..samples {
            let pose = sample(
                &clip,
                clip.duration * frame as f32 / samples as f32,
                rig,
                false,
            );
            for side in 0..2 {
                let foot = paths[side]
                    .iter()
                    .fold(Mat4::IDENTITY, |parent, (bone, rest)| {
                        parent
                            * bone
                                .and_then(|bone| pose.get(&bone))
                                .unwrap_or(rest)
                                .to_matrix()
                    });
                let [heel, forefoot] = footprints[side].0.map(|point| foot.transform_point3(point));
                let mut center = heel.midpoint(forefoot);
                center.y = heel.y.min(forefoot.y);
                positions[side].push(center);
            }
        }
        let [left, right] = positions;
        let (left, left_stride) = contacts(&left);
        let (right, right_stride) = contacts(&right);
        let stride = match (left_stride, right_stride) {
            (Some(left), Some(right)) => Some((left + right) * 0.5),
            _ => None,
        };
        Self {
            clip,
            feet: [left, right],
            stride,
            footprints,
        }
    }

    pub(super) fn at(&self, side: usize, cycle: f32) -> bool {
        let frames = &self.feet[side];
        frames[(cycle.rem_euclid(1.0) * frames.len() as f32) as usize % frames.len()]
    }
}

fn contacts(positions: &[Vec3]) -> (Vec<bool>, Option<f32>) {
    let n = positions.len();
    let low = positions
        .iter()
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    let high = positions
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let mut mask: Vec<_> = (0..n)
        .map(|i| {
            let before = positions[(i + n - 2) % n];
            let after = positions[(i + 2) % n];
            // A low foot moving back relative to a forward-facing rig is in stance.
            positions[i].y <= low + (high - low) * 0.33 && before.z - after.z > 0.001
        })
        .collect();
    let Some(gap) = mask.iter().position(|&contact| !contact) else {
        return (vec![false; n], None);
    };
    let mut samples = 0;
    let mut distance = 0.0;
    let mut offset = 1;
    while offset <= n {
        let start = offset;
        while offset <= n && mask[(gap + offset) % n] {
            offset += 1;
        }
        let length = offset - start;
        if length < (n / 20).max(3) {
            for i in start..offset {
                mask[(gap + i) % n] = false;
            }
        } else {
            let from = positions[(gap + start) % n];
            let to = positions[(gap + offset - 1) % n];
            distance += (from.z - to.z).max(0.0);
            samples += length - 1;
        }
        offset += 1;
    }
    let stride = (samples > 0 && distance > 0.01).then(|| distance * n as f32 / samples as f32);
    (mask, stride)
}

#[derive(Default)]
pub(super) struct FootPlant {
    anchors: Option<[Vec3; 2]>,
    blend: f32,
    released: bool,
    waiting_for_release: bool,
    contact: bool,
    bend: Option<Vec3>,
}

impl FootPlant {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn correction(
        &mut self,
        contact: bool,
        enabled: bool,
        offsets: [Vec3; 2],
        authored_ankle: Vec3,
        root: Vec3,
        reach: (f32, f32),
        dt: f32,
    ) -> (Option<Vec3>, Vec3, f32) {
        if !contact {
            self.released = false;
            self.waiting_for_release = false;
        }
        if contact && !self.contact && self.anchors.is_some() {
            // Finish releasing the previous stance before capturing the next one.
            self.waiting_for_release = true;
        }
        if contact && !self.released && !self.waiting_for_release && self.anchors.is_none() {
            self.anchors = Some(offsets.map(|offset| authored_ankle + offset));
        }
        self.contact = contact;
        let forefoot_weight = support_weight(offsets);
        let support = offsets[0].lerp(offsets[1], forefoot_weight);
        let anchor = self
            .anchors
            .map(|[heel, toe]| heel.lerp(toe, forefoot_weight));
        let desired = anchor.map(|point| point - support);
        if enabled
            && contact
            && !self.waiting_for_release
            && desired.is_some_and(|ankle| {
                let distance = ankle.distance(root);
                // Begin giving way before full extension makes the bend singular.
                distance < reach.0
                    || distance > reach.1 * 0.99
                    || ankle.distance(authored_ankle) > reach.1 * 0.45
            })
        {
            // Keep this step released until the next contact window.
            self.released = true;
        }
        if contact && !self.released && !self.waiting_for_release {
            self.blend = (self.blend + dt / ENGAGE_SECONDS).min(1.0);
        } else {
            self.blend = (self.blend - dt / RELEASE_SECONDS).max(0.0);
        }
        if self.blend == 0.0 {
            self.anchors = None;
            self.waiting_for_release = false;
            return (None, support, 0.0);
        }
        (anchor, support, smoothstep(self.blend))
    }

    pub(super) fn pole(
        &mut self,
        root: Vec3,
        target: Vec3,
        fk_knee: Vec3,
        fk_ankle: Vec3,
        forward: Vec3,
        dt: f32,
    ) -> Vec3 {
        let Some(axis) = (target - root).try_normalize() else {
            return fk_knee;
        };
        let project = |vector: Vec3| vector - axis * vector.dot(axis);
        let previous = self.bend.and_then(|bend| project(bend).try_normalize());
        let knee = fk_knee - root;
        let fk_axis = (fk_ankle - root).normalize_or_zero();
        let fk_bend = knee - fk_axis * knee.dot(fk_axis);
        let authored = project(knee).try_normalize();
        let fallback = || {
            project(forward)
                .try_normalize()
                .unwrap_or_else(|| axis.any_orthonormal_vector())
        };
        let wanted = if fk_bend.length_squared() > knee.length_squared() * 0.0064 {
            authored.or(previous).unwrap_or_else(fallback)
        } else {
            previous.or(authored).unwrap_or_else(fallback)
        };
        let bend = previous.map_or(wanted, |previous| {
            // A straight knee does not define a stable bend plane. Limit the
            // change when transitioning back to a strong authored direction.
            let angle = previous.angle_between(wanted);
            let turn = (dt * 12.0).min(angle);
            let signed_turn = turn.copysign(axis.dot(previous.cross(wanted)));
            Quat::from_axis_angle(axis, signed_turn) * previous
        });
        self.bend = Some(bend);
        root + bend
    }
}

#[derive(Default)]
pub(crate) struct PlantMetrics {
    samples: u64,
    squared_drift: f64,
}

impl PlantMetrics {
    pub(super) fn observe(&mut self, anchor: Vec3, actual: Vec3, pixels_per_meter: f32) {
        let drift = actual - anchor;
        self.squared_drift +=
            f64::from(drift.x * drift.x + drift.z * drift.z) * f64::from(pixels_per_meter).powi(2);
        self.samples += 1;
    }

    #[cfg(any(target_os = "linux", test))]
    pub(crate) fn report(&self) -> (u64, f64) {
        (
            self.samples,
            (self.squared_drift / self.samples.max(1) as f64).sqrt(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn established_stance_keeps_the_desktop_anchor_until_release() {
        let origin = Vec3::new(1.0, -2.0, 0.25);
        let root = origin + Vec3::Y * 0.5;
        let reach = (0.01, 1.0);
        let dt = 1.0 / 60.0;
        for direction in [-Vec3::X, Vec3::X] {
            let mut lock = FootPlant::default();
            let mut uncorrected = PlantMetrics::default();
            let mut planted = PlantMetrics::default();
            for index in 0..15 {
                let displacement = direction * index as f32 * 0.01;
                let moving_pose = origin + displacement;
                let (anchor, _, weight) = lock.correction(
                    true,
                    true,
                    [Vec3::ZERO; 2],
                    moving_pose,
                    root + displacement,
                    reach,
                    dt,
                );
                assert_eq!(anchor, Some(origin));
                if weight >= 0.999 {
                    uncorrected.observe(origin, moving_pose, 250.0);
                    planted.observe(origin, moving_pose.lerp(anchor.unwrap(), weight), 250.0);
                }
            }
            let (count, rms) = planted.report();
            assert!(count > 0 && rms < 0.01);
            assert!(uncorrected.report().1 > 3.0);

            let (_, _, weight) = lock.correction(
                true,
                true,
                [Vec3::ZERO; 2],
                origin,
                root + direction * 2.0,
                reach,
                dt,
            );
            assert!(weight < 1.0 && weight > 0.0);
            // Re-entering reach during the same stance doesn't reacquire the anchor.
            assert_eq!(
                lock.correction(true, true, [Vec3::ZERO; 2], origin, root, reach, 0.16)
                    .0,
                None
            );
            lock.correction(false, true, [Vec3::ZERO; 2], origin, root, reach, dt);
            let next = origin + direction * 0.1;
            let (anchor, _, weight) =
                lock.correction(true, true, [Vec3::ZERO; 2], next, root, reach, dt);
            assert_eq!(anchor, Some(next));
            assert!(weight > 0.0 && weight < 1.0);
        }
    }

    #[test]
    fn conflicting_contact_fades_without_replanting_mid_step() {
        let mut plant = FootPlant::default();
        let offsets = [Vec3::new(0.0, -0.1, -0.05), Vec3::new(0.0, -0.1, 0.15)];
        let root = Vec3::Y * 0.5;
        let reach = (0.01, 1.0);
        let dt = 1.0 / 30.0;
        let (_, _, engaged) = plant.correction(true, true, offsets, Vec3::ZERO, root, reach, 0.1);
        assert_eq!(engaged, 1.0);
        let (anchor, _, first) = plant.correction(
            true,
            true,
            offsets,
            Vec3::ZERO,
            root + Vec3::X * 2.0,
            reach,
            dt,
        );
        assert!(anchor.is_some() && first > 0.85 && first < 1.0);
        let mut previous = first;
        for _ in 0..4 {
            let (_, _, weight) = plant.correction(true, true, offsets, Vec3::ZERO, root, reach, dt);
            assert!(weight < previous);
            previous = weight;
        }
        assert_eq!(previous, 0.0);
        assert_eq!(
            plant
                .correction(true, true, offsets, Vec3::ZERO, root, reach, dt)
                .0,
            None
        );
    }

    #[test]
    fn support_rolls_from_heel_to_forefoot_and_straight_knees_keep_bend_direction() {
        let heel = Vec3::new(0.0, -0.12, -0.05);
        let toe = Vec3::new(0.0, -0.12, 0.15);
        assert_eq!(support_weight([heel - Vec3::Y * 0.05, toe]), 0.0);
        assert_eq!(support_weight([heel, toe]), 0.5);
        assert_eq!(support_weight([heel, toe - Vec3::Y * 0.05]), 1.0);

        let mut plant = FootPlant::default();
        let ankle = -Vec3::Y;
        let start = plant.pole(
            Vec3::ZERO,
            ankle,
            -Vec3::Y * 0.5 + Vec3::Z * 0.1,
            ankle,
            Vec3::Z,
            1.0 / 30.0,
        );
        let near_straight = plant.pole(
            Vec3::ZERO,
            ankle,
            -Vec3::Y * 0.5 - Vec3::Z * 0.001,
            ankle,
            Vec3::Z,
            1.0 / 30.0,
        );
        assert!(start.dot(near_straight) > 0.99);
        let reversal = plant.pole(
            Vec3::ZERO,
            ankle,
            -Vec3::Y * 0.5 - Vec3::Z * 0.1,
            ankle,
            Vec3::Z,
            1.0 / 30.0,
        );
        assert!(near_straight.angle_between(reversal) < 0.41);
    }
}
