//! Additive idle tracking applied after the base pose, with no accumulated rotations.
use bevy::{
    math::{Quat, Vec3},
    prelude::{Entity, Resource, Transform, World},
};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use std::collections::HashMap;
/// Bevy resource owning the idle gaze target and transition dynamics.
#[derive(Resource)]
pub(crate) struct Look {
    pub(crate) target: Option<Vec3>,
    pub(crate) debug: bool,
    ray: Option<(Vec3, Vec3, Vec3)>,
    pub(crate) enabled: bool,
    pub(crate) track_while_moving: bool,
    pub(crate) transition_seconds: f32,
    pub(crate) rest_forward: Vec3,
    idle_elapsed: f32,
    velocity: f32,
    last: f32,
    weight: f32,
    head: Quat,
    eyes: Quat,
    spine: Quat,
    base_rotations: Vec<(Entity, Quat)>,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            target: None,
            debug: false,
            ray: None,
            enabled: true,
            track_while_moving: false,
            transition_seconds: 0.65,
            rest_forward: Vec3::NEG_Z,
            idle_elapsed: 0.0,
            velocity: 0.0,
            last: 0.0,
            weight: 0.0,
            head: Quat::IDENTITY,
            eyes: Quat::IDENTITY,
            spine: Quat::IDENTITY,
            base_rotations: Vec::new(),
        }
    }
}

fn follow(current: Quat, target: Quat, speed: f32, dt: f32) -> Quat {
    current.slerp(target, 1.0 - (-speed * dt).exp()).normalize()
}
fn angles(direction: Vec3, yaw_limit: f32, pitch_limit: f32) -> Quat {
    let yaw = direction
        .x
        .atan2(direction.z)
        .clamp(-yaw_limit.to_radians(), yaw_limit.to_radians());
    let pitch = direction
        .y
        .atan2(direction.x.hypot(direction.z))
        .clamp(-pitch_limit.to_radians(), pitch_limit.to_radians());
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch)
}
fn add(
    world: &mut World,
    base: &mut Vec<(Entity, Quat)>,
    entity: Entity,
    rotation: Quat,
    weight: f32,
) {
    let (_, parent, _) =
        crate::app::animation::parent_matrix(world, entity).to_scale_rotation_translation();
    if let Some(mut local) = world.get_mut::<Transform>(entity) {
        base.push((entity, local.rotation));
        local.rotation =
            (parent.inverse() * Quat::IDENTITY.slerp(rotation, weight) * parent * local.rotation)
                .normalize();
    }
}
/// Removes previous gaze offsets for a specific `Look` instance.
pub(crate) fn restore_scoped(world: &mut World, look: &mut Look) {
    for (entity, rotation) in look.base_rotations.drain(..) {
        if let Some(mut local) = world.get_mut::<Transform>(entity) {
            local.rotation = rotation;
        }
    }
}

