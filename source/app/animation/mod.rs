//! Shared animation evaluation, rig binding and post-pose constraints.

pub(crate) mod canonical;
pub(crate) mod ik;
pub(crate) mod look;
pub(crate) mod mate;
mod plant;
pub(crate) mod ragdoll;
pub(crate) mod vmd;

pub(crate) use crate::app::clip::Clip;
use crate::app::clip::PoseValue;
use bevy::{
    math::{Mat4, Quat, Vec3},
    prelude::{ChildOf, Entity, GlobalTransform, Resource, Transform, World},
};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use std::collections::HashMap;

struct Joint {
    entity: Entity,
    rest: Transform,
    world: Mat4,
    dynamics: PoseDynamics,
}
#[derive(Resource)]
pub(crate) struct CalibrateArms;

struct Rig {
    joints: HashMap<Bone, Joint>,
    hips_height: f32,
    feet: [Vec3; 2],
    max_error: f32,
    arm_calibration: [Quat; 2],
}
/// Bevy resource owning clip selection, rig binding and pose-correction state.
/// Native hosts supply timing and travel; providers supply authored poses.
#[derive(Resource)]
pub(crate) struct Playback {
    clip: Option<Clip>,
    pub(crate) walk_clip: Clip,
    pub(crate) managed_idle: Option<(std::sync::Arc<Clip>, f32)>,
    pub(crate) managed_walk: Option<std::sync::Arc<Clip>>,
    contacts: Option<plant::WalkContacts>,
    plants: [plant::FootPlant; 2],
    last_foot_ik: bool,
    plant_metrics: [plant::PlantMetrics; 2],
    pub(crate) plant_pixels_per_meter: f32,
    pub(crate) reference: Option<crate::app::animation::mate::Reference>,
    pub(crate) live: Option<Box<dyn companion_plugin_api::motion::MotionEvaluator>>,
    pub(crate) error: Option<String>,
    rig: Option<Rig>,
    pub(crate) foot_ik: bool,
    pub(crate) debug_ik: bool,
    pub(crate) debug_skeleton: bool,
    skeleton: Vec<(Vec3, Vec3)>,
    legs: Vec<LegDebug>,
    pub(crate) seconds: f32,
    last: f32,
    ik_weight: f32,
    ik_velocity: f32,
    pub(crate) travel: Option<Travel>,
    pub(crate) ragdoll: ragdoll::Ragdoll,
    pub(crate) dancing: bool,
    pub(crate) dance_locks: [bool; 3],
    pub(crate) dance_hips_x: f32,
}
impl Playback {
    /// Returns the active provider or fallback walking period in seconds.
    pub(crate) fn walk_duration(&self) -> f32 {
        if let Some(live) = &self.live {
            live.walk_duration()
        } else {
            self.reference.as_ref().map_or_else(
                || {
                    self.managed_walk
                        .as_deref()
                        .unwrap_or(&self.walk_clip)
                        .duration
                },
                |r| r.walk_duration(),
            )
        }
    }

    /// Fits the authored stride to the configured travel speed without changing that speed.
    #[cfg(target_os = "linux")]
    pub(crate) fn walk_period(&self, world_speed: f32) -> f32 {
        let duration = self.walk_duration();
        let stride = self
            .contacts
            .as_ref()
            .filter(|contacts| {
                self.managed_walk
                    .as_ref()
                    .is_some_and(|clip| contacts.matches(clip))
            })
            .and_then(|contacts| contacts.stride);
        stride.map_or(duration, |stride| {
            duration / (world_speed * duration / stride).clamp(0.5, 1.75)
        })
    }

