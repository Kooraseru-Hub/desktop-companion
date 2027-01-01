//! Offline PMX model import into the native asset contract.

pub mod vmd;

pub fn secondary_motion_presets() -> &'static [companion_plugin_api::SecondaryMotionPreset] {
    use companion_plugin_api::SecondaryMotionPreset as Preset;
    static PRESETS: [Preset; 2] = [
        Preset {
            id: "org.desktop-companion.pmx.skirt",
            name: "MMD Skirt",
            stiffness: 0.18,
            damping: 0.55,
            gravity_power: 0.65,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        Preset {
            id: "org.desktop-companion.pmx.cape",
            name: "MMD Cape",
            stiffness: 0.12,
            damping: 0.32,
            gravity_power: 0.75,
            gravity_direction: [0.0, -1.0, 0.0],
        },
    ];
    &PRESETS
}

use anyhow::{Context, Result, ensure};
use pmx_parser::{morph::MorphData, vertex::Skin as Weights};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
};
use virtual_character_asset::*;

const METERS_PER_UNIT: f32 = 0.08;

pub fn import(path: &Path) -> Result<Asset> {
    let path = path.canonicalize()?;
    let root = path.parent().context("Missing PMX folder")?;
    ensure!(
        fs::metadata(&path)?.len() <= 32 * 1024 * 1024,
        "PMX exceeds import limit"
    );
    let bytes = fs::read(&path)?;
    ensure!(bytes.starts_with(b"PMX "), "Invalid PMX signature");
    let (_, source) = pmx_parser::pmx_read(&mut bytes.as_slice()).context("Reading PMX")?;
    let count = source.vertices.count() as usize;
    ensure!(
        count <= 200_000 && source.bones.bones.len() <= 4096,
        "PMX geometry exceeds import budget"
    );
    let bones = &source.bones.bones;
    let positions: Vec<_> = bones.iter().map(|bone| position(bone.position)).collect();
    let mut nodes = Vec::new();
    let mut bindings = Vec::new();
    let mut append_constraints = Vec::new();
    for (index, bone) in bones.iter().enumerate() {
        let parent = u32::try_from(bone.parent_bone_index).ok();
        let base = parent
            .map(|id| positions.get(id as usize).context("Invalid bone parent"))
            .transpose()?
            .copied()
            .unwrap_or_default();
        nodes.push(Node {
            name: Some(bone.name.clone()),
            parent,
            translation: std::array::from_fn(|axis| positions[index][axis] - base[axis]),
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
            mesh: None,
            skin: None,
            first_person: None,
            morph_weights: None,
            evaluation: Some(BoneEvaluationMetadata {
                deform_layer: bone.priority as i32,
                source_index: index as u32,
                after_physics: bone.physics_after_deform,
                fixed_axis: bone.fixed_axis,
            }),
        });
        if let Some(inherit) = bone.inherit_rotate_or_translation {
            use pmx_parser::bone::RotateOrTranslation as RotTr;
            let (inherit_rotation, inherit_translation) = match inherit.rotate_or_translation {
                RotTr::Rotate => (true, false),
                RotTr::Translation => (false, true),
                RotTr::RotateTranslation => (true, true),
            };
            if let Ok(source_node) = u32::try_from(inherit.bone_index)
                && (source_node as usize) < bones.len()
                && inherit.weight.is_finite()
            {
                append_constraints.push(AppendConstraint {
                    target: index as u32,
                    source: source_node,
                    ratio: inherit.weight,
                    inherit_rotation,
                    inherit_translation,
                    local: bone.inherit_local,
                });
            }
        }
        if let Some(bone) = humanoid(&bone.name)
            && !bindings
                .iter()
                .any(|binding: &BoneBinding| binding.bone == bone)
        {
            bindings.push(BoneBinding {
                bone,
                node: index as u32,
            });
        }
    }
    if let (Some(hips), Some(spine)) = (
        bindings
            .iter()
            .find(|binding| binding.bone == Bone::Hips)
            .map(|binding| binding.node),
        bindings
            .iter()
            .find(|binding| binding.bone == Bone::Spine)
            .map(|binding| binding.node),
    ) && !is_descendant(&nodes, spine, hips)
        && !is_descendant(&nodes, hips, spine)
    {
        nodes[spine as usize].parent = Some(hips);
        nodes[spine as usize].translation = std::array::from_fn(|axis| {
            positions[spine as usize][axis] - positions[hips as usize][axis]
        });
    }
    let mut textures = Vec::new();
    let mut lookup = HashMap::new();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut skins = Vec::new();
    let mut mesh_nodes = Vec::new();
    let bone_count = positions.len() as u32;
    let indices = &source.elements.element_indices;
    let morphs: Vec<_> = source
        .morphs
        .morphs
        .iter()
        .filter_map(|morph| {
            if let MorphData::Vertex(offsets) = &morph.morph_data {
                Some((&morph.name, offsets))
            } else {
                None
            }
        })
        .collect();
    let unsupported_morphs = source.morphs.morphs.len().saturating_sub(morphs.len());
    if unsupported_morphs > 0 {
        let examples = source
            .morphs
            .morphs
            .iter()
            .filter(|morph| !matches!(morph.morph_data, MorphData::Vertex(_)))
            .take(12)
            .map(|morph| format!("{} ({:?})", morph.name, morph.morph_data))
            .collect::<Vec<_>>()
            .join(", ");
        eprintln!(
            "PMX facial import: {unsupported_morphs} non-vertex morphs are not supported: {examples}"
        );
    }
    ensure!(
        count.saturating_mul(morphs.len()) <= 16_000_000,
        "PMX morphs exceed import budget"
    );
    let mut start = 0usize;
    for material in &source.materials.materials {
        let end = start
            .checked_add(material.element_count as usize)
            .context("Invalid material index range")?;
        let elements = indices
            .get(start..end)
            .context("Material exceeds PMX index buffer")?;
        start = end;
        if elements.is_empty() {
            continue;
        }
        let texture = if material.texture_index >= 0 {
            let name = source
                .textures
                .textures
                .get(material.texture_index as usize)
                .context("Invalid texture index")?;
            let index = if let Some(&index) = lookup.get(name) {
                index
            } else {
                let bytes = read_texture(root, name)?;
                let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    ImageFormat::Png
                } else {
                    ensure!(
                        bytes.starts_with(b"\xff\xd8\xff"),
                        "Unsupported PMX texture {name}"
                    );
                    ImageFormat::Jpeg
                };
                let index = textures.len() as u32;
                textures.push(Texture {
                    format,
                    bytes,
                    sampler: Sampler {
                        wrap_u: Wrap::Repeat,
                        wrap_v: Wrap::Repeat,
                        mag_filter: Filter::Linear,
                        min_filter: Filter::Linear,
                        mip_filter: Some(Filter::Linear),
                    },
                });
                lookup.insert(name.clone(), index);
                index
            };
            Some(TextureBinding {
                texture: index,
                tex_coord: 0,
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            })
        } else {
            None
        };
        let id = materials.len() as u32;
        materials.push(Material {
            base_color: material.diffuse,
            emissive: [0.; 3],
            alpha: if material.diffuse[3] < 0.999 {
                Alpha::Blend
            } else if texture.is_some() {
                Alpha::Mask { cutoff: 0.12 }
            } else {
                Alpha::Opaque
            },
            double_sided: material
                .flags
                .contains(pmx_parser::material::MaterialFlags::DISABLE_CULLING),
            base_color_texture: texture,
            emissive_texture: None,
            normal_texture: None,
            normal_scale: 1.,
            shading: Shading::PhysicallyBased(Pbr {
                metallic: 0.,
                roughness: 0.85,
                metallic_roughness_texture: None,
                occlusion_texture: None,
                occlusion_strength: 1.,
            }),
        });
        ensure!(
            elements.len().is_multiple_of(3),
            "PMX material has incomplete triangle"
        );
        let mut remap = HashMap::new();
        let mut vertices = Vec::new();
        let mut triangles = Vec::with_capacity(elements.len());
        for triangle in elements.as_chunks::<3>().0 {
            for original in [triangle[0], triangle[2], triangle[1]] {
                let index = *remap.entry(original).or_insert_with(|| {
                    vertices.push(original as usize);
                    (vertices.len() - 1) as u32
                });
                triangles.push(index);
            }
        }
        ensure!(
            vertices.iter().all(|&vertex| vertex < count),
            "Invalid PMX vertex index"
        );
        let vertex = &source.vertices;
        let (mut joints, weights): (Vec<[u32; 4]>, Vec<[f32; 4]>) = vertices
            .iter()
            .map(|&index| skin_weights(&vertex.skins[index]))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .unzip();
        let referenced: BTreeSet<u32> = joints.iter().flatten().copied().collect();
        ensure!(
            referenced.iter().all(|&joint| joint < bone_count),
            "Missing PMX joint"
        );
        let joint_map: BTreeMap<u32, u32> = referenced
            .iter()
            .copied()
            .enumerate()
            .map(|(new, old)| (old, new as u32))
            .collect();
        for row in &mut joints {
            *row = row.map(|index| joint_map[&index]);
        }
        let skin = Skin {
            joints: referenced.iter().copied().collect(),
            inverse_bind_matrices: referenced
                .iter()
                .map(|&joint| {
                    let [x, y, z] = positions[joint as usize];
                    [
                        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -x, -y, -z, 1.,
                    ]
                })
                .collect(),
        };
        let morph_targets = morphs
            .iter()
            .map(|(_, offsets)| {
                let mut positions = vec![[0.; 3]; vertices.len()];
                for offset in *offsets {
                    if let Some(&index) = remap.get(&offset.vertex_index) {
                        positions[index as usize] = position(offset.offset);
                    }
                }
                MorphTarget {
                    positions: Some(positions),
                    normals: None,
                    tangents: None,
                }
            })
            .collect();
        let mesh_index = meshes.len() as u32;
        let node_index = nodes.len() as u32;
        nodes.push(Node {
            name: Some(format!("Model.{mesh_index}")),
            parent: None,
            translation: [0.; 3],
            rotation: [0., 0., 0., 1.],
            scale: [1.; 3],
            mesh: Some(mesh_index),
            skin: Some(mesh_index),
            first_person: None,
            morph_weights: None,
            evaluation: None,
        });
        mesh_nodes.push(node_index);
        skins.push(skin);
        meshes.push(Mesh {
            primitives: vec![Primitive {
                topology: Topology::Triangles,
                indices: Some(triangles),
                positions: vertices
                    .iter()
                    .map(|&i| position(vertex.position3s[i * 3..i * 3 + 3].try_into().unwrap()))
                    .collect(),
                normals: Some(
                    vertices
                        .iter()
                        .map(|&i| {
                            [
                                vertex.normal3s[i * 3],
                                vertex.normal3s[i * 3 + 1],
                                -vertex.normal3s[i * 3 + 2],
                            ]
                        })
                        .collect(),
                ),
                tangents: None,
                tex_coords: vec![
                    vertices
                        .iter()
                        .map(|&i| [vertex.uv2s[i * 2], vertex.uv2s[i * 2 + 1]])
                        .collect(),
                ],
                colors: None,
                joints: Some(joints),
                weights: Some(weights),
                material: Some(id),
                morph_targets,
            }],
            morph_weights: vec![0.; morphs.len()],
        });
    }
    ensure!(start == indices.len(), "PMX has unassigned triangles");
    // Preserve PMX names so VMD facial tracks can bind to them. If a model
    // repeats a name, one expression drives all targets with that name.
    let mut expression_map = std::collections::BTreeMap::<String, Vec<MorphBinding>>::new();
    for (i, (name, _)) in morphs.iter().enumerate() {
        let name = if name.trim().is_empty() {
            format!("Unnamed morph {}", i + 1)
        } else {
            name.to_string()
        };
        let bindings = expression_map.entry(name).or_default();
        bindings.extend(mesh_nodes.iter().map(|&node| MorphBinding {
            node,
            target: i as u32,
            weight: 1.,
        }));
    }
    let expressions = expression_map
        .into_iter()
        .map(|(name, morphs)| Expression { name, morphs })
        .collect();
    let physics = extract_physics(&source, bone_count);
    let asset = Asset {
        model: Some(Model {
            nodes,
            meshes,
            skins,
            materials,
            textures,
            humanoid: bindings,
            expressions,
            spring_chains: vec![],
            append_constraints,
            physics,
        }),
        clips: vec![],
    };
    validate(&asset)?;
    Ok(asset)
}

