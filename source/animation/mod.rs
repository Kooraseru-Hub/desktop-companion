//! Shared animation evaluation, rig binding and post-pose constraints.

pub(crate) mod canonical;
#[path = "../physics/collision.rs"]
mod collision;
mod face;
pub(crate) mod ik;
pub(crate) mod look;
pub(crate) mod mate;
mod plant;
#[path = "../physics/ragdoll.rs"]
pub(crate) mod ragdoll;
#[path = "../physics/secondary_auto.rs"]
pub(crate) mod secondary_auto;
pub(crate) mod vmd;

pub(crate) use crate::app::clip::Clip;
use crate::app::clip::PoseValue;
#[cfg(test)]
use bevy::prelude::GlobalTransform;
use bevy::{
    math::{Mat4, Quat, Vec3},
    prelude::{ChildOf, Component, Entity, Name, Resource, Transform, World},
};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use std::collections::{HashMap, HashSet};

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
    named: HashMap<String, Joint>,
    nodes: HashMap<String, Joint>,
    imported_springs: Vec<SpringBinding>,
    bind_root: Option<(Entity, Mat4)>,
    hips_height: f32,
    feet: [Vec3; 2],
    max_error: f32,
    arm_calibration: [Quat; 2],
}

/// Compiled native append/grant constraint with resolved Bevy entities and rest transforms.
#[derive(Clone, Debug)]
pub(crate) struct CompiledAppendConstraint {
    pub(crate) target: Entity,
    pub(crate) source: Entity,
    pub(crate) target_rest_pos: Vec3,
    pub(crate) target_rest_rot: Quat,
    pub(crate) source_rest_pos: Vec3,
    #[allow(dead_code)]
    pub(crate) source_rest_rot: Quat,
    pub(crate) ratio: f32,
    pub(crate) inherit_rotation: bool,
    pub(crate) inherit_translation: bool,
    #[allow(dead_code)]
    pub(crate) local: bool,
    pub(crate) deform_layer: i32,
    pub(crate) source_index: u32,
    pub(crate) after_physics: bool,
}

/// Pre-compiled, topologically ordered schedule of native skeletal append constraints.
/// Zero string lookups, regex matching, or graph sorting happen in the per-frame hot path.
#[derive(Component, Clone, Debug, Default)]
pub(crate) struct CompiledAppendSchedule {
    pub(crate) pre_physics: Vec<CompiledAppendConstraint>,
    pub(crate) post_physics: Vec<CompiledAppendConstraint>,
    #[cfg(test)]
    pub(crate) cycle_diagnostics: usize,
}

impl CompiledAppendSchedule {
    pub(crate) fn compile(constraints: Vec<CompiledAppendConstraint>) -> Self {
        let sort_phase =
            |mut items: Vec<CompiledAppendConstraint>| -> (Vec<CompiledAppendConstraint>, usize) {
                items.sort_by_key(|c| (c.deform_layer, c.source_index));
                let target_set: HashMap<Entity, usize> = items
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.target, i))
                    .collect();
                let mut visited = vec![0u8; items.len()]; // 0=unvisited, 1=visiting, 2=done
                let mut ordered = Vec::with_capacity(items.len());
                let mut cycles = 0usize;

                fn visit(
                    idx: usize,
                    items: &[CompiledAppendConstraint],
                    target_set: &HashMap<Entity, usize>,
                    visited: &mut [u8],
                    ordered: &mut Vec<usize>,
                    cycles: &mut usize,
                ) {
                    match visited[idx] {
                        2 => return,
                        1 => {
                            *cycles += 1;
                            return;
                        }
                        _ => {}
                    }
                    visited[idx] = 1;
                    if let Some(&dep) = target_set.get(&items[idx].source)
                        && dep != idx
                    {
                        visit(dep, items, target_set, visited, ordered, cycles);
                    }
                    visited[idx] = 2;
                    ordered.push(idx);
                }

                for i in 0..items.len() {
                    visit(
                        i,
                        &items,
                        &target_set,
                        &mut visited,
                        &mut ordered,
                        &mut cycles,
                    );
                }
                let result = ordered.into_iter().map(|i| items[i].clone()).collect();
                (result, cycles)
            };

        let (pre_raw, post_raw): (Vec<_>, Vec<_>) =
            constraints.into_iter().partition(|c| !c.after_physics);
        let (pre_physics, pre_cycles) = sort_phase(pre_raw);
        let (post_physics, post_cycles) = sort_phase(post_raw);
        let cycle_diagnostics = pre_cycles + post_cycles;
        if cycle_diagnostics > 0 {
            eprintln!("Rig diagnostic: detected {cycle_diagnostics} cyclic append constraint(s)");
        }
        Self {
            pre_physics,
            post_physics,
            #[cfg(test)]
            cycle_diagnostics,
        }
    }
}

/// Scales a quaternion delta around identity by an unclamped finite `ratio`
/// (supports negative ratios and > 1.0 extrapolation without clamping).
fn scale_quat_delta(delta: Quat, ratio: f32) -> Quat {
    if !ratio.is_finite() || ratio.abs() < 1.0e-7 {
        return Quat::IDENTITY;
    }
    let mut d = delta.normalize();
    if d.w < 0.0 {
        d = -d;
    }
    let (axis, angle) = d.to_axis_angle();
    if !angle.is_finite() || angle.abs() < 1.0e-7 {
        return Quat::IDENTITY;
    }
    Quat::from_axis_angle(axis, angle * ratio).normalize()
}

