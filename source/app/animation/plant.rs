//! Contact analysis and desktop-space foot anchors for managed walk clips.

use super::{Bone, Clip, Rig, sample};
use bevy::{
    math::{Mat4, Vec3},
    prelude::{ChildOf, Transform, World},
};
use std::{collections::HashMap, sync::Arc};

const FOOT: [Bone; 2] = [Bone::LeftFoot, Bone::RightFoot];
const TOE: [Bone; 2] = [Bone::LeftToes, Bone::RightToes];
const BLEND_SECONDS: f32 = 0.065;

pub(super) struct WalkContacts {
    clip: Arc<Clip>,
    feet: [Vec<bool>; 2],
    pub(super) stride: Option<f32>,
    pub(super) soles: [Vec3; 2],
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
                if let Some(local) = world.get::<Transform>(entity) {
                    let bone = bones.get(&entity).copied();
                    path.push((bone, bone.map_or(*local, |bone| rig.joints[&bone].rest)));
                }
                current = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            path.reverse();
            path
        });
        let soles = std::array::from_fn(|side| {
            let (_, facing, ankle) = rig.joints[&FOOT[side]]
                .world
                .to_scale_rotation_translation();
            let center = rig.joints.get(&TOE[side]).map_or(ankle, |toe| {
                ankle.lerp(toe.world.transform_point3(Vec3::ZERO), 0.5)
            });
            facing.inverse() * Vec3::new(center.x - ankle.x, -ankle.y.max(0.0), center.z - ankle.z)
        });
        let mut positions = [Vec::with_capacity(samples), Vec::with_capacity(samples)];
        for frame in 0..samples {
            let pose = sample(&clip, clip.duration * frame as f32 / samples as f32, rig);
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
                positions[side].push(foot.transform_point3(soles[side]));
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
            soles,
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
    anchor: Option<Vec3>,
    weight: f32,
    released: bool,
    contact: bool,
}

impl FootPlant {
    pub(super) fn correction(
        &mut self,
        contact: bool,
        enabled: bool,
        sole: Vec3,
        ankle_offset: Vec3,
        root: Vec3,
        reach: (f32, f32),
        dt: f32,
    ) -> (Option<Vec3>, f32) {
        if !contact {
            self.released = false;
        }
        if contact && !self.contact {
            self.anchor = Some(Vec3::new(sole.x, 0.0, sole.z));
            self.weight = 0.0;
        }
        self.contact = contact;
        let distance = self
            .anchor
            .map_or(0.0, |anchor| (anchor - ankle_offset).distance(root));
        if enabled && contact && (distance < reach.0 || distance > reach.1) {
            // Keep this step released until the next contact window.
            self.released = true;
        }
        let goal = if contact && !self.released { 1.0 } else { 0.0 };
        let step = dt / BLEND_SECONDS;
        self.weight += (goal - self.weight).clamp(-step, step);
        if self.weight <= 0.0 {
            self.anchor = None;
        }
        (self.anchor, self.weight)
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
        let origin = Vec3::new(1.0, 0.0, 0.25);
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
                let (anchor, weight) = lock.correction(
                    true,
                    true,
                    moving_pose,
                    Vec3::ZERO,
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

            let (_, weight) = lock.correction(
                true,
                true,
                origin,
                Vec3::ZERO,
                root + direction * 2.0,
                reach,
                dt,
            );
            assert!(weight < 1.0 && weight > 0.0);
            // Re-entering reach during the same stance doesn't reacquire the anchor.
            assert_eq!(
                lock.correction(true, true, origin, Vec3::ZERO, root, reach, 0.1),
                (None, 0.0),
            );
            lock.correction(false, true, origin, Vec3::ZERO, root, reach, dt);
            let next = origin + direction * 0.1;
            let (anchor, weight) = lock.correction(true, true, next, Vec3::ZERO, root, reach, dt);
            assert_eq!(anchor, Some(next));
            assert!(weight > 0.0 && weight < 1.0);
        }
    }
}
