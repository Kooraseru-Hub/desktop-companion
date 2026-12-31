//! App-owned animation assets. Importers sample source formats into this contract.
use crate::app::clip::{Clip, NamedSampledTrack, PoseValue, SampledMorphTrack, SampledTrack};
use anyhow::{Result, ensure};
use bevy::math::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use std::collections::HashSet;

pub(crate) const SCHEMA: u32 = 1;
pub(crate) const COMPILER_REVISION: u32 = 5;
pub(crate) const MAX_FILE: u64 = 128 * 1024 * 1024;
const SAMPLE_RATE: f32 = 60.0;
const TARGET_COMPILED_SAMPLES: usize = 700_000;
const MAX_VALUES: usize = 4_000_000;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Motion {
    version: u32,
    name: String,
    duration: f32,
    times: Vec<f32>,
    authored_heading_degrees: Option<f32>,
    tracks: Vec<SampledTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    named_tracks: Vec<NamedSampledTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    morph_tracks: Vec<SampledMorphTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    authored_face_bones: Vec<Bone>,
}

impl Motion {
    pub(crate) fn compile(name: String, source: &Clip, heading: Option<f32>) -> Result<Self> {
        ensure!(
            heading.is_none_or(|angle| angle.is_finite() && angle.abs() <= 360.0),
            "Invalid authored heading"
        );
        let active_named: Vec<_> = source
            .named_tracks
            .iter()
            .filter(|track| track.has_motion())
            .collect();
        let total_tracks =
            (source.tracks.len() + active_named.len() + source.morph_tracks.len()).max(1);
        let sample_rate = [SAMPLE_RATE, 30.0, 20.0, 15.0]
            .into_iter()
            .find(|&rate| {
                let intervals = (source.duration * rate).ceil() as usize;
                intervals > 0
                    && intervals.saturating_add(1).saturating_mul(total_tracks)
                        <= TARGET_COMPILED_SAMPLES
            })
            .unwrap_or(15.0);
        let intervals = (source.duration * sample_rate).ceil() as usize;
        ensure!(
            intervals > 0 && intervals.saturating_add(1).saturating_mul(total_tracks) <= MAX_VALUES,
            "Animation is too large to compile"
        );
        let mut times: Vec<_> = (0..intervals)
            .map(|index| index as f32 / sample_rate)
            .take_while(|&time| time < source.duration)
            .collect();
        times.push(source.duration);
        let inverse_heading = Quat::from_rotation_y(-heading.unwrap_or(0.0).to_radians());
        let tracks = source
            .tracks
            .iter()
            .map(|track| {
                if matches!(track.sample(0.0), PoseValue::Hips(_)) {
                    let offsets = times
                        .iter()
                        .map(|&time| {
                            let PoseValue::Hips(position) = track.sample(time) else {
                                unreachable!("a track has one channel type");
                            };
                            (inverse_heading * ((position - source.rest_hips) / source.hips_height))
                                .to_array()
                        })
                        .collect();
                    SampledTrack::Hips { offsets }
                } else {
                    let rotations = times
                        .iter()
                        .map(|&time| {
                            let PoseValue::Rotation(rotation) = track.sample(time) else {
                                unreachable!("a track has one channel type");
                            };
                            let rotation = if track.bone == Bone::Hips {
                                inverse_heading * rotation
                            } else {
                                rotation
                            };
                            rotation.normalize().to_array()
                        })
                        .collect();
                    SampledTrack::Rotation {
                        bone: track.bone,
                        rotations,
                    }
                }
            })
            .collect();
        let named_tracks = active_named
            .iter()
            .map(|track| {
                let (translations, rotations) = times
                    .iter()
                    .map(|&time| track.sample(time))
                    .map(|(position, rotation)| (position.to_array(), rotation.to_array()))
                    .unzip();
                NamedSampledTrack {
                    name: track.name.clone(),
                    translations,
                    rotations,
                }
            })
            .collect();
        let morph_tracks = source
            .morph_tracks
            .iter()
            .map(|track| SampledMorphTrack {
                name: track.name.clone(),
                weights: times.iter().map(|&time| track.sample(time)).collect(),
            })
            .collect();
        let motion = Self {
            version: SCHEMA,
            name,
            duration: source.duration,
            times,
            authored_heading_degrees: heading,
            tracks,
            named_tracks,
            morph_tracks,
            authored_face_bones: source.authored_face_bones.clone(),
        };
        motion.validate()?;
        Ok(motion)
    }