/// Evaluates compiled native append constraints for either the pre-physics or post-physics phase.
pub(crate) fn evaluate_append_constraints(
    world: &mut World,
    scope_root: Option<Entity>,
    after_physics: bool,
) {
    let schedule = if let Some(root) = scope_root {
        world.get::<CompiledAppendSchedule>(root).cloned()
    } else {
        let mut q = world.query::<&CompiledAppendSchedule>();
        q.iter(world).next().cloned()
    };
    let Some(schedule) = schedule else {
        return;
    };
    let list = if after_physics {
        &schedule.post_physics
    } else {
        &schedule.pre_physics
    };
    if list.is_empty() {
        return;
    }

    for c in list {
        let Some(src_tf) = world.get::<Transform>(c.source).copied() else {
            continue;
        };
        let src_delta_rot = (c.source_rest_rot.inverse() * src_tf.rotation).normalize();
        let src_delta_pos = src_tf.translation - c.source_rest_pos;

        if let Some(mut dst_tf) = world.get_mut::<Transform>(c.target) {
            if c.inherit_rotation {
                let scaled = scale_quat_delta(src_delta_rot, c.ratio);
                dst_tf.rotation = (c.target_rest_rot * scaled).normalize();
            }
            if c.inherit_translation {
                dst_tf.translation = c.target_rest_pos + src_delta_pos * c.ratio;
            }
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct ModelNodeIndex(pub(crate) u32);

/// Explicit standardized variable-chain name that can address preserved named animation tracks.
#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub(crate) struct MappedJointTarget(pub(crate) String);

#[derive(Clone, Debug)]
struct SpringBinding {
    node_id: String,
    tail_id: Option<String>,
    stiffness: f32,
    damping: f32,
    gravity_power: f32,
    gravity_direction: Vec3,
}

impl Rig {
    /// Reprojects bind-time world points through the actor's current root transform.
    fn current_root_point(&self, world: &World, point: Vec3) -> Vec3 {
        let Some((root, bind_transform)) = self.bind_root else {
            return point;
        };
        (matrix(world, root) * bind_transform.inverse()).transform_point3(point)
    }

    fn current_feet(&self, world: &World) -> [Vec3; 2] {
        self.feet.map(|point| self.current_root_point(world, point))
    }
}

/// Bind only unique model node names; ambiguous names cannot identify a target safely.
fn bind_named_joints(
    world: &World,
    root: Option<Entity>,
    humanoid: &HashMap<Bone, Joint>,
) -> HashMap<String, Joint> {
    let humanoid_entities: HashSet<_> = humanoid.values().map(|joint| joint.entity).collect();
    let entities: Vec<_> = if let Some(root) = root {
        let mut stack = vec![root];
        let mut entities = Vec::new();
        while let Some(entity) = stack.pop() {
            entities.push(entity);
            if let Some(children) = world.get::<bevy::prelude::Children>(entity) {
                stack.extend(children.iter());
            }
        }
        entities
    } else {
        world.iter_entities().map(|entity| entity.id()).collect()
    };
    let mut named = HashMap::new();
    let mut duplicates = HashSet::new();
    for entity in entities {
        let (Some(name), Some(rest)) = (
            world.get::<bevy::prelude::Name>(entity),
            world.get::<Transform>(entity),
        ) else {
            continue;
        };
        let name = name.as_str();
        if duplicates.contains(name) {
            continue;
        }
        if named.contains_key(name) {
            named.remove(name);
            duplicates.insert(name.to_owned());
            continue;
        }
        named.insert(
            name.to_owned(),
            Joint {
                entity,
                rest: *rest,
                world: matrix(world, entity),
                dynamics: PoseDynamics::new(*rest),
            },
        );
    }
    named.retain(|_, joint| !humanoid_entities.contains(&joint.entity));
    named
}

/// Bind every importer-indexed model node and retain VRM spring-chain settings.
fn bind_model_nodes(
    world: &World,
    root: Option<Entity>,
) -> (HashMap<String, Joint>, Vec<SpringBinding>) {
    let entities: Vec<_> = if let Some(root) = root {
        let mut stack = vec![root];
        let mut entities = Vec::new();
        while let Some(entity) = stack.pop() {
            entities.push(entity);
            if let Some(children) = world.get::<bevy::prelude::Children>(entity) {
                stack.extend(children.iter());
            }
        }
        entities
    } else {
        world.iter_entities().map(|entity| entity.id()).collect()
    };
    let mut ids = HashMap::<Entity, String>::new();
    let mut nodes = HashMap::new();
    for entity in &entities {
        let index = world
            .get::<ModelNodeIndex>(*entity)
            .map(|index| index.0 as usize)
            .or_else(|| {
                world
                    .get::<bevy_vrm::extensions::GltfNodeIndex>(*entity)
                    .map(|index| index.0)
            });
        let (Some(index), Some(rest)) = (index, world.get::<Transform>(*entity).copied()) else {
            continue;
        };
        let id = format!("n:{index}");
        ids.insert(*entity, id.clone());
        nodes.insert(
            id,
            Joint {
                entity: *entity,
                rest,
                world: matrix(world, *entity),
                dynamics: PoseDynamics::new(rest),
            },
        );
    }

    let mut springs = Vec::new();
    for entity in entities {
        let Some(chains) = world.get::<bevy_vrm::spring_bones::SpringBones>(entity) else {
            continue;
        };
        for chain in &chains.0 {
            for joint in &chain.joints {
                let (Some(node_id), Some(tail_id)) = (ids.get(&joint.bone), ids.get(&joint.tail))
                else {
                    continue;
                };
                springs.push(SpringBinding {
                    node_id: node_id.clone(),
                    tail_id: Some(tail_id.clone()),
                    stiffness: joint.settings.stiffness,
                    damping: joint.settings.drag_force.clamp(0.0, 1.0),
                    gravity_power: joint.settings.gravity_power,
                    gravity_direction: joint.settings.gravity_dir,
                });
            }
        }
    }
    (nodes, springs)
}
#[cfg(target_os = "linux")]
pub(crate) struct DiagnosticPlayback {
    pub(crate) id: String,
    pub(crate) clip: std::sync::Arc<Clip>,
    pub(crate) time: f32,
    pub(crate) playing: bool,
    pub(crate) looping: bool,
    pub(crate) active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) expires: std::sync::Arc<std::sync::Mutex<std::time::Instant>>,
}

#[cfg(target_os = "linux")]
impl DiagnosticPlayback {
    pub(crate) fn active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Acquire)
            && std::time::Instant::now() < *self.expires.lock().unwrap()
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct DiagnosticInput<T> {
    pub(crate) value: T,
    pub(crate) active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) expires: std::sync::Arc<std::sync::Mutex<std::time::Instant>>,
    pub(crate) until: Option<std::time::Instant>,
}

#[cfg(target_os = "linux")]
impl<T: Copy> DiagnosticInput<T> {
    pub(crate) fn get(&self) -> Option<T> {
        let now = std::time::Instant::now();
        (self.active.load(std::sync::atomic::Ordering::Acquire)
            && now < *self.expires.lock().unwrap()
            && self.until.is_none_or(|until| now < until))
        .then_some(self.value)
    }
}

/// Bevy resource owning clip selection, rig binding and pose-correction state.
/// Native hosts supply timing and travel; providers supply authored poses.
#[derive(Resource)]
pub(crate) struct Playback {
    clip: Option<Clip>,
    pub(crate) walk_clip: Clip,
    #[cfg(target_os = "linux")]
    pub(crate) diagnostic_playback: Option<DiagnosticPlayback>,
    #[cfg(target_os = "linux")]
    pub(crate) diagnostic_behavior: Option<DiagnosticInput<crate::diagnostics::BehaviorCommand>>,
    #[cfg(target_os = "linux")]
    pub(crate) diagnostic_pointer: Option<DiagnosticInput<[f32; 2]>>,
    pub(crate) managed_idle: Option<(std::sync::Arc<Clip>, f32)>,
    pub(crate) managed_walk: Option<std::sync::Arc<Clip>>,
    pub(crate) facial_overlay: Option<(std::sync::Arc<Clip>, f32)>,
    pub(crate) dragging: bool,
    pub(crate) snapping: bool,
    pub(crate) seat_height: Option<f32>,
    contacts: Option<plant::WalkContacts>,
    plants: [plant::FootPlant; 2],
    last_foot_ik: bool,
    plant_metrics: [plant::PlantMetrics; 2],
    pub(crate) plant_pixels_per_meter: f32,
    pub(crate) reference: Option<crate::app::animation::mate::Reference>,
    pub(crate) live: Option<Box<dyn companion_plugin_api::motion::MotionEvaluator>>,
    pub(crate) error: Option<String>,
    rig: Option<Rig>,
    named_active: HashSet<String>,
    pub(crate) foot_ik: bool,
    pub(crate) debug_ik: bool,
    pub(crate) debug_skeleton: bool,
    pub(crate) debug_bone_names: bool,
    pub(crate) selected_nodes: Vec<String>,
    pub(crate) spring_groups: Vec<crate::management::SpringGroupSettings>,
    pub(crate) auto_secondary: bool,
    automatic_edges: Vec<secondary_auto::Edge>,
    pub(crate) bone_grouping: Option<crate::management::BoneGrouping>,
    pub(crate) motion_owners: std::collections::BTreeMap<String, String>,
    pub(crate) collision_filter: Option<crate::management::CollisionFilter>,
    face_meshes: face::FaceRig,
    unmatched_morphs: Vec<String>,
    skeleton: Vec<(Vec3, Vec3)>,
    selected_skeleton: Vec<(Vec3, Vec3)>,
    bone_labels: Vec<(Vec3, String)>,
    spring_tails: HashMap<(String, String), SpringTail>,
    physics_clock: companion_physics::FixedStepClock,
    pub(crate) foreign_colliders: Vec<collision::Collider>,
    pub(crate) foreign_contact_count: u32,
    legs: Vec<LegDebug>,
    pub(crate) seconds: f32,
    last: f32,
    ik_weight: f32,
    ik_velocity: f32,
    pub(crate) travel: Option<Travel>,
    pub(crate) ragdoll: ragdoll::Ragdoll,
    pub(crate) dancing: bool,
    pub(crate) dance_locks: [bool; 3],
    pub(crate) desktop_root: Option<(std::sync::Arc<crate::app::root_motion::RootCurve>, f32, u64)>,
    pub(crate) vmd_stage_travel: Option<f32>,
    pub(crate) emote_hold: bool,
    pub(crate) emote_sample: Option<(String, f32, u64)>,
    pub(crate) dance_root_offset: Vec3,
}
impl Playback {
    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_clock(&self) -> (Option<f32>, Option<f32>) {
        if let Some((clip, time)) = &self.managed_idle {
            if self.managed_walk.is_none() {
                return (Some(*time), Some(clip.duration));
            }
            return (None, None);
        }
        self.clip.as_ref().map_or((None, None), |clip| {
            (Some(self.seconds), Some(clip.duration))
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_ik_weight(&self) -> f32 {
        self.ik_weight
    }

    pub(crate) fn rig_ready(&self) -> bool {
        self.rig.is_some()
    }

    /// A6.1: extracts kinematic torso/head/limb capsules for cross-actor secondary collision.
    pub(crate) fn extract_kinematic_colliders(
        &self,
        world: &World,
        actor_tag: u64,
    ) -> Vec<collision::Collider> {
        let Some(rig) = &self.rig else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(10);
        for (a, b, factor) in [
            (Bone::Hips, Bone::Spine, 0.32),
            (Bone::Spine, Bone::Chest, 0.38),
            (Bone::Chest, Bone::Neck, 0.36),
            (Bone::Neck, Bone::Head, 0.42),
            (Bone::LeftUpperLeg, Bone::LeftLowerLeg, 0.20),
            (Bone::RightUpperLeg, Bone::RightLowerLeg, 0.20),
            (Bone::LeftLowerLeg, Bone::LeftFoot, 0.14),
            (Bone::RightLowerLeg, Bone::RightFoot, 0.14),
            (Bone::LeftUpperArm, Bone::LeftLowerArm, 0.14),
            (Bone::RightUpperArm, Bone::RightLowerArm, 0.14),
        ] {
            if let (Some(start), Some(end)) = (rig.joints.get(&a), rig.joints.get(&b)) {
                let p = position(world, start.entity);
                let q = position(world, end.entity);
                if p.distance_squared(q) <= 1.0e-8 {
                    continue;
                }
                out.push(collision::Collider {
                    node: format!("foreign:{actor_tag}:{a:?}"),
                    group: Some("foreign".into()),
                    start: p,
                    end: q,
                    radius: (p.distance(q) * factor).clamp(0.015, 0.18),
                });
            }
        }
        out
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_rig(&self, world: &World) -> Vec<crate::diagnostics::BoneSummary> {
        use crate::diagnostics::BoneSummary;
        let Some(rig) = &self.rig else {
            return Vec::new();
        };
        let ids: HashMap<_, _> = rig
            .nodes
            .iter()
            .map(|(id, joint)| (joint.entity, id))
            .collect();
        let mut bones: Vec<_> = rig
            .nodes
            .iter()
            .map(|(id, joint)| {
                let name = world
                    .get::<bevy::prelude::Name>(joint.entity)
                    .map_or_else(|| id.clone(), |name| name.as_str().into());
                let parent_id = world
                    .get::<ChildOf>(joint.entity)
                    .and_then(|parent| ids.get(&parent.parent()))
                    .map(|id| (*id).clone());
                BoneSummary {
                    id: id.clone(),
                    parent_id,
                    name,
                }
            })
            .collect();
        bones.sort_by(|a, b| a.id.cmp(&b.id));
        bones
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_bone(
        &self,
        world: &World,
        id: &str,
        sample: crate::diagnostics::Sample,
    ) -> Option<crate::diagnostics::BoneState> {
        use crate::diagnostics::{BoneState, Space, Vector3};
        let rig = self.rig.as_ref()?;
        let entity = rig.nodes.get(id)?.entity;
        let world_point = position(world, entity);
        let model_position = rig.bind_root.map(|(root, _)| Vector3 {
            space: Space::ModelLocal,
            value: matrix(world, root)
                .inverse()
                .transform_point3(world_point)
                .to_array(),
        });
        Some(BoneState {
            sample,
            model_position,
            world_position: Vector3 {
                space: Space::World,
                value: world_point.to_array(),
            },
            parent_local_rotation_xyzw: world.get::<Transform>(entity)?.rotation.to_array(),
        })
    }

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
    pub(crate) fn walk_period(&self, model_speed: f32) -> f32 {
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
            // Respect slow travel speeds too: a minimum playback rate moved
            // the legs faster than the character, especially at larger sizes.
            (stride / model_speed).max(duration / 2.5)
        })
    }

    pub(crate) fn reset_root_dynamics(&mut self) {
        self.clear_foot_plants();
        self.spring_tails.clear();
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
            "../../content/workshop/animations/walk.vrma"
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
            #[cfg(target_os = "linux")]
            diagnostic_playback: None,
            #[cfg(target_os = "linux")]
            diagnostic_behavior: None,
            #[cfg(target_os = "linux")]
            diagnostic_pointer: None,
            managed_idle: None,
            managed_walk: None,
            facial_overlay: None,
            dragging: false,
            snapping: false,
            seat_height: None,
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
            named_active: HashSet::new(),
            foot_ik,
            debug_ik: false,
            debug_skeleton: false,
            debug_bone_names: false,
            selected_nodes: Vec::new(),
            spring_groups: Vec::new(),
            auto_secondary: true,
            automatic_edges: Vec::new(),
            bone_grouping: None,
            motion_owners: Default::default(),
            collision_filter: None,
            face_meshes: face::FaceRig::default(),
            unmatched_morphs: Vec::new(),
            skeleton: Vec::new(),
            selected_skeleton: Vec::new(),
            bone_labels: Vec::new(),
            spring_tails: HashMap::new(),
            physics_clock: companion_physics::FixedStepClock::default(),
            foreign_colliders: Vec::new(),
            foreign_contact_count: 0,
            legs: Vec::new(),
            seconds: 0.0,
            last: 0.0,
            ik_weight: if foot_ik { 1.0 } else { 0.0 },
            ik_velocity: 0.0,
            travel: None,
            ragdoll: ragdoll::Ragdoll::default(),
            dancing: false,
            dance_locks: [false; 3],
            desktop_root: None,
            vmd_stage_travel: None,
            emote_hold: false,
            emote_sample: None,
            dance_root_offset: Vec3::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SpringTail {
    previous: Vec3,
    current: Vec3,
    origin: Vec3,
    length: f32,
}

/// Binds the loaded humanoid, samples its provider and applies placement before IK.
/// Provider failures remain on Playback for the owning session to report.
#[cfg(test)]
pub(crate) fn animate(world: &mut World) {
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        animate_playback(world, &mut playback, None);
    });
}

/// Runs the complete pose update for one character, shared by isolated and shared-world hosts.
pub(crate) fn animate_character(
    world: &mut World,
    playback: &mut Playback,
    look: &mut look::Look,
    scope_root: Option<Entity>,
) {
    look::restore_scoped(world, look);
    #[cfg(target_os = "linux")]
    let normal = diagnostic_pose(playback);
    animate_playback(world, playback, scope_root);
    #[cfg(target_os = "linux")]
    if let Some((idle, live, reference, overlay, travel, dancing)) = normal {
        playback.managed_idle = idle;
        playback.live = live;
        playback.reference = reference;
        playback.facial_overlay = overlay;
        playback.travel = travel;
        playback.dancing = dancing;
    }
    look::update_scoped(world, playback, look, scope_root);
}

#[cfg(target_os = "linux")]
type RegularPose = (
    Option<(std::sync::Arc<Clip>, f32)>,
    Option<Box<dyn companion_plugin_api::motion::MotionEvaluator>>,
    Option<mate::Reference>,
    Option<(std::sync::Arc<Clip>, f32)>,
    Option<Travel>,
    bool,
);

#[cfg(target_os = "linux")]
fn diagnostic_pose(playback: &mut Playback) -> Option<RegularPose> {
    let active = playback.diagnostic_playback.as_ref()?.active();
    if !active {
        playback.diagnostic_playback = None;
        return None;
    }
    let active = playback.diagnostic_playback.as_mut()?;
    if active.playing {
        active.time += (playback.seconds - playback.last).clamp(0.0, 0.1);
        if active.time >= active.clip.duration {
            if active.looping {
                active.time = active.time.rem_euclid(active.clip.duration);
            } else {
                active.time = active.clip.duration;
                active.playing = false;
            }
        }
    }
    Some((
        playback
            .managed_idle
            .replace((std::sync::Arc::clone(&active.clip), active.time)),
        playback.live.take(),
        playback.reference.take(),
        playback.facial_overlay.take(),
        playback.travel.take(),
        std::mem::replace(&mut playback.dancing, true),
    ))
}

/// Resource-backed wrapper used by the per-character renderer.
pub(crate) fn animate_character_resources(world: &mut World) {
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        world.resource_scope(|world, mut look: bevy::prelude::Mut<look::Look>| {
            animate_character(world, &mut playback, &mut look, None);
        });
    });
}

/// Compact live state for diagnosing a character pose without enabling per-frame overlays.
pub(crate) fn debug_snapshot(world: &World, playback: &Playback, root: Entity) -> String {
    let root_position = position(world, root);
    let mut joints = Vec::new();
    if let Some(rig) = &playback.rig {
        for (label, bone) in [
            ("hips", Bone::Hips),
            ("left_leg", Bone::LeftUpperLeg),
            ("left_foot", Bone::LeftFoot),
            ("right_leg", Bone::RightUpperLeg),
            ("right_foot", Bone::RightFoot),
        ] {
            if let Some(joint) = rig.joints.get(&bone) {
                let local = world
                    .get::<Transform>(joint.entity)
                    .map(|transform| transform.rotation.to_scaled_axis());
                joints.push(format!(
                    "{label}=world:{:?},local_rot:{:?}",
                    position(world, joint.entity),
                    local
                ));
            }
        }
    }
    let clip = playback.managed_idle.as_ref().map_or_else(
        || "default".to_owned(),
        |(clip, time)| {
            format!(
                "managed:{}tracks:{:.2}/{:.2}s",
                clip.tracks.len(),
                time,
                clip.duration
            )
        },
    );
    format!(
        "clip={clip} playback_time={:.3}s foot_ik={} ik_weight={:.3} ragdoll={:?}/{:.3} debug_skeleton_segments={} debug_legs={} root={root_position:?} joints=[{}] unmatched_morphs={:?} error={:?}",
        playback.seconds,
        playback.foot_ik,
        playback.ik_weight,
        playback.ragdoll.phase,
        playback.ragdoll.weight,
        playback.skeleton.len(),
        playback.legs.len(),
        joints.join("; "),
        playback
            .unmatched_morphs
            .iter()
            .take(24)
            .collect::<Vec<_>>(),
        playback.error
    )
}

pub(crate) fn animate_playback(
    world: &mut World,
    playback: &mut Playback,
    scope_root: Option<Entity>,
) {
    if playback.error.is_some() {
        return;
    }
    if playback.rig.is_none() {
        // Bind only after the scene supplies the required humanoid joints.
        // Local rest transforms and world calibration remain separate.
        let joints: HashMap<Bone, Joint> = if let Some(root) = scope_root {
            let mut found = HashMap::new();
            let mut stack = vec![root];
            while let Some(e) = stack.pop() {
                if let (Some(bone), Some(rest)) = (
                    world.get::<Bone>(e).copied(),
                    world.get::<Transform>(e).copied(),
                ) {
                    found.insert(
                        bone,
                        Joint {
                            entity: e,
                            rest,
                            world: matrix(world, e),
                            dynamics: PoseDynamics::new(rest),
                        },
                    );
                }
                if let Some(children) = world.get::<bevy::prelude::Children>(e) {
                    stack.extend(children.iter());
                }
            }
            found
        } else {
            let bones: Vec<_> = world
                .query::<(Entity, &Bone, &Transform)>()
                .iter(world)
                .map(|(entity, bone, rest)| (entity, *bone, *rest))
                .collect();
            bones
                .into_iter()
                .map(|(entity, bone, rest)| {
                    (
                        bone,
                        Joint {
                            entity,
                            rest,
                            world: matrix(world, entity),
                            dynamics: PoseDynamics::new(rest),
                        },
                    )
                })
                .collect()
        };
        let (nodes, imported_springs) = bind_model_nodes(world, scope_root);
        let ids_by_entity: HashMap<_, _> = nodes
            .iter()
            .map(|(id, joint)| (joint.entity, id.as_str()))
            .collect();
        let protected: HashSet<_> = joints.values().map(|joint| joint.entity).collect();
        let springs: HashSet<_> = imported_springs
            .iter()
            .map(|spring| spring.node_id.as_str())
            .collect();
        let candidates: Vec<_> = nodes
            .iter()
            .map(|(id, joint)| secondary_auto::Node {
                id,
                name: world.get::<Name>(joint.entity).map_or("", Name::as_str),
                parent: world
                    .get::<ChildOf>(joint.entity)
                    .and_then(|parent| ids_by_entity.get(&parent.parent()).copied()),
                eligible: !protected.contains(&joint.entity) && !springs.contains(id.as_str()),
            })
            .collect();
        playback.automatic_edges = secondary_auto::detect(&candidates);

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
        if joints.is_empty() && nodes.is_empty() {
            return;
        }
        let hips = joints.get(&Bone::Hips);
        let position = hips.map_or(Vec3::ZERO, |hips| hips.world.transform_point3(Vec3::ZERO));
        // The shared scene can place an actor below the desktop origin.
        // Rig dimensions must be measured relative to its root, not the screen.
        let hips_height = hips.map_or(0.1, |_| {
            scope_root
                .map_or(position.y, |root| {
                    position.y - matrix(world, root).transform_point3(Vec3::ZERO).y
                })
                .abs()
                .max(0.1)
        });
        // A hip is the only required animation anchor. Feet, arms, hands,
        // toes and all other mapped bones participate when present.
        let feet = [Bone::LeftFoot, Bone::RightFoot].map(|bone| {
            joints
                .get(&bone)
                .map_or(position, |joint| joint.world.transform_point3(Vec3::ZERO))
        });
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
                    let direction = lower.world.w_axis.truncate() - upper.world.w_axis.truncate();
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
            named: bind_named_joints(world, scope_root, &joints),
            nodes,
            imported_springs,
            joints,
            bind_root: scope_root.map(|root| (root, matrix(world, root))),
            hips_height,
            feet,
            max_error: 0.0,
            arm_calibration,
        });
        playback.face_meshes = face::bind(world, scope_root);
    }
    if let Some(walk) = playback.managed_walk.clone()
        && playback.rig.as_ref().is_some_and(|rig| {
            rig.joints.contains_key(&Bone::LeftFoot) && rig.joints.contains_key(&Bone::RightFoot)
        })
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
    let rig = playback.rig.as_ref().expect("initialized rig");
    let travel = playback.travel.unwrap_or_default();
    // Providers own authored evaluation; navigation retains desktop placement.
    // A failed provider never partially updates the scene's joint transforms.
    let (mut idle, walking) = if let Some(live) = &playback.live {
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
        let idle_clip = playback
            .managed_idle
            .as_ref()
            .map(|(clip, time)| (clip.as_ref(), *time))
            .or_else(|| playback.clip.as_ref().map(|clip| (clip, playback.seconds)));
        let walk = playback
            .managed_walk
            .as_deref()
            .unwrap_or(&playback.walk_clip);
        idle_clip.map_or_else(
            || (HashMap::new(), HashMap::new()),
            |(clip, idle_time)| {
                (
                    sample_with_root(
                        clip,
                        if playback.dancing {
                            idle_time.clamp(0.0, clip.duration)
                        } else {
                            idle_time.rem_euclid(clip.duration)
                        },
                        rig,
                        playback.vmd_stage_travel.filter(|_| playback.dancing),
                        playback
                            .desktop_root
                            .as_ref()
                            .filter(|_| playback.dancing)
                            .map(|(curve, _, _)| curve.as_ref()),
                    ),
                    sample(walk, travel.cycle * walk.duration, rig, false),
                )
            },
        )
    };
    if let Some((clip, time)) = &playback.facial_overlay {
        let face_pose = sample(clip, *time, rig, false);
        for bone in &clip.authored_face_bones {
            if let Some(transform) = face_pose.get(bone) {
                idle.insert(*bone, *transform);
            }
        }
    }
    let (mut named_idle, named_walk) = if playback.live.is_some() || playback.reference.is_some() {
        (HashMap::new(), HashMap::new())
    } else {
        let (idle_clip, idle_time) = playback
            .managed_idle
            .as_ref()
            .map(|(clip, time)| (clip.as_ref(), *time))
            .or_else(|| playback.clip.as_ref().map(|clip| (clip, playback.seconds)))
            .map_or((None, 0.0), |(clip, time)| (Some(clip), time));
        let walk_clip = playback
            .managed_walk
            .as_deref()
            .unwrap_or(&playback.walk_clip);
        idle_clip.map_or_else(
            || (HashMap::new(), HashMap::new()),
            |idle_clip| {
                (
                    sample_named(
                        idle_clip,
                        if playback.dancing {
                            idle_time.clamp(0.0, idle_clip.duration)
                        } else {
                            idle_time.rem_euclid(idle_clip.duration)
                        },
                    ),
                    sample_named(walk_clip, travel.cycle * walk_clip.duration),
                )
            },
        )
    };
    if let Some((clip, time)) = &playback.facial_overlay {
        for track in &clip.named_tracks {
            if track.has_motion() {
                named_idle.insert(track.name.clone(), track.sample(*time));
            }
        }
    }
    let mut facial_samples = HashMap::<String, f32>::new();
    if playback.live.is_none() && playback.reference.is_none() {
        let idle_clip = playback
            .managed_idle
            .as_ref()
            .map(|(clip, time)| (clip.as_ref(), *time))
            .or_else(|| playback.clip.as_ref().map(|clip| (clip, playback.seconds)));
        let blend = if playback.dancing {
            0.0
        } else {
            travel.blend.clamp(0.0, 1.0)
        };
        if let Some((clip, time)) = idle_clip {
            for track in &clip.morph_tracks {
                let time = if playback.dancing {
                    time.clamp(0.0, clip.duration)
                } else {
                    time.rem_euclid(clip.duration)
                };
                facial_samples.insert(track.name.clone(), track.sample(time) * (1.0 - blend));
            }
        }
        if let Some((clip, time)) = &playback.facial_overlay {
            for track in &clip.morph_tracks {
                facial_samples.insert(track.name.clone(), track.sample(*time));
            }
        }
        if blend > 0.0 {
            let clip = playback
                .managed_walk
                .as_deref()
                .unwrap_or(&playback.walk_clip);
            for track in &clip.morph_tracks {
                *facial_samples.entry(track.name.clone()).or_default() +=
                    track.sample(travel.cycle * clip.duration) * blend;
            }
        }
    }
    let facial_samples: Vec<_> = facial_samples.into_iter().collect();
    let unmatched = face::apply(world, &playback.face_meshes, &facial_samples);
    if unmatched != playback.unmatched_morphs {
        if !unmatched.is_empty() {
            eprintln!(
                "Unmatched facial tracks ({}): {}",
                unmatched.len(),
                unmatched
                    .iter()
                    .take(12)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        playback.unmatched_morphs = unmatched;
    }
    let raw_delta = f64::from(playback.seconds - playback.last);
    if playback.emote_hold {
        playback
            .physics_clock
            .apply_event(companion_physics::StepEvent::Pause);
    } else if playback.physics_clock.is_paused() {
        playback
            .physics_clock
            .apply_event(companion_physics::StepEvent::Resume);
    }
    let mut reset_spring_velocity = false;
    if raw_delta < 0.0 && !playback.emote_hold {
        let sought = playback
            .physics_clock
            .apply_event(companion_physics::StepEvent::Seek);
        reset_spring_velocity = sought.reset_velocity;
    }
    let physics_step = playback.physics_clock.advance(raw_delta.max(0.0));
    let dt = if playback.emote_hold {
        0.0
    } else {
        (playback.seconds - playback.last).clamp(0.0, 0.1)
    };
    playback.last = playback.seconds;
    if playback.dragging || playback.snapping || playback.dancing {
        playback.ik_weight = 0.0;
        playback.ik_velocity = 0.0;
    }
    // Fade correction strength with continuous velocity when IK is toggled.
    let goal = if playback.foot_ik
        && !playback.dragging
        && !playback.snapping
        && !playback.ragdoll.is_active()
        && !playback.dancing
    {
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
    let dragging = playback.dragging;
    let snapping = playback.snapping;
    let sway = playback.ragdoll.sway;
    let auto_secondary = playback.auto_secondary;
    let authored = dragging || snapping;
    let pixel_scale = playback.plant_pixels_per_meter;
    playback.dance_root_offset = Vec3::ZERO;
    let Playback {
        rig,
        named_active,
        contacts,
        plants,
        plant_metrics,
        spring_groups,
        bone_grouping,
        motion_owners,
        collision_filter,
        spring_tails,
        foreign_colliders,
        foreign_contact_count,
        seat_height,
        dance_root_offset,
        automatic_edges,
        ..
    } = &mut *playback;
    if reset_spring_velocity {
        for tail in spring_tails.values_mut() {
            tail.previous = tail.current;
        }
    }
    let rig = rig.as_mut().expect("initialized rig");
    // Start each frame from the imported base pose. This prevents an
    // untracked bone's simulated rotation from accumulating as its rest pose.
    for joint in rig.nodes.values() {
        if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
            *local = joint.rest;
        }
    }
    for (bone, joint) in &mut rig.joints {
        let a = idle.get(bone).unwrap_or(&joint.rest);
        let b = walking.get(bone).unwrap_or(&joint.rest);
        if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
            *local = joint.rest;
            let mut target =
                Transform::from_translation(a.translation.lerp(b.translation, travel.blend))
                    .with_rotation(a.rotation.slerp(b.rotation, travel.blend))
                    .with_scale(joint.rest.scale);
            if dragging && !snapping && *bone == Bone::Hips {
                target.translation = joint.rest.translation;
            }
            *local = if dancing || authored {
                // Dance clips are already time-interpolated. Filtering each
                // sampled pose adds a second spring to authored root and
                // limb motion, causing visible drift after the source stops.
                joint.dynamics = PoseDynamics::new(target);
                target
            } else {
                joint.dynamics.advance(target, dt)
            };
        }
    }
    for (name, joint) in &mut rig.named {
        let mapped_target = world.get::<MappedJointTarget>(joint.entity);
        let a = named_track_sample(&named_idle, name, mapped_target);
        let b = named_track_sample(&named_walk, name, mapped_target);
        if a.is_none() && b.is_none() {
            if named_active.remove(name) {
                if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
                    *local = joint.rest;
                }
                joint.dynamics = PoseDynamics::new(joint.rest);
            }
            continue;
        }
        named_active.insert(name.clone());
        let (a_position, a_rotation) = a.copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let (b_position, b_rotation) = b.copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        if let Some(mut local) = world.get_mut::<Transform>(joint.entity) {
            let target = Transform::from_translation(
                joint.rest.translation + a_position.lerp(b_position, travel.blend),
            )
            .with_rotation(
                (joint.rest.rotation * a_rotation.slerp(b_rotation, travel.blend)).normalize(),
            )
            .with_scale(joint.rest.scale);
            *local = if dancing || authored {
                joint.dynamics = PoseDynamics::new(target);
                target
            } else {
                joint.dynamics.advance(target, dt)
            };
        }
    }
    // Live providers blend authored directional clips, including heading.
    // Native forward-facing VRMA tracks still need the controller's turn.
    let facing = if live || dancing || authored {
        Quat::IDENTITY
    } else {
        Quat::from_rotation_y(travel.yaw)
    };
    if let Some(hips) = rig.joints.get(&Bone::Hips) {
        let current_feet = rig.current_feet(world);
        let parent = parent_matrix(world, hips.entity);
        let (_, rotation, mut position) =
            matrix(world, hips.entity).to_scale_rotation_translation();
        // Root placement owns the floor. Retargeted hips translation must
        // not make the entire avatar chase an unrelated source rig's Y.
        let (rest_lowest, lowest) = [Bone::LeftFoot, Bone::RightFoot]
            .iter()
            .enumerate()
            .filter_map(|(side, bone)| {
                rig.joints
                    .get(bone)
                    .map(|joint| (current_feet[side].y, self::position(world, joint.entity).y))
            })
            .fold(
                (f32::INFINITY, f32::INFINITY),
                |(rest_lowest, lowest), (rest, current)| {
                    (rest_lowest.min(rest), lowest.min(current))
                },
            );
        if !native_reference && !live && !dancing && !authored && lowest.is_finite() {
            position.y += rest_lowest - lowest;
        }
        if dancing {
            let rest_world_hips = rig.current_root_point(world, hips.world.w_axis.truncate());
            position = lock_dance_axes(position, rest_world_hips, dance_locks);
            *dance_root_offset = position - rest_world_hips;
        }
        let (_, parent_rotation, _) = parent.to_scale_rotation_translation();
        let pivot = rig.bind_root.map_or(Vec3::ZERO, |(root, _)| {
            matrix(world, root).transform_point3(Vec3::ZERO)
        });
        if let Some(mut local) = world.get_mut::<Transform>(hips.entity) {
            local.translation = parent
                .inverse()
                .transform_point3(pivot + facing * (position - pivot) + Vec3::X * travel.x);
            let lean = if snapping || dancing {
                Quat::IDENTITY
            } else {
                Quat::from_rotation_z(sway[0]) * Quat::from_rotation_x(sway[1])
            };
            local.rotation = (parent_rotation.inverse() * lean * facing * rotation).normalize();
        }
    }
    *seat_height = if snapping {
        rig.joints.get(&Bone::Hips).map(|hips| {
            let floor = rig
                .current_feet(world)
                .iter()
                .map(|foot| foot.y)
                .fold(f32::INFINITY, f32::min);
            position(world, hips.entity).y - floor - rig.hips_height * 0.12
        })
    } else {
        None
    };
    evaluate_append_constraints(world, scope_root, false);
    *foreign_contact_count = apply_secondary_motion(
        world,
        rig,
        spring_groups,
        bone_grouping.as_ref(),
        motion_owners,
        collision_filter.as_ref(),
        spring_tails,
        physics_step.ticks,
        physics_step.fixed_dt,
        foreign_colliders,
        authored,
        if auto_secondary { automatic_edges } else { &[] },
    );
    foreign_colliders.clear();
    if authored {
        evaluate_append_constraints(world, scope_root, true);
        playback.legs.clear();
        return;
    }
    // IK is a correction of the already-sampled pose, never a gait source.
    // Ground correction keeps authored X/Z and lifted feet. Rest-pose foot
    // locks would force every idle gesture into the same stance.
    let current_feet = rig.current_feet(world);
    let targets: [Option<Vec3>; 2] = std::array::from_fn(|side| {
        let bone = [Bone::LeftFoot, Bone::RightFoot][side];
        let foot = rig.joints.get(&bone)?;
        // The bundled procedural VRMA idle has no authored stance tracks;
        // retain its established planted-foot behavior. Original-rig clips
        // supply their own stance and must never inherit this fallback lock.
        if !native_reference && !live && travel.blend <= f32::EPSILON && travel.yaw.abs() < 0.0001 {
            return Some(current_feet[side] + Vec3::X * travel.x);
        }
        let mut target = position(world, foot.entity);
        target.y = target.y.max(current_feet[side].y);
        Some(target)
    });
    let stance_floor = rig
        .bind_root
        .map_or(0.0, |(entity, _)| position(world, entity).y);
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
            let foot_transform = matrix(world, foot.entity);
            let (_, authored_orientation, _) = foot_transform.to_scale_rotation_translation();
            let upper_length = (middle - root).length();
            let lower_length = (end - middle).length();
            let Some(mut expected) = targets[side] else {
                continue;
            };
            let mut anchor = None;
            let mut stance_weight = 0.0;
            let mut sole_offset = Vec3::ZERO;
            let mut sole_points = None;
            if let Some(contacts) = contacts {
                let offsets = contacts.footprints[side]
                    .0
                    .map(|point| foot_transform.transform_vector3(point));
                if travel.blend > f32::EPSILON && !dancing {
                    expected.y = end.y.max(stance_floor - offsets[0].y.min(offsets[1].y));
                }
                // Delay new contacts until facing is close to the direction of travel.
                // Release existing ones through their normal fade when returning to idle.
                let contact = contacts.stride.is_some()
                    && travel.plant
                    && travel.blend >= 0.8
                    && travel.yaw.abs() >= 1.1
                    && contacts.at(side, travel.cycle);
                (anchor, sole_offset, stance_weight) = plants[side].correction(
                    contact,
                    foot_ik,
                    offsets,
                    end,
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
                if travel.blend > f32::EPSILON && !dancing {
                    expected.y = expected
                        .y
                        .max(stance_floor - offsets[0].y.min(offsets[1].y));
                }
                sole_points = Some(offsets);
            }
            let target = end.lerp(expected, ik_weight);
            let pole = plants[side].pole(root, target, middle, end, facing * Vec3::Z, dt);
            if let Some(knee) =
                crate::app::animation::ik::knee(root, target, pole, upper_length, lower_length)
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
            let solved_foot = position(world, foot.entity);
            debug_legs.push(LegDebug {
                anchor: anchor.filter(|_| foot_ik && stance_weight > 0.01),
                fk: [root, middle, end],
                solved: [
                    position(world, upper.entity),
                    position(world, lower.entity),
                    solved_foot,
                ],
                target,
                sole: sole_points.map(|points| points.map(|offset| solved_foot + offset)),
            });
        }
        {
            if max_error > rig.max_error + 0.001 {
                eprintln!("Foot IK target error: {max_error:.5}m");
            }
            rig.max_error = rig.max_error.max(max_error);
        }
    }
    playback.legs = debug_legs;
    evaluate_append_constraints(world, scope_root, false);
    evaluate_append_constraints(world, scope_root, true);
}

