use crate::*;
use anyhow::{Context, Result, ensure};
use std::collections::HashSet;

pub fn validate(asset: &Asset) -> Result<()> {
    relationships(asset)?;
    crate::codec::tree(asset)?;
    Ok(())
}

pub(crate) fn relationships(asset: &Asset) -> Result<()> {
    ensure!(
        asset.model.is_some() || !asset.clips.is_empty(),
        "Empty asset"
    );
    if let Some(model) = &asset.model {
        validate_model(model)?;
    }
    unique(asset.clips.iter().map(|clip| clip.id.as_str()), "clip ID")?;
    for clip in &asset.clips {
        validate_clip(clip).with_context(|| format!("clip {}", clip.id))?;
    }
    Ok(())
}

fn validate_clip(clip: &Clip) -> Result<()> {
    ensure!(
        !clip.id.trim().is_empty() && !clip.name.trim().is_empty(),
        "Missing clip ID or name"
    );
    ensure!(
        clip.duration.is_finite()
            && clip.duration > 0.0
            && clip.times.len() >= 2
            && clip.times.first() == Some(&0.0)
            && clip.times.last() == Some(&clip.duration)
            && clip.times.windows(2).all(|pair| pair[0] < pair[1]),
        "Invalid clip timeline"
    );
    ensure!(
        !clip.tracks.is_empty() && clip.times.len().saturating_mul(clip.tracks.len()) <= 1_000_000,
        "Invalid clip sample count"
    );
    ensure!(
        clip.authored_heading_degrees
            .is_none_or(|angle| angle.abs() <= 360.0),
        "Invalid authored heading"
    );
    let mut rotations = HashSet::new();
    let mut hips = false;
    for track in &clip.tracks {
        match track {
            SampledTrack::Rotation {
                bone,
                rotations: samples,
            } => {
                ensure!(rotations.insert(*bone), "Duplicate rotation track");
                ensure!(
                    samples.len() == clip.times.len() && samples.iter().all(unit_rotation),
                    "Invalid rotation samples"
                );
            }
            SampledTrack::Hips { offsets } => {
                ensure!(
                    !hips && offsets.len() == clip.times.len(),
                    "Invalid hips offsets"
                );
                hips = true;
            }
        }
    }
    Ok(())
}

fn validate_model(model: &Model) -> Result<()> {
    ensure!(
        !model.nodes.is_empty() && !model.meshes.is_empty(),
        "Model needs nodes and meshes"
    );
    ensure!(
        model.nodes.iter().any(|node| node.mesh.is_some()),
        "Model has no mesh instances"
    );
    validate_hierarchy(&model.nodes)?;
    for skin in &model.skins {
        ensure!(
            !skin.joints.is_empty() && skin.joints.len() == skin.inverse_bind_matrices.len(),
            "Invalid skin joint palette"
        );
        unique(skin.joints.iter().copied(), "skin joint")?;
        for &joint in &skin.joints {
            get(&model.nodes, joint, "skin joint node")?;
        }
    }
    for node in &model.nodes {
        ensure!(unit_rotation(&node.rotation), "Invalid node rotation");
        match node.mesh {
            Some(index) => {
                validate_instance(node, get(&model.meshes, index, "node mesh")?, &model.skins)?
            }
            None => ensure!(
                node.skin.is_none() && node.morph_weights.is_none() && node.first_person.is_none(),
                "Mesh properties require a mesh"
            ),
        }
    }
    for mesh in &model.meshes {
        ensure!(!mesh.primitives.is_empty(), "Mesh has no primitives");
        for primitive in &mesh.primitives {
            validate_primitive(primitive, model)?;
            ensure!(
                primitive.morph_targets.len() == mesh.morph_weights.len(),
                "Morph count differs from mesh defaults"
            );
        }
    }
    for texture in &model.textures {
        let signature: &[u8] = match texture.format {
            ImageFormat::Png => b"\x89PNG\r\n\x1a\n",
            ImageFormat::Jpeg => b"\xff\xd8\xff",
        };
        ensure!(
            texture.bytes.starts_with(signature),
            "Embedded image signature does not match its format"
        );
    }
    for material in &model.materials {
        for binding in texture_bindings(material) {
            get(&model.textures, binding.texture, "material texture")?;
        }
        if let Alpha::Mask { cutoff } = material.alpha {
            ensure!((0.0..=1.0).contains(&cutoff), "Invalid alpha cutoff");
        }
    }
    unique(
        model.humanoid.iter().map(|binding| binding.bone),
        "humanoid bone",
    )?;
    unique(
        model.humanoid.iter().map(|binding| binding.node),
        "humanoid node",
    )?;
    for binding in &model.humanoid {
        get(&model.nodes, binding.node, "humanoid node")?;
    }
    unique(
        model
            .expressions
            .iter()
            .map(|expression| expression.name.as_str()),
        "expression name",
    )?;
    for expression in &model.expressions {
        ensure!(
            !expression.name.trim().is_empty() && !expression.morphs.is_empty(),
            "Empty expression"
        );
        unique(
            expression
                .morphs
                .iter()
                .map(|binding| (binding.node, binding.target)),
            "expression target",
        )?;
        for binding in &expression.morphs {
            let node = get(&model.nodes, binding.node, "expression node")?;
            let mesh = get(
                &model.meshes,
                node.mesh.context("Expression node has no mesh")?,
                "expression mesh",
            )?;
            get(
                &mesh.morph_weights,
                binding.target,
                "expression morph target",
            )?;
            ensure!(
                (0.0..=1.0).contains(&binding.weight),
                "Invalid expression weight"
            );
        }
    }
    for chain in &model.spring_chains {
        ensure!(!chain.joints.is_empty(), "Empty spring chain");
        unique(chain.joints.iter().map(|joint| joint.node), "spring joint")?;
        for joint in &chain.joints {
            get(&model.nodes, joint.node, "spring node")?;
            if let Some(tail) = joint.tail_node {
                get(&model.nodes, tail, "spring tail node")?;
                ensure!(joint.node != tail, "Spring tail references itself");
            }
            ensure!(
                (0.0..=1.0).contains(&joint.drag) && joint.hit_radius >= 0.0,
                "Invalid spring drag or radius"
            );
        }
    }
    if let Some(physics) = &model.physics {
        validate_physics(model, physics)?;
    }
    Ok(())
}

