//! True Single-World (`WorldModel`) Wayland host: 1 Bevy App, 1 Camera, 1 native-res surface.

use super::{
    backdrop::BackdropSampler,
    behavior::{
        DragDancePause, MotionInput, Placement, locomotion_from_settings,
        normalized_look_point, step_motion, sync_drag_dance_pause, sync_managed_playback,
    },
    cursor::Cursor,
    hit_area::Silhouette,
    playlist::PlaybackLists,
    present::Presenter,
};
use crate::{
    app::{
        navigation::Walk,
        audio::AudioPlayer,
        clip::Clip,
        content::selection::Selection,
        management::{DANCE_PLAYBACK, OVERLAY_PAUSED, RENDERER_STATUS, active_world, character_key},
        preferences::Store,
        rendering::{
            ActorLook, ActorPlayback, BackdropSample, HEIGHT, SharedWorldRenderer, WIDTH, WORLD_PIXELS_PER_UNIT,
            WorldActorHandle,
        },
    },
    management::{
        Behavior, Character, DancePlayback, DragHitArea, LightingSettings, LightingTechnology,
    },
};
use anyhow::{Context, Result};
use bevy::prelude::Transform;
use calloop::{
    EventLoop, LoopSignal,
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_output, wl_pointer, wl_seat, wl_surface},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler},
};
use std::time::{Duration, Instant};

struct WorldActor {
    character: Character,
    handle: WorldActorHandle,
    lists: PlaybackLists,
    walk: Walk,
    drop_offset: f32,
    /// Top-left of the character's logical 480x560 * avatar_scale frame.
    position: (f32, f32),
    dance_offset_px: (f32, f32),
    avatar_scale: f32,
    placed: bool,
    hovered: bool,
    window_hidden: bool,
    last_behavior: &'static str,
    backdrop: BackdropSampler,
    last_lighting_settings: Option<LightingSettings>,
    last_backdrop_sample: Option<BackdropSample>,
    audio: Option<AudioPlayer>,
    last_dance_update: u64,
    last_pos_rev: u64,
    last_debug_log: Instant,
    last_debug_dragging: bool,
}

impl WorldActor {
    fn placement(&self, screen: (u32, u32)) -> Placement {
        Placement::new(
            screen,
            self.avatar_scale,
            self.handle.vertical,
            self.handle.floor_fraction,
        )
    }

    fn world_scale(&self, screen: (u32, u32)) -> f32 {
        self.placement(screen).ppm / WORLD_PIXELS_PER_UNIT
    }

    fn screen_size(&self) -> (f32, f32) {
        (WIDTH as f32 * self.avatar_scale, HEIGHT as f32 * self.avatar_scale)
    }

    fn rect(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.screen_size();
        (self.position.0, self.position.1, w, h)
    }

    fn contains(&self, px: f32, py: f32) -> bool {
        if self.window_hidden {
            return false;
        }
        let (x, y, w, h) = self.visual_rect();
        px >= x && px <= x + w && py >= y && py <= y + h
    }

    fn visual_rect(&self) -> (f32, f32, f32, f32) {
        let (x, y, w, h) = self.rect();
        (x + self.dance_offset_px.0, y + self.dance_offset_px.1, w, h)
    }

}

struct DragState {
    actor_id: String,
    grab_offset: (f64, f64),
    target: (f32, f32),
    button: u32,
}

struct WorldState {
    store: Store,
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    seats: SeatState,
    pointer: Option<wl_pointer::WlPointer>,
    cursor: Option<Cursor>,
    surface: Option<LayerSurface>,
    presenter: Option<Presenter>,
    world_renderer: SharedWorldRenderer,
    actors: Vec<WorldActor>,
    output_size: (u32, u32),
    output_origin: (i32, i32),
    configured: bool,
    paused: bool,
    pointer_pos: Option<(f64, f64)>,
    drag: Option<DragState>,
    panels: super::panels::PanelSnapshot,
    drag_dance_pause: Option<DragDancePause>,
    drag_hit_area: DragHitArea,
    silhouette: Option<Silhouette>,
    last_sync: Instant,
    last_tick: Instant,
    exit: bool,
    loop_signal: LoopSignal,
}