fn named_track_sample<'a, T>(
    tracks: &'a HashMap<String, T>,
    source_name: &str,
    mapped_target: Option<&MappedJointTarget>,
) -> Option<&'a T> {
    tracks
        .get(source_name)
        .or_else(|| mapped_target.and_then(|target| tracks.get(target.0.as_str())))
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

fn sample(
    clip: &Clip,
    seconds: f32,
    rig: &Rig,
    vmd_stage_travel: bool,
) -> HashMap<Bone, Transform> {
    sample_with_root(clip, seconds, rig, vmd_stage_travel.then_some(1.0), None)
}

fn sample_with_root(
    clip: &Clip,
    seconds: f32,
    rig: &Rig,
    vmd_stage_travel: Option<f32>,
    root: Option<&crate::app::root_motion::RootCurve>,
) -> HashMap<Bone, Transform> {
    let mut pose = HashMap::with_capacity(clip.tracks.len());
    for track in &clip.tracks {
        let Some(joint) = rig.joints.get(&track.bone) else {
            continue;
        };
        let local = pose.entry(track.bone).or_insert(joint.rest);
        let value = if let Some(root) = root.filter(|_| track.bone == Bone::Hips) {
            root.sample(
                seconds,
                |time, heading, delta| match track.sample(time) {
                    PoseValue::Hips(position) => {
                        let unit = companion_pmx::vmd::CANONICAL_HIPS_HEIGHT;
                        PoseValue::Hips(position + delta * (clip.hips_height / unit))
                    }
                    PoseValue::Rotation(rotation) => {
                        PoseValue::Rotation((heading * rotation).normalize())
                    }
                },
                |a, b, t| match (a, b) {
                    (PoseValue::Hips(a), PoseValue::Hips(b)) => PoseValue::Hips(a.lerp(b, t)),
                    (PoseValue::Rotation(a), PoseValue::Rotation(b)) => {
                        PoseValue::Rotation(a.slerp(b, t))
                    }
                    (a, _) => a,
                },
            )
        } else {
            track.sample(seconds)
        };
        match value {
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
                let offset = (source - clip.rest_hips) / clip.hips_height;
                let mut travel = offset * rig.hips_height;
                if let Some(scale) = vmd_stage_travel {
                    // Convert source meters into the rig's captured bind space.
                    // The parent inverse below removes that transform before
                    // playback applies the avatar's current world transform.
                    let height = companion_pmx::vmd::CANONICAL_HIPS_HEIGHT * scale;
                    let horizontal = Vec3::new(offset.x, 0.0, offset.z) * height;
                    let horizontal = rig
                        .bind_root
                        .map_or(horizontal, |(_, bind)| bind.transform_vector3(horizontal));
                    travel = horizontal + Vec3::Y * travel.y;
                }
                let destination = joint.world.transform_point3(Vec3::ZERO) + travel;
                let parent = joint.world * joint.rest.to_matrix().inverse();
                local.translation = parent.inverse().transform_point3(destination);
            }
        }
    }
    pose
}

