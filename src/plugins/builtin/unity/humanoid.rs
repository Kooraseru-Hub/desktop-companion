//! Source-space Humanoid sampling and calibrated muscle rotation evaluation.
//!
//! Unity's body position is a center of mass, not a hips translation. Goals are
//! retained independently; this module does not pretend that evaluating local
//! rotations also solves body placement, retargeting, twist distribution or IK.
//! Referential semantics: https://unity.com/blog/engine-platform/mecanim-humanoids
//! Swing/twist convention: https://github.com/lox9973/ShaderMotion
use anyhow::{Context, Result, bail, ensure};
use companion_plugin_api::{DecodeLimits, MotionBuffer};
use glam::{Quat, Vec3};
use serde::{Serialize, Serializer, ser::SerializeMap};
use std::collections::{BTreeMap, HashSet};

/// Unity muscle property names, including finger properties as serialized by AnimationClip.
/// Indices are internal to this table, not Unity's HumanTrait integer identifiers.
pub const MUSCLES: [&str; 95] = [
    "Spine Front-Back",
    "Spine Left-Right",
    "Spine Twist Left-Right",
    "Chest Front-Back",
    "Chest Left-Right",
    "Chest Twist Left-Right",
    "UpperChest Front-Back",
    "UpperChest Left-Right",
    "UpperChest Twist Left-Right",
    "Neck Nod Down-Up",
    "Neck Tilt Left-Right",
    "Neck Turn Left-Right",
    "Head Nod Down-Up",
    "Head Tilt Left-Right",
    "Head Turn Left-Right",
    "Left Eye Down-Up",
    "Left Eye In-Out",
    "Right Eye Down-Up",
    "Right Eye In-Out",
    "Jaw Close",
    "Jaw Left-Right",
    "Left Upper Leg Front-Back",
    "Left Upper Leg In-Out",
    "Left Upper Leg Twist In-Out",
    "Left Lower Leg Stretch",
    "Left Lower Leg Twist In-Out",
    "Left Foot Up-Down",
    "Left Foot Twist In-Out",
    "Left Toes Up-Down",
    "Right Upper Leg Front-Back",
    "Right Upper Leg In-Out",
    "Right Upper Leg Twist In-Out",
    "Right Lower Leg Stretch",
    "Right Lower Leg Twist In-Out",
    "Right Foot Up-Down",
    "Right Foot Twist In-Out",
    "Right Toes Up-Down",
    "Left Shoulder Down-Up",
    "Left Shoulder Front-Back",
    "Left Arm Down-Up",
    "Left Arm Front-Back",
    "Left Arm Twist In-Out",
    "Left Forearm Stretch",
    "Left Forearm Twist In-Out",
    "Left Hand Down-Up",
    "Left Hand In-Out",
    "Right Shoulder Down-Up",
    "Right Shoulder Front-Back",
    "Right Arm Down-Up",
    "Right Arm Front-Back",
    "Right Arm Twist In-Out",
    "Right Forearm Stretch",
    "Right Forearm Twist In-Out",
    "Right Hand Down-Up",
    "Right Hand In-Out",
    "LeftHand.Thumb.1 Stretched",
    "LeftHand.Thumb.Spread",
    "LeftHand.Thumb.2 Stretched",
    "LeftHand.Thumb.3 Stretched",
    "LeftHand.Index.1 Stretched",
    "LeftHand.Index.Spread",
    "LeftHand.Index.2 Stretched",
    "LeftHand.Index.3 Stretched",
    "LeftHand.Middle.1 Stretched",
    "LeftHand.Middle.Spread",
    "LeftHand.Middle.2 Stretched",
    "LeftHand.Middle.3 Stretched",
    "LeftHand.Ring.1 Stretched",
    "LeftHand.Ring.Spread",
    "LeftHand.Ring.2 Stretched",
    "LeftHand.Ring.3 Stretched",
    "LeftHand.Little.1 Stretched",
    "LeftHand.Little.Spread",
    "LeftHand.Little.2 Stretched",
    "LeftHand.Little.3 Stretched",
    "RightHand.Thumb.1 Stretched",
    "RightHand.Thumb.Spread",
    "RightHand.Thumb.2 Stretched",
    "RightHand.Thumb.3 Stretched",
    "RightHand.Index.1 Stretched",
    "RightHand.Index.Spread",
    "RightHand.Index.2 Stretched",
    "RightHand.Index.3 Stretched",
    "RightHand.Middle.1 Stretched",
    "RightHand.Middle.Spread",
    "RightHand.Middle.2 Stretched",
    "RightHand.Middle.3 Stretched",
    "RightHand.Ring.1 Stretched",
    "RightHand.Ring.Spread",
    "RightHand.Ring.2 Stretched",
    "RightHand.Ring.3 Stretched",
    "RightHand.Little.1 Stretched",
    "RightHand.Little.Spread",
    "RightHand.Little.2 Stretched",
    "RightHand.Little.3 Stretched",
];

