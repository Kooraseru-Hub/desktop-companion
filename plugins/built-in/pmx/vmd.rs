//! Vocaloid Motion Data (.vmd) importer backed by `mmd-anim-format` and `mmd-anim-runtime`.
//!
//! Evaluates VMD bone, Bezier, property-IK, and foot/toe CCD-IK tracks on a
//! canonical MMD A-pose skeleton and converts the resulting world-space bone
//! transforms into canonical VCA T-pose delta tracks.

use anyhow::{Result, ensure};
use glam::{Mat3, Quat, Vec3A};
use mmd_anim_format::{build_pair_clip, import_vmd_motion};
use mmd_anim_runtime::{
    BoneIndex, BoneInit, IkAngleLimit, IkLinkInit, IkSolverInit, ModelArena, MorphIndex,
    RuntimeInstance,
};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::Arc;

const FPS: f32 = 30.0;
const METERS_PER_UNIT: f32 = 0.08;
pub const CANONICAL_HIPS_HEIGHT: f32 = 0.85;
/// Standard MMD A-pose arm downward angle (~38.5°), matching MMD elbow hinge axes.
const A_POSE_ARM_RADIANS: f32 = 38.5 * PI / 180.0;
const KNEE_MIN_ANGLE_RAD: f32 = -PI;
const KNEE_MAX_ANGLE_RAD: f32 = -0.008_726_646;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SampledHumanBone {
    Hips,
    Spine,
    Chest,
    Neck,
    Head,
    LeftShoulder,
    LeftUpperArm,
    LeftLowerArm,
    LeftHand,
    RightShoulder,
    RightUpperArm,
    RightLowerArm,
    RightHand,
    LeftUpperLeg,
    LeftLowerLeg,
    LeftFoot,
    RightUpperLeg,
    RightLowerLeg,
    RightFoot,
    LeftToes,
    RightToes,
    LeftThumbMetacarpal,
    LeftThumbProximal,
    LeftThumbDistal,
    LeftIndexProximal,
    LeftIndexIntermediate,
    LeftIndexDistal,
    LeftMiddleProximal,
    LeftMiddleIntermediate,
    LeftMiddleDistal,
    LeftRingProximal,
    LeftRingIntermediate,
    LeftRingDistal,
    LeftLittleProximal,
    LeftLittleIntermediate,
    LeftLittleDistal,
    RightThumbMetacarpal,
    RightThumbProximal,
    RightThumbDistal,
    RightIndexProximal,
    RightIndexIntermediate,
    RightIndexDistal,
    RightMiddleProximal,
    RightMiddleIntermediate,
    RightMiddleDistal,
    RightRingProximal,
    RightRingIntermediate,
    RightRingDistal,
    RightLittleProximal,
    RightLittleIntermediate,
    RightLittleDistal,
    UpperChest,
    LeftEye,
    RightEye,
    Jaw,
}

impl SampledHumanBone {
    pub const ALL: [Self; 55] = [
        Self::Hips,
        Self::Spine,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::LeftShoulder,
        Self::LeftUpperArm,
        Self::LeftLowerArm,
        Self::LeftHand,
        Self::RightShoulder,
        Self::RightUpperArm,
        Self::RightLowerArm,
        Self::RightHand,
        Self::LeftUpperLeg,
        Self::LeftLowerLeg,
        Self::LeftFoot,
        Self::RightUpperLeg,
        Self::RightLowerLeg,
        Self::RightFoot,
        Self::LeftToes,
        Self::RightToes,
        Self::LeftThumbMetacarpal,
        Self::LeftThumbProximal,
        Self::LeftThumbDistal,
        Self::LeftIndexProximal,
        Self::LeftIndexIntermediate,
        Self::LeftIndexDistal,
        Self::LeftMiddleProximal,
        Self::LeftMiddleIntermediate,
        Self::LeftMiddleDistal,
        Self::LeftRingProximal,
        Self::LeftRingIntermediate,
        Self::LeftRingDistal,
        Self::LeftLittleProximal,
        Self::LeftLittleIntermediate,
        Self::LeftLittleDistal,
        Self::RightThumbMetacarpal,
        Self::RightThumbProximal,
        Self::RightThumbDistal,
        Self::RightIndexProximal,
        Self::RightIndexIntermediate,
        Self::RightIndexDistal,
        Self::RightMiddleProximal,
        Self::RightMiddleIntermediate,
        Self::RightMiddleDistal,
        Self::RightRingProximal,
        Self::RightRingIntermediate,
        Self::RightRingDistal,
        Self::RightLittleProximal,
        Self::RightLittleIntermediate,
        Self::RightLittleDistal,
        Self::UpperChest,
        Self::LeftEye,
        Self::RightEye,
        Self::Jaw,
    ];

