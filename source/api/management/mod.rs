//! Typed requests between the management shell and the companion runtime.

use serde::{Deserialize, Serialize};

pub const REQUEST_ARGUMENT: &str = "--management-request";

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    System,
    En,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WanderMode {
    InArea,
    #[default]
    FullScreen,
    OffScreen,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LightingTechnology {
    #[default]
    Auto,
    Mtoon,
    Pbr,
    Unlit,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    #[serde(default)]
    pub lighting_technologies: Vec<LightingTechnology>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltInPlugin {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub model_extensions: Vec<String>,
    pub motion_extensions: Vec<String>,
    pub source_extensions: Vec<String>,
    pub development_motion: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterIdentity {
    pub name: String,
    pub model: String,
    pub provider: String,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Behavior {
    Idle,
    Roam,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BehaviorProfile {
    #[default]
    Interactive,
    Ambient,
    Stationary,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
pub struct WanderArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Playlist {
    pub clips: Vec<String>,
    pub weights: Vec<u16>,
}

pub const BUNDLED_IDLE: &str = "bundled:idle";
pub const BUNDLED_WALK: &str = "bundled:walk";

impl Playlist {
    pub fn bundled(id: &str) -> Self {
        Self {
            clips: vec![id.into()],
            weights: vec![1],
        }
    }
}

macro_rules! shared_settings {
    ($($key:ident: $ty:ty = $default:expr),+ $(,)?) => {
        #[derive(Clone, Deserialize, PartialEq, Serialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct SharedSettings { $(pub $key: $ty,)+ }

        impl Default for SharedSettings {
            fn default() -> Self {
                Self { $($key: $default,)+ }
            }
        }

        #[derive(Clone, Default, Deserialize, Serialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct Overrides {
            $(#[serde(skip_serializing_if = "Option::is_none")] pub $key: Option<$ty>,)+
        }

        impl Overrides {
            #[allow(dead_code, reason = "Only the runtime resolves settings; the shell shares the wire contract")]
            pub fn resolve(&self, defaults: &SharedSettings) -> SharedSettings {
                SharedSettings { $($key: self.$key.clone().unwrap_or_else(|| defaults.$key.clone()),)+ }
            }
        }
    };
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HoverBehavior {
    Stop,
    Ignore,
}

shared_settings! {
    behavior_profile: BehaviorProfile = BehaviorProfile::Interactive,
    behavior: Behavior = Behavior::Roam,
    roaming_speed: u32 = 50,
    foot_ik: bool = false,
    drag_gravity: f64 = 0.0,
    dance_lock_x: bool = false,
    dance_lock_y: bool = false,
    dance_lock_z: bool = false,
    hover_behavior: HoverBehavior = HoverBehavior::Stop,
    follow_cursor: bool = false,
    look_transition: f64 = 0.2,
    lighting_technology: LightingTechnology = LightingTechnology::Auto,
    wander_mode: WanderMode = WanderMode::FullScreen,
    idle_playlist: Playlist = Playlist::bundled(BUNDLED_IDLE),
    walk_playlist: Playlist = Playlist::bundled(BUNDLED_WALK),
    reaction_playlist: Playlist = Playlist::default(),
    gesture_playlist: Playlist = Playlist::default(),
    dance_playlist: Playlist = Playlist::default(),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSettings {
    #[serde(flatten)]
    pub shared: SharedSettings,
    pub size: u32,
    #[serde(default)]
    pub idle_clip: Option<String>,
    #[serde(default)]
    pub walk_clip: Option<String>,
    #[serde(default)]
    pub reaction_clip: Option<String>,
    #[serde(default)]
    pub gesture_clip: Option<String>,
    #[serde(default)]
    pub dance_clip: Option<String>,
    #[serde(default)]
    pub wander_area: Option<WanderArea>,
    pub roaming_width: u32,
    pub roaming_height: u32,
    pub debug_ik: bool,
    pub debug_skeleton: bool,
    pub debug_gaze: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub id: String,
    #[serde(flatten)]
    pub identity: CharacterIdentity,
    pub enabled: bool,
    pub settings: CharacterSettings,
    #[serde(default)]
    pub position_revision: u64,
    #[serde(default)]
    pub overrides: Option<Overrides>,
}

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FootPlantStatus {
    pub character_id: String,
    pub stance_detected: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DragHitArea {
    #[default]
    Silhouette,
    Bounds,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DancePlayback {
    pub character_id: String,
    pub clip: String,
    pub playing: bool,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub volume: f32,
    pub has_audio: bool,
    pub updated_unix_ms: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DanceCommand {
    Play { clip: String },
    Pause,
    Resume,
    Stop,
    Seek { seconds: f64 },
    SetVolume { volume: f32 },
    PairAudio { clip: String, audio_path: Option<String> },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renderer_status: Option<String>,
    #[serde(default)]
    pub foot_plant_statuses: Vec<FootPlantStatus>,
    pub runtime_version: String,
    pub language: Option<Language>,
    #[serde(default)]
    pub drag_hit_area: DragHitArea,
    pub providers: Vec<ModelProvider>,
    pub motion_providers: Vec<ModelProvider>,
    #[serde(default)]
    pub built_in_plugins: Vec<BuiltInPlugin>,
    pub animation_directory: Option<String>,
    pub motion_names: std::collections::BTreeMap<String, String>,
    pub companions: Vec<Character>,
    pub defaults: SharedSettings,
    #[serde(default)]
    pub pause_processes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dance: Option<DancePlayback>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    Snapshot,
    Shutdown,
    SetLanguage {
        language: Language,
    },
    SetDragHitArea {
        mode: DragHitArea,
    },
    SetPauseProcesses {
        processes: Vec<String>,
    },
    SetPaused {
        paused: bool,
    },
    Save {
        identity: CharacterIdentity,
        id: Option<String>,
    },
    SetDefaults {
        defaults: SharedSettings,
    },
    Update {
        id: String,
        enabled: Option<bool>,
        settings: Option<CharacterSettings>,
        overrides: Option<Overrides>,
    },
    SetFollowCursor {
        id: String,
        follow: bool,
    },
    ResetPosition {
        id: String,
    },
    Remove {
        id: String,
    },
    DanceControl {
        character_id: String,
        command: DanceCommand,
    },
}
