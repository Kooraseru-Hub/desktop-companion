//! App-owned animation assets. Importers sample source formats into this contract.
use crate::app::clip::{Clip, PoseValue, SampledTrack};
use anyhow::{Result, ensure};
use bevy::math::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
use std::collections::HashSet;

pub(crate) const SCHEMA: u32 = 1;
pub(crate) const COMPILER_REVISION: u32 = 1;
pub(crate) const MAX_FILE: u64 = 64 * 1024 * 1024;
const SAMPLE_RATE: f32 = 60.0;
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
}

impl Motion {
    pub(crate) fn compile(name: String, source: &Clip, heading: Option<f32>) -> Result<Self> {
        ensure!(
            heading.is_none_or(|angle| angle.is_finite() && angle.abs() <= 360.0),
            "Invalid authored heading"
        );
        let intervals = (source.duration * SAMPLE_RATE).ceil() as usize;
        ensure!(
            intervals > 0
                && intervals
                    .saturating_add(1)
                    .saturating_mul(source.tracks.len())
                    <= MAX_VALUES,
            "Animation is too large to compile at 60 Hz"
        );
        let mut times: Vec<_> = (0..intervals)
            .map(|index| index as f32 / SAMPLE_RATE)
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
        let motion = Self {
            version: SCHEMA,
            name,
            duration: source.duration,
            times,
            authored_heading_degrees: heading,
            tracks,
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
            !self.tracks.is_empty()
                && self.times.len().saturating_mul(self.tracks.len()) <= MAX_VALUES,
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

    pub(crate) fn into_clip(self) -> Clip {
        Clip::from_sampled_tracks(self.duration, self.times, self.tracks)
    }
}