    fn parent_slot(self) -> Option<usize> {
        match self {
            Self::Hips => None,
            Self::Spine => Some(0),
            Self::Chest => Some(1),
            Self::Neck => Some(51),
            Self::Head => Some(3),
            Self::LeftShoulder => Some(51),
            Self::LeftUpperArm => Some(5),
            Self::LeftLowerArm => Some(6),
            Self::LeftHand => Some(7),
            Self::RightShoulder => Some(51),
            Self::RightUpperArm => Some(9),
            Self::RightLowerArm => Some(10),
            Self::RightHand => Some(11),
            Self::LeftUpperLeg => Some(0),
            Self::LeftLowerLeg => Some(13),
            Self::LeftFoot => Some(14),
            Self::RightUpperLeg => Some(0),
            Self::RightLowerLeg => Some(16),
            Self::RightFoot => Some(17),
            Self::LeftToes => Some(15),
            Self::RightToes => Some(18),
            Self::LeftThumbMetacarpal => Some(8),
            Self::LeftThumbProximal => Some(21),
            Self::LeftThumbDistal => Some(22),
            Self::LeftIndexProximal => Some(8),
            Self::LeftIndexIntermediate => Some(24),
            Self::LeftIndexDistal => Some(25),
            Self::LeftMiddleProximal => Some(8),
            Self::LeftMiddleIntermediate => Some(27),
            Self::LeftMiddleDistal => Some(28),
            Self::LeftRingProximal => Some(8),
            Self::LeftRingIntermediate => Some(30),
            Self::LeftRingDistal => Some(31),
            Self::LeftLittleProximal => Some(8),
            Self::LeftLittleIntermediate => Some(33),
            Self::LeftLittleDistal => Some(34),
            Self::RightThumbMetacarpal => Some(12),
            Self::RightThumbProximal => Some(36),
            Self::RightThumbDistal => Some(37),
            Self::RightIndexProximal => Some(12),
            Self::RightIndexIntermediate => Some(39),
            Self::RightIndexDistal => Some(40),
            Self::RightMiddleProximal => Some(12),
            Self::RightMiddleIntermediate => Some(42),
            Self::RightMiddleDistal => Some(43),
            Self::RightRingProximal => Some(12),
            Self::RightRingIntermediate => Some(45),
            Self::RightRingDistal => Some(46),
            Self::RightLittleProximal => Some(12),
            Self::RightLittleIntermediate => Some(48),
            Self::RightLittleDistal => Some(49),
            Self::UpperChest => Some(2),
            Self::LeftEye | Self::RightEye | Self::Jaw => Some(4),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VmdSampledMotion {
    pub duration: f32,
    pub times: Vec<f32>,
    pub hips_offsets: Vec<[f32; 3]>,
    pub root_positions: Vec<[f32; 3]>,
    pub root_rotations: Vec<[f32; 4]>,
    pub rotations: Vec<(SampledHumanBone, Vec<[f32; 4]>)>,
    pub named_tracks: Vec<VmdNamedTrack>,
    pub morph_tracks: Vec<VmdMorphTrack>,
    pub authored_face_bones: Vec<SampledHumanBone>,
}

#[derive(Clone, Debug)]
pub struct VmdMorphTrack {
    pub name: String,
    pub weights: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct VmdNamedTrack {
    pub name: String,
    pub translations: Vec<[f32; 3]>,
    pub rotations: Vec<[f32; 4]>,
}

struct CanonicalMmdRig {
    model: Arc<ModelArena>,
    bone_name_to_index: HashMap<Vec<u8>, BoneIndex>,
    ik_solver_name_to_index: HashMap<Vec<u8>, usize>,
    solver_count: usize,
    hips_idx: usize,
    groove_idx: usize,
    left_foot_idx: usize,
    right_foot_idx: usize,
    tracked_bones: Vec<(SampledHumanBone, usize)>,
    extra_bones: Vec<(String, BoneIndex)>,
}

fn push_bone(
    bones: &mut Vec<BoneInit>,
    world_positions: &mut Vec<Vec3A>,
    name_map: &mut HashMap<Vec<u8>, BoneIndex>,
    names: &[&str],
    parent: Option<BoneIndex>,
    world_pos: Vec3A,
) -> BoneIndex {
    let idx = BoneIndex(bones.len() as u32);
    let rel_pos = parent.map_or(world_pos, |p| world_pos - world_positions[p.as_usize()]);
    bones.push(BoneInit::new(parent, rel_pos));
    world_positions.push(world_pos);
    for &name in names {
        name_map.insert(name.as_bytes().to_vec(), idx);
    }
    idx
}

fn build_canonical_mmd_rig(extra_names: &[String]) -> Result<CanonicalMmdRig> {
    let mut bones = Vec::with_capacity(36);
    let mut world_pos = Vec::with_capacity(36);
    let mut names = HashMap::new();

    let root = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["全ての親", "RootParent"],
        None,
        Vec3A::ZERO,
    );
    let center = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["センター", "Center"],
        Some(root),
        Vec3A::new(0.0, 8.0, 0.0),
    );
    let groove = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["グルーブ", "Groove"],
        Some(center),
        Vec3A::new(0.0, 8.2, 0.0),
    );
    let waist = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["腰", "Waist"],
        Some(groove),
        Vec3A::new(0.0, 10.2, 0.0),
    );

    let hips_y = CANONICAL_HIPS_HEIGHT / METERS_PER_UNIT; // 10.625 MMD units = 0.85m
    let ankle_y = 0.725;
    let knee_y = (hips_y + ankle_y) * 0.5;
    let hip_x = 1.05;

