//! Authoritative emote library, formation math, performer assignment,
//! monotonic performance clock, and multi-session runtime state.

use super::preferences::Store;
use crate::management::{
    ActivePerformer, DancePlayback, DurationSource, EmoteAssetStatus, EmoteDefinition,
    EmoteLibrary, EmotePreviewState, EndBehavior, FormationPreset, FormationSlotPose, MotionMode,
    PerformanceDiagnostics, PerformerMode, PerformerSlotDefinition, PreStartBehavior,
    RootMotionSettings,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};

pub(crate) const EMOTE_LIBRARY: &str = "emotes.library";
pub(crate) const EMOTE_SESSIONS: &str = "emotes.sessions";
pub(crate) const EMOTE_PREVIEW: &str = "emotes.preview";
pub(crate) const CACHE_ASSET_DURATIONS: &str = "cache.asset_durations";
pub(crate) const LEGACY_MIGRATION_ORIGIN: &str = "emotes.legacy_v2";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct CachedAssetDuration {
    pub mtime_secs: u64,
    pub len: u64,
    pub duration_seconds: f64,
}

fn asset_cache_key(path: &Path) -> Option<(String, u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let canonical = std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    Some((canonical, mtime_secs, meta.len()))
}

pub(crate) fn lookup_cached_duration(store: &Store, path: &Path) -> Option<f64> {
    let (key, mtime_secs, len) = asset_cache_key(path)?;
    let map = store
        .get::<BTreeMap<String, CachedAssetDuration>>(CACHE_ASSET_DURATIONS)
        .ok()
        .flatten()?;
    let entry = map.get(&key)?;
    if entry.mtime_secs == mtime_secs && entry.len == len && entry.duration_seconds > 0.0 {
        Some(entry.duration_seconds)
    } else {
        None
    }
}