/// Applies idle gaze to a single character rig (optionally scoped under `scope_root`).
pub(crate) fn update_scoped(
    world: &mut World,
    playback: &crate::app::animation::Playback,
    look: &mut Look,
    scope_root: Option<Entity>,
) {
    let seconds = playback.seconds;
    let idle = playback.travel.is_none_or(|travel| travel.idle);
    let idle = idle || look.track_while_moving;
    look.ray = None;
    let dt = if playback.emote_hold {
        0.0
    } else {
        (seconds - look.last).clamp(0.0, 0.1)
    };
    look.last = seconds;
    look.idle_elapsed = if idle { look.idle_elapsed + dt } else { 0.0 };
    let target_weight = if idle
        && !playback.dancing
        && look.idle_elapsed >= 0.15
        && look.target.is_some()
        && look.enabled
    {
        1.0
    } else {
        0.0
    };
    // Exact critically damped step: continuous angular influence and velocity
    // when acquiring/releasing the cursor, including rapid state changes.
    let omega = 2.0 / look.transition_seconds.clamp(0.2, 3.0);
    let offset = look.weight - target_weight;
    let change = (look.velocity + omega * offset) * dt;
    let decay = (-omega * dt).exp();
    look.weight = (target_weight + (offset + change) * decay).clamp(0.0, 1.0);
    look.velocity = (look.velocity - omega * change) * decay;
    if playback.dancing || (target_weight == 0.0 && look.weight < 0.001) {
        look.weight = 0.0;
        look.velocity = 0.0;
        look.head = Quat::IDENTITY;
        look.eyes = Quat::IDENTITY;
        look.spine = Quat::IDENTITY;
        return;
    }
    let bones: HashMap<Bone, Entity> = if let Some(root) = scope_root {
        let mut found = HashMap::new();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Some(&bone) = world.get::<Bone>(e) {
                found.insert(bone, e);
            }
            if let Some(children) = world.get::<bevy::prelude::Children>(e) {
                stack.extend(children.iter());
            }
        }
        found
    } else {
        world
            .query::<(Entity, &Bone)>()
            .iter(world)
            .map(|(e, b)| (*b, e))
            .collect()
    };
    let Some(&head) = bones.get(&Bone::Head) else {
        return;
    };
    let target = look
        .target
        .unwrap_or(crate::app::animation::position(world, head) + Vec3::Z);
    // Aim from the character, not from the screen/frame midpoint. A cursor
    // beyond either frame edge remains a valid avatar-relative target.
    let direction = target - crate::app::animation::position(world, head);
    let target_spine = Quat::from_rotation_y(
        direction
            .x
            .atan2(direction.z)
            .clamp(-15.0_f32.to_radians(), 15.0_f32.to_radians()),
    );
    look.spine = follow(
        look.spine,
        if idle { target_spine } else { Quat::IDENTITY },
        25.0,
        dt,
    );
    for (bone, weight) in [
        (Bone::Spine, 1.0),
        (Bone::Chest, 0.8),
        (Bone::UpperChest, 0.6),
    ] {
        if let Some(&entity) = bones.get(&bone) {
            let (rotation, weight) = (look.spine, weight * look.weight);
            add(world, &mut look.base_rotations, entity, rotation, weight);
        }
    }
    let direction = target - crate::app::animation::position(world, head);
    // Aim relative to the animated parent's orientation; torso motion is not added twice.
    let (_, authored, _) =
        crate::app::animation::matrix(world, head).to_scale_rotation_translation();
    let forward = authored * look.rest_forward;
    let torso_yaw = forward.x.atan2(forward.z);
    let local_direction = Quat::from_rotation_y(-torso_yaw) * direction;
    let aim = angles(local_direction, 45.0, 30.0);
    look.head = follow(look.head, if idle { aim } else { Quat::IDENTITY }, 10.0, dt);
    let world_aim =
        Quat::from_rotation_y(torso_yaw) * look.head * Quat::from_rotation_y(-torso_yaw);
    let weight = look.weight;
    add(world, &mut look.base_rotations, head, world_aim, weight);
    let (_, head_world, _) =
        crate::app::animation::matrix(world, head).to_scale_rotation_translation();
    let forward = head_world * look.rest_forward;
    let yaw = forward.x.atan2(forward.z);
    let eye_direction = Quat::from_rotation_y(-yaw) * direction;
    let eye_aim = angles(eye_direction, 12.0, 12.0);
    look.eyes = follow(
        look.eyes,
        if idle { eye_aim } else { Quat::IDENTITY },
        10.0,
        dt,
    );
    let eye_world = Quat::from_rotation_y(yaw) * look.eyes * Quat::from_rotation_y(-yaw);
    let origin = crate::app::animation::position(world, head);
    look.ray = Some((origin, target, head_world * look.rest_forward));
    for bone in [Bone::LeftEye, Bone::RightEye] {
        if let Some(&entity) = bones.get(&bone) {
            add(world, &mut look.base_rotations, entity, eye_world, weight);
        }
    }
}

/// Shows the avatar-relative cursor target (amber) and resulting head forward (cyan).
pub(crate) fn draw_debug(look: bevy::prelude::Res<Look>, mut gizmos: bevy::prelude::Gizmos) {
    draw_look_debug(&look, &mut gizmos);
}