    pub(crate) fn clear_foot_plants(&mut self) {
        self.plants = Default::default();
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn plant_report(&self) -> [(u64, f64); 2] {
        self.plant_metrics
            .each_ref()
            .map(plant::PlantMetrics::report)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn stance_detected(&self) -> Option<bool> {
        self.contacts
            .as_ref()
            .filter(|contacts| {
                self.managed_walk
                    .as_ref()
                    .is_some_and(|clip| contacts.matches(clip))
            })
            .map(|contacts| contacts.stride.is_some())
    }

    /// Returns the largest measured foot-target residual in model-space units.
    pub(crate) fn max_error(&self) -> f32 {
        self.rig.as_ref().map_or(0.0, |rig| rig.max_error)
    }
    pub(crate) fn bundled_walk() -> Clip {
        Clip::from_bytes(include_bytes!(
            "../../../assets/workshop/animations/walk.vrma"
        ))
        .expect("embedded CC0 walking clip")
    }

    /// Creates unbound playback; rig discovery waits for the loaded scene.
    ///
    /// # Panics
    /// Panics if the compiled-in walking resource is invalid, an installation invariant.
    pub(crate) fn new(clip: Option<Clip>, foot_ik: bool) -> Self {
        Self {
            clip,
            managed_idle: None,
            managed_walk: None,
            contacts: None,
            plants: Default::default(),
            last_foot_ik: foot_ik,
            plant_metrics: Default::default(),
            plant_pixels_per_meter: 1.0,
            reference: None,
            live: None,
            error: None,
            walk_clip: Self::bundled_walk(),
            rig: None,
            foot_ik,
            debug_ik: false,
            debug_skeleton: false,
            skeleton: Vec::new(),
            legs: Vec::new(),
            seconds: 0.0,
            last: 0.0,
            ik_weight: if foot_ik { 1.0 } else { 0.0 },
            ik_velocity: 0.0,
            travel: None,
            ragdoll: ragdoll::Ragdoll::default(),
            dancing: false,
            dance_locks: [false; 3],
            dance_hips_x: 0.0,
        }
    }
}

/// Binds the loaded humanoid, samples its provider and applies placement before IK.
/// Provider failures remain on Playback for the owning session to report.
pub(crate) fn animate(world: &mut World) {
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        if playback.clip.is_none() || playback.error.is_some() {
            return;
        }
        if playback.rig.is_none() {
            // Bind only after the scene supplies the required humanoid joints.
            // Local rest transforms and world calibration remain separate.
            let joints: HashMap<Bone, Joint> = world
                .query::<(Entity, &Bone, &Transform, &GlobalTransform)>()
                .iter(world)
                .map(|(entity, bone, rest, global)| {
                    (
                        *bone,
                        Joint {
                            entity,
                            rest: *rest,
                            world: global.to_matrix(),
                            dynamics: PoseDynamics::new(*rest),
                        },
                    )
                })
                .collect();
            if let Some(reference) = &playback.reference {
                let max = reference
                    .rest()
                    .iter()
                    .filter_map(|(bone, source)| {
                        joints.get(bone).map(|target| {
                            source
                                .translation
                                .distance(target.rest.translation)
                                .max(source.rotation.angle_between(target.rest.rotation))
                        })
                    })
                    .fold(0.0_f32, f32::max);
                if max >= 0.001 {
                    playback.error = Some(format!("reference rig bind mismatch: {max}"));
                    return;
                }
                eprintln!("Original-rig reference bind error: {max:.8}");
            }
            let Some(hips) = joints.get(&Bone::Hips) else {
                return;
            };
            let Some(left) = joints.get(&Bone::LeftFoot) else {
                return;
            };
            let Some(right) = joints.get(&Bone::RightFoot) else {
                return;
            };
            let position = hips.world.transform_point3(Vec3::ZERO);
            if position.y < 0.1 {
                return;
            }
            let feet = [
                left.world.transform_point3(Vec3::ZERO),
                right.world.transform_point3(Vec3::ZERO),
            ];
            eprintln!(
                "Humanoid ready: {} mapped bones; idle with foot IK={}",
                joints.len(),
                playback.foot_ik
            );
            let mut arm_calibration = [Quat::IDENTITY; 2];
            if world.contains_resource::<CalibrateArms>() {
                for (index, (upper, lower)) in [
                    (Bone::LeftUpperArm, Bone::LeftLowerArm),
                    (Bone::RightUpperArm, Bone::RightLowerArm),
                ]
                .into_iter()
                .enumerate()
                {
                    if let (Some(upper), Some(lower)) = (joints.get(&upper), joints.get(&lower)) {
                        let direction =
                            lower.world.w_axis.truncate() - upper.world.w_axis.truncate();
                        if let Some(from) = direction.try_normalize()
                            && from.x.abs() > 0.5
                        {
                            arm_calibration[index] =
                                Quat::from_rotation_arc(from, Vec3::X * from.x.signum());
                        }
                    }
                }
            }
            playback.rig = Some(Rig {
                joints,
                hips_height: position.y,
                feet,
                max_error: 0.0,
                arm_calibration,
            });
        }
        if let Some(walk) = playback.managed_walk.clone()
            && !playback
                .contacts
                .as_ref()
                .is_some_and(|contacts| contacts.matches(&walk))
        {
            let rig = playback.rig.as_ref().expect("initialized rig");
            let contacts = plant::WalkContacts::analyze(walk, rig, world);
            if let Some(stride) = contacts.stride {
                eprintln!("Foot contacts: inferred stride {stride:.3}m per cycle");
            } else {
                eprintln!("Foot contacts: no reliable stance windows; height correction only");
            }
            playback.contacts = Some(contacts);
            playback.clear_foot_plants();
        }
        if playback.travel.is_some_and(|travel| travel.reset_plants)
            || (playback.foot_ik && !playback.last_foot_ik && playback.ik_weight <= 0.001)
        {
            playback.clear_foot_plants();
        }
        playback.last_foot_ik = playback.foot_ik;
        let clip = playback.clip.as_ref().expect("idle clip checked above");
        let rig = playback.rig.as_ref().expect("initialized rig");
        let travel = playback.travel.unwrap_or_default();
        // Providers own authored evaluation; navigation retains desktop placement.
        // A failed provider never partially updates the scene's joint transforms.
        let (idle, walking) = if let Some(live) = &playback.live {
            let request = companion_plugin_api::motion::MotionSample {
                idle_time: playback.seconds,
                walk_time: travel.cycle * live.walk_duration(),
                blend: travel.blend,
                direction: travel.direction,
                foot_ik: playback.foot_ik,
            };
            let pose = live.sample(request).and_then(provider_pose);
            match pose {
                Ok(pose) => (pose.clone(), pose),
                Err(error) => {
                    playback.error = Some(format!("live motion provider failed: {error:#}"));
                    return;
                }
            }
        } else if let Some(reference) = &playback.reference {
            (
                reference.idle(playback.seconds),
                reference.sample(
                    travel.cycle * reference.walk_duration(),
                    true,
                    travel.direction,
                ),
            )
        } else {
            let (clip, idle_time) = playback
                .managed_idle
                .as_ref()
                .map_or((clip, playback.seconds), |(clip, time)| {
                    (clip.as_ref(), *time)
                });
            let walk = playback
                .managed_walk
                .as_deref()
                .unwrap_or(&playback.walk_clip);
            (
                sample(clip, idle_time.rem_euclid(clip.duration), rig),
                sample(walk, travel.cycle * walk.duration, rig),
            )
        };
        let dt = (playback.seconds - playback.last).clamp(0.0, 0.1);
        playback.last = playback.seconds;
        // Fade correction strength with continuous velocity when IK is toggled.
        let goal = if playback.foot_ik && !playback.ragdoll.is_active() && !playback.dancing {
            1.0
        } else {
            0.0
        };
        let offset = playback.ik_weight - goal;
        let change = (playback.ik_velocity + 18.0 * offset) * dt;
        let decay = (-18.0 * dt).exp();
        playback.ik_weight = (goal + (offset + change) * decay).clamp(0.0, 1.0);
        playback.ik_velocity = (playback.ik_velocity - 18.0 * change) * decay;
        let ik_weight = playback.ik_weight;
        let foot_ik = ik_weight > 0.0001;
        let native_reference = playback.reference.is_some();
        let live = playback.live.is_some();
        let dancing = playback.dancing;
        let dance_locks = playback.dance_locks;
        let pixel_scale = playback.plant_pixels_per_meter;
        let Playback {
            rig,
            contacts,
            plants,
            plant_metrics,
            ragdoll,
            dance_hips_x: out_dance_hips_x,
            ..
        } = &mut *playback;
        let rig = rig.as_mut().expect("initialized rig");
        for (bone, joint) in &mut rig.joints {
            let a = idle.get(bone).unwrap_or(&joint.rest);
            let b = walking.get(bone).unwrap_or(&joint.rest);
            if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
                *local = joint.rest;
                let target =
                    Transform::from_translation(a.translation.lerp(b.translation, travel.blend))
                        .with_rotation(a.rotation.slerp(b.rotation, travel.blend))
                        .with_scale(joint.rest.scale);
                *local = joint.dynamics.advance(target, dt);
            }
        }
        // Live providers blend authored directional clips, including heading.
        // Native forward-facing VRMA tracks still need the controller's turn.
        let facing = if live {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_y(travel.yaw)
        };
        let mut dance_hips_x = 0.0;
        if let Some(hips) = rig.joints.get(&Bone::Hips) {
            let parent = parent_matrix(world, hips.entity);
            let (_, rotation, mut position) =
                matrix(world, hips.entity).to_scale_rotation_translation();
            // Root placement owns the floor. Retargeted hips translation must
            // not make the entire avatar chase an unrelated source rig's Y.
            let lowest = [Bone::LeftFoot, Bone::RightFoot]
                .iter()
                .map(|bone| self::position(world, rig.joints[bone].entity).y)
                .fold(f32::INFINITY, f32::min);
            if !native_reference && !live && !dancing {
                position.y += rig.feet[0].y.min(rig.feet[1].y) - lowest;
            }
            if dancing {
                let rest_world_hips = hips.world.w_axis.truncate();
                if dance_locks[0] {
                    position.x = rest_world_hips.x;
                }
                if dance_locks[1] {
                    position.y = rest_world_hips.y;
                }
                if dance_locks[2] {
                    position.z = rest_world_hips.z;
                }
                dance_hips_x = position.x - rest_world_hips.x;
            }
            let (_, parent_rotation, _) = parent.to_scale_rotation_translation();
            if let Some(mut local) = world.get_mut::<Transform>(hips.entity) {
                local.translation = parent
                    .inverse()
                    .transform_point3(facing * position + Vec3::X * travel.x);
                local.rotation = (parent_rotation.inverse() * facing * rotation).normalize();
            }
        }
        *out_dance_hips_x = dance_hips_x;
        // IK is a correction of the already-sampled pose, never a gait source.
        // Ground correction keeps authored X/Z and lifted feet. Rest-pose foot
        // locks would force every idle gesture into the same stance.
        let targets: [Vec3; 2] = std::array::from_fn(|side| {
            // The bundled procedural VRMA idle has no authored stance tracks;
            // retain its established planted-foot behavior. Original-rig clips
            // supply their own stance and must never inherit this fallback lock.
            if !native_reference
                && !live
                && travel.blend <= f32::EPSILON
                && travel.yaw.abs() < 0.0001
            {
                return rig.feet[side] + Vec3::X * travel.x;
            }
            let bone = [Bone::LeftFoot, Bone::RightFoot][side];
            let mut target = position(world, rig.joints[&bone].entity);
            target.y = target.y.max(rig.feet[side].y);
            target
        });
        let mut debug_legs = Vec::with_capacity(2);
        {
            let mut max_error = 0.0_f32;
            for (side, chain) in [
                [Bone::LeftUpperLeg, Bone::LeftLowerLeg, Bone::LeftFoot],
                [Bone::RightUpperLeg, Bone::RightLowerLeg, Bone::RightFoot],
            ]
            .iter()
            .enumerate()
            {
                let Some(upper) = rig.joints.get(&chain[0]) else {
                    continue;
                };
                let Some(lower) = rig.joints.get(&chain[1]) else {
                    continue;
                };
                let Some(foot) = rig.joints.get(&chain[2]) else {
                    continue;
                };
                let root = position(world, upper.entity);
                let middle = position(world, lower.entity);
                let end = position(world, foot.entity);
                let (_, authored_orientation, _) =
                    matrix(world, foot.entity).to_scale_rotation_translation();
                let upper_length = (middle - root).length();
                let lower_length = (end - middle).length();
                let mut expected = targets[side];
                let mut anchor = None;
                let mut stance_weight = 0.0;
                let mut sole_offset = Vec3::ZERO;
                if let Some(contacts) = contacts {
                    sole_offset = authored_orientation * contacts.soles[side];
                    // Delay new contacts until facing is close to the direction of travel.
                    // Release existing ones through their normal fade when returning to idle.
                    let contact = contacts.stride.is_some()
                        && travel.plant
                        && travel.blend >= 0.8
                        && travel.yaw.abs() >= 1.1
                        && contacts.at(side, travel.cycle);
                    (anchor, stance_weight) = plants[side].correction(
                        contact,
                        foot_ik,
                        end + sole_offset,
                        sole_offset,
                        root,
                        (
                            (upper_length - lower_length).abs() + 0.001,
                            (upper_length + lower_length - 0.001).max(0.0),
                        ),
                        dt,
                    );
                    if let Some(pin) = anchor {
                        expected = expected.lerp(pin - sole_offset, stance_weight);
                    }
                }
                let target = end.lerp(expected, ik_weight);
                if let Some(knee) = crate::app::animation::ik::knee(
                    root,
                    target,
                    // Use the FK knee as the pole to preserve the authored bend.
                    // A straight leg falls back to the avatar's forward direction.
                    if (middle - root).cross(end - root).length_squared() > 1e-10 {
                        middle
                    } else {
                        root + facing * Vec3::Z
                    },
                    upper_length,
                    lower_length,
                )
                .filter(|_| foot_ik && target.distance(end) > 0.000001)
                {
                    rotate_towards(world, upper.entity, middle - root, knee - root);
                    let knee = position(world, lower.entity);
                    let end = position(world, foot.entity);
                    rotate_towards(world, lower.entity, end - knee, target - knee);
                    let (_, parent_orientation, _) =
                        parent_matrix(world, foot.entity).to_scale_rotation_translation();
                    if let Some(mut transform) = world.get_mut::<Transform>(foot.entity) {
                        transform.rotation =
                            (parent_orientation.inverse() * authored_orientation).normalize();
                    }
                    max_error = max_error.max(position(world, foot.entity).distance(target));
                }
                if let Some(anchor) = anchor
                    && stance_weight >= 0.999
                    && (ik_weight >= 0.999 || ik_weight <= 0.001)
                {
                    let actual = position(world, foot.entity) + sole_offset;
                    plant_metrics[usize::from(foot_ik)].observe(anchor, actual, pixel_scale);
                }
                debug_legs.push(LegDebug {
                    anchor: anchor.filter(|_| foot_ik && stance_weight > 0.01),
                    fk: [root, middle, end],
                    solved: [
                        position(world, upper.entity),
                        position(world, lower.entity),
                        position(world, foot.entity),
                    ],
                    target: expected,
                });
            }
            {
                if max_error > rig.max_error + 0.001 {
                    eprintln!("Foot IK target error: {max_error:.5}m");
                }
                rig.max_error = rig.max_error.max(max_error);
            }
        }
        ragdoll::apply(ragdoll, world, rig, facing);
        playback.legs = debug_legs;
    });
}

