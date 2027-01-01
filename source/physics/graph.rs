//! Immutable compiled physics model graph built once at import/preparation.
//!
//! Groups authored rigid bodies and joints into validated connected islands
//! and enforces a single simulation owner per bone channel. Never infers
//! membership from bone names, UVs or material roughness.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Deserialize, Serialize)]
pub struct IslandId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum GraphBodyMode {
    FollowBone,
    Physics,
    PhysicsWithBonePosition,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct GraphBodyInput {
    pub source_index: u32,
    pub node: Option<u32>,
    pub group: u32,
    pub non_collision_mask: u32,
    pub mode: GraphBodyMode,
    pub mass: f32,
    pub has_skin_weights: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct GraphJointInput {
    pub source_index: u32,
    pub body_a: u32,
    pub body_b: u32,
    pub linear_lower: [f32; 3],
    pub linear_upper: [f32; 3],
    pub angular_lower: [f32; 3],
    pub angular_upper: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum GraphDiagnostic {
    UnresolvedBone {
        body_source_index: u32,
    },
    SelfJoint {
        joint_source_index: u32,
    },
    OutOfRangeJointBody {
        joint_source_index: u32,
    },
    InvertedLinearLimit {
        joint_source_index: u32,
        axis: u8,
    },
    InvertedAngularLimit {
        joint_source_index: u32,
        axis: u8,
    },
    AmbiguousBoneOwner {
        node: u32,
        existing_body: u32,
        conflicting_body: u32,
    },
    ZeroMassDynamicBody {
        body_source_index: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct PhysicsIsland {
    pub id: IslandId,
    /// Indices into the authored body input slice belonging to this connected component.
    pub bodies: Vec<u32>,
    /// Indices into the authored body input slice acting as kinematic anchors (mode 0).
    pub anchor_bodies: Vec<u32>,
    /// Indices into the authored joint input slice connecting members of this island.
    pub joints: Vec<u32>,
    /// True when the island contains at least one mode-2 body.
    pub has_bone_position_aligned_body: bool,
    /// True when any dynamic body in the island is bound to a skinned node.
    pub affects_skin: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct PhysicsModelGraph {
    pub islands: Vec<PhysicsIsland>,
    /// Single owning island per dynamic bone node; conflicts are reported in `diagnostics`.
    pub bone_owners: BTreeMap<u32, IslandId>,
    /// Bodies excluded from dynamic simulation (e.g. standalone kinematic anchors).
    pub kinematic_only_bodies: Vec<u32>,
    pub diagnostics: Vec<GraphDiagnostic>,
}

impl PhysicsModelGraph {
    /// Compiles an immutable validated physics graph from authored inputs.
    pub fn compile(bodies: &[GraphBodyInput], joints: &[GraphJointInput]) -> Self {
        let mut diagnostics = Vec::new();
        if bodies.is_empty() {
            return Self::default();
        }

        let body_count = bodies.len();
        let mut is_dynamic = vec![false; body_count];
        for (idx, body) in bodies.iter().enumerate() {
            if body.node.is_none() {
                diagnostics.push(GraphDiagnostic::UnresolvedBone {
                    body_source_index: body.source_index,
                });
            }
            let dynamic = matches!(
                body.mode,
                GraphBodyMode::Physics | GraphBodyMode::PhysicsWithBonePosition
            );
            is_dynamic[idx] = dynamic;
            if dynamic && body.mass <= 0.0 {
                diagnostics.push(GraphDiagnostic::ZeroMassDynamicBody {
                    body_source_index: body.source_index,
                });
            }
        }

        // Union-find over dynamic bodies connected by valid joints.
        let mut parent: Vec<usize> = (0..body_count).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        fn union(parent: &mut [usize], a: usize, b: usize) {
            let ra = find(parent, a);
            let rb = find(parent, b);
            if ra != rb {
                let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
                parent[hi] = lo;
            }
        }

        let mut valid_joints = Vec::with_capacity(joints.len());
        for (j_idx, joint) in joints.iter().enumerate() {
            let a = joint.body_a as usize;
            let b = joint.body_b as usize;
            if a >= body_count || b >= body_count {
                diagnostics.push(GraphDiagnostic::OutOfRangeJointBody {
                    joint_source_index: joint.source_index,
                });
                continue;
            }
            if a == b {
                diagnostics.push(GraphDiagnostic::SelfJoint {
                    joint_source_index: joint.source_index,
                });
                continue;
            }
            for axis in 0..3 {
                if joint.linear_lower[axis] > joint.linear_upper[axis] {
                    diagnostics.push(GraphDiagnostic::InvertedLinearLimit {
                        joint_source_index: joint.source_index,
                        axis: axis as u8,
                    });
                }
                if joint.angular_lower[axis] > joint.angular_upper[axis] {
                    diagnostics.push(GraphDiagnostic::InvertedAngularLimit {
                        joint_source_index: joint.source_index,
                        axis: axis as u8,
                    });
                }
            }
            if is_dynamic[a] && is_dynamic[b] {
                union(&mut parent, a, b);
            }
            valid_joints.push(j_idx);
        }

        // Gather dynamic connected components keyed by their canonical root index.
        let mut island_bodies: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let mut kinematic_only_bodies = Vec::new();
        for (idx, dynamic) in is_dynamic.iter().enumerate() {
            if *dynamic {
                let root = find(&mut parent, idx);
                island_bodies.entry(root).or_default().push(idx as u32);
            } else {
                kinematic_only_bodies.push(idx as u32);
            }
        }

        let mut root_to_island: BTreeMap<usize, usize> = BTreeMap::new();
        let mut islands: Vec<PhysicsIsland> = Vec::with_capacity(island_bodies.len());
        for (island_idx, (root, members)) in island_bodies.into_iter().enumerate() {
            let has_bone_position_aligned_body = members
                .iter()
                .any(|&m| bodies[m as usize].mode == GraphBodyMode::PhysicsWithBonePosition);
            let affects_skin = members.iter().any(|&m| bodies[m as usize].has_skin_weights);
            root_to_island.insert(root, island_idx);
            islands.push(PhysicsIsland {
                id: IslandId(island_idx as u32),
                bodies: members,
                anchor_bodies: Vec::new(),
                joints: Vec::new(),
                has_bone_position_aligned_body,
                affects_skin,
            });
        }

        // Attach joints and kinematic anchors without merging separate dynamic islands
        // that merely share the same static root body (e.g. two hair chains on Head).
        let mut anchor_sets: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); islands.len()];
        for j_idx in valid_joints {
            let joint = &joints[j_idx];
            let a = joint.body_a as usize;
            let b = joint.body_b as usize;
            match (is_dynamic[a], is_dynamic[b]) {
                (true, true) => {
                    let root = find(&mut parent, a);
                    if let Some(&island_idx) = root_to_island.get(&root) {
                        islands[island_idx].joints.push(j_idx as u32);
                    }
                }
                (true, false) => {
                    let root = find(&mut parent, a);
                    if let Some(&island_idx) = root_to_island.get(&root) {
                        islands[island_idx].joints.push(j_idx as u32);
                        anchor_sets[island_idx].insert(b as u32);
                    }
                }
                (false, true) => {
                    let root = find(&mut parent, b);
                    if let Some(&island_idx) = root_to_island.get(&root) {
                        islands[island_idx].joints.push(j_idx as u32);
                        anchor_sets[island_idx].insert(a as u32);
                    }
                }
                (false, false) => {}
            }
        }
        for (island, anchors) in islands.iter_mut().zip(anchor_sets) {
            island.anchor_bodies = anchors.into_iter().collect();
        }

        // Enforce one owning island per bone channel; record ambiguous overlaps.
        let mut bone_owners: BTreeMap<u32, IslandId> = BTreeMap::new();
        let mut bone_owner_body: BTreeMap<u32, u32> = BTreeMap::new();
        for island in &islands {
            for &body_idx in &island.bodies {
                let body = &bodies[body_idx as usize];
                if let Some(node) = body.node {
                    if let Some(&existing_body) = bone_owner_body.get(&node) {
                        diagnostics.push(GraphDiagnostic::AmbiguousBoneOwner {
                            node,
                            existing_body,
                            conflicting_body: body.source_index,
                        });
                    } else {
                        bone_owner_body.insert(node, body.source_index);
                        bone_owners.insert(node, island.id);
                    }
                }
            }
        }

        Self {
            islands,
            bone_owners,
            kinematic_only_bodies,
            diagnostics,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(source_index: u32, node: Option<u32>, mode: GraphBodyMode) -> GraphBodyInput {
        GraphBodyInput {
            source_index,
            node,
            group: 0,
            non_collision_mask: 0,
            mode,
            mass: 1.0,
            has_skin_weights: node.is_some(),
        }
    }

    fn joint(source_index: u32, body_a: u32, body_b: u32) -> GraphJointInput {
        GraphJointInput {
            source_index,
            body_a,
            body_b,
            linear_lower: [0.0; 3],
            linear_upper: [0.0; 3],
            angular_lower: [-0.5; 3],
            angular_upper: [0.5; 3],
        }
    }

    #[test]
    fn zero_body_doll_produces_empty_graph_and_zero_diagnostics() {
        let graph = PhysicsModelGraph::compile(&[], &[]);
        assert!(graph.islands.is_empty());
        assert!(graph.bone_owners.is_empty());
        assert!(graph.diagnostics.is_empty());
    }

    #[test]
    fn shared_kinematic_head_keeps_two_mode2_chains_as_separate_islands() {
        let bodies = vec![
            body(0, Some(1), GraphBodyMode::FollowBone),
            body(1, Some(2), GraphBodyMode::PhysicsWithBonePosition),
            body(2, Some(3), GraphBodyMode::PhysicsWithBonePosition),
            body(3, Some(4), GraphBodyMode::PhysicsWithBonePosition),
        ];
        let joints = vec![joint(0, 0, 1), joint(1, 1, 2), joint(2, 0, 3)];
        let graph = PhysicsModelGraph::compile(&bodies, &joints);
        assert_eq!(graph.islands.len(), 2);
        assert_eq!(graph.kinematic_only_bodies, vec![0]);
        assert_eq!(graph.islands[0].bodies, vec![1, 2]);
        assert_eq!(graph.islands[0].anchor_bodies, vec![0]);
        assert!(graph.islands[0].has_bone_position_aligned_body);
        assert_eq!(graph.islands[1].bodies, vec![3]);
        assert_eq!(graph.islands[1].anchor_bodies, vec![0]);
        assert!(graph.diagnostics.is_empty());
    }

    #[test]
    fn malformed_limits_unresolved_bones_and_duplicate_owners_are_reported() {
        let bodies = vec![
            body(10, None, GraphBodyMode::Physics),
            body(11, Some(5), GraphBodyMode::Physics),
            body(12, Some(5), GraphBodyMode::PhysicsWithBonePosition),
        ];
        let mut bad_joint = joint(20, 0, 1);
        bad_joint.angular_lower[1] = 1.0;
        bad_joint.angular_upper[1] = -1.0;
        let graph = PhysicsModelGraph::compile(&bodies, &[bad_joint, joint(21, 1, 1)]);
        assert!(
            graph
                .diagnostics
                .contains(&GraphDiagnostic::UnresolvedBone {
                    body_source_index: 10
                })
        );
        assert!(
            graph
                .diagnostics
                .contains(&GraphDiagnostic::InvertedAngularLimit {
                    joint_source_index: 20,
                    axis: 1
                })
        );
        assert!(graph.diagnostics.contains(&GraphDiagnostic::SelfJoint {
            joint_source_index: 21
        }));
        assert!(
            graph
                .diagnostics
                .contains(&GraphDiagnostic::AmbiguousBoneOwner {
                    node: 5,
                    existing_body: 11,
                    conflicting_body: 12,
                })
        );
        // Only the first owning island wins the bone channel.
        assert_eq!(graph.bone_owners.len(), 1);
    }
}
