//! True Single-World (`WorldModel`) Wayland host: 1 Bevy App, 1 Camera, 1 native-res surface.

use super::{
    backdrop::BackdropSampler,
    behavior::{
        DragDancePause, MotionInput, Placement, locomotion_from_settings,
        normalized_look_point, step_motion, sync_drag_dance_pause, sync_managed_playback,
    },
    cursor::Cursor,
    hit_area::{Rect, Silhouette},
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
            ActorLook, ActorPlayback, BackdropSample, HEIGHT, SharedWorldRenderer, WIDTH, WORLD_PIXELS_PER_UNIT, WORLD_CAMERA_Z,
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
    Dispatcher, EventLoop, LoopSignal,
    ping::make_ping,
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
    reexports::protocols::wp::{
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1},
        },
        presentation_time::client::{
            wp_presentation::{self, WpPresentation},
            wp_presentation_feedback::{self, WpPresentationFeedback},
        },
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{BTN_LEFT, BTN_MIDDLE, PointerEvent, PointerEventKind, PointerHandler},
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
use nix::time::{ClockId, clock_gettime};
use std::time::{Duration, Instant};
use wayland_client::Dispatch;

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

fn is_snap_button(button: u32) -> bool {
    button == BTN_LEFT || button == BTN_MIDDLE
}

struct WorldOutput {
    presenter: Presenter,
    layer: LayerSurface,
    output: wl_output::WlOutput,
    origin: (i32, i32),
    size: (u32, u32),
    scale: u32,
    configured: bool,
    frame_ready: bool,
    fractional: Option<FractionalOutput>,
}

struct FractionalOutput {
    viewport: WpViewport,
    subscription: WpFractionalScaleV1,
    scale_120: Option<u32>,
}

impl Drop for FractionalOutput {
    fn drop(&mut self) {
        self.subscription.destroy();
        self.viewport.destroy();
    }
}

impl WorldOutput {
    fn physical_size(&self) -> Option<(u32, u32)> {
        let scale_120 = self.fractional.as_ref().and_then(|fractional| fractional.scale_120)
            .unwrap_or(self.scale.checked_mul(120)?);
        let scaled = |logical: u32| {
            u32::try_from((u64::from(logical) * u64::from(scale_120) + 60) / 120).ok()
        };
        Some((scaled(self.size.0)?, scaled(self.size.1)?))
    }

    fn configure(&mut self) -> Result<()> {
        let (width, height) = self.physical_size().context("output buffer size overflow")?;
        if let Some(fractional) = &self.fractional && fractional.scale_120.is_some() {
            self.layer.wl_surface().set_buffer_scale(1);
            fractional.viewport.set_destination(self.size.0 as i32, self.size.1 as i32);
        } else {
            self.layer.wl_surface().set_buffer_scale(self.scale as i32);
        }
        self.presenter.configure(width, height)?;
        self.configured = true;
        self.frame_ready = true;
        Ok(())
    }

    fn input_region(&self, compositor: &CompositorState, origin: (i32, i32), input: &[Rect]) -> Option<Region> {
        let dx = (self.origin.0 - origin.0) as f32;
        let dy = (self.origin.1 - origin.1) as f32;
        let region = Region::new(compositor).ok()?;
        for rect in input {
            let x = rect.x as f32 - dx;
            let y = rect.y as f32 - dy;
            if let Some(rect) = Rect::clipped([x, y, x + rect.width as f32, y + rect.height as f32], self.size) {
                region.add(rect.x, rect.y, rect.width, rect.height);
            }
        }
        Some(region)
    }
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
    shell: LayerShell,
    fractional: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    views: Vec<WorldOutput>,
    world_renderer: SharedWorldRenderer,
    presentation_trace: Option<WpPresentation>,
    last_feedback_revision: Option<u64>,
    presentation_clock: Option<ClockId>,
    trace_anchor: bool,
    last_pane_change: Option<Instant>,
    actors: Vec<WorldActor>,
    output_size: (u32, u32),
    output_origin: (i32, i32),
    compositor_paced: bool,
    early_acquire: bool,
    reported_frame_interval: Option<Duration>,
    paused: bool,
    pointer_pos: Option<(f64, f64)>,
    drag: Option<DragState>,
    drag_dance_pause: Option<DragDancePause>,
    drag_hit_area: DragHitArea,
    silhouette: Option<Silhouette>,
    clip_pointer_region: bool,
    last_sync: Instant,
    last_tick: Instant,
    exit: bool,
    loop_signal: LoopSignal,
}