fn validate_physics(model: &Model, physics: &PhysicsMetadata) -> Result<()> {
    ensure!(
        physics.version == 1,
        "Unsupported physics metadata version {}",
        physics.version
    );
    unique(
        physics.rigid_bodies.iter().map(|body| body.source_index),
        "rigid body source index",
    )?;
    unique(
        physics.joints.iter().map(|joint| joint.source_index),
        "physics joint source index",
    )?;
    for body in &physics.rigid_bodies {
        if let Some(node) = body.node {
            get(&model.nodes, node, "rigid body node")?;
        }
        ensure!(
            body.group < 16 && body.non_collision_mask <= u16::MAX as u32,
            "Invalid rigid body collision group or mask"
        );
        ensure!(
            body.size.iter().all(|v| v.is_finite() && *v >= 0.0)
                && body.position.iter().all(|v| v.is_finite())
                && body.rotation.iter().all(|v| v.is_finite())
                && body.mass.is_finite()
                && body.mass >= 0.0
                && body.linear_damping.is_finite()
                && body.linear_damping >= 0.0
                && body.angular_damping.is_finite()
                && body.angular_damping >= 0.0
                && body.restitution.is_finite()
                && body.restitution >= 0.0
                && body.friction.is_finite()
                && body.friction >= 0.0,
            "Invalid rigid body parameters"
        );
    }
    for joint in &physics.joints {
        get(&physics.rigid_bodies, joint.body_a, "joint body A")?;
        get(&physics.rigid_bodies, joint.body_b, "joint body B")?;
        ensure!(
            joint.body_a != joint.body_b,
            "Physics joint references itself"
        );
        ensure!(
            joint.position.iter().all(|v| v.is_finite())
                && joint.rotation.iter().all(|v| v.is_finite())
                && joint.linear_lower.iter().all(|v| v.is_finite())
                && joint.linear_upper.iter().all(|v| v.is_finite())
                && joint.angular_lower.iter().all(|v| v.is_finite())
                && joint.angular_upper.iter().all(|v| v.is_finite())
                && joint.linear_spring.iter().all(|v| v.is_finite())
                && joint.angular_spring.iter().all(|v| v.is_finite()),
            "Invalid physics joint parameters"
        );
    }
    Ok(())
}

