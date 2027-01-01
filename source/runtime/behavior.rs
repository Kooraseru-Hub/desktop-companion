//! Rendering-agnostic character behavior, placement, locomotion, and emote sync.

use std::path::Path;

use crate::app::animation::{Playback, Travel};
use crate::app::audio::AudioPlayer;
use crate::app::content::motions;
use crate::app::emotes::{self, TrackSample};
use crate::app::navigation::{Behavior as Locomotion, Walk};
use crate::app::preferences::Store;
use crate::app::rendering::{HEIGHT, WIDTH};
use crate::management::{
    Behavior, BehaviorProfile, CharacterSettings, DancePlayback, HoverBehavior, PreStartBehavior,
    WanderMode,
};

pub(super) fn locomotion_from_settings(settings: &CharacterSettings) -> Option<Locomotion> {
    (settings.shared.behavior == Behavior::Roam
        && settings.shared.behavior_profile != BehaviorProfile::Stationary)
        .then(|| Locomotion {
            speed: settings.shared.roaming_speed as f32,
            idle_min: 10.0,
            idle_max: 20.0,
            ..Default::default()
        })
}

use super::cursor::Point;
use super::playlist::PlaybackLists;

/// Logical screen-space placement metrics derived from camera framing.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placement {
    pub(super) ppm: f32,
    pub(super) floor: f32,
    pub(super) top: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) screen: (u32, u32),
}

impl Placement {
    pub(super) fn new(
        screen: (u32, u32),
        avatar_scale: f32,
        vertical: f32,
        floor_fraction: f32,
    ) -> Self {
        let height = HEIGHT as f32 * avatar_scale;
        let width = WIDTH as f32 * avatar_scale;
        Self {
            ppm: height / vertical,
            floor: screen.1 as f32 - height * floor_fraction,
            top: height * (1.0 - floor_fraction),
            width,
            height,
            screen,
        }
    }

    pub(super) fn support_offset(&self, seat_height: Option<f32>, pixels_per_meter: f32) -> f32 {
        let floor_in_avatar = self.screen.1 as f32 - self.floor;
        let seat = seat_height.map_or(self.height * 0.34, |height| height * pixels_per_meter);
        (floor_in_avatar - seat).clamp(0.0, self.height)
    }

    pub(super) fn horizontal_limits(&self) -> (f32, f32) {
        (
            -self.width * 0.75 / self.ppm,
            (self.screen.0 as f32 - self.width * 0.25) / self.ppm,
        )
    }

    pub(super) fn top_offset(&self) -> f32 {
        (-self.floor - self.top).min(0.0)
    }

    pub(super) fn put(&self, walk: &mut Walk, target: (f32, f32)) -> f32 {
        let (left, right) = self.horizontal_limits();
        walk.reposition(target.0 / self.ppm, left, right);
        (target.1 - self.floor).clamp(self.top_offset(), 0.0)
    }

    pub(super) fn wander_bounds(
        &self,
        settings: &CharacterSettings,
        origin: (i32, i32),
    ) -> (f32, f32, f32, f32) {
        let (ox, oy) = origin;
        let (width, height) = self.screen;
        if settings.shared.wander_mode == WanderMode::InArea
            && let Some((x, y, w, h)) = settings.wander_area.and_then(|area| {
                let x = i64::from(area.x) - i64::from(ox);
                let y = i64::from(area.y) - i64::from(oy);
                (x >= 0
                    && y >= 0
                    && x + i64::from(area.width) <= i64::from(width)
                    && y + i64::from(area.height) <= i64::from(height))
                .then_some((x as f32, y as f32, area.width as f32, area.height as f32))
            })
        {
            let (min_x, max_x) = self.horizontal_limits();
            let half = self.width * 0.5;
            let left = ((x - half) / self.ppm).clamp(min_x, max_x);
            let right = ((x + w - half) / self.ppm).clamp(left, max_x);
            let bottom = (y + h - height as f32).clamp(self.top_offset(), 0.0);
            let upper = (y - self.floor - self.top).clamp(self.top_offset(), bottom);
            return (left, right, upper, bottom);
        }
        match settings.shared.wander_mode {
            WanderMode::FullScreen | WanderMode::InArea => {
                let half = self.width * 0.5;
                (
                    -half / self.ppm,
                    (width as f32 - half) / self.ppm,
                    self.top_offset(),
                    0.0,
                )
            }
            WanderMode::OffScreen => (
                -self.width / self.ppm,
                width as f32 / self.ppm,
                self.top_offset(),
                0.0,
            ),
        }
    }
}