fn extract_physics(source: &pmx_parser::pmx::Pmx, bone_count: u32) -> Option<PhysicsMetadata> {
    use pmx_parser::joint::JointType;
    use pmx_parser::rigid_body::{RigidCalcMethod, RigidForm};

    let mut rigid_bodies = Vec::new();
    let mut body_remap: HashMap<usize, u32> = HashMap::new();
    let mut joints = Vec::new();
    let mut unsupported = Vec::new();

    for (idx, rb) in source.rigid_bodies.rigid_bodies.iter().enumerate() {
        let node = match u32::try_from(rb.bone_index) {
            Ok(id) if id < bone_count => Some(id),
            _ => None,
        };
        if rb.group >= 16 {
            unsupported.push(UnsupportedPhysicsDefinition {
                source_index: idx as u32,
                kind: UnsupportedPhysicsKind::RigidBody,
                name: rb.name.clone(),
                reason: format!("Rigid body group {} exceeds PMX 0..15 range", rb.group),
            });
            continue;
        }
        let finite_non_neg = |v: f32| v.is_finite() && v >= 0.0;
        let params_valid = rb.size.iter().all(|&v| finite_non_neg(v))
            && rb.position.iter().all(|v| v.is_finite())
            && rb.rotation.iter().all(|v| v.is_finite())
            && finite_non_neg(rb.mass)
            && finite_non_neg(rb.move_resist)
            && finite_non_neg(rb.rotation_resist)
            && finite_non_neg(rb.repulsion)
            && finite_non_neg(rb.friction);
        if !params_valid {
            unsupported.push(UnsupportedPhysicsDefinition {
                source_index: idx as u32,
                kind: UnsupportedPhysicsKind::RigidBody,
                name: rb.name.clone(),
                reason: "Rigid body has non-finite or negative scalar parameters".into(),
            });
            continue;
        }
        let shape = match rb.form {
            RigidForm::Sphere => RigidShape::Sphere,
            RigidForm::Box => RigidShape::Box,
            RigidForm::Capsule => RigidShape::Capsule,
        };
        let mode = match rb.calc_method {
            RigidCalcMethod::Static => RigidBodyMode::FollowBone,
            RigidCalcMethod::Dynamic => RigidBodyMode::Physics,
            RigidCalcMethod::DynamicWithBonePosition => RigidBodyMode::PhysicsWithBonePosition,
        };
        let mapped = rigid_bodies.len() as u32;
        body_remap.insert(idx, mapped);
        rigid_bodies.push(RigidBodyDefinition {
            source_index: idx as u32,
            name: rb.name.clone(),
            name_en: rb.name_en.clone(),
            node,
            group: u32::from(rb.group),
            non_collision_mask: u32::from(rb.un_collision_group_flag),
            shape,
            size: rb.size.map(|v| v * METERS_PER_UNIT),
            position: position(rb.position),
            rotation: [-rb.rotation[0], -rb.rotation[1], rb.rotation[2]],
            mass: rb.mass,
            linear_damping: rb.move_resist,
            angular_damping: rb.rotation_resist,
            restitution: rb.repulsion,
            friction: rb.friction,
            mode,
        });
    }

    for (idx, joint) in source.joints.joints.iter().enumerate() {
        let a_opt = usize::try_from(joint.a_rigid_index)
            .ok()
            .and_then(|raw| body_remap.get(&raw).copied());
        let b_opt = usize::try_from(joint.b_rigid_index)
            .ok()
            .and_then(|raw| body_remap.get(&raw).copied());
        let (Some(body_a), Some(body_b)) = (a_opt, b_opt) else {
            unsupported.push(UnsupportedPhysicsDefinition {
                source_index: idx as u32,
                kind: UnsupportedPhysicsKind::Joint,
                name: joint.name.clone(),
                reason: "Joint references a missing or rejected rigid body".into(),
            });
            continue;
        };
        if body_a == body_b {
            unsupported.push(UnsupportedPhysicsDefinition {
                source_index: idx as u32,
                kind: UnsupportedPhysicsKind::Joint,
                name: joint.name.clone(),
                reason: "Joint references the same rigid body on both sides".into(),
            });
            continue;
        }
        let all_finite = [
            joint.position,
            joint.rotation,
            joint.move_limit_down,
            joint.move_limit_up,
            joint.rotation_limit_down,
            joint.rotation_limit_up,
            joint.spring_const_move,
            joint.spring_const_rotation,
        ]
        .iter()
        .flatten()
        .all(|v| v.is_finite());
        if !all_finite {
            unsupported.push(UnsupportedPhysicsDefinition {
                source_index: idx as u32,
                kind: UnsupportedPhysicsKind::Joint,
                name: joint.name.clone(),
                reason: "Joint has non-finite transform, limit or spring values".into(),
            });
            continue;
        }
        let kind = match joint.joint_type {
            JointType::Spring6DOF => PhysicsJointKind::Spring6Dof,
            JointType::SixDof => PhysicsJointKind::SixDof,
            JointType::P2P => PhysicsJointKind::PointToPoint,
            JointType::ConeTwist => PhysicsJointKind::ConeTwist,
            JointType::Slider => PhysicsJointKind::Slider,
            JointType::Hinge => PhysicsJointKind::Hinge,
        };
        joints.push(PhysicsJointDefinition {
            source_index: idx as u32,
            name: joint.name.clone(),
            name_en: joint.name_en.clone(),
            kind,
            body_a,
            body_b,
            position: position(joint.position),
            rotation: [-joint.rotation[0], -joint.rotation[1], joint.rotation[2]],
            linear_lower: [
                joint.move_limit_down[0] * METERS_PER_UNIT,
                joint.move_limit_down[1] * METERS_PER_UNIT,
                -joint.move_limit_up[2] * METERS_PER_UNIT,
            ],
            linear_upper: [
                joint.move_limit_up[0] * METERS_PER_UNIT,
                joint.move_limit_up[1] * METERS_PER_UNIT,
                -joint.move_limit_down[2] * METERS_PER_UNIT,
            ],
            angular_lower: [
                -joint.rotation_limit_up[0],
                -joint.rotation_limit_up[1],
                joint.rotation_limit_down[2],
            ],
            angular_upper: [
                -joint.rotation_limit_down[0],
                -joint.rotation_limit_down[1],
                joint.rotation_limit_up[2],
            ],
            linear_spring: joint.spring_const_move,
            angular_spring: joint.spring_const_rotation,
        });
    }

    for (idx, sb) in source.soft_bodies.soft_bodies.iter().enumerate() {
        unsupported.push(UnsupportedPhysicsDefinition {
            source_index: idx as u32,
            kind: UnsupportedPhysicsKind::SoftBody,
            name: sb.name.clone(),
            reason: "PMX soft bodies are not yet supported by the CPU solver".into(),
        });
    }

    if rigid_bodies.is_empty() && joints.is_empty() && unsupported.is_empty() {
        None
    } else {
        Some(PhysicsMetadata {
            version: 1,
            rigid_bodies,
            joints,
            unsupported,
        })
    }
}

