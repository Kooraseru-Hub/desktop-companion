use anyhow::{Context, Result, ensure};
use bevy::math::{Mat4, Vec3};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Retains a canonical asset path and inspected world-space framing bounds.
pub struct Model {
    pub path: PathBuf,
    pub center: Vec3,
    pub extent: Vec3,
}

/// Extracts VRM 0 humanoid nodes, bone bindings, and twist retention for the worker.
///
/// # Errors
/// Rejects unreadable assets, unsupported limits, duplicate parents, or malformed metadata.
pub fn motion_rig(path: &Path) -> Result<companion_plugin_api::motion::MotionRig> {
    use companion_plugin_api::motion::{MotionRig, RigBone, RigNode};
    let file = gltf::Gltf::open(path)?;
    let humanoid = file
        .extension_value("VRM")
        .and_then(|v| v.get("humanoid"))
        .context("live demo currently requires a VRM 0 Humanoid rig")?;
    let mut nodes: Vec<_> = file
        .nodes()
        .map(|node| {
            let (translation, rotation, scale) = node.transform().decomposed();
            RigNode {
                parent: -1,
                translation,
                rotation,
                scale,
            }
        })
        .collect();
    ensure!(nodes.len() <= 4096, "motion rig exceeds node budget");
    for node in file.nodes() {
        for child in node.children() {
            ensure!(
                nodes[child.index()].parent == -1,
                "motion rig has multiple parents"
            );
            nodes[child.index()].parent = node.index() as i32;
        }
    }
    let bones = humanoid
        .get("humanBones")
        .and_then(|v| v.as_array())
        .context("missing human bones")?
        .iter()
        .map(|bone| {
            ensure!(
                bone.get("useDefaultValues")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                "custom Humanoid limits are not supported by the live rig adapter"
            );
            Ok(RigBone {
                bone: canonical_vrm0_bone(bone["bone"].as_str().context("invalid human bone")?)
                    .into(),
                node: bone["node"].as_u64().context("invalid bone node")? as usize,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let twist = [
        "upperArmTwist",
        "lowerArmTwist",
        "upperLegTwist",
        "lowerLegTwist",
    ]
    .map(|name| humanoid.get(name).and_then(|v| v.as_f64()).unwrap_or(0.5) as f32);
    ensure!(
        twist
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
        "invalid Humanoid twist retention"
    );
    Ok(MotionRig {
        nodes,
        bones,
        twist,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vrm0 {
    spec_version: String,
    humanoid: Humanoid,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Humanoid {
    human_bones: Vec<Bone>,
}
#[derive(Deserialize)]
struct Bone {
    bone: String,
    node: usize,
}

fn canonical_vrm0_bone(name: &str) -> &str {
    match name {
        "leftThumbProximal" => "leftThumbMetacarpal",
        "leftThumbIntermediate" => "leftThumbProximal",
        "rightThumbProximal" => "rightThumbMetacarpal",
        "rightThumbIntermediate" => "rightThumbProximal",
        other => other,
    }
}

/// Inspects a bounded VRM asset and computes its world-space framing bounds.
///
/// # Errors
/// Rejects unreadable or oversized files and invalid hierarchy, metadata, or bounds.
pub fn inspect(path: &Path) -> Result<Model> {
    let path = path
        .canonicalize()
        .with_context(|| format!("opening model {}", path.display()))?;
    ensure!(
        std::fs::metadata(&path)?.len() <= 512 * 1024 * 1024,
        "model exceeds file budget"
    );
    let gltf = gltf::Gltf::open(&path).context("invalid VRM/glTF container")?;
    let document = &gltf.document;
    ensure!(
        document.extension_value("VRM").is_some() || document.extension_value("VRMC_vrm").is_some(),
        "asset has no VRM extension"
    );
    ensure!(document.nodes().len() <= 4096, "model exceeds node budget");
    let mut world = vec![Mat4::IDENTITY; document.nodes().len()];
    let mut visited = vec![false; document.nodes().len()];
    // Bound recursion and reject repeated ancestry before evaluating imported transforms.
    fn visit(
        node: gltf::Node<'_>,
        parent: Mat4,
        world: &mut [Mat4],
        visited: &mut [bool],
        depth: usize,
    ) -> Result<()> {
        ensure!(
            depth <= 128 && !visited[node.index()],
            "model hierarchy is cyclic, shared, or too deep"
        );
        visited[node.index()] = true;
        let matrix = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        ensure!(matrix.is_finite(), "non-finite model transform");
        world[node.index()] = matrix;
        for child in node.children() {
            visit(child, matrix, world, visited, depth + 1)?;
        }
        Ok(())
    }
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .context("model has no scene")?;
    for node in scene.nodes() {
        visit(node, Mat4::IDENTITY, &mut world, &mut visited, 0)?;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut primitives = 0;
    for node in document.nodes() {
        if let Some(mesh) = node.mesh() {
            for primitive in mesh.primitives() {
                let bounds = primitive.bounding_box();
                let lo = Vec3::from_array(bounds.min);
                let hi = Vec3::from_array(bounds.max);
                for x in [lo.x, hi.x] {
                    for y in [lo.y, hi.y] {
                        for z in [lo.z, hi.z] {
                            let point = world[node.index()].transform_point3(Vec3::new(x, y, z));
                            min = min.min(point);
                            max = max.max(point);
                        }
                    }
                }
                primitives += 1;
            }
        }
    }
    let extent = max - min;
    ensure!(
        min.is_finite() && max.is_finite() && extent.min_element() > 0.0,
        "model has invalid or empty bounds"
    );
    if let Some(extension) = document.extension_value("VRM") {
        let vrm: Vrm0 =
            serde_json::from_value(extension.clone()).context("invalid VRM 0 humanoid metadata")?;
        for bone in &vrm.humanoid.human_bones {
            ensure!(
                bone.node < world.len(),
                "invalid humanoid bone node index for {}",
                bone.bone
            );
        }
        eprintln!(
            "Model: VRM {}, {primitives} primitives, {} materials, bounds {min:?}..{max:?}; using authored rest pose",
            vrm.spec_version,
            document.materials().len()
        );
    } else {
        eprintln!(
            "Model: VRM 1.0, {primitives} primitives; using authored rest pose (T-pose not normalized)"
        );
    }
    Ok(Model {
        path,
        center: (min + max) * 0.5,
        extent,
    })
}

/// Bounded content probe for renamed GLB/JSON models; binary mesh payloads are not read.
pub fn probe(path: &Path) -> Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 20];
    if file.read(&mut header)? < 20 {
        return Ok(false);
    }
    let (offset, length) = if &header[..4] == b"glTF" {
        if &header[16..20] != b"JSON" {
            return Ok(false);
        }
        (20, u32::from_le_bytes(header[12..16].try_into()?) as u64)
    } else {
        (0, file.metadata()?.len())
    };
    if length > 16 * 1024 * 1024 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    let Ok(document) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(false);
    };
    Ok(document
        .get("extensions")
        .is_some_and(|e| e.get("VRM").is_some() || e.get("VRMC_vrm").is_some()))
}

/// Identifies missing external glTF dependencies before the renderer is invoked.
pub fn missing_dependencies(path: &Path) -> Result<Vec<PathBuf>> {
    let file = gltf::Gltf::open(path)?;
    let parent = path.parent().context("model has no parent")?;
    let mut missing = Vec::new();
    let mut inspect = |uri: &str| {
        if !uri.starts_with("data:") {
            let candidate = parent.join(uri);
            if !candidate.is_file() {
                missing.push(candidate);
            }
        }
    };
    for buffer in file.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            inspect(uri);
        }
    }
    for image in file.images() {
        if let gltf::image::Source::Uri { uri, .. } = image.source() {
            inspect(uri);
        }
    }
    Ok(missing)
}

/// Returns the bundled VRM humanoid joint mapping table.
pub fn joint_table() -> &'static companion_joints::MappingTable {
    static TABLE: std::sync::OnceLock<companion_joints::MappingTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        companion_joints::MappingTable::from_json_str(include_str!("joints.json"))
            .expect("bundled vrm/joints.json is valid")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vrm_joint_table_loads_and_maps_canonical_names() {
        let table = joint_table();
        assert_eq!(
            table.resolve_bone("hips"),
            Some(&companion_joints::JointId::Canonical(
                companion_joints::CanonicalJoint::Hips
            ))
        );
        assert_eq!(
            table.resolve_bone("leftUpperArm"),
            Some(&companion_joints::JointId::Canonical(
                companion_joints::CanonicalJoint::LeftUpperArm
            ))
        );
    }

    #[test]
    fn vrm0_thumbs_bind_to_canonical_renderer_bones_without_collisions() -> Result<()> {
        use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName;
        let names = [
            "leftThumbProximal",
            "leftThumbIntermediate",
            "leftThumbDistal",
            "rightThumbProximal",
            "rightThumbIntermediate",
            "rightThumbDistal",
            "hips",
        ];
        let mut bones = std::collections::HashSet::new();
        for name in names {
            let bone: HumanBoneName = serde_json::from_value(serde_json::Value::String(
                canonical_vrm0_bone(name).into(),
            ))?;
            assert!(bones.insert(bone));
        }
        assert!(bones.contains(&HumanBoneName::LeftThumbMetacarpal));
        assert!(bones.contains(&HumanBoneName::LeftThumbProximal));
        Ok(())
    }
}