impl WorldState {
    fn spawn_actor(
        character: Character,
        store: &Store,
        world_renderer: &mut SharedWorldRenderer,
    ) -> Result<WorldActor> {
        let mut selection = Selection::default();
        selection.request(character.identity.model.clone().into());
        let model = selection.prepare(store)?.with_context(|| {
            selection.failure.as_ref().map_or_else(
                || "No model was loaded".into(),
                |failure| failure.detail.clone(),
            )
        })?;

        let mut initial = Clip::bundled_idle()?;
        initial.demo = false;
        let handle = world_renderer.spawn_actor(
            model,
            Some(initial),
            character.settings.shared.foot_ik,
            character.settings.shared.lighting_technology,
            &character.settings.rig.mapping_overrides,
        )?;
        let avatar_scale = (character.settings.shared.size as f32 / 100.0).clamp(0.25, 2.0);
        let lists = PlaybackLists::new(
            &character.settings.shared.idle_playlist,
            &character.settings.shared.walk_playlist,
            &character.settings.shared.taskbar_playlist,
            store,
        );
        let last_pos_rev = character.position_revision;
        let _ = store.set(
            &character_key(RENDERER_STATUS, &character.id),
            &format!("Rendering {} (Shared World)", character.identity.name),
        );
        Ok(WorldActor {
            character,
            handle,
            lists,
            walk: Walk::default(),
            drop_offset: 0.0,
            position: (0.0, 0.0),
            dance_offset_px: (0.0, 0.0),
            avatar_scale,
            placed: false,
            hovered: false,
            window_hidden: false,
            last_behavior: "",
            backdrop: BackdropSampler::default(),
            last_lighting_settings: None,
            last_backdrop_sample: None,
            audio: None,
            last_dance_update: 0,
            last_pos_rev,
            last_debug_log: Instant::now() - Duration::from_secs(1),
            last_debug_dragging: false,
        })
    }

    fn sync_actors(&mut self) {
        self.paused = self
            .store
            .get::<bool>(OVERLAY_PAUSED)
            .ok()
            .flatten()
            .unwrap_or(false);
        let Ok((desired, hit_area, _render_scale)) = active_world(&self.store) else {
            return;
        };
        self.drag_hit_area = hit_area;

        // Remove disabled or deleted actors.
        let mut i = 0;
        while i < self.actors.len() {
            if desired.iter().any(|d| d.id == self.actors[i].character.id) {
                i += 1;
            } else {
                let removed = self.actors.remove(i);
                self.world_renderer.despawn_actor(removed.handle);
            }
        }
        if desired.is_empty() {
            self.exit = true;
            self.loop_signal.stop();
            return;
        }

        for char_cfg in desired {
            if let Some(existing) = self.actors.iter_mut().find(|a| a.character.id == char_cfg.id) {
                let model_changed = existing.character.identity.model != char_cfg.identity.model
                    || existing.character.identity.provider != char_cfg.identity.provider;
                let mapping_changed = existing.character.settings.rig.mapping_overrides
                    != char_cfg.settings.rig.mapping_overrides;
                let lighting_changed = existing.character.settings.shared.lighting_technology
                    != char_cfg.settings.shared.lighting_technology;
                if model_changed || mapping_changed
                    || (lighting_changed
                        && !self
                            .world_renderer
                            .set_actor_lighting(&existing.handle, char_cfg.settings.shared.lighting_technology))
                {
                    let prev_drop = existing.drop_offset;
                    let prev_placed = existing.placed;
                    if let Ok(mut replacement) =
                        Self::spawn_actor(char_cfg, &self.store, &mut self.world_renderer)
                    {
                        replacement.walk = std::mem::take(&mut existing.walk);
                        replacement.drop_offset = prev_drop;
                        replacement.placed = prev_placed;
                        let old = std::mem::replace(existing, replacement);
                        self.world_renderer.despawn_actor(old.handle);
                    }
                    continue;
                }
                let old_shared = &existing.character.settings.shared;
                let new_shared = &char_cfg.settings.shared;
                let idle = (new_shared.idle_playlist != old_shared.idle_playlist)
                    .then_some(&new_shared.idle_playlist);
                let walk = (new_shared.walk_playlist != old_shared.walk_playlist)
                    .then_some(&new_shared.walk_playlist);
                let taskbar = (new_shared.taskbar_playlist != old_shared.taskbar_playlist)
                    .then_some(&new_shared.taskbar_playlist);
                if idle.is_some() || walk.is_some() || taskbar.is_some() {
                    existing.lists.replace(idle, walk, taskbar, &self.store);
                }
                let new_scale = (new_shared.size as f32 / 100.0).clamp(0.25, 2.0);
                if (new_scale - existing.avatar_scale).abs() > f32::EPSILON {
                    existing.walk.rescale(
                        existing.avatar_scale,
                        new_scale,
                        existing.handle.vertical,
                        self.output_size.0 as f32,
                    );
                    existing.avatar_scale = new_scale;
                    if let Some(mut playback) = self.world_renderer.app.world_mut()
                        .get_mut::<ActorPlayback>(existing.handle.root)
                    {
                        playback.clear_foot_plants();
                    }
                }
                if char_cfg.position_revision != existing.last_pos_rev
                    || old_shared.wander_mode != new_shared.wander_mode
                    || existing.character.settings.wander_area != char_cfg.settings.wander_area
                    || existing.character.taskbar_placement != char_cfg.taskbar_placement
                {
                    existing.last_pos_rev = char_cfg.position_revision;
                    if self.drag.as_ref().is_none_or(|drag| drag.actor_id != existing.character.id) {
                        existing.placed = false;
                    }
                }
                existing.character = char_cfg;
            } else {
                let id = char_cfg.id.clone();
                match Self::spawn_actor(char_cfg, &self.store, &mut self.world_renderer) {
                    Ok(actor) => self.actors.push(actor),
                    Err(error) => {
                        let key = character_key(RENDERER_STATUS, &id);
                        let message = format!("Shared World could not load character: {error:#}");
                        if self.store.get::<String>(&key).ok().flatten().as_deref() != Some(&message) {
                            eprintln!("{message}");
                            let _ = self.store.set(&key, &message);
                        }
                    }
                }
            }
        }
    }