fn sample_named(clip: &Clip, seconds: f32) -> HashMap<String, (Vec3, Quat)> {
    clip.named_tracks
        .iter()
        .map(|track| (track.name.clone(), track.sample(seconds)))
        .collect()
}

#[derive(Clone)]
struct SpringConfig {
    tail_id: Option<String>,
    stiffness: f32,
    damping: f32,
    gravity_power: f32,
    gravity_direction: Vec3,
    influence: f32,
    collision_enabled: bool,
    collision_scale: f32,
}

/// Compiles overlapping group membership once per frame, so collision checks
/// do not repeatedly scan the full group and node lists in the inner loop.
struct CollisionRules {
    masks: HashMap<String, (u128, u128)>,
}

const BODY_COLLIDER_BONES: [Bone; 15] = [
    Bone::Hips,
    Bone::Spine,
    Bone::Chest,
    Bone::Neck,
    Bone::Head,
    Bone::LeftUpperLeg,
    Bone::LeftLowerLeg,
    Bone::LeftFoot,
    Bone::RightUpperLeg,
    Bone::RightLowerLeg,
    Bone::RightFoot,
    Bone::LeftUpperArm,
    Bone::LeftLowerArm,
    Bone::RightUpperArm,
    Bone::RightLowerArm,
];

fn humanoid_body_nodes(rig: &Rig) -> Vec<String> {
    let entities: HashSet<_> = BODY_COLLIDER_BONES
        .iter()
        .filter_map(|bone| rig.joints.get(bone).map(|joint| joint.entity))
        .collect();
    rig.nodes
        .iter()
        .filter_map(|(id, joint)| entities.contains(&joint.entity).then_some(id.clone()))
        .collect()
}

