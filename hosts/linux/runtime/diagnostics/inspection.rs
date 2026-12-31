//! Live host and actor observations.
use super::Live;
use crate::diagnostics::{self as api, *};

pub(in crate::hosts::implementation) struct Actor<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub playback: &'a crate::app::animation::Playback,
    pub world: &'a bevy::prelude::World,
    pub position: Option<[f64; 2]>,
    pub visible: bool,
    pub dragging: bool,
    pub behavior: &'a str,
    pub paused: bool,
    pub placement: Option<&'a crate::management::TaskbarPlacement>,
    pub support_pose: &'static str,
    pub support_state: &'static str,
    pub attachment_offset: Option<Point>,
    pub stance: Option<bool>,
    pub occlusion: Option<&'a AppliedOcclusion>,
    pub cursor: Option<&'a super::super::cursor::Cursor>,
}

pub(in crate::hosts::implementation) fn inspect<'a>(
    live: &Live,
    call: Call,
    actors: impl Iterator<Item = Actor<'a>>,
) -> api::Result<serde_json::Value> {
    if matches!(call, Call::ListCharacters(_)) {
        return value(Characters {
            sample: live.sample(),
            characters: actors
                .map(|actor| CharacterSummary {
                    id: actor.id.into(),
                    name: actor.name.into(),
                    rig_ready: actor.playback.rig_ready(),
                })
                .collect(),
        });
    }
    let requested = match &call {
        Call::Character(args)
        | Call::Animation(args)
        | Call::Behavior(args)
        | Call::Ik(args)
        | Call::Attachment(args)
        | Call::Occlusion(args)
        | Call::Rig(args)
        | Call::Physics(args)
        | Call::AnimationList(args) => &args.character_id,
        Call::Bone(args) => &args.character_id,
        _ => {
            return Err(Fault::new(
                Code::UnsupportedCapability,
                "Operation does not inspect an actor",
            ));
        }
    };
    let actor = actors
        .into_iter()
        .find(|actor| actor.id == requested)
        .ok_or_else(|| {
            Fault::new(
                Code::NotFound,
                format!("Character {requested} is not loaded"),
            )
        })?;
    let sample = live.sample();
    let playback = actor.playback;
    let behavior = playback
        .diagnostic_behavior
        .as_ref()
        .and_then(|layer| layer.get());
    let pointer = playback
        .diagnostic_pointer
        .as_ref()
        .and_then(|layer| layer.get());
    let temporary = playback
        .diagnostic_playback
        .as_ref()
        .filter(|layer| layer.active());
    match call {
        Call::Character(_) => value(CharacterState {
            sample,
            visible: actor.visible,
            position: actor.position.map(|value| Point {
                space: Space::DesktopLogicalPx,
                value,
            }),
            applied_override_keys: [
                temporary.is_some().then_some("animation"),
                behavior.is_some().then_some("behavior"),
                pointer.is_some().then_some("pointer"),
            ]
            .into_iter()
            .flatten()
            .map(|key| format!("character/{}/{key}", actor.id))
            .collect(),
        }),
        Call::Animation(_) => {
            let (time, duration) = temporary.map_or_else(
                || playback.diagnostics_clock(),
                |layer| (Some(layer.time), Some(layer.clip.duration)),
            );
            value(AnimationState {
                sample,
                clip_id: temporary.map(|layer| layer.id.clone()),
                time_seconds: time,
                duration_seconds: duration,
                playing: !actor.paused && temporary.map_or(time.is_some(), |layer| layer.playing),
                source: if temporary.is_some() {
                    "override"
                } else {
                    "normal"
                }
                .into(),
                support_pose: if temporary.is_some() {
                    "none"
                } else {
                    actor.support_pose
                }
                .into(),
            })
        }
        Call::AnimationList(_) => value(AnimationCatalog {
            sample,
            clips: vec![
                ClipSummary {
                    id: crate::management::BUNDLED_IDLE.into(),
                    label: "Bundled idle".into(),
                    duration_seconds: None,
                },
                ClipSummary {
                    id: crate::management::BUNDLED_WALK.into(),
                    label: "Bundled walk".into(),
                    duration_seconds: None,
                },
            ],
        }),
        Call::Behavior(_) => value(BehaviorState {
            sample,
            behavior: actor.behavior.into(),
            dragging: actor.dragging,
            source: if behavior.is_some() {
                "override"
            } else {
                "normal"
            }
            .into(),
            support_state: actor.support_state.into(),
        }),
        Call::Ik(_) => value(IkState {
            sample,
            foot_ik_enabled: playback.foot_ik,
            weight: playback.diagnostics_ik_weight(),
            stance_detected: actor.stance,
            max_foot_error_meters: playback.rig_ready().then(|| playback.max_error()),
        }),
        Call::Rig(_) => value(RigState {
            sample,
            ready: playback.rig_ready(),
            bones: playback.diagnostics_rig(actor.world),
        }),
        Call::Bone(args) => value(
            playback
                .diagnostics_bone(actor.world, &args.bone_id, sample)
                .ok_or_else(|| {
                    Fault::new(
                        Code::NotFound,
                        format!("Bone {} is not bound", args.bone_id),
                    )
                })?,
        ),
        Call::Physics(_) => {
            use crate::app::animation::ragdoll::Phase;
            let (phase, velocity) = match playback.ragdoll.phase {
                Phase::Idle => (None, None),
                Phase::Held => (Some("held"), None),
                Phase::Falling { .. } => (Some("falling"), None),
                Phase::Recovering => (Some("recovering"), None),
            };
            value(PhysicsState {
                sample,
                velocity,
                ragdoll_phase: phase.map(str::to_owned),
                ragdoll_weight: playback.ragdoll.weight,
                spring_group_count: playback.spring_groups.len(),
            })
        }
        Call::Occlusion(_) => {
            let mut result = AppliedOcclusion::inspect(actor.occlusion, actor.cursor, sample);
            if actor.paused || !actor.visible {
                result.mode = OcclusionMode::Hidden;
            }
            value(result)
        }
        Call::Attachment(_) => value(AttachmentState {
            sample,
            state: match (actor.placement, actor.support_state) {
                (None, _) => "unattached",
                (Some(_), "none") => "targetUnavailable",
                (Some(_), _) => "attached",
            }
            .into(),
            window_id: actor
                .placement
                .and_then(|placement| placement.window.clone()),
            offset: actor.attachment_offset,
        }),
        _ => Err(Fault::new(
            Code::UnsupportedCapability,
            "Operation does not inspect an actor",
        )),
    }
}

