pub use crate::clip::Clip;
use crate::clip::PoseValue;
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
}
struct Rig {
    joints: HashMap<Bone, Joint>,
    hips_height: f32,
    feet: [Vec3; 2],
    max_error: f32,
}
#[derive(Resource)]
pub struct Playback {
    clip: Option<Clip>,
    pub walk_clip: Clip,
    pub reference: Option<crate::mate::Reference>,
    pub live: Option<Box<dyn companion_plugin_api::motion::MotionEvaluator>>,
    pub error: Option<String>,
    rig: Option<Rig>,
    pub foot_ik: bool,
    pub seconds: f32,
    pub travel: Option<Travel>,
}
impl Playback {
    pub fn walk_duration(&self) -> f32 {
        if let Some(live) = &self.live {
            live.walk_duration()
        } else {
            self.reference
                .as_ref()
                .map_or(self.walk_clip.duration, |r| r.walk_duration())
        }
    }

    pub fn max_error(&self) -> f32 {
        self.rig.as_ref().map_or(0.0, |rig| rig.max_error)
    }
    pub fn new(clip: Option<Clip>, foot_ik: bool) -> Self {
        Self {
            clip,
            reference: None,
            live: None,
            error: None,
            walk_clip: Clip::from_bytes(include_bytes!("../assets/walk.vrma"))
                .expect("embedded CC0 walking clip"),
            rig: None,
            foot_ik,
            seconds: 0.0,
            travel: None,
        }
    }
}

pub fn animate(world: &mut World) {
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        if playback.clip.is_none() || playback.error.is_some() {
            return;
        }
        if playback.rig.is_none() {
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
            playback.rig = Some(Rig {
                joints,
                hips_height: position.y,
                feet,
                max_error: 0.0,
            });
        }
        let clip = playback.clip.as_ref().expect("idle clip checked above");
        let rig = playback.rig.as_ref().expect("initialized rig");
        let travel = playback.travel.unwrap_or_default();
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
                reference.sample(playback.seconds, false, travel.direction),
                reference.sample(
                    travel.cycle * reference.walk_duration(),
                    true,
                    travel.direction,
                ),
            )
        } else {
            (
                sample(clip, playback.seconds.rem_euclid(clip.duration), rig),
                sample(
                    &playback.walk_clip,
                    travel.cycle * playback.walk_clip.duration,
                    rig,
                ),
            )
        };
        for (bone, joint) in &rig.joints {
            let a = idle.get(bone).unwrap_or(&joint.rest);
            let b = walking.get(bone).unwrap_or(&joint.rest);
            if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
                *local = joint.rest;
                local.rotation = a.rotation.slerp(b.rotation, travel.blend);
                local.translation = a.translation.lerp(b.translation, travel.blend);
            }
        }
        // Live providers blend authored directional clips, including heading.
        // Native forward-facing VRMA tracks still need the controller's turn.
        let facing = if playback.live.is_some() {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_y(travel.yaw)
        };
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
            if playback.reference.is_none() && playback.live.is_none() {
                position.y += rig.feet[0].y.min(rig.feet[1].y) - lowest;
            }
            let (_, parent_rotation, _) = parent.to_scale_rotation_translation();
            if let Some(mut local) = world.get_mut::<Transform>(hips.entity) {
                local.translation = parent
                    .inverse()
                    .transform_point3(facing * position + Vec3::X * travel.x);
                local.rotation = (parent_rotation.inverse() * facing * rotation).normalize();
            }
        }
        // IK is a correction of the already-sampled pose, never a gait source.
        let targets: [Vec3; 2] = std::array::from_fn(|side| {
            let bone = [Bone::LeftFoot, Bone::RightFoot][side];
            let foot = &rig.joints[&bone];
            if travel.blend <= f32::EPSILON && travel.yaw.abs() < 0.0001 {
                rig.feet[side] + Vec3::X * travel.x
            } else {
                let mut target = position(world, foot.entity);
                target.y = target.y.max(rig.feet[side].y);
                target
            }
        });
        if playback.foot_ik {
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
                let target = targets[side];
                if target.distance(end) < 0.000001 {
                    continue;
                }
                let (_, authored_orientation, _) =
                    matrix(world, foot.entity).to_scale_rotation_translation();
                if let Some(knee) = crate::ik::knee(
                    root,
                    target,
                    root + facing * Vec3::Z,
                    (middle - root).length(),
                    (end - middle).length(),
                ) {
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
            }
            if let Some(rig) = &mut playback.rig {
                if max_error > rig.max_error + 0.001 {
                    eprintln!("Foot IK target error: {max_error:.5}m");
                }
                rig.max_error = rig.max_error.max(max_error);
            }
        }
    });
}

#[derive(Clone, Copy, Default)]
pub struct Travel {
    pub x: f32,
    pub yaw: f32,
    pub blend: f32,
    pub cycle: f32,
    pub direction: f32,
    pub idle: bool,
}
impl From<&crate::frame::Walk> for Travel {
    fn from(walk: &crate::frame::Walk) -> Self {
        Self {
            x: walk.x,
            yaw: walk.yaw,
            blend: walk.blend,
            cycle: walk.cycle,
            direction: walk.direction,
            idle: walk.phase_name() == "idle",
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

fn rotate_towards(world: &mut World, entity: Entity, from: Vec3, to: Vec3) {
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
pub(crate) fn position(world: &World, entity: Entity) -> Vec3 {
    matrix(world, entity).transform_point3(Vec3::ZERO)
}
pub(crate) fn parent_matrix(world: &World, entity: Entity) -> Mat4 {
    world
        .get::<ChildOf>(entity)
        .map_or(Mat4::IDENTITY, |parent| matrix(world, parent.parent()))
}
pub(crate) fn matrix(world: &World, entity: Entity) -> Mat4 {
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
        let fixture: Fixture = serde_json::from_str(include_str!("../tests/animation.json"))
            .expect("animation fixtures");
        let clip =
            Clip::from_bytes(include_bytes!("../assets/idle.vrma")).expect("original VRMA clip");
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
        animate(&mut world);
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
        let mut walk = crate::frame::Walk::default();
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