impl CollisionRules {
    fn new(grouping: &crate::management::CollisionFilter, rig: &Rig) -> Self {
        let mut indices = HashMap::new();
        indices.insert(crate::management::DEFAULT_BONE_GROUP.as_ref(), 0usize);
        for (index, group) in grouping.groups.iter().take(65).enumerate() {
            indices.insert(group.id.as_str(), index + 1);
        }
        let mut allowed = [0u128; 66];
        for pair in &grouping.collisions {
            if let (Some(&a), Some(&b)) = (
                indices.get(pair.first.as_str()),
                indices.get(pair.second.as_str()),
            ) {
                allowed[a] |= 1u128 << b;
                allowed[b] |= 1u128 << a;
            }
        }
        let mut memberships: HashMap<String, u128> =
            rig.nodes.keys().map(|id| (id.clone(), 1)).collect();
        let body_nodes = humanoid_body_nodes(rig);
        for group in &grouping.groups {
            let Some(&index) = indices.get(group.id.as_str()) else {
                continue;
            };
            let nodes = if group.auto_humanoid {
                &body_nodes
            } else {
                &group.node_ids
            };
            for node in nodes {
                if let Some(mask) = memberships.get_mut(node) {
                    *mask |= 1u128 << index;
                }
            }
        }
        let masks = memberships
            .into_iter()
            .map(|(node, membership)| {
                let mut permitted = 0u128;
                for (index, targets) in allowed.iter().enumerate() {
                    if membership & (1u128 << index) != 0 {
                        permitted |= targets;
                    }
                }
                (node, (membership, permitted))
            })
            .collect();
        Self { masks }
    }