/// Navigation snapshot consumed by animation, with heading in radians and normalized phase.
#[derive(Clone, Copy, Default)]
pub(crate) struct Travel {
    pub(crate) x: f32,
    pub(crate) yaw: f32,
    pub(crate) blend: f32,
    pub(crate) cycle: f32,
    pub(crate) direction: f32,
    pub(crate) idle: bool,
    pub(crate) plant: bool,
    pub(crate) reset_plants: bool,
}
impl From<&crate::app::navigation::Walk> for Travel {
    fn from(walk: &crate::app::navigation::Walk) -> Self {
        Self {
            x: walk.x,
            yaw: walk.yaw,
            blend: walk.blend,
            cycle: walk.cycle,
            direction: walk.direction,
            idle: walk.phase_name() == "idle",
            plant: walk.moving,
            reset_plants: walk.reset,
        }
    }
}

fn sample(clip: &Clip, seconds: f32, rig: &Rig) -> HashMap<Bone, Transform> {
    let mut pose = HashMap::with_capacity(clip.tracks.len());
    for track in &clip.tracks {
        let Some(joint) = rig.joints.get(&track.bone) else {
            continue;
        };
        let local = pose.entry(track.bone).or_insert(joint.rest);
        match track.sample(seconds) {
            PoseValue::Rotation(normalized) => {
                let (_, rest_world, _) = joint.world.to_scale_rotation_translation();
                let normalized = match track.bone {
                    Bone::LeftUpperArm => normalized * rig.arm_calibration[0],
                    Bone::RightUpperArm => normalized * rig.arm_calibration[1],
                    Bone::LeftLowerArm | Bone::LeftHand => {
                        let c = rig.arm_calibration[0];
                        c.inverse() * normalized * c
                    }
                    Bone::RightLowerArm | Bone::RightHand => {
                        let c = rig.arm_calibration[1];
                        c.inverse() * normalized * c
                    }
                    _ => normalized,
                };
                local.rotation = retarget(joint.rest.rotation, rest_world, normalized);
            }
            PoseValue::Hips(source) => {
                let destination = joint.world.transform_point3(Vec3::ZERO)
                    + (source - clip.rest_hips) * (rig.hips_height / clip.hips_height);
                let parent = joint.world * joint.rest.to_matrix().inverse();
                local.translation = parent.inverse().transform_point3(destination);
            }
        }
    }
    pose
}