    fn build_input_region(&self) -> Option<Region> {
        let region = Region::new(&self.compositor).ok()?;
        if !self.paused {
            if self.drag.is_some() {
                region.add(0, 0, self.output_size.0 as i32, self.output_size.1 as i32);
            } else if self.drag_hit_area == DragHitArea::Bounds || self.silhouette.is_none() {
                for actor in self.actors.iter().filter(|actor| !actor.window_hidden) {
                    let (x, y, w, h) = actor.visual_rect();
                    region.add(
                        x.floor() as i32,
                        y.floor() as i32,
                        w.ceil().max(1.0) as i32,
                        h.ceil().max(1.0) as i32,
                    );
                }
            } else if let Some(silhouette) = &self.silhouette {
                for rect in silhouette.project(
                    (0.0, 0.0),
                    (self.output_size.0 as f32, self.output_size.1 as f32),
                    self.output_size,
                ) {
                    region.add(rect.x, rect.y, rect.width, rect.height);
                }
            }
        }
        Some(region)
    }

    fn update_input_region(&self) {
        let Some(layer) = &self.surface else {
            return;
        };
        let Some(region) = self.build_input_region() else {
            return;
        };
        layer.wl_surface().set_input_region(Some(region.wl_region()));
        layer.wl_surface().commit();
    }

    fn hits_pointer(&self, px: f32, py: f32) -> bool {
        if self.paused {
            return false;
        }
        if self.drag_hit_area == DragHitArea::Bounds || self.actors.iter().any(|actor| actor.window_hidden) {
            return self.actors.iter().any(|a| a.contains(px, py));
        }
        if let Some(sil) = &self.silhouette {
            let (out_w, out_h) = (self.output_size.0.max(1) as f32, self.output_size.1.max(1) as f32);
            let nx = (px / out_w).clamp(0.0, 1.0);
            let ny = (py / out_h).clamp(0.0, 1.0);
            if sil.contains_normalized(nx, ny) {
                return true;
            }
        }
        false
    }

