//! Host-facing live skeletal evaluation. Providers own their execution backend.
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct RigNode {
    pub parent: i32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

#[derive(Serialize, Deserialize)]
pub struct RigBone {
    /// Canonical humanoid names, using VRM 1 thumb metacarpal/proximal semantics.
    pub bone: String,
    pub node: usize,
}

#[derive(Serialize, Deserialize)]
pub struct MotionRig {
    pub nodes: Vec<RigNode>,
    pub bones: Vec<RigBone>,
    /// Upper arm, forearm, upper leg, lower leg twist retention.
    pub twist: [f32; 4],
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PoseJoint {
    pub bone: String,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
}

#[derive(Clone, Copy, Serialize)]
pub struct MotionSample {
    pub idle_time: f32,
    pub walk_time: f32,
    pub blend: f32,
    pub direction: f32,
    pub foot_ik: bool,
}

pub trait MotionEvaluator: Send + Sync {
    /// Returns a directional blended pose. Facing is included; the host applies
    /// desktop translation and subsequent constraints, not another heading turn.
    fn sample(&self, request: MotionSample) -> Result<Vec<PoseJoint>>;
    fn walk_duration(&self) -> f32;
}
