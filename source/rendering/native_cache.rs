//! Binary GPU-ready disk cache for PMX/VCA models (zero idle RAM, sub-second load).

use anyhow::{Result, bail, ensure};
use bevy::{
    asset::RenderAssetUsages,
    image::Image,
    math::{Mat4, Quat, Vec3},
    mesh::{
        Indices, Mesh, PrimitiveTopology, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphAttributes},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName;
use std::path::Path;
use virtual_character_asset as vca;

const MAGIC: &[u8; 8] = b"DCNC0007";

pub(super) struct CachedTexture {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Vec<u8>,
}

pub(super) struct CachedMaterial {
    pub(super) base_color: [f32; 4],
    pub(super) alpha: vca::Alpha,
    pub(super) metallic: f32,
    pub(super) roughness: f32,
    pub(super) double_sided: bool,
    pub(super) unlit: bool,
    pub(super) base_color_texture: Option<u32>,
    pub(super) emissive_texture: Option<u32>,
}

pub(super) struct CachedNode {
    pub(super) name: Option<String>,
    pub(super) parent: Option<u32>,
    pub(super) translation: [f32; 3],
    pub(super) rotation: [f32; 4],
    pub(super) scale: [f32; 3],
    pub(super) mesh: Option<u32>,
    pub(super) skin: Option<u32>,
}

pub(super) struct CachedSkin {
    pub(super) joints: Vec<u32>,
    pub(super) inverse_bind_matrices: Vec<[f32; 16]>,
}

pub(super) struct CachedPrimitive {
    pub(super) topology: PrimitiveTopology,
    pub(super) material: Option<u32>,
    pub(super) positions: Vec<[f32; 3]>,
    pub(super) normals: Option<Vec<[f32; 3]>>,
    pub(super) uvs: Option<Vec<[f32; 2]>>,
    pub(super) indices: Option<Vec<u32>>,
    pub(super) joints: Option<Vec<[u16; 4]>>,
    pub(super) weights: Option<Vec<[f32; 4]>>,
    pub(super) morph_target_indices: Vec<u32>,
    pub(super) morph_deltas: Vec<MorphAttributes>,
}

pub(super) struct CachedMesh {
    pub(super) morph_weights: Vec<f32>,
    pub(super) primitives: Vec<CachedPrimitive>,
}

pub(super) struct CachedModel {
    pub(super) center: Vec3,
    pub(super) extent: Vec3,
    pub(super) textures: Vec<CachedTexture>,
    pub(super) materials: Vec<CachedMaterial>,
    pub(super) nodes: Vec<CachedNode>,
    pub(super) humanoid: Vec<(u32, HumanBoneName)>,
    pub(super) skins: Vec<CachedSkin>,
    pub(super) meshes: Vec<CachedMesh>,
    pub(super) expressions: Vec<vca::Expression>,
    pub(super) append_constraints: Vec<vca::AppendConstraint>,
    pub(super) node_evaluation: Vec<Option<vca::BoneEvaluationMetadata>>,
    pub(super) physics: Option<vca::PhysicsMetadata>,
}

pub(super) fn read_bounds(path: &Path) -> Result<(Vec3, Vec3)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 32];
    file.read_exact(&mut header)?;
    ensure!(&header[0..8] == MAGIC, "Invalid cache magic");
    let center = Vec3::new(
        f32::from_le_bytes(header[8..12].try_into().unwrap()),
        f32::from_le_bytes(header[12..16].try_into().unwrap()),
        f32::from_le_bytes(header[16..20].try_into().unwrap()),
    );
    let extent = Vec3::new(
        f32::from_le_bytes(header[20..24].try_into().unwrap()),
        f32::from_le_bytes(header[24..28].try_into().unwrap()),
        f32::from_le_bytes(header[28..32].try_into().unwrap()),
    );
    ensure!(
        center.is_finite() && extent.is_finite() && extent.y > 0.0,
        "Invalid cached bounds"
    );
    Ok((center, extent))
}