/// Computes normalized [-1, 1] cursor coordinates relative to a character's logical frame.
pub(super) fn normalized_look_point(
    cursor: Option<Point>,
    output_origin: (i32, i32),
    frame_offset: (i32, i32),
    position: (f32, f32),
    width: f32,
    height: f32,
) -> Option<[f32; 2]> {
    cursor.map(|p| {
        let x = p.x - (output_origin.0 + frame_offset.0) as f32 - position.0;
        let y = p.y - (output_origin.1 + frame_offset.1) as f32 - position.1;
        [x / width * 2.0 - 1.0, y / height * 2.0 - 1.0]
    })
}

/// Parameters for one frame of locomotion, drag/gravity, and ragdoll stepping.
pub(super) struct MotionInput<'a> {
    pub(super) dt: f32,
    pub(super) animated: bool,
    pub(super) dragging: bool,
    pub(super) drag_gravity: f32,
    pub(super) hovered: bool,
    pub(super) dancing: bool,
    pub(super) has_frame: bool,
    pub(super) managed_settings: Option<&'a CharacterSettings>,
    pub(super) locomotion: Option<&'a Locomotion>,
    pub(super) bounds: Option<(f32, f32, f32, f32)>,
    pub(super) legacy_span: f32,
}

/// Output of one frame of locomotion and ragdoll stepping.
pub(super) struct MotionOutput {
    pub(super) travel: Option<Travel>,
    pub(super) traveling: bool,
    pub(super) drag_settled: bool,
}

/// Advances drag ragdoll, gravity drop_offset, roaming Walk, and produces the Travel command.
pub(super) fn step_motion(
    walk: &mut Walk,
    drop_offset: &mut f32,
    last_behavior: &mut &'static str,
    playback: &mut Playback,
    placement: &Placement,
    input: &MotionInput<'_>,
) -> MotionOutput {
    let ragdoll_was_active = playback.ragdoll.is_active();
    let ragdoll_active = if input.dancing && !input.dragging {
        playback.ragdoll = Default::default();
        false
    } else {
        playback.ragdoll.step(
            input.dragging,
            input.dt,
            drop_offset,
            placement.ppm,
            input.drag_gravity,
        );
        playback.ragdoll.is_active()
    };

    let (start, end, inside) = input.bounds.map_or(
        (0.0, input.legacy_span, true),
        |(left, right, upper, bottom)| {
            let inside = (left..=right).contains(&walk.x) && (upper..=bottom).contains(drop_offset);
            (left, right, inside)
        },
    );

    let normal_roaming = input.has_frame
        && inside
        && input.managed_settings.is_none_or(|s| {
            s.shared.behavior == Behavior::Roam
                && s.shared.behavior_profile != BehaviorProfile::Stationary
        });
    let roaming = playback
        .diagnostic_behavior
        .as_ref()
        .and_then(|layer| layer.get())
        .map_or(normal_roaming, |command| {
            input.animated && inside && matches!(command, crate::diagnostics::BehaviorCommand::Walk)
        });
    let hover_stops_travel = input.hovered
        && input
            .managed_settings
            .is_none_or(|s| s.shared.hover_behavior == HoverBehavior::Stop);

    if input.dancing && !input.dragging {
        walk.yaw *= (-8.0 * input.dt).exp();
    }

    let traveling =
        roaming && !hover_stops_travel && !input.dragging && !ragdoll_active && !input.dancing;

    let travel = if traveling && input.animated {
        let duration = input.locomotion.map_or_else(
            || playback.walk_duration(),
            |behavior| playback.walk_period(behavior.speed / placement.ppm),
        );
        walk.configure_motion(placement.ppm, duration);
        walk.x -= start;
        walk.advance(input.dt, end - start);
        walk.x = (walk.x + start).clamp(start, end);
        let phase = walk.phase_name();
        if phase != *last_behavior {
            eprintln!(
                "Behavior: {phase}; x={:.3}m, facing={:.1}deg",
                walk.x,
                walk.yaw.to_degrees()
            );
            *last_behavior = phase;
        }
        Some(Travel::from(&*walk))
    } else if !roaming && input.managed_settings.is_none() {
        *walk = Walk::default();
        Some(Travel::default())
    } else {
        let drag_bounds = placement.horizontal_limits();
        if input.dragging {
            walk.x = walk.x.clamp(drag_bounds.0, drag_bounds.1);
        }
        Some(Travel {
            x: walk.x,
            yaw: walk.yaw,
            idle: true,
            reset_plants: input.dragging,
            ..Default::default()
        })
    };

    *drop_offset = (*drop_offset).clamp(placement.top_offset(), 0.0);

    MotionOutput {
        travel,
        traveling,
        drag_settled: ragdoll_was_active && !ragdoll_active,
    }
}