pub(crate) fn store_cached_duration(store: &Store, path: &Path, duration_seconds: f64) {
    if duration_seconds <= 0.0 {
        return;
    }
    let Some((key, mtime_secs, len)) = asset_cache_key(path) else {
        return;
    };
    let mut map = store
        .get::<BTreeMap<String, CachedAssetDuration>>(CACHE_ASSET_DURATIONS)
        .ok()
        .flatten()
        .unwrap_or_default();
    map.insert(
        key,
        CachedAssetDuration {
            mtime_secs,
            len,
            duration_seconds,
        },
    );
    let _ = store.set(CACHE_ASSET_DURATIONS, &map);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VmdCameraSample {
    /// Absolute Bevy-space camera position in meters for bone-based camera tracks.
    pub position_m: [f32; 3],
    /// Absolute Bevy-space look target for standard MMD camera tracks.
    pub target_m: Option<[f32; 3]>,
    /// Signed VMD distance from target in meters for standard MMD camera tracks.
    pub distance_m: Option<f32>,
    /// Rotation quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Vertical FOV in degrees (when provided by standard camera keyframes).
    pub fov_deg: Option<f32>,
    /// Whether the VMD requests perspective projection (`None` for bone camera rigs).
    pub perspective: Option<bool>,
}

impl VmdCameraSample {
    pub(crate) fn effective_fov(self) -> f32 {
        self.fov_deg
            .unwrap_or(crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG)
    }

    pub(crate) fn orthographic_view_height(self) -> f32 {
        const DEFAULT_HEIGHT_METERS: f32 = 4.32;
        self.distance_m
            .map(f32::abs)
            .filter(|distance| distance.is_finite() && *distance > 0.0)
            .map_or(DEFAULT_HEIGHT_METERS, |distance| {
                2.0 * distance * (self.effective_fov().to_radians() * 0.5).tan()
            })
    }
}

#[derive(Clone, Debug)]
struct VmdCameraKeyframe {
    frame: u32,
    position_m: [f32; 3],
    target_m: Option<[f32; 3]>,
    distance_m: Option<f32>,
    rotation: [f32; 4],
    rotation_euler: Option<[f32; 3]>,
    fov_deg: Option<f32>,
    perspective: Option<bool>,
    interpolation: [[u8; 4]; 6],
}

#[derive(Clone, Debug)]
pub(crate) struct VmdCameraTrack {
    keyframes: Vec<VmdCameraKeyframe>,
}

fn vmd_euler_to_bevy_quat(rx: f32, ry: f32, rz: f32) -> [f32; 4] {
    let (sx, cx) = (rx * 0.5).sin_cos();
    let (sy, cy) = (ry * 0.5).sin_cos();
    let (sz, cz) = (rz * 0.5).sin_cos();
    [
        sx * cy * cz - cx * sy * sz,
        -(cx * sy * cz + sx * cy * sz),
        -(cx * cy * sz - sx * sy * cz),
        cx * cy * cz + sx * sy * sz,
    ]
}

impl VmdCameraTrack {
    /// Parses either standard MMD camera keyframes (`cam_cnt > 0`) or bone-based
    /// camera rig tracks (`'全ての親'` / first bone track, e.g. `LiveCamera_POS.vmd`).
    pub(crate) fn from_file(path: &Path) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        Self::from_bytes(&data)
    }

    pub(crate) fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < 54 {
            return None;
        }
        const MMD_TO_METERS: f32 = 0.08;
        let read_u32 = |off: usize| -> Option<u32> {
            let b = data.get(off..off + 4)?;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let read_f32 = |off: usize| -> Option<f32> {
            let b = data.get(off..off + 4)?;
            Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let bone_cnt = read_u32(50)? as usize;
        let bone_end = 54usize.checked_add(bone_cnt.checked_mul(111)?)?;
        let morph_cnt = read_u32(bone_end)? as usize;
        let cam_off = bone_end
            .checked_add(4)?
            .checked_add(morph_cnt.checked_mul(23)?)?;

        let mut keyframes = Vec::new();
        if let Some(cam_cnt) = read_u32(cam_off)
            && cam_cnt > 0
        {
            let mut off = cam_off + 4;
            for _ in 0..cam_cnt {
                if off + 61 > data.len() {
                    break;
                }
                let frame = read_u32(off)?;
                let dist = read_f32(off + 4)?;
                let px = read_f32(off + 8)?;
                let py = read_f32(off + 12)?;
                let pz = read_f32(off + 16)?;
                let rx = read_f32(off + 20)?;
                let ry = read_f32(off + 24)?;
                let rz = read_f32(off + 28)?;
                let mut interpolation = [[0u8; 4]; 6];
                for (channel, curve) in interpolation.iter_mut().enumerate() {
                    curve.copy_from_slice(&data[off + 32 + channel * 4..off + 36 + channel * 4]);
                }
                let fov = read_u32(off + 56)? as f32;
                let rotation = vmd_euler_to_bevy_quat(rx, ry, rz);
                keyframes.push(VmdCameraKeyframe {
                    frame,
                    // VMD stores an absolute look target and distance. Preserve both
                    // so rendering can reconstruct the authored camera pose exactly.
                    position_m: [0.0; 3],
                    target_m: Some([px * MMD_TO_METERS, py * MMD_TO_METERS, -pz * MMD_TO_METERS]),
                    distance_m: Some(dist * MMD_TO_METERS),
                    rotation,
                    rotation_euler: Some([rx, ry, rz]),
                    fov_deg: (fov > 0.0 && fov < 180.0).then_some(fov),
                    perspective: Some(data[off + 60] == 0),
                    interpolation,
                });
                off += 61;
            }
        } else if bone_cnt > 0 {
            // Bone-based camera rig VMD (e.g. MMD `camera.pmx` + `LiveCamera_POS.vmd`).
            let mut off = 54usize;
            for _ in 0..bone_cnt {
                if off + 111 > data.len() {
                    break;
                }
                let frame = read_u32(off + 15)?;
                let px = read_f32(off + 19)?;
                let py = read_f32(off + 23)?;
                let pz = read_f32(off + 27)?;
                let qx = read_f32(off + 31)?;
                let qy = read_f32(off + 35)?;
                let qz = read_f32(off + 39)?;
                let qw = read_f32(off + 43)?;
                let mut interpolation = [[0u8; 4]; 6];
                for (channel, curve) in interpolation.iter_mut().take(4).enumerate() {
                    curve.copy_from_slice(&[
                        data[off + 47 + channel],
                        data[off + 51 + channel],
                        data[off + 55 + channel],
                        data[off + 59 + channel],
                    ]);
                }
                keyframes.push(VmdCameraKeyframe {
                    frame,
                    // Convert MMD left-handed (+Z into screen) to Bevy right-handed (+Z out of screen).
                    position_m: [px * MMD_TO_METERS, py * MMD_TO_METERS, -pz * MMD_TO_METERS],
                    target_m: None,
                    distance_m: None,
                    // Reflect the bone rotation across Z, like the model's bones.
                    rotation: [-qx, -qy, qz, qw],
                    rotation_euler: None,
                    fov_deg: None,
                    perspective: None,
                    interpolation,
                });
                off += 111;
            }
        }

        if keyframes.is_empty() {
            return None;
        }
        keyframes.sort_by_key(|k| k.frame);
        Some(Self { keyframes })
    }

    /// Hard-cut cues from the existing camera decoder. Dense rig exports use
    /// the same neighboring-motion comparison as the root detector.
    pub(crate) fn cut_frames(&self) -> Vec<u32> {
        use bevy::math::{Quat, Vec3};
        let rate = |a: &VmdCameraKeyframe, b: &VmdCameraKeyframe| {
            let span = b.frame.saturating_sub(a.frame).max(1) as f32;
            let point =
                |key: &VmdCameraKeyframe| Vec3::from(key.target_m.unwrap_or(key.position_m));
            let movement = point(a).distance(point(b))
                + (a.distance_m.unwrap_or(0.0) - b.distance_m.unwrap_or(0.0)).abs();
            let turn = Quat::from_array(a.rotation)
                .normalize()
                .angle_between(Quat::from_array(b.rotation).normalize())
                .abs();
            let lens = (a.fov_deg.unwrap_or(35.0) - b.fov_deg.unwrap_or(35.0)).abs();
            (movement * 2.0 + turn * 3.0 + lens / 10.0) / span
        };
        self.keyframes
            .windows(2)
            .enumerate()
            .filter_map(|(index, pair)| {
                let [a, b] = [&pair[0], &pair[1]];
                let speed = rate(a, b);
                let neighbors = self.keyframes
                    [index.saturating_sub(3)..(index + 5).min(self.keyframes.len())]
                    .windows(2)
                    .filter(|pair| pair[1].frame != b.frame)
                    .map(|pair| rate(&pair[0], &pair[1]))
                    .collect::<Vec<_>>();
                let surrounding = crate::app::root_motion::median(neighbors);
                let abrupt = b.frame == a.frame + 1 && speed >= 0.8 && speed >= surrounding * 3.0;
                (abrupt
                    || a.perspective
                        .zip(b.perspective)
                        .is_some_and(|(a, b)| a != b))
                .then_some(b.frame)
            })
            .collect()
    }

    pub(crate) fn editor_sample(&self, time_seconds: f64) -> serde_json::Value {
        let time = time_seconds.max(0.0);
        let sample = self.sample(time);
        let frame = time * 30.0;
        let nearest_fov = self
            .keyframes
            .iter()
            .filter(|key| key.fov_deg.is_some())
            .min_by(|a, b| {
                (f64::from(a.frame) - frame)
                    .abs()
                    .total_cmp(&(f64::from(b.frame) - frame).abs())
            })
            .and_then(|key| key.fov_deg);
        serde_json::json!({
            "boneRig": sample.perspective.is_none(),
            "hasOrthographic": self.keyframes.iter().any(|key| key.perspective == Some(false)),
            "projection": if sample.perspective == Some(false) { "orthographic" } else { "perspective" },
            "fovDeg": sample.effective_fov(),
            "viewHeight": sample.orthographic_view_height(),
            "nearestFovDeg": nearest_fov,
            "distanceMeters": sample.distance_m.map(f32::abs).unwrap_or_else(|| {
                sample.position_m.iter().map(|axis| axis * axis).sum::<f32>().sqrt()
            }),
        })
    }

    pub(crate) fn sample(&self, time_seconds: f64) -> VmdCameraSample {
        let target_frame = (time_seconds.max(0.0) * 30.0) as f32;
        if self.keyframes.len() == 1 || target_frame <= self.keyframes[0].frame as f32 {
            let k = &self.keyframes[0];
            return VmdCameraSample {
                position_m: k.position_m,
                target_m: k.target_m,
                distance_m: k.distance_m,
                rotation: k.rotation,
                fov_deg: k.fov_deg,
                perspective: k.perspective,
            };
        }
        let last = self.keyframes.last().expect("non-empty keyframes");
        if target_frame >= last.frame as f32 {
            return VmdCameraSample {
                position_m: last.position_m,
                target_m: last.target_m,
                distance_m: last.distance_m,
                rotation: last.rotation,
                fov_deg: last.fov_deg,
                perspective: last.perspective,
            };
        }
        let idx = self
            .keyframes
            .partition_point(|k| (k.frame as f32) < target_frame);
        let a = &self.keyframes[idx.saturating_sub(1)];
        let b = &self.keyframes[idx];
        let span = b.frame.saturating_sub(a.frame) as f32;
        let linear_t = if span <= 1.0 {
            if target_frame >= b.frame as f32 {
                1.0
            } else {
                0.0
            }
        } else {
            ((target_frame - a.frame as f32) / span).clamp(0.0, 1.0)
        };
        let bezier_t = |curve: [u8; 4]| {
            let [x1, y1, x2, y2] = curve.map(|v| (v as f32 / 127.0).clamp(0.0, 1.0));
            let cubic = |p1: f32, p2: f32, t: f32| {
                3.0 * (1.0 - t).powi(2) * t * p1 + 3.0 * (1.0 - t) * t.powi(2) * p2 + t.powi(3)
            };
            let mut lo = 0.0;
            let mut hi = 1.0;
            let mut u = linear_t;
            for _ in 0..12 {
                let x = cubic(x1, x2, u);
                if (x - linear_t).abs() < 1e-5 {
                    break;
                }
                if x < linear_t {
                    lo = u;
                } else {
                    hi = u;
                }
                u = (lo + hi) * 0.5;
            }
            cubic(y1, y2, u)
        };
        let lerp = |u: f32, v: f32, curve: [u8; 4]| {
            let t = bezier_t(curve);
            u + (v - u) * t
        };
        let position_m = [
            lerp(a.position_m[0], b.position_m[0], b.interpolation[0]),
            lerp(a.position_m[1], b.position_m[1], b.interpolation[1]),
            lerp(a.position_m[2], b.position_m[2], b.interpolation[2]),
        ];
        let target_m = match (a.target_m, b.target_m) {
            (Some(ta), Some(tb)) => Some([
                lerp(ta[0], tb[0], b.interpolation[0]),
                lerp(ta[1], tb[1], b.interpolation[1]),
                lerp(ta[2], tb[2], b.interpolation[2]),
            ]),
            _ => None,
        };
        let distance_m = match (a.distance_m, b.distance_m) {
            (Some(da), Some(db)) => Some(lerp(da, db, b.interpolation[4])),
            _ => None,
        };
        let fov_deg = match (a.fov_deg, b.fov_deg) {
            (Some(fa), Some(fb)) => Some(lerp(fa, fb, b.interpolation[5])),
            (Some(fa), None) => Some(fa),
            (None, Some(fb)) => Some(fb),
            (None, None) => None,
        };
        // Shortest-path quaternion nlerp (prevents spinning across q / -q double-cover flips).
        let rotation_t = bezier_t(b.interpolation[3]);
        let rotation = if let (Some(ra), Some(rb)) = (a.rotation_euler, b.rotation_euler) {
            vmd_euler_to_bevy_quat(
                ra[0] + (rb[0] - ra[0]) * rotation_t,
                ra[1] + (rb[1] - ra[1]) * rotation_t,
                ra[2] + (rb[2] - ra[2]) * rotation_t,
            )
        } else {
            let dot = a.rotation[0] * b.rotation[0]
                + a.rotation[1] * b.rotation[1]
                + a.rotation[2] * b.rotation[2]
                + a.rotation[3] * b.rotation[3];
            let sign = if dot < 0.0 { -1.0 } else { 1.0 };
            let qx = a.rotation[0] + (b.rotation[0] * sign - a.rotation[0]) * rotation_t;
            let qy = a.rotation[1] + (b.rotation[1] * sign - a.rotation[1]) * rotation_t;
            let qz = a.rotation[2] + (b.rotation[2] * sign - a.rotation[2]) * rotation_t;
            let qw = a.rotation[3] + (b.rotation[3] * sign - a.rotation[3]) * rotation_t;
            let qlen = (qx * qx + qy * qy + qz * qz + qw * qw).sqrt().max(1e-6);
            [qx / qlen, qy / qlen, qz / qlen, qw / qlen]
        };
        VmdCameraSample {
            position_m,
            target_m,
            distance_m,
            rotation,
            fov_deg,
            perspective: if linear_t < 1.0 {
                a.perspective
            } else {
                b.perspective
            },
        }
    }
}

pub(crate) fn load_camera_track_cached(path: &str) -> Option<Arc<VmdCameraTrack>> {
    type Entry = (
        Option<crate::app::root_motion::FileRevision>,
        Option<Arc<VmdCameraTrack>>,
    );
    static CACHE: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let revision = crate::app::root_motion::file_revision(Path::new(path));
    if let Ok(guard) = cache.lock()
        && let Some((cached_revision, track)) = guard.get(path)
        && *cached_revision == revision
    {
        return track.clone();
    }
    let parsed = VmdCameraTrack::from_file(Path::new(path)).map(Arc::new);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_owned(), (revision, parsed.clone()));
    }
    parsed
}