pub(super) fn rotate_towards(world: &mut World, entity: Entity, from: Vec3, to: Vec3) {
    let (Some(from), Some(to)) = (from.try_normalize(), to.try_normalize()) else {
        return;
    };
    let (_, rotation, _) = matrix(world, entity).to_scale_rotation_translation();
    let (_, parent_rotation, _) = parent_matrix(world, entity).to_scale_rotation_translation();
    if let Some(mut local) = world.get_mut::<Transform>(entity) {
        local.rotation =
            (parent_rotation.inverse() * Quat::from_rotation_arc(from, to) * rotation).normalize();
    }
}
/// Computes the joint origin in world space from its current local ancestry.
pub(crate) fn position(world: &World, entity: Entity) -> Vec3 {
    matrix(world, entity).transform_point3(Vec3::ZERO)
}
/// Returns the current parent-to-world transform, or identity for a root.
pub(crate) fn parent_matrix(world: &World, entity: Entity) -> Mat4 {
    world
        .get::<ChildOf>(entity)
        .map_or(Mat4::IDENTITY, |parent| matrix(world, parent.parent()))
}
/// Accumulates local transforms along Bevy-owned parent links to the world root.
pub(crate) fn matrix(world: &World, entity: Entity) -> Mat4 {
    // ChildOf is maintained by Bevy's acyclic relationship hierarchy. Parent
    // absence terminates this walk; a missing local transform contributes identity.
    let mut result = Mat4::IDENTITY;
    let mut cursor = Some(entity);
    while let Some(entity) = cursor {
        if let Some(transform) = world.get::<Transform>(entity) {
            result = transform.to_matrix() * result;
        }
        cursor = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    result
}

// VRMA normalized world-space rotation -> target rest basis. Including the
// avatar root's facing transform handles the VRM 0/1 coordinate difference.
fn retarget(local: Quat, world: Quat, normalized: Quat) -> Quat {
    (local * world.inverse() * normalized * world).normalize()
}

fn provider_pose(
    joints: Vec<companion_plugin_api::motion::PoseJoint>,
) -> anyhow::Result<HashMap<Bone, Transform>> {
    joints
        .into_iter()
        .map(|joint| {
            let bone: Bone = serde_json::from_value(serde_json::Value::String(joint.bone))?;
            let transform = Transform::from_translation(Vec3::from_array(joint.position))
                .with_rotation(Quat::from_array(joint.rotation).normalize());
            Ok((bone, transform))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Fixture {
        sample_times: Vec<f32>,
        duration: f32,
        track_count: usize,
        maximum_foot_error: f32,
        rig: HashMap<Bone, [f32; 3]>,
        walking: WalkingFixture,
        arms: HashMap<Bone, [f32; 3]>,
        walk_samples: Vec<f32>,
        minimum_rotation_change: f32,
    }
    #[derive(Deserialize)]
    struct WalkingFixture {
        steps: usize,
        span: f32,
        pixels_per_meter: f32,
        duration: f32,
        dt: f32,
        maximum_foot_error: f32,
    }

    #[test]
    fn live_directional_pose_is_not_turned_again_by_the_host() {
        use companion_plugin_api::motion::{MotionEvaluator, MotionSample, PoseJoint};
        struct Directional;
        impl MotionEvaluator for Directional {
            fn walk_duration(&self) -> f32 {
                1.0
            }
            fn sample(&self, request: MotionSample) -> anyhow::Result<Vec<PoseJoint>> {
                Ok(vec![PoseJoint {
                    bone: "hips".into(),
                    position: [0.0, 1.0, 0.0],
                    rotation: Quat::from_rotation_y(
                        request.direction * std::f32::consts::FRAC_PI_2,
                    )
                    .to_array(),
                }])
            }
        }
        let mut world = World::new();
        let hips = world.spawn(Transform::from_translation(Vec3::Y)).id();
        let left = world
            .spawn((Transform::from_xyz(-0.1, -1.0, 0.0), ChildOf(hips)))
            .id();
        let right = world
            .spawn((Transform::from_xyz(0.1, -1.0, 0.0), ChildOf(hips)))
            .id();
        let joints = [
            (Bone::Hips, hips),
            (Bone::LeftFoot, left),
            (Bone::RightFoot, right),
        ]
        .into_iter()
        .map(|(bone, entity)| {
            (
                bone,
                Joint {
                    entity,
                    rest: *world.get::<Transform>(entity).unwrap(),
                    world: matrix(&world, entity),
                    dynamics: PoseDynamics::new(*world.get::<Transform>(entity).unwrap()),
                },
            )
        })
        .collect();
        let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), false);
        playback.live = Some(Box::new(Directional));
        playback.rig = Some(Rig {
            joints,
            hips_height: 1.0,
            feet: [Vec3::new(-0.1, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.0)],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        });
        world.insert_resource(playback);
        for direction in [-1.0, 1.0] {
            world.resource_mut::<Playback>().travel = Some(Travel {
                blend: 1.0,
                direction,
                yaw: direction * std::f32::consts::FRAC_PI_2,
                ..Default::default()
            });
            animate(&mut world);
            assert!(world.resource::<Playback>().error.is_none());
            let forward = world.get::<Transform>(hips).unwrap().rotation * Vec3::Z;
            assert!(
                forward.x * direction > 0.9999,
                "authored heading must follow travel"
            );
            assert!(
                forward.z.abs() < 0.0001,
                "host must not add a second quarter turn"
            );
        }
    }
    #[test]
    fn feet_stay_planted_across_the_idle_loop_and_fk_still_moves_hips() {
        let fixture: Fixture =
            serde_json::from_str(include_str!("tests/animation.json")).expect("animation fixtures");
        let clip = Clip::from_bytes(include_bytes!(
            "../../../assets/workshop/animations/idle.vrma"
        ))
        .expect("original VRMA clip");
        assert_eq!(clip.duration, fixture.duration);
        assert_eq!(clip.tracks.len(), fixture.track_count);
        let mut world = World::new();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_translation(Vec3::from_array(fixture.rig[&Bone::Hips])),
                GlobalTransform::IDENTITY,
            ))
            .id();
        let mut feet = Vec::new();
        for chain in [
            [Bone::LeftUpperLeg, Bone::LeftLowerLeg, Bone::LeftFoot],
            [Bone::RightUpperLeg, Bone::RightLowerLeg, Bone::RightFoot],
        ] {
            let mut parent = hips;
            for bone in chain {
                let entity = world
                    .spawn((
                        bone,
                        Transform::from_translation(Vec3::from_array(fixture.rig[&bone])),
                        GlobalTransform::IDENTITY,
                        ChildOf(parent),
                    ))
                    .id();
                parent = entity;
            }
            feet.push(parent);
        }
        let mut parent = hips;
        let mut arm_entities = Vec::new();
        for bone in [Bone::LeftUpperArm, Bone::LeftLowerArm] {
            let entity = world
                .spawn((
                    bone,
                    Transform::from_translation(Vec3::from_array(fixture.arms[&bone])),
                    GlobalTransform::IDENTITY,
                    ChildOf(parent),
                ))
                .id();
            arm_entities.push(entity);
            parent = entity;
        }
        let entities: Vec<Entity> = world.query::<Entity>().iter(&world).collect();
        for entity in entities {
            let global = GlobalTransform::from(matrix(&world, entity));
            world.entity_mut(entity).insert(global);
        }
        let targets: Vec<Vec3> = feet.iter().map(|e| position(&world, *e)).collect();
        world.insert_resource(Playback::new(Some(clip), true));
        let mut hip_positions = Vec::new();
        for seconds in fixture.sample_times {
            world.resource_mut::<Playback>().seconds = seconds;
            animate(&mut world);
            hip_positions.push(position(&world, hips));
            for (foot, target) in feet.iter().zip(&targets) {
                assert!(position(&world, *foot).distance(*target) < fixture.maximum_foot_error);
            }
        }
        assert!(
            hip_positions
                .windows(2)
                .any(|p| p[0].distance(p[1]) > fixture.maximum_foot_error),
            "clip must move, not freeze to hold the feet"
        );
        world.resource_mut::<Playback>().foot_ik = false;
        // Disabling IK releases contact gradually; give the fade time to settle.
        for _ in 0..120 {
            world.resource_mut::<Playback>().seconds += 1.0 / 30.0;
            animate(&mut world);
        }
        assert!(
            feet.iter()
                .zip(&targets)
                .any(|(foot, target)| position(&world, *foot).distance(*target)
                    > fixture.maximum_foot_error),
            "disabling IK must expose the authored hips displacement"
        );
        // A walk remains a whole-body FK animation with the IK layer disabled.
        let mut rotations = Vec::new();
        for cycle in fixture.walk_samples {
            let mut playback = world.resource_mut::<Playback>();
            playback.travel = Some(Travel {
                blend: 1.0,
                cycle,
                ..Default::default()
            });
            animate(&mut world);
            let floor = targets.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
            let lowest = feet
                .iter()
                .map(|foot| position(&world, *foot).y)
                .fold(f32::INFINITY, f32::min);
            assert!(
                (lowest - floor).abs() < fixture.maximum_foot_error,
                "walk root must keep the support foot at the fixed floor without IK"
            );
            rotations.push((
                world.get::<Transform>(arm_entities[0]).unwrap().rotation,
                world.get::<Transform>(feet[0]).unwrap().rotation,
            ));
        }
        assert!(
            rotations
                .windows(2)
                .any(|r| r[0].0.angle_between(r[1].0) > fixture.minimum_rotation_change),
            "walk must swing an arm without IK"
        );
        assert!(
            rotations
                .windows(2)
                .any(|r| r[0].1.angle_between(r[1].1) > fixture.minimum_rotation_change),
            "walk must animate feet without IK"
        );
        world.resource_mut::<Playback>().foot_ik = true;
        let mut walk = crate::app::navigation::Walk::default();
        walk.configure_motion(fixture.walking.pixels_per_meter, fixture.walking.duration);
        for frame in 0..fixture.walking.steps {
            walk.advance(fixture.walking.dt, fixture.walking.span);
            let mut playback = world.resource_mut::<Playback>();
            playback.seconds = frame as f32 * fixture.walking.dt;
            playback.travel = Some(Travel::from(&walk));
            animate(&mut world);
            assert!(
                world.resource::<Playback>().max_error() < fixture.walking.maximum_foot_error,
                "walking feet must reach their stance/swing targets, including edge turns"
            );
        }
    }

    #[test]
    fn retargeting_changes_basis_without_changing_the_normalized_pose() {
        for world in [
            Quat::IDENTITY,
            Quat::from_rotation_y(std::f32::consts::PI),
            Quat::from_rotation_x(0.7),
        ] {
            let local = Quat::from_rotation_z(0.2);
            let normalized = Quat::from_rotation_z(0.8);
            let pose = retarget(local, world, normalized);
            let recovered = (world * local.inverse() * pose * world.inverse()).normalize();
            assert!(recovered.dot(normalized).abs() > 0.99999);
        }
    }
}