/// Inputs sampled together before any performer is presented.
pub(super) struct EmoteFrame<'a> {
    pub dance: &'a DancePlayback,
    pub sample: emotes::SessionSample,
    pub authored_camera: bool,
    corrections: Option<std::sync::Arc<crate::app::root_motion::Resolution>>,
}

impl<'a> EmoteFrame<'a> {
    pub fn new(
        dance: &'a DancePlayback,
        sample: emotes::SessionSample,
        authored_camera: bool,
    ) -> Self {
        let corrections = (!authored_camera
            && !dance.preview_only
            && !sample.finished_return_idle
            && dance.root_motion.needs_analysis())
        .then(|| {
            crate::app::root_motion::resolve(
                &dance.root_motion,
                &dance.performers,
                dance.camera_motion_path.as_deref(),
                dance.formation == crate::management::FormationPreset::None,
                dance.motion_loop || dance.looping,
            )
        });
        Self {
            dance,
            sample,
            authored_camera,
            corrections,
        }
    }

    pub fn desktop_half_span(&self) -> f32 {
        self.corrections
            .as_ref()
            .map_or(0.0, |resolved| resolved.desktop_half_span)
    }

    pub fn held(&self) -> bool {
        !self.dance.preview_only
            && !self.sample.finished_return_idle
            && (!self.dance.playing || self.sample.holding_final_pose)
    }
}