fn is_descendant(nodes: &[Node], mut node: u32, ancestor: u32) -> bool {
    while let Some(parent) = nodes.get(node as usize).and_then(|entry| entry.parent) {
        if parent == ancestor {
            return true;
        }
        node = parent;
    }
    false
}

fn position([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, -z].map(|value| value * METERS_PER_UNIT)
}

fn resolve_case_insensitive(root: &Path, relative: &str) -> Option<std::path::PathBuf> {
    let mut current = root.to_path_buf();
    for component in relative.split('/').filter(|s| !s.is_empty() && *s != ".") {
        if component == ".." {
            current.pop();
            continue;
        }
        let exact = current.join(component);
        if exact.exists() {
            current = exact;
            continue;
        }
        let target = component.to_ascii_lowercase();
        let matched = fs::read_dir(&current)
            .ok()?
            .filter_map(|e| e.ok())
            .find(|e| e.file_name().to_string_lossy().to_ascii_lowercase() == target)?;
        current = matched.path();
    }
    Some(current)
}

fn read_texture(root: &Path, name: &str) -> Result<Vec<u8>> {
    let relative = name.replace('\\', "/");
    ensure!(!relative.contains(':'), "Invalid texture path {name}");
    let candidate = root.join(&relative);
    let file = candidate
        .canonicalize()
        .or_else(|_| {
            resolve_case_insensitive(root, &relative)
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"))?
                .canonicalize()
        })
        .with_context(|| format!("Missing PMX texture {name}"))?;
    ensure!(
        file.starts_with(root) && file.is_file() && fs::metadata(&file)?.len() <= 32 * 1024 * 1024,
        "PMX texture is outside the model folder or exceeds the size limit: {name}"
    );
    Ok(fs::read(file)?)
}

