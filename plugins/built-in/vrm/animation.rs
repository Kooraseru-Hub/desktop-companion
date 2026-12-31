use anyhow::{Context, Result, bail, ensure};
use bevy::math::{Mat4, Quat, Vec3, Vec4};
use gltf::animation::{Interpolation, util::ReadOutputs};
use serde::{Deserialize, Serialize};
use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName;
use std::{collections::HashMap, sync::Arc};

/// Holds validated humanoid animation tracks and rest-pose retargeting metadata.
pub struct Clip {
    pub demo: bool,
    pub tracks: Vec<Track>,
    pub named_tracks: Vec<NamedTrack>,
    pub morph_tracks: Vec<MorphTrack>,
    /// Face bones explicitly present in the source, for facial companion clips.
    pub authored_face_bones: Vec<HumanBoneName>,
    pub duration: f32,
    pub hips_height: f32,
    pub rest_hips: Vec3,
}

/// A named facial expression sampled on the animation timeline.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SampledMorphTrack {
    pub name: String,
    pub weights: Vec<f32>,
}

pub struct MorphTrack {
    pub name: String,
    times: Arc<[f32]>,
    weights: Vec<f32>,
}

impl MorphTrack {
    pub fn sample(&self, seconds: f32) -> f32 {
        let index = self
            .times
            .partition_point(|time| *time <= seconds)
            .saturating_sub(1);
        let next = (index + 1).min(self.times.len() - 1);
        let dt = self.times[next] - self.times[index];
        let t = if dt > 0.0 {
            ((seconds - self.times[index]) / dt).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.weights[index] + (self.weights[next] - self.weights[index]) * t
    }
}

/// Model-specific local transform offsets, bound by an unambiguous node name.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamedSampledTrack {
    pub name: String,
    pub translations: Vec<[f32; 3]>,
    pub rotations: Vec<[f32; 4]>,
}

pub struct NamedTrack {
    pub name: String,
    times: Arc<[f32]>,
    translations: Vec<Vec3>,
    rotations: Vec<Quat>,
}