    let hips = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["下半身", "LowerBody"],
        Some(waist),
        Vec3A::new(0.0, hips_y, 0.0),
    );
    let spine = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["上半身", "UpperBody"],
        Some(waist),
        Vec3A::new(0.0, 11.2, 0.0),
    );
    let chest = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["上半身2", "上半身２", "UpperBody2"],
        Some(spine),
        Vec3A::new(0.0, 12.8, 0.0),
    );
    let upper_chest = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["上半身3", "上半身３", "UpperBody3"],
        Some(chest),
        Vec3A::new(0.0, 13.5, 0.0),
    );
    let neck = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["首", "Neck"],
        Some(upper_chest),
        Vec3A::new(0.0, 15.2, 0.0),
    );
    let head = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["頭", "Head"],
        Some(neck),
        Vec3A::new(0.0, 16.4, 0.0),
    );
    let left_eye = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左目", "LeftEye"],
        Some(head),
        Vec3A::new(0.3, 16.7, -0.3),
    );
    let right_eye = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右目", "RightEye"],
        Some(head),
        Vec3A::new(-0.3, 16.7, -0.3),
    );
    let jaw = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["あご", "Jaw"],
        Some(head),
        Vec3A::new(0.0, 16.1, -0.2),
    );

    let (sin_a, cos_a) = A_POSE_ARM_RADIANS.sin_cos();
    let upper_arm_len = 3.0;
    let lower_arm_len = 2.7;

    let l_sh = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左肩", "LeftShoulder"],
        Some(upper_chest),
        Vec3A::new(0.4, 14.8, 0.0),
    );
    let l_up_pos = Vec3A::new(1.5, 14.8, 0.0);
    let l_up_arm = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左腕", "LeftArm"],
        Some(l_sh),
        l_up_pos,
    );
    let l_arm_twist = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左腕捩", "LeftArmTwist"],
        Some(l_up_arm),
        l_up_pos,
    );
    let l_lo_pos = l_up_pos + Vec3A::new(upper_arm_len * cos_a, -upper_arm_len * sin_a, 0.0);
    let l_lo_arm = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左ひじ", "LeftElbow"],
        Some(l_arm_twist),
        l_lo_pos,
    );
    let l_wrist_twist = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左手捩", "LeftWristTwist"],
        Some(l_lo_arm),
        l_lo_pos,
    );
    let l_hand_pos = l_lo_pos + Vec3A::new(lower_arm_len * cos_a, -lower_arm_len * sin_a, 0.0);
    let l_hand = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左手首", "LeftWrist"],
        Some(l_wrist_twist),
        l_hand_pos,
    );

    let r_sh = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右肩", "RightShoulder"],
        Some(upper_chest),
        Vec3A::new(-0.4, 14.8, 0.0),
    );
    let r_up_pos = Vec3A::new(-1.5, 14.8, 0.0);
    let r_up_arm = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右腕", "RightArm"],
        Some(r_sh),
        r_up_pos,
    );
    let r_arm_twist = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右腕捩", "RightArmTwist"],
        Some(r_up_arm),
        r_up_pos,
    );
    let r_lo_pos = r_up_pos + Vec3A::new(-upper_arm_len * cos_a, -upper_arm_len * sin_a, 0.0);
    let r_lo_arm = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右ひじ", "RightElbow"],
        Some(r_arm_twist),
        r_lo_pos,
    );
    let r_wrist_twist = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右手捩", "RightWristTwist"],
        Some(r_lo_arm),
        r_lo_pos,
    );
    let r_hand_pos = r_lo_pos + Vec3A::new(-lower_arm_len * cos_a, -lower_arm_len * sin_a, 0.0);
    let r_hand = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右手首", "RightWrist"],
        Some(r_wrist_twist),
        r_hand_pos,
    );

    let l_up_leg = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左足", "LeftLeg"],
        Some(hips),
        Vec3A::new(hip_x, hips_y, 0.0),
    );
    let l_lo_leg = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左ひざ", "LeftKnee"],
        Some(l_up_leg),
        Vec3A::new(hip_x, knee_y, 0.0),
    );
    let l_foot = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左足首", "LeftAnkle"],
        Some(l_lo_leg),
        Vec3A::new(hip_x, ankle_y, 0.0),
    );
    let l_toes = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左つま先", "LeftToe"],
        Some(l_foot),
        Vec3A::new(hip_x, 0.0, -1.3),
    );

    let r_up_leg = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右足", "RightLeg"],
        Some(hips),
        Vec3A::new(-hip_x, hips_y, 0.0),
    );
    let r_lo_leg = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右ひざ", "RightKnee"],
        Some(r_up_leg),
        Vec3A::new(-hip_x, knee_y, 0.0),
    );
    let r_foot = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右足首", "RightAnkle"],
        Some(r_lo_leg),
        Vec3A::new(-hip_x, ankle_y, 0.0),
    );
    let r_toes = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右つま先", "RightToe"],
        Some(r_foot),
        Vec3A::new(-hip_x, 0.0, -1.3),
    );

    let l_foot_ik = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左足ＩＫ", "LeftLegIK"],
        Some(root),
        Vec3A::new(hip_x, ankle_y, 0.0),
    );
    let l_toe_ik = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["左つま先ＩＫ", "LeftToeIK"],
        Some(l_foot_ik),
        Vec3A::new(hip_x, 0.0, -1.3),
    );
    let r_foot_ik = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右足ＩＫ", "RightLegIK"],
        Some(root),
        Vec3A::new(-hip_x, ankle_y, 0.0),
    );
    let r_toe_ik = push_bone(
        &mut bones,
        &mut world_pos,
        &mut names,
        &["右つま先ＩＫ", "RightToeIK"],
        Some(r_foot_ik),
        Vec3A::new(-hip_x, 0.0, -1.3),
    );

    let knee_limit = IkAngleLimit::new(
        Vec3A::new(KNEE_MIN_ANGLE_RAD, 0.0, 0.0),
        Vec3A::new(KNEE_MAX_ANGLE_RAD, 0.0, 0.0),
    );

    let ik_solvers = vec![
        IkSolverInit {
            ik_bone: l_foot_ik,
            target_bone: l_foot,
            links: vec![
                IkLinkInit::new(l_lo_leg).with_angle_limit(knee_limit),
                IkLinkInit::new(l_up_leg),
            ],
            iteration_count: 40,
            limit_angle: 2.0,
        },
        IkSolverInit {
            ik_bone: l_toe_ik,
            target_bone: l_toes,
            links: vec![IkLinkInit::new(l_foot)],
            iteration_count: 3,
            limit_angle: 4.0,
        },
        IkSolverInit {
            ik_bone: r_foot_ik,
            target_bone: r_foot,
            links: vec![
                IkLinkInit::new(r_lo_leg).with_angle_limit(knee_limit),
                IkLinkInit::new(r_up_leg),
            ],
            iteration_count: 40,
            limit_angle: 2.0,
        },
        IkSolverInit {
            ik_bone: r_toe_ik,
            target_bone: r_toes,
            links: vec![IkLinkInit::new(r_foot)],
            iteration_count: 3,
            limit_angle: 4.0,
        },
    ];

    let mut ik_solver_name_to_index = HashMap::new();
    for (idx, alias_group) in [
        ["左足ＩＫ", "LeftLegIK"].as_slice(),
        &["左つま先ＩＫ", "LeftToeIK"],
        &["右足ＩＫ", "RightLegIK"],
        &["右つま先ＩＫ", "RightToeIK"],
    ]
    .into_iter()
    .enumerate()
    {
        for &name in alias_group {
            ik_solver_name_to_index.insert(name.as_bytes().to_vec(), idx);
        }
    }

    use SampledHumanBone as Human;
    let mut fingers = Vec::new();
    let groups = [
        (
            "左",
            l_hand,
            l_hand_pos,
            1.0,
            [
                [
                    Human::LeftThumbMetacarpal,
                    Human::LeftThumbProximal,
                    Human::LeftThumbDistal,
                ],
                [
                    Human::LeftIndexProximal,
                    Human::LeftIndexIntermediate,
                    Human::LeftIndexDistal,
                ],
                [
                    Human::LeftMiddleProximal,
                    Human::LeftMiddleIntermediate,
                    Human::LeftMiddleDistal,
                ],
                [
                    Human::LeftRingProximal,
                    Human::LeftRingIntermediate,
                    Human::LeftRingDistal,
                ],
                [
                    Human::LeftLittleProximal,
                    Human::LeftLittleIntermediate,
                    Human::LeftLittleDistal,
                ],
            ],
        ),
        (
            "右",
            r_hand,
            r_hand_pos,
            -1.0,
            [
                [
                    Human::RightThumbMetacarpal,
                    Human::RightThumbProximal,
                    Human::RightThumbDistal,
                ],
                [
                    Human::RightIndexProximal,
                    Human::RightIndexIntermediate,
                    Human::RightIndexDistal,
                ],
                [
                    Human::RightMiddleProximal,
                    Human::RightMiddleIntermediate,
                    Human::RightMiddleDistal,
                ],
                [
                    Human::RightRingProximal,
                    Human::RightRingIntermediate,
                    Human::RightRingDistal,
                ],
                [
                    Human::RightLittleProximal,
                    Human::RightLittleIntermediate,
                    Human::RightLittleDistal,
                ],
            ],
        ),
    ];
    for (side, hand, start, direction, groups) in groups {
        for (finger, (name, joints)) in ["親指", "人指", "中指", "薬指", "小指"]
            .into_iter()
            .zip(groups)
            .enumerate()
        {
            let mut parent = hand;
            for (segment, joint) in joints.into_iter().enumerate() {
                let number = segment + usize::from(finger != 0);
                let ascii = format!("{side}{name}{number}");
                let wide = format!("{side}{name}{}", ['０', '１', '２', '３'][number]);
                let position = start
                    + Vec3A::new(
                        direction * (segment + 1) as f32 * 0.3,
                        -((finger + 1) as f32) * 0.08,
                        0.0,
                    );
                let node = push_bone(
                    &mut bones,
                    &mut world_pos,
                    &mut names,
                    &[&ascii, &wide],
                    Some(parent),
                    position,
                );
                fingers.push((joint, node.as_usize()));
                parent = node;
            }
        }
    }

    let extra_bones = extra_names
        .iter()
        .map(|name| {
            let node = push_bone(
                &mut bones,
                &mut world_pos,
                &mut names,
                &[name],
                None,
                Vec3A::ZERO,
            );
            (name.clone(), node)
        })
        .collect();
    let solver_count = ik_solvers.len();
    let model = Arc::new(ModelArena::new_with_ik(bones, ik_solvers)?);

    let mut tracked_bones = vec![
        (SampledHumanBone::Hips, hips.as_usize()),
        (SampledHumanBone::Spine, spine.as_usize()),
        (SampledHumanBone::Chest, chest.as_usize()),
        (SampledHumanBone::Neck, neck.as_usize()),
        (SampledHumanBone::Head, head.as_usize()),
        (SampledHumanBone::LeftShoulder, l_sh.as_usize()),
        (SampledHumanBone::LeftUpperArm, l_up_arm.as_usize()),
        (SampledHumanBone::LeftLowerArm, l_lo_arm.as_usize()),
        (SampledHumanBone::LeftHand, l_hand.as_usize()),
        (SampledHumanBone::RightShoulder, r_sh.as_usize()),
        (SampledHumanBone::RightUpperArm, r_up_arm.as_usize()),
        (SampledHumanBone::RightLowerArm, r_lo_arm.as_usize()),
        (SampledHumanBone::RightHand, r_hand.as_usize()),
        (SampledHumanBone::LeftUpperLeg, l_up_leg.as_usize()),
        (SampledHumanBone::LeftLowerLeg, l_lo_leg.as_usize()),
        (SampledHumanBone::LeftFoot, l_foot.as_usize()),
        (SampledHumanBone::RightUpperLeg, r_up_leg.as_usize()),
        (SampledHumanBone::RightLowerLeg, r_lo_leg.as_usize()),
        (SampledHumanBone::RightFoot, r_foot.as_usize()),
        (SampledHumanBone::LeftToes, l_toes.as_usize()),
        (SampledHumanBone::RightToes, r_toes.as_usize()),
    ];
    tracked_bones.extend(fingers);
    tracked_bones.extend([
        (SampledHumanBone::UpperChest, upper_chest.as_usize()),
        (SampledHumanBone::LeftEye, left_eye.as_usize()),
        (SampledHumanBone::RightEye, right_eye.as_usize()),
        (SampledHumanBone::Jaw, jaw.as_usize()),
    ]);

    Ok(CanonicalMmdRig {
        model,
        bone_name_to_index: names,
        ik_solver_name_to_index,
        solver_count,
        hips_idx: hips.as_usize(),
        groove_idx: groove.as_usize(),
        left_foot_idx: l_foot.as_usize(),
        right_foot_idx: r_foot.as_usize(),
        tracked_bones,
        extra_bones,
    })
}