#[derive(Debug, Default, Serialize)]
pub struct Goal {
    pub position: Option<[f32; 3]>,
    pub rotation: Option<[f32; 4]>,
}

#[derive(Debug, Serialize)]
pub struct HumanPose {
    /// Body center and orientation relative to the source root, in normalized meters.
    /// These are not hips-local transforms or desktop placement coordinates.
    pub body: Goal,
    /// Left foot, right foot, left hand, right hand, normalized relative to the body.
    pub goals: [Goal; 4],
    /// Unanimated muscles are neutral, not a skeleton's T-pose. Overshoot is retained.
    #[serde(serialize_with = "serialize_muscles")]
    pub muscles: [f32; 95],
}

fn serialize_muscles<S: Serializer>(values: &[f32; 95], serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(MUSCLES.len()))?;
    for (name, value) in MUSCLES.iter().zip(values) {
        map.serialize_entry(name, value)?;
    }
    map.end()
}

enum Binding {
    Muscle(usize),
    Position { goal: usize, axis: usize },
    Rotation { goal: usize, axis: usize },
}

/// Bind once, then sample original source curves without a baked per-model pose cache.
pub struct HumanoidClip {
    source: MotionBuffer,
    bindings: Vec<Binding>,
    positions: [bool; 5],
    rotations: [bool; 5],
}

impl HumanoidClip {
    pub fn bind(source: MotionBuffer) -> Result<Self> {
        source.validate(DecodeLimits::default())?;
        let mut bindings = Vec::with_capacity(source.channels.len());
        let mut positions = [0u8; 5];
        let mut rotations = [0u8; 5];
        for channel in &source.channels {
            ensure!(
                channel.target == "unity.class.95" && channel.path.is_empty(),
                "Humanoid evaluator does not support transform binding: {}",
                channel.property
            );
            let property = channel.property.as_str();
            if let Some(index) = MUSCLES.iter().position(|&name| name == property) {
                bindings.push(Binding::Muscle(index));
                continue;
            }
            let mut binding = None;
            for (goal, name) in ["Root", "LeftFoot", "RightFoot", "LeftHand", "RightHand"]
                .iter()
                .enumerate()
            {
                if let Some(axis) = property
                    .strip_prefix(&format!("{name}T."))
                    .and_then(|axis| ["x", "y", "z"].iter().position(|&value| value == axis))
                {
                    positions[goal] |= 1 << axis;
                    binding = Some(Binding::Position { goal, axis });
                }
                if let Some(axis) = property
                    .strip_prefix(&format!("{name}Q."))
                    .and_then(|axis| ["x", "y", "z", "w"].iter().position(|&value| value == axis))
                {
                    rotations[goal] |= 1 << axis;
                    binding = Some(Binding::Rotation { goal, axis });
                }
            }
            bindings.push(
                binding.with_context(|| format!("unsupported Humanoid property: {property}"))?,
            );
        }
        ensure!(
            positions.iter().all(|&mask| mask == 0 || mask == 7),
            "partial Humanoid position stream"
        );
        ensure!(
            rotations.iter().all(|&mask| mask == 0 || mask == 15),
            "partial Humanoid quaternion stream"
        );
        Ok(Self {
            source,
            bindings,
            positions: positions.map(|mask| mask != 0),
            rotations: rotations.map(|mask| mask != 0),
        })
    }