    fn collides(&self, first: &str, second: &str) -> bool {
        first != second
            && self
                .masks
                .get(first)
                .zip(self.masks.get(second))
                .is_some_and(|(a, b)| a.1 & b.0 != 0)
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_secondary_motion(
    world: &mut World,
    rig: &Rig,
    groups: &[crate::management::SpringGroupSettings],
    grouping: Option<&crate::management::BoneGrouping>,
    motion_owners: &std::collections::BTreeMap<String, String>,
    collision_filter: Option<&crate::management::CollisionFilter>,
    tails: &mut HashMap<(String, String), SpringTail>,
    step_count: u32,
    fixed_dt: f32,
    foreign_colliders: &[collision::Collider],
    preserve_humanoid: bool,
    automatic_edges: &[secondary_auto::Edge],
) -> u32 {
    let legacy_collision_filter = grouping.map(crate::management::BoneGrouping::collision_filter);
    let collision_rules = collision_filter
        .or(legacy_collision_filter.as_ref())
        .map(|filter| CollisionRules::new(filter, rig));
    let node_entities: HashMap<Entity, &str> = rig
        .nodes
        .iter()
        .map(|(id, joint)| (joint.entity, id.as_str()))
        .collect();
    let mut neighbors = HashSet::new();
    for &entity in node_entities.keys() {
        let mut ancestor = entity;
        for _ in 0..256 {
            let Some(parent) = world.get::<ChildOf>(ancestor) else {
                break;
            };
            ancestor = parent.parent();
            if node_entities.contains_key(&ancestor) {
                neighbors.insert((entity, ancestor));
                neighbors.insert((ancestor, entity));
                break;
            }
        }
    }
    let mut configs = HashMap::<String, (String, SpringConfig)>::new();
    for spring in &rig.imported_springs {
        configs.insert(
            spring.node_id.clone(),
            (
                "imported".into(),
                SpringConfig {
                    tail_id: spring.tail_id.clone(),
                    stiffness: spring.stiffness,
                    damping: spring.damping,
                    gravity_power: spring.gravity_power,
                    gravity_direction: spring.gravity_direction,
                    influence: 1.0,
                    collision_enabled: true,
                    collision_scale: 1.0,
                },
            ),
        );
    }
    for edge in automatic_edges {
        if configs.contains_key(&edge.node)
            || motion_owners.contains_key(&edge.node)
            || grouping.is_some_and(|group| {
                group.primary_group(&edge.node) != crate::management::DEFAULT_BONE_GROUP
            })
        {
            continue;
        }
        let (group, _, preset) = edge.family.settings();
        let custom = groups.iter().find(|item| item.id == group);
        if custom.is_some_and(|item| !item.enabled) {
            continue;
        }
        let Some(preset) = crate::app::content::providers::secondary_motion_preset(
            custom.map_or(preset, |item| item.preset_id.as_str()),
        ) else {
            continue;
        };
        configs.insert(
            edge.node.clone(),
            (
                group.into(),
                SpringConfig {
                    tail_id: Some(edge.tail.clone()),
                    stiffness: preset.stiffness,
                    damping: custom.map_or(preset.damping, |item| item.damping),
                    gravity_power: preset.gravity_power
                        * custom.map_or(1.0, |item| item.gravity_scale),
                    gravity_direction: Vec3::from_array(preset.gravity_direction),
                    influence: custom.map_or(0.65, |item| item.influence),
                    collision_enabled: custom.is_none_or(|item| item.collision_enabled),
                    collision_scale: custom.map_or(1.0, |item| item.collision_scale),
                },
            ),
        );
    }
    for group in groups {
        // Membership belongs to the rig. The node list on old physics settings
        // is retained only so old saved characters can be migrated safely.
        let mut members: Vec<String> = if !motion_owners.is_empty() {
            rig.nodes
                .keys()
                .filter(|node| {
                    motion_owners
                        .get(*node)
                        .is_some_and(|owner| owner == &group.id)
                })
                .cloned()
                .collect()
        } else {
            match grouping {
                Some(_) if group.id == crate::management::DEFAULT_BONE_GROUP => {
                    rig.nodes.keys().cloned().collect()
                }
                Some(grouping) => grouping
                    .groups
                    .iter()
                    .find(|entry| entry.id == group.id)
                    .map_or_else(Vec::new, |entry| {
                        if entry.auto_humanoid {
                            humanoid_body_nodes(rig)
                        } else {
                            entry.node_ids.clone()
                        }
                    }),
                None => group.node_ids.clone(),
            }
        };
        members.sort_by_key(|id| {
            id.strip_prefix("n:")
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(u32::MAX)
        });
        if !group.enabled {
            for node_id in &members {
                if motion_owners
                    .get(node_id)
                    .map(String::as_str)
                    .or_else(|| grouping.map(|g| g.primary_group(node_id)))
                    == Some(group.id.as_str())
                {
                    configs.remove(node_id);
                }
            }
            continue;
        }
        let Some(preset) =
            crate::app::content::providers::secondary_motion_preset(&group.preset_id)
        else {
            continue;
        };
        let member_set: HashSet<&str> = members.iter().map(String::as_str).collect();
        for node_id in &members {
            if motion_owners
                .get(node_id)
                .map(String::as_str)
                .or_else(|| grouping.map(|g| g.primary_group(node_id)))
                .is_some_and(|owner| owner != group.id)
            {
                continue;
            }
            let tail_id = rig.nodes.get(node_id.as_str()).and_then(|bone| {
                first_descendant_node(world, bone.entity, &node_entities, Some(&member_set))
                    .or_else(|| first_descendant_node(world, bone.entity, &node_entities, None))
            });
            configs.insert(
                node_id.clone(),
                (
                    group.id.clone(),
                    SpringConfig {
                        tail_id,
                        stiffness: preset.stiffness,
                        damping: group.damping,
                        gravity_power: preset.gravity_power * group.gravity_scale,
                        gravity_direction: Vec3::from_array(preset.gravity_direction),
                        influence: group.influence,
                        collision_enabled: grouping.is_some() || group.collision_enabled,
                        collision_scale: group.collision_scale,
                    },
                ),
            );
        }
    }

    // Colliders follow the final animated body pose, including during dances.
    // Humanoid capsules are sized for the body; the remaining indexed bones
    // also provide colliders so arbitrary groups can participate in the matrix.
    let mut colliders = Vec::new();
    let mut body_ids = HashSet::new();
    for (a, b, factor) in [
        (Bone::Hips, Bone::Spine, 0.32),
        (Bone::Spine, Bone::Chest, 0.38),
        (Bone::Chest, Bone::Neck, 0.36),
        (Bone::Neck, Bone::Head, 0.42),
        (Bone::LeftUpperLeg, Bone::LeftLowerLeg, 0.20),
        (Bone::RightUpperLeg, Bone::RightLowerLeg, 0.20),
        (Bone::LeftLowerLeg, Bone::LeftFoot, 0.14),
        (Bone::RightLowerLeg, Bone::RightFoot, 0.14),
        (Bone::LeftUpperArm, Bone::LeftLowerArm, 0.14),
        (Bone::RightUpperArm, Bone::RightLowerArm, 0.14),
    ] {
        if let (Some(start), Some(end)) = (rig.joints.get(&a), rig.joints.get(&b)) {
            let p = position(world, start.entity);
            let q = position(world, end.entity);
            if p.distance_squared(q) <= 1.0e-8 {
                continue;
            }
            let id = node_entities
                .get(&start.entity)
                .copied()
                .unwrap_or("")
                .to_owned();
            if grouping.is_some() && (id.is_empty() || configs.contains_key(&id)) {
                continue;
            }
            body_ids.insert(id.clone());
            colliders.push(collision::Collider {
                node: id,
                group: None,
                start: p,
                end: q,
                radius: (p.distance(q) * factor).clamp(0.015, 0.18),
            });
        }
    }
    if let Some(rules) = &collision_rules {
        let mut nodes: Vec<_> = rig.nodes.iter().collect();
        nodes.sort_by(|a, b| a.0.cmp(b.0));
        for (id, joint) in nodes {
            if body_ids.contains(id)
                || configs.contains_key(id)
                || !rules
                    .masks
                    .get(id)
                    .is_some_and(|(_, allowed)| *allowed != 0)
            {
                continue;
            }
            let start = position(world, joint.entity);
            let end = first_descendant_node(world, joint.entity, &node_entities, None)
                .and_then(|child| rig.nodes.get(&child))
                .map_or(start, |child| position(world, child.entity));
            let length = start.distance(end);
            // Deep hierarchy roots can span the whole avatar rather than a bone.
            if length > rig.hips_height.max(0.1) * 2.0 {
                continue;
            }
            colliders.push(collision::Collider {
                node: id.clone(),
                group: None,
                start,
                end,
                radius: (length * 0.12).clamp(0.005, 0.12),
            });
        }
    }
    tails.retain(|(group, node), _| {
        configs
            .get(node)
            .is_some_and(|(active_group, _)| active_group == group)
    });
    let mut previous: Vec<_> = tails
        .iter()
        .filter(|((_, node), _)| {
            configs
                .get(node)
                .is_some_and(|(_, config)| config.collision_enabled)
        })
        .collect();
    previous.sort_by(|a, b| a.0.cmp(b.0));
    for ((group, node), tail) in previous {
        colliders.push(collision::Collider {
            node: node.clone(),
            group: Some(group.clone()),
            start: tail.origin,
            end: tail.current,
            radius: (tail.length * 0.08).clamp(0.005, 0.05),
        });
    }
    // A6.1: append foreign actor kinematic capsules without altering primary choreography.
    colliders.extend_from_slice(foreign_colliders);
    let collision_index = collision::CollisionIndex::new(colliders, rig.hips_height * 0.25);
    let dt = fixed_dt.clamp(0.0, 0.05);
    let mut foreign_contacts = 0_u32;
    let mut configs: Vec<_> = configs.into_iter().collect();
    configs.sort_by_key(|(node_id, (group_id, _))| {
        let mut depth = 0_u32;
        if let Some(joint) = rig.nodes.get(node_id) {
            let mut entity = joint.entity;
            for _ in 0..256 {
                let Some(parent) = world.get::<ChildOf>(entity) else {
                    break;
                };
                depth = depth.saturating_add(1);
                entity = parent.parent();
            }
        }
        (depth, group_id.clone(), node_id.clone())
    });
    for (node_id, (group_id, config)) in configs {
        let (Some(bone), Some(tail_id)) = (rig.nodes.get(&node_id), config.tail_id.as_deref())
        else {
            continue;
        };
        if preserve_humanoid && rig.joints.values().any(|joint| joint.entity == bone.entity) {
            tails.remove(&(group_id, node_id));
            continue;
        }
        let Some(tail) = rig.nodes.get(tail_id) else {
            continue;
        };
        let origin = position(world, bone.entity);
        let rest_tail = position(world, tail.entity);
        let rest_vector = rest_tail - origin;
        let length = rest_vector.length();
        let (Some(rest_direction), true) = (rest_vector.try_normalize(), length > 1.0e-5) else {
            continue;
        };
        let state = tails
            .entry((group_id.clone(), node_id.clone()))
            .or_insert(SpringTail {
                previous: rest_tail,
                current: rest_tail,
                origin,
                length,
            });
        let translation = origin - state.origin;
        state.previous += translation;
        state.current += translation;
        if group_id.starts_with("auto.") && step_count > 0 && dt > 0.0 {
            state.current -= (translation * 0.18).clamp_length_max(length * 0.20);
        }
        if (length - state.length).abs() > state.length.max(1.0e-4) * 0.25 {
            state.previous = rest_tail;
            state.current = rest_tail;
        }
        state.origin = origin;
        state.length = length;

        for _ in 0..step_count {
            let inertia = (state.current - state.previous) * (1.0 - config.damping);
            let gravity = config.gravity_direction.normalize_or_zero()
                * (9.81 * config.gravity_power.clamp(0.0, 30.0) * dt * dt);
            let stiffness = rest_direction * (config.stiffness.clamp(0.0, 20.0) * 16.0 * dt * dt);
            let next = state.current + inertia + stiffness + gravity;
            let simulated = (next - origin).try_normalize().unwrap_or(rest_direction);
            let blended = rest_direction
                .lerp(simulated, config.influence.clamp(0.0, 1.0))
                .try_normalize()
                .unwrap_or(rest_direction);
            let mut next_tail = origin + blended * length;
            if config.collision_enabled {
                let own_radius = (length * 0.03).clamp(0.003, 0.02);
                // Recheck after each correction because another collider may be reached.
                for _ in 0..4 {
                    let mut changed = false;
                    for index in collision_index.candidates(origin, next_tail, own_radius) {
                        let collider = &collision_index.colliders[index];
                        if collider.node == node_id {
                            continue;
                        }
                        let is_foreign = collider.node.starts_with("foreign:");
                        if !is_foreign {
                            if let Some(other) = rig.nodes.get(&collider.node)
                                && neighbors.contains(&(bone.entity, other.entity))
                            {
                                continue;
                            }
                            if let Some(rules) = &collision_rules {
                                if !rules.collides(&node_id, &collider.node) {
                                    continue;
                                }
                            } else if collider.group.as_deref() == Some(group_id.as_str()) {
                                continue;
                            }
                        }
                        let radius = collider.radius * config.collision_scale + own_radius;
                        if let Some(corrected) =
                            collision::project(origin, next_tail, collider, radius)
                        {
                            let direction = (corrected - origin)
                                .try_normalize()
                                .unwrap_or(rest_direction);
                            let rotation = Quat::from_rotation_arc(rest_direction, direction);
                            let angle = rotation.angle_between(Quat::IDENTITY);
                            let limit = 80_f32.to_radians();
                            next_tail = if angle > limit {
                                origin
                                    + (Quat::IDENTITY.slerp(rotation, limit / angle)
                                        * rest_direction)
                                        * length
                            } else {
                                corrected
                            };
                            changed = true;
                            if is_foreign {
                                foreign_contacts = foreign_contacts.saturating_add(1);
                            }
                        }
                    }
                    if !changed {
                        break;
                    }
                }
            }
            state.previous = state.current;
            state.current = next_tail;
        }

        let Some(simulated_direction) = (state.current - origin).try_normalize() else {
            continue;
        };
        let base_world = matrix(world, bone.entity);
        let (_, base_rotation, _) = base_world.to_scale_rotation_translation();
        let parent_world = parent_matrix(world, bone.entity);
        let (_, parent_rotation, _) = parent_world.to_scale_rotation_translation();
        let correction = Quat::from_rotation_arc(rest_direction, simulated_direction);
        let desired_local = (parent_rotation.inverse() * correction * base_rotation).normalize();
        if let Some(mut local) = world.get_mut::<Transform>(bone.entity) {
            local.rotation = desired_local;
        }
    }
    foreign_contacts
}

fn first_descendant_node(
    world: &World,
    root: Entity,
    nodes: &HashMap<Entity, &str>,
    members: Option<&HashSet<&str>>,
) -> Option<String> {
    let origin = position(world, root);
    let mut queue: std::collections::VecDeque<_> = world
        .get::<bevy::prelude::Children>(root)?
        .iter()
        .copied()
        .collect();
    while let Some(entity) = queue.pop_front() {
        if let Some(&id) = nodes.get(&entity)
            && members.is_none_or(|members| members.contains(id))
            && position(world, entity).distance_squared(origin) > 1.0e-10
        {
            return Some(id.to_owned());
        }
        if let Some(children) = world.get::<bevy::prelude::Children>(entity) {
            queue.extend(children.iter().copied());
        }
    }
    None
}

fn lock_dance_axes(sample: Vec3, anchor: Vec3, locks: [bool; 3]) -> Vec3 {
    Vec3::new(
        if locks[0] { anchor.x } else { sample.x },
        if locks[1] { anchor.y } else { sample.y },
        if locks[2] { anchor.z } else { sample.z },
    )
}

#[cfg(test)]
#[test]
fn stage_lock_z_keeps_placement_depth_and_leaves_other_motion() {
    let anchor = Vec3::new(0.0, 1.0, -2.5);
    let sampled = Vec3::new(0.4, 1.3, -1.2);
    assert_eq!(
        lock_dance_axes(sampled, anchor, [false, false, true]),
        Vec3::new(0.4, 1.3, -2.5)
    );
    assert_eq!(lock_dance_axes(sampled, anchor, [false; 3]), sampled);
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

    #[test]
    fn named_track_resolution_prefers_source_names_and_falls_back_to_mapped_chain_ids() {
        let tracks = HashMap::from([("Tail".to_owned(), 1_u8), ("Tail.0".to_owned(), 2_u8)]);
        let target = MappedJointTarget("Tail.0".to_owned());
        assert_eq!(named_track_sample(&tracks, "Tail", Some(&target)), Some(&1));
        assert_eq!(
            named_track_sample(&tracks, "UnknownTail", Some(&target)),
            Some(&2)
        );
        assert_eq!(named_track_sample(&tracks, "UnknownTail", None), None);
    }

    #[test]
    fn spring_preset_adds_secondary_motion_to_an_indexed_node_chain() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let bone = world
            .spawn((ModelNodeIndex(0), Transform::IDENTITY, ChildOf(root)))
            .id();
        let tail = world
            .spawn((
                ModelNodeIndex(1),
                Transform::from_translation(Vec3::X),
                ChildOf(bone),
            ))
            .id();
        let (nodes, imported_springs) = bind_model_nodes(&world, Some(root));
        let rig = Rig {
            joints: HashMap::new(),
            named: HashMap::new(),
            nodes,
            imported_springs,
            bind_root: Some((root, matrix(&world, root))),
            hips_height: 0.1,
            feet: [Vec3::ZERO; 2],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        };
        let groups = [crate::management::SpringGroupSettings {
            id: "cape".into(),
            name: "Cape".into(),
            node_ids: vec!["n:0".into()],
            preset_id: "standard.cape".into(),
            enabled: true,
            influence: 1.0,
            damping: 0.32,
            gravity_scale: 1.0,
            collision_enabled: true,
            collision_scale: 1.0,
        }];
        let mut tails = HashMap::new();

        for _ in 0..60 {
            *world.get_mut::<Transform>(bone).unwrap() = Transform::IDENTITY;
            *world.get_mut::<Transform>(tail).unwrap() = Transform::from_translation(Vec3::X);
            apply_secondary_motion(
                &mut world,
                &rig,
                &groups,
                None,
                &Default::default(),
                None,
                &mut tails,
                1,
                1.0 / 60.0,
                &[],
                false,
                &[],
            );
        }

        let rotation = world.get::<Transform>(bone).unwrap().rotation;
        assert!(rotation.angle_between(Quat::IDENTITY) > 0.01);
        assert!(rotation.is_finite());
    }

    #[test]
    fn overlapping_groups_use_primary_motion_and_compiled_collision_rules() {
        use crate::management::{BoneGroup, BoneGroupCollision, BoneGrouping, SpringGroupSettings};
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let bone = world
            .spawn((ModelNodeIndex(0), Transform::IDENTITY, ChildOf(root)))
            .id();
        world.spawn((
            ModelNodeIndex(1),
            Transform::from_translation(Vec3::X),
            ChildOf(bone),
        ));
        let (nodes, imported_springs) = bind_model_nodes(&world, Some(root));
        let rig = Rig {
            joints: HashMap::new(),
            named: HashMap::new(),
            nodes,
            imported_springs,
            bind_root: Some((root, matrix(&world, root))),
            hips_height: 0.5,
            feet: [Vec3::ZERO; 2],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        };
        let make = |id: &str, enabled| SpringGroupSettings {
            id: id.into(),
            name: id.into(),
            node_ids: vec!["n:0".into()],
            preset_id: "standard.cape".into(),
            enabled,
            influence: 1.0,
            damping: 0.4,
            gravity_scale: 1.0,
            collision_enabled: true,
            collision_scale: 1.0,
        };
        let groups = vec![make("cape", true), make("hair", false)];
        let mut grouping = BoneGrouping {
            groups: vec![
                BoneGroup {
                    id: "cape".into(),
                    name: "Cape".into(),
                    node_ids: vec!["n:0".into()],
                    auto_humanoid: false,
                },
                BoneGroup {
                    id: "hair".into(),
                    name: "Hair".into(),
                    node_ids: vec!["n:0".into(), "n:1".into()],
                    auto_humanoid: false,
                },
            ],
            primary: [("n:0".into(), "cape".into())].into_iter().collect(),
            collisions: vec![BoneGroupCollision {
                first: "cape".into(),
                second: "hair".into(),
            }],
        };
        let rules = CollisionRules::new(&grouping.collision_filter(), &rig);
        for first in ["n:0", "n:1"] {
            for second in ["n:0", "n:1"] {
                assert_eq!(
                    rules.collides(first, second),
                    grouping.collides(first, second)
                );
            }
        }
        let mut tails = HashMap::new();
        apply_secondary_motion(
            &mut world,
            &rig,
            &groups,
            Some(&grouping),
            &Default::default(),
            None,
            &mut tails,
            1,
            1.0 / 60.0,
            &[],
            false,
            &[],
        );
        assert!(tails.contains_key(&("cape".into(), "n:0".into())));
        grouping.primary.insert("n:0".into(), "hair".into());
        apply_secondary_motion(
            &mut world,
            &rig,
            &groups,
            Some(&grouping),
            &Default::default(),
            None,
            &mut tails,
            1,
            1.0 / 60.0,
            &[],
            false,
            &[],
        );
        assert!(
            tails.is_empty(),
            "disabled primary group must remove the old spring"
        );
    }

    #[test]
    fn collision_matrix_prevents_crossing_a_non_humanoid_bone() {
        use crate::management::{BoneGroup, BoneGroupCollision, BoneGrouping, SpringGroupSettings};
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let spring = world
            .spawn((ModelNodeIndex(0), Transform::IDENTITY, ChildOf(root)))
            .id();
        world.spawn((
            ModelNodeIndex(1),
            Transform::from_translation(Vec3::X),
            ChildOf(spring),
        ));
        let obstacle = world
            .spawn((
                ModelNodeIndex(2),
                Transform::from_xyz(0.5, -0.2, 0.0),
                ChildOf(root),
            ))
            .id();
        world.spawn((
            ModelNodeIndex(3),
            Transform::from_xyz(0.0, 0.4, 0.0),
            ChildOf(obstacle),
        ));
        let (nodes, imported_springs) = bind_model_nodes(&world, Some(root));
        let rig = Rig {
            joints: HashMap::new(),
            named: HashMap::new(),
            nodes,
            imported_springs,
            bind_root: Some((root, matrix(&world, root))),
            hips_height: 0.5,
            feet: [Vec3::ZERO; 2],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        };
        let groups = [SpringGroupSettings {
            id: "cloth".into(),
            name: "Cloth".into(),
            node_ids: vec![],
            preset_id: "standard.cape".into(),
            enabled: true,
            influence: 0.0,
            damping: 0.4,
            gravity_scale: 0.0,
            collision_enabled: true,
            collision_scale: 1.0,
        }];
        let mut grouping = BoneGrouping {
            groups: vec![
                BoneGroup {
                    id: "cloth".into(),
                    name: "Cloth".into(),
                    node_ids: vec!["n:0".into(), "n:1".into()],
                    auto_humanoid: false,
                },
                BoneGroup {
                    id: "obstacle".into(),
                    name: "Obstacle".into(),
                    node_ids: vec!["n:2".into(), "n:3".into()],
                    auto_humanoid: false,
                },
            ],
            primary: [("n:0".into(), "cloth".into())].into_iter().collect(),
            collisions: Vec::new(),
        };
        let mut tails = HashMap::new();
        apply_secondary_motion(
            &mut world,
            &rig,
            &groups,
            Some(&grouping),
            &Default::default(),
            None,
            &mut tails,
            1,
            1.0 / 60.0,
            &[],
            false,
            &[],
        );
        assert!(
            world
                .get::<Transform>(spring)
                .unwrap()
                .rotation
                .angle_between(Quat::IDENTITY)
                < 1.0e-5
        );
        grouping.collisions.push(BoneGroupCollision {
            first: "cloth".into(),
            second: "obstacle".into(),
        });
        apply_secondary_motion(
            &mut world,
            &rig,
            &groups,
            Some(&grouping),
            &Default::default(),
            None,
            &mut tails,
            1,
            1.0 / 60.0,
            &[],
            false,
            &[],
        );
        assert!(
            world
                .get::<Transform>(spring)
                .unwrap()
                .rotation
                .angle_between(Quat::IDENTITY)
                > 0.01
        );
    }

    #[test]
    fn selected_bones_all_highlight_and_filter_labels() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let first = world
            .spawn((
                ModelNodeIndex(0),
                Transform::IDENTITY,
                ChildOf(root),
                bevy::prelude::Name::new("first"),
            ))
            .id();
        let second = world
            .spawn((
                ModelNodeIndex(1),
                Transform::from_xyz(0.0, 0.2, 0.0),
                ChildOf(first),
                bevy::prelude::Name::new("second"),
            ))
            .id();
        world.spawn((
            ModelNodeIndex(2),
            Transform::from_xyz(0.0, 0.2, 0.0),
            ChildOf(second),
            bevy::prelude::Name::new("third"),
        ));
        let (nodes, imported_springs) = bind_model_nodes(&world, Some(root));
        let mut playback = Playback::new(None, false);
        playback.rig = Some(Rig {
            joints: HashMap::new(),
            named: HashMap::new(),
            nodes,
            imported_springs,
            bind_root: Some((root, matrix(&world, root))),
            hips_height: 0.5,
            feet: [Vec3::ZERO; 2],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        });
        playback.debug_bone_names = true;
        playback.selected_nodes = vec!["n:0".into(), "n:2".into()];
        collect_playback_debug(&world, &mut playback);
        assert_eq!(playback.bone_labels.len(), 2);
        assert!(playback.bone_labels.iter().any(|(_, name)| name == "first"));
        assert!(playback.bone_labels.iter().any(|(_, name)| name == "third"));
        assert!(playback.selected_skeleton.len() >= 2);
        playback.selected_nodes.clear();
        collect_playback_debug(&world, &mut playback);
        assert_eq!(playback.bone_labels.len(), 3);
        assert!(playback.selected_skeleton.is_empty());
    }