/// Per-frame world-space measurements; visualization never feeds the solver.
struct LegDebug {
    anchor: Option<Vec3>,
    fk: [Vec3; 3],
    solved: [Vec3; 3],
    target: Vec3,
}

/// Draws authored legs (blue), solved legs (green), targets (amber), and error (red).
pub(crate) fn draw_ik(playback: bevy::prelude::Res<Playback>, mut gizmos: bevy::prelude::Gizmos) {
    if playback.debug_skeleton {
        for &(a, b) in &playback.skeleton {
            gizmos.line(a, b, bevy::prelude::Color::srgb(0.8, 0.3, 1.0));
        }
    }
    if !playback.debug_ik {
        return;
    }
    let blue = bevy::prelude::Color::srgb(0.15, 0.55, 1.0);
    let green = bevy::prelude::Color::srgb(0.2, 1.0, 0.35);
    let amber = bevy::prelude::Color::srgb(1.0, 0.7, 0.1);
    let red = bevy::prelude::Color::srgb(1.0, 0.1, 0.1);
    let cyan = bevy::prelude::Color::srgb(0.2, 0.95, 1.0);
    for leg in &playback.legs {
        for pair in leg.fk.windows(2) {
            gizmos.line(pair[0], pair[1], blue);
        }
        for pair in leg.solved.windows(2) {
            gizmos.line(pair[0], pair[1], green);
        }
        for point in leg.solved {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                gizmos.line(point - axis * 0.012, point + axis * 0.012, green);
            }
        }
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            gizmos.line(leg.target - axis * 0.025, leg.target + axis * 0.025, amber);
        }
        if let Some(anchor) = leg.anchor {
            for axis in [Vec3::X, Vec3::Z] {
                gizmos.line(anchor - axis * 0.042, anchor + axis * 0.042, cyan);
            }
            gizmos.line(anchor, leg.target, cyan);
        }
        gizmos.line(leg.solved[2], leg.target, red);
    }
}