    pub fn sample(&self, seconds: f32) -> Result<HumanPose> {
        let values = self.source.sample_clamped(seconds)?;
        let mut muscles = [0.0; 95];
        let mut positions = [[0.0; 3]; 5];
        let mut rotations = [[0.0; 4]; 5];
        for (binding, value) in self.bindings.iter().zip(values) {
            match *binding {
                Binding::Muscle(index) => muscles[index] = value,
                Binding::Position { goal, axis } => positions[goal][axis] = value,
                Binding::Rotation { goal, axis } => rotations[goal][axis] = value,
            }
        }
        let mut goals = Vec::with_capacity(5);
        for i in 0..5 {
            goals.push(Goal {
                position: self.positions[i].then_some(positions[i]),
                rotation: if self.rotations[i] {
                    // Component curves need not stay unit length between keys.
                    // Normalize after interpolation, while rejecting degenerate data.
                    Some(sample_quaternion(rotations[i])?.to_array())
                } else {
                    None
                },
            });
        }
        let body = goals.remove(0);
        Ok(HumanPose {
            body,
            goals: goals.try_into().expect("four Humanoid goals"),
            muscles,
        })
    }
}

/// A single axis from an actual Avatar muscle referential, not guessed from bone Euler axes.
pub struct MuscleAxis {
    pub muscle: usize,
    /// Signed angular offsets from the calibrated neutral referential, not raw
    /// HumanLimit bounds around a different center.
    pub minimum_degrees: f32,
    pub maximum_degrees: f32,
    pub sign: f32,
}

pub struct BoneReferential {
    pub bone: String,
    pub pre_rotation: [f32; 4],
    pub post_rotation: [f32; 4],
    /// Twist X, swing Y, swing Z in the Avatar's reference system.
    pub axes: [Option<MuscleAxis>; 3],
}

pub struct Avatar {
    bones: Vec<BoneReferential>,
    twists: Vec<TwistDistribution>,
}

/// How much axial rotation stays on a limb bone, with the remainder transferred
/// to its child. Intermediate, unanimated bones contribute their rest rotation.
pub struct TwistDistribution {
    pub parent: String,
    pub child: String,
    pub retained: f32,
    pub between_rotation: [f32; 4],
}

impl Avatar {
    pub fn new(bones: Vec<BoneReferential>) -> Result<Self> {
        ensure!(
            !bones.is_empty() && bones.len() <= 128,
            "invalid Avatar bone count"
        );
        let mut names = HashSet::new();
        for bone in &bones {
            ensure!(
                !bone.bone.is_empty() && bone.bone.len() <= 256 && names.insert(bone.bone.clone()),
                "invalid or duplicate Avatar bone"
            );
            unit_quaternion(bone.pre_rotation)?;
            unit_quaternion(bone.post_rotation)?;
            let mut muscles = HashSet::new();
            for axis in bone.axes.iter().flatten() {
                ensure!(
                    axis.muscle < MUSCLES.len() && muscles.insert(axis.muscle),
                    "invalid or duplicate bone muscle"
                );
                ensure!(
                    axis.minimum_degrees.is_finite()
                        && axis.maximum_degrees.is_finite()
                        && (-180.0..=0.0).contains(&axis.minimum_degrees)
                        && (0.0..=180.0).contains(&axis.maximum_degrees)
                        && axis.minimum_degrees < axis.maximum_degrees
                        && (axis.sign == -1.0 || axis.sign == 1.0),
                    "invalid Avatar muscle range/sign"
                );
            }
        }
        Ok(Self {
            bones,
            twists: Vec::new(),
        })
    }

