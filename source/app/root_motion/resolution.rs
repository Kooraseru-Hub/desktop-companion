use super::{
    analysis::{Analysis, FPS, ROOT_UNIT, analyze, file_revision},
    detection::{Boundary, inspect, shortest_yaw},
    evaluation::{Rigid, RootCurve},
};
use crate::{
    app::emotes::load_camera_track_cached,
    management::{ActivePerformer, RootMotionSettings, RootPosition, RootRotation},
};
use bevy::math::{Quat, Vec3};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReviewRole {
    role: String,
    label: String,
    revision: String,
    offset_ms: i32,
    duration: f32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReviewRow {
    role: String,
    label: String,
    revision: String,
    frame: u32,
    seconds: f64,
    position: bool,
    rotation: bool,
    displacement: [f32; 3],
    degrees: f32,
    source: &'static str,
    enabled: bool,
    grouped: bool,
    stale: bool,
}

#[derive(Default)]
pub(crate) struct Resolution {
    pub curves: HashMap<String, Arc<RootCurve>>,
    pub roles: Vec<ReviewRole>,
    pub rows: Vec<ReviewRow>,
    pub camera_status: &'static str,
    pub desktop_half_span: f32,
}

struct Binding<'a> {
    performer: &'a ActivePerformer,
    role: ReviewRole,
    space: Rigid,
    analysis: Arc<Analysis>,
    segments: Vec<(u32, Rigid)>,
}

impl Binding<'_> {
    fn time(&self, frame: usize) -> f64 {
        f64::from(self.analysis.times[frame]) + f64::from(self.performer.timing_offset_ms) / 1000.0
    }
}

struct Candidate {
    binding: usize,
    row: ReviewRow,
    boundary: Boundary,
}

