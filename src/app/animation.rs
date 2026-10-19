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
    gait: Option<Gait>,
}
#[derive(Resource)]
pub struct Playback {
    clip: Option<Clip>,
    rig: Option<Rig>,
    foot_ik: bool,
    pub seconds: f32,
    pub travel: Option<Travel>,
}
impl Playback {
    pub fn max_error(&self) -> f32 {
        self.rig.as_ref().map_or(0.0, |rig| rig.max_error)
    }
    pub fn new(clip: Option<Clip>, foot_ik: bool) -> Self {
        Self {
            clip,
            rig: None,
            foot_ik,
            seconds: 0.0,
            travel: None,
        }
    }
}

pub fn animate(world: &mut World) {
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        if playback.clip.is_none() {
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
                gait: None,
            });
        }
        let Some(clip) = &playback.clip else {
            return;
        };
        let Some(rig) = &playback.rig else {
            return;
        };
        for joint in rig.joints.values() {
            if let Some(mut transform) = world.get_mut::<Transform>(joint.entity) {
                *transform = joint.rest;
            }
        }
        let seconds = playback.seconds.rem_euclid(clip.duration);
        for track in &clip.tracks {
            let Some(joint) = rig.joints.get(&track.bone) else {
                continue;
            };
            match track.sample(seconds) {
                PoseValue::Rotation(normalized) => {
                    let (_, rest_world, _) = joint.world.to_scale_rotation_translation();
                    if let Some(mut transform) = world.get_mut::<Transform>(joint.entity) {
                        transform.rotation = retarget(joint.rest.rotation, rest_world, normalized);
                    }
                }
                PoseValue::Hips(source) => {
                    // VRMA hips coordinates are normalized by rest hips height.
                    let destination = joint.world.transform_point3(Vec3::ZERO)
                        + (source - clip.rest_hips) * (rig.hips_height / clip.hips_height);
                    let parent = parent_matrix(world, joint.entity);
                    if let Some(mut transform) = world.get_mut::<Transform>(joint.entity) {
                        transform.translation = parent.inverse().transform_point3(destination);
                    }
                }
            }
        }
        let travel = playback.travel;
        let mut targets = rig.feet;
        let facing = travel.filter(|t| t.moving).map_or(Quat::IDENTITY, |t| {
            Quat::from_rotation_y(t.direction * std::f32::consts::FRAC_PI_2)
        });
        if let Some(travel) = travel {
            if let Some(hips) = rig.joints.get(&Bone::Hips) {
                let parent = parent_matrix(world, hips.entity);
                let current = matrix(world, hips.entity);
                let (_, rotation, position) = current.to_scale_rotation_translation();
                let displacement =
                    Vec3::new(travel.x, if travel.moving { -0.035 } else { 0.0 }, 0.0);
                let destination = facing * position + displacement;
                let (_, parent_rotation, _) = parent.to_scale_rotation_translation();
                if let Some(mut transform) = world.get_mut::<Transform>(hips.entity) {
                    transform.translation = parent.inverse().transform_point3(destination);
                    transform.rotation =
                        (parent_rotation.inverse() * facing * rotation).normalize();
                }
            }
            let base = rig.feet.map(|foot| facing * foot + Vec3::X * travel.x);
            let rig = playback.rig.as_mut().expect("initialized rig");
            if travel.reset || rig.gait.is_none() || !travel.moving {
                rig.gait = Some(Gait::new(base));
            }
            targets = if travel.moving {
                rig.gait
                    .as_mut()
                    .expect("initialized gait")
                    .sample(travel, base)
            } else {
                base
            };
        }
        let rig = playback.rig.as_ref().expect("initialized rig");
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
                    let (_, rest_orientation, _) = foot.world.to_scale_rotation_translation();
                    let (_, parent_orientation, _) =
                        parent_matrix(world, foot.entity).to_scale_rotation_translation();
                    if let Some(mut transform) = world.get_mut::<Transform>(foot.entity) {
                        transform.rotation =
                            (parent_orientation.inverse() * facing * rest_orientation).normalize();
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

#[derive(Clone, Copy)]
pub struct Travel {
    pub x: f32,
    pub distance: f32,
    pub direction: f32,
    pub moving: bool,
    pub reset: bool,
}
struct Step {
    planted: Vec3,
    start: Vec3,
    goal: Vec3,
    swing: bool,
}
struct Gait {
    feet: [Step; 2],
}
impl Gait {
    fn new(feet: [Vec3; 2]) -> Self {
        Self {
            feet: feet.map(|position| Step {
                planted: position,
                start: position,
                goal: position,
                swing: false,
            }),
        }
    }
    fn sample(&mut self, travel: Travel, base: [Vec3; 2]) -> [Vec3; 2] {
        std::array::from_fn(|side| {
            let phase = (travel.distance / 0.22 + side as f32 * 0.5).rem_euclid(1.0);
            let step = &mut self.feet[side];
            if phase < 0.4 {
                if !step.swing {
                    step.start = step.planted;
                    step.goal = base[side] + Vec3::X * travel.direction * 0.11;
                    step.swing = true;
                }
                let t = phase / 0.4;
                let smooth = t * t * (3.0 - 2.0 * t);
                step.start.lerp(step.goal, smooth)
                    + Vec3::Y * (std::f32::consts::PI * t).sin() * 0.045
            } else {
                if step.swing {
                    step.planted = step.goal;
                    step.swing = false;
                }
                step.planted
            }
        })
    }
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
fn position(world: &World, entity: Entity) -> Vec3 {
    matrix(world, entity).transform_point3(Vec3::ZERO)
}
fn parent_matrix(world: &World, entity: Entity) -> Mat4 {
    world
        .get::<ChildOf>(entity)
        .map_or(Mat4::IDENTITY, |parent| matrix(world, parent.parent()))
}
fn matrix(world: &World, entity: Entity) -> Mat4 {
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
    }
    #[derive(Deserialize)]
    struct WalkingFixture {
        steps: usize,
        span: f32,
        dt: f32,
        maximum_foot_error: f32,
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
        world.resource_mut::<Playback>().foot_ik = true;
        let mut walk = crate::frame::Walk::default();
        for frame in 0..fixture.walking.steps {
            walk.advance(fixture.walking.dt, fixture.walking.span);
            let mut playback = world.resource_mut::<Playback>();
            playback.seconds = frame as f32 * fixture.walking.dt;
            playback.travel = Some(Travel {
                x: walk.x,
                distance: walk.distance,
                direction: walk.direction,
                moving: walk.moving,
                reset: walk.reset,
            });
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