/// Local FK pose follower. Velocities survive clip/state changes, so a new
/// target cannot instantly reverse a joint. IK runs after this stage.
struct PoseDynamics {
    pose: Transform,
    linear: Vec3,
    angular: Vec3,
    initialized: bool,
}
impl PoseDynamics {
    fn new(pose: Transform) -> Self {
        Self {
            pose,
            linear: Vec3::ZERO,
            angular: Vec3::ZERO,
            initialized: false,
        }
    }
    fn advance(&mut self, target: Transform, dt: f32) -> Transform {
        if !self.initialized || dt <= 0.0 {
            self.initialized = true;
            self.pose = target;
            return target;
        }
        // Exact critically damped response in local metres and quaternion log
        // coordinates. Hemisphere selection keeps rotation errors on the short arc.
        let omega = 35.0;
        let decay = (-omega * dt).exp();
        let offset = self.pose.translation - target.translation;
        let change = (self.linear + offset * omega) * dt;
        self.pose.translation = target.translation + (offset + change) * decay;
        self.linear = (self.linear - change * omega) * decay;
        let mut error = target.rotation.inverse() * self.pose.rotation;
        if error.w < 0.0 {
            error = -error;
        }
        let offset = error.to_scaled_axis();
        let change = (self.angular + offset * omega) * dt;
        self.pose.rotation =
            (target.rotation * Quat::from_scaled_axis((offset + change) * decay)).normalize();
        self.angular = (self.angular - change * omega) * decay;
        self.pose.scale = target.scale;
        self.pose
    }
}