/// Converts an MMD world-space quaternion (+X left, +Y up, -Z front) into VCA
/// (+X left, +Y up, +Z front) by conjugating with the Z reflection S_z = diag(1, 1, -1).
fn mmd_quat_to_vca(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.y, q.z, q.w).normalize()
}

fn bone_world_rotation_vca(
    bone: SampledHumanBone,
    eval_world: Quat,
    a_pose_left: Quat,
    a_pose_right: Quat,
) -> Quat {
    let adjusted = match bone {
        SampledHumanBone::LeftUpperArm
        | SampledHumanBone::LeftLowerArm
        | SampledHumanBone::LeftHand
        | SampledHumanBone::LeftThumbMetacarpal
        | SampledHumanBone::LeftThumbProximal
        | SampledHumanBone::LeftThumbDistal
        | SampledHumanBone::LeftIndexProximal
        | SampledHumanBone::LeftIndexIntermediate
        | SampledHumanBone::LeftIndexDistal
        | SampledHumanBone::LeftMiddleProximal
        | SampledHumanBone::LeftMiddleIntermediate
        | SampledHumanBone::LeftMiddleDistal
        | SampledHumanBone::LeftRingProximal
        | SampledHumanBone::LeftRingIntermediate
        | SampledHumanBone::LeftRingDistal
        | SampledHumanBone::LeftLittleProximal
        | SampledHumanBone::LeftLittleIntermediate
        | SampledHumanBone::LeftLittleDistal => eval_world * a_pose_left,
        SampledHumanBone::RightUpperArm
        | SampledHumanBone::RightLowerArm
        | SampledHumanBone::RightHand
        | SampledHumanBone::RightThumbMetacarpal
        | SampledHumanBone::RightThumbProximal
        | SampledHumanBone::RightThumbDistal
        | SampledHumanBone::RightIndexProximal
        | SampledHumanBone::RightIndexIntermediate
        | SampledHumanBone::RightIndexDistal
        | SampledHumanBone::RightMiddleProximal
        | SampledHumanBone::RightMiddleIntermediate
        | SampledHumanBone::RightMiddleDistal
        | SampledHumanBone::RightRingProximal
        | SampledHumanBone::RightRingIntermediate
        | SampledHumanBone::RightRingDistal
        | SampledHumanBone::RightLittleProximal
        | SampledHumanBone::RightLittleIntermediate
        | SampledHumanBone::RightLittleDistal => eval_world * a_pose_right,
        _ => eval_world,
    };
    mmd_quat_to_vca(adjusted)
}