    fn tick(&mut self) {
        if self.last_sync.elapsed() >= Duration::from_millis(300) {
            self.last_sync = Instant::now();
            self.sync_actors();
        }
        let dragged_character = self.drag.as_ref().map(|drag| drag.actor_id.as_str());
        sync_drag_dance_pause(&mut self.drag_dance_pause, dragged_character, &self.store);
        if !self.configured {
            return;
        }

        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;

        let (out_w, out_h) = (self.output_size.0.max(1) as f32, self.output_size.1.max(1) as f32);

        let region = self.build_input_region();
        if self.paused {
            if let Some(presenter) = &mut self.presenter {
                let view = self.world_renderer.source_view();
                let _ = presenter.draw_view(view, [0.0, 0.0, out_w, out_h], false, &[], || {
                    if let (Some(layer), Some(reg)) = (&self.surface, &region) {
                        layer.wl_surface().set_input_region(Some(reg.wl_region()));
                    }
                });
            }
            return;
        }

        let active_dance = self
            .store
            .get::<DancePlayback>(DANCE_PLAYBACK)
            .ok()
            .flatten();

        let window_snapshot = self.cursor.as_ref().and_then(|cursor| cursor.windows());
        let windows = window_snapshot.as_deref().unwrap_or_default();
        let always_on_top = crate::app::management::environment(&self.store)
            .map(|environment| environment.always_on_top)
            .unwrap_or(false);
        if let Some(cursor) = &mut self.cursor {
            let _ = cursor.set_always_on_top(always_on_top);
        }
        let cursor_point = self.cursor.as_ref().and_then(|c| c.point());
        let mut scene_lighting: Option<(LightingSettings, Option<BackdropSample>)> = None;
        let mut pending_looks: Vec<(usize, Option<[f32; 2]>, (f32, f32), f32)> = Vec::new();
        // The shared renderer composites all characters into one image. Keep
        // that image above windows whenever any actor is free-roaming.
        let mut all_actors_window_attached = !self.actors.is_empty();
        let mut attached_window_ids = Vec::new();

        for (idx, actor) in self.actors.iter_mut().enumerate() {
            let is_dragging = self
                .drag
                .as_ref()
                .is_some_and(|d| d.actor_id == actor.character.id);
            let placement = actor.placement(self.output_size);
            let width = placement.width;
            let height = placement.height;
            let ppm = placement.ppm;
            let floor = placement.floor;
            let bounds = placement.wander_bounds(&actor.character.settings, self.output_origin);
            let needs_placement = !actor.placed;

            let hover_snap = self.drag.as_ref()
                .filter(|drag| drag.actor_id == actor.character.id && drag.button == BTN_LEFT)
                .zip(self.pointer_pos)
                .and_then(|(_, (x, y))| super::panels::snap_target(
                    (x as f32 + self.output_origin.0 as f32, y as f32 + self.output_origin.1 as f32),
                    self.output_origin, &placement, windows, &mut self.panels,
                ));
            let saved_snap = actor.character.taskbar_placement.clone();
            let snap = hover_snap.as_ref().or(saved_snap.as_ref());
            all_actors_window_attached &= snap.is_some_and(|snap| snap.window.is_some());
            if let Some(window_id) = snap.and_then(|snap| snap.window.as_deref()) {
                attached_window_ids.push(window_id.to_owned());
            }
            let support = snap.and_then(|snap| super::panels::resolve(snap, windows, self.output_origin, width));
            actor.window_hidden = snap
                .and_then(|snap| snap.window.as_ref())
                .and_then(|id| windows.iter().find(|window| &window.id == id))
                .is_some_and(|window| !window.visible);
            let support_edge = snap.is_some_and(|snap| snap.support_edge);
            let snap_kind = support.and(snap).map(|snap| snap.window.clone());
            if saved_snap.is_some() && support.is_none() && window_snapshot.is_some() {
                let _ = crate::app::management::set_taskbar_placement(&actor.character.id, None);
                actor.character.taskbar_placement = None;
            }
            if support.is_some() {
                actor.placed = true;
            } else if needs_placement {
                let (left, right, _, bottom) = bounds;
                let wandering = actor.character.settings.shared.behavior == Behavior::Roam;
                let visible_left = 0.0_f32;
                let visible_right = ((out_w - width) / ppm).max(visible_left);
                let place_left = left.max(visible_left);
                let place_right = right.min(visible_right).max(place_left);
                let slot = crate::app::management::enabled_slot(&self.store, &actor.character.id)
                    .ok()
                    .flatten()
                    .unwrap_or(if wandering { 0.5 } else { 0.0 });
                let slot = if !wandering && slot == 0.0 { 0.5 } else { slot };
                let drag_bounds = placement.horizontal_limits();
                actor.walk.reposition(
                    place_left + (place_right - place_left) * slot,
                    drag_bounds.0,
                    drag_bounds.1,
                );
                actor.drop_offset = bottom;
                actor.placed = true;
            }

            if is_dragging && let Some(drag) = &self.drag {
                actor.walk.yaw *= (-10.0 * dt).exp();
                actor.drop_offset = placement.put(&mut actor.walk, drag.target);
            }

            let participating_dance = active_dance.as_ref().filter(|d| {
                d.character_id == actor.character.id
                    || d.assignments.contains_key(&actor.character.id)
            });
            let dancing = participating_dance.is_some();

            let settings = &actor.character.settings;
            let shared = &settings.shared;
            let snapped = support.is_some();
            let locomotion = (!snapped).then(|| locomotion_from_settings(settings)).flatten();
            if let Some(behavior) = locomotion.clone() {
                let _ = actor.walk.configure_behavior(behavior);
            }
            let root = actor.handle.root;
            let world_scale = actor.world_scale(self.output_size);

            {
                self.world_renderer.app.world_mut().entity_mut(root).insert(
                    if actor.window_hidden {
                        bevy::prelude::Visibility::Hidden
                    } else {
                        bevy::prelude::Visibility::Inherited
                    },
                );
                let mut playback = self
                    .world_renderer
                    .app
                    .world_mut()
                    .get_mut::<ActorPlayback>(root)
                    .expect("WorldActorRoot has Playback");

                playback.foot_ik = shared.foot_ik;
                playback.seconds += dt;

                let input = MotionInput {
                    dt,
                    animated: !snapped,
                    dragging: is_dragging,
                    drag_gravity: if snapped { 0.0 } else { shared.drag_gravity as f32 },
                    hovered: actor.hovered,
                    dancing,
                    has_frame: true,
                    managed_settings: Some(settings),
                    locomotion: locomotion.as_ref(),
                    bounds: Some(bounds),
                    legacy_span: (out_w - width).max(0.0) / ppm,
                };
                let motion = step_motion(
                    &mut actor.walk,
                    &mut actor.drop_offset,
                    &mut actor.last_behavior,
                    &mut playback,
                    &placement,
                    &input,
                );
                if let Some(mut travel) = motion.travel {
                    // WorldActorRoot already translates the actor by position.0; zero out travel.x
                    // so animate_playback does not double-offset local hips.
                    travel.x = 0.0;
                    playback.travel = Some(travel);
                }

                playback.debug_ik = settings.debug_ik;
                playback.debug_skeleton = settings.debug_skeleton;

                sync_managed_playback(
                    &actor.character.id,
                    &actor.character.settings,
                    &self.store,
                    &mut actor.lists,
                    &mut actor.audio,
                    &mut actor.last_dance_update,
                    &mut playback,
                    participating_dance,
                    WORLD_PIXELS_PER_UNIT,
                    needs_placement || is_dragging,
                    dt,
                    actor.walk.walking(),
                    motion.traveling && actor.walk.blend > 0.0,
                    snap_kind.as_ref().map(|id| id.as_deref()),
                    is_dragging,
                );
            }

            // The sampled skeleton carries dance translation. Keep the actor
            // anchored at its desktop position through animation and rendering.
            if let Some((x, y)) = support {
                let seat_height = self.world_renderer.app.world().get::<ActorPlayback>(root)
                    .and_then(|playback| playback.seat_height);
                let seat = if support_edge {
                    placement.support_offset(seat_height, WORLD_PIXELS_PER_UNIT)
                } else {
                    0.0
                };
                let (left, right) = placement.horizontal_limits();
                actor.walk.reposition(x / ppm, left, right);
                actor.drop_offset = y - seat - floor;
            }
            actor.position = (actor.walk.x * ppm, floor + actor.drop_offset);

            // Capture lighting from the primary active character for the shared scene.
            let (ax, ay, aw, ah) = actor.rect();
            let norm_x = ((ax + aw * 0.5) / out_w).clamp(0.0, 1.0);
            let norm_y = ((ay + ah * 0.5) / out_h).clamp(0.0, 1.0);
            let sample = if shared.lighting_technology == LightingTechnology::Unlit {
                None
            } else {
                actor.backdrop.sample(&shared.lighting_settings.backdrop, norm_x, norm_y)
            };
            if idx == 0
                && (actor.last_lighting_settings.as_ref() != Some(&shared.lighting_settings)
                    || actor.last_backdrop_sample != sample)
            {
                scene_lighting = Some((shared.lighting_settings.clone(), sample));
                actor.last_lighting_settings = Some(shared.lighting_settings.clone());
                actor.last_backdrop_sample = sample;
            }

            // Update Transform of CharacterRoot in the shared orthographic world.
            let center_px_x = ax + aw * 0.5;
            let center_px_y = ay + ah * 0.5;
            let world_x = (center_px_x - out_w * 0.5) / WORLD_PIXELS_PER_UNIT;
            let world_y = (out_h * 0.5 - center_px_y) / WORLD_PIXELS_PER_UNIT;
            let model_y_offset = actor.handle.model_center.y * world_scale;
            let attached_window = snap.is_some_and(|snap| snap.window.is_some());
            let offset_y = if attached_window && shared.window_offset_enabled {
                shared.window_offset_y as f32 * world_scale
            } else {
                0.0
            };
            let offset_z = if attached_window && shared.window_offset_enabled {
                shared.window_offset_z as f32 * world_scale
            } else {
                0.0
            };
            // The shared camera is orthographic, so raw Z translation is
            // invisible. Reproduce perspective depth from the isolated
            // renderer by scaling around its equivalent model-space camera
            // distance. Positive Z moves toward the camera and enlarges.
            let depth_scale = if attached_window && shared.window_offset_enabled {
                let camera_distance = (actor.handle.vertical * 0.5)
                    / (35.0_f32.to_radians() * 0.5).tan();
                (camera_distance / (camera_distance - shared.window_offset_z as f32).max(camera_distance * 0.1))
                    .clamp(0.1, 10.0)
            } else {
                1.0
            };

            let settings = &actor.character.settings;
            let shared = &settings.shared;
            if let Some(mut look) = self
                .world_renderer
                .app
                .world_mut()
                .get_mut::<ActorLook>(root)
            {
                look.0.debug = settings.debug_gaze;
                look.0.track_while_moving = true;
                look.0.enabled = shared.follow_cursor;
                look.0.transition_seconds = shared.look_transition as f32;
            }
            let look_point = normalized_look_point(
                cursor_point,
                self.output_origin,
                (0, 0),
                actor.position,
                width,
                height,
            );
            pending_looks.push((idx, look_point, (world_x, world_y), world_scale));

            if let Some(mut tf) = self
                .world_renderer
                .app
                .world_mut()
                .get_mut::<Transform>(root)
            {
                tf.translation = bevy::prelude::Vec3::new(
                    world_x,
                    world_y + offset_y - model_y_offset,
                    idx as f32 * 2.0 + offset_z,
                );
                tf.scale = bevy::prelude::Vec3::splat(world_scale * depth_scale);
            }
        }

        for (idx, point, world_center, world_scale) in pending_looks {
            let handle = &self.actors[idx].handle;
            self.world_renderer
                .set_actor_look_at(handle, point, world_center, world_scale);
        }

        if let Some((ls, sample)) = scene_lighting {
            self.world_renderer.set_scene_lighting(&ls, sample);
        }

        self.world_renderer.app.update();
        let debug_now = Instant::now();
        for actor in &mut self.actors {
            let world = self.world_renderer.app.world();
            let offset = world.get::<ActorPlayback>(actor.handle.root)
                .map_or(bevy::prelude::Vec3::ZERO, |playback| playback.dance_root_offset);
            actor.dance_offset_px = (
                offset.x * WORLD_PIXELS_PER_UNIT,
                -offset.y * WORLD_PIXELS_PER_UNIT,
            );
            let dragging = self
                .drag
                .as_ref()
                .is_some_and(|drag| drag.actor_id == actor.character.id);
            let debug_enabled = actor.character.settings.debug_ik
                || actor.character.settings.debug_skeleton
                || actor.character.settings.debug_gaze;
            if debug_enabled
                && (debug_now.duration_since(actor.last_debug_log) >= Duration::from_secs(1)
                    || dragging != actor.last_debug_dragging)
            {
                let world = self.world_renderer.app.world();
                if let Some(playback) = world.get::<ActorPlayback>(actor.handle.root)
                {
                    let mask_pixels = self.world_renderer.hit_mask().map(|mask| {
                        mask.pixels().filter(|pixel| pixel.0[3] > 0).count()
                    });
                    eprintln!(
                        "Shared World debug [{}]: dragging={} debug_ik={} debug_skeleton={} debug_gaze={} mask_pixels={:?} {}",
                        actor.character.id,
                        dragging,
                        actor.character.settings.debug_ik,
                        actor.character.settings.debug_skeleton,
                        actor.character.settings.debug_gaze,
                        mask_pixels,
                        crate::app::animation::debug_snapshot(
                            world,
                            playback,
                            actor.handle.root,
                        )
                    );
                }
                actor.last_debug_log = debug_now;
            }
            actor.last_debug_dragging = dragging;
        }
        self.world_renderer
            .update_hit_capture(self.drag_hit_area == DragHitArea::Silhouette, Instant::now());
        if self.drag_hit_area == DragHitArea::Silhouette {
            if let Some(mask) = self.world_renderer.hit_mask() {
                self.silhouette = Some(Silhouette::from_image(mask));
            }
        } else {
            self.silhouette = None;
        }

        let region = self.build_input_region();
        let view = self.world_renderer.source_view();
        if let Some(presenter) = &mut self.presenter {
            // A shared surface cannot mask one actor independently. Clip it
            // only when every visible actor is attached; free-roaming actors
            // always remain above normal windows.
            let occlusion = if all_actors_window_attached && !always_on_top {
                attached_window_ids.iter().flat_map(|window_id| {
                    super::panels::occlusion_rects(windows, window_id, self.output_origin, (out_w, out_h))
                }).collect()
            } else {
                Vec::new()
            };
            let _ = presenter.draw_view(view, [0.0, 0.0, out_w, out_h], !self.actors.is_empty(), &occlusion, || {
                if let (Some(layer), Some(reg)) = (&self.surface, &region) {
                    layer.wl_surface().set_input_region(Some(reg.wl_region()));
                }
            });
        }
    }
}