#[cfg(test)]
mod dynamics_tests {
    use super::*;
    #[derive(serde::Deserialize)]
    struct Fixture {
        rates: Vec<usize>,
        seconds: usize,
        translation: [f32; 3],
        angle: f32,
        tolerance: f32,
    }
    #[test]
    fn pose_response_is_frame_rate_independent_and_preserves_velocity_on_reversal() {
        let fixture: Fixture =
            serde_json::from_str(include_str!("tests/pose-dynamics.json")).unwrap();
        let target = Transform::from_translation(Vec3::from_array(fixture.translation))
            .with_rotation(Quat::from_rotation_y(fixture.angle));
        for rate in fixture.rates {
            let mut follower = PoseDynamics::new(Transform::IDENTITY);
            follower.advance(Transform::IDENTITY, 0.0);
            for _ in 0..rate * fixture.seconds {
                follower.advance(target, 1.0 / rate as f32);
            }
            assert!(follower.pose.translation.distance(target.translation) < fixture.tolerance);
            assert!(follower.pose.rotation.angle_between(target.rotation) < fixture.tolerance);
        }
        let mut follower = PoseDynamics::new(Transform::IDENTITY);
        follower.advance(Transform::IDENTITY, 0.0);
        follower.advance(target, 0.02);
        let velocity = follower.linear;
        follower.advance(Transform::IDENTITY, 0.00001);
        assert!(
            follower.linear.dot(velocity) > 0.0,
            "reversing a target must not instantly reverse joint velocity"
        );
    }