impl WorldState {
    fn frame_interval(&self) -> Duration {
        // The shared world serves every configured output, so schedule for the
        // fastest active output. The 16 ms fallback covers modes that Wayland
        // doesn't report. Keep the timer anchored to its start time below so
        // scene work does not accumulate onto every frame period.
        let fastest = self.views.iter().filter(|view| view.configured)
            .filter_map(|view| self.outputs.info(&view.output))
            .flat_map(|info| info.modes.into_iter().filter(|mode| mode.current).map(|mode| mode.refresh_rate))
            .filter(|refresh| *refresh > 0)
            .max();
        fastest.map_or(Duration::from_millis(16), |refresh_millihz| {
            Duration::from_nanos(1_000_000_000_000u64 / refresh_millihz as u64)
        }).max(Duration::from_millis(4))
    }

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
            &character.settings.shared.sit_playlist,
            &character.settings.shared.lay_playlist,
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
                let sit = (new_shared.sit_playlist != old_shared.sit_playlist).then_some(&new_shared.sit_playlist);
                let lay = (new_shared.lay_playlist != old_shared.lay_playlist).then_some(&new_shared.lay_playlist);
                if idle.is_some() || walk.is_some() || sit.is_some() || lay.is_some() {
                    existing.lists.replace(idle, walk, sit, lay, &self.store);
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

    fn input_rects(&self) -> Vec<Rect> {
        if self.paused {
            return Vec::new();
        }
        if self.drag.is_some() {
            return vec![Rect { x: 0, y: 0, width: self.output_size.0 as i32, height: self.output_size.1 as i32 }];
        }
        if !self.clip_pointer_region
            && (self.drag_hit_area == DragHitArea::Bounds || self.silhouette.is_none())
        {
            return self.actors.iter().filter(|actor| !actor.window_hidden).map(|actor| {
                let (x, y, w, h) = actor.visual_rect();
                Rect { x: x.floor() as i32, y: y.floor() as i32, width: w.ceil() as i32, height: h.ceil() as i32 }
            }).collect();
        }
        self.silhouette.as_ref().map_or_else(Vec::new, |silhouette| {
            silhouette.project(
                (0.0, 0.0),
                (self.output_size.0 as f32, self.output_size.1 as f32),
                self.output_size,
            )
        })
    }

    fn present_outputs(&mut self, visible: bool, revision: Option<u64>, qh: &QueueHandle<Self>, mut early_frame: Option<(usize, Option<wgpu::SurfaceTexture>, Duration)>) -> Option<(Instant, Duration)> {
        let input = self.input_rects();
        let texture = self.world_renderer.source_view();
        let mut submitted_at = None;
        let mut acquire_time = Duration::ZERO;
        for (view_index, view) in self.views.iter_mut().enumerate() {
            if !view.configured || (self.compositor_paced && !view.frame_ready) {
                continue;
            }
            let width = self.output_size.0 as f32;
            let height = self.output_size.1 as f32;
            let crop = [
                (view.origin.0 - self.output_origin.0) as f32 / width,
                (view.origin.1 - self.output_origin.1) as f32 / height,
                view.size.0 as f32 / width,
                view.size.1 as f32 / height,
            ];
            let Some((physical_width, physical_height)) = view.physical_size() else { continue; };
            let viewport = [0.0, 0.0, physical_width as f32, physical_height as f32];
            let region = view.input_region(&self.compositor, self.output_origin, &input);
            let surface = view.layer.wl_surface();
            let prepared = if early_frame.as_ref().is_some_and(|(index, _, _)| *index == view_index) { early_frame.take() } else { None };
            let was_prepared = prepared.is_some();
            if let Some((_, _, elapsed)) = &prepared { acquire_time = *elapsed; }
            let callback = || {
                submitted_at.get_or_insert_with(Instant::now);
                if let (Some(presentation), Some(revision)) = (&self.presentation_trace, revision)
                    && self.last_feedback_revision != Some(revision)
                {
                    let submitted_ns = self.presentation_clock.and_then(|clock| {
                        let time = clock_gettime(clock).ok()?;
                        Some(i128::from(time.tv_sec()) * 1_000_000_000 + i128::from(time.tv_nsec()))
                    });
                    presentation.feedback(surface, qh, PresentationTrace { revision, submitted_ns });
                    self.last_feedback_revision = Some(revision);
                }
                if let Some(region) = &region {
                    surface.set_input_region(Some(region.wl_region()));
                }
                if self.compositor_paced {
                    surface.frame(qh, surface.clone());
                    view.frame_ready = false;
                }
            };
            let result = if let Some((_, frame, _)) = prepared {
                view.presenter.draw_view_region_acquired(texture.clone(), viewport, crop, visible, &[], 0.0, frame, callback).map(|drawn| (drawn, Duration::ZERO))
            } else {
                view.presenter.draw_view_region_timed(texture.clone(), viewport, crop, visible, &[], 0.0, callback)
            };
            match result {
                Ok((_, elapsed)) if !was_prepared => acquire_time = elapsed,
                Err(error) => eprintln!("Shared World presentation failed: {error:#}"),
                _ => {}
            }
        }
        submitted_at.map(|at| (at, acquire_time))
    }

    fn update_desktop_extent(&mut self) {
        let mut configured = self.views.iter().filter(|view| view.configured);
        let Some(first) = configured.next() else { return; };
        let mut x0 = first.origin.0;
        let mut y0 = first.origin.1;
        let mut x1 = x0 + first.size.0 as i32;
        let mut y1 = y0 + first.size.1 as i32;
        for view in configured {
            x0 = x0.min(view.origin.0);
            y0 = y0.min(view.origin.1);
            x1 = x1.max(view.origin.0 + view.size.0 as i32);
            y1 = y1.max(view.origin.1 + view.size.1 as i32);
        }
        let size = ((x1 - x0) as u32, (y1 - y0) as u32);
        if self.output_size == size && self.output_origin == (x0, y0) {
            return;
        }
        let dx = (self.output_origin.0 - x0) as f32;
        let dy = (self.output_origin.1 - y0) as f32;
        for actor in self.actors.iter_mut().filter(|actor| actor.placed) {
            let old = actor.placement(self.output_size);
            let new = actor.placement(size);
            let (left, right) = new.horizontal_limits();
            actor.walk.reposition(actor.walk.x + dx / new.ppm, left, right);
            actor.drop_offset += dy + old.floor - new.floor;
        }
        if let Some(drag) = &mut self.drag {
            drag.target.0 += dx;
            drag.target.1 += dy;
        }
        if let Some((x, y)) = &mut self.pointer_pos {
            *x += f64::from(dx);
            *y += f64::from(dy);
        }
        self.output_origin = (x0, y0);
        self.output_size = size;
        self.silhouette = None;
        self.world_renderer.set_desktop_extent(size.0, size.1);
    }

    fn hits_pointer(&self, px: f32, py: f32) -> bool {
        if self.paused {
            return false;
        }
        if !self.clip_pointer_region
            && (self.drag_hit_area == DragHitArea::Bounds || self.actors.iter().any(|actor| actor.window_hidden))
        {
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

    fn tick(&mut self, qh: &QueueHandle<Self>) {
        if self.last_sync.elapsed() >= Duration::from_millis(300) {
            self.last_sync = Instant::now();
            self.sync_actors();
        }
        let dragged_character = self.drag.as_ref().map(|drag| drag.actor_id.as_str());
        sync_drag_dance_pause(&mut self.drag_dance_pause, dragged_character, &self.store);
        if !self.views.iter().any(|view| view.configured && (!self.compositor_paced || view.frame_ready)) {
            return;
        }

        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;

        let (out_w, out_h) = (self.output_size.0.max(1) as f32, self.output_size.1.max(1) as f32);

        if self.paused {
            self.present_outputs(false, None, qh, None);
            return;
        }

        let active_dance = self
            .store
            .get::<DancePlayback>(DANCE_PLAYBACK)
            .ok()
            .flatten();

        let early_started = Instant::now();
        let early_frame = if self.early_acquire {
            self.views.iter().enumerate().find(|(_, view)| view.configured && (!self.compositor_paced || view.frame_ready))
                .map(|(index, view)| (index, view.presenter.acquire_frame()))
        } else { None };
        let early_frame = early_frame.and_then(|(index, result)| match result {
            Ok(frame) => Some((index, frame, early_started.elapsed())),
            Err(error) => { eprintln!("Early desktop frame acquisition failed: {error:#}"); None }
        });
        let window_snapshot = self.cursor.as_ref().and_then(|cursor| cursor.windows());
        let windows = window_snapshot.as_ref().map_or(&[][..], |snapshot| snapshot.windows.as_slice());
        let always_on_top = crate::app::management::environment(&self.store)
            .map(|environment| environment.always_on_top)
            .unwrap_or(false);
        if let Some(cursor) = &mut self.cursor {
            let _ = cursor.set_always_on_top(always_on_top);
        }
        let cursor_point = self.cursor.as_ref().and_then(|c| c.point());
        let mut scene_lighting: Option<(LightingSettings, Option<BackdropSample>)> = None;
        let mut pending_looks: Vec<(usize, Option<[f32; 2]>, (f32, f32), f32)> = Vec::new();
        let mut panes = Vec::with_capacity(self.actors.len());
        let desktop_panes = super::panels::WindowPanes::new(
            if always_on_top { &[] } else { windows },
            self.output_origin,
            (out_w, out_h),
        );
        let mut attached_window_ids = Vec::new();
        let mut trace_anchor = None;
        let hover_target = self.pointer_pos.and_then(|(x, y)| {
            let px = x as f32 + self.output_origin.0 as f32;
            let py = y as f32 + self.output_origin.1 as f32;
            self.views.iter().find(|view| {
                let (left, top) = (view.origin.0 as f32, view.origin.1 as f32);
                view.configured && (left..left + view.size.0 as f32).contains(&px)
                    && (top..top + view.size.1 as f32).contains(&py)
            }).map(|view| ((px, py), view))
        });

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
                .filter(|drag| drag.actor_id == actor.character.id && is_snap_button(drag.button))
                .zip(hover_target)
                .and_then(|(_, (pointer, view))| super::panels::snap_target(
                    pointer, view.origin, &actor.placement(view.size), windows,
                ));
            let saved_snap = actor.character.taskbar_placement.clone();
            let snap = hover_snap.as_ref().or(saved_snap.as_ref());
            if let Some(window_id) = snap.and_then(|snap| snap.window.as_deref()) {
                attached_window_ids.push(window_id.to_owned());
            }
            let support = snap.and_then(|snap| super::panels::resolve(snap, windows, self.output_origin, width));
            actor.window_hidden = snap
                .and_then(|snap| snap.surface_id())
                .and_then(|id| windows.iter().find(|window| window.id == id))
                .map_or_else(|| snap.is_some_and(|snap| snap.panel.is_some()), |window| !window.visible);
            let support_edge = snap.is_some_and(|snap| snap.support_edge);
            let snap_kind = support.and(snap).map(|snap| snap.window.clone());
            if saved_snap.as_ref().is_some_and(|snap| snap.window.is_some())
                && support.is_none() && window_snapshot.is_some()
            {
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
            if self.trace_anchor && trace_anchor.is_none()
                && snap.is_some_and(|snap| snap.window.is_some())
                && let Some((_, support_y)) = support
            {
                trace_anchor = Some((
                    (actor.position.0 + width * 0.5 - out_w * 0.5) / WORLD_PIXELS_PER_UNIT,
                    (out_h * 0.5 - support_y + 24.0) / WORLD_PIXELS_PER_UNIT,
                ));
            }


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
            let actor_z = idx as f32 * 0.001;
            let pane_depth = WORLD_CAMERA_Z - actor_z + if shared.window_offset_enabled {
                shared.window_pane_depth as f32 * world_scale
            } else {
                0.0
            };
            let pane = snap.and_then(|snap| snap.surface_id())
                .and_then(|window_id| desktop_panes.for_actor(window_id, pane_depth));
            panes.push((root, pane));
            let offset_y = if snap.is_some() && shared.window_offset_enabled {
                shared.window_offset_y as f32 * world_scale
            } else {
                0.0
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
                    actor_z,
                );
                tf.scale = bevy::prelude::Vec3::splat(world_scale);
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

        self.clip_pointer_region = panes.iter().any(|(_, pane)| pane.is_some());
        let mask_enabled = self.clip_pointer_region || self.drag_hit_area == DragHitArea::Silhouette;
        let changed = match self.world_renderer.set_attachment_panes(panes, &desktop_panes.rectangles) {
            Ok(changed) => changed,
            Err(error) => {
                eprintln!("Shared World attachment data unavailable: {error:#}");
                self.clip_pointer_region = true;
                self.silhouette = None;
                self.present_outputs(false, None, qh, None);
                return;
            }
        };
        if self.trace_anchor {
            self.world_renderer.set_attachment_anchor_trace(trace_anchor);
        }
        if changed {
            self.last_pane_change = Some(now);
        }
        let stable_pane = self.last_pane_change.is_none_or(|last_change| {
            now.duration_since(last_change) >= Duration::from_millis(18)
        });
        self.world_renderer.update_hit_capture(mask_enabled && stable_pane, now, changed);
        let update_started = Instant::now();
        self.world_renderer.app.update();
        let update_elapsed = update_started.elapsed();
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
        self.silhouette = mask_enabled
            .then(|| self.world_renderer.hit_mask())
            .flatten()
            .map(Silhouette::from_image);

        let revision = if attached_window_ids.is_empty() {
            None
        } else {
            window_snapshot.as_ref().and_then(|snapshot| snapshot.revision)
        };
        let submitted = self.present_outputs(!self.actors.is_empty(), revision, qh, early_frame);
        if let Some((submitted_at, acquire_elapsed)) = submitted
            && let Some(snapshot) = &window_snapshot
            && let Some(window_id) = attached_window_ids.first()
            && let Some(cursor) = &mut self.cursor
        {
            cursor.trace_window_submission(snapshot, window_id, submitted_at, update_elapsed, acquire_elapsed);
        }
    }
}

struct PresentationTrace {
    revision: u64,
    submitted_ns: Option<i128>,
}

impl Dispatch<WpPresentation, ()> for WorldState {
    fn event(
        state: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.presentation_clock = i32::try_from(clk_id).ok().map(ClockId::from_raw);
            eprintln!("Window follow presentation clock: clock_id={clk_id}");
        }
    }
}

impl Dispatch<WpPresentationFeedback, PresentationTrace> for WorldState {
    fn event(
        _: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        trace: &PresentationTrace,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let revision = trace.revision;
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi, tv_sec_lo, tv_nsec, refresh, seq_hi, seq_lo, flags,
            } => {
                let seconds = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                let sequence = (u64::from(seq_hi) << 32) | u64::from(seq_lo);
                let submit_to_present_us = trace.submitted_ns.map(|submitted_ns| {
                    (i128::from(seconds) * 1_000_000_000 + i128::from(tv_nsec) - submitted_ns) / 1_000
                });
                eprintln!(
                    "Window follow presented: revision={revision} time={seconds}.{tv_nsec:09} refresh_ns={refresh} sequence={sequence} submit_to_present_us={submit_to_present_us:?} flags={flags:?}"
                );
            }
            wp_presentation_feedback::Event::Discarded => {
                eprintln!("Window follow discarded: revision={revision}");
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(WorldState: ignore WpFractionalScaleManagerV1);
wayland_client::delegate_noop!(WorldState: ignore WpViewporter);
wayland_client::delegate_noop!(WorldState: ignore WpViewport);

impl Dispatch<WpFractionalScaleV1, wl_output::WlOutput> for WorldState {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        output: &wl_output::WlOutput,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && scale > 0
            && let Some(view) = state.views.iter_mut().find(|view| view.output == *output)
            && let Some(fractional) = &mut view.fractional
        {
            fractional.scale_120 = Some(scale);
            if view.configured && let Err(error) = view.configure() {
                eprintln!("Shared World fractional output scaling failed: {error:#}");
            }
        }
    }
}

impl CompositorHandler for WorldState {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, scale: i32) {
        if let Some(view) = self.views.iter_mut().find(|view| view.layer.wl_surface() == surface)
            && scale > 0 && view.scale != scale as u32
        {
            view.scale = scale as u32;
            if view.configured && let Err(error) = view.configure() {
                eprintln!("Shared World output scaling failed: {error:#}");
            }
        }
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}

    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(view) = self.views.iter_mut().find(|view| view.layer.wl_surface() == surface) {
            view.frame_ready = true;
            if self.compositor_paced && self.last_tick.elapsed() >= Duration::from_millis(4) {
                self.tick(qh);
            }
        }
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for WorldState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, connection: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let Some(info) = self.outputs.info(&output) else { return; };
        let surface = self.compositor.create_surface(qh);
        let layer = self.shell.create_layer_surface(qh, surface, Layer::Overlay, Some("dock"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        if let Ok(region) = Region::new(&self.compositor) {
            layer.wl_surface().set_input_region(Some(region.wl_region()));
        }
        let fractional = self.fractional.as_ref().map(|(manager, viewporter)| FractionalOutput {
            viewport: viewporter.get_viewport(layer.wl_surface(), qh, ()),
            subscription: manager.get_fractional_scale(layer.wl_surface(), qh, output.clone()),
            scale_120: None,
        });
        layer.commit();
        match Presenter::from_app(&self.world_renderer.app, connection.clone(), layer.clone()) {
            Ok(presenter) => self.views.push(WorldOutput {
                presenter, layer, output,
                origin: info.logical_position.unwrap_or(info.location),
                size: info.logical_size.map_or((0, 0), |(width, height)| (width.max(0) as u32, height.max(0) as u32)),
                scale: info.scale_factor.max(1) as u32,
                configured: false,
                frame_ready: true,
                fractional,
            }),
            Err(error) => eprintln!("Shared World could not open output {:?}: {error:#}", info.name),
        }
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if let Some(info) = self.outputs.info(&output)
            && let Some(view) = self.views.iter_mut().find(|view| view.output == output)
        {
            view.origin = info.logical_position.unwrap_or(info.location);
            self.update_desktop_extent();
        }
    }

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.views.retain(|view| view.output != output);
        self.update_desktop_extent();
    }
}

impl LayerShellHandler for WorldState {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.views.retain(|view| view.layer != *layer);
        self.update_desktop_extent();
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        if let Some(view) = self.views.iter_mut().find(|view| view.layer == *layer) {
            if configure.new_size.0 > 0 && configure.new_size.1 > 0 {
                view.size = configure.new_size;
            }
            if let Err(error) = view.configure() {
                eprintln!("Shared World output configuration failed: {error:#}");
            }
            self.update_desktop_extent();
        }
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
            let Some(view) = self.views.iter().find(|view| *view.layer.wl_surface() == ev.surface) else {
                continue;
            };
            let position = (
                ev.position.0 + f64::from(view.origin.0 - self.output_origin.0),
                ev.position.1 + f64::from(view.origin.1 - self.output_origin.1),
            );
            self.pointer_pos = Some(position);
            let (px, py) = (position.0 as f32, position.1 as f32);
            match ev.kind {
                PointerEventKind::Motion { .. } => {
                    let hit_ok = self.hits_pointer(px, py);
                    for a in &mut self.actors {
                        a.hovered = hit_ok && a.contains(px, py);
                    }
                    if let Some(drag) = &mut self.drag {
                        drag.target = (
                            (position.0 - drag.grab_offset.0) as f32,
                            (position.1 - drag.grab_offset.1) as f32,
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
                        if is_snap_button(button) {
                            if let Some(actor) = self.actors.iter_mut().find(|a| a.character.id == id)
                                && actor.character.taskbar_placement.take().is_some()
                            {
                                let _ = crate::app::management::set_taskbar_placement(&id, None);
                            }
                            self.drag = Some(DragState {
                                actor_id: id.clone(),
                                grab_offset: (
                                    position.0 - f64::from(pos.0),
                                    position.1 - f64::from(pos.1),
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
                        if is_snap_button(button) {
                            let pointer = (px + self.output_origin.0 as f32, py + self.output_origin.1 as f32);
                            let windows = self.cursor.as_ref().and_then(|cursor| cursor.windows()).map(|snapshot| snapshot.windows).unwrap_or_default();
                            if let Some(snap) = super::panels::snap_target(pointer, view.origin, &actor.placement(view.size), &windows)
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
    let fractional = globals.bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ()).ok()
        .zip(globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok());

    let mut event_loop: EventLoop<WorldState> = EventLoop::try_new()?;
    let loop_signal = event_loop.get_signal();

    let output_size = (1920, 1080);
    let world_renderer = SharedWorldRenderer::new(output_size, render_scale)?;
    let pacing = std::env::var("DESKTOP_COMPANION_EXPERIMENT_PACING").ok();
    let compositor_paced = matches!(pacing.as_deref(), Some("compositor" | "wake-compositor" | "coalesced-compositor"));
    let early_acquire = std::env::var_os("DESKTOP_COMPANION_EXPERIMENT_EARLY_ACQUIRE").is_some();
    let coalesced = matches!(pacing.as_deref(), Some("coalesced" | "coalesced-compositor"));
    let frame_queue = qh.clone();
    let clock = Dispatcher::new(Timer::from_duration(Duration::from_millis(16)), move |_, _, state: &mut WorldState| {
        let start = Instant::now();
        state.tick(&frame_queue);
        if state.exit {
            TimeoutAction::Drop
        } else {
            let interval = state.frame_interval();
            if std::env::var_os("DESKTOP_COMPANION_TRACE_WINDOW_FOLLOW").is_some()
                && state.reported_frame_interval != Some(interval)
            {
                eprintln!("Window follow frame interval: {:?}", interval);
                state.reported_frame_interval = Some(interval);
            }
            TimeoutAction::ToInstant((start + interval).max(Instant::now() + Duration::from_micros(500)))
        }
    });
    let frame_token = event_loop.handle().register_dispatcher(clock.clone())
        .map_err(|error| anyhow::anyhow!("registering frame clock: {error}"))?;
    let wake = if coalesced || matches!(pacing.as_deref(), Some("wake" | "wake-compositor")) {
        let (wake, source) = make_ping()?;
        let handle = qh.clone();
        let loop_handle = event_loop.handle();
        let clock_handle = loop_handle.clone();
        loop_handle.insert_source(source, move |_, _, state| {
            if coalesced {
                let earliest = (state.last_tick + Duration::from_millis(4)).max(Instant::now());
                let deadline = clock.as_source_ref().current_deadline();
                if deadline.is_none_or(|deadline| earliest < deadline) {
                    clock.as_source_mut().set_deadline(earliest);
                    if let Err(error) = clock_handle.update(&frame_token) {
                        eprintln!("Desktop-state wakeup failed: {error}");
                    }
                }
            } else if state.last_tick.elapsed() >= Duration::from_millis(4) {
                state.tick(&handle);
            }
        }).map_err(|error| anyhow::anyhow!("registering desktop-state wakeup: {error}"))?;
        Some(wake)
    } else {
        None
    };
    let cursor = Cursor::start(wake).ok();
    let presentation_trace = if std::env::var_os("DESKTOP_COMPANION_TRACE_WINDOW_FOLLOW").is_some() {
        match globals.bind::<WpPresentation, _, _>(&qh, 1..=1, ()) {
            Ok(presentation) => Some(presentation),
            Err(error) => {
                eprintln!("Window follow presentation feedback unavailable: {error}");
                None
            }
        }
    } else {
        None
    };

    let mut state = WorldState {
        store,
        registry: RegistryState::new(&globals),
        outputs,
        compositor,
        shm,
        seats,
        pointer: None,
        cursor,
        shell: layer_shell,
        fractional,
        views: Vec::new(),
        world_renderer,
        presentation_trace,
        last_feedback_revision: None,
        presentation_clock: None,
        trace_anchor: std::env::var_os("DESKTOP_COMPANION_TRACE_ANCHOR").is_some(),
        last_pane_change: None,
        actors: Vec::new(),
        output_size,
        output_origin: (0, 0),
        compositor_paced,
        early_acquire,
        reported_frame_interval: None,
        paused: false,
        pointer_pos: None,
        drag: None,
        drag_dance_pause: None,
        drag_hit_area,
        silhouette: None,
        clip_pointer_region: false,
        last_sync: Instant::now() - Duration::from_secs(1),
        last_tick: Instant::now(),
        exit: false,
        loop_signal,
    };
    state.sync_actors();

    WaylandSource::new(connection, event_queue)
        .insert(event_loop.handle())
        .map_err(|e| anyhow::anyhow!("inserting Wayland source: {e}"))?;

    while !state.exit {
        event_loop.dispatch(Some(Duration::from_millis(50)), &mut state)?;
    }
    Ok(())
}