pub(crate) fn load_preview(store: &Store) -> Result<Option<EmotePreviewState>> {
    Ok(store
        .get::<Option<EmotePreviewState>>(EMOTE_PREVIEW)?
        .flatten())
}

pub(crate) fn save_preview(store: &Store, preview: &Option<EmotePreviewState>) -> Result<()> {
    store.set(EMOTE_PREVIEW, preview)
}

pub(crate) fn preview_for_character<'a>(
    preview: &'a EmotePreviewState,
    character_id: &str,
) -> Option<&'a ActivePerformer> {
    preview
        .performers
        .iter()
        .find(|p| p.character_id == character_id)
}

/// Detects camera-only PMX rig files (e.g. MMD `camera.pmx` at ~310 bytes)
/// so they are never imported as broken invisible character models.
pub(crate) fn is_camera_only_pmx(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "pmx" {
        return false;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    // Real character PMX models are tens of KB to tens of MB; camera rigs are tiny (< 4 KB).
    len > 0 && len < 4096 || (name.contains("camera") && len < 65_536)
}

/// Scans a folder (e.g. `Umapyoi Legend/motion/`) and builds an `EmoteDefinition`
/// automatically pairing performer motions, audio, camera motion, and camera rig.
pub(crate) fn import_folder(directory: &Path) -> Result<EmoteDefinition> {
    ensure!(
        directory.is_dir(),
        "Not a directory: {}",
        directory.display()
    );
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .with_context(|| format!("Reading directory {}", directory.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    entries.sort();

    let mut body_motions = Vec::new();
    let mut audio_path = None;
    let mut camera_motion_path = None;
    let mut camera_rig_path = None;

    for path in entries {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name_lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let full = path.to_string_lossy().into_owned();

        match ext.as_str() {
            "wav" | "ogg" | "mp3" | "flac" => {
                if audio_path.is_none() {
                    audio_path = Some(full);
                }
            }
            "pmx" => {
                if is_camera_only_pmx(&path) && camera_rig_path.is_none() {
                    camera_rig_path = Some(full);
                }
            }
            "vmd" | "vrma" | "dcmotion" | "anim" => {
                if name_lower.contains("camera") || name_lower.starts_with("cam_") {
                    if camera_motion_path.is_none() {
                        camera_motion_path = Some(full);
                    }
                } else if !name_lower.starts_with("facial_") && !name_lower.contains("lip") {
                    body_motions.push(full);
                }
            }
            _ => {}
        }
    }

    ensure!(
        !body_motions.is_empty(),
        "No motion files (.vmd, .vrma, .dcmotion, .anim) found in {}",
        directory.display()
    );

    // Prefer parent folder name when the selected folder is literally "motion".
    let folder_name = directory
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Imported Emote");
    let display_name = if folder_name.eq_ignore_ascii_case("motion") {
        directory
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or(folder_name)
    } else {
        folder_name
    }
    .to_owned();

    let (motion_mode, shared_motion_path, performer_mode, slots) = if body_motions.len() == 1 {
        (
            MotionMode::Shared,
            body_motions.into_iter().next(),
            PerformerMode::Automatic,
            Vec::new(),
        )
    } else {
        let slots = body_motions
            .into_iter()
            .enumerate()
            .map(|(i, p)| PerformerSlotDefinition {
                id: new_id(),
                label: format!("Pos {i}"),
                motion_path: Some(p),
                timing_offset_ms: 0,
                pre_start: PreStartBehavior::HoldFirstPose,
                offset_x: 0.0,
                offset_y: 0.0,
                offset_z: 0.0,
                yaw_degrees: 0.0,
            })
            .collect();
        (
            MotionMode::Individual,
            None,
            PerformerMode::FixedSlots,
            slots,
        )
    };

    let camera_enabled = camera_motion_path.is_some() || camera_rig_path.is_some();
    let formation = FormationPreset::None;
    Ok(EmoteDefinition {
        schema_version: 2,
        id: new_id(),
        name: display_name,
        motion_mode,
        shared_motion_path,
        audio_path,
        performer_mode,
        formation,
        camera_enabled,
        camera_motion_path,
        camera_rig_path,
        camera_scale: 1.0,
        camera_framing: Default::default(),
        camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
        camera_settings: None,
        slots,
        ..Default::default()
    })
}

/// Hard-resync audio drift threshold during continuous playback.
/// Rodio/PipeWire/ALSA `Sink::get_pos()` has normal buffer latency jitter (30–120 ms),
/// so seeking continuously below this threshold causes audible crackling/corruption.
pub(crate) const AUDIO_DRIFT_THRESHOLD_SECONDS: f64 = 0.75;
/// Minimum cooldown between automatic drift-recovery seeks.
pub(crate) const AUDIO_RESEEK_COOLDOWN_MS: u64 = 1200;

/// Returns the shared monotonic clock timestamp in milliseconds.
///
/// On Linux this reads `CLOCK_MONOTONIC` directly so independent processes
/// (`perCharacter`, `sharedWorld`, management CLI) share an identical time base
/// immune to wall-clock adjustments.
pub(crate) fn monotonic_now_ms() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(ts) = nix::time::clock_gettime(nix::time::ClockId::CLOCK_MONOTONIC) {
            let secs = ts.tv_sec().max(0) as u64;
            let nanos = ts.tv_nsec().max(0) as u64;
            return secs.saturating_mul(1000).saturating_add(nanos / 1_000_000);
        }
    }
    now_unix_ms()
}

pub(crate) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SessionSample {
    /// Current performance clock position in seconds (`0.0..=duration_seconds`).
    pub position_seconds: f64,
    /// True when a non-looping performance has reached its end with `ReturnToIdle`.
    pub finished_return_idle: bool,
    /// True when a non-looping performance is paused on its final pose (`HoldFinalPose`).
    pub holding_final_pose: bool,
}

/// Evaluates the centralized monotonic performance clock without frame-to-frame accumulation.
pub(crate) fn compute_session_time(session: &DancePlayback, now_mono_ms: u64) -> SessionSample {
    let dur = session.duration_seconds.max(0.0);
    let speed = session.speed.clamp(0.1, 4.0);
    let raw = if session.playing {
        let elapsed_ms = if session.anchor_monotonic_ms > 0 {
            now_mono_ms.saturating_sub(session.anchor_monotonic_ms)
        } else {
            now_unix_ms().saturating_sub(session.updated_unix_ms)
        };
        session.position_seconds + (elapsed_ms as f64 / 1000.0) * speed
    } else {
        session.position_seconds
    };

    if session.looping && dur > 0.0 {
        return SessionSample {
            position_seconds: raw.rem_euclid(dur),
            finished_return_idle: false,
            holding_final_pose: false,
        };
    }

    if dur > 0.0 && raw >= dur {
        return match session.end_behavior {
            EndBehavior::ReturnToIdle => SessionSample {
                position_seconds: dur,
                finished_return_idle: true,
                holding_final_pose: false,
            },
            EndBehavior::HoldFinalPose => SessionSample {
                position_seconds: dur,
                finished_return_idle: false,
                holding_final_pose: true,
            },
        };
    }

    SessionSample {
        position_seconds: raw.max(0.0),
        finished_return_idle: false,
        holding_final_pose: session.hold_at_end,
    }
}

/// Re-anchors a session clock to the exact current monotonic position before changing
/// play/pause state, speed, or seeking.
pub(crate) fn reanchor_session(session: &mut DancePlayback, now_mono_ms: u64) {
    let sample = compute_session_time(session, now_mono_ms);
    session.position_seconds = sample.position_seconds;
    session.anchor_monotonic_ms = now_mono_ms;
    session.updated_unix_ms = now_unix_ms();
}

/// Result of evaluating an individual performer's motion track relative to the session clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TrackSample {
    /// Positive timing offset has not elapsed yet and `PreStartBehavior::StayIdle` is active.
    StayIdle,
    /// Sample clip at the returned time in seconds (`0.0..=clip_duration`).
    Sample(f32),
    /// Non-looping track has finished and `EndBehavior::ReturnToIdle` is active.
    FinishedIdle,
}