    pub fn with_twist_distribution(mut self, twists: Vec<TwistDistribution>) -> Result<Self> {
        ensure!(twists.len() <= self.bones.len(), "invalid twist link count");
        let names: HashSet<_> = self.bones.iter().map(|bone| bone.bone.as_str()).collect();
        let mut parents = HashSet::new();
        let mut children = HashSet::new();
        for link in &twists {
            ensure!(
                names.contains(link.parent.as_str())
                    && names.contains(link.child.as_str())
                    && link.parent != link.child
                    && parents.insert(link.parent.as_str())
                    && children.insert(link.child.as_str()),
                "invalid or duplicate twist link"
            );
            ensure!(
                link.retained.is_finite() && (0.0..=1.0).contains(&link.retained),
                "invalid twist distribution"
            );
            unit_quaternion(link.between_rotation)?;
        }
        for link in &twists {
            let mut next = link.child.as_str();
            for depth in 0..=twists.len() {
                let Some(child) = twists.iter().find(|entry| entry.parent == next) else {
                    break;
                };
                ensure!(
                    child.child != link.parent && depth < twists.len(),
                    "cyclic twist links"
                );
                next = child.child.as_str();
            }
        }
        self.twists = twists;
        Ok(self)
    }

    /// Local rotations only. The host must separately implement body/goal reconstruction
    /// and any Avatar-specific twist sharing before calling a pose fully evaluated.
    pub fn rotations(&self, pose: &HumanPose) -> Result<BTreeMap<String, [f32; 4]>> {
        ensure!(
            pose.muscles.iter().all(|value| value.is_finite()),
            "invalid muscle sample"
        );
        let mut bound = [false; 95];
        for axis in self
            .bones
            .iter()
            .flat_map(|bone| bone.axes.iter().flatten())
        {
            bound[axis.muscle] = true;
        }
        for (index, &value) in pose.muscles.iter().enumerate() {
            ensure!(
                bound[index] || value == 0.0,
                "Avatar has no referential for animated muscle: {}",
                MUSCLES[index]
            );
        }
        let mut result = BTreeMap::new();
        let mut transfers = BTreeMap::new();
        for bone in &self.bones {
            let mut angles = [0.0; 3];
            for (angle, axis) in angles.iter_mut().zip(&bone.axes) {
                if let Some(axis) = axis {
                    let muscle = pose.muscles[axis.muscle];
                    let degrees = if muscle < 0.0 {
                        -muscle * axis.minimum_degrees
                    } else {
                        muscle * axis.maximum_degrees
                    };
                    *angle = (degrees * axis.sign).to_radians();
                }
            }
            ensure!(
                angles.iter().all(|value| value.is_finite()),
                "muscle angle overflow"
            );
            // Unity's combined swing uses tangent half-angles, not the
            // exponential-map approximation. Verified against HumanPoseHandler.
            let swing_axis = Vec3::new(0.0, (angles[1] * 0.5).tan(), (angles[2] * 0.5).tan());
            ensure!(
                swing_axis.length_squared().is_finite(),
                "muscle swing overflow"
            );
            let swing = Quat::from_xyzw(0.0, swing_axis.y, swing_axis.z, 1.0).normalize();
            let twist = Quat::from_rotation_x(angles[0]);
            let rotation = unit_quaternion(bone.pre_rotation)?
                * swing
                * twist
                * unit_quaternion(bone.post_rotation)?.conjugate();
            result.insert(bone.bone.clone(), rotation.normalize().to_array());
            if let Some(link) = self.twists.iter().find(|link| link.parent == bone.bone) {
                let post = unit_quaternion(bone.post_rotation)?;
                transfers.insert(
                    bone.bone.as_str(),
                    post * Quat::from_rotation_x(-angles[0] * (1.0 - link.retained))
                        * post.conjugate(),
                );
            }
        }
        for link in &self.twists {
            let delta = transfers[link.parent.as_str()];
            let parent = Quat::from_array(result[&link.parent]);
            result.insert(link.parent.clone(), (parent * delta).normalize().to_array());
            let between = unit_quaternion(link.between_rotation)?;
            let child = Quat::from_array(result[&link.child]);
            result.insert(
                link.child.clone(),
                (between.conjugate() * delta.conjugate() * between * child)
                    .normalize()
                    .to_array(),
            );
        }
        Ok(result)
    }
}