pub fn sample_vmd_motion(bytes: &[u8]) -> Result<VmdSampledMotion> {
    let import = import_vmd_motion(bytes)?;
    ensure!(
        !import.bone_keyframes.is_empty() || !import.morph_keyframes.is_empty(),
        "VMD has no bone or facial keyframes (camera-only VMD is unsupported)"
    );

    let max_frame = import
        .bone_keyframes
        .iter()
        .map(|k| k.frame)
        .chain(import.morph_keyframes.iter().map(|(_, frame, _)| *frame))
        .max()
        .unwrap_or(0);
    let duration = (max_frame as f32 / FPS).max(1.0 / FPS);

    let baseline = build_canonical_mmd_rig(&[])?;
    let extra_names: Vec<String> = import
        .bone_keyframes
        .iter()
        .filter(|frame| {
            !baseline
                .bone_name_to_index
                .contains_key(&frame.bone_name_normalized)
        })
        .map(|frame| String::from_utf8(frame.bone_name_normalized.clone()))
        .collect::<std::result::Result<std::collections::BTreeSet<_>, _>>()?
        .into_iter()
        .filter(|name| !name.trim().is_empty())
        .collect();
    ensure!(extra_names.len() <= 4096, "VMD exceeds named bone limit");
    let rig = if extra_names.is_empty() {
        baseline
    } else {
        build_canonical_mmd_rig(&extra_names)?
    };
    let authored_indices: std::collections::HashSet<_> = import
        .bone_keyframes
        .iter()
        .filter_map(|key| {
            rig.bone_name_to_index
                .get(&key.bone_name_normalized)
                .map(|index| index.as_usize())
        })
        .collect();
    let authored_face_bones = rig
        .tracked_bones
        .iter()
        .filter_map(|(bone, index)| {
            (matches!(
                bone,
                SampledHumanBone::LeftEye | SampledHumanBone::RightEye | SampledHumanBone::Jaw
            ) && authored_indices.contains(index))
            .then_some(*bone)
        })
        .collect();
    let mut morph_keys = std::collections::BTreeMap::<String, Vec<(u32, f32)>>::new();
    for (name, frame, value) in &import.morph_keyframes {
        let name = String::from_utf8(mmd_anim_format::normalize_vmd_name(name))?;
        ensure!(
            !name.trim().is_empty() && name.len() <= 1024 && value.is_finite(),
            "VMD has an invalid morph keyframe"
        );
        morph_keys
            .entry(name)
            .or_default()
            .push((*frame, value.clamp(0.0, 1.0)));
    }
    ensure!(morph_keys.len() <= 4096, "VMD exceeds named morph limit");
    for keys in morph_keys.values_mut() {
        keys.sort_by_key(|(frame, _)| *frame);
        // The last authored key at a duplicate frame wins.
        let mut unique: Vec<(u32, f32)> = Vec::with_capacity(keys.len());
        for &(frame, value) in keys.iter() {
            if let Some(last) = unique.last_mut().filter(|last| last.0 == frame) {
                last.1 = value;
            } else {
                unique.push((frame, value));
            }
        }
        *keys = unique;
    }
    let morph_map: HashMap<Vec<u8>, MorphIndex> = HashMap::new();
    let clip = build_pair_clip(
        &import,
        &rig.bone_name_to_index,
        &morph_map,
        &rig.ik_solver_name_to_index,
        rig.solver_count,
    );

    let mut runtime = RuntimeInstance::new(rig.model.clone());
    runtime.evaluate_rest_pose();
    let rest_matrices = runtime.world_matrices();
    let rest_hips_x = rest_matrices[rig.hips_idx].w_axis.x;
    let rest_hips_y = rest_matrices[rig.hips_idx].w_axis.y;
    let rest_hips_z = rest_matrices[rig.hips_idx].w_axis.z;
    let rest_ankle_y = rest_matrices[rig.left_foot_idx]
        .w_axis
        .y
        .min(rest_matrices[rig.right_foot_idx].w_axis.y);

    let steps = (duration * FPS).ceil().max(1.0) as usize;
    ensure!(
        (steps + 1)
            .saturating_mul(rig.tracked_bones.len() + rig.extra_bones.len() + morph_keys.len())
            <= 4_000_000,
        "VMD exceeds sampled motion limit"
    );
    let mut times = Vec::with_capacity(steps + 1);
    for i in 0..steps {
        times.push(i as f32 / FPS);
    }
    times.push(duration);
    let morph_tracks = morph_keys
        .into_iter()
        .map(|(name, keys)| {
            let weights = times
                .iter()
                .map(|time| {
                    let frame = *time * FPS;
                    let before = keys
                        .partition_point(|(key, _)| (*key as f32) <= frame)
                        .saturating_sub(1);
                    let after = (before + 1).min(keys.len() - 1);
                    let (left_frame, left) = keys[before];
                    let (right_frame, right) = keys[after];
                    let blend = if right_frame > left_frame {
                        ((frame - left_frame as f32) / (right_frame - left_frame) as f32)
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    left + (right - left) * blend
                })
                .collect();
            VmdMorphTrack { name, weights }
        })
        .collect();

    let mut raw_hips_x = Vec::with_capacity(times.len());
    let mut raw_hips_y = Vec::with_capacity(times.len());
    let mut raw_hips_z = Vec::with_capacity(times.len());
    let mut raw_ankle_y = Vec::with_capacity(times.len());
    let mut root_positions = Vec::with_capacity(times.len());
    let mut root_rotations = Vec::with_capacity(times.len());
    let rest_root_y = rest_matrices[rig.groove_idx].w_axis.y;
    let mut tracks: Vec<Vec<[f32; 4]>> =
        vec![Vec::with_capacity(times.len()); rig.tracked_bones.len()];
    let mut named_tracks: Vec<_> = rig
        .extra_bones
        .iter()
        .map(|(name, _)| VmdNamedTrack {
            name: name.clone(),
            translations: Vec::with_capacity(times.len()),
            rotations: Vec::with_capacity(times.len()),
        })
        .collect();

    let a_pose_left = Quat::from_rotation_z(-A_POSE_ARM_RADIANS);
    let a_pose_right = Quat::from_rotation_z(A_POSE_ARM_RADIANS);

    runtime.reset_ik_history();
    for &t in &times {
        let frame = t * FPS;
        runtime.evaluate_clip_frame(&clip, frame);
        let world_matrices = runtime.world_matrices();

        // Groove inherits All Parent and Center. Sample the composed transform
        // before pelvis animation and the rolling floor calculation.
        let root = world_matrices[rig.groove_idx];
        root_positions.push([
            root.w_axis.x * METERS_PER_UNIT,
            (root.w_axis.y - rest_root_y) * METERS_PER_UNIT,
            -root.w_axis.z * METERS_PER_UNIT,
        ]);
        root_rotations.push(mmd_quat_to_vca(Quat::from_mat3(&Mat3::from_mat4(root))).to_array());

        raw_hips_x.push(world_matrices[rig.hips_idx].w_axis.x - rest_hips_x);
        raw_hips_y.push(world_matrices[rig.hips_idx].w_axis.y - rest_hips_y);
        raw_hips_z.push(world_matrices[rig.hips_idx].w_axis.z - rest_hips_z);
        let lowest_ankle_y = world_matrices[rig.left_foot_idx]
            .w_axis
            .y
            .min(world_matrices[rig.right_foot_idx].w_axis.y);
        raw_ankle_y.push(lowest_ankle_y - rest_ankle_y);

        let mut world_rots = vec![Quat::IDENTITY; rig.tracked_bones.len()];
        for (slot, &(human_bone, bone_idx)) in rig.tracked_bones.iter().enumerate() {
            let rot = Quat::from_mat3(&Mat3::from_mat4(world_matrices[bone_idx])).normalize();
            let world_vca = bone_world_rotation_vca(human_bone, rot, a_pose_left, a_pose_right);
            world_rots[slot] = world_vca;
        }
        for (slot, &(human_bone, _)) in rig.tracked_bones.iter().enumerate() {
            let world_vca = world_rots[slot];
            let local_vca = human_bone.parent_slot().map_or(world_vca, |p| {
                (world_rots[p].inverse() * world_vca).normalize()
            });
            tracks[slot].push(local_vca.to_array());
        }
        for (track, (_, bone)) in named_tracks.iter_mut().zip(&rig.extra_bones) {
            let position = runtime.pose().local_position_offset(*bone);
            track.translations.push([
                position.x * METERS_PER_UNIT,
                position.y * METERS_PER_UNIT,
                -position.z * METERS_PER_UNIT,
            ]);
            track
                .rotations
                .push(mmd_quat_to_vca(runtime.pose().local_rotation(*bone)).to_array());
        }
    }

    const FLOOR_WINDOW_FRAMES: usize = 60; // ±2.0s at 30 FPS
    let base_hips_x = raw_hips_x.first().copied().unwrap_or(0.0);
    let base_hips_z = raw_hips_z.first().copied().unwrap_or(0.0);
    let mut hips_offsets = Vec::with_capacity(times.len());
    for i in 0..times.len() {
        let start = i.saturating_sub(FLOOR_WINDOW_FRAMES);
        let end = (i + FLOOR_WINDOW_FRAMES + 1).min(times.len());
        let stage_floor_y = raw_ankle_y[start..end]
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let dx_mmd = raw_hips_x[i] - base_hips_x;
        let dy_mmd = raw_hips_y[i] - stage_floor_y;
        let dz_mmd = raw_hips_z[i] - base_hips_z;
        let norm_x = (dx_mmd * METERS_PER_UNIT) / CANONICAL_HIPS_HEIGHT;
        let norm_y = (dy_mmd * METERS_PER_UNIT) / CANONICAL_HIPS_HEIGHT;
        // MMD -Z is forward, VCA +Z is forward.
        let norm_z = (-dz_mmd * METERS_PER_UNIT) / CANONICAL_HIPS_HEIGHT;
        hips_offsets.push([norm_x, norm_y, norm_z]);
    }

    let rotations = rig
        .tracked_bones
        .iter()
        .zip(tracks)
        .map(|(&(bone, _), rots)| (bone, rots))
        .collect();

    Ok(VmdSampledMotion {
        duration,
        times,
        hips_offsets,
        root_positions,
        root_rotations,
        rotations,
        named_tracks,
        morph_tracks,
        authored_face_bones,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facial_only_vmd_preserves_names_interpolation_and_morph_duration() {
        let mut bytes = b"Vocaloid Motion Data 0002\0\0\0\0\0".to_vec();
        bytes.resize(50, 0);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
        for (frame, weight) in [(0u32, 0.0_f32), (30, 1.0)] {
            let mut record = [0u8; 23];
            // Shift-JIS for あ.
            record[0..2].copy_from_slice(&[0x82, 0xa0]);
            record[15..19].copy_from_slice(&frame.to_le_bytes());
            record[19..23].copy_from_slice(&weight.to_le_bytes());
            bytes.extend_from_slice(&record);
        }
        bytes.extend_from_slice(&[0u8; 16]);
        let sampled = sample_vmd_motion(&bytes).unwrap();
        assert_eq!(sampled.duration, 1.0);
        let track = sampled
            .morph_tracks
            .iter()
            .find(|track| track.name == "あ")
            .unwrap();
        assert!((track.weights[15] - 0.5).abs() < 0.0001);
        assert_eq!(*track.weights.last().unwrap(), 1.0);
    }

    #[test]
    fn canonical_rig_tracks_all_humanoid_slots_in_parent_slot_order() {
        let rig = build_canonical_mmd_rig(&[]).unwrap();
        let actual: Vec<_> = rig.tracked_bones.iter().map(|(bone, _)| *bone).collect();
        assert_eq!(actual, SampledHumanBone::ALL);
        for bone in SampledHumanBone::ALL {
            if let Some(parent) = bone.parent_slot() {
                assert!(parent < actual.len());
            }
        }
    }

    #[test]
    fn samples_finger_and_toe_keyframes() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Vocaloid Motion Data 0002\0\0\0\0\0");
        bytes.resize(50, 0);
        let names: [&[u8]; 2] = [
            b"\x8d\xb6\x90l\x8ew\x82P",
            b"\x8d\xb6\x82\xc2\x82\xdc\x90\xe6",
        ];
        bytes.extend_from_slice(&4u32.to_le_bytes());
        for name in names {
            for frame in [0u32, 30] {
                let mut rec = [0u8; 111];
                rec[..name.len()].copy_from_slice(name);
                rec[15..19].copy_from_slice(&frame.to_le_bytes());
                let angle = if frame == 0 { 0.0_f32 } else { 0.8_f32 };
                rec[31..35].copy_from_slice(&(angle * 0.5).sin().to_le_bytes());
                rec[43..47].copy_from_slice(&(angle * 0.5).cos().to_le_bytes());
                bytes.extend_from_slice(&rec);
            }
        }
        bytes.extend_from_slice(&[0u8; 16]);
        let sampled = sample_vmd_motion(&bytes).unwrap();
        for bone in [
            SampledHumanBone::LeftIndexProximal,
            SampledHumanBone::LeftToes,
        ] {
            let (_, track) = sampled
                .rotations
                .iter()
                .find(|(candidate, _)| *candidate == bone)
                .unwrap();
            let first = Quat::from_array(track[0]);
            let last = Quat::from_array(*track.last().unwrap());
            assert!(
                first.angle_between(last) > 0.5,
                "missing motion for {bone:?}"
            );
        }
    }

    #[test]
    fn samples_unknown_named_bone_without_requiring_model_bindings() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Vocaloid Motion Data 0002\0\0\0\0\0");
        bytes.resize(50, 0);
        bytes.extend_from_slice(&2u32.to_le_bytes());
        for frame in [0u32, 30] {
            let mut rec = [0u8; 111];
            rec[..4].copy_from_slice(b"Tail");
            rec[15..19].copy_from_slice(&frame.to_le_bytes());
            let offset = if frame == 0 { 0.0_f32 } else { 2.0_f32 };
            rec[19..23].copy_from_slice(&offset.to_le_bytes());
            let angle = if frame == 0 { 0.0_f32 } else { 0.8_f32 };
            rec[31..35].copy_from_slice(&(angle * 0.5).sin().to_le_bytes());
            rec[43..47].copy_from_slice(&(angle * 0.5).cos().to_le_bytes());
            bytes.extend_from_slice(&rec);
        }
        bytes.extend_from_slice(&[0u8; 16]);
        let sampled = sample_vmd_motion(&bytes).unwrap();
        let track = sampled
            .named_tracks
            .iter()
            .find(|track| track.name == "Tail")
            .unwrap();
        assert!((track.translations.last().unwrap()[0] - 0.16).abs() < 1e-5);
        assert!(
            Quat::from_array(track.rotations[0])
                .angle_between(Quat::from_array(*track.rotations.last().unwrap()))
                > 0.5
        );
    }

    #[test]
    fn jump_preserves_positive_hips_offset() {
        // Synthetic VMD v2 with 3 keyframes for "センター", "左足ＩＫ", "右足ＩＫ" jumping +5.0 units at frame 15.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Vocaloid Motion Data 0002\0\0\0\0\0");
        bytes.resize(50, 0);
        let frames: [(&[u8], u32, f32); 9] = [
            (b"\x83\x5a\x83\x93\x83\x5e\x81\x5b", 0, 0.0),
            (b"\x83\x5a\x83\x93\x83\x5e\x81\x5b", 15, 5.0),
            (b"\x83\x5a\x83\x93\x83\x5e\x81\x5b", 30, 0.0),
            (b"\x8d\xb6\x91\xab\x82\x68\x82\x6a", 0, 0.0),
            (b"\x8d\xb6\x91\xab\x82\x68\x82\x6a", 15, 5.0),
            (b"\x8d\xb6\x91\xab\x82\x68\x82\x6a", 30, 0.0),
            (b"\x89\x45\x91\xab\x82\x68\x82\x6a", 0, 0.0),
            (b"\x89\x45\x91\xab\x82\x68\x82\x6a", 15, 5.0),
            (b"\x89\x45\x91\xab\x82\x68\x82\x6a", 30, 0.0),
        ];
        bytes.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        for (name, frame, y) in frames {
            let mut rec = [0u8; 111];
            rec[..name.len()].copy_from_slice(name);
            rec[15..19].copy_from_slice(&frame.to_le_bytes());
            rec[23..27].copy_from_slice(&y.to_le_bytes());
            rec[43..47].copy_from_slice(&1.0f32.to_le_bytes());
            bytes.extend_from_slice(&rec);
        }
        bytes.extend_from_slice(&[0u8; 16]);

        let sampled = sample_vmd_motion(&bytes).expect("sample synthetic jump");
        let peak_y = sampled
            .hips_offsets
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(peak_y > 0.3, "expected positive jump offset, got {peak_y}");
    }
}