/// Evaluates an individual performer's motion track independently of whole-performance looping.
///
/// Timing-offset semantics:
/// - `timing_offset_ms > 0`: delays start by that many milliseconds.
///   While `local_time < 0`, `HoldFirstPose` returns `Sample(0.0)` and `StayIdle` returns `StayIdle`.
/// - `timing_offset_ms < 0`: starts ahead into the motion by `|timing_offset_ms|`.
pub(crate) fn evaluate_track_time(
    session_time_seconds: f64,
    clip_duration_seconds: f64,
    timing_offset_ms: i32,
    motion_loop: bool,
    end_behavior: EndBehavior,
    pre_start: PreStartBehavior,
) -> TrackSample {
    let dur = clip_duration_seconds.max(0.001);
    let local_time = session_time_seconds - (timing_offset_ms as f64 / 1000.0);

    if local_time < 0.0 {
        return match pre_start {
            PreStartBehavior::HoldFirstPose => TrackSample::Sample(0.0),
            PreStartBehavior::StayIdle => TrackSample::StayIdle,
        };
    }

    if motion_loop {
        return TrackSample::Sample(local_time.rem_euclid(dur) as f32);
    }

    if local_time >= dur {
        return match end_behavior {
            EndBehavior::HoldFinalPose => TrackSample::Sample(dur as f32),
            EndBehavior::ReturnToIdle => TrackSample::FinishedIdle,
        };
    }

    TrackSample::Sample(local_time as f32)
}

/// Evaluates paired audio target time given the centralized session clock.
///
/// Positive `audio_offset_ms` delays audio relative to motion (returns `None` before start).
/// Negative `audio_offset_ms` starts audio ahead.
pub(crate) fn evaluate_audio_time(
    session_time_seconds: f64,
    audio_duration_seconds: Option<f64>,
    audio_offset_ms: i32,
    audio_loop: bool,
) -> Option<f64> {
    let local_time = session_time_seconds - (audio_offset_ms as f64 / 1000.0);
    if local_time < 0.0 {
        return None;
    }
    if let Some(dur) = audio_duration_seconds
        && dur > 0.0
    {
        if audio_loop {
            return Some(local_time.rem_euclid(dur));
        }
        if local_time >= dur {
            return None;
        }
    }
    Some(local_time)
}

/// Computes the performance duration from motion, audio, or the longest track.
pub(crate) fn compute_performance_duration(
    source: DurationSource,
    motion_duration: f64,
    audio_duration: Option<f64>,
) -> f64 {
    let motion = motion_duration.max(0.0);
    let audio = audio_duration.unwrap_or(0.0).max(0.0);
    let chosen = match source {
        DurationSource::Motion => motion,
        DurationSource::Audio => {
            if audio > 0.0 {
                audio
            } else {
                motion
            }
        }
        DurationSource::Longest => motion.max(audio),
    };
    chosen.max(0.1)
}

pub(crate) fn is_vmd_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("vmd"))
}

