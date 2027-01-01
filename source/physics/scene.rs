//! Compact, engine-independent physics scene and state contracts.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Stable actor identifier inside single-actor or shared-world scenes.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct ActorId(pub String);

/// Capsule collider attached to a bone segment.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct ColliderCapsule {
    pub actor: ActorId,
    pub node: String,
    pub group: Option<String>,
    pub start: Vec3,
    pub end: Vec3,
    pub radius: f32,
    /// Labels rest/intentional/layered overlaps excluded from failure reports.
    pub allowed_overlap: bool,
}

/// Physical parameters for one secondary-motion bone segment.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub gravity_power: f32,
    pub gravity_direction: Vec3,
    pub radius: f32,
}

impl Default for SpringParams {
    fn default() -> Self {
        Self {
            stiffness: 1.0,
            damping: 0.25,
            gravity_power: 0.1,
            gravity_direction: Vec3::NEG_Y,
            radius: 0.02,
        }
    }
}

/// Kinematic sample fed into a fixed-step spring node update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringNodeInput {
    pub root: Vec3,
    pub rest_tail: Vec3,
    pub length: f32,
}

/// Persistent Verlet state for one secondary-motion bone tail.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct SpringChainState {
    pub current_tail: Vec3,
    pub previous_tail: Vec3,
}

impl SpringChainState {
    pub fn at_rest(tail: Vec3) -> Self {
        Self {
            current_tail: tail,
            previous_tail: tail,
        }
    }

    pub fn reset_velocity(&mut self) {
        self.previous_tail = self.current_tail;
    }
}

/// Result of a bounded swept contact check between two simulation ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct SweptContact {
    /// Earliest normalized fraction `t` in `[0, 1]` where contact occurred.
    pub time_of_impact: f32,
    /// Penetration depth in meters at the worst sample along the sweep.
    pub max_penetration_m: f32,
    /// Collider node involved in the contact.
    pub collider_node: String,
    /// Owning actor of the collider node.
    pub collider_actor: ActorId,
}
