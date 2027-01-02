//! Feature-gated Rapier3D rigid-body backend for A5.3 qualification.
//!
//! Enabled solely via `--features rapier-pilot`. Supports PMX modes 0/1/2,
//! Sphere/Box/Capsule shapes, symmetric 16-bit collision group exclusion masks,
//! and portable `IslandCheckpoint` capture/restore.

use crate::graph::{GraphBodyMode, IslandId};
use crate::rigid::{IslandCheckpoint, RigidBodyCheckpoint};
use glam::{Quat, Vec3};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub enum RapierShape {
    Sphere { radius: f32 },
    Box { half_extents: [f32; 3] },
    Capsule { radius: f32, height: f32 },
}

#[derive(Clone, Debug)]
pub struct RapierBodySpec {
    pub source_index: u32,
    pub mode: GraphBodyMode,
    pub group: u32,
    pub non_collision_mask: u32,
    pub shape: RapierShape,
    pub position: Vec3,
    pub rotation: Quat,
    pub mass: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub restitution: f32,
    pub friction: f32,
}

/// Self-contained Rapier3D world for one connected physics island.
pub struct RapierIslandSolver {
    island: IslandId,
    tick: u64,
    gravity: Vector,
    pipeline: PhysicsPipeline,
    island_manager: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
    handles: BTreeMap<u32, RigidBodyHandle>,
}

impl RapierIslandSolver {
    pub fn new(island: IslandId, specs: &[RapierBodySpec], gravity: Vec3) -> Self {
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut handles = BTreeMap::new();

        for spec in specs {
            let builder = match spec.mode {
                GraphBodyMode::FollowBone => RigidBodyBuilder::kinematic_position_based(),
                GraphBodyMode::Physics | GraphBodyMode::PhysicsWithBonePosition => {
                    RigidBodyBuilder::dynamic()
                        .additional_mass(spec.mass.max(1.0e-4))
                        .linear_damping(spec.linear_damping.max(0.0))
                        .angular_damping(spec.angular_damping.max(0.0))
                }
            }
            .pose(Pose::from_parts(spec.position, spec.rotation));
            let handle = bodies.insert(builder.build());

            let shape_builder = match spec.shape {
                RapierShape::Sphere { radius } => ColliderBuilder::ball(radius.max(1.0e-4)),
                RapierShape::Box { half_extents } => ColliderBuilder::cuboid(
                    half_extents[0].max(1.0e-4),
                    half_extents[1].max(1.0e-4),
                    half_extents[2].max(1.0e-4),
                ),
                RapierShape::Capsule { radius, height } => {
                    ColliderBuilder::capsule_y((height * 0.5).max(1.0e-4), radius.max(1.0e-4))
                }
            };
            let membership = if spec.group < 16 {
                Group::from_bits_truncate(1u32 << spec.group)
            } else {
                Group::NONE
            };
            let filter_bits = (!spec.non_collision_mask) & 0xFFFF;
            let filter = Group::from_bits_truncate(filter_bits);
            let collider = shape_builder
                .collision_groups(InteractionGroups::new(
                    membership,
                    filter,
                    InteractionTestMode::And,
                ))
                .restitution(spec.restitution.max(0.0))
                .friction(spec.friction.max(0.0))
                .build();
            colliders.insert_with_parent(collider, handle, &mut bodies);
            handles.insert(spec.source_index, handle);
        }

        Self {
            island,
            tick: 0,
            gravity,
            pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            bodies,
            colliders,
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::new(),
            ccd_solver: CCDSolver::new(),
            handles,
        }
    }

    /// Updates a mode-0 kinematic anchor's next target pose (preserves velocity).
    pub fn set_kinematic_target(&mut self, source_index: u32, position: Vec3, rotation: Quat) {
        if let Some(&handle) = self.handles.get(&source_index)
            && let Some(body) = self.bodies.get_mut(handle)
            && body.is_kinematic()
        {
            body.set_next_kinematic_position(Pose::from_parts(position, rotation));
        }
    }

    /// Advances the island by exactly one fixed simulation tick.
    pub fn step(&mut self, fixed_dt: f32) {
        let params = IntegrationParameters {
            dt: fixed_dt.max(1.0e-5),
            ..Default::default()
        };
        self.pipeline.step(
            self.gravity,
            &params,
            &mut self.island_manager,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.soft_bodies,
            &mut self.ccd_solver,
            &(),
            &(),
        );
        self.tick = self.tick.saturating_add(1);
    }

    pub fn body_pose(&self, source_index: u32) -> Option<(Vec3, Quat)> {
        let handle = self.handles.get(&source_index)?;
        let body = self.bodies.get(*handle)?;
        Some((body.translation(), *body.rotation()))
    }

    pub fn capture_checkpoint(&self) -> IslandCheckpoint {
        let bodies = self
            .handles
            .iter()
            .filter_map(|(&source_index, &handle)| {
                let b = self.bodies.get(handle)?;
                Some(RigidBodyCheckpoint {
                    source_index,
                    position: b.translation(),
                    rotation: *b.rotation(),
                    linear_velocity: b.linvel(),
                    angular_velocity: b.angvel(),
                })
            })
            .collect();
        IslandCheckpoint {
            island: self.island,
            tick: self.tick,
            bodies,
        }
    }

    pub fn restore_checkpoint(&mut self, checkpoint: &IslandCheckpoint) {
        self.tick = checkpoint.tick;
        for entry in &checkpoint.bodies {
            if let Some(&handle) = self.handles.get(&entry.source_index)
                && let Some(body) = self.bodies.get_mut(handle)
            {
                body.set_position(Pose::from_parts(entry.position, entry.rotation), true);
                body.set_linvel(entry.linear_velocity, true);
                body.set_angvel(entry.angular_velocity, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(source_index: u32, mode: GraphBodyMode, pos: Vec3) -> RapierBodySpec {
        RapierBodySpec {
            source_index,
            mode,
            group: 0,
            non_collision_mask: 0,
            shape: RapierShape::Sphere { radius: 0.1 },
            position: pos,
            rotation: Quat::IDENTITY,
            mass: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            restitution: 0.0,
            friction: 0.5,
        }
    }

    #[test]
    fn rapier_mode0_follows_target_and_mode1_falls_with_checkpoint_parity() {
        let specs = vec![
            spec(0, GraphBodyMode::FollowBone, Vec3::new(0.0, 2.0, 0.0)),
            spec(1, GraphBodyMode::Physics, Vec3::new(1.0, 2.0, 0.0)),
        ];
        let mut solver = RapierIslandSolver::new(IslandId(0), &specs, Vec3::new(0.0, -9.81, 0.0));
        solver.set_kinematic_target(0, Vec3::new(0.5, 2.0, 0.0), Quat::IDENTITY);
        for _ in 0..10 {
            solver.step(1.0 / 60.0);
        }
        let cp = solver.capture_checkpoint();
        let (kpos, _) = solver.body_pose(0).unwrap();
        let (dpos, _) = solver.body_pose(1).unwrap();
        assert!((kpos.x - 0.5).abs() < 1.0e-3);
        assert!(dpos.y < 1.9);

        for _ in 0..10 {
            solver.step(1.0 / 60.0);
        }
        let (after_advance, _) = solver.body_pose(1).unwrap();

        solver.restore_checkpoint(&cp);
        for _ in 0..10 {
            solver.step(1.0 / 60.0);
        }
        let (after_replay, _) = solver.body_pose(1).unwrap();
        assert!((after_advance - after_replay).length() < 1.0e-4);
    }
}
