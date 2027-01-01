//! Gated authored rigid-body CPU pilot contract and per-island backend selector.
//!
//! External rigid solvers (e.g. Rapier) remain disabled by default until parity
//! against Bullet/MMD fixtures passes the A5.3 acceptance gates. Each connected
//! island is qualified independently so a single unresolved group falls back to
//! springs or authored pose without disabling the rest of the model.

use crate::graph::{GraphBodyInput, GraphBodyMode, GraphDiagnostic, IslandId, PhysicsIsland};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Explicit runtime policy controlling the experimental rigid-body pilot.
/// Defaults to disabled (`pilot_enabled = false`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct RigidPilotPolicy {
    pub pilot_enabled: bool,
    pub allow_mode2_experimental: bool,
}

/// Selected simulation backend for a single connected physics island.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum IslandBackend {
    /// Gated authored rigid-body solver (only when policy + island qualification pass).
    RigidPilot,
    /// Established conservative CPU spring solver fallback.
    SpringFallback,
    /// Keep authored animated bone transforms unchanged.
    AuthoredPoseOnly,
}

/// Reason why an island remained on a fallback backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum IslandFallbackReason {
    PilotDisabled,
    Mode2NotQualified,
    IslandHasDiagnostics,
    ZeroMassDynamicBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct IslandSelection {
    pub island: IslandId,
    pub backend: IslandBackend,
    pub reason: Option<IslandFallbackReason>,
}

/// Portable checkpoint state for one rigid body (seek and held continuation).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct RigidBodyCheckpoint {
    pub source_index: u32,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
}

/// Snapshot of an island's kinematic/dynamic bodies at an exact simulation tick.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct IslandCheckpoint {
    pub island: IslandId,
    pub tick: u64,
    pub bodies: Vec<RigidBodyCheckpoint>,
}

/// PMX symmetric collision filter check between two bodies.
/// A pair collides only when each body's `non_collision_mask` leaves the other's
/// group bit clear (`(non_collision_mask & (1 << other_group)) == 0`).
pub fn can_collide(
    group_a: u32,
    non_collision_mask_a: u32,
    group_b: u32,
    non_collision_mask_b: u32,
) -> bool {
    if group_a >= 16 || group_b >= 16 {
        return false;
    }
    let a_allows_b = (non_collision_mask_a & (1u32 << group_b)) == 0;
    let b_allows_a = (non_collision_mask_b & (1u32 << group_a)) == 0;
    a_allows_b && b_allows_a
}

/// Selects a backend independently for one connected island without discarding
/// the rest of the model when a single island fails qualification.
pub fn select_island_backend(
    policy: RigidPilotPolicy,
    island: &PhysicsIsland,
    bodies: &[GraphBodyInput],
    diagnostics: &[GraphDiagnostic],
) -> IslandSelection {
    if !policy.pilot_enabled {
        return IslandSelection {
            island: island.id,
            backend: IslandBackend::SpringFallback,
            reason: Some(IslandFallbackReason::PilotDisabled),
        };
    }

    let member_source_indices: Vec<u32> = island
        .bodies
        .iter()
        .filter_map(|&idx| bodies.get(idx as usize).map(|b| b.source_index))
        .collect();
    let has_island_diagnostic = diagnostics.iter().any(|diag| match diag {
        GraphDiagnostic::UnresolvedBone { body_source_index }
        | GraphDiagnostic::ZeroMassDynamicBody { body_source_index } => {
            member_source_indices.contains(body_source_index)
        }
        GraphDiagnostic::AmbiguousBoneOwner {
            existing_body,
            conflicting_body,
            ..
        } => {
            member_source_indices.contains(existing_body)
                || member_source_indices.contains(conflicting_body)
        }
        GraphDiagnostic::SelfJoint { .. }
        | GraphDiagnostic::OutOfRangeJointBody { .. }
        | GraphDiagnostic::InvertedLinearLimit { .. }
        | GraphDiagnostic::InvertedAngularLimit { .. } => false,
    });
    if has_island_diagnostic {
        return IslandSelection {
            island: island.id,
            backend: IslandBackend::SpringFallback,
            reason: Some(IslandFallbackReason::IslandHasDiagnostics),
        };
    }

    let has_zero_mass = island.bodies.iter().any(|&idx| {
        bodies.get(idx as usize).is_some_and(|b| {
            matches!(
                b.mode,
                GraphBodyMode::Physics | GraphBodyMode::PhysicsWithBonePosition
            ) && b.mass <= 0.0
        })
    });
    if has_zero_mass {
        return IslandSelection {
            island: island.id,
            backend: IslandBackend::AuthoredPoseOnly,
            reason: Some(IslandFallbackReason::ZeroMassDynamicBody),
        };
    }

    if island.has_bone_position_aligned_body && !policy.allow_mode2_experimental {
        return IslandSelection {
            island: island.id,
            backend: IslandBackend::SpringFallback,
            reason: Some(IslandFallbackReason::Mode2NotQualified),
        };
    }

    IslandSelection {
        island: island.id,
        backend: IslandBackend::RigidPilot,
        reason: None,
    }
}