impl CompositorHandler for WorldState {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, output: &wl_output::WlOutput) {
        if let Some(info) = self.outputs.info(output) {
            self.output_origin = info.location;
        }
    }
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for WorldState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if let Some(info) = self.outputs.info(&output)
            && let Some((w, h)) = info.logical_size
            && w > 0
            && h > 0
        {
            self.output_size = (w as u32, h as u32);
            self.output_origin = info.location;
        }
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for WorldState {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
        self.loop_signal.stop();
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        if configure.new_size.0 > 0 && configure.new_size.1 > 0 {
            self.output_size = configure.new_size;
        }
        if let Some(presenter) = &mut self.presenter {
            let _ = presenter.configure(self.output_size.0, self.output_size.1);
        }
        self.configured = true;
        self.update_input_region();
    }
}

impl SeatHandler for WorldState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            p.release();
            self.drag = None;
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for WorldState {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            self.pointer_pos = Some(ev.position);
            let (px, py) = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Motion { .. } => {
                    let hit_ok = self.hits_pointer(px, py);
                    for a in &mut self.actors {
                        a.hovered = hit_ok && a.contains(px, py);
                    }
                    if let Some(drag) = &mut self.drag {
                        drag.target = (
                            (ev.position.0 - drag.grab_offset.0) as f32,
                            (ev.position.1 - drag.grab_offset.1) as f32,
                        );
                    }
                }
                PointerEventKind::Leave { .. } => {
                    for a in &mut self.actors {
                        a.hovered = false;
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if self.hits_pointer(px, py)
                        && let Some(hit) = self.actors.iter().rev().find(|a| a.contains(px, py))
                    {
                        let id = hit.character.id.clone();
                        let pos = hit.position;
                        if button == BTN_LEFT {
                            if let Some(actor) = self.actors.iter_mut().find(|a| a.character.id == id)
                                && actor.character.taskbar_placement.take().is_some()
                            {
                                let _ = crate::app::management::set_taskbar_placement(&id, None);
                            }
                            self.drag = Some(DragState {
                                actor_id: id.clone(),
                                grab_offset: (
                                    ev.position.0 - f64::from(pos.0),
                                    ev.position.1 - f64::from(pos.1),
                                ),
                                target: pos,
                                button,
                            });
                            if let Some(actor) = self.actors.iter_mut().find(|a| a.character.id == id) {
                                actor.walk.interrupt_for_drag();
                            }
                        }
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if self.drag.as_ref().is_none_or(|drag| drag.button != button) {
                        continue;
                    }
                    let drag = self.drag.take().expect("matching drag");
                    if let Some(actor) = self.actors.iter_mut().find(|a| a.character.id == drag.actor_id) {
                        let placement = actor.placement(self.output_size);
                        actor.drop_offset = placement.put(&mut actor.walk, drag.target);
                        if button == BTN_LEFT {
                            let pointer = (px + self.output_origin.0 as f32, py + self.output_origin.1 as f32);
                            let windows = self.cursor.as_ref().and_then(|cursor| cursor.windows()).unwrap_or_default();
                            if let Some(snap) = super::panels::snap_target(pointer, self.output_origin, &placement, &windows, &mut self.panels)
                                && crate::app::management::set_taskbar_placement(&drag.actor_id, Some(snap.clone())).is_ok()
                            {
                                actor.character.taskbar_placement = Some(snap);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for WorldState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for WorldState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(WorldState);
delegate_output!(WorldState);
delegate_layer!(WorldState);
delegate_seat!(WorldState);
delegate_pointer!(WorldState);
delegate_shm!(WorldState);
delegate_registry!(WorldState);

pub(crate) fn run() -> Result<()> {
    let store = Store::user()?;
    let (characters, drag_hit_area, render_scale) = active_world(&store)?;
    anyhow::ensure!(!characters.is_empty(), "No active characters for Shared World");

    let _ = Selection::read(&store, None);

    let connection = Connection::connect_to_env().context("connecting to Wayland display")?;
    let (globals, event_queue) = registry_queue_init(&connection)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh).context("binding wl_compositor")?;
    let layer_shell = LayerShell::bind(&globals, &qh).context("binding zwlr_layer_shell_v1")?;
    let shm = Shm::bind(&globals, &qh).context("binding wl_shm")?;
    let outputs = OutputState::new(&globals, &qh);
    let seats = SeatState::new(&globals, &qh);

    let mut event_loop: EventLoop<WorldState> = EventLoop::try_new()?;
    let loop_signal = event_loop.get_signal();

    let wl_surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(
        &qh,
        wl_surface,
        Layer::Overlay,
        // Match per-character windows on KWin, including fullscreen and Peek.
        Some("dock"),
        None,
    );
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.commit();

    let output_size = (1920, 1080);
    let world_renderer = SharedWorldRenderer::new(output_size, render_scale)?;
    let presenter = Presenter::from_app(&world_renderer.app, connection.clone(), layer.clone())?;
    let cursor = Cursor::start().ok();

    let mut state = WorldState {
        store,
        registry: RegistryState::new(&globals),
        outputs,
        compositor,
        shm,
        seats,
        pointer: None,
        cursor,
        surface: Some(layer),
        presenter: Some(presenter),
        world_renderer,
        actors: Vec::new(),
        output_size,
        output_origin: (0, 0),
        configured: false,
        paused: false,
        pointer_pos: None,
        drag: None,
        panels: super::panels::PanelSnapshot::default(),
        drag_dance_pause: None,
        drag_hit_area,
        silhouette: None,
        last_sync: Instant::now() - Duration::from_secs(1),
        last_tick: Instant::now(),
        exit: false,
        loop_signal,
    };
    state.sync_actors();

    WaylandSource::new(connection, event_queue)
        .insert(event_loop.handle())
        .map_err(|e| anyhow::anyhow!("inserting Wayland source: {e}"))?;

    let timer = Timer::from_duration(Duration::from_millis(33));
    event_loop
        .handle()
        .insert_source(timer, |_, _, state| {
            state.tick();
            if state.exit {
                TimeoutAction::Drop
            } else {
                TimeoutAction::ToDuration(Duration::from_millis(33))
            }
        })
        .map_err(|e| anyhow::anyhow!("inserting frame timer: {e}"))?;

    while !state.exit {
        event_loop.dispatch(Some(Duration::from_millis(50)), &mut state)?;
    }
    Ok(())
}