fn skin_weights(value: &Weights) -> Result<([u32; 4], [f32; 4])> {
    let (indices, mut weights) = match *value {
        Weights::BDEF1 { bone_index } => ([bone_index, 0, 0, 0], [1., 0., 0., 0.]),
        Weights::BDEF2 {
            bone_index_1: a,
            bone_index_2: b,
            bone_weight_1: w,
        }
        | Weights::SDEF {
            bone_index_1: a,
            bone_index_2: b,
            bone_weight_1: w,
            ..
        } => ([a, b, 0, 0], [w, 1. - w, 0., 0.]),
        Weights::BDEF4 {
            bone_index_1: a,
            bone_index_2: b,
            bone_index_3: c,
            bone_index_4: d,
            bone_weight_1: w,
            bone_weight_2: x,
            bone_weight_3: y,
            bone_weight_4: z,
        }
        | Weights::QDEF {
            bone_index_1: a,
            bone_index_2: b,
            bone_index_3: c,
            bone_index_4: d,
            bone_weight_1: w,
            bone_weight_2: x,
            bone_weight_3: y,
            bone_weight_4: z,
        } => ([a, b, c, d], [w, x, y, z]),
    };
    let mut joints = [0; 4];
    for (slot, (index, weight)) in indices.into_iter().zip(weights).enumerate() {
        ensure!(
            weight.is_finite() && weight >= 0.,
            "Invalid PMX joint weight"
        );
        if weight > 0. {
            joints[slot] = u32::try_from(index).context("Missing PMX joint")?;
        }
    }
    let sum = weights.iter().sum::<f32>();
    ensure!(sum > 0. && sum.is_finite(), "Invalid PMX weight total");
    weights.iter_mut().for_each(|weight| *weight /= sum);
    Ok((joints, weights))
}