/// In-memory checkpoint store indexed by island for seek and held continuation.
#[derive(Clone, Debug, Default)]
pub struct CheckpointStore {
    latest: BTreeMap<IslandId, IslandCheckpoint>,
}

impl CheckpointStore {
    pub fn record(&mut self, checkpoint: IslandCheckpoint) {
        self.latest.insert(checkpoint.island, checkpoint);
    }

    pub fn get(&self, island: IslandId) -> Option<&IslandCheckpoint> {
        self.latest.get(&island)
    }

    pub fn clear(&mut self) {
        self.latest.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{GraphJointInput, PhysicsModelGraph};

    fn sample_body(
        source_index: u32,
        node: Option<u32>,
        mode: GraphBodyMode,
        mass: f32,
    ) -> GraphBodyInput {
        GraphBodyInput {
            source_index,
            node,
            group: 1,
            non_collision_mask: 0,
            mode,
            mass,
            has_skin_weights: node.is_some(),
        }
    }

    #[test]
    fn collision_filter_uses_pmx_exclusion_bits_symmetrically() {
        assert!(can_collide(0, 0, 1, 0));
        // Body A excludes group 1.
        assert!(!can_collide(0, 1 << 1, 1, 0));
        // Body B excludes group 0.
        assert!(!can_collide(0, 0, 1, 1 << 0));
        // Out-of-range group is rejected.
        assert!(!can_collide(16, 0, 1, 0));
    }

    #[test]
    fn pilot_is_disabled_by_default_and_isolates_unqualified_islands() {
        let bodies = vec![
            sample_body(0, Some(1), GraphBodyMode::FollowBone, 0.0),
            sample_body(1, Some(2), GraphBodyMode::Physics, 1.0),
            sample_body(2, Some(3), GraphBodyMode::PhysicsWithBonePosition, 1.0),
        ];
        let joints = vec![
            GraphJointInput {
                source_index: 0,
                body_a: 0,
                body_b: 1,
                linear_lower: [0.0; 3],
                linear_upper: [0.0; 3],
                angular_lower: [-0.2; 3],
                angular_upper: [0.2; 3],
            },
            GraphJointInput {
                source_index: 1,
                body_a: 0,
                body_b: 2,
                linear_lower: [0.0; 3],
                linear_upper: [0.0; 3],
                angular_lower: [-0.2; 3],
                angular_upper: [0.2; 3],
            },
        ];
        let graph = PhysicsModelGraph::compile(&bodies, &joints);
        assert_eq!(graph.islands.len(), 2);

        // Default policy keeps both islands on SpringFallback.
        let default_policy = RigidPilotPolicy::default();
        for island in &graph.islands {
            let sel = select_island_backend(default_policy, island, &bodies, &graph.diagnostics);
            assert_eq!(sel.backend, IslandBackend::SpringFallback);
            assert_eq!(sel.reason, Some(IslandFallbackReason::PilotDisabled));
        }

        // Enabling pilot without mode-2 qualification promotes only the mode-1 island.
        let mode1_only = RigidPilotPolicy {
            pilot_enabled: true,
            allow_mode2_experimental: false,
        };
        let s0 = select_island_backend(mode1_only, &graph.islands[0], &bodies, &graph.diagnostics);
        let s1 = select_island_backend(mode1_only, &graph.islands[1], &bodies, &graph.diagnostics);
        assert_eq!(s0.backend, IslandBackend::RigidPilot);
        assert_eq!(s1.backend, IslandBackend::SpringFallback);
        assert_eq!(s1.reason, Some(IslandFallbackReason::Mode2NotQualified));
    }

    #[test]
    fn checkpoint_store_round_trips_exact_state() {
        let mut store = CheckpointStore::default();
        let cp = IslandCheckpoint {
            island: IslandId(0),
            tick: 42,
            bodies: vec![RigidBodyCheckpoint {
                source_index: 1,
                position: Vec3::new(0.1, 1.2, -0.3),
                rotation: Quat::IDENTITY,
                linear_velocity: Vec3::new(0.0, -0.5, 0.2),
                angular_velocity: Vec3::ZERO,
            }],
        };
        store.record(cp.clone());
        assert_eq!(store.get(IslandId(0)), Some(&cp));
        store.clear();
        assert_eq!(store.get(IslandId(0)), None);
    }
}
