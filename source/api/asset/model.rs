use crate::Bone;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub skins: Vec<Skin>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub humanoid: Vec<BoneBinding>,
    pub expressions: Vec<Expression>,
    pub spring_chains: Vec<SpringChain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub append_constraints: Vec<AppendConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<PhysicsMetadata>,
}

/// Optional versioned authored physics metadata preserved from source formats (e.g. PMX).
/// All integer fields fit within `u32` to satisfy the canonical VCA wire constraint.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicsMetadata {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rigid_bodies: Vec<RigidBodyDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<PhysicsJointDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported: Vec<UnsupportedPhysicsDefinition>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RigidBodyDefinition {
    pub source_index: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_en: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u32>,
    pub group: u32,
    pub non_collision_mask: u32,
    pub shape: RigidShape,
    /// Shape dimensions converted to meters (`[radius, 0, 0]` for sphere,
    /// `[half_x, half_y, half_z]` for box, `[radius, height, 0]` for capsule).
    pub size: [f32; 3],
    /// Local/rest position converted to engine meters and right-handed basis.
    pub position: [f32; 3],
    /// Local/rest Euler angles (radians) in right-handed basis.
    pub rotation: [f32; 3],
    pub mass: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub restitution: f32,
    pub friction: f32,
    pub mode: RigidBodyMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RigidShape {
    Sphere,
    Box,
    Capsule,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RigidBodyMode {
    /// Mode 0: kinematic body following its bound bone transform.
    FollowBone,
    /// Mode 1: fully dynamic rigid body driven by gravity and joints.
    Physics,
    /// Mode 2: dynamic rigid body aligned to its bone position.
    PhysicsWithBonePosition,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicsJointDefinition {
    pub source_index: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name_en: String,
    pub kind: PhysicsJointKind,
    pub body_a: u32,
    pub body_b: u32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub linear_lower: [f32; 3],
    pub linear_upper: [f32; 3],
    pub angular_lower: [f32; 3],
    pub angular_upper: [f32; 3],
    pub linear_spring: [f32; 3],
    pub angular_spring: [f32; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PhysicsJointKind {
    Spring6Dof,
    SixDof,
    PointToPoint,
    ConeTwist,
    Slider,
    Hinge,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnsupportedPhysicsDefinition {
    pub source_index: u32,
    pub kind: UnsupportedPhysicsKind,
    pub name: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsupportedPhysicsKind {
    RigidBody,
    Joint,
    SoftBody,
}

/// Format-declared bone evaluation ordering and constraint metadata.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneEvaluationMetadata {
    pub deform_layer: i32,
    pub source_index: u32,
    pub after_physics: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_axis: Option<[f32; 3]>,
}

/// Native append/grant relationship declared explicitly by the model format (e.g. PMX).
/// Uses stable numeric node indices — never string names — and preserves unclamped finite ratios.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppendConstraint {
    pub target: u32,
    pub source: u32,
    pub ratio: f32,
    pub inherit_rotation: bool,
    pub inherit_translation: bool,
    pub local: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Node {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_person: Option<FirstPerson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub morph_weights: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluation: Option<BoneEvaluationMetadata>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FirstPerson {
    Auto,
    Both,
    ThirdPersonOnly,
    FirstPersonOnly,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mesh {
    pub primitives: Vec<Primitive>,
    pub morph_weights: Vec<f32>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Primitive {
    pub topology: Topology,
    pub positions: Vec<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indices: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normals: Option<Vec<[f32; 3]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tangents: Option<Vec<[f32; 4]>>,
    pub tex_coords: Vec<Vec<[f32; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<[f32; 4]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joints: Option<Vec<[u32; 4]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weights: Option<Vec<[f32; 4]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<u32>,
    pub morph_targets: Vec<MorphTarget>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Topology {
    Points,
    Lines,
    LineStrip,
    Triangles,
    TriangleStrip,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MorphTarget {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub positions: Option<Vec<[f32; 3]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normals: Option<Vec<[f32; 3]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tangents: Option<Vec<[f32; 3]>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Skin {
    pub joints: Vec<u32>,
    pub inverse_bind_matrices: Vec<[f32; 16]>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BoneBinding {
    pub bone: Bone,
    pub node: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Material {
    pub base_color: [f32; 4],
    pub emissive: [f32; 3],
    pub alpha: Alpha,
    pub double_sided: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_color_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<TextureBinding>,
    pub normal_scale: f32,
    pub shading: Shading,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum Alpha {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    content = "parameters",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Shading {
    Unlit,
    PhysicallyBased(Pbr),
    Toon(Box<Toon>),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pbr {
    pub metallic: f32,
    pub roughness: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<TextureBinding>,
    pub occlusion_strength: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Toon {
    pub shade_color: [f32; 3],
    pub shading_shift: f32,
    pub shading_toony: f32,
    pub light_color: [f32; 3],
    pub light_direction: [f32; 3],
    pub gi_equalization: f32,
    pub matcap_factor: [f32; 3],
    pub rim_color: [f32; 3],
    pub rim_fresnel_power: f32,
    pub rim_lift: f32,
    pub rim_lighting_mix: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shade_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shading_shift_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matcap_texture: Option<TextureBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rim_texture: Option<TextureBinding>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Outline {
    pub space: OutlineSpace,
    pub width: f32,
    pub color: [f32; 3],
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutlineSpace {
    Screen,
    World,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextureBinding {
    pub texture: u32,
    pub tex_coord: u32,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
    pub rotation: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Texture {
    pub format: ImageFormat,
    #[serde(with = "image_bytes")]
    pub bytes: Vec<u8>,
    pub sampler: Sampler,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sampler {
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    pub mag_filter: Filter,
    pub min_filter: Filter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mip_filter: Option<Filter>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Wrap {
    ClampToEdge,
    Repeat,
    MirroredRepeat,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Filter {
    Nearest,
    Linear,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Expression {
    pub name: String,
    pub morphs: Vec<MorphBinding>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MorphBinding {
    pub node: u32,
    pub target: u32,
    pub weight: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpringChain {
    pub joints: Vec<SpringJoint>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpringJoint {
    pub node: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tail_node: Option<u32>,
    pub stiffness: f32,
    pub gravity_power: f32,
    pub gravity_direction: [f32; 3],
    pub drag: f32,
    pub hit_radius: f32,
}

mod image_bytes {
    use serde::{Deserializer, Serializer, de::Visitor};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(decoder: D) -> Result<Vec<u8>, D::Error> {
        struct Bytes;
        impl Visitor<'_> for Bytes {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("embedded image bytes")
            }

            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
                Ok(bytes.to_vec())
            }
        }
        decoder.deserialize_bytes(Bytes)
    }
}
