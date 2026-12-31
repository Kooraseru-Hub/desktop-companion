//! Model-bound reference poses. No normalized skeleton or VRMA conversion.
use anyhow::{Context, Result, ensure};
use bevy::{
    math::{Mat4, Quat, Vec3},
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
    #[serde(default)]
    rate: Option<f32>,
    frames: Vec<Frame>,
}
/// Model-bound diagnostic pose recording; it is not a Unity runtime or general importer.
#[derive(Deserialize)]
pub(crate) struct Reference {
    version: u32,
    model_sha256: String,
    rest: Vec<Joint>,
    motions: Vec<Motion>,
}
struct RestRig {
    rest: Vec<Mat4>,
    parents: Vec<Option<usize>>,
    nodes: HashMap<Bone, usize>,
}

impl RestRig {
    fn load(model: &Path) -> Result<Self> {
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
        Ok(Self {
            rest,
            parents,
            nodes,
        })
    }

    fn world(&self, bone: Bone) -> Result<Mat4> {
        let index = *self
            .nodes
            .get(&bone)
            .context("Reference bone is missing from the model")?;
        Ok(Mat4::from_quat(Quat::from_rotation_y(std::f32::consts::PI))
            * matrix(index, &self.rest, &self.parents))
    }
}

fn matrix(index: usize, local: &[Mat4], parents: &[Option<usize>]) -> Mat4 {
    parents[index].map_or(Mat4::IDENTITY, |p| matrix(p, local, parents)) * local[index]
}

impl Reference {
    /// Loads and binds a pose recording to its matching original model rig.
    ///
    /// # Errors
    /// Rejects invalid recordings, mismatched model identity or unusable hierarchy data.
    pub(crate) fn load(path: &Path, model: &Path) -> Result<Self> {
        let value = Self::read(path, model)?;
        for name in ["PET_IDLE", "PET_WALK_LEFT", "PET_WALK_RIGHT"] {
            ensure!(
                value.motions.iter().any(|motion| motion.name == name),
                "missing {name}"
            );
        }
        Ok(value)
    }