/// Extracts frame-0 `センター` (Center) position in Bevy meters (`× 0.08`, Z flipped)
/// from a `.vmd` motion file so `Default` layout places multi-performer packs
/// (e.g. `Live1001_Pos0..4.vmd`) in their authored stage formation automatically.
pub(crate) fn extract_vmd_center_position(path: &Path) -> Option<[f32; 3]> {
    if !is_vmd_path(path) {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.len() < 54 {
        return None;
    }
    let read_u32 = |off: usize| -> Option<u32> {
        let b = data.get(off..off + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let read_f32 = |off: usize| -> Option<f32> {
        let b = data.get(off..off + 4)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    // Shift-JIS encoding of "センター"
    const CENTER_SJIS: &[u8] = &[0x83, 0x5A, 0x83, 0x93, 0x83, 0x5E, 0x81, 0x5B];
    const MMD_TO_METERS: f32 = 0.08;
    let bone_cnt = read_u32(50)? as usize;
    let mut off = 54usize;
    let mut best: Option<(u32, [f32; 3])> = None;
    for _ in 0..bone_cnt {
        if off + 111 > data.len() {
            break;
        }
        let name_bytes = &data[off..off + 15];
        let trimmed = name_bytes.split(|&b| b == 0).next().unwrap_or(&[]);
        if trimmed == CENTER_SJIS {
            let frame = read_u32(off + 15)?;
            let px = read_f32(off + 19)?;
            let py = read_f32(off + 23)?;
            let pz = read_f32(off + 27)?;
            if best.is_none_or(|(bf, _)| frame < bf) {
                best = Some((
                    frame,
                    [px * MMD_TO_METERS, py * MMD_TO_METERS, -pz * MMD_TO_METERS],
                ));
                if frame == 0 {
                    break;
                }
            }
        }
        off += 111;
    }
    best.map(|(_, pos)| pos)
}

/// Computes authored stage offsets centered around the performer group centroid.
/// Returns empty `Vec` if no meaningful separation exists across the provided paths.
pub(crate) fn compute_authored_offsets(motion_paths: &[&str]) -> Vec<FormationSlotPose> {
    if motion_paths.len() < 2 {
        return Vec::new();
    }
    let mut raw: Vec<Option<[f32; 3]>> = Vec::with_capacity(motion_paths.len());
    let mut sum = [0.0_f32; 3];
    let mut count = 0usize;
    for &p in motion_paths {
        if let Some(pos) = extract_vmd_center_position(Path::new(p)) {
            sum[0] += pos[0];
            sum[1] += pos[1];
            sum[2] += pos[2];
            count += 1;
            raw.push(Some(pos));
        } else {
            raw.push(None);
        }
    }
    if count < 2 {
        return Vec::new();
    }
    let mean = [
        sum[0] / count as f32,
        sum[1] / count as f32,
        sum[2] / count as f32,
    ];
    let poses: Vec<FormationSlotPose> = raw
        .into_iter()
        .enumerate()
        .map(|(index, pos)| {
            let p = pos.unwrap_or(mean);
            FormationSlotPose {
                index,
                slot_id: None,
                offset_x: p[0] - mean[0],
                offset_y: p[1] - mean[1],
                offset_z: p[2] - mean[2],
                yaw_degrees: 0.0,
            }
        })
        .collect();
    let max_spread = poses
        .iter()
        .map(|p| (p.offset_x.powi(2) + p.offset_y.powi(2) + p.offset_z.powi(2)).sqrt())
        .fold(0.0_f32, f32::max);
    if max_spread < 0.05 {
        return Vec::new();
    }
    poses
}

/// Computes relative `[x, y, z]` offsets (meters) and `yaw_degrees` for a formation.
pub(crate) fn compute_formation(
    preset: FormationPreset,
    count: usize,
    spacing_percent: f32,
    character_scale: f32,
    slots: &[PerformerSlotDefinition],
) -> Vec<FormationSlotPose> {
    if count == 0 {
        return Vec::new();
    }
    let scale = character_scale.clamp(0.25, 4.0);
    // `spacing_percent` maps cleanly to meters (100.0 == 1.00 m) scaled by character size.
    let spacing = (spacing_percent.clamp(0.0, 1000.0) / 100.0) * scale;

    match preset {
        FormationPreset::None => Vec::new(),
        FormationPreset::Custom => (0..count)
            .map(|i| {
                if let Some(slot) = slots.get(i) {
                    FormationSlotPose {
                        index: i,
                        slot_id: Some(slot.id.clone()),
                        offset_x: slot.offset_x,
                        offset_y: slot.offset_y,
                        offset_z: slot.offset_z,
                        yaw_degrees: slot.yaw_degrees,
                    }
                } else {
                    let center = (count.saturating_sub(1)) as f32 * 0.5;
                    FormationSlotPose {
                        index: i,
                        slot_id: None,
                        offset_x: (i as f32 - center) * spacing,
                        offset_y: 0.0,
                        offset_z: 0.0,
                        yaw_degrees: 0.0,
                    }
                }
            })
            .collect(),
        FormationPreset::Line => {
            let center = (count.saturating_sub(1)) as f32 * 0.5;
            (0..count)
                .map(|i| FormationSlotPose {
                    index: i,
                    slot_id: slots.get(i).map(|s| s.id.clone()),
                    offset_x: (i as f32 - center) * spacing,
                    offset_y: 0.0,
                    offset_z: 0.0,
                    yaw_degrees: 0.0,
                })
                .collect()
        }
        FormationPreset::Circle => {
            if count == 1 {
                return vec![FormationSlotPose {
                    index: 0,
                    slot_id: slots.get(0).map(|s| s.id.clone()),
                    ..Default::default()
                }];
            }
            let min_radius = spacing * 0.85;
            let circumference_radius = (spacing * count as f32) / (2.0 * std::f32::consts::PI);
            let radius = min_radius.max(circumference_radius);
            (0..count)
                .map(|i| {
                    let angle = (i as f32 / count as f32) * std::f32::consts::TAU;
                    let x = radius * angle.sin();
                    let z = radius * angle.cos();
                    let yaw_degrees = (-x).atan2(-z).to_degrees();
                    FormationSlotPose {
                        index: i,
                        slot_id: slots.get(i).map(|s| s.id.clone()),
                        offset_x: x,
                        offset_y: 0.0,
                        offset_z: z,
                        yaw_degrees,
                    }
                })
                .collect()
        }
        FormationPreset::Grid => {
            let cols = (count as f32).sqrt().ceil() as usize;
            let rows = count.div_ceil(cols);
            let center_x = (cols.saturating_sub(1)) as f32 * 0.5;
            let center_z = (rows.saturating_sub(1)) as f32 * 0.5;
            (0..count)
                .map(|i| {
                    let r = i / cols;
                    let c = i % cols;
                    // Back rows sit slightly higher on Y and further back on Z so every performer stays visible.
                    let depth_offset = (r as f32 - center_z) * spacing;
                    let tier_y = r as f32 * 0.08 * scale;
                    FormationSlotPose {
                        index: i,
                        slot_id: slots.get(i).map(|s| s.id.clone()),
                        offset_x: (c as f32 - center_x) * spacing,
                        offset_y: tier_y,
                        offset_z: -depth_offset,
                        yaw_degrees: 0.0,
                    }
                })
                .collect()
        }
        FormationPreset::VFormation => (0..count)
            .map(|i| {
                if i == 0 {
                    return FormationSlotPose {
                        index: 0,
                        slot_id: slots.get(0).map(|s| s.id.clone()),
                        ..Default::default()
                    };
                }
                let rank = i.div_ceil(2) as f32;
                let side = if i % 2 == 1 { -1.0 } else { 1.0 };
                // Shoulder-to-shoulder wedge with clear Z depth separation per rank.
                FormationSlotPose {
                    index: i,
                    slot_id: slots.get(i).map(|s| s.id.clone()),
                    offset_x: side * rank * spacing * 0.58,
                    offset_y: 0.0,
                    offset_z: -rank * spacing * 0.45,
                    yaw_degrees: 0.0,
                }
            })
            .collect(),
    }
}

/// Updates live formation offsets while retaining the current performer assignments.
pub(crate) fn refresh_formation(
    emote: &EmoteDefinition,
    performers: &mut [ActivePerformer],
    scale: f32,
) {
    let fixed = emote.performer_mode == PerformerMode::FixedSlots;
    let authored = emote.formation == FormationPreset::None;
    let poses = if authored {
        let paths: Vec<_> = performers.iter().map(|p| p.motion_path.as_str()).collect();
        compute_authored_offsets(&paths)
    } else {
        let count = if fixed {
            performers.len().max(emote.slots.len())
        } else {
            performers.len()
        };
        compute_formation(
            emote.formation,
            count,
            emote.spacing_percent,
            scale,
            &emote.slots,
        )
    };
    for (index, performer) in performers.iter_mut().enumerate() {
        let slot_index = if fixed && !authored {
            performer
                .slot_id
                .as_deref()
                .and_then(|id| emote.slots.iter().position(|slot| slot.id == id))
                .unwrap_or(index)
        } else {
            index
        };
        let pose = poses.get(slot_index);
        performer.offset_x = pose.map_or(0.0, |pose| pose.offset_x);
        performer.offset_y = pose.map_or(0.0, |pose| pose.offset_y);
        performer.offset_z = pose.map_or(0.0, |pose| pose.offset_z);
        performer.yaw_degrees = pose.map_or(0.0, |pose| pose.yaw_degrees);
    }
}

/// Binds runtime characters to an emote definition using either Automatic formation
/// generation or Fixed Slots without mutating the persistent emote definition.
pub(crate) fn assign_performers(
    emote: &EmoteDefinition,
    character_ids: &[String],
    slot_assignments: &BTreeMap<String, String>,
    average_scale: f32,
) -> Result<Vec<ActivePerformer>> {
    ensure!(
        !character_ids.is_empty(),
        "No characters selected for performance"
    );

    let shared_motion = emote.shared_motion_path.as_deref().unwrap_or("");
    let mut performers = Vec::with_capacity(character_ids.len());

    match emote.performer_mode {
        PerformerMode::Automatic => {
            ensure!(
                !shared_motion.is_empty() || !emote.slots.is_empty(),
                "Emote has no motion assigned"
            );
            let poses = compute_formation(
                emote.formation,
                character_ids.len(),
                emote.spacing_percent,
                average_scale,
                &emote.slots,
            );
            for (i, char_id) in character_ids.iter().enumerate() {
                let pose = poses.get(i);
                let slot = emote.slots.get(i);
                let motion_path = if emote.motion_mode == MotionMode::Individual {
                    slot.and_then(|s| s.motion_path.as_deref())
                        .filter(|p| !p.is_empty())
                        .unwrap_or(shared_motion)
                } else {
                    shared_motion
                };
                if motion_path.is_empty() {
                    continue;
                }
                performers.push(ActivePerformer {
                    character_id: char_id.clone(),
                    slot_id: slot.map(|s| s.id.clone()),
                    slot_label: slot.map(|s| s.label.clone()),
                    motion_path: motion_path.to_owned(),
                    timing_offset_ms: slot.map_or(0, |s| s.timing_offset_ms),
                    pre_start: slot.map_or(PreStartBehavior::HoldFirstPose, |s| s.pre_start),
                    offset_x: pose.map_or(0.0, |p| p.offset_x),
                    offset_y: pose.map_or(0.0, |p| p.offset_y),
                    offset_z: pose.map_or(0.0, |p| p.offset_z),
                    yaw_degrees: pose.map_or(0.0, |p| p.yaw_degrees),
                });
            }
        }
        PerformerMode::FixedSlots => {
            let poses = compute_formation(
                emote.formation,
                emote.slots.len().max(character_ids.len()),
                emote.spacing_percent,
                average_scale,
                &emote.slots,
            );
            let mut used_slots = BTreeSet::new();
            for (i, char_id) in character_ids.iter().enumerate() {
                let slot_index = slot_assignments
                    .get(char_id)
                    .and_then(|wanted| emote.slots.iter().position(|s| &s.id == wanted))
                    .or_else(|| (0..emote.slots.len()).find(|idx| !used_slots.contains(idx)));
                let Some(idx) = slot_index else {
                    // Extra characters fall back to shared motion in formation order.
                    if shared_motion.is_empty() {
                        continue;
                    }
                    let pose = poses.get(i).cloned().unwrap_or_default();
                    performers.push(ActivePerformer {
                        character_id: char_id.clone(),
                        slot_id: None,
                        slot_label: None,
                        motion_path: shared_motion.to_owned(),
                        timing_offset_ms: 0,
                        pre_start: PreStartBehavior::HoldFirstPose,
                        offset_x: pose.offset_x,
                        offset_y: pose.offset_y,
                        offset_z: pose.offset_z,
                        yaw_degrees: pose.yaw_degrees,
                    });
                    continue;
                };
                used_slots.insert(idx);
                let slot = &emote.slots[idx];
                let motion_path = if emote.motion_mode == MotionMode::Individual {
                    slot.motion_path
                        .as_deref()
                        .filter(|p| !p.is_empty())
                        .unwrap_or(shared_motion)
                } else {
                    shared_motion
                };
                if motion_path.is_empty() {
                    continue;
                }
                let pose = poses.get(idx).cloned().unwrap_or_default();
                performers.push(ActivePerformer {
                    character_id: char_id.clone(),
                    slot_id: Some(slot.id.clone()),
                    slot_label: Some(slot.label.clone()),
                    motion_path: motion_path.to_owned(),
                    timing_offset_ms: slot.timing_offset_ms,
                    pre_start: slot.pre_start,
                    offset_x: pose.offset_x,
                    offset_y: pose.offset_y,
                    offset_z: pose.offset_z,
                    yaw_degrees: pose.yaw_degrees,
                });
            }
        }
    }

    ensure!(
        !performers.is_empty(),
        "No valid motion paths available for the selected performers"
    );
    // For Default layout (FormationPreset::None), auto-extract authored VMD `センター`
    // stage positions when performers have distinct multi-track motions (e.g. Pos0..Pos4).
    if emote.formation == FormationPreset::None && performers.len() >= 2 {
        let paths: Vec<&str> = performers.iter().map(|p| p.motion_path.as_str()).collect();
        let authored = compute_authored_offsets(&paths);
        for (p, pose) in performers.iter_mut().zip(authored.into_iter()) {
            p.offset_x = pose.offset_x;
            p.offset_y = pose.offset_y;
            p.offset_z = pose.offset_z;
            p.yaw_degrees = pose.yaw_degrees;
        }
    }
    Ok(performers)
}

/// Inspects an emote definition's motion and audio paths without modifying or pruning anything.
pub(crate) fn compute_asset_status(emote: &EmoteDefinition) -> EmoteAssetStatus {
    let missing_motion = emote
        .shared_motion_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .is_some_and(|p| !Path::new(p).exists());
    let missing_audio = emote
        .audio_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .is_some_and(|p| !Path::new(p).exists());
    let mut missing_slot_motions = Vec::new();
    for slot in &emote.slots {
        if let Some(p) = slot.motion_path.as_deref().filter(|p| !p.is_empty())
            && !Path::new(p).exists()
        {
            missing_slot_motions.push(slot.id.clone());
        }
    }
    EmoteAssetStatus {
        emote_id: emote.id.clone(),
        missing_motion,
        missing_audio,
        missing_slot_motions,
    }
}

pub(crate) fn new_id() -> String {
    #[cfg(target_os = "linux")]
    {
        return uuid::Uuid::new_v4().to_string();
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("emote-{}-{n}", now_unix_ms())
    }
}

pub(crate) fn load_library(store: &Store) -> Result<EmoteLibrary> {
    let mut library = store
        .get::<EmoteLibrary>(EMOTE_LIBRARY)?
        .unwrap_or_default();
    for emote in &mut library.emotes {
        emote.camera_settings.get_or_insert_with(|| {
            crate::management::EmoteCameraSettings::from_legacy(
                emote.camera_framing,
                emote.camera_fov_deg,
                emote.camera_scale,
            )
        });
    }
    Ok(library)
}

#[allow(dead_code)]
pub(crate) fn save_library(store: &Store, library: &EmoteLibrary) -> Result<()> {
    store.set(EMOTE_LIBRARY, library)
}

pub(crate) fn load_sessions(store: &Store) -> Result<Vec<DancePlayback>> {
    if let Some(mut sessions) = store.get::<Vec<DancePlayback>>(EMOTE_SESSIONS)? {
        let now = monotonic_now_ms();
        sessions.retain(|session| {
            !session.character_id.is_empty()
                || !session.performers.is_empty()
                || !session.assignments.is_empty()
                || !compute_session_time(session, now).finished_return_idle
        });
        return Ok(sessions);
    }
    // Compatibility fallback if only the legacy single-session key exists.
    if let Some(legacy) = store.get::<DancePlayback>(super::management::DANCE_PLAYBACK)? {
        return Ok(vec![legacy]);
    }
    Ok(Vec::new())
}

pub(crate) fn save_sessions(store: &Store, sessions: &[DancePlayback]) -> Result<()> {
    store.set(EMOTE_SESSIONS, &sessions)?;
    // Mirror the first active session into the legacy key so older readers remain in sync.
    let mirror = sessions.first().cloned();
    store.set(super::management::DANCE_PLAYBACK, &mirror)?;
    Ok(())
}

pub(crate) fn session_for_character<'a>(
    sessions: &'a [DancePlayback],
    character_id: &str,
) -> Option<&'a DancePlayback> {
    sessions.iter().find(|s| {
        s.performers.iter().any(|p| p.character_id == character_id)
            || s.assignments.contains_key(character_id)
            || s.character_id == character_id
    })
}

/// Removes a character from all active sessions so each character participates in
/// at most one performance at a time. Does not interrupt remaining performers.
pub(crate) fn detach_character_from_sessions(
    sessions: &mut Vec<DancePlayback>,
    character_id: &str,
) -> bool {
    let mut changed = false;
    let now_mono = monotonic_now_ms();
    sessions.retain_mut(|session| {
        let before = session.performers.len();
        session
            .performers
            .retain(|p| p.character_id != character_id);
        let removed_assign = session.assignments.remove(character_id).is_some();
        if session.performers.len() == before
            && !removed_assign
            && session.character_id != character_id
        {
            return true;
        }
        changed = true;
        let remaining_id = session
            .performers
            .first()
            .map(|p| p.character_id.clone())
            .or_else(|| session.assignments.keys().next().cloned());
        let Some(next_owner) = remaining_id else {
            return false;
        };
        if session.character_id == character_id {
            session.character_id = next_owner.clone();
            if let Some(p) = session
                .performers
                .iter()
                .find(|p| p.character_id == next_owner)
            {
                session.clip = p.motion_path.clone();
            }
        }
        if session.audio_owner_id == character_id || session.audio_owner_id.is_empty() {
            // Re-anchor smoothly without resetting playback position.
            reanchor_session(session, now_mono);
            session.audio_owner_id = next_owner;
        }
        true
    });
    changed
}

/// Exports a single emote definition as a versioned `.dcemote.json` manifest string.
pub(crate) fn export_manifest(emote: &EmoteDefinition) -> Result<String> {
    let manifest = serde_json::json!({
        "manifestType": "desktop-companion.emote",
        "manifestVersion": 1,
        "emote": emote,
    });
    serde_json::to_string_pretty(&manifest).context("Serializing emote manifest")
}

/// Parses and validates an imported `.dcemote.json` manifest string, assigning a fresh stable ID.
pub(crate) fn import_manifest(json: &str) -> Result<EmoteDefinition> {
    let value: serde_json::Value =
        serde_json::from_str(json).context("Invalid JSON in emote manifest")?;
    let emote_value = if let Some(inner) = value.get("emote") {
        inner.clone()
    } else {
        value
    };
    let mut emote: EmoteDefinition =
        serde_json::from_value(emote_value).context("Invalid emote definition schema")?;
    emote.schema_version = 2;
    emote.id = new_id();
    if emote.name.trim().is_empty() {
        emote.name = "Imported Emote".to_owned();
    }
    emote.speed = emote.speed.clamp(0.1, 4.0);
    emote.audio_volume = emote.audio_volume.clamp(0.0, 1.0);
    emote.spacing_percent = emote.spacing_percent.clamp(0.0, 500.0);
    for slot in &mut emote.slots {
        if slot.id.trim().is_empty() {
            slot.id = new_id();
        }
    }
    Ok(emote)
}

/// Atomically and idempotently migrates legacy Qt `management-ui.json` dance entries
/// into the Rust `emotes.library` without permanently binding character IDs.
pub(crate) fn migrate_legacy_dances(
    store: &mut Store,
    legacy_dances: &[serde_json::Value],
    default_root_motion: &RootMotionSettings,
) -> Result<EmoteLibrary> {
    let marker = format!("migration.{LEGACY_MIGRATION_ORIGIN}");
    if store.get::<bool>(&marker)?.unwrap_or(false) {
        return load_library(store);
    }

    let library = store.update::<EmoteLibrary>(EMOTE_LIBRARY, |lib| {
        let mut existing_ids: BTreeSet<String> = lib.emotes.iter().map(|e| e.id.clone()).collect();
        for entry in legacy_dances {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let raw_id = obj.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let stable_id = if raw_id.is_empty() {
                new_id()
            } else {
                format!("legacy-{raw_id}")
            };
            if existing_ids.contains(&stable_id) {
                continue;
            }
            existing_ids.insert(stable_id.clone());

            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Migrated Emote")
                .trim()
                .to_owned();
            let audio_path = obj
                .get("audioPath")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_owned);

            let mut clips: Vec<String> = Vec::new();
            if let Some(assigns) = obj.get("assignments").and_then(|v| v.as_object()) {
                for val in assigns.values() {
                    if let Some(p) = val.as_str().filter(|s| !s.is_empty()) {
                        clips.push(p.to_owned());
                    }
                }
            }
            let unique_clips: BTreeSet<&str> = clips.iter().map(String::as_str).collect();
            let is_shared = unique_clips.len() <= 1;

            let (motion_mode, shared_motion_path, performer_mode, slots) = if is_shared {
                (
                    MotionMode::Shared,
                    clips.into_iter().next(),
                    PerformerMode::Automatic,
                    Vec::new(),
                )
            } else {
                let slots = clips
                    .into_iter()
                    .enumerate()
                    .map(|(idx, path)| PerformerSlotDefinition {
                        id: format!("{stable_id}-slot-{}", idx + 1),
                        label: format!("Performer {}", idx + 1),
                        motion_path: Some(path),
                        timing_offset_ms: 0,
                        pre_start: PreStartBehavior::HoldFirstPose,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        offset_z: 0.0,
                        yaw_degrees: 0.0,
                    })
                    .collect();
                (
                    MotionMode::Individual,
                    None,
                    PerformerMode::FixedSlots,
                    slots,
                )
            };

            lib.emotes.push(EmoteDefinition {
                schema_version: 2,
                id: stable_id,
                name: if name.is_empty() {
                    "Migrated Emote".to_owned()
                } else {
                    name
                },
                motion_mode,
                shared_motion_path,
                speed: 1.0,
                looping: false,
                motion_loop: false,
                end_behavior: EndBehavior::ReturnToIdle,
                root_motion: default_root_motion.clone(),
                audio_path,
                audio_offset_ms: 0,
                audio_volume: 1.0,
                audio_loop: false,
                duration_source: DurationSource::Longest,
                performer_mode,
                formation: FormationPreset::None,
                spacing_percent: 100.0,
                placement_mode: crate::management::PlacementMode::Automatic,
                camera_enabled: false,
                camera_motion_path: None,
                camera_rig_path: None,
                camera_scale: 1.0,
                camera_framing: Default::default(),
                camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
                camera_settings: None,
                slots,
            });
        }
        Ok(())
    })?;
    store.set(&marker, &true)?;
    Ok(library)
}

/// Computes measurable synchronization diagnostics for a session.
pub(crate) fn build_diagnostics(
    session: &DancePlayback,
    render_mode: &str,
    audio_pos_seconds: Option<f64>,
    now_mono_ms: u64,
) -> PerformanceDiagnostics {
    let sample = compute_session_time(session, now_mono_ms);
    let expected_audio = evaluate_audio_time(
        sample.position_seconds,
        None,
        session.audio_offset_ms,
        session.audio_loop,
    );
    let audio_drift_ms = match (expected_audio, audio_pos_seconds) {
        (Some(exp), Some(actual)) => Some((actual - exp) * 1000.0),
        _ => None,
    };
    PerformanceDiagnostics {
        session_id: session.session_id.clone(),
        clock_source: "monotonic".to_owned(),
        participant_count: session.performers.len().max(session.assignments.len()),
        // All performers read the exact same monotonic clock anchor in the same frame tick.
        max_inter_performer_skew_ms: 0.0,
        audio_drift_ms,
        expected_position_seconds: sample.position_seconds,
        effective_speed: session.speed,
        render_mode: render_mode.to_owned(),
    }
}

#[allow(dead_code)]
pub(crate) fn validate_emote(emote: &EmoteDefinition) -> Result<()> {
    if emote.id.trim().is_empty() {
        bail!("Emote ID cannot be empty");
    }
    if emote.name.trim().is_empty() {
        bail!("Emote name cannot be empty");
    }
    ensure!(
        (0.1..=4.0).contains(&emote.speed),
        "Playback speed must be between 0.1x and 4.0x"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session(duration: f64, looping: bool, end: EndBehavior) -> DancePlayback {
        DancePlayback {
            session_id: "sess-1".into(),
            emote_id: Some("emote-1".into()),
            emote_name: Some("Test".into()),
            character_id: "c1".into(),
            audio_owner_id: "c1".into(),
            clip: "a.vrma".into(),
            assignments: BTreeMap::new(),
            performers: vec![ActivePerformer {
                character_id: "c1".into(),
                slot_id: None,
                slot_label: None,
                motion_path: "a.vrma".into(),
                timing_offset_ms: 0,
                pre_start: PreStartBehavior::HoldFirstPose,
                offset_x: 0.0,
                offset_y: 0.0,
                offset_z: 0.0,
                yaw_degrees: 0.0,
            }],
            playing: true,
            position_seconds: 0.0,
            duration_seconds: duration,
            speed: 1.0,
            looping,
            motion_loop: false,
            audio_loop: false,
            end_behavior: end,
            root_motion: RootMotionSettings::default(),
            placement_mode: crate::management::PlacementMode::Automatic,
            formation: crate::management::FormationPreset::None,
            volume: 0.8,
            emote_volume: 1.0,
            audio_path: None,
            audio_offset_ms: 0,
            has_audio: false,
            anchor_monotonic_ms: 10_000,
            updated_unix_ms: 0,
            camera_enabled: false,
            camera_motion_path: None,
            camera_rig_path: None,
            camera_scale: 1.0,
            camera_framing: Default::default(),
            camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
            camera_settings: None,
            hold_at_end: false,
            preview_only: false,
        }
    }

    #[test]
    fn monotonic_clock_never_drifts_on_loop_or_dropped_frames() {
        let s = sample_session(10.0, true, EndBehavior::ReturnToIdle);
        // Simulate 1000 loops + a 350ms frame drop: exact modulo, zero accumulation error.
        let sample = compute_session_time(&s, 10_000 + 10_000_350);
        assert!((sample.position_seconds - 0.35).abs() < 1e-6);
        assert!(!sample.finished_return_idle);
    }

    #[test]
    fn end_behavior_distinguishes_return_to_idle_and_hold_final() {
        let s_idle = sample_session(5.0, false, EndBehavior::ReturnToIdle);
        let r1 = compute_session_time(&s_idle, 16_000);
        assert!(r1.finished_return_idle);
        assert!(!r1.holding_final_pose);

        let s_hold = sample_session(5.0, false, EndBehavior::HoldFinalPose);
        let r2 = compute_session_time(&s_hold, 16_000);
        assert!(!r2.finished_return_idle);
        assert!(r2.holding_final_pose);
        assert!((r2.position_seconds - 5.0).abs() < 1e-6);
    }

    #[test]
    fn timing_offset_and_track_loop_are_independent_of_performance_loop() {
        // Delayed performer before start: HoldFirstPose vs StayIdle
        assert_eq!(
            evaluate_track_time(
                0.2,
                4.0,
                500,
                false,
                EndBehavior::ReturnToIdle,
                PreStartBehavior::HoldFirstPose
            ),
            TrackSample::Sample(0.0)
        );
        assert_eq!(
            evaluate_track_time(
                0.2,
                4.0,
                500,
                false,
                EndBehavior::ReturnToIdle,
                PreStartBehavior::StayIdle
            ),
            TrackSample::StayIdle
        );
        // Motion loops independently while session is at t=9.0s
        assert_eq!(
            evaluate_track_time(
                9.0,
                4.0,
                0,
                true,
                EndBehavior::ReturnToIdle,
                PreStartBehavior::HoldFirstPose
            ),
            TrackSample::Sample(1.0)
        );
        // Negative offset starts ahead into the motion
        assert_eq!(
            evaluate_track_time(
                0.5,
                4.0,
                -500,
                false,
                EndBehavior::ReturnToIdle,
                PreStartBehavior::HoldFirstPose
            ),
            TrackSample::Sample(1.0)
        );
    }

    #[test]
    fn formations_scale_cleanly_for_many_participants() {
        for count in [1usize, 3, 12, 32] {
            for preset in [
                FormationPreset::Line,
                FormationPreset::Circle,
                FormationPreset::Grid,
                FormationPreset::VFormation,
            ] {
                let poses = compute_formation(preset, count, 100.0, 1.0, &[]);
                assert_eq!(poses.len(), count);
                for p in &poses {
                    assert!(p.offset_x.is_finite());
                    assert!(p.offset_z.is_finite());
                    assert!(p.yaw_degrees.is_finite());
                }
            }
        }
    }

    #[test]
    fn detach_character_transfers_audio_owner_without_stopping_others() {
        let mut s = sample_session(30.0, true, EndBehavior::ReturnToIdle);
        s.performers.push(ActivePerformer {
            character_id: "c2".into(),
            slot_id: None,
            slot_label: None,
            motion_path: "a.vrma".into(),
            timing_offset_ms: 0,
            pre_start: PreStartBehavior::HoldFirstPose,
            offset_x: 1.0,
            offset_y: 0.0,
            offset_z: 0.0,
            yaw_degrees: 0.0,
        });
        let mut sessions = vec![s];
        assert!(detach_character_from_sessions(&mut sessions, "c1"));
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].audio_owner_id, "c2");
        assert_eq!(sessions[0].performers.len(), 1);
    }

    #[test]
    fn migration_is_atomic_and_idempotent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(&dir.path().join("state.sqlite"))?;
        let legacy = vec![serde_json::json!({
            "id": "uma-1",
            "name": "Uma Samba",
            "audioPath": "/tmp/uma.ogg",
            "assignments": {
                "char-a": "/tmp/samba.vrma",
                "char-b": "/tmp/samba.vrma"
            }
        })];
        let locks = RootMotionSettings {
            preserve_movement: false,
            lock_x: true,
            lock_y: false,
            lock_z: true,
            ..Default::default()
        };
        let lib1 = migrate_legacy_dances(&mut store, &legacy, &locks)?;
        assert_eq!(lib1.emotes.len(), 1);
        assert_eq!(lib1.emotes[0].root_motion.lock_x, true);
        assert_eq!(lib1.emotes[0].root_motion.lock_z, true);
        assert_eq!(lib1.emotes[0].motion_mode, MotionMode::Shared);

        // Re-running migration does not duplicate entries.
        let lib2 = migrate_legacy_dances(&mut store, &legacy, &locks)?;
        assert_eq!(lib2.emotes.len(), 1);
        Ok(())
    }

    #[test]
    fn manifest_round_trip_generates_fresh_id() -> Result<()> {
        let emote = EmoteDefinition {
            id: "orig-id".into(),
            name: "Wave".into(),
            shared_motion_path: Some("/tmp/wave.vrma".into()),
            ..Default::default()
        };
        let json = export_manifest(&emote)?;
        let imported = import_manifest(&json)?;
        assert_ne!(imported.id, "orig-id");
        assert_eq!(imported.name, "Wave");
        assert_eq!(
            imported.shared_motion_path.as_deref(),
            Some("/tmp/wave.vrma")
        );
        Ok(())
    }

    #[test]
    fn duration_cache_hits_and_invalidates_on_file_change() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(&dir.path().join("state.sqlite"))?;
        let file = dir.path().join("dance.vmd");
        std::fs::write(&file, b"initial")?;
        assert_eq!(lookup_cached_duration(&store, &file), None);

        store_cached_duration(&store, &file, 123.45);
        assert_eq!(lookup_cached_duration(&store, &file), Some(123.45));

        // Changing file length invalidates cached duration.
        std::fs::write(&file, b"initial-longer-payload")?;
        assert_eq!(lookup_cached_duration(&store, &file), None);
        Ok(())
    }

    #[test]
    fn preview_state_is_isolated_from_playback_sessions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(&dir.path().join("state.sqlite"))?;
        let preview = EmotePreviewState {
            emote_id: "e1".into(),
            formation: FormationPreset::Line,
            spacing_percent: 100.0,
            placement_mode: crate::management::PlacementMode::Automatic,
            performers: vec![ActivePerformer {
                character_id: "c1".into(),
                slot_id: None,
                slot_label: None,
                motion_path: "a.vmd".into(),
                timing_offset_ms: 0,
                pre_start: PreStartBehavior::HoldFirstPose,
                offset_x: 1.0,
                offset_y: 0.0,
                offset_z: 0.0,
                yaw_degrees: 0.0,
            }],
        };
        save_preview(&store, &Some(preview.clone()))?;
        assert_eq!(load_preview(&store)?, Some(preview));
        assert!(load_sessions(&store)?.is_empty());

        save_preview(&store, &None)?;
        assert_eq!(load_preview(&store)?, None);
        Ok(())
    }

    #[test]
    fn import_folder_detects_multi_motion_audio_and_camera_rig() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("Umapyoi Legend");
        let motion_dir = root.join("motion");
        std::fs::create_dir_all(&motion_dir)?;
        std::fs::write(motion_dir.join("Live1001_Pos0.vmd"), b"m0")?;
        std::fs::write(motion_dir.join("Live1001_Pos1.vmd"), b"m1")?;
        std::fs::write(motion_dir.join("LiveCamera_POS.vmd"), b"cam")?;
        std::fs::write(motion_dir.join("camera.pmx"), vec![0u8; 310])?;
        std::fs::write(motion_dir.join("wav.wav"), b"audio")?;

        assert!(is_camera_only_pmx(&motion_dir.join("camera.pmx")));
        let emote = import_folder(&motion_dir)?;
        assert_eq!(emote.name, "Umapyoi Legend");
        assert_eq!(emote.motion_mode, MotionMode::Individual);
        assert_eq!(emote.performer_mode, PerformerMode::FixedSlots);
        assert_eq!(emote.slots.len(), 2);
        assert!(
            emote
                .audio_path
                .as_deref()
                .unwrap_or("")
                .ends_with("wav.wav")
        );
        assert!(emote.camera_enabled);
        assert!(
            emote
                .camera_motion_path
                .as_deref()
                .unwrap_or("")
                .ends_with("LiveCamera_POS.vmd")
        );
        assert!(
            emote
                .camera_rig_path
                .as_deref()
                .unwrap_or("")
                .ends_with("camera.pmx")
        );
        Ok(())
    }

    #[test]
    fn vmd_camera_track_parses_bone_rig_and_interpolates() {
        let mut buf = vec![0u8; 54];
        buf[..25].copy_from_slice(b"Vocaloid Motion Data 0002");
        buf[50..54].copy_from_slice(&2u32.to_le_bytes()); // 2 bone frames

        let push_frame = |out: &mut Vec<u8>, frame: u32, x: f32, y: f32, z: f32| {
            let mut rec = vec![0u8; 111];
            rec[15..19].copy_from_slice(&frame.to_le_bytes());
            rec[19..23].copy_from_slice(&x.to_le_bytes());
            rec[23..27].copy_from_slice(&y.to_le_bytes());
            rec[27..31].copy_from_slice(&z.to_le_bytes());
            let (pitch, scalar) = 0.25_f32.sin_cos();
            rec[31..35].copy_from_slice(&pitch.to_le_bytes());
            rec[43..47].copy_from_slice(&scalar.to_le_bytes());
            for channel in 0..4 {
                rec[47 + channel] = 0;
                rec[51 + channel] = 0;
                rec[55 + channel] = 127;
                rec[59 + channel] = 127; // linear Bezier
            }
            out.extend_from_slice(&rec);
        };
        push_frame(&mut buf, 0, 0.0, 10.0, -100.0);
        push_frame(&mut buf, 30, 10.0, 20.0, -50.0);
        buf.extend_from_slice(&0u32.to_le_bytes()); // morph_cnt = 0
        buf.extend_from_slice(&0u32.to_le_bytes()); // cam_cnt = 0

        let track = VmdCameraTrack::from_bytes(&buf).expect("should parse bone camera rig");
        let start = track.sample(0.0);
        assert!((start.position_m[1] - 0.8).abs() < 1e-6);
        assert!((start.position_m[2] - 8.0).abs() < 1e-6);

        let mid_raw = track.sample(0.5); // frame 15
        assert!((mid_raw.position_m[0] - 0.4).abs() < 1e-4);
        assert!((mid_raw.position_m[1] - 1.2).abs() < 1e-4);
        // Z flipped from MMD (-75 * 0.08 = -6.0) to Bevy (+6.0).
        assert!((mid_raw.position_m[2] - 6.0).abs() < 1e-4);
        let expected = bevy::math::Quat::from_rotation_x(-0.5);
        let actual = bevy::math::Quat::from_array(mid_raw.rotation);
        assert!(actual.angle_between(expected) < 1e-4);

        // Validate real Umapyoi Legend LiveCamera_POS.vmd if present on disk.
        let real =
            Path::new("/home/kooraseru/Downloads/MMD/Umapyoi Legend/motion/LiveCamera_POS.vmd");
        if let Some(real_track) = VmdCameraTrack::from_file(real) {
            let s0 = real_track.sample(0.0);
            assert!(s0.position_m.iter().all(|v| v.is_finite()));
            for t in [0.0, 5.0, 10.0, 20.0, 30.0, 40.0] {
                let s = real_track.sample(t);
                let norm = (s.rotation[0].powi(2)
                    + s.rotation[1].powi(2)
                    + s.rotation[2].powi(2)
                    + s.rotation[3].powi(2))
                .sqrt();
                assert!((norm - 1.0).abs() < 1e-4, "non-unit quat at t={t}: {norm}");
                assert!(s.position_m.iter().all(|v| v.is_finite()));
                eprintln!(
                    "real cam t={t:4.1}s: pos=({:6.2}, {:5.2}, {:6.2}) q=({:.3},{:.3},{:.3},{:.3})",
                    s.position_m[0],
                    s.position_m[1],
                    s.position_m[2],
                    s.rotation[0],
                    s.rotation[1],
                    s.rotation[2],
                    s.rotation[3]
                );
            }
        }
    }

    #[test]
    fn vmd_camera_track_keeps_absolute_target_distance_and_fov() {
        let mut data = vec![0u8; 62];
        data[..25].copy_from_slice(b"Vocaloid Motion Data 0002");
        data[50..54].copy_from_slice(&0u32.to_le_bytes()); // bones
        data[54..58].copy_from_slice(&0u32.to_le_bytes()); // morphs
        data[58..62].copy_from_slice(&2u32.to_le_bytes()); // cameras

        let push = |out: &mut Vec<u8>, frame: u32, target: [f32; 3], distance: f32, fov: u32| {
            let mut rec = vec![0u8; 61];
            rec[0..4].copy_from_slice(&frame.to_le_bytes());
            rec[4..8].copy_from_slice(&distance.to_le_bytes());
            for (i, value) in target.into_iter().enumerate() {
                rec[8 + i * 4..12 + i * 4].copy_from_slice(&value.to_le_bytes());
            }
            for channel in 0..6 {
                rec[32 + channel * 4..36 + channel * 4].copy_from_slice(&[0, 0, 127, 127]); // linear Bezier
            }
            rec[56..60].copy_from_slice(&fov.to_le_bytes());
            out.extend_from_slice(&rec);
        };
        push(&mut data, 0, [1.0, 2.0, 3.0], -10.0, 40);
        push(&mut data, 30, [3.0, 4.0, 5.0], -20.0, 60);

        let track = VmdCameraTrack::from_bytes(&data).expect("standard camera track parses");
        let start = track.sample(0.0);
        let start_target = start.target_m.unwrap();
        assert!((start_target[0] - 0.08).abs() < 1e-6);
        assert!((start_target[1] - 0.16).abs() < 1e-6);
        assert!((start_target[2] + 0.24).abs() < 1e-6);
        assert!((start.distance_m.unwrap() + 0.8).abs() < 1e-6);
        assert_eq!(start.fov_deg, Some(40.0));

        let midpoint = track.sample(0.5);
        assert!((midpoint.target_m.unwrap()[0] - 0.16).abs() < 1e-5);
        assert!((midpoint.target_m.unwrap()[2] + 0.32).abs() < 1e-5);
        assert!((midpoint.distance_m.unwrap() + 1.2).abs() < 1e-5);
        assert!((midpoint.fov_deg.unwrap() - 50.0).abs() < 1e-5);
    }
}