fn unit_quaternion(value: [f32; 4]) -> Result<Quat> {
    let value = Quat::from_array(value);
    if !value.is_finite() || (value.length_squared() - 1.0).abs() > 0.02 {
        bail!("invalid Humanoid quaternion");
    }
    Ok(value.normalize())
}

fn sample_quaternion(value: [f32; 4]) -> Result<Quat> {
    let value = Quat::from_array(value);
    ensure!(
        value.is_finite() && value.length_squared().is_finite() && value.length_squared() > 1e-12,
        "degenerate sampled Humanoid quaternion"
    );
    Ok(value.normalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use companion_plugin_api::{Channel, Keyframe, Tangent};

    #[test]
    fn combined_swing_matches_editor_measurement() -> Result<()> {
        let avatar = Avatar::new(vec![BoneReferential {
            bone: "spine".into(),
            pre_rotation: Quat::IDENTITY.to_array(),
            post_rotation: Quat::IDENTITY.to_array(),
            axes: std::array::from_fn(|muscle| {
                Some(MuscleAxis {
                    muscle,
                    minimum_degrees: -40.0,
                    maximum_degrees: 40.0,
                    sign: 1.0,
                })
            }),
        }])?;
        let mut pose = HumanPose {
            body: Goal::default(),
            goals: std::array::from_fn(|_| Goal::default()),
            muscles: [0.0; 95],
        };
        pose.muscles[..3].fill(0.5);
        // HumanPoseHandler result in muscle reference space, Unity 6000.6.6f1.
        // Fixed observation deliberately avoids reproducing the implementation.
        let expected = Quat::from_xyzw(0.16848865, 0.19819775, 0.1387796, 0.95554674).normalize();
        let actual = Quat::from_array(avatar.rotations(&pose)?["spine"]);
        assert!(actual.angle_between(expected).abs() < 0.001);
        Ok(())
    }

    /// Requires an independently evaluated Editor export, not generated expectations.
    /// Hips reconstruction and world-space goals are deliberately outside this comparison.
    #[test]
    #[ignore = "requires private Unity Editor reference; normal CI does not verify Editor parity"]
    fn matches_editor_local_rotations_except_body() -> Result<()> {
        use serde_json::Value;
        let path = std::env::var_os("COMPANION_UNITY_REFERENCE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../../build/reports/unity-humanoid/avatar-oracle.json")
            });
        let reference: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        fn quaternion(value: &Value) -> [f32; 4] {
            ["x", "y", "z", "w"].map(|axis| value[axis].as_f64().unwrap() as f32)
        }
        fn name(value: &str) -> String {
            value
                .replace("LeftHand.", "Left ")
                .replace("RightHand.", "Right ")
                .replace('.', " ")
        }
        let muscle_names = reference["muscleNames"].as_array().unwrap();
        let bones = reference["calibration"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let axes = std::array::from_fn(|axis| {
                    let definition = &entry["axes"][axis];
                    let muscle = definition["muscle"].as_str().unwrap_or("");
                    if muscle.is_empty() {
                        return None;
                    }
                    Some(MuscleAxis {
                        muscle: MUSCLES
                            .iter()
                            .position(|candidate| name(candidate) == muscle)
                            .unwrap(),
                        minimum_degrees: definition["minimum"].as_f64().unwrap() as f32,
                        maximum_degrees: definition["maximum"].as_f64().unwrap() as f32,
                        sign: definition["sign"].as_f64().unwrap() as f32,
                    })
                });
                BoneReferential {
                    bone: entry["bone"].as_str().unwrap().into(),
                    pre_rotation: quaternion(&entry["pre"]),
                    post_rotation: quaternion(&entry["post"]),
                    axes,
                }
            })
            .collect();
        // This reference skeleton uses direct humanoid parent links and default
        // 0.5 twist retention. Other rigs require their own actual calibration.
        let links = ["left", "right"]
            .into_iter()
            .flat_map(|side| {
                [
                    ("UpperArm", "LowerArm"),
                    ("LowerArm", "Hand"),
                    ("UpperLeg", "LowerLeg"),
                    ("LowerLeg", "Foot"),
                ]
                .map(|(parent, child)| TwistDistribution {
                    parent: format!("{side}{parent}"),
                    child: format!("{side}{child}"),
                    retained: 0.5,
                    between_rotation: Quat::IDENTITY.to_array(),
                })
            })
            .collect();
        let avatar = Avatar::new(bones)?.with_twist_distribution(links)?;
        let mut count = 0;
        let mut worst = 0.0f32;
        for sample in reference["samples"].as_array().unwrap() {
            if sample["name"] == "source_tpose" {
                continue;
            }
            let muscles = std::array::from_fn(|index| {
                let index = muscle_names
                    .iter()
                    .position(|candidate| candidate.as_str() == Some(&name(MUSCLES[index])))
                    .unwrap();
                sample["muscles"][index].as_f64().unwrap() as f32
            });
            let pose = HumanPose {
                body: Goal::default(),
                goals: std::array::from_fn(|_| Goal::default()),
                muscles,
            };
            let rotations = avatar.rotations(&pose)?;
            for joint in sample["joints"].as_array().unwrap() {
                let bone = joint["bone"].as_str().unwrap();
                if bone == "hips" {
                    continue;
                }
                let actual = Quat::from_array(rotations[bone]).normalize();
                let expected = Quat::from_array(quaternion(&joint["rotation"])).normalize();
                let error = actual.angle_between(expected).abs().to_degrees();
                assert!(error < 0.1, "{} {bone}: {error} degrees", sample["name"]);
                worst = worst.max(error);
                count += 1;
            }
        }
        assert!(
            count >= 5000,
            "insufficient independently evaluated pose coverage"
        );
        eprintln!(
            "Editor {}: {count} local rotations, worst {worst} degrees; hips and goals excluded",
            reference["editor"]
        );
        Ok(())
    }

    fn source(properties: &[(&str, f32)]) -> MotionBuffer {
        MotionBuffer {
            name: "Synthetic Humanoid".into(),
            start: 0.0,
            stop: 1.0,
            looping: true,
            requirements: vec![],
            channels: properties
                .iter()
                .map(|&(property, value)| Channel {
                    path: String::new(),
                    target: "unity.class.95".into(),
                    property: property.into(),
                    flags: 0,
                    source_wrap: [0, 0],
                    keys: vec![Keyframe {
                        time: 0.0,
                        value,
                        incoming: Tangent::Slope(0.0),
                        outgoing: Tangent::Slope(0.0),
                        incoming_weight: None,
                        outgoing_weight: None,
                    }],
                })
                .collect(),
        }
    }

    #[test]
    fn samples_root_goals_and_muscles_without_replacing_source_values() -> Result<()> {
        let clip = HumanoidClip::bind(source(&[
            ("RootT.x", 1.0),
            ("RootT.y", 2.0),
            ("RootT.z", 3.0),
            ("RootQ.x", 0.0),
            ("RootQ.y", 0.0),
            ("RootQ.z", 0.0),
            ("RootQ.w", 1.0),
            ("LeftFootT.x", -0.1),
            ("LeftFootT.y", -1.0),
            ("LeftFootT.z", 0.2),
            ("Left Arm Down-Up", 1.2),
            ("LeftHand.Index.1 Stretched", -0.5),
        ]))?;
        let pose = clip.sample(0.7)?;
        assert_eq!(pose.body.position, Some([1.0, 2.0, 3.0]));
        assert_eq!(pose.body.rotation, Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(pose.goals[0].position, Some([-0.1, -1.0, 0.2]));
        assert_eq!(pose.goals[0].rotation, None);
        assert_eq!(pose.goals[1].position, None);
        assert_eq!(
            pose.muscles[MUSCLES
                .iter()
                .position(|&v| v == "Left Arm Down-Up")
                .unwrap()],
            1.2
        );
        assert!(clip.sample(f32::NAN).is_err());
        Ok(())
    }

    #[test]
    fn rejects_unbound_or_partial_streams_instead_of_discarding_them() -> Result<()> {
        for properties in [
            vec![("RootT.x", 1.0)],
            vec![("LeftFootQ.w", 1.0)],
            vec![("Future Muscle", 0.0)],
        ] {
            assert!(HumanoidClip::bind(source(&properties)).is_err());
        }
        let clip = HumanoidClip::bind(source(&[
            ("RootQ.x", 0.0),
            ("RootQ.y", 0.0),
            ("RootQ.z", 0.0),
            ("RootQ.w", 0.0),
        ]))?;
        assert!(clip.sample(0.0).is_err());
        let normalized = sample_quaternion([0.0, 0.5, 0.0, 0.5])?;
        assert!(
            normalized
                .angle_between(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
                .abs()
                < 0.001
        );
        let mut transformed = source(&[("Spine Front-Back", 0.0)]);
        transformed.channels[0].path = "Hips".into();
        assert!(HumanoidClip::bind(transformed).is_err());
        Ok(())
    }

    #[test]
    fn calibrated_swing_twist_uses_asymmetric_limits_and_reference_rotations() -> Result<()> {
        let pre = Quat::from_rotation_z(0.3);
        let post = Quat::from_rotation_y(-0.4);
        let avatar = Avatar::new(vec![BoneReferential {
            bone: "test".into(),
            pre_rotation: pre.to_array(),
            post_rotation: post.to_array(),
            axes: [
                Some(MuscleAxis {
                    muscle: 0,
                    minimum_degrees: -80.0,
                    maximum_degrees: 30.0,
                    sign: -1.0,
                }),
                Some(MuscleAxis {
                    muscle: 1,
                    minimum_degrees: -40.0,
                    maximum_degrees: 60.0,
                    sign: 1.0,
                }),
                Some(MuscleAxis {
                    muscle: 2,
                    minimum_degrees: -20.0,
                    maximum_degrees: 40.0,
                    sign: 1.0,
                }),
            ],
        }])?;
        let pose = HumanoidClip::bind(source(&[
            (MUSCLES[0], -0.5),
            (MUSCLES[1], 0.5),
            (MUSCLES[2], 0.5),
        ]))?
        .sample(0.0)?;
        let output = Quat::from_array(avatar.rotations(&pose)?["test"]);
        let expected = pre
            * Quat::from_xyzw(
                0.0,
                15.0f32.to_radians().tan(),
                10.0f32.to_radians().tan(),
                1.0,
            )
            .normalize()
            * Quat::from_rotation_x(40.0f32.to_radians())
            * post.conjugate();
        assert!(output.angle_between(expected).abs() < 0.001);
        // Using ordinary Euler angles is measurably different when two swing axes move.
        let euler = pre
            * Quat::from_rotation_y(30.0f32.to_radians())
            * Quat::from_rotation_z(20.0f32.to_radians())
            * Quat::from_rotation_x(40.0f32.to_radians())
            * post.conjugate();
        assert!(output.angle_between(euler).abs() > 0.01);
        let mut unbound = pose;
        unbound.muscles[10] = 0.1;
        assert!(avatar.rotations(&unbound).is_err());
        assert!(Avatar::new(vec![]).is_err());
        assert!(
            Avatar::new(vec![BoneReferential {
                bone: "bad".into(),
                pre_rotation: [0.0; 4],
                post_rotation: Quat::IDENTITY.to_array(),
                axes: [None, None, None]
            }])
            .is_err()
        );
        Ok(())
    }
}
