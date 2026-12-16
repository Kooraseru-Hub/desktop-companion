//! Offline PMX model import into the native asset contract.

pub mod vmd;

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
        });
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
        bindings.iter().find(|binding| binding.bone == Bone::Hips).map(|binding| binding.node),
        bindings.iter().find(|binding| binding.bone == Bone::Spine).map(|binding| binding.node),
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
    ensure!(
        count.saturating_mul(morphs.len()) <= 4_000_000,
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
        for triangle in elements.chunks_exact(3) {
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
    let expressions = morphs
        .iter()
        .enumerate()
        .map(|(i, (name, _))| Expression {
            name: format!("{name} ({})", i + 1),
            morphs: mesh_nodes
                .iter()
                .map(|&node| MorphBinding {
                    node,
                    target: i as u32,
                    weight: 1.,
                })
                .collect(),
        })
        .collect();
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
        }),
        clips: vec![],
    };
    validate(&asset)?;
    Ok(asset)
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

fn read_texture(root: &Path, name: &str) -> Result<Vec<u8>> {
    let relative = name.replace('\\', "/");
    ensure!(!relative.contains(':'), "Invalid texture path {name}");
    let file = root
        .join(relative)
        .canonicalize()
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

fn humanoid(name: &str) -> Option<Bone> {
    use Bone::*;
    Some(match name {
        "下半身" => Hips,
        "上半身" => Spine,
        "上半身2" | "上半身２" => Chest,
        "首" => Neck,
        "頭" => Head,
        "左目" => LeftEye,
        "右目" => RightEye,
        "左肩" => LeftShoulder,
        "右肩" => RightShoulder,
        "左腕" => LeftUpperArm,
        "右腕" => RightUpperArm,
        "左ひじ" => LeftLowerArm,
        "右ひじ" => RightLowerArm,
        "左手首" => LeftHand,
        "右手首" => RightHand,
        "左足" => LeftUpperLeg,
        "右足" => RightUpperLeg,
        "左ひざ" => LeftLowerLeg,
        "右ひざ" => RightLowerLeg,
        "左足首" => LeftFoot,
        "右足首" => RightFoot,
        "左つま先" => LeftToes,
        "右つま先" => RightToes,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_textures_and_rejects_absolute_windows_paths() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let error = read_texture(root, "missing-pmx-texture.png").unwrap_err();
        assert!(error.to_string().contains("missing-pmx-texture.png"));
        assert!(read_texture(root, r"C:\outside.png").is_err());
    }
}
