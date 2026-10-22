use anyhow::{Context, Result, ensure};
use bevy::{
    math::Mat4,
    mesh::{Mesh, VertexAttributeValues, skinning::SkinnedMesh},
};
use std::collections::{BTreeMap, BTreeSet};

/// Compacted joint indices and inverse bind poses, preserving geometry and vertex weights.
pub(crate) struct CompactSkin {
    pub(crate) mesh: Mesh,
    pub(crate) joints: Vec<bevy::prelude::Entity>,
    pub(crate) bindposes: Vec<Mat4>,
}

/// Remove unused joint-table entries, preserving every vertex influence and bind pose.
/// Some VRM exporters include hundreds of unrelated bones in each skin. Bevy's
/// GPU limit concerns the skin table, not the number of bones in the avatar.
pub(crate) fn compact(mesh: &Mesh, skin: &SkinnedMesh, bindposes: &[Mat4]) -> Result<CompactSkin> {
    let Some(VertexAttributeValues::Uint16x4(indices)) =
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
    else {
        anyhow::bail!("expected Uint16x4 skin joint indices");
    };
    let referenced: BTreeSet<u16> = indices.iter().flatten().copied().collect();
    ensure!(
        !referenced.is_empty() && referenced.len() <= 256,
        "skin references {} joints; Bevy supports 256 per mesh",
        referenced.len()
    );
    let mapping: BTreeMap<u16, u16> = referenced
        .iter()
        .copied()
        .enumerate()
        .map(|(new, old)| Ok((old, u16::try_from(new)?)))
        .collect::<Result<_>>()?;
    let mut joints = Vec::with_capacity(referenced.len());
    let mut poses = Vec::with_capacity(referenced.len());
    for index in referenced {
        joints.push(
            *skin
                .joints
                .get(usize::from(index))
                .context("vertex references missing skin joint")?,
        );
        poses.push(
            *bindposes
                .get(usize::from(index))
                .context("skin joint has no inverse bind pose")?,
        );
    }
    let remapped: Vec<[u16; 4]> = indices
        .iter()
        .map(|row| row.map(|index| mapping[&index]))
        .collect();
    let mut mesh = mesh.clone();
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(remapped),
    );
    mesh.generate_skinned_mesh_bounds()
        .context("recompute compacted skin bounds")?;
    Ok(CompactSkin {
        mesh,
        joints,
        bindposes: poses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        asset::RenderAssetUsages,
        mesh::{PrimitiveTopology, skinning::SkinnedMeshInverseBindposes},
        prelude::*,
    };
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Fixture {
        joint_count: u16,
        indices: Vec<[u16; 4]>,
        positions: Vec<[f32; 3]>,
        weights: Vec<[f32; 4]>,
        compacted_joint_count: usize,
    }

    #[test]
    fn sparse_skin_above_gpu_limit_preserves_every_influence() {
        let fixture: Fixture =
            serde_json::from_str(include_str!("tests/skin.json")).expect("valid skin fixture");
        let mut world = World::new();
        let joints: Vec<_> = (0..fixture.joint_count)
            .map(|_| world.spawn_empty().id())
            .collect();
        let poses: Vec<_> = (0..fixture.joint_count)
            .map(|index| Mat4::from_translation(Vec3::X * f32::from(index)))
            .collect();
        let skin = SkinnedMesh {
            joints,
            inverse_bindposes: Handle::<SkinnedMeshInverseBindposes>::default(),
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, fixture.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, fixture.weights);
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(fixture.indices.clone()),
        );
        let compacted = compact(&mesh, &skin, &poses).expect("valid sparse skin should compact");
        assert_eq!(compacted.joints.len(), fixture.compacted_joint_count);
        let Some(VertexAttributeValues::Uint16x4(remapped)) =
            compacted.mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
        else {
            panic!("joint indices must retain their type");
        };
        for (before, after) in fixture
            .indices
            .iter()
            .flatten()
            .zip(remapped.iter().flatten())
        {
            assert_eq!(
                skin.joints[usize::from(*before)],
                compacted.joints[usize::from(*after)]
            );
            assert_eq!(
                poses[usize::from(*before)],
                compacted.bindposes[usize::from(*after)]
            );
        }
        assert!(
            compact(&mesh, &skin, &poses[..1]).is_err(),
            "invalid bind poses must fail at the boundary"
        );
    }
}