fn pmx_joint_table() -> &'static companion_joints::MappingTable {
    static TABLE: std::sync::OnceLock<companion_joints::MappingTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        companion_joints::MappingTable::from_json_str(include_str!("joints.json"))
            .expect("bundled pmx/joints.json is valid")
    })
}

fn canonical_to_vca_bone(joint: companion_joints::CanonicalJoint) -> Option<Bone> {
    use Bone::*;
    use companion_joints::CanonicalJoint as J;
    Some(match joint {
        J::Hips => Hips,
        J::Spine => Spine,
        J::Chest => Chest,
        J::UpperChest => UpperChest,
        J::Neck => Neck,
        J::Head => Head,
        J::LeftEye => LeftEye,
        J::RightEye => RightEye,
        J::LeftShoulder => LeftShoulder,
        J::RightShoulder => RightShoulder,
        J::LeftUpperArm => LeftUpperArm,
        J::RightUpperArm => RightUpperArm,
        J::LeftLowerArm => LeftLowerArm,
        J::RightLowerArm => RightLowerArm,
        J::LeftHand => LeftHand,
        J::RightHand => RightHand,
        J::LeftUpperLeg => LeftUpperLeg,
        J::RightUpperLeg => RightUpperLeg,
        J::LeftLowerLeg => LeftLowerLeg,
        J::RightLowerLeg => RightLowerLeg,
        J::LeftFoot => LeftFoot,
        J::RightFoot => RightFoot,
        J::LeftToes => LeftToes,
        J::RightToes => RightToes,
        J::Jaw => Jaw,
        J::LeftThumbMetacarpal => LeftThumbMetacarpal,
        J::LeftThumbProximal => LeftThumbProximal,
        J::LeftThumbDistal => LeftThumbDistal,
        J::RightThumbMetacarpal => RightThumbMetacarpal,
        J::RightThumbProximal => RightThumbProximal,
        J::RightThumbDistal => RightThumbDistal,
        J::LeftIndexProximal => LeftIndexProximal,
        J::LeftIndexIntermediate => LeftIndexIntermediate,
        J::LeftIndexDistal => LeftIndexDistal,
        J::RightIndexProximal => RightIndexProximal,
        J::RightIndexIntermediate => RightIndexIntermediate,
        J::RightIndexDistal => RightIndexDistal,
        J::LeftMiddleProximal => LeftMiddleProximal,
        J::LeftMiddleIntermediate => LeftMiddleIntermediate,
        J::LeftMiddleDistal => LeftMiddleDistal,
        J::RightMiddleProximal => RightMiddleProximal,
        J::RightMiddleIntermediate => RightMiddleIntermediate,
        J::RightMiddleDistal => RightMiddleDistal,
        J::LeftRingProximal => LeftRingProximal,
        J::LeftRingIntermediate => LeftRingIntermediate,
        J::LeftRingDistal => LeftRingDistal,
        J::RightRingProximal => RightRingProximal,
        J::RightRingIntermediate => RightRingIntermediate,
        J::RightRingDistal => RightRingDistal,
        J::LeftLittleProximal => LeftLittleProximal,
        J::LeftLittleIntermediate => LeftLittleIntermediate,
        J::LeftLittleDistal => LeftLittleDistal,
        J::RightLittleProximal => RightLittleProximal,
        J::RightLittleIntermediate => RightLittleIntermediate,
        J::RightLittleDistal => RightLittleDistal,
        _ => return None,
    })
}