    #[test]
    fn a_non_humanoid_model_binds_its_source_nodes_without_an_animation_clip() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        world.spawn((
            ModelNodeIndex(7),
            bevy::prelude::Name::new("Branch"),
            Transform::from_translation(Vec3::Y),
            ChildOf(root),
        ));
        let mut playback = Playback::new(None, false);

        animate_playback(&mut world, &mut playback, Some(root));

        assert!(playback.rig_ready());
        assert!(playback.rig.as_ref().unwrap().nodes.contains_key("n:7"));
    }

    #[test]
    fn incomplete_rig_with_only_hips_and_one_arm_animates() {
        let mut world = World::new();
        let root = world.spawn(Transform::from_xyz(4.0, -3.0, 2.0)).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        let arm = world
            .spawn((
                Bone::RightUpperArm,
                Transform::from_xyz(-0.5, 0.5, 0.0),
                ChildOf(hips),
            ))
            .id();
        let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), true);
        playback.seconds = 0.5;
        playback.travel = Some(Travel {
            yaw: 1.2,
            blend: 0.5,
            ..Default::default()
        });
        animate_playback(&mut world, &mut playback, Some(root));
        assert!(playback.rig_ready());
        assert!(playback.error.is_none());
        assert!(position(&world, hips).distance(position(&world, root)) < 2.0);
        assert!(world.get::<Transform>(arm).unwrap().rotation.is_finite());
        assert!(playback.legs.is_empty());
    }

    #[test]
    fn named_motion_targets_one_actor_and_restores_when_clip_changes() {
        let mut world = World::new();
        let mut roots = Vec::new();
        let mut tails = Vec::new();
        for x in [-2.0, 2.0] {
            let root = world.spawn(Transform::from_xyz(x, 0.0, 0.0)).id();
            let hips = world
                .spawn((
                    Bone::Hips,
                    Transform::from_xyz(0.0, 1.0, 0.0),
                    ChildOf(root),
                ))
                .id();
            let tail = world
                .spawn((
                    bevy::prelude::Name::new("Tail"),
                    Transform::from_xyz(0.2, 0.0, 0.0),
                    ChildOf(hips),
                ))
                .id();
            roots.push(root);
            tails.push(tail);
        }
        let mut clip = Clip::bundled_idle().unwrap();
        clip.set_named_tracks(
            vec![0.0, 1.0],
            vec![crate::app::clip::NamedSampledTrack {
                name: "Tail".into(),
                translations: vec![[0.5, 0.0, 0.0]; 2],
                rotations: vec![Quat::from_rotation_x(0.8).to_array(); 2],
            }],
        )
        .unwrap();
        let mut playback = Playback::new(Some(clip), false);
        playback.seconds = 0.5;
        animate_playback(&mut world, &mut playback, Some(roots[0]));
        assert!((world.get::<Transform>(tails[0]).unwrap().translation.x - 0.7).abs() < 1e-5);
        assert!((world.get::<Transform>(tails[1]).unwrap().translation.x - 0.2).abs() < 1e-5);
        playback.clip = Some(Clip::bundled_idle().unwrap());
        playback.seconds = 0.6;
        animate_playback(&mut world, &mut playback, Some(roots[0]));
        assert!((world.get::<Transform>(tails[0]).unwrap().translation.x - 0.2).abs() < 1e-5);
    }

    #[test]
    fn duplicate_named_nodes_are_not_bound() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        for _ in 0..2 {
            world.spawn((
                bevy::prelude::Name::new("Tail"),
                Transform::IDENTITY,
                ChildOf(hips),
            ));
        }
        let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), false);
        animate_playback(&mut world, &mut playback, Some(root));
        assert!(!playback.rig.as_ref().unwrap().named.contains_key("Tail"));
    }

    #[test]
    fn stage_travel_uses_source_meters_after_avatar_rescaling() {
        let mut bytes = vec![0u8; 54];
        bytes[..25].copy_from_slice(b"Vocaloid Motion Data 0002");
        bytes[50..54].copy_from_slice(&2u32.to_le_bytes());
        for (frame, x) in [(0u32, 0.0_f32), (30, 12.5)] {
            let mut record = [0u8; 111];
            record[..8].copy_from_slice(&[0x83, 0x5a, 0x83, 0x93, 0x83, 0x5e, 0x81, 0x5b]);
            record[15..19].copy_from_slice(&frame.to_le_bytes());
            record[19..23].copy_from_slice(&x.to_le_bytes());
            record[43..47].copy_from_slice(&1.0_f32.to_le_bytes());
            bytes.extend_from_slice(&record);
        }
        bytes.extend_from_slice(&[0u8; 16]);
        let imported = vmd::decode(&bytes).unwrap();
        let motion = canonical::Motion::compile("stage".into(), &imported, None).unwrap();
        let clip = std::sync::Arc::new(motion.into_clip());
        let mut world = World::new();
        let root = world.spawn(Transform::from_scale(Vec3::splat(0.5))).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        let mut playback = Playback::new(None, false);
        playback.dancing = true;
        playback.vmd_stage_travel = Some(1.0);
        playback.managed_idle = Some((clip.clone(), 0.0));
        animate_playback(&mut world, &mut playback, Some(root));

        world.get_mut::<Transform>(root).unwrap().scale = Vec3::ONE;
        playback.managed_idle = Some((clip, 1.0));
        animate_playback(&mut world, &mut playback, Some(root));
        assert!((position(&world, hips).x - 1.0).abs() < 0.001);
    }

    #[test]
    fn imported_vmd_drives_matching_named_model_joint() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Vocaloid Motion Data 0002\0\0\0\0\0");
        bytes.resize(50, 0);
        bytes.extend_from_slice(&2u32.to_le_bytes());
        for frame in [0u32, 30] {
            let mut record = [0u8; 111];
            record[..4].copy_from_slice(b"Tail");
            record[15..19].copy_from_slice(&frame.to_le_bytes());
            let offset = if frame == 0 { 0.0_f32 } else { 2.0_f32 };
            record[19..23].copy_from_slice(&offset.to_le_bytes());
            record[43..47].copy_from_slice(&1.0_f32.to_le_bytes());
            bytes.extend_from_slice(&record);
        }
        bytes.extend_from_slice(&[0u8; 16]);
        let imported = vmd::decode(&bytes).unwrap();
        let motion = canonical::Motion::compile("tail".into(), &imported, None).unwrap();
        let clip = canonical::Motion::decode(&motion.encode().unwrap())
            .unwrap()
            .into_clip();
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        let tail = world
            .spawn((
                bevy::prelude::Name::new("Tail"),
                Transform::IDENTITY,
                ChildOf(hips),
            ))
            .id();
        let mut playback = Playback::new(Some(clip), false);
        playback.seconds = 0.999;
        animate_playback(&mut world, &mut playback, Some(root));
        assert!(world.get::<Transform>(tail).unwrap().translation.x > 0.15);
    }

    #[test]
    fn single_leg_keeps_animating_without_opposite_foot() {
        let mut world = World::new();
        let root = world.spawn(Transform::from_xyz(0.0, -2.0, 0.0)).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        let upper = world
            .spawn((
                Bone::LeftUpperLeg,
                Transform::from_xyz(-0.1, 0.0, 0.0),
                ChildOf(hips),
            ))
            .id();
        let lower = world
            .spawn((
                Bone::LeftLowerLeg,
                Transform::from_xyz(0.0, -0.5, 0.0),
                ChildOf(upper),
            ))
            .id();
        world.spawn((
            Bone::LeftFoot,
            Transform::from_xyz(0.0, -0.5, 0.0),
            ChildOf(lower),
        ));
        let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), true);
        playback.managed_walk = Some(std::sync::Arc::new(Playback::bundled_walk()));
        playback.travel = Some(Travel {
            blend: 1.0,
            yaw: 1.2,
            cycle: 0.5,
            ..Default::default()
        });
        playback.seconds = 1.0;
        animate_playback(&mut world, &mut playback, Some(root));
        assert!(playback.rig_ready());
        assert!(playback.error.is_none());
        assert_eq!(playback.legs.len(), 1);
        assert!(playback.contacts.is_none());
    }

    #[test]
    fn scoped_debug_collects_only_that_actors_bones() {
        let mut world = World::new();
        let mut playbacks = Vec::new();
        for x in [-3.0, 3.0] {
            let root = world.spawn(Transform::from_xyz(x, 0.0, 0.0)).id();
            let hips = world
                .spawn((
                    Bone::Hips,
                    Transform::from_xyz(0.0, 1.0, 0.0),
                    ChildOf(root),
                ))
                .id();
            world.spawn((
                Bone::RightHand,
                Transform::from_xyz(0.5, 0.0, 0.0),
                ChildOf(hips),
            ));
            let tail = world
                .spawn((Transform::from_xyz(-0.4, 0.0, 0.0), ChildOf(hips)))
                .id();
            world.spawn((
                bevy::mesh::skinning::SkinnedMesh {
                    joints: vec![tail],
                    inverse_bindposes: Default::default(),
                },
                ChildOf(root),
            ));
            let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), false);
            playback.debug_skeleton = true;
            animate_playback(&mut world, &mut playback, Some(root));
            collect_playback_debug(&world, &mut playback);
            playbacks.push(playback);
        }
        assert_eq!(playbacks[0].skeleton.len(), 2);
        assert_eq!(playbacks[1].skeleton.len(), 2);
        assert!(playbacks[0].skeleton[0].0.x < 0.0);
        assert!(playbacks[1].skeleton[0].0.x > 0.0);
    }

    #[test]
    fn shared_actor_binds_below_desktop_origin() {
        let mut world = World::new();
        let root = world.spawn(Transform::from_xyz(2.0, -4.0, 0.0)).id();
        let hips = world
            .spawn((
                Bone::Hips,
                Transform::from_xyz(0.0, 1.0, 0.0),
                ChildOf(root),
            ))
            .id();
        world.spawn((
            Bone::LeftFoot,
            Transform::from_xyz(-0.1, -1.0, 0.0),
            ChildOf(hips),
        ));
        world.spawn((
            Bone::RightFoot,
            Transform::from_xyz(0.1, -1.0, 0.0),
            ChildOf(hips),
        ));
        let mut playback = Playback::new(Some(Clip::bundled_idle().unwrap()), false);
        animate_playback(&mut world, &mut playback, Some(root));
        assert!(playback.rig_ready());
        assert!((playback.rig.as_ref().unwrap().hips_height - 1.0).abs() < 1e-6);
    }

    #[test]
    fn shared_world_foot_targets_follow_actor_root_translation_and_scale() {
        let mut world = World::new();
        let root = world.spawn(Transform::IDENTITY).id();
        let rig = Rig {
            joints: HashMap::new(),
            named: HashMap::new(),
            nodes: HashMap::new(),
            imported_springs: Vec::new(),
            bind_root: Some((root, matrix(&world, root))),
            hips_height: 1.0,
            feet: [Vec3::new(-0.1, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.0)],
            max_error: 0.0,
            arm_calibration: [Quat::IDENTITY; 2],
        };

        *world.get_mut::<Transform>(root).unwrap() =
            Transform::from_translation(Vec3::new(2.0, 3.0, 0.0)).with_scale(Vec3::splat(2.0));
        let feet = rig.current_feet(&world);
        assert!(feet[0].abs_diff_eq(Vec3::new(1.8, 3.0, 0.0), 1e-6));
        assert!(feet[1].abs_diff_eq(Vec3::new(2.2, 3.0, 0.0), 1e-6));
    }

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
            named: HashMap::new(),
            nodes: HashMap::new(),
            imported_springs: Vec::new(),
            bind_root: None,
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
            "../../content/workshop/animations/idle.vrma"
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
    sole: Option<[Vec3; 2]>,
}

