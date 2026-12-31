//! Transport-independent live diagnostics contract.

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

pub const VERSION: u32 = 1;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub id: String,
    pub target: Option<String>,
    pub lease: Option<String>,
    pub op: String,
    pub args: Value,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Response {
    Success {
        version: u32,
        id: String,
        ok: bool,
        result: Value,
    },
    Failure {
        version: u32,
        id: Option<String>,
        ok: bool,
        error: Fault,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Code {
    InvalidRequest,
    UnsupportedVersion,
    UnknownOperation,
    UnsupportedCapability,
    Unavailable,
    NotFound,
    ControlDisabled,
    LeaseConflict,
    LeaseExpired,
    InvalidState,
    Busy,
    Timeout,
    CaptureFailed,
    ArtifactExpired,
    QuotaExceeded,
    InternalError,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct Fault {
    pub code: Code,
    pub message: String,
    pub details: Value,
}

impl Fault {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: Value::Null,
        }
    }
}

pub type Result<T> = std::result::Result<T, Fault>;

pub fn respond(id: Option<String>, result: Result<Value>) -> Response {
    match (id, result) {
        (Some(id), Ok(result)) => Response::Success {
            version: VERSION,
            id,
            ok: true,
            result,
        },
        (id, Err(error)) => Response::Failure {
            version: VERSION,
            id,
            ok: false,
            error,
        },
        (id, Ok(_)) => respond(
            id,
            Err(Fault::new(Code::InternalError, "Missing response ID")),
        ),
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Empty {}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharacterArg {
    pub character_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub captured_at_unix_ms: u64,
    pub monotonic_ns: String,
    pub simulation_tick: Option<u64>,
    pub renderer_update: Option<u64>,
    pub submission: Option<u64>,
    pub presented_frame: Option<u64>,
    pub presentation_time: Option<PresentationTime>,
    pub output_id: Option<String>,
    pub window_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_timing: Option<WindowTiming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_monotonic_ns: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WindowTiming {
    pub compositor_published_unix_ms: Option<u64>,
    pub bridge_received_unix_ms: Option<u64>,
    pub renderer_accepted_monotonic_ns: Option<String>,
    pub renderer_consumed_monotonic_ns: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresentationTime {
    pub clock_id: u32,
    pub seconds: u64,
    pub nanoseconds: u32,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Space {
    DesktopLogicalPx,
    MonitorLogicalPx,
    MonitorPhysicalPx,
    World,
    ModelLocal,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub space: Space,
    pub value: [f64; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: String,
    pub pid: u32,
    pub mode: String,
    pub platform: String,
    pub runtime_version: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Instances {
    pub instances: Vec<Instance>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSummary {
    pub id: String,
    pub name: String,
    pub rig_ready: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Characters {
    pub sample: Sample,
    pub characters: Vec<CharacterSummary>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CharacterState {
    pub sample: Sample,
    pub visible: bool,
    pub position: Option<Point>,
    pub applied_override_keys: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnimationState {
    pub sample: Sample,
    pub clip_id: Option<String>,
    pub time_seconds: Option<f32>,
    pub duration_seconds: Option<f32>,
    pub playing: bool,
    pub source: String,
    pub support_pose: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BehaviorState {
    pub sample: Sample,
    pub behavior: String,
    pub dragging: bool,
    pub source: String,
    pub support_state: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct IkState {
    pub sample: Sample,
    pub foot_ik_enabled: bool,
    pub weight: f32,
    pub stance_detected: Option<bool>,
    pub max_foot_error_meters: Option<f32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentState {
    pub sample: Sample,
    pub state: String,
    pub window_id: Option<String>,
    pub offset: Option<Point>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OcclusionMode {
    #[default]
    Unknown,
    Unmasked,
    SurfaceMask,
    DepthPanes,
    Hidden,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OcclusionState {
    pub sample: Sample,
    pub mode: OcclusionMode,
    pub attachment_window_id: Option<String>,
    pub occluder_window_ids: Option<Vec<String>>,
    pub rectangles: Vec<Rect>,
    pub foreground_fraction: Option<f32>,
    pub attachment_depth_world: Option<f32>,
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BoneSummary {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct RigState {
    pub sample: Sample,
    pub ready: bool,
    pub bones: Vec<BoneSummary>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneArg {
    pub character_id: String,
    pub bone_id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Vector3 {
    pub space: Space,
    pub value: [f32; 3],
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BoneState {
    pub sample: Sample,
    pub model_position: Option<Vector3>,
    pub world_position: Vector3,
    pub parent_local_rotation_xyzw: [f32; 4],
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsState {
    pub sample: Sample,
    pub velocity: Option<Vector3>,
    pub ragdoll_phase: Option<String>,
    pub ragdoll_weight: f32,
    pub spring_group_count: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    pub space: Space,
    pub value: [f64; 4],
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    pub id: String,
    pub logical_bounds: Rect,
    pub physical_size_px: [u32; 2],
    pub scale: f64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: String,
    pub output_id: Option<String>,
    pub bounds: Rect,
    pub visible: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct DesktopState {
    pub sample: Sample,
    pub outputs: Vec<Output>,
    pub windows: Vec<Window>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceState {
    pub sample: Sample,
    pub last_update_ms: Option<f64>,
    pub last_submit_ms: Option<f64>,
    pub presented_frames: Option<u64>,
    pub discarded_submissions: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    SimulationTick,
    RendererUpdate,
    Submitted,
    Presented,
    Discarded,
    WindowRevision,
    RuntimeError,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StreamArgs {
    pub events: Vec<Event>,
    pub capacity: usize,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamOpened {
    pub stream_id: String,
    pub next_after: u64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StreamRead {
    pub stream_id: String,
    pub after: Option<u64>,
    pub limit: usize,
    pub wait_ms: u64,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StreamId {
    pub stream_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventRecord {
    pub sequence: u64,
    pub sample: Sample,
    pub event: Event,
    pub duration_ms: Option<f64>,
    pub error_sequence: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamResult {
    pub records: Vec<EventRecord>,
    pub next_after: u64,
    pub dropped: u64,
    pub closed: bool,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct StreamClosed {
    pub closed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Domain {
    Client,
    Renderer,
    Compositor,
    TestHost,
    Artifact,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub name: String,
    pub domain: Domain,
    pub access: String,
    pub input_schema: Value,
    pub output_schema: Value,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub controls_enabled: bool,
    #[serde(default)]
    pub capture_sources: Vec<CaptureSource>,
    pub operations: Vec<Operation>,
}

pub fn parse<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value)
        .map_err(|error| Fault::new(Code::InvalidRequest, error.to_string()))
}

pub fn value<T: Serialize>(value: T) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| Fault::new(Code::InternalError, error.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CaptureSource {
    RendererOutput,
    CompositorOutput,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureArgs {
    pub source: CaptureSource,
    pub output_id: Option<String>,
    pub after_submission: Option<u64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub sha256: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub source: CaptureSource,
    pub correlation: String,
    pub sample: Sample,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct CaptureResult {
    pub artifact: Artifact,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRead {
    pub artifact_id: String,
    pub offset: u64,
    pub max_bytes: u32,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactChunk {
    pub offset: u64,
    pub data_base64: String,
    pub eof: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LeaseArgs {
    pub ttl_ms: u64,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaseInfo {
    pub lease_id: String,
    pub expires_in_ms: u64,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetArgs {
    pub keys: Option<Vec<String>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    pub restored_keys: Vec<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlayArgs {
    pub character_id: String,
    pub clip_id: String,
    pub r#loop: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackArgs {
    pub character_id: String,
    pub command: PlaybackCommand,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum PlaybackCommand {
    Pause,
    Resume,
    Seek { seconds: f32 },
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub sample: Sample,
    pub applied_keys: Vec<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClipSummary {
    pub id: String,
    pub label: String,
    pub duration_seconds: Option<f32>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct AnimationCatalog {
    pub sample: Sample,
    pub clips: Vec<ClipSummary>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TriggerArgs {
    pub character_id: String,
    pub behavior: BehaviorCommand,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum BehaviorCommand {
    Idle,
    Walk,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InteractionArgs {
    pub character_id: String,
    pub kind: InteractionKind,
    pub point: Point,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum InteractionKind {
    MovePointer,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorsArgs {
    pub after: Option<u64>,
    pub limit: usize,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeError {
    pub sequence: u64,
    pub at_unix_ms: u64,
    pub subsystem: String,
    pub code: String,
    pub message: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ErrorsResult {
    pub sample: Sample,
    pub entries: Vec<RuntimeError>,
    pub next_after: u64,
    pub truncated: bool,
}

macro_rules! operations {
    ($( $variant:ident, $name:literal, $domain:ident, $input:ty => $output:ty $(, $access:literal)?; )*) => {
        pub enum Call { $( $variant($input), )* }

        impl Call {
            pub fn access(&self) -> &'static str {
                match self {
                    $( Self::$variant(_) => operations!(@access $($access)?), )*
                }
            }
            pub fn access_for(name: &str) -> Option<&'static str> {
                match name {
                    $( $name => Some(operations!(@access $($access)?)), )*
                    _ => None,
                }
            }
            pub fn decode(name: &str, args: Value) -> Result<Self> {
                match name {
                    $( $name => parse(args).map(Self::$variant), )*
                    _ => Err(Fault::new(Code::UnknownOperation, format!("Unknown operation: {name}"))),
                }
            }
        }

        pub fn registry() -> Vec<Operation> {
            vec![$(
                Operation {
                    name: $name.into(),
                    domain: Domain::$domain,
                    access: operations!(@access $($access)?).into(),
                    input_schema: serde_json::to_value(schema_for!($input)).expect("schema serializes"),
                    output_schema: serde_json::to_value(schema_for!($output)).expect("schema serializes"),
                },
            )*]
        }
    };
    (@access $access:literal) => { $access };
    (@access) => { "read" };
}

operations! {
    ListInstances, "instance.list", Client, Empty => Instances;
    Capabilities, "instance.capabilities", Client, Empty => Capabilities;
    ListCharacters, "character.list", Renderer, Empty => Characters;
    Character, "character.inspect", Renderer, CharacterArg => CharacterState;
    Animation, "animation.inspect", Renderer, CharacterArg => AnimationState;
    AnimationList, "animation.list", Renderer, CharacterArg => AnimationCatalog;
    Play, "animation.play", Renderer, PlayArgs => Applied, "control";
    Trigger, "behavior.trigger", Renderer, TriggerArgs => Applied, "control";
    Interaction, "interaction.simulate", Renderer, InteractionArgs => Applied, "control";
    Errors, "errors.list", Renderer, ErrorsArgs => ErrorsResult;
    Playback, "animation.playback", Renderer, PlaybackArgs => Applied, "control";
    Acquire, "lease.acquire", Renderer, LeaseArgs => LeaseInfo, "lease";
    Renew, "lease.renew", Renderer, LeaseArgs => LeaseInfo, "lease";
    Release, "lease.release", Renderer, Empty => Restored, "lease";
    Reset, "override.reset", Renderer, ResetArgs => Restored, "control";
    Behavior, "behavior.inspect", Renderer, CharacterArg => BehaviorState;
    Ik, "ik.inspect", Renderer, CharacterArg => IkState;
    Attachment, "attachment.inspect", Renderer, CharacterArg => AttachmentState;
    Occlusion, "occlusion.inspect", Renderer, CharacterArg => OcclusionState;
    Rig, "rig.inspect", Renderer, CharacterArg => RigState;
    Bone, "bone.inspect", Renderer, BoneArg => BoneState;
    Physics, "physics.inspect", Renderer, CharacterArg => PhysicsState;
    Desktop, "desktop.inspect", Renderer, Empty => DesktopState;
    Performance, "performance.inspect", Renderer, Empty => PerformanceState;
    Capture, "evidence.capture", Renderer, CaptureArgs => CaptureResult;
    ReadArtifact, "artifact.read", Artifact, ArtifactRead => ArtifactChunk;
    OpenStream, "telemetry.open", Renderer, StreamArgs => StreamOpened;
    ReadStream, "telemetry.read", Renderer, StreamRead => StreamResult;
    CloseStream, "telemetry.close", Renderer, StreamId => StreamClosed;
}