impl NamedTrack {
    pub fn sample(&self, seconds: f32) -> (Vec3, Quat) {
        let index = self
            .times
            .partition_point(|time| *time <= seconds)
            .saturating_sub(1);
        let next = (index + 1).min(self.times.len() - 1);
        let dt = self.times[next] - self.times[index];
        let t = if dt > 0.0 {
            ((seconds - self.times[index]) / dt).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (
            self.translations[index].lerp(self.translations[next], t),
            self.rotations[index].slerp(self.rotations[next], t),
        )
    }

    pub fn has_motion(&self) -> bool {
        self.translations.iter().any(|t| t.length_squared() > 1e-8)
            || self
                .rotations
                .iter()
                .any(|r| r.angle_between(Quat::IDENTITY) > 1e-5)
    }
}
/// Samples one humanoid bone channel using its authored interpolation and rest frame.
/// Keyframe storage is private so imported tracks retain validated sample counts.
pub struct Track {
    pub bone: HumanBoneName,
    times: Arc<[f32]>,
    values: Values,
    interpolation: Interpolation,
    rest_local: Quat,
    rest_world: Quat,
    parent_world: Mat4,
}
/// Runtime samples are already expressed in the canonical humanoid basis.
#[derive(Deserialize, Serialize)]
#[serde(tag = "channel", rename_all = "camelCase", deny_unknown_fields)]
pub enum SampledTrack {
    Rotation {
        bone: HumanBoneName,
        rotations: Vec<[f32; 4]>,
    },
    Hips {
        offsets: Vec<[f32; 3]>,
    },
}

enum Values {
    Rotation(Vec<Vec4>),
    Translation(Vec<Vec3>),
}
/// A sampled rest-frame rotation or hips translation for humanoid retargeting.
pub enum PoseValue {
    Rotation(Quat),
    Hips(Vec3),
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Extension {
    spec_version: String,
    humanoid: Humanoid,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Humanoid {
    human_bones: HashMap<HumanBoneName, NodeBinding>,
}
#[derive(Deserialize)]
struct NodeBinding {
    node: usize,
}

impl Clip {
    /// Constructs a playable clip from app-validated samples with a shared timeline.
    pub fn from_sampled_tracks(duration: f32, times: Vec<f32>, tracks: Vec<SampledTrack>) -> Self {
        let times: Arc<[f32]> = times.into();
        let tracks = tracks
            .into_iter()
            .map(|track| {
                let (bone, values) = match track {
                    SampledTrack::Rotation { bone, rotations } => (
                        bone,
                        Values::Rotation(rotations.into_iter().map(Vec4::from_array).collect()),
                    ),
                    SampledTrack::Hips { offsets } => (
                        HumanBoneName::Hips,
                        Values::Translation(offsets.into_iter().map(Vec3::from_array).collect()),
                    ),
                };
                Track {
                    bone,
                    values,
                    times: Arc::clone(&times),
                    interpolation: Interpolation::Linear,
                    rest_local: Quat::IDENTITY,
                    rest_world: Quat::IDENTITY,
                    parent_world: Mat4::IDENTITY,
                }
            })
            .collect();
        Self {
            demo: false,
            tracks,
            named_tracks: Vec::new(),
            morph_tracks: Vec::new(),
            authored_face_bones: Vec::new(),
            duration,
            hips_height: 1.0,
            rest_hips: Vec3::ZERO,
        }
    }

    /// Installs validated named morph curves sharing a timeline.
    pub fn set_morph_tracks(
        &mut self,
        times: Vec<f32>,
        tracks: Vec<SampledMorphTrack>,
    ) -> Result<()> {
        ensure!(
            !times.is_empty()
                && times.iter().all(|t| t.is_finite())
                && times.windows(2).all(|w| w[0] < w[1]),
            "invalid morph timeline"
        );
        ensure!(
            times.len().saturating_mul(tracks.len()) <= 4_000_000,
            "morph motion exceeds sample limit"
        );
        let mut names = std::collections::HashSet::new();
        for track in &tracks {
            ensure!(
                !track.name.trim().is_empty()
                    && track.name.len() <= 1024
                    && names.insert(&track.name),
                "invalid or duplicate morph name"
            );
            ensure!(
                track.weights.len() == times.len()
                    && track
                        .weights
                        .iter()
                        .all(|value| value.is_finite() && (0.0..=1.0).contains(value)),
                "invalid morph weights"
            );
        }
        let times: Arc<[f32]> = times.into();
        self.morph_tracks = tracks
            .into_iter()
            .map(|track| MorphTrack {
                name: track.name,
                times: Arc::clone(&times),
                weights: track.weights,
            })
            .collect();
        Ok(())
    }

    /// Adds model-specific channels sharing a validated timeline.
    pub fn set_named_tracks(
        &mut self,
        times: Vec<f32>,
        tracks: Vec<NamedSampledTrack>,
    ) -> Result<()> {
        ensure!(
            !times.is_empty()
                && times.iter().all(|t| t.is_finite())
                && times.windows(2).all(|w| w[0] < w[1]),
            "invalid named track timeline"
        );
        ensure!(
            times.len().saturating_mul(tracks.len()) <= 4_000_000,
            "named motion exceeds sample limit"
        );
        let mut names = std::collections::HashSet::new();
        for track in &tracks {
            ensure!(
                !track.name.trim().is_empty()
                    && track.name.len() <= 1024
                    && names.insert(&track.name),
                "invalid or duplicate named track"
            );
            ensure!(
                track.translations.len() == times.len() && track.rotations.len() == times.len(),
                "invalid named track sample count"
            );
            ensure!(
                track
                    .translations
                    .iter()
                    .all(|v| Vec3::from_array(*v).is_finite())
                    && track.rotations.iter().all(|v| {
                        let q = Quat::from_array(*v);
                        q.is_finite() && q.length_squared() > 1e-8
                    }),
                "invalid named track transform"
            );
        }
        let times: Arc<[f32]> = times.into();
        self.named_tracks = tracks
            .into_iter()
            .map(|track| NamedTrack {
                name: track.name,
                times: Arc::clone(&times),
                translations: track
                    .translations
                    .into_iter()
                    .map(Vec3::from_array)
                    .collect(),
                rotations: track
                    .rotations
                    .into_iter()
                    .map(|q| Quat::from_array(q).normalize())
                    .collect(),
            })
            .collect();
        Ok(())
    }

    /// Loads the bundled idle animation and marks it as the demonstration clip.
    ///
    /// # Errors
    /// Returns an error if bundled bytes do not satisfy the VRMA import contract.
    pub fn bundled_idle() -> Result<Self> {
        let mut clip = Self::from_bytes(include_bytes!(
            "../../../content/workshop/animations/idle.vrma"
        ))?;
        clip.demo = true;
        Ok(clip)
    }

    /// Imports self-contained VRMA bytes into humanoid tracks and rest transforms.
    ///
    /// # Errors
    /// Rejects malformed containers, unsupported buffers, invalid bindings, or keyframes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let file = gltf::Gltf::from_slice(bytes).context("invalid VRMA glTF container")?;
        let extension: Extension = serde_json::from_value(
            file.document
                .extension_value("VRMC_vrm_animation")
                .context("animation has no VRMC_vrm_animation extension")?
                .clone(),
        )?;
        ensure!(
            extension.spec_version == "1.0",
            "unsupported VRMA version {}",
            extension.spec_version
        );
        let blob = file
            .blob
            .as_ref()
            .context("VRMA must be a self-contained binary GLB file")?;
        ensure!(
            file.buffers()
                .all(|b| matches!(b.source(), gltf::buffer::Source::Bin)),
            "external animation buffers are not supported"
        );
        let mut matrices = vec![Mat4::IDENTITY; file.nodes().len()];
        let mut parents = vec![Mat4::IDENTITY; file.nodes().len()];
        fn visit(node: gltf::Node<'_>, parent: Mat4, matrices: &mut [Mat4], parents: &mut [Mat4]) {
            parents[node.index()] = parent;
            let matrix = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            matrices[node.index()] = matrix;
            for child in node.children() {
                visit(child, matrix, matrices, parents);
            }
        }
        let scene = file
            .default_scene()
            .or_else(|| file.scenes().next())
            .context("VRMA has no rest-pose scene")?;
        for root in scene.nodes() {
            visit(root, Mat4::IDENTITY, &mut matrices, &mut parents);
        }
        let bindings: HashMap<usize, HumanBoneName> = extension
            .humanoid
            .human_bones
            .iter()
            .map(|(name, node)| (node.node, *name))
            .collect();
        let hips = extension
            .humanoid
            .human_bones
            .get(&HumanBoneName::Hips)
            .context("VRMA has no hips mapping")?;
        let rest_hips = matrices
            .get(hips.node)
            .context("VRMA hips index is invalid")?
            .transform_point3(Vec3::ZERO);
        let hips_height = rest_hips.y;
        ensure!(
            hips_height.is_finite() && hips_height > 0.001,
            "VRMA rest hips height must be positive"
        );
        let animation = file.animations().next().context("VRMA has no animation")?;
        let mut tracks = Vec::new();
        let mut duration = 0.0_f32;
        let mut seen = Vec::new();
        for channel in animation.channels() {
            let target = channel.target();
            let node = target.node();
            let Some(&bone) = bindings.get(&node.index()) else {
                continue;
            };
            let channel_key = (node.index(), target.property());
            ensure!(
                !seen.contains(&channel_key),
                "duplicate animation channel for {bone:?}"
            );
            seen.push(channel_key);
            let reader = channel.reader(|_| Some(blob));
            let times: Vec<f32> = reader
                .read_inputs()
                .context("VRMA track has no times")?
                .collect();
            ensure!(
                !times.is_empty()
                    && times.iter().all(|t| t.is_finite() && *t >= 0.0)
                    && times.windows(2).all(|w| w[1] > w[0]),
                "VRMA times must be finite and strictly increasing"
            );
            duration = duration.max(*times.last().context("empty track")?);
            let values = match reader.read_outputs().context("VRMA track has no values")? {
                ReadOutputs::Rotations(values) => {
                    Values::Rotation(values.into_f32().map(Vec4::from_array).collect())
                }
                ReadOutputs::Translations(values) if bone == HumanBoneName::Hips => {
                    Values::Translation(values.map(Vec3::from_array).collect())
                }
                _ => bail!(
                    "unsupported VRMA humanoid channel {:?} on {bone:?}",
                    target.property()
                ),
            };
            let factor = if channel.sampler().interpolation() == Interpolation::CubicSpline {
                3
            } else {
                1
            };
            let count = match &values {
                Values::Rotation(v) => {
                    ensure!(v.iter().all(|q| q.is_finite()), "nonfinite rotation");
                    v.len()
                }
                Values::Translation(v) => {
                    ensure!(v.iter().all(|p| p.is_finite()), "nonfinite translation");
                    v.len()
                }
            };
            ensure!(
                count == times.len() * factor,
                "VRMA sampler values do not match times"
            );
            if let Values::Rotation(values) = &values {
                for index in 0..times.len() {
                    ensure!(
                        values[index * factor + if factor == 3 { 1 } else { 0 }].length() > 0.00001,
                        "zero-length rotation quaternion"
                    );
                }
            }
            let (_, rest_local, _) = Mat4::from_cols_array_2d(&node.transform().matrix())
                .to_scale_rotation_translation();
            let (_, rest_world, _) = matrices[node.index()].to_scale_rotation_translation();
            tracks.push(Track {
                bone,
                times: times.into(),
                values,
                interpolation: channel.sampler().interpolation(),
                rest_local,
                rest_world,
                parent_world: parents[node.index()],
            });
        }
        ensure!(
            duration > 0.0 && !tracks.is_empty(),
            "VRMA has no timed humanoid motion"
        );
        eprintln!(
            "Animation: VRMA 1.0, {} humanoid tracks, {duration:.2}s loop",
            tracks.len()
        );
        Ok(Self {
            demo: false,
            tracks,
            named_tracks: Vec::new(),
            morph_tracks: Vec::new(),
            authored_face_bones: Vec::new(),
            duration,
            hips_height,
            rest_hips,
        })
    }
}

impl Track {
    /// Samples this validated track, clamping time to its surrounding keyframes.
    /// Rotation output is expressed in the authored rest frame for retargeting.
    pub fn sample(&self, seconds: f32) -> PoseValue {
        let index = self
            .times
            .partition_point(|time| *time <= seconds)
            .saturating_sub(1);
        let next = (index + 1).min(self.times.len() - 1);
        let dt = self.times[next] - self.times[index];
        let t = if dt > 0.0 {
            ((seconds - self.times[index]) / dt).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cubic = self.interpolation == Interpolation::CubicSpline;
        let key = |i: usize| if cubic { i * 3 + 1 } else { i };
        match &self.values {
            Values::Rotation(values) => {
                let q = if cubic {
                    let a = values[key(index)];
                    let b = values[key(next)];
                    let interpolated =
                        hermite(a, values[index * 3 + 2] * dt, b, values[next * 3] * dt, t);
                    Quat::from_vec4(interpolated).normalize()
                } else {
                    let a = Quat::from_vec4(values[index]).normalize();
                    let b = Quat::from_vec4(values[next]).normalize();
                    if self.interpolation == Interpolation::Step {
                        a
                    } else {
                        a.slerp(b, t)
                    }
                };
                PoseValue::Rotation(
                    self.rest_world * self.rest_local.inverse() * q * self.rest_world.inverse(),
                )
            }
            Values::Translation(values) => {
                let p = if cubic {
                    hermite(
                        values[key(index)],
                        values[index * 3 + 2] * dt,
                        values[key(next)],
                        values[next * 3] * dt,
                        t,
                    )
                } else if self.interpolation == Interpolation::Step {
                    values[index]
                } else {
                    values[index].lerp(values[next], t)
                };
                PoseValue::Hips(self.parent_world.transform_point3(p))
            }
        }
    }
}

fn hermite<T>(a: T, out: T, b: T, input: T, t: f32) -> T
where
    T: std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    let t2 = t * t;
    let t3 = t2 * t;
    a * (2.0 * t3 - 3.0 * t2 + 1.0)
        + out * (t3 - 2.0 * t2 + t)
        + b * (-2.0 * t3 + 3.0 * t2)
        + input * (t3 - t2)
}