pub(in crate::hosts::implementation) fn desktop(
    live: &Live,
    outputs: Vec<Output>,
    snapshot: Option<super::super::cursor::WindowSnapshot>,
) -> api::Result<serde_json::Value> {
    let mut sample = live.sample();
    let revision = snapshot.as_ref().and_then(|snapshot| snapshot.revision);
    if sample.window_revision != revision {
        sample.window_timing = None;
    }
    sample.window_revision = revision;
    let windows = snapshot
        .into_iter()
        .flat_map(|snapshot| snapshot.windows)
        .map(|window| {
            let output_id = outputs
                .iter()
                .find(|output| {
                    let [x, y, w, h] = output.logical_bounds.value;
                    (x..(x + w)).contains(&f64::from(window.x))
                        && (y..(y + h)).contains(&f64::from(window.y))
                })
                .map(|output| output.id.clone());
            Window {
                id: window.id,
                output_id,
                visible: window.visible,
                bounds: Rect {
                    space: Space::DesktopLogicalPx,
                    value: [
                        window.x.into(),
                        window.y.into(),
                        window.width.into(),
                        window.height.into(),
                    ],
                },
            }
        })
        .collect();
    value(DesktopState {
        sample,
        outputs,
        windows,
    })
}

pub(in crate::hosts::implementation) fn attachment_offset(
    origin: Option<[f64; 2]>,
    placement: Option<&crate::management::TaskbarPlacement>,
    cursor: Option<&super::super::cursor::Cursor>,
) -> Option<Point> {
    let point = origin?;
    let id = placement?.surface_id()?;
    let snapshot = cursor?.windows()?;
    let window = snapshot.windows.iter().find(|window| window.id == id)?;
    Some(Point {
        space: Space::DesktopLogicalPx,
        value: [
            point[0] - f64::from(window.x),
            point[1] - f64::from(window.y),
        ],
    })
}

