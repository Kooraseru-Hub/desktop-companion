//! Headless fixed-step CPU physics core for Desktop Companion.
//!
//! Deliberately independent of Bevy, wgpu, Wayland, KWin and Qt so simulation
//! invariants, swept contacts and read-only validation can run in isolation.

pub mod clock;
pub mod garment;
pub mod graph;
pub mod rigid;
#[cfg(feature = "rapier-pilot")]
pub mod rigid_rapier;
pub mod scene;
pub mod springs;
pub mod validation;

pub use clock::{FixedStepClock, StepEvent, StepOutcome};
pub use garment::{
    DistanceConstraint, GarmentMetrics, GarmentParticle, GarmentPilotPolicy, GarmentTopologyError,
    step_garment_xpbd, validate_garment_topology,
};
pub use graph::{
    GraphBodyInput, GraphBodyMode, GraphDiagnostic, GraphJointInput, IslandId, PhysicsIsland,
    PhysicsModelGraph,
};
pub use rigid::{
    CheckpointStore, IslandBackend, IslandCheckpoint, IslandFallbackReason, IslandSelection,
    RigidBodyCheckpoint, RigidPilotPolicy, can_collide, select_island_backend,
};
pub use scene::{
    ActorId, ColliderCapsule, SpringChainState, SpringNodeInput, SpringParams, SweptContact,
};
pub use springs::{closest_segment_distance, step_spring_tail, swept_capsule_crossing};
pub use validation::{ContactReport, ValidationReport, validate_scene};