fn humanoid(name: &str) -> Option<Bone> {
    let companion_joints::JointId::Canonical(joint) = pmx_joint_table().resolve_bone(name)? else {
        return None;
    };
    canonical_to_vca_bone(*joint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mmd_fingers_to_optional_humanoid_bones() {
        assert_eq!(humanoid("左親指０"), Some(Bone::LeftThumbMetacarpal));
        assert_eq!(humanoid("右人指３"), Some(Bone::RightIndexDistal));
        assert_eq!(humanoid("左中指2"), Some(Bone::LeftMiddleIntermediate));
        assert_eq!(humanoid("右薬指１"), Some(Bone::RightRingProximal));
        assert_eq!(humanoid("左小指３"), Some(Bone::LeftLittleDistal));
        assert_eq!(humanoid("上半身３"), Some(Bone::UpperChest));
        assert_eq!(humanoid("左腕捩"), None);
    }

    #[test]
    fn reports_missing_textures_and_rejects_absolute_windows_paths() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let error = read_texture(root, "missing-pmx-texture.png").unwrap_err();
        assert!(error.to_string().contains("missing-pmx-texture.png"));
        assert!(read_texture(root, r"C:\outside.png").is_err());
    }

    #[test]
    fn extracts_pmx_physics_and_reports_unsupported_entries_individually() {
        use pmx_parser::joint::{Joint, JointType};
        use pmx_parser::rigid_body::{RigidBody, RigidCalcMethod, RigidForm};
        use pmx_parser::soft_body::SoftBody;

        let empty = pmx_parser::pmx::Pmx::default();
        assert!(extract_physics(&empty, 2).is_none());

        let mut pmx = pmx_parser::pmx::Pmx::default();
        pmx.rigid_bodies.rigid_bodies.push(RigidBody {
            name: "BadGroup".into(),
            name_en: String::new(),
            bone_index: 0,
            group: 16,
            un_collision_group_flag: 0,
            form: RigidForm::Sphere,
            size: [1.0, 0.0, 0.0],
            position: [0.0; 3],
            rotation: [0.0; 3],
            mass: 0.0,
            move_resist: 0.0,
            rotation_resist: 0.0,
            repulsion: 0.0,
            friction: 0.5,
            calc_method: RigidCalcMethod::Static,
        });
        pmx.rigid_bodies.rigid_bodies.push(RigidBody {
            name: "Head".into(),
            name_en: "head".into(),
            bone_index: 0,
            group: 0,
            un_collision_group_flag: 0b1,
            form: RigidForm::Sphere,
            size: [1.0, 0.0, 0.0],
            position: [0.0, 10.0, 2.0],
            rotation: [0.1, 0.2, 0.3],
            mass: 0.0,
            move_resist: 0.0,
            rotation_resist: 0.0,
            repulsion: 0.0,
            friction: 0.5,
            calc_method: RigidCalcMethod::Static,
        });
        pmx.rigid_bodies.rigid_bodies.push(RigidBody {
            name: "TwinTail".into(),
            name_en: "tail".into(),
            bone_index: 1,
            group: 1,
            un_collision_group_flag: 0b10,
            form: RigidForm::Capsule,
            size: [0.5, 2.0, 0.0],
            position: [0.0, 8.0, 2.0],
            rotation: [0.0; 3],
            mass: 1.0,
            move_resist: 0.5,
            rotation_resist: 0.5,
            repulsion: 0.0,
            friction: 0.5,
            calc_method: RigidCalcMethod::DynamicWithBonePosition,
        });
        pmx.joints.joints.push(Joint {
            name: "Valid".into(),
            name_en: String::new(),
            joint_type: JointType::Spring6DOF,
            a_rigid_index: 1,
            b_rigid_index: 2,
            position: [0.0, 9.0, 2.0],
            rotation: [0.0; 3],
            move_limit_down: [0.0, 0.0, -1.0],
            move_limit_up: [0.0, 0.0, 2.0],
            rotation_limit_down: [-0.1, -0.2, -0.3],
            rotation_limit_up: [0.4, 0.5, 0.6],
            spring_const_move: [0.0; 3],
            spring_const_rotation: [1.0, 2.0, 3.0],
        });
        pmx.joints.joints.push(Joint {
            name: "Self".into(),
            name_en: String::new(),
            joint_type: JointType::Hinge,
            a_rigid_index: 1,
            b_rigid_index: 1,
            position: [0.0; 3],
            rotation: [0.0; 3],
            move_limit_down: [0.0; 3],
            move_limit_up: [0.0; 3],
            rotation_limit_down: [0.0; 3],
            rotation_limit_up: [0.0; 3],
            spring_const_move: [0.0; 3],
            spring_const_rotation: [0.0; 3],
        });
        pmx.soft_bodies.soft_bodies.push(SoftBody {
            name: "SkirtCloth".into(),
            name_en: String::new(),
            form: pmx_parser::soft_body::SoftBodyForm::try_from(0).unwrap(),
            material_index: 0,
            group: 0,
            un_collision_group_flag: 0,
            bit_flag: 0,
            b_link_create_distance: 0,
            clusters: 0,
            mass: 0.0,
            collision_margin: 0.0,
            aero_model: pmx_parser::soft_body::SoftBodyAeroModel::VPoint,
            vcf: 0.0,
            dp: 0.0,
            dg: 0.0,
            lf: 0.0,
            pr: 0.0,
            vc: 0.0,
            df: 0.0,
            mt: 0.0,
            chr: 0.0,
            khr: 0.0,
            shr: 0.0,
            ahr: 0.0,
            srhr_cl: 0.0,
            skhr_cl: 0.0,
            sshr_cl: 0.0,
            sr_splt_cl: 0.0,
            sk_splt_cl: 0.0,
            ss_splt_cl: 0.0,
            v_it: 0,
            p_it: 0,
            d_it: 0,
            c_it: 0,
            lst: 0.0,
            ast: 0.0,
            vst: 0.0,
            anchor_rigid: Vec::new(),
            pin_vertex_index: Vec::new(),
        });

        let extracted = extract_physics(&pmx, 2).expect("physics metadata present");
        assert_eq!(extracted.version, 1);
        assert_eq!(extracted.rigid_bodies.len(), 2);
        assert_eq!(extracted.rigid_bodies[0].source_index, 1);
        assert_eq!(extracted.rigid_bodies[1].source_index, 2);
        assert_eq!(
            extracted.rigid_bodies[1].mode,
            RigidBodyMode::PhysicsWithBonePosition
        );
        // Body index 0 was rejected, so raw indices 1 & 2 remap to 0 & 1.
        assert_eq!(extracted.joints.len(), 1);
        assert_eq!(extracted.joints[0].body_a, 0);
        assert_eq!(extracted.joints[0].body_b, 1);
        assert_eq!(
            extracted.joints[0].position,
            [0.0, 9.0 * METERS_PER_UNIT, -2.0 * METERS_PER_UNIT]
        );
        assert_eq!(extracted.joints[0].linear_lower[2], -2.0 * METERS_PER_UNIT);
        assert_eq!(extracted.joints[0].linear_upper[2], METERS_PER_UNIT);
        assert_eq!(extracted.unsupported.len(), 3);
        assert_eq!(
            extracted.unsupported[0].kind,
            UnsupportedPhysicsKind::RigidBody
        );
        assert_eq!(extracted.unsupported[1].kind, UnsupportedPhysicsKind::Joint);
        assert_eq!(
            extracted.unsupported[2].kind,
            UnsupportedPhysicsKind::SoftBody
        );
    }
}