pub(super) fn from_vca(model: &vca::Model) -> Result<CachedModel> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for node in model.nodes.iter().filter(|node| node.mesh.is_some()) {
        let mut matrix = Transform {
            translation: node.translation.into(),
            rotation: Quat::from_array(node.rotation),
            scale: node.scale.into(),
        }
        .to_matrix();
        let mut parent = node.parent;
        while let Some(index) = parent {
            let parent_node = &model.nodes[index as usize];
            matrix = Transform {
                translation: parent_node.translation.into(),
                rotation: Quat::from_array(parent_node.rotation),
                scale: parent_node.scale.into(),
            }
            .to_matrix()
                * matrix;
            parent = parent_node.parent;
        }
        for primitive in &model.meshes[node.mesh.unwrap() as usize].primitives {
            for &position in &primitive.positions {
                let point = matrix.transform_point3(position.into());
                min = min.min(point);
                max = max.max(point);
            }
        }
    }
    ensure!(
        min.is_finite() && max.is_finite() && max.y > min.y,
        "Invalid model bounds"
    );
    let textures = std::thread::scope(|scope| {
        let handles: Vec<_> = model
            .textures
            .iter()
            .map(|texture| {
                scope.spawn(move || {
                    let format = match texture.format {
                        vca::ImageFormat::Png => image::ImageFormat::Png,
                        vca::ImageFormat::Jpeg => image::ImageFormat::Jpeg,
                    };
                    let rgba =
                        image::load_from_memory_with_format(&texture.bytes, format)?.to_rgba8();
                    Ok::<_, anyhow::Error>(CachedTexture {
                        width: rgba.width(),
                        height: rgba.height(),
                        rgba: rgba.into_raw(),
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("Texture decode thread panicked"))?
            })
            .collect::<Result<Vec<_>>>()
    })?;
    let materials = model
        .materials
        .iter()
        .map(|material| {
            let (metallic, roughness) = match &material.shading {
                vca::Shading::PhysicallyBased(pbr) => (pbr.metallic, pbr.roughness),
                _ => (0.0, 0.85),
            };
            CachedMaterial {
                base_color: material.base_color,
                alpha: material.alpha.clone(),
                metallic,
                roughness,
                double_sided: material.double_sided,
                unlit: matches!(material.shading, vca::Shading::Unlit),
                base_color_texture: material.base_color_texture.as_ref().map(|b| b.texture),
                emissive_texture: material.emissive_texture.as_ref().map(|b| b.texture),
            }
        })
        .collect();
    let nodes = model
        .nodes
        .iter()
        .map(|node| CachedNode {
            name: node.name.clone(),
            parent: node.parent,
            translation: node.translation,
            rotation: node.rotation,
            scale: node.scale,
            mesh: node.mesh,
            skin: node.skin,
        })
        .collect();
    let humanoid = model
        .humanoid
        .iter()
        .map(|binding| {
            let bone: HumanBoneName = serde_json::from_value(serde_json::to_value(binding.bone)?)?;
            Ok((binding.node, bone))
        })
        .collect::<Result<Vec<_>>>()?;
    let skins = model
        .skins
        .iter()
        .map(|skin| CachedSkin {
            joints: skin.joints.clone(),
            inverse_bind_matrices: skin.inverse_bind_matrices.clone(),
        })
        .collect();
    let mut meshes = Vec::with_capacity(model.meshes.len());
    for mesh in &model.meshes {
        let mut primitives = Vec::with_capacity(mesh.primitives.len());
        for primitive in &mesh.primitives {
            let topology = match primitive.topology {
                vca::Topology::Points => PrimitiveTopology::PointList,
                vca::Topology::Lines => PrimitiveTopology::LineList,
                vca::Topology::LineStrip => PrimitiveTopology::LineStrip,
                vca::Topology::Triangles => PrimitiveTopology::TriangleList,
                vca::Topology::TriangleStrip => PrimitiveTopology::TriangleStrip,
            };
            let joints = primitive
                .joints
                .as_ref()
                .map(|joints| {
                    ensure!(
                        joints.iter().flatten().all(|&v| v <= u16::MAX.into()),
                        "Skin index exceeds renderer limit"
                    );
                    Ok(joints
                        .iter()
                        .map(|row| row.map(|index| index as u16))
                        .collect())
                })
                .transpose()?;
            let targets: Vec<_> = primitive
                .morph_targets
                .iter()
                .enumerate()
                .filter(|(_, target)| {
                    [&target.positions, &target.normals, &target.tangents]
                        .into_iter()
                        .flatten()
                        .flatten()
                        .any(|delta| *delta != [0.; 3])
                })
                .collect();
            let morph_target_indices = targets.iter().map(|&(i, _)| i as u32).collect();
            let mut morph_deltas = Vec::with_capacity(targets.len() * primitive.positions.len());
            for &(_, target) in &targets {
                let delta = |stream: &Option<Vec<[f32; 3]>>, index| {
                    stream
                        .as_ref()
                        .map_or(Vec3::ZERO, |values| Vec3::from(values[index]))
                };
                morph_deltas.extend((0..primitive.positions.len()).map(|index| {
                    MorphAttributes::new(
                        delta(&target.positions, index),
                        delta(&target.normals, index),
                        delta(&target.tangents, index),
                    )
                }));
            }
            primitives.push(CachedPrimitive {
                topology,
                material: primitive.material,
                positions: primitive.positions.clone(),
                normals: primitive.normals.clone(),
                uvs: primitive.tex_coords.first().cloned(),
                indices: primitive.indices.clone(),
                joints,
                weights: primitive.weights.clone(),
                morph_target_indices,
                morph_deltas,
            });
        }
        meshes.push(CachedMesh {
            morph_weights: mesh.morph_weights.clone(),
            primitives,
        });
    }
    Ok(CachedModel {
        center: (min + max) * 0.5,
        extent: max - min,
        textures,
        materials,
        nodes,
        humanoid,
        skins,
        meshes,
        expressions: model.expressions.clone(),
        append_constraints: model.append_constraints.clone(),
        node_evaluation: model.nodes.iter().map(|n| n.evaluation).collect(),
        physics: model.physics.clone(),
    })
}

pub(super) fn write(path: &Path, model: &CachedModel) -> Result<()> {
    let mut out = Vec::with_capacity(4 * 1024 * 1024);
    out.extend_from_slice(MAGIC);
    push_f32_slice(&mut out, &model.center.to_array());
    push_f32_slice(&mut out, &model.extent.to_array());

    push_u32(&mut out, model.textures.len() as u32);
    for texture in &model.textures {
        push_u32(&mut out, texture.width);
        push_u32(&mut out, texture.height);
        push_u32(&mut out, texture.rgba.len() as u32);
        out.extend_from_slice(&texture.rgba);
    }

    push_u32(&mut out, model.materials.len() as u32);
    for material in &model.materials {
        push_f32_slice(&mut out, &material.base_color);
        match material.alpha {
            vca::Alpha::Opaque => {
                out.push(0);
                push_f32(&mut out, 0.5);
            }
            vca::Alpha::Blend => {
                out.push(1);
                push_f32(&mut out, 0.5);
            }
            vca::Alpha::Mask { cutoff } => {
                out.push(2);
                push_f32(&mut out, cutoff);
            }
        }
        push_f32(&mut out, material.metallic);
        push_f32(&mut out, material.roughness);
        out.push(u8::from(material.double_sided));
        out.push(u8::from(material.unlit));
        push_i32(
            &mut out,
            material.base_color_texture.map_or(-1, |v| v as i32),
        );
        push_i32(&mut out, material.emissive_texture.map_or(-1, |v| v as i32));
    }

    push_u32(&mut out, model.nodes.len() as u32);
    for node in &model.nodes {
        let name = node.name.as_deref().unwrap_or("").as_bytes();
        ensure!(name.len() <= 65_536, "Cached node name is too long");
        push_u32(&mut out, name.len() as u32);
        out.extend_from_slice(name);
        push_i32(&mut out, node.parent.map_or(-1, |v| v as i32));
        push_f32_slice(&mut out, &node.translation);
        push_f32_slice(&mut out, &node.rotation);
        push_f32_slice(&mut out, &node.scale);
        push_i32(&mut out, node.mesh.map_or(-1, |v| v as i32));
        push_i32(&mut out, node.skin.map_or(-1, |v| v as i32));
    }

    push_u32(&mut out, model.humanoid.len() as u32);
    for (node, bone) in &model.humanoid {
        push_u32(&mut out, *node);
        let json = serde_json::to_vec(bone)?;
        push_u32(&mut out, json.len() as u32);
        out.extend_from_slice(&json);
    }

    push_u32(&mut out, model.skins.len() as u32);
    for skin in &model.skins {
        push_u32(&mut out, skin.joints.len() as u32);
        for &joint in &skin.joints {
            push_u32(&mut out, joint);
        }
        for matrix in &skin.inverse_bind_matrices {
            push_f32_slice(&mut out, matrix);
        }
    }

    push_u32(&mut out, model.meshes.len() as u32);
    for mesh in &model.meshes {
        push_u32(&mut out, mesh.morph_weights.len() as u32);
        push_f32_slice(&mut out, &mesh.morph_weights);
        push_u32(&mut out, mesh.primitives.len() as u32);
        for primitive in &mesh.primitives {
            out.push(match primitive.topology {
                PrimitiveTopology::PointList => 0,
                PrimitiveTopology::LineList => 1,
                PrimitiveTopology::LineStrip => 2,
                PrimitiveTopology::TriangleList => 3,
                PrimitiveTopology::TriangleStrip => 4,
            });
            push_i32(&mut out, primitive.material.map_or(-1, |v| v as i32));
            push_u32(&mut out, primitive.positions.len() as u32);
            for pos in &primitive.positions {
                push_f32_slice(&mut out, pos);
            }
            if let Some(normals) = &primitive.normals {
                out.push(1);
                for normal in normals {
                    push_f32_slice(&mut out, normal);
                }
            } else {
                out.push(0);
            }
            if let Some(uvs) = &primitive.uvs {
                out.push(1);
                for uv in uvs {
                    push_f32_slice(&mut out, uv);
                }
            } else {
                out.push(0);
            }
            if let Some(indices) = &primitive.indices {
                push_u32(&mut out, indices.len() as u32);
                for &index in indices {
                    push_u32(&mut out, index);
                }
            } else {
                push_u32(&mut out, 0);
            }
            if let (Some(joints), Some(weights)) = (&primitive.joints, &primitive.weights) {
                out.push(1);
                for joint in joints {
                    for &index in joint {
                        out.extend_from_slice(&index.to_le_bytes());
                    }
                }
                for weight in weights {
                    push_f32_slice(&mut out, weight);
                }
            } else {
                out.push(0);
            }
            push_u32(&mut out, primitive.morph_target_indices.len() as u32);
            for &index in &primitive.morph_target_indices {
                push_u32(&mut out, index);
            }
            for delta in &primitive.morph_deltas {
                push_f32_slice(&mut out, &delta.position.to_array());
                push_f32_slice(&mut out, &delta.normal.to_array());
                push_f32_slice(&mut out, &delta.tangent.to_array());
            }
        }
    }

    let expressions = serde_json::to_vec(&model.expressions)?;
    ensure!(
        expressions.len() <= 16 * 1024 * 1024,
        "Cached expressions exceed size limit"
    );
    push_u32(&mut out, expressions.len() as u32);
    out.extend_from_slice(&expressions);
    let constraints = serde_json::to_vec(&model.append_constraints)?;
    ensure!(
        constraints.len() <= 4 * 1024 * 1024,
        "Cached append constraints exceed size limit"
    );
    push_u32(&mut out, constraints.len() as u32);
    out.extend_from_slice(&constraints);
    let eval_meta = serde_json::to_vec(&model.node_evaluation)?;
    ensure!(
        eval_meta.len() <= 4 * 1024 * 1024,
        "Cached evaluation metadata exceeds size limit"
    );
    push_u32(&mut out, eval_meta.len() as u32);
    out.extend_from_slice(&eval_meta);
    let physics = serde_json::to_vec(&model.physics)?;
    ensure!(
        physics.len() <= 8 * 1024 * 1024,
        "Cached physics metadata exceeds size limit"
    );
    push_u32(&mut out, physics.len() as u32);
    out.extend_from_slice(&physics);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp = path.with_extension(format!("{}.{unique}.tmp", std::process::id()));
    if let Err(error) = std::fs::write(&temp, &out).and_then(|()| std::fs::rename(&temp, path)) {
        let _ = std::fs::remove_file(temp);
        return Err(error.into());
    }
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<CachedModel> {
    let bytes = std::fs::read(path)?;
    let mut reader = Reader {
        bytes: &bytes,
        pos: 0,
    };
    ensure!(reader.take(8)? == MAGIC, "Invalid cache magic");
    let center = Vec3::from_array(reader.f32_array()?);
    let extent = Vec3::from_array(reader.f32_array()?);
    ensure!(
        center.is_finite() && extent.is_finite() && extent.y > 0.0,
        "Invalid cached bounds"
    );

    let texture_count = reader.u32()? as usize;
    let mut textures = Vec::with_capacity(texture_count);
    for _ in 0..texture_count {
        let width = reader.u32()?;
        let height = reader.u32()?;
        let len = reader.u32()? as usize;
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| anyhow::anyhow!("Texture dimensions overflow"))?;
        ensure!(len == expected, "Corrupt cached texture size");
        let rgba = reader.take(len)?.to_vec();
        textures.push(CachedTexture {
            width,
            height,
            rgba,
        });
    }

    let material_count = reader.u32()? as usize;
    let mut materials = Vec::with_capacity(material_count);
    for _ in 0..material_count {
        let base_color = reader.f32_array()?;
        let alpha_kind = reader.u8()?;
        let cutoff = reader.f32()?;
        let alpha = match alpha_kind {
            0 => vca::Alpha::Opaque,
            1 => vca::Alpha::Blend,
            2 => vca::Alpha::Mask { cutoff },
            _ => bail!("Invalid cached alpha mode"),
        };
        let metallic = reader.f32()?;
        let roughness = reader.f32()?;
        let double_sided = reader.u8()? != 0;
        let unlit = reader.u8()? != 0;
        let base_color_texture = reader.opt_u32(texture_count)?;
        let emissive_texture = reader.opt_u32(texture_count)?;
        materials.push(CachedMaterial {
            base_color,
            alpha,
            metallic,
            roughness,
            double_sided,
            unlit,
            base_color_texture,
            emissive_texture,
        });
    }

    let node_count = reader.u32()? as usize;
    let mut nodes = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let name_len = reader.u32()? as usize;
        ensure!(name_len <= 65_536, "Cached node name is too long");
        let name = std::str::from_utf8(reader.take(name_len)?)?;
        let name = (!name.is_empty()).then(|| name.to_owned());
        let parent = reader.opt_u32(node_count)?;
        let translation = reader.f32_array()?;
        let rotation = reader.f32_array()?;
        let scale = reader.f32_array()?;
        let mesh = reader.opt_u32_unbounded()?;
        let skin = reader.opt_u32_unbounded()?;
        nodes.push(CachedNode {
            name,
            parent,
            translation,
            rotation,
            scale,
            mesh,
            skin,
        });
    }

    let humanoid_count = reader.u32()? as usize;
    let mut humanoid = Vec::with_capacity(humanoid_count);
    for _ in 0..humanoid_count {
        let node = reader.u32()?;
        ensure!((node as usize) < node_count, "Invalid humanoid node");
        let len = reader.u32()? as usize;
        let bone: HumanBoneName = serde_json::from_slice(reader.take(len)?)?;
        humanoid.push((node, bone));
    }

    let skin_count = reader.u32()? as usize;
    let mut skins = Vec::with_capacity(skin_count);
    for _ in 0..skin_count {
        let joint_count = reader.u32()? as usize;
        let mut joints = Vec::with_capacity(joint_count);
        for _ in 0..joint_count {
            let joint = reader.u32()?;
            ensure!((joint as usize) < node_count, "Invalid skin joint");
            joints.push(joint);
        }
        let mut inverse_bind_matrices = Vec::with_capacity(joint_count);
        for _ in 0..joint_count {
            inverse_bind_matrices.push(reader.f32_array()?);
        }
        skins.push(CachedSkin {
            joints,
            inverse_bind_matrices,
        });
    }

    let mesh_count = reader.u32()? as usize;
    let mut meshes = Vec::with_capacity(mesh_count);
    for _ in 0..mesh_count {
        let weight_count = reader.u32()? as usize;
        let mut morph_weights = Vec::with_capacity(weight_count);
        for _ in 0..weight_count {
            morph_weights.push(reader.f32()?);
        }
        let prim_count = reader.u32()? as usize;
        let mut primitives = Vec::with_capacity(prim_count);
        for _ in 0..prim_count {
            let topology = match reader.u8()? {
                0 => PrimitiveTopology::PointList,
                1 => PrimitiveTopology::LineList,
                2 => PrimitiveTopology::LineStrip,
                3 => PrimitiveTopology::TriangleList,
                4 => PrimitiveTopology::TriangleStrip,
                _ => bail!("Invalid cached topology"),
            };
            let material = reader.opt_u32(material_count)?;
            let vert_count = reader.u32()? as usize;
            let mut positions = Vec::with_capacity(vert_count);
            for _ in 0..vert_count {
                positions.push(reader.f32_array()?);
            }
            let normals = if reader.u8()? != 0 {
                let mut values = Vec::with_capacity(vert_count);
                for _ in 0..vert_count {
                    values.push(reader.f32_array()?);
                }
                Some(values)
            } else {
                None
            };
            let uvs = if reader.u8()? != 0 {
                let mut values = Vec::with_capacity(vert_count);
                for _ in 0..vert_count {
                    values.push(reader.f32_array()?);
                }
                Some(values)
            } else {
                None
            };
            let index_count = reader.u32()? as usize;
            let indices = if index_count > 0 {
                let mut values = Vec::with_capacity(index_count);
                for _ in 0..index_count {
                    values.push(reader.u32()?);
                }
                Some(values)
            } else {
                None
            };
            let (joints, weights) = if reader.u8()? != 0 {
                let mut j = Vec::with_capacity(vert_count);
                for _ in 0..vert_count {
                    j.push([reader.u16()?, reader.u16()?, reader.u16()?, reader.u16()?]);
                }
                let mut w = Vec::with_capacity(vert_count);
                for _ in 0..vert_count {
                    w.push(reader.f32_array()?);
                }
                (Some(j), Some(w))
            } else {
                (None, None)
            };
            let morph_count = reader.u32()? as usize;
            let mut morph_target_indices = Vec::with_capacity(morph_count);
            for _ in 0..morph_count {
                let index = reader.u32()?;
                ensure!(
                    (index as usize) < weight_count,
                    "Invalid morph weight index"
                );
                morph_target_indices.push(index);
            }
            let delta_count = morph_count
                .checked_mul(vert_count)
                .ok_or_else(|| anyhow::anyhow!("Morph delta count overflow"))?;
            let mut morph_deltas = Vec::with_capacity(delta_count);
            for _ in 0..delta_count {
                morph_deltas.push(MorphAttributes::new(
                    Vec3::from_array(reader.f32_array()?),
                    Vec3::from_array(reader.f32_array()?),
                    Vec3::from_array(reader.f32_array()?),
                ));
            }
            primitives.push(CachedPrimitive {
                topology,
                material,
                positions,
                normals,
                uvs,
                indices,
                joints,
                weights,
                morph_target_indices,
                morph_deltas,
            });
        }
        meshes.push(CachedMesh {
            morph_weights,
            primitives,
        });
    }
    let expression_len = reader.u32()? as usize;
    ensure!(
        expression_len <= 16 * 1024 * 1024,
        "Cached expressions exceed size limit"
    );
    let expressions: Vec<vca::Expression> = serde_json::from_slice(reader.take(expression_len)?)?;
    for expression in &expressions {
        ensure!(
            !expression.name.is_empty() && expression.name.len() <= 1024,
            "Invalid cached expression name"
        );
        for binding in &expression.morphs {
            let node = nodes
                .get(binding.node as usize)
                .ok_or_else(|| anyhow::anyhow!("Invalid cached expression node"))?;
            let mesh = node
                .mesh
                .and_then(|index| meshes.get(index as usize))
                .ok_or_else(|| anyhow::anyhow!("Invalid cached expression mesh"))?;
            ensure!(
                (binding.target as usize) < mesh.morph_weights.len() && binding.weight.is_finite(),
                "Invalid cached expression target"
            );
        }
    }
    let constraints_len = reader.u32()? as usize;
    ensure!(
        constraints_len <= 4 * 1024 * 1024,
        "Cached append constraints exceed size limit"
    );
    let append_constraints: Vec<vca::AppendConstraint> =
        serde_json::from_slice(reader.take(constraints_len)?)?;
    for c in &append_constraints {
        ensure!(
            (c.target as usize) < nodes.len()
                && (c.source as usize) < nodes.len()
                && c.ratio.is_finite(),
            "Invalid cached append constraint"
        );
    }
    let eval_len = reader.u32()? as usize;
    ensure!(
        eval_len <= 4 * 1024 * 1024,
        "Cached evaluation metadata exceeds size limit"
    );
    let node_evaluation: Vec<Option<vca::BoneEvaluationMetadata>> =
        serde_json::from_slice(reader.take(eval_len)?)?;
    let physics_len = reader.u32()? as usize;
    ensure!(
        physics_len <= 8 * 1024 * 1024,
        "Cached physics metadata exceeds size limit"
    );
    let physics: Option<vca::PhysicsMetadata> = serde_json::from_slice(reader.take(physics_len)?)?;
    ensure!(reader.pos == bytes.len(), "Trailing bytes in model cache");
    Ok(CachedModel {
        center,
        extent,
        textures,
        materials,
        nodes,
        humanoid,
        skins,
        meshes,
        expressions,
        append_constraints,
        node_evaluation,
        physics,
    })
}

pub(super) fn image_from_cached(texture: CachedTexture) -> Image {
    Image::new(
        Extent3d {
            width: texture.width,
            height: texture.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texture.rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub(super) fn mesh_from_cached(primitive: CachedPrimitive) -> Result<Mesh> {
    let mut mesh = Mesh::new(primitive.topology, RenderAssetUsages::MAIN_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, primitive.positions);
    if let Some(normals) = primitive.normals {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    }
    if let Some(uv) = primitive.uvs {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    }
    if let Some(indices) = primitive.indices {
        mesh.insert_indices(Indices::U32(indices));
    }
    if let (Some(joints), Some(weights)) = (primitive.joints, primitive.weights) {
        if joints.is_empty() {
            bail!("Empty skinned mesh");
        }
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
        mesh.generate_skinned_mesh_bounds()?;
    }
    if !primitive.morph_deltas.is_empty() {
        mesh.set_morph_targets(primitive.morph_deltas);
    }
    Ok(mesh)
}

pub(crate) fn spawn_cached(
    world: &mut World,
    model: CachedModel,
    lighting: crate::management::LightingTechnology,
) -> Result<Vec<Handle<Image>>> {
    spawn_cached_under(world, model, lighting, None)
}

pub(crate) fn spawn_cached_under(
    world: &mut World,
    model: CachedModel,
    lighting: crate::management::LightingTechnology,
    parent_root: Option<Entity>,
) -> Result<Vec<Handle<Image>>> {
    let expressions = model.expressions;
    let textures: Vec<_> = {
        let mut images = world.resource_mut::<Assets<Image>>();
        model
            .textures
            .into_iter()
            .map(|texture| images.add(image_from_cached(texture)))
            .collect()
    };
    let materials: Vec<_> = model
        .materials
        .into_iter()
        .map(|material| super::native_model::NativeMaterialSpec {
            base_color: material.base_color,
            alpha: material.alpha,
            metallic: material.metallic,
            roughness: material.roughness,
            double_sided: material.double_sided,
            unlit: material.unlit,
            base_color_texture: material
                .base_color_texture
                .map(|index| textures[index as usize].clone()),
            emissive_texture: material
                .emissive_texture
                .map(|index| textures[index as usize].clone()),
        })
        .collect();
    let entities: Vec<_> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let mut entity = world.spawn((
                crate::app::animation::ModelNodeIndex(index as u32),
                Transform {
                    translation: node.translation.into(),
                    rotation: Quat::from_array(node.rotation),
                    scale: node.scale.into(),
                },
                Visibility::Inherited,
            ));
            if let Some(name) = &node.name {
                entity.insert(Name::new(name.clone()));
            }
            entity.id()
        })
        .collect();
    for (node, bone) in model.humanoid {
        world.entity_mut(entities[node as usize]).insert(bone);
    }
    if !model.append_constraints.is_empty() {
        let compiled_items: Vec<crate::app::animation::CompiledAppendConstraint> = model
            .append_constraints
            .iter()
            .filter_map(|c| {
                let target_node = model.nodes.get(c.target as usize)?;
                let source_node = model.nodes.get(c.source as usize)?;
                let meta = model
                    .node_evaluation
                    .get(c.target as usize)
                    .copied()
                    .flatten();
                Some(crate::app::animation::CompiledAppendConstraint {
                    target: *entities.get(c.target as usize)?,
                    source: *entities.get(c.source as usize)?,
                    target_rest_pos: Vec3::from_array(target_node.translation),
                    target_rest_rot: Quat::from_array(target_node.rotation),
                    source_rest_pos: Vec3::from_array(source_node.translation),
                    source_rest_rot: Quat::from_array(source_node.rotation),
                    ratio: c.ratio,
                    inherit_rotation: c.inherit_rotation,
                    inherit_translation: c.inherit_translation,
                    local: c.local,
                    deform_layer: meta.map_or(0, |m| m.deform_layer),
                    source_index: meta.map_or(c.target, |m| m.source_index),
                    after_physics: meta.is_some_and(|m| m.after_physics),
                })
            })
            .collect();
        let schedule = crate::app::animation::CompiledAppendSchedule::compile(compiled_items);
        if let Some(root_parent) = parent_root {
            world.entity_mut(root_parent).insert(schedule);
        } else {
            world.spawn(schedule);
        }
    }
    let skins: Vec<_> = model
        .skins
        .into_iter()
        .map(|skin| SkinnedMesh {
            joints: skin
                .joints
                .into_iter()
                .map(|joint| entities[joint as usize])
                .collect(),
            inverse_bindposes: world
                .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
                .add(SkinnedMeshInverseBindposes::from(
                    skin.inverse_bind_matrices
                        .into_iter()
                        .map(|matrix| Mat4::from_cols_array(&matrix))
                        .collect::<Vec<_>>(),
                )),
        })
        .collect();
    let default_spec = super::native_model::NativeMaterialSpec::default();
    let mut meshes = model.meshes.into_iter().map(Some).collect::<Vec<_>>();
    for (index, node) in model.nodes.iter().enumerate() {
        let entity = entities[index];
        if let Some(parent) = node.parent {
            world
                .entity_mut(entity)
                .insert(ChildOf(entities[parent as usize]));
        } else if let Some(root_parent) = parent_root {
            world.entity_mut(entity).insert(ChildOf(root_parent));
        }
        let Some(mesh) = node.mesh.and_then(|idx| meshes[idx as usize].take()) else {
            continue;
        };
        for primitive in mesh.primitives {
            let spec = primitive
                .material
                .map_or_else(|| default_spec.clone(), |id| materials[id as usize].clone());
            let target_indices = primitive.morph_target_indices.clone();
            let mut facial_bindings = Vec::new();
            for expression in &expressions {
                for binding in expression
                    .morphs
                    .iter()
                    .filter(|binding| binding.node as usize == index)
                {
                    if let Some(target) = target_indices
                        .iter()
                        .position(|&target| target == binding.target)
                    {
                        facial_bindings.push(bevy_vrm::extensions::ExpressionBinding {
                            names: vec![expression.name.clone()],
                            target,
                            weight: binding.weight,
                            binary: false,
                        });
                    }
                }
            }
            let skinned = primitive.joints.is_some() && primitive.weights.is_some();
            let geometry = world
                .resource_mut::<Assets<Mesh>>()
                .add(mesh_from_cached(primitive)?);
            let material_handle = super::native_model::build_material(world, &spec, lighting);
            let mut child = world.spawn((Mesh3d(geometry), Transform::IDENTITY, ChildOf(entity)));
            match material_handle {
                super::native_model::MaterialHandle::Mtoon(handle) => {
                    child.insert(MeshMaterial3d(handle));
                }
                super::native_model::MaterialHandle::Standard(handle) => {
                    child.insert(MeshMaterial3d(handle));
                }
            }
            child.insert(spec);
            if let Some(skin) = node.skin {
                child.insert(skins[skin as usize].clone());
                if skinned {
                    child.insert(bevy::camera::visibility::DynamicSkinnedMeshBounds);
                }
            }
            if !target_indices.is_empty() {
                child.insert(MeshMorphWeights::Value {
                    weights: target_indices
                        .into_iter()
                        .map(|idx| mesh.morph_weights[idx as usize])
                        .collect(),
                });
            }
            if !facial_bindings.is_empty() {
                child.insert(bevy_vrm::extensions::ExpressionBindings(facial_bindings));
            }
        }
    }
    Ok(textures)
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| anyhow::anyhow!("Unexpected EOF"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| anyhow::anyhow!("Unexpected EOF"))?;
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32_array<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.f32()?;
        }
        Ok(out)
    }
    fn opt_u32(&mut self, limit: usize) -> Result<Option<u32>> {
        let raw = self.i32()?;
        if raw < 0 {
            return Ok(None);
        }
        let val = raw as u32;
        ensure!((val as usize) < limit, "Cached index out of bounds");
        Ok(Some(val))
    }
    fn opt_u32_unbounded(&mut self) -> Result<Option<u32>> {
        let raw = self.i32()?;
        Ok((raw >= 0).then_some(raw as u32))
    }
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn push_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn push_f32_slice(out: &mut Vec<u8>, values: &[f32]) {
    for &value in values {
        push_f32(out, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_cache_round_trips_and_rejects_truncation() {
        let dir = std::env::temp_dir().join(format!("dcnc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("model.bin");
        let sample = CachedModel {
            center: Vec3::new(0.0, 0.8, 0.0),
            extent: Vec3::new(1.0, 1.6, 0.5),
            textures: vec![CachedTexture {
                width: 1,
                height: 1,
                rgba: vec![255, 128, 64, 255],
            }],
            materials: vec![CachedMaterial {
                base_color: [1.0, 0.9, 0.8, 1.0],
                alpha: vca::Alpha::Mask { cutoff: 0.25 },
                metallic: 0.0,
                roughness: 0.85,
                double_sided: true,
                unlit: false,
                base_color_texture: Some(0),
                emissive_texture: None,
            }],
            nodes: vec![CachedNode {
                name: Some("custom-bone".into()),
                parent: None,
                translation: [0.0, 0.8, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                mesh: Some(0),
                skin: Some(0),
            }],
            humanoid: vec![(0, HumanBoneName::Hips)],
            skins: vec![CachedSkin {
                joints: vec![0],
                inverse_bind_matrices: vec![[
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -0.8, 0.0, 1.0,
                ]],
            }],
            meshes: vec![CachedMesh {
                morph_weights: vec![0.0],
                primitives: vec![CachedPrimitive {
                    topology: PrimitiveTopology::TriangleList,
                    material: Some(0),
                    positions: vec![[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]],
                    normals: None,
                    uvs: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
                    indices: Some(vec![0, 1, 2]),
                    joints: Some(vec![[0, 0, 0, 0]; 3]),
                    weights: Some(vec![[1.0, 0.0, 0.0, 0.0]; 3]),
                    morph_target_indices: vec![0],
                    morph_deltas: vec![
                        MorphAttributes::new(Vec3::X * 0.1, Vec3::ZERO, Vec3::ZERO),
                        MorphAttributes::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO),
                        MorphAttributes::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO),
                    ],
                }],
            }],
            expressions: vec![vca::Expression {
                name: "あ".into(),
                morphs: vec![vca::MorphBinding {
                    node: 0,
                    target: 0,
                    weight: 1.0,
                }],
            }],
            append_constraints: vec![],
            node_evaluation: vec![None],
            physics: Some(vca::PhysicsMetadata {
                version: 1,
                rigid_bodies: vec![],
                joints: vec![],
                unsupported: vec![vca::UnsupportedPhysicsDefinition {
                    source_index: 0,
                    kind: vca::UnsupportedPhysicsKind::SoftBody,
                    name: "cloth".into(),
                    reason: "unsupported".into(),
                }],
            }),
        };
        write(&file, &sample).unwrap();
        assert_eq!(read_bounds(&file).unwrap(), (sample.center, sample.extent));
        let restored = read(&file).unwrap();
        assert_eq!(restored.nodes[0].name.as_deref(), Some("custom-bone"));
        assert_eq!(restored.textures[0].rgba, vec![255, 128, 64, 255]);
        assert_eq!(restored.meshes[0].primitives[0].morph_deltas.len(), 3);
        assert_eq!(restored.expressions[0].name, "あ");
        assert_eq!(restored.physics, sample.physics);

        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, &bytes[..bytes.len() - 4]).unwrap();
        assert!(read(&file).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