    pub(crate) fn read(path: &Path, model: &Path) -> Result<Self> {
        ensure!(
            std::fs::metadata(path)?.len() <= super::canonical::MAX_FILE,
            "Reference exceeds the size limit"
        );
        let value: Self =
            serde_json::from_slice(&std::fs::read(path).context("reading Mate reference poses")?)?;
        ensure!(value.version == 1, "unsupported reference pose version");
        ensure!(
            format!("{:x}", Sha256::digest(std::fs::read(model)?)) == value.model_sha256,
            "reference poses belong to a different model"
        );
        ensure!(!value.rest.is_empty(), "reference rig has no joints");
        let mut bones = std::collections::HashSet::new();
        for joint in &value.rest {
            let q = Quat::from_xyzw(
                joint.rotation.x,
                joint.rotation.y,
                joint.rotation.z,
                joint.rotation.w,
            );
            ensure!(
                bones.insert(joint.bone)
                    && joint.position.value().is_finite()
                    && q.is_finite()
                    && (q.length() - 1.0).abs() < 0.01,
                "invalid or duplicate reference rest joint"
            );
        }
        let mut names = std::collections::HashSet::new();
        for motion in &value.motions {
            ensure!(
                motion
                    .rate
                    .is_none_or(|r| r.is_finite() && (0.05..=4.0).contains(&r)),
                "invalid motion playback rate"
            );
            ensure!(names.insert(&motion.name), "duplicate reference motion");
            ensure!(
                motion.duration.is_finite() && motion.duration > 0.0 && motion.frames.len() > 1,
                "invalid reference duration"
            );
            ensure!(
                motion.frames.windows(2).all(|w| w[1].time > w[0].time),
                "reference times must increase"
            );
            ensure!(
                motion.frames[0].time == 0.0
                    && motion.frames.last().unwrap().time >= motion.duration - 0.0001,
                "reference frames must cover the entire motion"
            );
            for frame in &motion.frames {
                ensure!(
                    frame.time.is_finite()
                        && frame.joints.len() == value.rest.len()
                        && frame.world_positions.len() == value.rest.len()
                        && frame.world_positions.iter().all(|p| p.value().is_finite()),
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
        Ok(value)
    }
    /// Compares native forward kinematics with the recording for diagnostics.
    ///
    /// # Errors
    /// Reports missing model data or invalid recorded transforms.
    pub(crate) fn compare_fk(&self, model: &Path) -> Result<serde_json::Value> {
        let RestRig {
            rest,
            parents,
            nodes,
        } = RestRig::load(model)?;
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
    pub(crate) fn compile_motion(
        &self,
        model: &Path,
        name: &str,
        heading: f32,
    ) -> Result<super::canonical::Motion> {
        use crate::app::clip::SampledTrack;
        let rig = RestRig::load(model)?;
        let motion = self
            .motions
            .iter()
            .find(|motion| motion.name == name)
            .context("Reference motion not found")?;
        let inverse_heading = Quat::from_rotation_y(-heading.to_radians());
        let hips_world = rig.world(Bone::Hips)?.transform_point3(Vec3::ZERO);
        ensure!(hips_world.y > 0.001, "Invalid reference hips height");
        let facing = Quat::from_rotation_y(std::f32::consts::PI);
        let hips_index = self
            .rest
            .iter()
            .position(|joint| joint.bone == Bone::Hips)
            .context("Reference has no hips")?;
        let mut tracks = Vec::with_capacity(self.rest.len() + 1);
        for (index, joint) in self.rest.iter().enumerate() {
            let (_, world, _) = rig.world(joint.bone)?.to_scale_rotation_translation();
            let rest_inverse = joint.rotation.value().inverse();
            let rotations = motion
                .frames
                .iter()
                .map(|frame| {
                    let delta = world
                        * rest_inverse
                        * frame.joints[index].rotation.value()
                        * world.inverse();
                    let delta = if joint.bone == Bone::Hips {
                        inverse_heading * delta
                    } else {
                        delta
                    };
                    delta.normalize().to_array()
                })
                .collect();
            tracks.push(SampledTrack::Rotation {
                bone: joint.bone,
                rotations,
            });
        }
        let offsets = motion
            .frames
            .iter()
            .map(|frame| {
                (inverse_heading
                    * (facing * frame.world_positions[hips_index].value() - hips_world)
                    / hips_world.y)
                    .to_array()
            })
            .collect();
        tracks.push(SampledTrack::Hips { offsets });
        let mut times: Vec<_> = motion
            .frames
            .iter()
            .map(|frame| frame.time / motion.rate.unwrap_or(1.0))
            .collect();
        *times.last_mut().context("No reference samples")? =
            motion.duration / motion.rate.unwrap_or(1.0);
        super::canonical::Motion::from_reference(name.to_owned(), times, tracks, heading)
    }

    pub(crate) fn compare_motion(
        &self,
        model: &Path,
        name: &str,
        clip: &crate::app::clip::Clip,
    ) -> Result<serde_json::Value> {
        use crate::app::clip::PoseValue;
        let rig = RestRig::load(model)?;
        let motion = self
            .motions
            .iter()
            .find(|motion| motion.name == name)
            .context("Reference motion not found")?;
        let target_hips = rig.world(Bone::Hips)?.transform_point3(Vec3::ZERO);
        let facing = Quat::from_rotation_y(std::f32::consts::PI);
        let mut accumulated_angle = 0.0;
        let mut max_angle = 0.0_f32;
        let mut peak_foot = 0.0_f32;
        let mut rms_foot = 0.0;
        let mut angle_count = 0;
        let mut foot_count = 0;
        for frame in &motion.frames {
            let time = frame.time / motion.duration * clip.duration;
            let mut local = rig.rest.clone();
            for track in &clip.tracks {
                let Some(&index) = rig.nodes.get(&track.bone) else {
                    continue;
                };
                let (_, world, _) = rig.world(track.bone)?.to_scale_rotation_translation();
                let (scale, rotation, translation) = local[index].to_scale_rotation_translation();
                match track.sample(time) {
                    PoseValue::Rotation(delta) => {
                        let rotation = (rotation * world.inverse() * delta * world).normalize();
                        local[index] =
                            Mat4::from_scale_rotation_translation(scale, rotation, translation);
                        if let Some(expected) =
                            frame.joints.iter().find(|joint| joint.bone == track.bone)
                        {
                            let angle = rotation
                                .angle_between(expected.rotation.value())
                                .to_degrees();
                            accumulated_angle += angle;
                            max_angle = max_angle.max(angle);
                            angle_count += 1;
                        }
                    }
                    PoseValue::Hips(position) => {
                        let place = target_hips
                            + (position - clip.rest_hips) * (target_hips.y / clip.hips_height);
                        let parent = rig.world(Bone::Hips)? * rig.rest[index].inverse();
                        local[index] = Mat4::from_scale_rotation_translation(
                            scale,
                            rotation,
                            parent.inverse().transform_point3(place),
                        );
                    }
                }
            }
            for (index, joint) in frame.joints.iter().enumerate() {
                if !matches!(joint.bone, Bone::LeftFoot | Bone::RightFoot) {
                    continue;
                }
                let actual = facing
                    * matrix(rig.nodes[&joint.bone], &local, &rig.parents)
                        .transform_point3(Vec3::ZERO);
                let distance = actual.distance(facing * frame.world_positions[index].value());
                peak_foot = peak_foot.max(distance);
                rms_foot += distance * distance;
                foot_count += 1;
            }
        }
        ensure!(angle_count > 0 && foot_count > 0, "No comparable samples");
        Ok(serde_json::json!({
            "frames": motion.frames.len(),
            "mean_rotation_error_deg": accumulated_angle / angle_count as f32,
            "peak_rotation_error_deg": max_angle,
            "rms_foot_error_m": (rms_foot / foot_count as f32).sqrt(),
            "peak_foot_error_m": peak_foot
        }))
    }

    /// Returns the recorded directional walk period in seconds.
    pub(crate) fn walk_duration(&self) -> f32 {
        self.motions
            .iter()
            .find(|m| m.name == "PET_WALK_RIGHT")
            .unwrap()
            .duration
    }
    /// Returns the original local-space rest transforms used to verify rig binding.
    pub(crate) fn rest(&self) -> HashMap<Bone, Transform> {
        self.rest.iter().map(|j| (j.bone, j.transform())).collect()
    }
    /// Samples recorded local transforms for the requested idle/walk phase and direction.
    pub(crate) fn sample(
        &self,
        seconds: f32,
        walking: bool,
        direction: f32,
    ) -> HashMap<Bone, Transform> {
        let name = if !walking {
            "PET_IDLE"
        } else if direction < 0.0 {
            "PET_WALK_LEFT"
        } else {
            "PET_WALK_RIGHT"
        };
        self.sample_named(name, if walking { seconds } else { seconds * 0.4 })
    }

    /// Cycles the available authored idles with overlapping, phase-continuous poses.
    pub(crate) fn idle(&self, seconds: f32) -> HashMap<Bone, Transform> {
        let idles: Vec<_> = self
            .motions
            .iter()
            .filter(|m| m.name == "PET_IDLE" || m.name.starts_with("PET_IDLE_"))
            .collect();
        if idles.len() <= 1 {
            return self.sample(seconds, false, 1.0);
        }
        let slot = (seconds / 12.0).floor().max(0.0) as usize;
        let elapsed = seconds.rem_euclid(12.0);
        let current = &idles[slot % idles.len()].name;
        let previous = &idles[slot.saturating_sub(1) % idles.len()].name;
        let rate = |name: &str| {
            idles
                .iter()
                .find(|m| m.name == name)
                .and_then(|m| m.rate)
                .unwrap_or(if name == "PET_IDLE" { 0.4 } else { 1.0 })
        };
        let mut pose = self.sample_named(current, elapsed * rate(current));
        if slot > 0 && elapsed < 3.0 {
            let t = elapsed / 3.0;
            let weight = t * t * t * (10.0 + t * (-15.0 + 6.0 * t));
            for (bone, old) in self.sample_named(previous, (12.0 + elapsed) * rate(previous)) {
                if let Some(new) = pose.get_mut(&bone) {
                    new.translation = old.translation.lerp(new.translation, weight);
                    new.rotation = old.rotation.slerp(new.rotation, weight);
                }
            }
        }
        pose
    }

    fn sample_named(&self, name: &str, seconds: f32) -> HashMap<Bone, Transform> {
        let motion = self
            .motions
            .iter()
            .find(|m| m.name == name)
            .expect("validated motion");
        let time = seconds.rem_euclid(motion.duration);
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bound_pose_profile_samples_directional_clips_and_rejects_invalid_replacements() -> Result<()>
    {
        let root = std::env::temp_dir().join(format!("companion-mate-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let result = (|| -> Result<()> {
            let model = root.join("model.vrm");
            let file = root.join("poses.json");
            // Identity is derived from these test bytes, never an unexplained hardcoded digest.
            std::fs::write(&model, b"synthetic model identity")?;
            let joint = |x: f32| json!({"bone":"hips","position":{"x":x,"y":1.0,"z":0.0},"rotation":{"x":0.0,"y":0.0,"z":0.0,"w":1.0}});
            let motion = |name: &str, x: f32| {
                json!({"name":name,"duration":1.0,"frames":[
                    {"time":0.0,"joints":[joint(0.0)],"world_positions":[{"x":0.0,"y":1.0,"z":0.0}]},
                    {"time":1.0,"joints":[joint(x)],"world_positions":[{"x":x,"y":1.0,"z":0.0}]}
                ]})
            };
            let valid = json!({"version":1,"model_sha256":format!("{:x}",Sha256::digest(std::fs::read(&model)?)),
                "rest":[joint(0.0)],"motions":[motion("PET_IDLE",1.0),motion("PET_WALK_LEFT",-1.0),motion("PET_WALK_RIGHT",1.0)]});
            std::fs::write(&file, serde_json::to_vec(&valid)?)?;
            let profile = Reference::load(&file, &model)?;
            assert!(
                (profile.sample(0.5, true, -1.0)[&Bone::Hips].translation.x + 0.5).abs() < 0.0001
            );
            assert!(
                (profile.sample(0.5, true, 1.0)[&Bone::Hips].translation.x - 0.5).abs() < 0.0001
            );
            assert!(
                (profile.sample(1.25, false, 1.0)[&Bone::Hips].translation.x - 0.5).abs() < 0.0001
            );
            // Extra idles are optional, but when present they must actually enter
            // playback and remain continuous at a selection boundary.
            let mut expanded = valid.clone();
            expanded["motions"]
                .as_array_mut()
                .unwrap()
                .push(motion("PET_IDLE_2", -1.0));
            std::fs::write(&file, serde_json::to_vec(&expanded)?)?;
            let pool = Reference::load(&file, &model)?;
            let before = pool.idle(11.999)[&Bone::Hips].translation;
            let after = pool.idle(12.0)[&Bone::Hips].translation;
            assert!(
                before.distance(after) < 0.001,
                "idle changes must preserve pose continuity"
            );
            assert!(
                pool.idle(15.5)[&Bone::Hips].translation.x < 0.0,
                "the second idle must be played"
            );
            let mut world = bevy::prelude::World::new();
            world.spawn((
                Bone::Hips,
                Transform::from_translation(Vec3::Y * 2.0),
                bevy::prelude::GlobalTransform::IDENTITY,
            ));
            let clip = crate::app::clip::Clip::from_bytes(include_bytes!(
                "../../../content/workshop/animations/idle.vrma"
            ))?;
            let mut playback = crate::app::animation::Playback::new(Some(clip), true);
            playback.reference = Some(profile);
            world.insert_resource(playback);
            crate::app::animation::animate(&mut world);
            assert!(
                world
                    .resource::<crate::app::animation::Playback>()
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("bind mismatch")
            );
            // A rejected binding remains an ordinary error on subsequent ticks, never a panic.
            crate::app::animation::animate(&mut world);
            let mut missing = valid.clone();
            missing["motions"].as_array_mut().unwrap().pop();
            std::fs::write(&file, serde_json::to_vec(&missing)?)?;
            assert!(Reference::load(&file, &model).is_err());
            let mut bad = valid.clone();
            bad["motions"][0]["frames"][1]["time"] = json!(0.0);
            std::fs::write(&file, serde_json::to_vec(&bad)?)?;
            assert!(Reference::load(&file, &model).is_err());
            std::fs::write(&file, serde_json::to_vec(&valid)?)?;
            std::fs::write(&model, b"different model identity")?;
            assert!(Reference::load(&file, &model).is_err());
            Ok(())
        })();
        std::fs::remove_dir_all(root)?;
        result
    }
}
