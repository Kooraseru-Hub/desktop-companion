//! Adapts sampled MMD VMD motion tracks from the `companion_pmx` plugin into canonical humanoid Clips.

use crate::app::clip::{Clip, SampledTrack};
use anyhow::Result;
use companion_pmx::vmd::{SampledHumanBone, sample_vmd_motion};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;

fn to_human_bone(bone: SampledHumanBone) -> Bone {
    match bone {
        SampledHumanBone::Hips => Bone::Hips,
        SampledHumanBone::Spine => Bone::Spine,
        SampledHumanBone::Chest => Bone::Chest,
        SampledHumanBone::Neck => Bone::Neck,
        SampledHumanBone::Head => Bone::Head,
        SampledHumanBone::LeftShoulder => Bone::LeftShoulder,
        SampledHumanBone::LeftUpperArm => Bone::LeftUpperArm,
        SampledHumanBone::LeftLowerArm => Bone::LeftLowerArm,
        SampledHumanBone::LeftHand => Bone::LeftHand,
        SampledHumanBone::RightShoulder => Bone::RightShoulder,
        SampledHumanBone::RightUpperArm => Bone::RightUpperArm,
        SampledHumanBone::RightLowerArm => Bone::RightLowerArm,
        SampledHumanBone::RightHand => Bone::RightHand,
        SampledHumanBone::LeftUpperLeg => Bone::LeftUpperLeg,
        SampledHumanBone::LeftLowerLeg => Bone::LeftLowerLeg,
        SampledHumanBone::LeftFoot => Bone::LeftFoot,
        SampledHumanBone::RightUpperLeg => Bone::RightUpperLeg,
        SampledHumanBone::RightLowerLeg => Bone::RightLowerLeg,
        SampledHumanBone::RightFoot => Bone::RightFoot,
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Clip> {
    let sampled = sample_vmd_motion(bytes)?;
    let mut tracks = Vec::with_capacity(1 + sampled.rotations.len());
    tracks.push(SampledTrack::Hips {
        offsets: sampled.hips_offsets,
    });
    for (bone, rotations) in sampled.rotations {
        tracks.push(SampledTrack::Rotation {
            bone: to_human_bone(bone),
            rotations,
        });
    }
    Ok(Clip::from_sampled_tracks(
        sampled.duration,
        sampled.times,
        tracks,
    ))
}

pub(crate) fn diagnose_file(path: &std::path::Path, seconds: f32) -> Result<String> {
    use crate::app::clip::PoseValue;
    use bevy::math::EulerRot;
    use std::fmt::Write;

    let bytes = std::fs::read(path)?;
    let clip = decode(&bytes)?;
    let mut out = String::new();
    writeln!(
        out,
        "VMD: {} (duration {:.2}s) @ {:.2}s",
        path.display(),
        clip.duration,
        seconds
    )?;
    for track in &clip.tracks {
        match track.sample(seconds) {
            PoseValue::Hips(p) => {
                writeln!(
                    out,
                    "  {:?} HipsOffset: ({:.3}, {:.3}, {:.3})",
                    track.bone, p.x, p.y, p.z
                )?;
            }
            PoseValue::Rotation(q) => {
                let (y, x, z) = q.to_euler(EulerRot::YXZ);
                writeln!(
                    out,
                    "  {:15?} WorldEulerYXZ(deg): yaw={:6.1} pitch={:6.1} roll={:6.1}",
                    track.bone,
                    y.to_degrees(),
                    x.to_degrees(),
                    z.to_degrees(),
                )?;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::clip::PoseValue;
    use bevy::math::Vec3;

    #[test]
    fn rejects_invalid_vmd_bytes() {
        assert!(decode(b"not a vmd file").is_err());
    }

    #[test]
    fn diagnose_umapyoi_vmd_if_present() {
        let path = std::path::Path::new(
            "/home/kooraseru/Downloads/Umapyoi Legend/motion/Live1001_Pos0.vmd",
        );
        if !path.is_file() {
            return;
        }
        let bytes = std::fs::read(path).expect("read Live1001_Pos0.vmd");
        let clip = decode(&bytes).expect("decode Live1001_Pos0.vmd");
        for &t in &[0.0_f32, 3.0, 22.0, 31.0, 35.0, 49.0] {
            let mut hips_off = Vec3::ZERO;
            let mut hips = bevy::math::Quat::IDENTITY;
            let mut l_up = bevy::math::Quat::IDENTITY;
            let mut l_lo = bevy::math::Quat::IDENTITY;
            let mut spine = bevy::math::Quat::IDENTITY;
            let mut chest = bevy::math::Quat::IDENTITY;
            let mut l_sh = bevy::math::Quat::IDENTITY;
            let mut l_arm = bevy::math::Quat::IDENTITY;
            for track in &clip.tracks {
                match (track.bone, track.sample(t)) {
                    (Bone::Hips, PoseValue::Hips(p)) => hips_off = p,
                    (Bone::Hips, PoseValue::Rotation(q)) => hips = q,
                    (Bone::Spine, PoseValue::Rotation(q)) => spine = q,
                    (Bone::Chest, PoseValue::Rotation(q)) => chest = q,
                    (Bone::LeftShoulder, PoseValue::Rotation(q)) => l_sh = q,
                    (Bone::LeftUpperLeg, PoseValue::Rotation(q)) => l_up = q,
                    (Bone::LeftLowerLeg, PoseValue::Rotation(q)) => l_lo = q,
                    (Bone::LeftUpperArm, PoseValue::Rotation(q)) => l_arm = q,
                    _ => {}
                }
            }
            let thigh_world = hips * l_up;
            let shin_world = thigh_world * l_lo;
            let arm_world = hips * spine * chest * l_sh * l_arm;
            let thigh_dir = thigh_world * Vec3::NEG_Y;
            let shin_dir = shin_world * Vec3::NEG_Y;
            let arm_dir = arm_world * Vec3::X;
            eprintln!(
                "t={t:4.1}s: hips_off={hips_off:?}, thigh_dir={thigh_dir:?}, shin_dir={shin_dir:?}, l_arm={arm_dir:?}"
            );
            assert!(hips_off.is_finite());
            assert!(thigh_dir.is_finite() && shin_dir.is_finite() && arm_dir.is_finite());
            assert!(
                thigh_dir.y < 0.5,
                "thigh flipped upward at t={t}: {thigh_dir:?}"
            );
        }
    }
}