/// Draws authored legs (blue), solved legs (green), targets (amber), and error (red).
pub(crate) fn draw_ik(playback: bevy::prelude::Res<Playback>, mut gizmos: bevy::prelude::Gizmos) {
    draw_playback_debug(&playback, &mut gizmos);
}

pub(crate) fn draw_playback_debug(playback: &Playback, gizmos: &mut bevy::prelude::Gizmos) {
    if playback.debug_skeleton {
        for &(a, b) in &playback.skeleton {
            gizmos.line(a, b, bevy::prelude::Color::srgb(0.8, 0.3, 1.0));
        }
    }
    let selected = bevy::prelude::Color::srgb(1.0, 0.72, 0.12);
    for &(a, b) in &playback.selected_skeleton {
        let axis = b - a;
        let length = axis.length();
        if length < 0.0001 {
            continue;
        }
        let direction = axis / length;
        let side = direction
            .cross(if direction.y.abs() < 0.9 {
                Vec3::Y
            } else {
                Vec3::X
            })
            .normalize();
        let other = direction.cross(side).normalize();
        let center = a + axis * 0.22;
        let radius = (length * 0.12).clamp(0.003, 0.04);
        let ring = [
            center + side * radius,
            center + other * radius,
            center - side * radius,
            center - other * radius,
        ];
        for i in 0..4 {
            gizmos.line(a, ring[i], selected);
            gizmos.line(ring[i], b, selected);
            gizmos.line(ring[i], ring[(i + 1) % 4], selected);
        }
    }
    for (position, label) in &playback.bone_labels {
        gizmos.text(
            bevy::math::Isometry3d::from_translation(*position),
            label,
            0.018,
            bevy::math::Vec2::ZERO,
            bevy::prelude::Color::WHITE,
        );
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
        if let Some([heel, forefoot]) = leg.sole {
            gizmos.line(heel, forefoot, cyan);
            for point in [heel, forefoot] {
                gizmos.line(point - Vec3::X * 0.012, point + Vec3::X * 0.012, cyan);
            }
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
            named: HashMap::new(),
            nodes: HashMap::new(),
            imported_springs: Vec::new(),
            joints: [
                (Bone::LeftUpperArm, make_joint(upper)),
                (Bone::LeftLowerArm, make_joint(lower)),
            ]
            .into_iter()
            .collect(),
            bind_root: None,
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

        let pose = sample(&clip, 0.0, &rig, false);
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
    world.resource_scope(|world, mut playback: bevy::prelude::Mut<Playback>| {
        collect_playback_debug(world, &mut playback);
    });
}

pub(crate) fn collect_playback_debug(world: &World, playback: &mut Playback) {
    if !playback.debug_skeleton && !playback.debug_bone_names && playback.selected_nodes.is_empty()
    {
        playback.skeleton.clear();
        playback.selected_skeleton.clear();
        playback.bone_labels.clear();
        return;
    }
    let Some(rig) = &playback.rig else {
        return;
    };
    let mut entities: std::collections::HashSet<_> =
        rig.joints.values().map(|j| j.entity).collect();
    entities.extend(rig.nodes.values().map(|joint| joint.entity));
    // Include model-specific skinned joints as well as humanoid bindings.
    // In a shared world only inspect meshes belonging to this actor.
    if let Some((root, _)) = rig.bind_root {
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            if let Some(skin) = world.get::<bevy::mesh::skinning::SkinnedMesh>(entity) {
                entities.extend(skin.joints.iter().copied());
            }
            if let Some(children) = world.get::<bevy::prelude::Children>(entity) {
                stack.extend(children.iter());
            }
        }
    } else {
        for entity in world.iter_entities() {
            if let Some(skin) = entity.get::<bevy::mesh::skinning::SkinnedMesh>() {
                entities.extend(skin.joints.iter().copied());
            }
        }
    }
    let selected_entities: HashSet<_> = playback
        .selected_nodes
        .iter()
        .filter_map(|id| rig.nodes.get(id).map(|joint| joint.entity))
        .collect();
    let mut lines = Vec::with_capacity(entities.len());
    let mut selected_lines = Vec::with_capacity(4);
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
                let line = (position(world, ancestor), position(world, entity));
                if selected_entities.contains(&ancestor) {
                    selected_lines.push(line);
                }
                lines.push(line);
                break;
            }
        }
    }
    for entity in &selected_entities {
        if !lines
            .iter()
            .any(|(start, end)| *start == position(world, *entity) && *start != *end)
        {
            let point = position(world, *entity);
            selected_lines.push((point, point + Vec3::Y * 0.015));
        }
    }
    playback.skeleton = lines;
    playback.selected_skeleton = selected_lines;
    if playback.debug_bone_names {
        let mut nodes: Vec<_> = rig.nodes.iter().collect();
        nodes.sort_by_key(|(left, _)| *left);
        playback.bone_labels = nodes
            .into_iter()
            .filter(|(id, _)| {
                playback.selected_nodes.is_empty() || playback.selected_nodes.contains(id)
            })
            .map(|(id, joint)| {
                let name = world
                    .get::<bevy::prelude::Name>(joint.entity)
                    .map(|name| name.as_str())
                    .filter(|name| name.is_ascii() && !name.is_empty())
                    .unwrap_or(id);
                (position(world, joint.entity), name.to_owned())
            })
            .collect();
    } else {
        playback.bone_labels.clear();
    }
}

#[cfg(test)]
mod append_constraint_tests {
    use super::*;

    #[test]
    fn rest_pose_invariance_and_repeated_frame_stability() {
        let mut world = World::new();
        let src = world.spawn(Transform::from_xyz(0.0, 1.0, 0.0)).id();
        let dst = world.spawn(Transform::from_xyz(0.2, 1.0, 0.0)).id();
        let schedule = CompiledAppendSchedule::compile(vec![CompiledAppendConstraint {
            target: dst,
            source: src,
            target_rest_pos: Vec3::new(0.2, 1.0, 0.0),
            target_rest_rot: Quat::IDENTITY,
            source_rest_pos: Vec3::new(0.0, 1.0, 0.0),
            source_rest_rot: Quat::IDENTITY,
            ratio: 1.0,
            inherit_rotation: true,
            inherit_translation: true,
            local: false,
            deform_layer: 1,
            source_index: 1,
            after_physics: false,
        }]);
        assert_eq!(schedule.cycle_diagnostics, 0);
        world.spawn(schedule);

        // Rest pose stays invariant.
        evaluate_append_constraints(&mut world, None, false);
        assert_eq!(
            world.get::<Transform>(dst).unwrap().translation,
            Vec3::new(0.2, 1.0, 0.0)
        );
        assert!(
            world
                .get::<Transform>(dst)
                .unwrap()
                .rotation
                .angle_between(Quat::IDENTITY)
                < 1e-6
        );

        // Animated pose evaluates identically across repeated frames (no accumulation).
        let rot = Quat::from_rotation_x(0.6);
        *world.get_mut::<Transform>(src).unwrap() = Transform {
            translation: Vec3::new(0.0, 1.25, 0.1),
            rotation: rot,
            scale: Vec3::ONE,
        };
        for _ in 0..5 {
            evaluate_append_constraints(&mut world, None, false);
            let tf = world.get::<Transform>(dst).unwrap();
            assert!((tf.translation - Vec3::new(0.2, 1.25, 0.1)).length() < 1e-5);
            assert!(tf.rotation.angle_between(rot) < 1e-5);
        }
    }

    #[test]
    fn chained_grants_negative_and_extrapolated_ratios_and_cycles() {
        let mut world = World::new();
        let a = world.spawn(Transform::IDENTITY).id();
        let b = world.spawn(Transform::IDENTITY).id();
        let c = world.spawn(Transform::IDENTITY).id();
        let schedule = CompiledAppendSchedule::compile(vec![
            CompiledAppendConstraint {
                target: c,
                source: b,
                target_rest_pos: Vec3::ZERO,
                target_rest_rot: Quat::IDENTITY,
                source_rest_pos: Vec3::ZERO,
                source_rest_rot: Quat::IDENTITY,
                ratio: -0.5,
                inherit_rotation: true,
                inherit_translation: true,
                local: false,
                deform_layer: 1,
                source_index: 2,
                after_physics: false,
            },
            CompiledAppendConstraint {
                target: b,
                source: a,
                target_rest_pos: Vec3::ZERO,
                target_rest_rot: Quat::IDENTITY,
                source_rest_pos: Vec3::ZERO,
                source_rest_rot: Quat::IDENTITY,
                ratio: 1.5, // extrapolation > 1.0 preserved!
                inherit_rotation: true,
                inherit_translation: true,
                local: false,
                deform_layer: 1,
                source_index: 1,
                after_physics: false,
            },
        ]);
        world.spawn(schedule);

        world.get_mut::<Transform>(a).unwrap().translation = Vec3::new(1.0, 0.0, 0.0);
        world.get_mut::<Transform>(a).unwrap().rotation = Quat::from_rotation_y(0.4);
        evaluate_append_constraints(&mut world, None, false);

        assert!((world.get::<Transform>(b).unwrap().translation.x - 1.5).abs() < 1e-5);
        assert!(
            world
                .get::<Transform>(b)
                .unwrap()
                .rotation
                .angle_between(Quat::from_rotation_y(0.6))
                < 1e-4
        );
        assert!((world.get::<Transform>(c).unwrap().translation.x - (-0.75)).abs() < 1e-5);
        assert!(
            world
                .get::<Transform>(c)
                .unwrap()
                .rotation
                .angle_between(Quat::from_rotation_y(-0.3))
                < 1e-4
        );

        // Cycle detection reports diagnostics without looping.
        let x = world.spawn(Transform::IDENTITY).id();
        let y = world.spawn(Transform::IDENTITY).id();
        let cyclic = CompiledAppendSchedule::compile(vec![
            CompiledAppendConstraint {
                target: x,
                source: y,
                target_rest_pos: Vec3::ZERO,
                target_rest_rot: Quat::IDENTITY,
                source_rest_pos: Vec3::ZERO,
                source_rest_rot: Quat::IDENTITY,
                ratio: 1.0,
                inherit_rotation: true,
                inherit_translation: false,
                local: false,
                deform_layer: 0,
                source_index: 0,
                after_physics: false,
            },
            CompiledAppendConstraint {
                target: y,
                source: x,
                target_rest_pos: Vec3::ZERO,
                target_rest_rot: Quat::IDENTITY,
                source_rest_pos: Vec3::ZERO,
                source_rest_rot: Quat::IDENTITY,
                ratio: 1.0,
                inherit_rotation: true,
                inherit_translation: false,
                local: false,
                deform_layer: 0,
                source_index: 1,
                after_physics: false,
            },
        ]);
        assert!(cyclic.cycle_diagnostics >= 1);
    }
}