    pub(crate) fn from_reference(
        name: String,
        times: Vec<f32>,
        tracks: Vec<SampledTrack>,
        heading: f32,
    ) -> Result<Self> {
        let duration = *times
            .last()
            .ok_or_else(|| anyhow::anyhow!("Empty reference timeline"))?;
        let motion = Self {
            version: SCHEMA,
            name,
            duration,
            times,
            authored_heading_degrees: Some(heading),
            tracks,
            named_tracks: Vec::new(),
            morph_tracks: Vec::new(),
            authored_face_bones: Vec::new(),
        };
        motion.validate()?;
        Ok(motion)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == SCHEMA,
            "Unsupported canonical animation version {}",
            self.version
        );
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 1024,
            "Invalid animation name"
        );
        ensure!(
            self.authored_heading_degrees
                .is_none_or(|v| v.is_finite() && v.abs() <= 360.0),
            "Invalid authored heading"
        );
        ensure!(
            self.duration.is_finite()
                && self.duration > 0.0
                && self.times.len() >= 2
                && self.times.first() == Some(&0.0)
                && self.times.last() == Some(&self.duration)
                && self
                    .times
                    .windows(2)
                    .all(|pair| pair[0] < pair[1] && pair[1].is_finite()),
            "Invalid canonical animation timeline"
        );
        ensure!(
            (!self.tracks.is_empty()
                || !self.named_tracks.is_empty()
                || !self.morph_tracks.is_empty())
                && self.times.len().saturating_mul(
                    self.tracks.len() + self.named_tracks.len() + self.morph_tracks.len()
                ) <= MAX_VALUES,
            "Invalid canonical track count"
        );
        let mut bones = HashSet::new();
        let mut hips = false;
        for track in &self.tracks {
            match track {
                SampledTrack::Rotation { bone, rotations } => {
                    ensure!(
                        bones.insert(*bone)
                            && rotations.len() == self.times.len()
                            && rotations.iter().all(|values| {
                                let q = Quat::from_array(*values);
                                q.is_finite() && (q.length_squared() - 1.0).abs() < 0.01
                            }),
                        "Invalid rotation channel for {bone:?}"
                    );
                }
                SampledTrack::Hips { offsets } => {
                    ensure!(
                        !hips
                            && offsets.len() == self.times.len()
                            && offsets.iter().all(|&v| Vec3::from_array(v).is_finite()),
                        "Invalid hips channel"
                    );
                    hips = true;
                }
            }
        }
        let mut names = HashSet::new();
        for track in &self.named_tracks {
            ensure!(
                !track.name.trim().is_empty()
                    && track.name.len() <= 1024
                    && names.insert(&track.name),
                "Invalid or duplicate named track"
            );
            ensure!(
                track.translations.len() == self.times.len()
                    && track.rotations.len() == self.times.len(),
                "Invalid named track sample count"
            );
            ensure!(
                track
                    .translations
                    .iter()
                    .all(|v| Vec3::from_array(*v).is_finite())
                    && track.rotations.iter().all(|v| {
                        let q = Quat::from_array(*v);
                        q.is_finite() && (q.length_squared() - 1.0).abs() < 0.01
                    }),
                "Invalid named track transform"
            );
        }
        let mut morph_names = HashSet::new();
        for track in &self.morph_tracks {
            ensure!(
                !track.name.trim().is_empty()
                    && track.name.len() <= 1024
                    && morph_names.insert(&track.name),
                "Invalid or duplicate morph track"
            );
            ensure!(
                track.weights.len() == self.times.len()
                    && track
                        .weights
                        .iter()
                        .all(|weight| weight.is_finite() && (0.0..=1.0).contains(weight)),
                "Invalid morph track weights"
            );
        }
        let mut face_bones = HashSet::new();
        ensure!(
            self.authored_face_bones.iter().all(|bone| {
                matches!(bone, Bone::LeftEye | Bone::RightEye | Bone::Jaw)
                    && face_bones.insert(*bone)
            }),
            "Invalid authored face bone list"
        );
        Ok(())
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        ensure!(
            bytes.len() as u64 <= MAX_FILE,
            "Canonical animation is too large"
        );
        Ok(bytes)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() as u64 <= MAX_FILE,
            "Canonical animation is too large"
        );
        let motion: Self = serde_json::from_slice(bytes)?;
        motion.validate()?;
        Ok(motion)
    }

    pub(crate) fn offset_joint_rotation(&mut self, joint: Bone, offset: Quat) {
        for track in &mut self.tracks {
            if let SampledTrack::Rotation { bone, rotations } = track
                && *bone == joint
            {
                for rotation in rotations {
                    *rotation = (offset * Quat::from_array(*rotation))
                        .normalize()
                        .to_array();
                }
            }
        }
    }

    pub(crate) fn into_clip(self) -> Clip {
        let mut clip = Clip::from_sampled_tracks(self.duration, self.times.clone(), self.tracks);
        clip.authored_face_bones = self.authored_face_bones;
        clip.set_named_tracks(self.times.clone(), self.named_tracks)
            .expect("canonical named tracks were validated");
        clip.set_morph_tracks(self.times, self.morph_tracks)
            .expect("canonical morph tracks were validated");
        clip
    }
}