pub(crate) fn resolve(
    settings: &RootMotionSettings,
    performers: &[ActivePerformer],
    camera: Option<&str>,
    authored_layout: bool,
    repeats: bool,
) -> Arc<Resolution> {
    static CACHE: OnceLock<Mutex<HashMap<Vec<u8>, Arc<Resolution>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let stamps: Vec<_> = performers
        .iter()
        .map(|p| file_revision(Path::new(&p.motion_path)))
        .collect();
    let camera_stamp = camera.and_then(|p| file_revision(Path::new(p)));
    let key = serde_json::to_vec(&(
        settings,
        performers,
        &stamps,
        camera,
        camera_stamp,
        authored_layout,
        repeats,
    ))
    .unwrap_or_default();
    if !key.is_empty()
        && let Some(value) = cache.lock().ok().and_then(|cache| cache.get(&key).cloned())
    {
        return value;
    }
    let track = camera.and_then(load_camera_track_cached);
    let camera_frames = track
        .as_ref()
        .map_or_else(Vec::new, |track| track.cut_frames());
    let mut result = Resolution {
        camera_status: if camera.is_none() {
            "missing"
        } else if track.is_none() {
            "unreadable"
        } else if camera_frames.is_empty() {
            "noCuts"
        } else {
            "ready"
        },
        ..Default::default()
    };
    let separate_motions = performers
        .windows(2)
        .any(|pair| pair[0].motion_path != pair[1].motion_path);
    let mut bindings: Vec<_> = performers
        .iter()
        .zip(&stamps)
        .enumerate()
        .filter_map(|(index, (p, stamp))| {
            let analysis = analyze(Path::new(&p.motion_path), stamp.as_ref())?;
            let role = p
                .slot_id
                .as_ref()
                .map_or_else(|| format!("automatic:{index}"), |id| format!("slot:{id}"));
            let label = p
                .slot_label
                .clone()
                .unwrap_or_else(|| format!("Performer {}", index + 1));
            let role = ReviewRole {
                role,
                label,
                revision: analysis.revision.clone(),
                offset_ms: p.timing_offset_ms,
                duration: *analysis.times.last()?,
            };
            let authored_origin = if authored_layout && (performers.len() == 1 || separate_motions)
            {
                Vec3::new(analysis.roots[0].x, 0.0, analysis.roots[0].z)
            } else {
                Vec3::ZERO
            };
            let space = Rigid {
                rotation: Quat::from_rotation_y(p.yaw_degrees.to_radians()),
                translation: if authored_layout && separate_motions {
                    authored_origin
                } else {
                    Vec3::new(p.offset_x, p.offset_y, p.offset_z) + authored_origin
                },
            };
            Some(Binding {
                performer: p,
                role,
                space,
                analysis,
                segments: Vec::new(),
            })
        })
        .collect();
    let mut events: BTreeMap<i64, Vec<Candidate>> = BTreeMap::new();
    for (binding, actor) in bindings.iter().enumerate() {
        result.roles.push(actor.role.clone());
        // Map the camera's performance clock to this motion's local timeline.
        // Clip wrap and the pre-start interval are not authored cut boundaries.
        let duration = f64::from(actor.role.duration);
        let offset = f64::from(actor.role.offset_ms) / 1000.0;
        let mut local_cues: Vec<_> = camera_frames
            .iter()
            .filter_map(|&frame| {
                let local = f64::from(frame) / f64::from(FPS) - offset;
                if local < 0.0 || (!repeats && local > duration) {
                    return None;
                }
                let local = if repeats {
                    local.rem_euclid(duration)
                } else {
                    local
                };
                let frame = (local * f64::from(FPS)).round() as usize;
                (frame > 0 && frame < actor.analysis.times.len()).then_some(frame)
            })
            .collect();
        local_cues.sort_unstable();
        local_cues.dedup();
        for frame in 1..actor.analysis.times.len() {
            let seconds = actor.time(frame);
            let shared_frame = (seconds * f64::from(FPS)).round() as i64;
            let camera_cut = settings.detect_camera_cuts
                && local_cues
                    .get(local_cues.partition_point(|&cue| cue < frame.saturating_sub(1)))
                    .is_some_and(|&cue| cue <= frame + 1);
            let edit = settings.cuts.iter().rev().find(|edit| {
                edit.role == actor.role.role
                    && edit.revision == actor.role.revision
                    && edit.frame == frame as u32
            });
            if !camera_cut && !settings.detect_motion_discontinuities && edit.is_none() {
                continue;
            }
            let boundary = inspect(&actor.analysis, frame, camera_cut);
            let manual = edit.is_some_and(|edit| edit.manual);
            let position = if manual {
                edit.is_some_and(|edit| edit.position)
            } else {
                boundary.position
            };
            let rotation = if manual {
                edit.is_some_and(|edit| edit.rotation)
            } else {
                boundary.rotation
            };
            if !position && !rotation {
                continue;
            }
            let motion_evidence = settings.detect_motion_discontinuities
                && (!camera_cut || {
                    let strict = inspect(&actor.analysis, frame, false);
                    strict.position || strict.rotation
                });
            let source = if manual {
                "manual"
            } else if boundary.camera && motion_evidence {
                "both"
            } else if boundary.camera {
                "camera"
            } else {
                "motion"
            };
            let row = ReviewRow {
                role: actor.role.role.clone(),
                label: actor.role.label.clone(),
                revision: actor.role.revision.clone(),
                frame: frame as u32,
                seconds,
                position,
                rotation,
                displacement: (actor.analysis.roots[frame] - actor.analysis.roots[frame - 1])
                    .to_array(),
                degrees: shortest_yaw(boundary.after_heading * boundary.before_heading.inverse())
                    .to_degrees(),
                source,
                enabled: edit.map_or(boundary.confident, |edit| edit.enabled),
                grouped: false,
                stale: false,
            };
            events.entry(shared_frame).or_default().push(Candidate {
                binding,
                row,
                boundary,
            });
        }
    }
    for candidates in events.values_mut() {
        apply_event(settings, &mut bindings, candidates);
        result
            .rows
            .extend(candidates.iter().map(|candidate| candidate.row.clone()));
    }
    for edit in &settings.cuts {
        if !result.rows.iter().any(|row| {
            row.role == edit.role && row.revision == edit.revision && row.frame == edit.frame
        }) {
            result.rows.push(ReviewRow {
                role: edit.role.clone(),
                label: edit.role.clone(),
                revision: edit.revision.clone(),
                frame: edit.frame,
                seconds: f64::from(edit.frame) / f64::from(FPS),
                position: edit.position,
                rotation: edit.rotation,
                displacement: [0.0; 3],
                degrees: 0.0,
                source: if edit.manual { "manual" } else { "motion" },
                enabled: false,
                grouped: false,
                stale: true,
            });
        }
    }
    let measure_formation = authored_layout && !settings.axis_locks()[0] && performers.len() > 1;
    let formation = if measure_formation {
        super::desktop_formation(performers)
            .into_iter()
            .zip(performers)
            .map(|(origin, performer)| (performer.character_id.as_str(), origin))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    for binding in bindings {
        let curve = RootCurve {
            analysis: binding.analysis,
            segments: binding.segments,
            fixed_orientation: settings.rotation == RootRotation::FixedOrientation,
        };
        if let Some(origin) = formation.get(binding.performer.character_id.as_str()) {
            // Use one scale for the whole performance. Brief excursions may
            // leave the display without resizing the formation mid-movement.
            let mut span = curve
                .analysis
                .hips
                .iter()
                .enumerate()
                .map(|(frame, &hip)| {
                    (origin.x + (binding.space.rotation * curve.transform(frame).point(hip)).x)
                        .abs()
                })
                .collect::<Vec<_>>();
            let rank = (span.len() - 1) * 95 / 100;
            let (_, typical, _) = span.select_nth_unstable_by(rank, f32::total_cmp);
            result.desktop_half_span = result.desktop_half_span.max(*typical);
        }
        if !curve.segments.is_empty() || curve.fixed_orientation {
            result
                .curves
                .insert(binding.performer.character_id.clone(), Arc::new(curve));
        }
    }
    let result = Arc::new(result);
    if !key.is_empty()
        && let Ok(mut cache) = cache.lock()
    {
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(key, result.clone());
    }
    result
}

fn apply_event(
    settings: &RootMotionSettings,
    bindings: &mut [Binding<'_>],
    candidates: &mut [Candidate],
) {
    let active: Vec<_> = candidates
        .iter()
        .filter(|candidate| candidate.row.enabled)
        .collect();
    let group = shared_transform(settings, bindings, &active);
    for candidate in candidates
        .iter_mut()
        .filter(|candidate| candidate.row.enabled)
    {
        let position = candidate.row.position
            && settings.position_mode() == RootPosition::CorrectDiscontinuities;
        let rotation =
            candidate.row.rotation && settings.rotation == RootRotation::CorrectDiscontinuities;
        if !position && !rotation {
            continue;
        }
        let binding = &mut bindings[candidate.binding];
        let pivot = binding.space.point(candidate.boundary.after);
        let desired = if position {
            binding.space.point(candidate.boundary.expected)
        } else {
            pivot
        };
        let yaw = if rotation {
            candidate.boundary.expected_heading * candidate.boundary.after_heading.inverse()
        } else {
            Quat::IDENTITY
        };
        let step = group.unwrap_or_else(|| Rigid::at(yaw, pivot, desired));
        candidate.row.grouped = group.is_some();
        let local = binding
            .space
            .inverse()
            .then_local(step)
            .then_local(binding.space);
        let previous = binding
            .segments
            .last()
            .map_or(Rigid::default(), |(_, transform)| *transform);
        binding
            .segments
            .push((candidate.row.frame, previous.then_local(local)));
    }
}

fn shared_transform(
    settings: &RootMotionSettings,
    bindings: &[Binding<'_>],
    active: &[&Candidate],
) -> Option<Rigid> {
    if active.len() < 2
        || active.len() != bindings.len()
        || settings.position_mode() != RootPosition::CorrectDiscontinuities
        || active
            .iter()
            .any(|candidate| !candidate.row.position && !candidate.row.rotation)
    {
        return None;
    }
    let mut pairs = Vec::with_capacity(active.len());
    for candidate in active {
        let space = bindings[candidate.binding].space;
        pairs.push((
            space.point(candidate.boundary.after),
            space.point(candidate.boundary.expected),
        ));
    }
    let count = pairs.len() as f32;
    let after = pairs.iter().map(|(after, _)| *after).sum::<Vec3>() / count;
    let expected = pairs.iter().map(|(_, expected)| *expected).sum::<Vec3>() / count;
    let rotation = if settings.rotation == RootRotation::CorrectDiscontinuities
        && active.iter().all(|c| c.row.rotation)
    {
        let sum = active.iter().fold(Vec3::ZERO, |sum, candidate| {
            sum + (candidate.boundary.expected_heading * candidate.boundary.after_heading.inverse())
                * Vec3::Z
        });
        if sum.x.hypot(sum.z) < count * 0.9 {
            return None;
        }
        Quat::from_rotation_y(sum.x.atan2(sum.z))
    } else if active.iter().any(|c| c.row.rotation)
        && settings.rotation == RootRotation::CorrectDiscontinuities
    {
        return None;
    } else {
        Quat::IDENTITY
    };
    let correction = Rigid::at(rotation, after, expected);
    let close = pairs
        .iter()
        .all(|(after, expected)| correction.point(*after).distance(*expected) <= ROOT_UNIT * 0.15);
    close.then_some(correction)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
