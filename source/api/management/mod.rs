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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScaleMode {
    #[default]
    FitToHeight,
    ModelScale,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterScale {
    pub mode: ScaleMode,
    pub percent: u32,
}

macro_rules! shared_settings {
    ($($key:ident: $ty:ty = $default:expr),+ $(,)?) => {
        #[derive(Clone, Deserialize, PartialEq, Serialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct SharedSettings {
            pub size: u32,
            pub scale_mode: ScaleMode,
            $(pub $key: $ty,)+
        }

        impl Default for SharedSettings {
            fn default() -> Self {
                Self { size: 100, scale_mode: ScaleMode::default(), $($key: $default,)+ }
            }
        }

        #[derive(Clone, Default, Deserialize, Serialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct Overrides {
            // Legacy size overrides migrate out of the behavior settings.
            #[serde(skip_serializing_if = "Option::is_none")]
            pub size: Option<u32>,
            $(#[serde(skip_serializing_if = "Option::is_none")] pub $key: Option<$ty>,)+
        }

        impl Overrides {
            #[allow(dead_code, reason = "Only the runtime resolves settings; the shell shares the wire contract")]
            pub fn resolve(&self, defaults: &SharedSettings) -> SharedSettings {
                SharedSettings {
                    size: self.size.unwrap_or(defaults.size),
                    scale_mode: defaults.scale_mode,
                    $($key: self.$key.clone().unwrap_or_else(|| defaults.$key.clone()),)+
                }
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
                Self { size: None, $($key: Some(settings.$key.clone()),)+ }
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BoneAssignmentPolicy {
    #[default]
    Auto,
    Control,
    Deform,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BoneRuleAction {
    #[default]
    AssignGroup,
    Follow,
    MapTo,
    ExcludeAssignment,
}

/// Composable user-defined bone assignment rule.
/// Priority resolves independently within each `BoneRuleAction` category.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BoneAssignmentRule {
    pub id: String,
    pub enabled: bool,
    pub pattern: String,
    pub action: BoneRuleAction,
    pub target: String,
    pub priority: i32,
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
    window_offset_enabled: bool = false,
    window_offset_y: f64 = 0.0,
    window_offset_z: f64 = 0.0,
    window_pane_depth: f64 = 0.0,
    lighting_technology: LightingTechnology = LightingTechnology::Auto,
    lighting_settings: LightingSettings = LightingSettings::default(),
    wander_mode: WanderMode = WanderMode::FullScreen,
    bone_assignment_policy: BoneAssignmentPolicy = BoneAssignmentPolicy::Auto,
    bone_assignment_rules: Vec<BoneAssignmentRule> = Vec::new(),
    idle_playlist: Playlist = Playlist::bundled(BUNDLED_IDLE),
    walk_playlist: Playlist = Playlist::bundled(BUNDLED_WALK),
    sit_playlist: Playlist = Playlist::default(),
    lay_playlist: Playlist = Playlist::default(),
    taskbar_playlist: Playlist = Playlist::default(),
    reaction_playlist: Playlist = Playlist::default(),
    gesture_playlist: Playlist = Playlist::default(),
    dance_playlist: Playlist = Playlist::default(),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraProjection {
    Orthographic,
    #[default]
    Perspective,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraDimensionMode {
    #[default]
    Fit,
    Stretch,
    Crop,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CameraAspect {
    pub width: u32,
    pub height: u32,
}

impl CameraAspect {
    pub(crate) fn extent(self) -> Option<(u32, u32)> {
        ((1..=8192).contains(&self.width) && (1..=8192).contains(&self.height))
            .then_some((self.width, self.height))
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EmoteCameraSettings {
    pub dimension_mode: CameraDimensionMode,
    pub aspect_override: Option<CameraAspect>,
    pub projection: Option<CameraProjection>,
    pub fov_deg: Option<f32>,
    pub view_height: Option<f32>,
    pub distance_scale: Option<f32>,
}

impl EmoteCameraSettings {
    pub(crate) fn from_legacy(framing: CameraFraming, fov_deg: f32, scale: f32) -> Self {
        if framing == CameraFraming::Manual {
            Self {
                fov_deg: Some(fov_deg),
                distance_scale: Some(scale),
                ..Self::default()
            }
        } else {
            Self::default()
        }
    }
}

fn deserialize_camera_settings<'de, D>(
    deserializer: D,
) -> Result<Option<EmoteCameraSettings>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    struct StoredCameraSettings {
        mode: Option<String>,
        #[serde(flatten)]
        settings: EmoteCameraSettings,
    }

    Ok(
        Option::<StoredCameraSettings>::deserialize(deserializer)?.map(|stored| {
            if stored.mode.as_deref() == Some("authored") {
                // Previously disabled overrides must not come into effect on upgrade.
                EmoteCameraSettings {
                    dimension_mode: stored.settings.dimension_mode,
                    aspect_override: stored.settings.aspect_override,
                    ..EmoteCameraSettings::default()
                }
            } else {
                stored.settings
            }
        }),
    )
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnvironmentSettings {
    pub always_on_top: bool,
    pub camera_projection: CameraProjection,
    pub picking_debug: bool,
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
        CollisionFilter {
            groups: self.groups.clone(),
            collisions: self.collisions.clone(),
        }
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
        let colliding: Vec<_> = groups
            .iter()
            .filter(|group| group.enabled && group.collision_enabled)
            .collect();
        if !colliding.is_empty() {
            let mut body_id = "legacy-body".to_owned();
            while groups.iter().any(|group| group.id == body_id) {
                body_id.push('_');
            }
            result.groups.push(BoneGroup {
                id: body_id.clone(),
                name: "Body".into(),
                node_ids: Vec::new(),
                auto_humanoid: true,
            });
            for (index, group) in colliding.iter().enumerate() {
                result.collisions.push(BoneGroupCollision {
                    first: body_id.clone(),
                    second: group.id.clone(),
                });
                for other in &colliding[index + 1..] {
                    result.collisions.push(BoneGroupCollision {
                        first: group.id.clone(),
                        second: other.id.clone(),
                    });
                }
            }
        }
        result
    }

    /// Default is an implicit member of every node; other memberships overlap.
    #[cfg(test)]
    pub fn contains(&self, group: &str, node: &str) -> bool {
        group == DEFAULT_BONE_GROUP
            || self
                .groups
                .iter()
                .any(|entry| entry.id == group && entry.node_ids.iter().any(|id| id == node))
    }

    /// Matrix entries are unordered and any enabled membership pair permits collision.
    #[cfg(test)]
    pub fn collides(&self, first: &str, second: &str) -> bool {
        first != second
            && self.collisions.iter().any(|pair| {
                (self.contains(&pair.first, first) && self.contains(&pair.second, second))
                    || (self.contains(&pair.second, first) && self.contains(&pair.first, second))
            })
    }

    pub fn primary_group(&self, node: &str) -> &str {
        self.primary
            .get(node)
            .map(String::as_str)
            .unwrap_or(DEFAULT_BONE_GROUP)
    }
}

#[cfg(test)]
mod bone_group_tests {
    use super::*;

    #[test]
    fn overlapping_memberships_use_any_enabled_symmetric_pair() {
        let grouping = BoneGrouping {
            groups: vec![
                BoneGroup {
                    id: "cape".into(),
                    name: "Cape".into(),
                    node_ids: vec!["n:1".into()],
                    auto_humanoid: false,
                },
                BoneGroup {
                    id: "cloth".into(),
                    name: "Cloth".into(),
                    node_ids: vec!["n:1".into(), "n:2".into()],
                    auto_humanoid: false,
                },
                BoneGroup {
                    id: "body".into(),
                    name: "Body".into(),
                    node_ids: vec!["n:3".into()],
                    auto_humanoid: false,
                },
            ],
            primary: [("n:1".into(), "cape".into())].into_iter().collect(),
            collisions: vec![BoneGroupCollision {
                first: "cloth".into(),
                second: "body".into(),
            }],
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
            id: id.into(),
            name: id.into(),
            node_ids: nodes.iter().map(|s| (*s).into()).collect(),
            preset_id: "standard.cape".into(),
            enabled,
            influence: 0.7,
            damping: 0.4,
            gravity_scale: 1.0,
            collision_enabled: true,
            collision_scale: 1.0,
        };
        let legacy = vec![
            make("cape", true, &["n:1", "n:2"]),
            make("hair", false, &["n:2", "n:3"]),
        ];
        let groups = BoneGrouping::from_legacy(&legacy);
        assert_eq!(groups.groups.len(), 3);
        assert!(groups.contains("cape", "n:2") && groups.contains("hair", "n:2"));
        assert_eq!(groups.primary_group("n:2"), "hair");
        assert_eq!(groups.primary_group("n:9"), DEFAULT_BONE_GROUP);
        let body = groups
            .groups
            .iter()
            .find(|group| group.auto_humanoid)
            .unwrap();
        assert!(
            groups
                .collisions
                .iter()
                .any(|pair| pair.first == body.id && pair.second == "cape")
        );
        assert!(
            !groups
                .collisions
                .iter()
                .any(|pair| pair.first == body.id && pair.second == "hair")
        );
        assert!(
            !groups
                .collisions
                .iter()
                .any(|pair| pair.first == DEFAULT_BONE_GROUP || pair.second == DEFAULT_BONE_GROUP)
        );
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

fn default_collision_enabled() -> bool {
    true
}
fn default_collision_scale() -> f32 {
    1.0
}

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
    pub automatic_springs: Vec<SpringGroupSettings>,
    #[serde(default)]
    pub mapping_targets: Vec<String>,
    #[serde(default)]
    pub append_constraints_count: usize,
    #[serde(default)]
    pub cycle_diagnostics: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics_summary: Option<PhysicsSummary>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PhysicsSummary {
    pub version: u32,
    pub rigid_bodies: usize,
    pub joints: usize,
    pub unsupported: usize,
    pub islands: usize,
    pub diagnostics: usize,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_override: Option<CharacterScale>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_position: Option<CanvasPosition>,
    #[serde(default)]
    pub taskbar_placement: Option<TaskbarPlacement>,
}

/// Desktop logical pixels at the character's feet, with depth in scene units.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasPosition {
    pub x: f32,
    pub y: f32,
    pub z: f32,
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
        self.panel
            .as_ref()
            .map(|panel| panel.id.as_str())
            .or(self.window.as_deref())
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

/// How an emote camera frames its authored shot.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraFraming {
    #[default]
    Authored,
    FitToScreen,
    Manual,
}

pub const EMOTE_CAMERA_DEFAULT_FOV_DEG: f32 = 35.0;

fn default_emote_camera_fov() -> f32 {
    EMOTE_CAMERA_DEFAULT_FOV_DEG
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionMode {
    #[default]
    Shared,
    Individual,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EndBehavior {
    #[default]
    ReturnToIdle,
    HoldFinalPose,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DurationSource {
    Motion,
    Audio,
    #[default]
    Longest,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PerformerMode {
    #[default]
    Automatic,
    FixedSlots,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FormationPreset {
    #[default]
    #[serde(alias = "camera")]
    None,
    Line,
    Circle,
    Grid,
    VFormation,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlacementMode {
    #[default]
    Automatic,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreStartBehavior {
    /// Hold the motion's first pose (t = 0) while waiting for a positive timing offset.
    #[default]
    HoldFirstPose,
    /// Remain in idle/autonomous pose until the delayed start time arrives.
    StayIdle,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootPosition {
    #[default]
    Original,
    CorrectDiscontinuities,
    InPlace,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootRotation {
    #[default]
    Original,
    CorrectDiscontinuities,
    FixedOrientation,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootCutEdit {
    // Stable slot IDs or automatic role ordinals, independent of character IDs.
    pub role: String,
    pub revision: String,
    pub frame: u32,
    pub position: bool,
    pub rotation: bool,
    pub manual: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootMotionSettings {
    #[serde(default)]
    pub preserve_movement: bool,
    #[serde(default)]
    pub lock_x: bool,
    #[serde(default)]
    pub lock_y: bool,
    #[serde(default)]
    pub lock_z: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<RootPosition>,
    #[serde(default)]
    pub rotation: RootRotation,
    #[serde(default = "root_detection_enabled")]
    pub detect_camera_cuts: bool,
    #[serde(default = "root_detection_enabled")]
    pub detect_motion_discontinuities: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<RootCutEdit>,
}

fn root_detection_enabled() -> bool {
    true
}

impl Default for RootMotionSettings {
    fn default() -> Self {
        Self {
            preserve_movement: true,
            lock_x: false,
            lock_y: false,
            lock_z: false,
            position: None,
            rotation: RootRotation::Original,
            detect_camera_cuts: true,
            detect_motion_discontinuities: true,
            cuts: Vec::new(),
        }
    }
}

impl RootMotionSettings {
    pub fn position_mode(&self) -> RootPosition {
        self.position.unwrap_or(if self.preserve_movement {
            RootPosition::Original
        } else {
            RootPosition::InPlace
        })
    }

    pub fn axis_locks(&self) -> [bool; 3] {
        let in_place = self.position_mode() == RootPosition::InPlace;
        [
            in_place || self.lock_x,
            self.lock_y || (self.position.is_none() && !self.preserve_movement),
            in_place || self.lock_z,
        ]
    }

    pub fn needs_analysis(&self) -> bool {
        self.position_mode() == RootPosition::CorrectDiscontinuities
            || self.rotation != RootRotation::Original
    }
}

/// Reusable performer role inside an emote definition. Never stores a character ID.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformerSlotDefinition {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_path: Option<String>,
    /// Signed offset in ms relative to performance clock.
    /// Positive delays this performer's start; negative starts ahead into the motion.
    #[serde(default)]
    pub timing_offset_ms: i32,
    #[serde(default)]
    pub pre_start: PreStartBehavior,
    #[serde(default)]
    pub offset_x: f32,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default)]
    pub offset_z: f32,
    #[serde(default)]
    pub yaw_degrees: f32,
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_spacing_percent() -> f32 {
    100.0
}

fn default_emote_schema_version() -> u32 {
    2
}

/// Persistent, character-independent emote definition stored in Rust (`emotes.library`).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmoteDefinition {
    #[serde(default = "default_emote_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub motion_mode: MotionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_motion_path: Option<String>,
    #[serde(default = "default_one_f32")]
    pub speed: f32,
    /// Whole-performance looping over `duration_seconds`.
    #[serde(default)]
    pub looping: bool,
    /// Individual motion track repeat independent of whole-performance looping.
    #[serde(default)]
    pub motion_loop: bool,
    /// End behavior for motion tracks when not repeating.
    #[serde(default)]
    pub end_behavior: EndBehavior,
    #[serde(default)]
    pub root_motion: RootMotionSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    /// Signed audio sync offset in ms. Positive delays audio relative to motion.
    #[serde(default)]
    pub audio_offset_ms: i32,
    /// Per-emote volume multiplier, separate from global playback volume.
    #[serde(default = "default_one_f32")]
    pub audio_volume: f32,
    /// Individual audio track repeat independent of whole-performance looping.
    #[serde(default)]
    pub audio_loop: bool,
    #[serde(default)]
    pub duration_source: DurationSource,
    #[serde(default)]
    pub performer_mode: PerformerMode,
    #[serde(default)]
    pub formation: FormationPreset,
    #[serde(default = "default_spacing_percent")]
    pub spacing_percent: f32,
    #[serde(default)]
    pub placement_mode: PlacementMode,
    #[serde(default)]
    pub camera_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_motion_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_rig_path: Option<String>,
    #[serde(default = "default_one_f32")]
    pub camera_scale: f32,
    #[serde(default)]
    pub camera_framing: CameraFraming,
    #[serde(default = "default_emote_camera_fov")]
    pub camera_fov_deg: f32,
    #[serde(
        default,
        deserialize_with = "deserialize_camera_settings",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera_settings: Option<EmoteCameraSettings>,
    #[serde(default)]
    pub slots: Vec<PerformerSlotDefinition>,
}

impl Default for EmoteDefinition {
    fn default() -> Self {
        Self {
            schema_version: 2,
            id: String::new(),
            name: String::new(),
            motion_mode: MotionMode::Shared,
            shared_motion_path: None,
            speed: 1.0,
            looping: false,
            motion_loop: false,
            end_behavior: EndBehavior::ReturnToIdle,
            root_motion: RootMotionSettings::default(),
            audio_path: None,
            audio_offset_ms: 0,
            audio_volume: 1.0,
            audio_loop: false,
            duration_source: DurationSource::Longest,
            performer_mode: PerformerMode::Automatic,
            formation: FormationPreset::None,
            spacing_percent: 100.0,
            placement_mode: PlacementMode::Automatic,
            camera_enabled: false,
            camera_motion_path: None,
            camera_rig_path: None,
            camera_scale: 1.0,
            camera_framing: CameraFraming::Authored,
            camera_fov_deg: EMOTE_CAMERA_DEFAULT_FOV_DEG,
            camera_settings: None,
            slots: Vec::new(),
        }
    }
}

/// Transient, editor-scoped layout preview state stored separately from active playback sessions.
/// Never triggers Play/Stop or audio playback and clears when leaving the Emotes page.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotePreviewState {
    pub emote_id: String,
    #[serde(default)]
    pub formation: FormationPreset,
    #[serde(default = "default_spacing_percent")]
    pub spacing_percent: f32,
    #[serde(default)]
    pub placement_mode: PlacementMode,
    #[serde(default)]
    pub performers: Vec<ActivePerformer>,
}

/// Asset health flags computed by Rust without pruning missing paths.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmoteAssetStatus {
    pub emote_id: String,
    pub missing_motion: bool,
    pub missing_audio: bool,
    #[serde(default)]
    pub missing_slot_motions: Vec<String>,
}

/// Computed formation transform for one performer relative to the performance anchor.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormationSlotPose {
    pub index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    pub offset_x: f32,
    pub offset_y: f32,
    pub offset_z: f32,
    pub yaw_degrees: f32,
}

/// Runtime performer bound to an active session.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivePerformer {
    pub character_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_label: Option<String>,
    pub motion_path: String,
    #[serde(default)]
    pub timing_offset_ms: i32,
    #[serde(default)]
    pub pre_start: PreStartBehavior,
    #[serde(default)]
    pub offset_x: f32,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default)]
    pub offset_z: f32,
    #[serde(default)]
    pub yaw_degrees: f32,
}

/// Measurable synchronization diagnostics for a performance session.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceDiagnostics {
    pub session_id: String,
    pub clock_source: String,
    pub participant_count: usize,
    pub max_inter_performer_skew_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_drift_ms: Option<f64>,
    pub expected_position_seconds: f64,
    pub effective_speed: f64,
    pub render_mode: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DancePlayback {
    #[serde(default)]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emote_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emote_name: Option<String>,
    pub character_id: String,
    #[serde(default)]
    pub audio_owner_id: String,
    pub clip: String,
    #[serde(default)]
    pub assignments: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub performers: Vec<ActivePerformer>,
    pub playing: bool,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    #[serde(default = "default_one_f64")]
    pub speed: f64,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub motion_loop: bool,
    #[serde(default)]
    pub audio_loop: bool,
    #[serde(default)]
    pub end_behavior: EndBehavior,
    #[serde(default)]
    pub root_motion: RootMotionSettings,
    #[serde(default)]
    pub placement_mode: PlacementMode,
    /// Retained even if every slot is at the stage origin.
    #[serde(default)]
    pub formation: FormationPreset,
    pub volume: f32,
    #[serde(default = "default_one_f32")]
    pub emote_volume: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    #[serde(default)]
    pub audio_offset_ms: i32,
    pub has_audio: bool,
    /// Monotonic clock anchor in milliseconds (CLOCK_MONOTONIC on Linux).
    #[serde(default)]
    pub anchor_monotonic_ms: u64,
    /// Legacy wall-clock anchor retained for backwards-compatible UI interpolation.
    pub updated_unix_ms: u64,
    #[serde(default)]
    pub camera_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_motion_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_rig_path: Option<String>,
    #[serde(default = "default_one_f32")]
    pub camera_scale: f32,
    #[serde(default)]
    pub camera_framing: CameraFraming,
    #[serde(default = "default_emote_camera_fov")]
    pub camera_fov_deg: f32,
    #[serde(
        default,
        deserialize_with = "deserialize_camera_settings",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera_settings: Option<EmoteCameraSettings>,
    #[serde(default)]
    pub hold_at_end: bool,
    #[serde(default)]
    pub preview_only: bool,
}

fn default_one_f64() -> f64 {
    1.0
}

/// Persistent emote library snapshot returned to frontends.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmoteLibrary {
    #[serde(default = "default_emote_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub emotes: Vec<EmoteDefinition>,
    #[serde(default = "default_global_volume")]
    pub global_volume: f32,
}

fn default_global_volume() -> f32 {
    0.8
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum EmoteLibraryCommand {
    List,
    Save {
        emote: EmoteDefinition,
    },
    Create {
        name: String,
        motion_path: Option<String>,
    },
    Rename {
        id: String,
        name: String,
    },
    Duplicate {
        id: String,
    },
    Delete {
        id: String,
    },
    RelinkMotion {
        id: String,
        slot_id: Option<String>,
        path: String,
    },
    RelinkAudio {
        id: String,
        path: Option<String>,
    },
    ImportManifest {
        json: String,
    },
    ImportFolder {
        directory: String,
    },
    ExportManifest {
        id: String,
    },
    SetPreview {
        preview: Option<EmotePreviewState>,
    },
    MigrateLegacy {
        dances: Vec<serde_json::Value>,
    },
    ComputeFormation {
        preset: FormationPreset,
        count: usize,
        spacing_percent: f32,
        character_scale: f32,
        slots: Vec<PerformerSlotDefinition>,
    },
    SetGlobalVolume {
        volume: f32,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DanceCommand {
    Play {
        clip: String,
    },
    PlayAll {
        assignments: std::collections::BTreeMap<String, String>,
    },
    StartPerformance {
        emote_id: String,
        character_ids: Vec<String>,
        #[serde(default)]
        slot_assignments: std::collections::BTreeMap<String, String>,
        #[serde(default)]
        placement_mode: PlacementMode,
        #[serde(default)]
        preview_only: bool,
    },
    SetPerformers {
        session_id: String,
        character_ids: Vec<String>,
        #[serde(default)]
        slot_assignments: std::collections::BTreeMap<String, String>,
    },
    AddPerformer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        character_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot_id: Option<String>,
    },
    RemovePerformer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        character_id: String,
    },
    Pause {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    Resume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    Seek {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        seconds: f64,
    },
    SetVolume {
        volume: f32,
    },
    SetGlobalVolume {
        volume: f32,
    },
    SetEmoteVolume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        volume: f32,
    },
    SetSpeed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        speed: f64,
    },
    PairAudio {
        clip: String,
        audio_path: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GraphicsDeviceType {
    DiscreteGpu,
    IntegratedGpu,
    VirtualGpu,
    Cpu,
    Other,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphicsAdapterInfo {
    /// Deterministic unique ID: "<backend>:<vendor_hex>:<device_hex>:<pci_bus_or_none>:<ordinal>"
    pub id: String,
    pub name: String,
    pub vendor: u32,
    pub device: u32,
    pub pci_bus_id: String,
    pub device_type: GraphicsDeviceType,
    pub backend: String,
    pub driver: String,
    pub driver_info: String,
    pub supports_model_renderer: bool,
    pub unusable_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ActiveGraphicsStatus {
    pub requested_id: Option<String>,
    pub active_id: Option<String>,
    pub active_name: Option<String>,
    pub active_backend: Option<String>,
    pub active_driver: Option<String>,
    pub fallback_reason: Option<String>,
    pub verified: bool,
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
    #[serde(default)]
    pub graphics_adapters: Vec<GraphicsAdapterInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_gpu: Option<String>,
    #[serde(default)]
    pub model_gpu_status: ActiveGraphicsStatus,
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
    #[serde(default)]
    pub dance_sessions: Vec<DancePlayback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emote_preview: Option<EmotePreviewState>,
    #[serde(default)]
    pub emote_library: EmoteLibrary,
    #[serde(default)]
    pub emote_asset_statuses: Vec<EmoteAssetStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigSnapshot>,
    #[serde(default)]
    pub spring_presets: Vec<SpringPreset>,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[allow(clippy::large_enum_variant)]
pub enum Request {
    CameraSample {
        path: String,
        time_seconds: f64,
    },
    RootMotionReview {
        emote_id: String,
        #[serde(default)]
        character_ids: Vec<String>,
        #[serde(default)]
        slot_assignments: std::collections::BTreeMap<String, String>,
    },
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
    SetModelGpu {
        adapter: Option<String>,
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
    SetCharacterScale {
        id: String,
        scale: Option<CharacterScale>,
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
    EmoteLibrary {
        command: EmoteLibraryCommand,
    },
    SetCanvasPosition {
        id: String,
        position: CanvasPosition,
    },
    SetCharacterZDepth {
        id: String,
        z_depth: f32,
    },
    SetPickingDebug {
        enabled: bool,
    },
}
