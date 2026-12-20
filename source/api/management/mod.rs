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
    #[serde(alias = "ambient")]
    Interactive,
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
    /// Optional user-facing labels aligned by index with `clips`.
    pub names: Vec<String>,
}

pub const BUNDLED_IDLE: &str = "bundled:idle";
pub const BUNDLED_WALK: &str = "bundled:walk";

impl Playlist {
    pub fn bundled(id: &str) -> Self {
        Self {
            clips: vec![id.into()],
            weights: vec![1],
            names: Vec::new(),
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

            /// Return true when this character has an independent shared-settings snapshot.
            pub fn is_independent(&self) -> bool {
                false $(|| self.$key.is_some())+
            }

            /// Materialize the effective settings while preserving existing explicit values.
            pub fn materialize(&mut self, settings: &SharedSettings) {
                $(if self.$key.is_none() { self.$key = Some(settings.$key.clone()); })+
            }

            pub fn snapshot(settings: &SharedSettings) -> Self {
                Self { $($key: Some(settings.$key.clone()),)+ }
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackdropSource {
    Off,
    #[default]
    Wallpaper,
    Screen,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackdropLightingSettings {
    pub enabled: bool,
    pub source: BackdropSource,
    pub strength: f32,
    pub sample_interval_ms: u32,
}

impl Default for BackdropLightingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            source: BackdropSource::Wallpaper,
            strength: 0.45,
            sample_interval_ms: 500,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PointLightSpec {
    pub id: String,
    pub enabled: bool,
    pub label: String,
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
}

impl Default for PointLightSpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            label: "Point Light".to_owned(),
            position: [0.8, 1.2, 1.0],
            color: [1.0, 0.95, 0.9],
            intensity: 80_000.0,
            range: 6.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LightingSettings {
    pub sun_intensity: f32,
    pub sun_color: [f32; 3],
    pub sun_yaw: f32,
    pub sun_pitch: f32,
    pub ambient_strength: f32,
    pub point_lights: Vec<PointLightSpec>,
    pub backdrop: BackdropLightingSettings,
}

impl Default for LightingSettings {
    fn default() -> Self {
        Self {
            sun_intensity: 10_000.0,
            sun_color: [1.0, 1.0, 1.0],
            sun_yaw: -0.35,
            sun_pitch: -0.35,
            ambient_strength: 0.25,
            point_lights: Vec::new(),
            backdrop: BackdropLightingSettings::default(),
        }
    }
}

shared_settings! {
    size: u32 = 100,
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
    window_offset_enabled: bool = false,
    window_offset_y: f64 = 0.0,
    window_offset_z: f64 = 0.0,
    window_pane_depth: f64 = 0.0,
    lighting_technology: LightingTechnology = LightingTechnology::Auto,
    lighting_settings: LightingSettings = LightingSettings::default(),
    wander_mode: WanderMode = WanderMode::FullScreen,
    idle_playlist: Playlist = Playlist::bundled(BUNDLED_IDLE),
    walk_playlist: Playlist = Playlist::bundled(BUNDLED_WALK),
    sit_playlist: Playlist = Playlist::default(),
    lay_playlist: Playlist = Playlist::default(),
    taskbar_playlist: Playlist = Playlist::default(),
    reaction_playlist: Playlist = Playlist::default(),
    gesture_playlist: Playlist = Playlist::default(),
    dance_playlist: Playlist = Playlist::default(),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnvironmentSettings {
    pub always_on_top: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSettings {
    #[serde(flatten)]
    pub shared: SharedSettings,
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
    #[serde(default)]
    pub rig: RigSettings,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RigSettings {
    pub show_bone_names: bool,
    pub selected_node: Option<String>,
    pub selected_nodes: Option<Vec<String>>,
    pub spring_groups: Vec<SpringGroupSettings>,
    /// Absent in settings created before bone collections were introduced.
    pub bone_grouping: Option<BoneGrouping>,
    /// Exclusive user-facing organization, independent of physics membership.
    pub organization: Option<BoneOrganization>,
    /// Explicit per-bone owner for secondary motion, independent of organization.
    pub motion_owners: std::collections::BTreeMap<String, String>,
    /// Independent collision categories and allowed category relationships.
    pub collision_filter: Option<CollisionFilter>,
    /// Manual canonical target overrides; `None` explicitly means unmapped.
    pub mapping_overrides: std::collections::BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CollisionFilter {
    pub groups: Vec<BoneGroup>,
    pub collisions: Vec<BoneGroupCollision>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoneOrganization {
    pub groups: Vec<OrganizationGroup>,
    pub assignments: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizationGroup {
    pub id: String,
    pub name: String,
}

/// The default collection is implicit and contains every node of the model.
pub const DEFAULT_BONE_GROUP: &str = "default";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoneGrouping {
    pub groups: Vec<BoneGroup>,
    pub primary: std::collections::BTreeMap<String, String>,
    pub collisions: Vec<BoneGroupCollision>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoneGroup {
    pub id: String,
    pub name: String,
    pub node_ids: Vec<String>,
    /// Migrated body colliders follow mapped humanoid bones until edited.
    #[serde(default)]
    pub auto_humanoid: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoneGroupCollision {
    pub first: String,
    pub second: String,
}

impl BoneGrouping {
    pub fn collision_filter(&self) -> CollisionFilter {
        CollisionFilter { groups: self.groups.clone(), collisions: self.collisions.clone() }
    }

    /// Convert old spring groups without modifying the stored legacy settings.
    pub fn from_legacy(groups: &[SpringGroupSettings]) -> Self {
        let mut result = Self::default();
        for group in groups {
            result.groups.push(BoneGroup {
                id: group.id.clone(),
                name: group.name.clone(),
                node_ids: group.node_ids.clone(),
                auto_humanoid: false,
            });
            for node in &group.node_ids {
                result.primary.insert(node.clone(), group.id.clone());
            }
        }
        let colliding: Vec<_> = groups.iter().filter(|group| group.enabled && group.collision_enabled).collect();
        if !colliding.is_empty() {
            let mut body_id = "legacy-body".to_owned();
            while groups.iter().any(|group| group.id == body_id) {
                body_id.push('_');
            }
            result.groups.push(BoneGroup {
                id: body_id.clone(), name: "Body".into(), node_ids: Vec::new(), auto_humanoid: true,
            });
            for (index, group) in colliding.iter().enumerate() {
                result.collisions.push(BoneGroupCollision {
                    first: body_id.clone(), second: group.id.clone(),
                });
                for other in &colliding[index + 1..] {
                    result.collisions.push(BoneGroupCollision {
                        first: group.id.clone(), second: other.id.clone(),
                    });
                }
            }
        }
        result
    }

    /// Default is an implicit member of every node; other memberships overlap.
    #[cfg(test)]
    pub fn contains(&self, group: &str, node: &str) -> bool {
        group == DEFAULT_BONE_GROUP || self.groups.iter().any(|entry| {
            entry.id == group && entry.node_ids.iter().any(|id| id == node)
        })
    }

    /// Matrix entries are unordered and any enabled membership pair permits collision.
    #[cfg(test)]
    pub fn collides(&self, first: &str, second: &str) -> bool {
        first != second && self.collisions.iter().any(|pair| {
            (self.contains(&pair.first, first) && self.contains(&pair.second, second))
                || (self.contains(&pair.second, first) && self.contains(&pair.first, second))
        })
    }

    pub fn primary_group(&self, node: &str) -> &str {
        self.primary.get(node).map(String::as_str).unwrap_or(DEFAULT_BONE_GROUP)
    }
}

#[cfg(test)]
mod bone_group_tests {
    use super::*;

    #[test]
    fn overlapping_memberships_use_any_enabled_symmetric_pair() {
        let grouping = BoneGrouping {
            groups: vec![
                BoneGroup { id: "cape".into(), name: "Cape".into(), node_ids: vec!["n:1".into()], auto_humanoid: false },
                BoneGroup { id: "cloth".into(), name: "Cloth".into(), node_ids: vec!["n:1".into(), "n:2".into()], auto_humanoid: false },
                BoneGroup { id: "body".into(), name: "Body".into(), node_ids: vec!["n:3".into()], auto_humanoid: false },
            ],
            primary: [("n:1".into(), "cape".into())].into_iter().collect(),
            collisions: vec![BoneGroupCollision { first: "cloth".into(), second: "body".into() }],
        };
        assert_eq!(grouping.primary_group("n:1"), "cape");
        assert_eq!(grouping.primary_group("n:3"), DEFAULT_BONE_GROUP);
        assert!(grouping.contains(DEFAULT_BONE_GROUP, "n:1"));
        assert!(grouping.collides("n:1", "n:3"));
        assert!(grouping.collides("n:3", "n:1"));
        assert!(!grouping.collides("n:1", "n:2"));
        assert!(!grouping.collides("n:1", "n:1"));
    }

    #[test]
    fn migration_preserves_existing_membership_and_last_physics_owner() {
        let make = |id: &str, enabled: bool, nodes: &[&str]| SpringGroupSettings {
            id: id.into(), name: id.into(), node_ids: nodes.iter().map(|s| (*s).into()).collect(),
            preset_id: "standard.cape".into(), enabled, influence: 0.7, damping: 0.4,
            gravity_scale: 1.0, collision_enabled: true, collision_scale: 1.0,
        };
        let legacy = vec![make("cape", true, &["n:1", "n:2"]), make("hair", false, &["n:2", "n:3"])];
        let groups = BoneGrouping::from_legacy(&legacy);
        assert_eq!(groups.groups.len(), 3);
        assert!(groups.contains("cape", "n:2") && groups.contains("hair", "n:2"));
        assert_eq!(groups.primary_group("n:2"), "hair");
        assert_eq!(groups.primary_group("n:9"), DEFAULT_BONE_GROUP);
        let body = groups.groups.iter().find(|group| group.auto_humanoid).unwrap();
        assert!(groups.collisions.iter().any(|pair| pair.first == body.id && pair.second == "cape"));
        assert!(!groups.collisions.iter().any(|pair| pair.first == body.id && pair.second == "hair"));
        assert!(!groups.collisions.iter().any(|pair| pair.first == DEFAULT_BONE_GROUP || pair.second == DEFAULT_BONE_GROUP));
        assert_eq!(legacy[0].influence, 0.7);
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpringGroupSettings {
    pub id: String,
    pub name: String,
    pub node_ids: Vec<String>,
    pub preset_id: String,
    pub enabled: bool,
    pub influence: f32,
    pub damping: f32,
    pub gravity_scale: f32,
    #[serde(default = "default_collision_enabled")]
    pub collision_enabled: bool,
    #[serde(default = "default_collision_scale")]
    pub collision_scale: f32,
}

fn default_collision_enabled() -> bool { true }
fn default_collision_scale() -> f32 { 1.0 }

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RigNodeSnapshot {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub canonical_id: Option<String>,
    pub depth: u32,
    pub spring_default: Option<SpringParameters>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpringParameters {
    pub stiffness: f32,
    pub damping: f32,
    pub gravity_power: f32,
    pub gravity_direction: [f32; 3],
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpringPreset {
    pub id: String,
    pub name: String,
    pub stiffness: f32,
    pub damping: f32,
    pub gravity_power: f32,
    pub gravity_direction: [f32; 3],
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RigSnapshot {
    pub nodes: Vec<RigNodeSnapshot>,
    #[serde(default)]
    pub mapping_targets: Vec<String>,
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
    #[serde(default)]
    pub taskbar_placement: Option<TaskbarPlacement>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskbarPlacement {
    pub x: i32,
    pub y: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_offset: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<PanelAttachment>,
    #[serde(default)]
    pub support_edge: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelAttachment {
    pub id: String,
    pub along: f32,
}

impl TaskbarPlacement {
    pub fn surface_id(&self) -> Option<&str> {
        self.panel.as_ref().map(|panel| panel.id.as_str()).or(self.window.as_deref())
    }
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RenderMode {
    #[default]
    PerCharacter,
    SharedWorld,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DancePlayback {
    pub character_id: String,
    pub clip: String,
    #[serde(default)]
    pub assignments: std::collections::BTreeMap<String, String>,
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
    PlayAll { assignments: std::collections::BTreeMap<String, String> },
    Pause,
    Resume,
    Stop,
    Seek { seconds: f64 },
    SetVolume { volume: f32 },
    PairAudio { clip: String, audio_path: Option<String> },
}

fn default_render_scale() -> f32 {
    1.0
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
    #[serde(default)]
    pub render_mode: RenderMode,
    #[serde(default = "default_render_scale")]
    pub render_scale: f32,
    pub providers: Vec<ModelProvider>,
    pub motion_providers: Vec<ModelProvider>,
    #[serde(default)]
    pub built_in_plugins: Vec<BuiltInPlugin>,
    pub animation_directory: Option<String>,
    pub motion_names: std::collections::BTreeMap<String, String>,
    pub companions: Vec<Character>,
    pub defaults: SharedSettings,
    #[serde(default)]
    pub environment: EnvironmentSettings,
    #[serde(default)]
    pub wander_area: Option<WanderArea>,
    #[serde(default)]
    pub pause_processes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dance: Option<DancePlayback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigSnapshot>,
    #[serde(default)]
    pub spring_presets: Vec<SpringPreset>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    DanceStatus,
    Snapshot,
    RigTree {
        id: String,
    },
    Shutdown,
    SetLanguage {
        language: Language,
    },
    SetDragHitArea {
        mode: DragHitArea,
    },
    SetRenderMode {
        mode: RenderMode,
    },
    SetRenderScale {
        scale: f32,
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
    SetEnvironment {
        environment: EnvironmentSettings,
    },
    ReleaseWindow {
        id: String,
    },
    ResetDefaults,
    SyncCharacter {
        id: String,
    },
    PickWanderArea,
    SetWanderArea {
        area: WanderArea,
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