/// Synchronizes dance playback, audio leader state, FootIK, and idle/walk playlists.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_managed_playback(
    character_id: &str,
    settings: &CharacterSettings,
    store: &Store,
    lists: &mut PlaybackLists,
    audio: &mut Option<AudioPlayer>,
    last_dance_update: &mut u64,
    playback: &mut Playback,
    emote_frame: Option<&EmoteFrame<'_>>,
    pixels_per_meter: f32,
    reset_plants: bool,
    dt: f32,
    walking: bool,
    moving_pose: bool,
    snap: Option<Option<&str>>,
    dragging: bool,
) {
    let previous_root = playback.desktop_root.take();
    let previous_sample = playback.emote_sample.take();
    let active_dance = emote_frame.map(|frame| frame.dance);
    // A saved window anchor can still position a performer in a manual layout.
    // The emote owns the pose for as long as the performer has a slot.
    let snap = snap.filter(|_| active_dance.is_none());
    let authored_camera = emote_frame.is_some_and(|frame| frame.authored_camera);
    playback.emote_hold = emote_frame.is_some_and(EmoteFrame::held);
    let dancing = active_dance.is_some();
    let was_dragging = playback.dragging;
    playback.dragging = dragging;
    playback.snapping = snap.is_some();
    if dragging && !was_dragging {
        lists.reset_drag();
    }
    if snap.is_none() {
        lists.clear_snap();
    }
    playback.dancing = dancing && !dragging && snap.is_none();
    playback.debug_skeleton = settings.debug_skeleton;
    playback.debug_bone_names = settings.rig.show_bone_names;
    playback.selected_nodes = settings
        .rig
        .selected_nodes
        .clone()
        .unwrap_or_else(|| settings.rig.selected_node.iter().cloned().collect());
    playback
        .spring_groups
        .clone_from(&settings.rig.spring_groups);
    playback.auto_secondary =
        settings.shared.bone_assignment_policy == crate::management::BoneAssignmentPolicy::Auto;
    playback
        .bone_grouping
        .clone_from(&settings.rig.bone_grouping);
    playback
        .motion_owners
        .clone_from(&settings.rig.motion_owners);
    playback
        .collision_filter
        .clone_from(&settings.rig.collision_filter);
    playback.dance_locks = if let Some(dance) = active_dance {
        if authored_camera {
            [false; 3]
        } else {
            dance.root_motion.axis_locks()
        }
    } else {
        [
            settings.shared.dance_lock_x,
            settings.shared.dance_lock_y,
            settings.shared.dance_lock_z,
        ]
    };
    playback.plant_pixels_per_meter = pixels_per_meter;
    if reset_plants || dancing {
        playback.clear_foot_plants();
    }

    if let Some(window) = snap {
        if let Some(player) = audio.as_mut() {
            player.stop();
        }
        lists.advance_taskbar(playback, dt, window);
        return;
    }
    if dragging && let Some((clip, time)) = lists.drag_pose(dt) {
        playback.managed_walk = None;
        playback.managed_idle = Some((clip, time));
        playback.facial_overlay = None;
        return;
    }

    if let Some(dance) = active_dance {
        if dance.preview_only {
            // Layout preview positions characters without loading motion, facial, or audio.
            playback.dancing = false;
            if let Some(player) = audio.as_mut() {
                player.stop();
            }
            lists.clear_dance();
            lists.advance(playback, dt, false, false);
            return;
        }
        let frame = emote_frame.expect("active dance has a frame");
        let sample = frame.sample;
        let performer = dance
            .performers
            .iter()
            .find(|p| p.character_id == character_id);
        let assigned_clip = performer
            .map(|p| p.motion_path.as_str())
            .or_else(|| dance.assignments.get(character_id).map(String::as_str))
            .unwrap_or(&dance.clip);
        let timing_offset_ms = performer.map_or(0, |p| p.timing_offset_ms);
        let pre_start = performer.map_or(PreStartBehavior::HoldFirstPose, |p| p.pre_start);

        let owner_id = if dance.audio_owner_id.is_empty() {
            dance.character_id.as_str()
        } else {
            dance.audio_owner_id.as_str()
        };
        let is_audio_owner = owner_id == character_id;
        if is_audio_owner {
            let audio_file = dance
                .audio_path
                .as_deref()
                .filter(|p| !p.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    dance
                        .emote_id
                        .is_none()
                        .then(|| motions::audio_path(Path::new(&dance.clip)))
                        .flatten()
                });
            if audio_file.is_some() && audio.is_none() {
                *audio = AudioPlayer::new().ok();
            }
            let anchor_key = if dance.anchor_monotonic_ms > 0 {
                dance.anchor_monotonic_ms
            } else {
                dance.updated_unix_ms
            };
            let seek_hint = anchor_key != *last_dance_update;
            *last_dance_update = anchor_key;
            let audio_dur = audio.as_ref().and_then(AudioPlayer::loaded_duration);
            let target_audio_pos = emotes::evaluate_audio_time(
                sample.position_seconds,
                audio_dur,
                dance.audio_offset_ms,
                dance.audio_loop,
            );
            let effective_vol = (dance.volume * dance.emote_volume).clamp(0.0, 1.0);
            if let Some(player) = audio.as_mut() {
                // Audio never overwrites the centralized monotonic performance clock.
                let _ = player.sync_clock(
                    audio_file.as_deref(),
                    dance.playing && !sample.holding_final_pose,
                    target_audio_pos,
                    effective_vol,
                    dance.speed as f32,
                    seek_hint,
                );
            }
        } else if let Some(player) = audio.as_mut() {
            player.stop();
        }

        if sample.finished_return_idle {
            playback.dancing = false;
            if is_audio_owner && let Ok(mut sessions) = emotes::load_sessions(store) {
                let before = sessions.len();
                if dance.session_id.is_empty() {
                    sessions.clear();
                } else {
                    sessions.retain(|s| {
                        s.session_id != dance.session_id
                            || !emotes::compute_session_time(s, emotes::monotonic_now_ms())
                                .finished_return_idle
                    });
                }
                if sessions.len() != before {
                    let _ = emotes::save_sessions(store, &sessions);
                }
            }
            if let Some(player) = audio.as_mut() {
                player.stop();
            }
            lists.clear_dance();
            lists.advance(playback, dt, walking, moving_pose);
        } else {
            let clip_dur = motions::duration_seconds(Path::new(assigned_clip))
                .map_or(dance.duration_seconds, f64::from);
            match emotes::evaluate_track_time(
                sample.position_seconds,
                clip_dur,
                timing_offset_ms,
                dance.motion_loop || dance.looping,
                dance.end_behavior,
                pre_start,
            ) {
                TrackSample::StayIdle | TrackSample::FinishedIdle => {
                    lists.advance(
                        playback,
                        if playback.emote_hold { 0.0 } else { dt },
                        false,
                        false,
                    );
                }
                TrackSample::Sample(t) => {
                    let same_session = previous_sample
                        .as_ref()
                        .is_some_and(|(id, _, _)| id == &dance.session_id);
                    if !lists.play_dance(playback, assigned_clip, t, store) {
                        if same_session {
                            playback.desktop_root = previous_root;
                            playback.emote_sample = previous_sample;
                            playback.emote_hold = true;
                        } else {
                            playback.dancing = false;
                            lists.advance(
                                playback,
                                if playback.emote_hold { 0.0 } else { dt },
                                false,
                                false,
                            );
                        }
                        return;
                    }
                    let clock_revision = dance.anchor_monotonic_ms;
                    let curve = frame
                        .corrections
                        .as_ref()
                        .and_then(|resolved| resolved.curves.get(character_id));
                    let seek_or_wrap = previous_sample.as_ref().is_none_or(|(_, last, anchor)| {
                        let seek_threshold = if playback.emote_hold { 0.001 } else { 0.09 };
                        t + 0.001 < *last
                            || (*anchor != clock_revision && (t - *last).abs() > seek_threshold)
                    });
                    let remaining_jump = curve
                        .zip(previous_sample.as_ref())
                        .is_some_and(|(curve, (_, last, _))| curve.has_remaining_jump(*last, t));
                    if !same_session
                        || seek_or_wrap
                        || remaining_jump
                        || (curve.is_some() != previous_root.is_some())
                    {
                        playback.reset_root_dynamics();
                    }
                    playback.desktop_root = curve.map(|curve| (curve.clone(), t, clock_revision));
                    playback.emote_sample = Some((dance.session_id.clone(), t, clock_revision));
                }
            }
        }
    } else {
        if let Some(player) = audio.as_mut() {
            player.stop();
        }
        lists.clear_dance();
        lists.advance(playback, dt, walking, moving_pose);
    }
}