/// Render inputs for the last successfully applied mask, independent of screen capture.
#[derive(Default)]
pub(in crate::hosts::implementation) struct AppliedOcclusion {
    pub mode: OcclusionMode,
    pub window_revision: Option<u64>,
    pub attachment: Option<String>,
    pub origin: (i32, i32),
    pub size: (u32, u32),
    pub rects: Vec<[f32; 4]>,
    pub foreground_fraction: Option<f32>,
    pub attachment_depth_world: Option<f32>,
    pub truncated: bool,
}

impl AppliedOcclusion {
    const RECT_LIMIT: usize = 256;

    pub fn masking(
        mode: OcclusionMode,
        window_revision: Option<u64>,
        attachment: Option<&str>,
        origin: (i32, i32),
        size: (u32, u32),
    ) -> Self {
        Self {
            mode,
            window_revision,
            attachment: attachment.map(str::to_owned),
            origin,
            size,
            ..Default::default()
        }
    }

    pub fn append(&mut self, rectangle_xywh: [f32; 4]) {
        if self.rects.len() < Self::RECT_LIMIT {
            self.rects.push(rectangle_xywh);
        } else {
            self.truncated = true;
        }
    }

    fn inspect(
        record: Option<&Self>,
        cursor: Option<&super::super::cursor::Cursor>,
        mut sample: Sample,
    ) -> OcclusionState {
        let empty = Self::default();
        let record = record.unwrap_or(&empty);
        if sample.window_revision != record.window_revision {
            sample.window_timing = None;
        }
        sample.window_revision = record.window_revision;
        let ids = match record.mode {
            OcclusionMode::Unmasked | OcclusionMode::Hidden => Some(Vec::new()),
            OcclusionMode::Unknown => None,
            OcclusionMode::SurfaceMask | OcclusionMode::DepthPanes => cursor
                .and_then(|cursor| cursor.windows())
                .filter(|snapshot| {
                    snapshot.revision.is_some() && snapshot.revision == record.window_revision
                })
                .and_then(|snapshot| {
                    let attachment = record.attachment.as_deref()?;
                    let index = snapshot
                        .windows
                        .iter()
                        .position(|window| window.id == attachment)?;
                    Some(
                        snapshot
                            .windows
                            .iter()
                            .skip(index)
                            .filter(|window| {
                                if !window.visible {
                                    return false;
                                }
                                super::super::panels::visible_rect(
                                    window,
                                    record.origin,
                                    (record.size.0 as f32, record.size.1 as f32),
                                )
                                .is_some_and(|quad| {
                                    record.rects.contains(&super::super::panels::xywh(quad))
                                })
                            })
                            .take(Self::RECT_LIMIT)
                            .map(|window| window.id.clone())
                            .collect(),
                    )
                }),
        };
        OcclusionState {
            sample,
            mode: record.mode,
            attachment_window_id: record.attachment.clone(),
            occluder_window_ids: ids,
            rectangles: record
                .rects
                .iter()
                .map(|&[x, y, w, h]| Rect {
                    space: Space::DesktopLogicalPx,
                    value: [
                        f64::from(record.origin.0) + f64::from(x) * f64::from(record.size.0),
                        f64::from(record.origin.1) + f64::from(y) * f64::from(record.size.1),
                        f64::from(w) * f64::from(record.size.0),
                        f64::from(h) * f64::from(record.size.1),
                    ],
                })
                .collect(),
            foreground_fraction: record.foreground_fraction,
            attachment_depth_world: record.attachment_depth_world,
            truncated: record.truncated,
        }
    }
}
