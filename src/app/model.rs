use anyhow::{Context, Result, ensure};
use bevy::math::{Mat4, Vec3};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub struct Model {
    pub path: PathBuf,
    pub center: Vec3,
    pub extent: Vec3,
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

pub fn inspect(path: &Path) -> Result<Model> {
    let path = path
        .canonicalize()
        .with_context(|| format!("opening model {}", path.display()))?;
    let gltf = gltf::Gltf::open(&path).context("invalid VRM/glTF container")?;
    let document = &gltf.document;
    ensure!(
        document.extension_value("VRM").is_some() || document.extension_value("VRMC_vrm").is_some(),
        "asset has no VRM extension"
    );
    let mut world = vec![Mat4::IDENTITY; document.nodes().len()];
    fn visit(node: gltf::Node<'_>, parent: Mat4, world: &mut [Mat4]) {
        let matrix = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        world[node.index()] = matrix;
        for child in node.children() {
            visit(child, matrix, world);
        }
    }
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .context("model has no scene")?;
    for node in scene.nodes() {
        visit(node, Mat4::IDENTITY, &mut world);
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
        for (upper, lower) in [
            ("leftUpperArm", "leftLowerArm"),
            ("rightUpperArm", "rightLowerArm"),
        ] {
            let position = |name: &str| -> Result<Vec3> {
                let bone = vrm
                    .humanoid
                    .human_bones
                    .iter()
                    .find(|b| b.bone == name)
                    .with_context(|| format!("missing humanoid bone {name}"))?;
                Ok(world
                    .get(bone.node)
                    .context("invalid humanoid bone node index")?
                    .transform_point3(Vec3::ZERO))
            };
            let direction = (position(lower)? - position(upper)?).normalize_or_zero();
            ensure!(
                direction.x.abs() > 0.95,
                "rest pose is not a T-pose ({upper}); explicit pose normalization is required"
            );
        }
        eprintln!(
            "Model: VRM {}, {primitives} primitives, {} materials, bounds {min:?}..{max:?}; upper arms confirmed horizontal in rest pose",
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
