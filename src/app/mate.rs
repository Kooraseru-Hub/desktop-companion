//! Model-bound reference poses. No normalized skeleton or VRMA conversion.
use anyhow::{Context, Result, ensure};
use bevy::{
    math::{Quat, Vec3},
    prelude::Transform,
};
use serde::Deserialize;
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};

#[derive(Deserialize)]
struct Position {
    x: f32,
    y: f32,
    z: f32,
}
impl Position {
    fn value(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}
#[derive(Deserialize)]
struct Rotation {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}
impl Rotation {
    fn value(&self) -> Quat {
        Quat::from_xyzw(self.x, self.y, self.z, self.w).normalize()
    }
}
#[derive(Deserialize)]
struct Joint {
    bone: Bone,
    position: Position,
    rotation: Rotation,
}
impl Joint {
    fn transform(&self) -> Transform {
        Transform::from_translation(self.position.value()).with_rotation(self.rotation.value())
    }
}
#[derive(Deserialize)]
struct Frame {
    time: f32,
    joints: Vec<Joint>,
    world_positions: Vec<Position>,
}
#[derive(Deserialize)]
struct Motion {
    name: String,
    duration: f32,
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
pub struct Reference {
    version: u32,
    model_sha256: String,
    rest: Vec<Joint>,
    motions: Vec<Motion>,
}
impl Reference {
    pub fn load(path: &Path, model: &Path) -> Result<Self> {
        let value: Self =
            serde_json::from_slice(&std::fs::read(path).context("reading Mate reference poses")?)?;
        ensure!(value.version == 1, "unsupported reference pose version");
        ensure!(
            format!("{:x}", Sha256::digest(std::fs::read(model)?)) == value.model_sha256,
            "reference poses belong to a different model"
        );
        for motion in &value.motions {
            ensure!(
                motion.duration.is_finite() && motion.duration > 0.0 && motion.frames.len() > 1,
                "invalid reference duration"
            );
            ensure!(
                motion.frames.windows(2).all(|w| w[1].time > w[0].time),
                "reference times must increase"
            );
            for frame in &motion.frames {
                ensure!(
                    frame.time.is_finite() && frame.joints.len() == value.rest.len(),
                    "invalid reference frame"
                );
                for (joint, rest) in frame.joints.iter().zip(&value.rest) {
                    let r = &joint.rotation;
                    let q = Quat::from_xyzw(r.x, r.y, r.z, r.w);
                    ensure!(
                        joint.bone == rest.bone
                            && joint.position.value().is_finite()
                            && q.is_finite()
                            && (q.length() - 1.0).abs() < 0.01,
                        "invalid reference joint"
                    );
                }
            }
        }
        for name in ["PET_IDLE", "PET_WALK_LEFT", "PET_WALK_RIGHT"] {
            ensure!(
                value.motions.iter().any(|m| m.name == name),
                "missing {name}"
            );
        }
        Ok(value)
    }
    pub fn compare_fk(&self, model: &Path) -> Result<serde_json::Value> {
        use bevy::math::Mat4;
        let gltf = gltf::Gltf::open(model)?;
        let count = gltf.nodes().len();
        let mut rest = vec![Mat4::IDENTITY; count];
        let mut parents = vec![None; count];
        for node in gltf.nodes() {
            rest[node.index()] = Mat4::from_cols_array_2d(&node.transform().matrix());
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        let map = gltf
            .document
            .extension_value("VRM")
            .context("reference checker currently requires VRM0")?["humanoid"]["humanBones"]
            .as_array()
            .context("missing model bone map")?;
        let mut nodes = HashMap::new();
        for entry in map {
            let name = entry["bone"]
                .as_str()
                .context("missing bone name")?
                .replace("ThumbProximal", "ThumbMetacarpal")
                .replace("ThumbIntermediate", "ThumbProximal");
            let bone: Bone = serde_json::from_value(serde_json::Value::String(name))?;
            nodes.insert(
                bone,
                entry["node"].as_u64().context("missing bone node")? as usize,
            );
        }
        fn matrix(index: usize, local: &[Mat4], parents: &[Option<usize>]) -> Mat4 {
            parents[index].map_or(Mat4::IDENTITY, |p| matrix(p, local, parents)) * local[index]
        }
        let mut maximum = 0.0_f32;
        let mut separation = 0.0_f32;
        let mut frames = 0;
        for motion in &self.motions {
            for frame in &motion.frames {
                ensure!(
                    frame.world_positions.len() == frame.joints.len(),
                    "reference world samples missing"
                );
                let mut local = rest.clone();
                for joint in &frame.joints {
                    local[nodes[&joint.bone]] = joint.transform().to_matrix();
                }
                let mut feet = Vec::new();
                let mut expected_feet = Vec::new();
                for (joint, expected) in frame.joints.iter().zip(&frame.world_positions) {
                    let position =
                        matrix(nodes[&joint.bone], &local, &parents).transform_point3(Vec3::ZERO);
                    maximum = maximum.max(position.distance(expected.value()));
                    if matches!(joint.bone, Bone::LeftFoot | Bone::RightFoot) {
                        feet.push(position);
                        expected_feet.push(expected.value());
                    }
                }
                if feet.len() == 2 {
                    separation = separation.max(
                        (feet[0].distance(feet[1]) - expected_feet[0].distance(expected_feet[1]))
                            .abs(),
                    );
                }
                frames += 1;
            }
        }
        ensure!(maximum < 0.0001, "native/reference FK mismatch: {maximum}m");
        Ok(
            serde_json::json!({"frames":frames,"maximum_joint_position_error_m":maximum,"maximum_foot_separation_error_m":separation}),
        )
    }
    pub fn walk_duration(&self) -> f32 {
        self.motions
            .iter()
            .find(|m| m.name == "PET_WALK_RIGHT")
            .unwrap()
            .duration
    }
    pub fn rest(&self) -> HashMap<Bone, Transform> {
        self.rest.iter().map(|j| (j.bone, j.transform())).collect()
    }
    pub fn sample(&self, seconds: f32, walking: bool, direction: f32) -> HashMap<Bone, Transform> {
        let name = if !walking {
            "PET_IDLE"
        } else if direction < 0.0 {
            "PET_WALK_LEFT"
        } else {
            "PET_WALK_RIGHT"
        };
        let motion = self
            .motions
            .iter()
            .find(|m| m.name == name)
            .expect("validated motion");
        let time = (if walking { seconds } else { seconds * 0.4 }).rem_euclid(motion.duration);
        let index = motion
            .frames
            .partition_point(|f| f.time <= time)
            .saturating_sub(1);
        let next = (index + 1).min(motion.frames.len() - 1);
        let a = &motion.frames[index];
        let b = &motion.frames[next];
        let t = if b.time > a.time {
            (time - a.time) / (b.time - a.time)
        } else {
            0.0
        };
        a.joints
            .iter()
            .zip(&b.joints)
            .map(|(a, b)| {
                (
                    a.bone,
                    Transform::from_translation(a.position.value().lerp(b.position.value(), t))
                        .with_rotation(a.rotation.value().slerp(b.rotation.value(), t)),
                )
            })
            .collect()
    }
}
