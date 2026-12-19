//! Rendering-agnostic character behavior, placement, locomotion, emote sync, and radial lifecycle.

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use bevy::math::Vec2;

use crate::app::animation::{Playback, Travel};
use crate::app::navigation::{Behavior as Locomotion, Walk};
use crate::app::audio::AudioPlayer;
use crate::app::content::motions;
use crate::app::management::DANCE_PLAYBACK;
use crate::app::preferences::Store;
use crate::app::rendering::{HEIGHT, WIDTH};
use crate::management::{
    Behavior, BehaviorProfile, CharacterSettings, DancePlayback, HoverBehavior, WanderMode,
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

#[derive(Clone, Debug)]
pub(super) struct DragDancePause {
    character_id: String,
    updated_unix_ms: u64,
}

pub(super) fn sync_drag_dance_pause(
    pause: &mut Option<DragDancePause>,
    dragged_character: Option<&str>,
    store: &Store,
) {
    if let Some(active) = pause.as_ref() {
        if dragged_character == Some(active.character_id.as_str()) {
            return;
        }
        if let Ok(Some(mut dance)) = store.get::<DancePlayback>(DANCE_PLAYBACK)
            && dance.updated_unix_ms == active.updated_unix_ms
            && !dance.playing
            && (dance.character_id == active.character_id
                || dance.assignments.contains_key(&active.character_id))
        {
            dance.playing = true;
            dance.updated_unix_ms = now_unix_ms();
            let _ = store.set(DANCE_PLAYBACK, &Some(dance));
        }
        *pause = None;
        return;
    }

    let Some(character_id) = dragged_character else {
        return;
    };
    let Ok(Some(mut dance)) = store.get::<DancePlayback>(DANCE_PLAYBACK) else {
        return;
    };
    if !dance.playing
        || (dance.character_id != character_id && !dance.assignments.contains_key(character_id))
    {
        return;
    }

    let now = now_unix_ms();
    let elapsed = now.saturating_sub(dance.updated_unix_ms) as f64 / 1000.0;
    dance.position_seconds = (dance.position_seconds + elapsed).min(dance.duration_seconds);
    dance.playing = false;
    dance.updated_unix_ms = now;
    if store.set(DANCE_PLAYBACK, &Some(dance)).is_ok() {
        *pause = Some(DragDancePause {
            character_id: character_id.to_owned(),
            updated_unix_ms: now,
        });
    }
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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

/// Manages the external Qt radial menu child process and its screen-space anchor.
#[derive(Default)]
pub(super) struct RadialProcess {
    child: Option<Child>,
    last_pos: Option<(i32, i32)>,
}

impl RadialProcess {
    pub(super) fn center_for(position: (f32, f32), width: f32, height: f32) -> (i32, i32) {
        (
            (position.0 + width * 0.5) as i32,
            (position.1 + height * 0.45) as i32,
        )
    }

    pub(super) fn toggle(&mut self, character_id: Option<&str>, cx: i32, cy: i32) {
        if let Some(mut existing) = self.child.take() {
            let still_running = matches!(existing.try_wait(), Ok(None));
            let _ = existing.kill();
            let _ = existing.wait();
            self.last_pos = None;
            if still_running {
                return;
            }
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let radial = exe.with_file_name("desktop-companion-radial");
        if !radial.is_file() {
            return;
        }
        let mut cmd = Command::new(radial);
        if let Some(id) = character_id {
            cmd.arg("--character").arg(id);
        }
        cmd.arg("--x")
            .arg(cx.to_string())
            .arg("--y")
            .arg(cy.to_string())
            .arg("--follow-stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Ok(child) = cmd.spawn() {
            self.child = Some(child);
            self.last_pos = Some((cx, cy));
        }
    }

    pub(super) fn sync(&mut self, cx: i32, cy: i32) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        if !matches!(child.try_wait(), Ok(None)) {
            self.child = None;
            self.last_pos = None;
            return;
        }
        if self.last_pos == Some((cx, cy)) {
            return;
        }
        self.last_pos = Some((cx, cy));
        if let Some(stdin) = child.stdin.as_mut() {
            if writeln!(stdin, "{cx} {cy}").is_err() || stdin.flush().is_err() {
                self.child = None;
                self.last_pos = None;
            }
        }
    }

    pub(super) fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.last_pos = None;
    }
}

impl Drop for RadialProcess {
    fn drop(&mut self) {
        self.kill();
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
    pub(super) drag_delta: Vec2,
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
    let ragdoll_active = {
        playback.ragdoll.step(
            input.dragging,
            input.drag_delta,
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
            let inside =
                (left..=right).contains(&walk.x) && (upper..=bottom).contains(drop_offset);
            (left, right, inside)
        },
    );

    let roaming = input.has_frame
        && inside
        && input
            .managed_settings
            .is_none_or(|s| {
                s.shared.behavior == Behavior::Roam
                    && s.shared.behavior_profile != BehaviorProfile::Stationary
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

    MotionOutput { travel, traveling }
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
    active_dance: Option<&DancePlayback>,
    pixels_per_meter: f32,
    reset_plants: bool,
    dt: f32,
    walking: bool,
    moving_pose: bool,
) {
    let dancing = active_dance.is_some();
    playback.dancing = dancing;
    playback.debug_skeleton = settings.debug_skeleton;
    playback.debug_bone_names = settings.rig.show_bone_names;
    playback.selected_nodes = settings.rig.selected_nodes.clone().unwrap_or_else(|| settings.rig.selected_node.iter().cloned().collect());
    playback.spring_groups.clone_from(&settings.rig.spring_groups);
    playback.bone_grouping.clone_from(&settings.rig.bone_grouping);
    playback.motion_owners.clone_from(&settings.rig.motion_owners);
    playback.collision_filter.clone_from(&settings.rig.collision_filter);
    playback.dance_locks = [
        settings.shared.dance_lock_x,
        settings.shared.dance_lock_y,
        settings.shared.dance_lock_z,
    ];
    playback.plant_pixels_per_meter = pixels_per_meter;
    if reset_plants || dancing {
        playback.clear_foot_plants();
    }

    if let Some(dance) = active_dance {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut dance_time = if dance.playing {
            dance.position_seconds + (now_ms.saturating_sub(dance.updated_unix_ms)) as f64 / 1000.0
        } else {
            dance.position_seconds
        };
        let assigned_clip = dance
            .assignments
            .get(character_id)
            .map(String::as_str)
            .unwrap_or(&dance.clip);
        let is_audio_leader = dance.character_id == character_id;
        if is_audio_leader {
            let audio_file = motions::audio_path(Path::new(&dance.clip));
            if audio_file.is_some() && audio.is_none() {
                *audio = AudioPlayer::new().ok();
            }
            let seek_hint = dance.updated_unix_ms != *last_dance_update;
            *last_dance_update = dance.updated_unix_ms;
            if let Some(player) = audio.as_mut() {
                player.sync(
                    audio_file.as_deref(),
                    dance.playing,
                    dance_time,
                    dance.volume,
                    seek_hint,
                );
                if dance.playing
                    && !seek_hint
                    && let Some(audio_pos) = player.position()
                {
                    dance_time = audio_pos;
                }
            }
        } else if let Some(player) = audio.as_mut() {
            player.stop();
        }

        if dance_time >= dance.duration_seconds {
            playback.dancing = false;
            if is_audio_leader {
                let _ = store.set(DANCE_PLAYBACK, &Option::<DancePlayback>::None);
            }
            if let Some(player) = audio.as_mut() {
                player.stop();
            }
            lists.clear_dance();
            lists.advance(playback, dt, walking, moving_pose);
        } else {
            lists.play_dance(playback, assigned_clip, dance_time as f32, store);
        }
    } else {
        if let Some(player) = audio.as_mut() {
            player.stop();
        }
        lists.clear_dance();
        lists.advance(playback, dt, walking, moving_pose);
    }
}