    #[test]
    fn arm_calibration_aligns_a_pose_forearms_with_t_pose_target() {
        let a_angle = -40.0_f32.to_radians();
        let a_rot = Quat::from_rotation_z(a_angle);
        let from_a_dir = a_rot * Vec3::X;
        let cal_l = Quat::from_rotation_arc(from_a_dir, Vec3::X);

        let mut world = World::new();
        let upper = world.spawn(Transform::IDENTITY).id();
        let lower = world.spawn(Transform::IDENTITY).id();
        let make_joint = |entity| Joint {
            entity,
            rest: Transform::IDENTITY,
            world: Mat4::IDENTITY,
            dynamics: PoseDynamics::new(Transform::IDENTITY),
        };
        let rig = Rig {
            joints: [
                (Bone::LeftUpperArm, make_joint(upper)),
                (Bone::LeftLowerArm, make_joint(lower)),
            ]
            .into_iter()
            .collect(),
            hips_height: 1.0,
            feet: [Vec3::ZERO; 2],
            max_error: 0.0,
            arm_calibration: [cal_l, Quat::IDENTITY],
        };

        // T-pose target: upper arm hangs down -75 deg, forearm folds +120 deg upward.
        let t_upper = Quat::from_rotation_z(-75.0_f32.to_radians());
        let t_lower = Quat::from_rotation_y(-120.0_f32.to_radians());
        let clip = crate::app::clip::Clip::from_sampled_tracks(
            1.0,
            vec![0.0, 1.0],
            vec![
                crate::app::clip::SampledTrack::Rotation {
                    bone: Bone::LeftUpperArm,
                    rotations: vec![t_upper.to_array(), t_upper.to_array()],
                },
                crate::app::clip::SampledTrack::Rotation {
                    bone: Bone::LeftLowerArm,
                    rotations: vec![t_lower.to_array(), t_lower.to_array()],
                },
            ],
        );

        let pose = sample(&clip, 0.0, &rig);
        let a_upper = pose[&Bone::LeftUpperArm].rotation;
        let a_lower = pose[&Bone::LeftLowerArm].rotation;
        let forearm_dir_t_pose = (t_upper * t_lower) * Vec3::X;
        let forearm_dir_a_pose = (a_upper * a_lower) * from_a_dir;
        assert!(
            forearm_dir_t_pose.angle_between(forearm_dir_a_pose) < 1e-4,
            "A-pose forearm direction {forearm_dir_a_pose:?} diverged from T-pose {forearm_dir_t_pose:?}"
        );
    }
}

/// Captures the final humanoid skeleton after look and IK, without changing it.
pub(crate) fn collect_debug(world: &mut World) {
    let playback = world.resource::<Playback>();
    if !playback.debug_skeleton {
        return;
    }
    let Some(rig) = &playback.rig else {
        return;
    };
    let entities: std::collections::HashSet<_> = rig.joints.values().map(|j| j.entity).collect();
    let mut lines = Vec::with_capacity(entities.len());
    for &entity in &entities {
        let mut ancestor = entity;
        // Non-humanoid intermediary nodes are skipped. Stop at the scene root
        // or the defensive depth bound rather than trusting imported ancestry.
        for _ in 0..256 {
            let Some(parent) = world.get::<ChildOf>(ancestor) else {
                break;
            };
            ancestor = parent.parent();
            if entities.contains(&ancestor) {
                lines.push((position(world, ancestor), position(world, entity)));
                break;
            }
        }
    }
    world.resource_mut::<Playback>().skeleton = lines;
}