fn validate_primitive(primitive: &Primitive, model: &Model) -> Result<()> {
    let vertices = primitive.positions.len();
    let count = primitive.indices.as_ref().map_or(vertices, Vec::len);
    let valid_count = match primitive.topology {
        Topology::Points => count > 0,
        Topology::Lines => count >= 2 && count.is_multiple_of(2),
        Topology::LineStrip => count >= 2,
        Topology::Triangles => count >= 3 && count.is_multiple_of(3),
        Topology::TriangleStrip => count >= 3,
    };
    ensure!(
        valid_count
            && primitive
                .indices
                .iter()
                .flatten()
                .all(|&index| (index as usize) < vertices),
        "Invalid primitive element count or index"
    );
    let optional_counts = [
        primitive.normals.as_ref().map(Vec::len),
        primitive.tangents.as_ref().map(Vec::len),
        primitive.colors.as_ref().map(Vec::len),
        primitive.joints.as_ref().map(Vec::len),
        primitive.weights.as_ref().map(Vec::len),
    ];
    ensure!(
        optional_counts
            .into_iter()
            .flatten()
            .chain(primitive.tex_coords.iter().map(Vec::len))
            .all(|count| count == vertices),
        "Vertex attribute count differs from position count"
    );
    ensure!(
        primitive.joints.is_some() == primitive.weights.is_some(),
        "Joint and weight streams must be paired"
    );
    if let Some(weights) = &primitive.weights {
        ensure!(
            weights.iter().all(|weights| weights.iter().all(|value| *value >= 0.0)
                && matches!(weights.iter().sum::<f32>(), sum if sum == 0.0 || (sum - 1.0).abs() <= 0.01)),
            "Invalid skin weights"
        );
    }
    for morph in &primitive.morph_targets {
        let counts = [
            morph.positions.as_ref().map(Vec::len),
            morph.normals.as_ref().map(Vec::len),
            morph.tangents.as_ref().map(Vec::len),
        ];
        ensure!(
            counts.iter().any(Option::is_some)
                && counts.into_iter().flatten().all(|count| count == vertices),
            "Invalid morph deltas"
        );
    }
    if let Some(index) = primitive.material {
        let material = get(&model.materials, index, "primitive material")?;
        for binding in texture_bindings(material) {
            get(
                &primitive.tex_coords,
                binding.tex_coord,
                "texture coordinate set",
            )?;
        }
    }
    Ok(())
}

fn validate_instance(node: &Node, mesh: &Mesh, skins: &[Skin]) -> Result<()> {
    ensure!(
        node.morph_weights
            .as_ref()
            .is_none_or(|weights| weights.len() == mesh.morph_weights.len()),
        "Invalid instance morph weights"
    );
    if let Some(index) = node.skin {
        let skin = get(skins, index, "node skin")?;
        for primitive in &mesh.primitives {
            let joints = primitive
                .joints
                .as_ref()
                .context("Skinned primitive needs joint indices")?;
            ensure!(
                joints
                    .iter()
                    .flatten()
                    .all(|index| (*index as usize) < skin.joints.len()),
                "Joint index exceeds skin palette"
            );
        }
    }
    Ok(())
}

fn validate_hierarchy(nodes: &[Node]) -> Result<()> {
    // Mark nodes as visiting or checked, keeping walks iterative even for long chains.
    let mut state = vec![0u8; nodes.len()];
    for index in 0..nodes.len() {
        let mut node = Some(index);
        let mut path = Vec::new();
        while let Some(current) = node {
            let visited = state.get_mut(current).context("Invalid parent node")?;
            ensure!(*visited != 1, "Node hierarchy contains a cycle");
            if *visited == 2 {
                break;
            }
            *visited = 1;
            path.push(current);
            node = nodes[current].parent.map(|value| value as usize);
        }
        for current in path {
            state[current] = 2;
        }
    }
    Ok(())
}

fn texture_bindings(material: &Material) -> impl Iterator<Item = &TextureBinding> {
    let shading = match &material.shading {
        Shading::Unlit => [None; 4],
        Shading::PhysicallyBased(pbr) => [
            pbr.metallic_roughness_texture.as_ref(),
            pbr.occlusion_texture.as_ref(),
            None,
            None,
        ],
        Shading::Toon(toon) => [
            toon.shade_texture.as_ref(),
            toon.shading_shift_texture.as_ref(),
            toon.matcap_texture.as_ref(),
            toon.rim_texture.as_ref(),
        ],
    };
    [
        material.base_color_texture.as_ref(),
        material.emissive_texture.as_ref(),
        material.normal_texture.as_ref(),
    ]
    .into_iter()
    .chain(shading)
    .flatten()
}

fn unit_rotation(value: &[f32; 4]) -> bool {
    (value.iter().map(|value| value * value).sum::<f32>() - 1.0).abs() <= 0.01
}

fn get<'a, T>(values: &'a [T], index: u32, label: &str) -> Result<&'a T> {
    values
        .get(index as usize)
        .with_context(|| format!("Invalid {label} index {index}"))
}

fn unique<T: Eq + std::hash::Hash>(values: impl IntoIterator<Item = T>, label: &str) -> Result<()> {
    let mut seen = HashSet::new();
    ensure!(
        values.into_iter().all(|value| seen.insert(value)),
        "Duplicate {label}"
    );
    Ok(())
}
