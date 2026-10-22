//! Host-facing live skeletal evaluation. Providers own their execution backend.
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Original local transform and parent index; -1 denotes a root and other indices reference nodes.
#[derive(Serialize, Deserialize)]
pub struct RigNode {
    pub parent: i32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

/// Canonical humanoid-bone binding to one node in the original rig.
#[derive(Serialize, Deserialize)]
pub struct RigBone {
    /// Canonical humanoid names, using VRM 1 thumb metacarpal/proximal semantics.
    pub bone: String,
    pub node: usize,
}

/// Original hierarchy and humanoid bindings supplied to a motion provider for model binding.
#[derive(Serialize, Deserialize)]
pub struct MotionRig {
    pub nodes: Vec<RigNode>,
    pub bones: Vec<RigBone>,
    /// Upper arm, forearm, upper leg, lower leg twist retention.
    pub twist: [f32; 4],
}

/// Provider-produced bone-local translation and xyzw rotation for one canonical humanoid joint.
#[derive(Serialize, Deserialize, Debug)]
pub struct PoseJoint {
    pub bone: String,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
}

/// Host-owned timing and directional blend request; times are seconds and blend is normalized.
#[derive(Clone, Copy, Serialize)]
pub struct MotionSample {
    pub idle_time: f32,
    pub walk_time: f32,
    pub blend: f32,
    pub direction: f32,
    pub foot_ik: bool,
}

/// Provider-owned live evaluator, independent of the application renderer and desktop host.
pub trait MotionEvaluator: Send + Sync {
    /// Returns a directional blended pose. Facing is included; the host applies
    /// desktop translation and subsequent constraints, not another heading turn.
    fn sample(&self, request: MotionSample) -> Result<Vec<PoseJoint>>;
    /// Returns the walking period in seconds used by the host-owned phase clock.
    fn walk_duration(&self) -> f32;
}