pub(crate) fn draw_look_debug(look: &Look, gizmos: &mut bevy::prelude::Gizmos) {
    if !look.debug {
        return;
    }
    let Some((origin, target, forward)) = look.ray else {
        return;
    };
    let amber = bevy::prelude::Color::srgb(1.0, 0.7, 0.1);
    gizmos.line(origin, target, amber);
    gizmos.line(
        origin,
        origin + forward * 0.4,
        bevy::prelude::Color::srgb(0.1, 1.0, 1.0),
    );
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        gizmos.line(target - axis * 0.03, target + axis * 0.03, amber);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::ChildOf;
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Case {
        direction: [f32; 3],
        yaw_limit: f32,
        pitch_limit: f32,
        yaw: f32,
        pitch: f32,
    }
    #[derive(Deserialize)]
    struct Fixture {
        angles: Vec<Case>,
        targets: Vec<[f32; 3]>,
        origins: Vec<f32>,
        steps: usize,
        dt: f32,
        tolerance: f32,
    }
    #[test]
    fn tracking_limits_fade_and_base_pose_do_not_accumulate() {
        let fixture: Fixture = serde_json::from_str(include_str!("tests/look.json")).unwrap();
        for case in fixture.angles {
            let forward = angles(
                Vec3::from_array(case.direction),
                case.yaw_limit,
                case.pitch_limit,
            ) * Vec3::Z;
            assert!((forward.x.atan2(forward.z).to_degrees() - case.yaw).abs() < fixture.tolerance);
            assert!((forward.y.asin().to_degrees() - case.pitch).abs() < fixture.tolerance);
        }
        for origin in fixture.origins {
            for target in &fixture.targets {
                let mut world = World::new();
                let root = world
                    .spawn(
                        Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                            .with_translation(Vec3::X * origin),
                    )
                    .id();
                let spine = world
                    .spawn((
                        Bone::Spine,
                        Transform::from_xyz(0.0, 0.8, 0.0),
                        ChildOf(root),
                    ))
                    .id();
                let head = world
                    .spawn((
                        Bone::Head,
                        Transform::from_xyz(0.0, 0.6, 0.0),
                        ChildOf(spine),
                    ))
                    .id();
                world.insert_resource(crate::app::animation::Playback::new(None, false));
                world.insert_resource(Look {
                    target: Some(Vec3::from_array(*target) + Vec3::X * origin),
                    ..Default::default()
                });
                for frame in 1..=fixture.steps {
                    world
                        .resource_mut::<crate::app::animation::Playback>()
                        .seconds = frame as f32 * fixture.dt;
                    crate::app::animation::animate_character_resources(&mut world);
                }
                assert!(
                    world
                        .get::<Transform>(head)
                        .unwrap()
                        .rotation
                        .angle_between(Quat::IDENTITY)
                        < 75_f32.to_radians(),
                    "gaze on a static base pose must remain bounded across frames"
                );
                let (_, rotation, _) =
                    crate::app::animation::matrix(&world, head).to_scale_rotation_translation();
                assert!(
                    (rotation * Vec3::NEG_Z).x * target[0] > 0.0,
                    "idle head must face the cursor relative to the avatar on either side"
                );
                let (_, spine_rotation, _) =
                    crate::app::animation::matrix(&world, spine).to_scale_rotation_translation();
                assert!(
                    (spine_rotation * Vec3::NEG_Z).x * target[0] > 0.0,
                    "torso steering must use the cursor relative to the avatar, regardless of desktop placement"
                );
                world
                    .resource_mut::<crate::app::animation::Playback>()
                    .travel = Some(crate::app::animation::Travel {
                    blend: 1.0,
                    ..Default::default()
                });
                for frame in 1..=fixture.steps {
                    world
                        .resource_mut::<crate::app::animation::Playback>()
                        .seconds = (fixture.steps + frame) as f32 * fixture.dt;
                    crate::app::animation::animate_character_resources(&mut world);
                }
                assert_eq!(
                    world.get::<Transform>(head).unwrap().rotation,
                    Quat::IDENTITY,
                    "walking must fade tracking away"
                );
            }
        }
    }
}
