//! True Single-World (`WorldModel`) Wayland host: 1 Bevy App, 1 Camera, 1 native-res surface.

use super::{
    backdrop::BackdropSampler,
    behavior::{
        EmoteFrame, MotionInput, Placement, locomotion_from_settings, normalized_look_point,
        step_motion, sync_managed_playback,
    },
    cursor::Cursor,
    hit_area::{Rect, Silhouette},
    playlist::PlaybackLists,
    present::Presenter,
};
use crate::{
    app::{
        audio::AudioPlayer,
        clip::Clip,
        content::selection::Selection,
        management::{OVERLAY_PAUSED, RENDERER_STATUS, active_world, character_key},
        navigation::Walk,
        preferences::Store,
        rendering::{
            ActorLook, ActorPlayback, BackdropSample, HEIGHT, SharedWorldRenderer, WIDTH,
            WORLD_CAMERA_Z, WORLD_PIXELS_PER_UNIT, WorldActorHandle, avatar_frame_scale,
        },
    },
    management::{
        ActivePerformer, Behavior, CameraAspect, CameraDimensionMode, CameraProjection, Character,
        DragHitArea, EmoteCameraSettings, EnvironmentSettings, FormationPreset, LightingSettings,
        LightingTechnology, PlacementMode,
    },
};
use anyhow::{Context, Result};
use bevy::prelude::{Camera, GlobalTransform, Transform, Vec2, Vec3};
use calloop::{
    Dispatcher, EventLoop, LoopSignal,
    ping::make_ping,
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use nix::time::{ClockId, clock_gettime};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_output, wl_pointer, wl_seat, wl_surface},
    },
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
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            BTN_LEFT, BTN_MIDDLE, CursorIcon, PointerEvent, PointerEventKind, PointerHandler,
            ThemeSpec, ThemedPointer,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler},
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland_client::Dispatch;

struct WorldActor {
    diagnostic_occlusion: Option<super::diagnostics::AppliedOcclusion>,
    character: Character,
    handle: WorldActorHandle,
    lists: PlaybackLists,
    walk: Walk,
    drop_offset: f32,
    /// Top-left of the character's logical 480x560 * avatar_scale frame.
    position: (f32, f32),
    dance_offset_px: (f32, f32),
    base_z_depth: f32,
    effective_z: f32,
    /// Desktop position captured when entering preview or emote layout mode.
    pre_emote_pose: Option<(f32, f32)>,
    avatar_scale: f32,
    placed: bool,
    hovered: bool,
    emote_owns_input: bool,
    camera_hit_rect: Option<(f32, f32, f32, f32)>,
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
        (
            WIDTH as f32 * self.avatar_scale,
            HEIGHT as f32 * self.avatar_scale,
        )
    }

    fn rect(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.screen_size();
        (self.position.0, self.position.1, w, h)
    }

    fn interactive(&self) -> bool {
        !self.window_hidden && !self.emote_owns_input
    }

    fn pointer_rect(&self, emote_view: bool) -> Option<(f32, f32, f32, f32)> {
        if !self.interactive() {
            return None;
        }
        if emote_view {
            self.camera_hit_rect
        } else {
            Some(self.visual_rect())
        }
    }

    fn contains(&self, px: f32, py: f32, emote_view: bool) -> bool {
        self.pointer_rect(emote_view)
            .is_some_and(|(x, y, w, h)| px >= x && px <= x + w && py >= y && py <= y + h)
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
    start_y: f64,
    start_z: f32,
}

const Z_METERS_PER_PIXEL: f32 = 0.015;
const Z_DEPTH_LIMIT: f32 = 10.0;
const DESKTOP_STAGE_BOTTOM_INSET: f32 = 0.10;

fn uses_stage_placement(
    mode: PlacementMode,
    formation: FormationPreset,
    performers: &[ActivePerformer],
) -> bool {
    // Default layouts can have authored offsets. Also accept offsets in sessions
    // saved before the formation preset was added to the playback state.
    mode == PlacementMode::Automatic
        && (formation != FormationPreset::None
            || performers.iter().any(|p| {
                p.offset_x.abs() > 0.0001 || p.offset_y.abs() > 0.0001 || p.offset_z.abs() > 0.0001
            }))
}

fn canvas_depth_scale(projection: crate::management::CameraProjection, z: f32) -> f32 {
    match projection {
        crate::management::CameraProjection::Perspective => (WORLD_CAMERA_Z - z) / WORLD_CAMERA_Z,
        crate::management::CameraProjection::Orthographic => 1.0,
    }
}

fn placement_depth(desktop_z: f32, stage_z: Option<f32>) -> f32 {
    stage_z
        .unwrap_or(desktop_z)
        .clamp(-Z_DEPTH_LIMIT, Z_DEPTH_LIMIT)
}

fn circle_fit(performers: &[ActivePerformer], half_width_m: f32) -> f32 {
    let radius = performers
        .iter()
        .map(|p| p.offset_x.hypot(p.offset_z))
        .fold(0.0_f32, f32::max);
    if radius > 0.0 {
        (half_width_m.min(Z_DEPTH_LIMIT) / radius).min(1.0)
    } else {
        1.0
    }
}

/// Picks the actor under `(px, py)` preferring actual core-body hits over empty
/// transparent AABB margins. When multiple actors' core bodies overlap, the
/// frontmost Z plane wins (never array order).
fn resolve_hit_index(actors: &[WorldActor], px: f32, py: f32, emote_view: bool) -> Option<usize> {
    let mut best: Option<(usize, bool, f32, f32)> = None;
    for (i, a) in actors.iter().enumerate() {
        let Some((x, y, w, h)) = a.pointer_rect(emote_view) else {
            continue;
        };
        if px < x || px > x + w || py < y || py > y + h {
            continue;
        }
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        // Core body is roughly 44% of the full arm-span frame width.
        let dx_core = (px - cx) / (w * 0.22).max(1.0);
        let dy_core = (py - cy) / (h * 0.45).max(1.0);
        let in_core = dx_core.abs() <= 1.0 && dy_core.abs() <= 1.0;
        let dist2 = dx_core * dx_core + dy_core * dy_core;
        let z = a.effective_z;
        let better = match best {
            None => true,
            Some((_, best_in_core, best_z, best_dist2)) => {
                if in_core != best_in_core {
                    // Never let an empty outer margin steal a click on another character's torso.
                    in_core
                } else if (z - best_z).abs() > 0.05 {
                    z > best_z
                } else {
                    dist2 < best_dist2
                }
            }
        };
        if better {
            best = Some((i, in_core, z, dist2));
        }
    }
    best.map(|(idx, _, _, _)| idx)
}

fn is_snap_button(button: u32) -> bool {
    button == BTN_LEFT
}

fn is_depth_button(button: u32) -> bool {
    button == BTN_MIDDLE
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
        let scale_120 = self
            .fractional
            .as_ref()
            .and_then(|fractional| fractional.scale_120)
            .unwrap_or(self.scale.checked_mul(120)?);
        let scaled = |logical: u32| {
            u32::try_from((u64::from(logical) * u64::from(scale_120) + 60) / 120).ok()
        };
        Some((scaled(self.size.0)?, scaled(self.size.1)?))
    }

    fn configure(&mut self) -> Result<()> {
        let (width, height) = self
            .physical_size()
            .context("output buffer size overflow")?;
        if let Some(fractional) = &self.fractional
            && fractional.scale_120.is_some()
        {
            self.layer.wl_surface().set_buffer_scale(1);
            fractional
                .viewport
                .set_destination(self.size.0 as i32, self.size.1 as i32);
        } else {
            self.layer.wl_surface().set_buffer_scale(self.scale as i32);
        }
        self.presenter.configure(width, height)?;
        self.configured = true;
        self.frame_ready = true;
        Ok(())
    }

    fn input_region(
        &self,
        compositor: &CompositorState,
        origin: (i32, i32),
        input: &[Rect],
    ) -> Option<Region> {
        let dx = (self.origin.0 - origin.0) as f32;
        let dy = (self.origin.1 - origin.1) as f32;
        let region = Region::new(compositor).ok()?;
        for rect in input {
            let x = rect.x as f32 - dx;
            let y = rect.y as f32 - dy;
            if let Some(rect) = Rect::clipped(
                [x, y, x + rect.width as f32, y + rect.height as f32],
                self.size,
            ) {
                region.add(rect.x, rect.y, rect.width, rect.height);
            }
        }
        Some(region)
    }
}

/// Destination rectangle in normalized output coordinates. Crop extends past
/// the output edges; the same viewport maps the color image and its hit mask.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CameraFrameMapping {
    source_aspect: (u32, u32),
    viewport: [f32; 4],
}

impl CameraFrameMapping {
    fn new(source_aspect: (u32, u32), output: (u32, u32), mode: CameraDimensionMode) -> Self {
        let source_ratio = source_aspect.0 as f32 / source_aspect.1 as f32;
        let output_aspect = output.0.max(1) as f32 / output.1.max(1) as f32;
        let ratio = source_ratio / output_aspect;
        let (width, height) = match mode {
            CameraDimensionMode::Fit => (ratio.min(1.0), ratio.recip().min(1.0)),
            CameraDimensionMode::Stretch => (1.0, 1.0),
            CameraDimensionMode::Crop => (ratio.max(1.0), ratio.recip().max(1.0)),
        };
        Self {
            source_aspect,
            viewport: [(1.0 - width) * 0.5, (1.0 - height) * 0.5, width, height],
        }
    }

    fn viewport_pixels(self, extent: (u32, u32)) -> [f32; 4] {
        let [x, y, w, h] = self.viewport;
        let width = extent.0.max(1) as f32;
        let height = extent.1.max(1) as f32;
        [x * width, y * height, w * width, h * height]
    }

    fn render_extent(self, output_pixels: (u32, u32)) -> (u32, u32) {
        let (width, height) = self.source_aspect;
        let scale = (output_pixels.0.max(1) as f64 / width as f64)
            .max(output_pixels.1.max(1) as f64 / height as f64);
        (
            (width as f64 * scale).round().max(1.0) as u32,
            (height as f64 * scale).round().max(1.0) as u32,
        )
    }
}

struct EmoteCameraShot<'a> {
    session_id: Option<&'a str>,
    track: Arc<crate::app::emotes::VmdCameraTrack>,
    time: f64,
    settings: EmoteCameraSettings,
    performers: &'a [ActivePerformer],
    placement: PlacementMode,
    formation: FormationPreset,
}

struct WorldState {
    diagnostics: Option<super::diagnostics::Live>,
    diagnostic_controls: super::diagnostics_control::Controls,
    diagnostic_profile: Option<super::diagnostics_profile::Profile>,
    store: Store,
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    connection: Connection,
    xdg_shell: Option<XdgShell>,
    attached: Option<super::attach_surface::AttachedSurface>,
    attached_layer_cleared: bool,
    shm: Shm,
    seats: SeatState,
    pointer: Option<ThemedPointer>,
    cursor_icon: Option<CursorIcon>,
    cursor: Option<Cursor>,
    shell: LayerShell,
    fractional: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    views: Vec<WorldOutput>,
    world_renderer: SharedWorldRenderer,
    presentation_trace: Option<WpPresentation>,
    last_feedback_revision: Option<u64>,
    presentation_clock: Option<ClockId>,
    trace_anchor: bool,
    trace_window_follow: bool,
    last_pane_change: Option<Instant>,
    last_rendered_window: Option<(String, (f32, f32))>,
    actors: Vec<WorldActor>,
    output_size: (u32, u32),
    output_origin: (i32, i32),
    compositor_paced: bool,
    early_acquire: bool,
    reported_frame_interval: Option<Duration>,
    paused: bool,
    pointer_pos: Option<(f64, f64)>,
    drag: Option<DragState>,
    drag_hit_area: DragHitArea,
    silhouette: Option<Silhouette>,
    clip_pointer_region: bool,
    camera_frame: Option<CameraFrameMapping>,
    desktop_fov: Option<f32>,
    pointer_camera: Option<(Camera, GlobalTransform)>,
    last_sync: Instant,
    last_tick: Instant,
    exit: bool,
    loop_signal: LoopSignal,
}

impl WorldState {
    fn update_emote_camera(
        &mut self,
        shot: Option<EmoteCameraShot<'_>>,
        environment: EnvironmentSettings,
    ) {
        let Some(shot) = shot else {
            self.camera_frame = None;
            self.world_renderer
                .set_render_extent(self.output_size.0, self.output_size.1);
            self.world_renderer.reset_camera_pose(
                environment.camera_projection,
                self.output_size,
                self.desktop_fov,
            );
            return;
        };

        let settings = shot.settings;
        let mut outputs = self.views.iter().filter(|view| view.configured);
        let single_output = outputs.next().filter(|_| outputs.next().is_none());
        let source_aspect = settings.aspect_override.and_then(CameraAspect::extent);
        self.camera_frame = single_output.and(source_aspect).map(|aspect| {
            CameraFrameMapping::new(aspect, self.output_size, settings.dimension_mode)
        });
        let extent = self
            .camera_frame
            .map_or(self.output_size, |frame| frame.source_aspect);
        let render_extent = self.camera_frame.map_or(self.output_size, |frame| {
            let pixels = single_output
                .and_then(WorldOutput::physical_size)
                .unwrap_or(self.output_size);
            frame.render_extent(pixels)
        });
        self.world_renderer
            .set_render_extent(render_extent.0, render_extent.1);

        self.world_renderer.set_authored_emote_camera(
            shot.track.sample(shot.time),
            settings,
            extent,
        );
    }

    fn capture_diagnostics(&mut self, reply: super::diagnostics::CaptureReply) {
        if let Some(live) = &mut self.diagnostics {
            let target = self.world_renderer.diagnostics_target();
            live.request_capture(self.world_renderer.app.world_mut(), target, reply);
        }
    }

    fn inspect_diagnostics(
        &mut self,
        call: crate::diagnostics::Call,
        lease: Option<&str>,
    ) -> crate::diagnostics::Result<serde_json::Value> {
        let live = self.diagnostics.as_ref().ok_or_else(|| {
            crate::diagnostics::Fault::new(
                crate::diagnostics::Code::Unavailable,
                "Live diagnostics are disabled",
            )
        })?;
        if super::diagnostics::is_control(&call) {
            let sample = live.sample();
            let actors = &self.actors;
            let world = self.world_renderer.app.world_mut();
            return self.diagnostic_controls.perform(call, lease, sample, |id| {
                let actor = actors.iter().find(|actor| actor.character.id == id)?;
                world
                    .get_mut::<ActorPlayback>(actor.handle.root)
                    .map(|playback| playback.map_unchanged(|playback| &mut playback.0))
            });
        }
        use crate::diagnostics::{Call, Output, Rect, Space};
        if let Call::Errors(args) = call {
            return live.errors(args);
        }
        if matches!(call, Call::Performance(_)) {
            return live.performance();
        }
        if matches!(call, Call::Desktop(_)) {
            let outputs = self
                .views
                .iter()
                .filter_map(|view| {
                    let id = self.outputs.info(&view.output)?.name?;
                    let (width, height) = view.physical_size()?;
                    Some(Output {
                        id,
                        physical_size_px: [width, height],
                        scale: f64::from(width) / f64::from(view.size.0.max(1)),
                        logical_bounds: Rect {
                            space: Space::DesktopLogicalPx,
                            value: [
                                view.origin.0.into(),
                                view.origin.1.into(),
                                view.size.0.into(),
                                view.size.1.into(),
                            ],
                        },
                    })
                })
                .collect();
            return super::diagnostics::desktop(
                live,
                outputs,
                self.cursor.as_ref().and_then(|cursor| cursor.windows()),
            );
        }
        let world = self.world_renderer.app.world();
        let actors = self.actors.iter().filter_map(|actor| {
            let playback = world.get::<ActorPlayback>(actor.handle.root)?;
            let position = actor.placed.then_some([
                f64::from(actor.position.0) + f64::from(self.output_origin.0),
                f64::from(actor.position.1) + f64::from(self.output_origin.1),
            ]);
            let placement = actor.character.taskbar_placement.as_ref();
            let attachment_offset =
                super::diagnostics::attachment_offset(position, placement, self.cursor.as_ref());
            Some(super::diagnostics::Actor {
                id: &actor.character.id,
                name: &actor.character.identity.name,
                playback,
                world,
                position,
                visible: actor.placed && !actor.window_hidden,
                dragging: self
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.actor_id == actor.character.id),
                behavior: actor.last_behavior,
                paused: self.paused,
                placement,
                attachment_offset,
                support_state: actor.lists.support_state(playback),
                support_pose: actor.lists.support_pose(playback),
                stance: None,
                occlusion: actor.diagnostic_occlusion.as_ref(),
                cursor: self.cursor.as_ref(),
            })
        });
        super::diagnostics::inspect(live, call, actors)
    }

    fn frame_interval(&self) -> Duration {
        // The shared world serves every configured output, so schedule for the
        // fastest active output. The 16 ms fallback covers modes that Wayland
        // doesn't report. Keep the timer anchored to its start time below so
        // scene work does not accumulate onto every frame period.
        let fastest = self
            .views
            .iter()
            .filter(|view| view.configured)
            .filter_map(|view| self.outputs.info(&view.output))
            .flat_map(|info| {
                info.modes
                    .into_iter()
                    .filter(|mode| mode.current)
                    .map(|mode| mode.refresh_rate)
            })
            .filter(|refresh| *refresh > 0)
            .max();
        fastest
            .map_or(Duration::from_millis(16), |refresh_millihz| {
                Duration::from_nanos(1_000_000_000_000u64 / refresh_millihz as u64)
            })
            .max(Duration::from_millis(4))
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
        let shared = &character.settings.shared;
        let avatar_scale = avatar_frame_scale(
            shared.scale_mode,
            (shared.size as f32 / 100.0).clamp(0.25, 2.0),
            handle.vertical,
        );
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
        let base_z_depth = character.canvas_position.map_or_else(
            || crate::app::management::character_z_depth(store, &character.id),
            |position| position.z,
        );
        Ok(WorldActor {
            diagnostic_occlusion: None,
            character,
            handle,
            lists,
            walk: Walk::default(),
            drop_offset: 0.0,
            position: (0.0, 0.0),
            dance_offset_px: (0.0, 0.0),
            base_z_depth,
            effective_z: base_z_depth,
            pre_emote_pose: None,
            avatar_scale,
            placed: false,
            hovered: false,
            emote_owns_input: false,
            camera_hit_rect: None,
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
            if let Some(existing) = self
                .actors
                .iter_mut()
                .find(|a| a.character.id == char_cfg.id)
            {
                let model_changed = existing.character.identity.model != char_cfg.identity.model
                    || existing.character.identity.provider != char_cfg.identity.provider;
                let mapping_changed = existing.character.settings.rig.mapping_overrides
                    != char_cfg.settings.rig.mapping_overrides;
                let lighting_changed = existing.character.settings.shared.lighting_technology
                    != char_cfg.settings.shared.lighting_technology;
                if model_changed
                    || mapping_changed
                    || (lighting_changed
                        && !self.world_renderer.set_actor_lighting(
                            &existing.handle,
                            char_cfg.settings.shared.lighting_technology,
                        ))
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
                let sit = (new_shared.sit_playlist != old_shared.sit_playlist)
                    .then_some(&new_shared.sit_playlist);
                let lay = (new_shared.lay_playlist != old_shared.lay_playlist)
                    .then_some(&new_shared.lay_playlist);
                if idle.is_some() || walk.is_some() || sit.is_some() || lay.is_some() {
                    existing.lists.replace(idle, walk, sit, lay, &self.store);
                }
                let new_scale = avatar_frame_scale(
                    new_shared.scale_mode,
                    (new_shared.size as f32 / 100.0).clamp(0.25, 2.0),
                    existing.handle.vertical,
                );
                if (new_scale - existing.avatar_scale).abs() > f32::EPSILON {
                    existing.walk.rescale(
                        existing.avatar_scale,
                        new_scale,
                        existing.handle.vertical,
                        self.output_size.0 as f32,
                    );
                    existing.avatar_scale = new_scale;
                    if let Some(mut playback) = self
                        .world_renderer
                        .app
                        .world_mut()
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
                    if char_cfg.canvas_position != existing.character.canvas_position
                        && let Some(position) = char_cfg.canvas_position
                    {
                        existing.base_z_depth = position.z;
                    }
                    existing.last_pos_rev = char_cfg.position_revision;
                    if self
                        .drag
                        .as_ref()
                        .is_none_or(|drag| drag.actor_id != existing.character.id)
                    {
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
                        if self.store.get::<String>(&key).ok().flatten().as_deref()
                            != Some(&message)
                        {
                            eprintln!("{message}");
                            let _ = self.store.set(&key, &message);
                        }
                    }
                }
            }
        }
    }

    fn logical_camera_viewport(&self) -> [f32; 4] {
        self.camera_frame.map_or(
            [
                0.0,
                0.0,
                self.output_size.0.max(1) as f32,
                self.output_size.1.max(1) as f32,
            ],
            |frame| frame.viewport_pixels(self.output_size),
        )
    }

    fn pointer_at_actor_depth(&self, pos: (f64, f64), depth: f32) -> Option<(f64, f64)> {
        let Some((camera, transform)) = &self.pointer_camera else {
            return Some(pos);
        };
        let [x, y, width, height] = self.logical_camera_viewport();
        let ndc = Vec2::new(
            2.0 * (pos.0 as f32 - x) / width - 1.0,
            1.0 - 2.0 * (pos.1 as f32 - y) / height,
        );
        let origin = camera.ndc_to_world(transform, ndc.extend(1.0))?;
        let direction = camera.ndc_to_world(transform, ndc.extend(0.5))? - origin;
        if direction.z.abs() < f32::EPSILON {
            return None;
        }
        let distance = (depth - origin.z) / direction.z;
        if distance < 0.0 {
            return None;
        }
        let hit = origin + direction * distance;
        Some((
            f64::from(self.output_size.0 as f32 * 0.5 + hit.x * WORLD_PIXELS_PER_UNIT),
            f64::from(self.output_size.1 as f32 * 0.5 - hit.y * WORLD_PIXELS_PER_UNIT),
        ))
    }

    fn input_rects(&self) -> (Vec<Rect>, bool) {
        if self.paused {
            return (Vec::new(), true);
        }
        if self.drag.is_some() {
            return (
                vec![Rect {
                    x: 0,
                    y: 0,
                    width: self.output_size.0 as i32,
                    height: self.output_size.1 as i32,
                }],
                true,
            );
        }
        if !self.clip_pointer_region
            && (self.drag_hit_area == DragHitArea::Bounds || self.silhouette.is_none())
        {
            // actor.visual_rect() is in desktop coordinates, not overlay-local coordinates.
            return (
                self.actors
                    .iter()
                    .filter(|actor| actor.interactive())
                    .map(|actor| {
                        let (x, y, w, h) = actor.visual_rect();
                        Rect {
                            x: x.floor() as i32,
                            y: y.floor() as i32,
                            width: w.ceil() as i32,
                            height: h.ceil() as i32,
                        }
                    })
                    .collect(),
                false,
            );
        }
        // self.silhouette is captured from the overlay-local render target.
        (
            self.silhouette
                .as_ref()
                .map_or_else(Vec::new, |silhouette| {
                    let [x, y, width, height] = self.logical_camera_viewport();
                    silhouette.project((x, y), (width, height), self.output_size)
                }),
            true,
        )
    }

    fn present_window_move(&mut self, qh: &QueueHandle<Self>) -> bool {
        if self
            .attached
            .as_ref()
            .is_some_and(|a| a.active && a.presented && a.configured)
        {
            if let Some(live) = &mut self.diagnostics {
                let snap = self.cursor.as_ref().and_then(|cursor| cursor.windows());
                live.note_window_revision(snap.as_ref());
            }
            return true;
        }
        if self.paused || self.drag.is_some() || self.actors.is_empty() {
            return false;
        }
        let Some((window_id, (rendered_x, rendered_y))) = self.last_rendered_window.clone() else {
            return false;
        };
        if self.actors.iter().any(|actor| {
            !actor.window_hidden
                && actor
                    .character
                    .taskbar_placement
                    .as_ref()
                    .and_then(|snap| snap.window.as_deref())
                    != Some(window_id.as_str())
        }) {
            return false;
        }
        let Some(window_snapshot) = self.cursor.as_ref().and_then(|cursor| cursor.windows()) else {
            return false;
        };
        let windows = window_snapshot.windows.as_slice();
        let env = crate::app::management::environment(&self.store).unwrap_or_default();
        let always_on_top = env.always_on_top;
        self.world_renderer
            .set_projection(env.camera_projection, self.output_size);
        let desktop_panes = super::panels::WindowPanes::new(
            if always_on_top { &[] } else { windows },
            self.output_origin,
            (
                self.output_size.0.max(1) as f32,
                self.output_size.1.max(1) as f32,
            ),
        );
        if desktop_panes.rectangles.len() > 1 {
            // Other windows may occlude this actor; let the full scene update handle depth panes.
            return false;
        }
        let Some(actor) = self.actors.first() else {
            return false;
        };
        let Some(snap) = actor.character.taskbar_placement.as_ref() else {
            return false;
        };
        let placement = actor.placement(self.output_size);
        let Some((next_x, next_y)) =
            super::panels::resolve(snap, windows, self.output_origin, placement.width)
        else {
            return false;
        };
        let dx = next_x - rendered_x;
        let dy = next_y - rendered_y;
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let texture = self.world_renderer.source_view();
        if texture.is_none() {
            return false;
        }
        if let Some(live) = &mut self.diagnostics {
            live.note_window_revision(Some(&window_snapshot));
        }
        let mut submitted_at = None;
        let mut acquire_time = Duration::ZERO;
        let width = self.output_size.0 as f32;
        let height = self.output_size.1 as f32;
        let revision = window_snapshot.revision;
        for view in &mut self.views {
            if !view.configured || (self.compositor_paced && !view.frame_ready) {
                continue;
            }
            let crop = [
                (view.origin.0 - self.output_origin.0) as f32 / width,
                (view.origin.1 - self.output_origin.1) as f32 / height,
                view.size.0 as f32 / width,
                view.size.1 as f32 / height,
            ];
            let Some((physical_width, physical_height)) = view.physical_size() else {
                continue;
            };
            let scale_x = physical_width as f32 / view.size.0.max(1) as f32;
            let scale_y = physical_height as f32 / view.size.1.max(1) as f32;
            let viewport = [
                dx * scale_x,
                dy * scale_y,
                physical_width as f32,
                physical_height as f32,
            ];
            let surface = view.layer.wl_surface();
            let trace_revision = revision.filter(|revision| {
                self.last_feedback_revision != Some(*revision) && self.trace_window_follow
            });
            let result = view.presenter.draw_view_region_timed(
                texture.clone(),
                viewport,
                crop,
                true,
                &[],
                0.0,
                || {
                    submitted_at.get_or_insert_with(Instant::now);
                    let diagnostic_sample = self.diagnostics.as_ref().and_then(|live| {
                        live.pending_presentation(|| {
                            self.outputs.info(&view.output).and_then(|info| info.name)
                        })
                    });
                    if let Some(presentation) = &self.presentation_trace
                        && (trace_revision.is_some() || diagnostic_sample.is_some())
                    {
                        let submitted_ns = self.presentation_clock.and_then(|clock| {
                            let time = clock_gettime(clock).ok()?;
                            Some(
                                i128::from(time.tv_sec()) * 1_000_000_000
                                    + i128::from(time.tv_nsec()),
                            )
                        });
                        presentation.feedback(
                            surface,
                            qh,
                            PresentationTrace {
                                revision: trace_revision,
                                submitted_ns,
                                diagnostic_sample,
                            },
                        );
                        if trace_revision.is_some() {
                            self.last_feedback_revision = trace_revision;
                        }
                    }
                    if self.compositor_paced {
                        surface.frame(qh, surface.clone());
                        view.frame_ready = false;
                    }
                },
            );
            if matches!(&result, Ok((true, _)))
                && let Some(live) = &mut self.diagnostics
            {
                live.submitted();
            }
            if let Ok((_, elapsed)) = result {
                acquire_time = elapsed;
            }
        }
        if let Some(submitted_at) = submitted_at
            && let Some(cursor) = &mut self.cursor
        {
            cursor.trace_window_submission(
                &window_snapshot,
                &window_id,
                submitted_at,
                Duration::ZERO,
                acquire_time,
            );
        }
        true
    }

    fn present_outputs(
        &mut self,
        visible: bool,
        revision: Option<u64>,
        qh: &QueueHandle<Self>,
        mut early_frame: Option<(usize, Option<wgpu::SurfaceTexture>, Duration)>,
        overlay_origin: Option<(i32, i32)>,
    ) -> Option<(Instant, Duration)> {
        let (input, input_is_overlay_local) = self.input_rects();
        let texture = self.world_renderer.source_view();
        let mut submitted_at = None;
        let mut acquire_time = Duration::ZERO;
        if let Some(input_origin) = overlay_origin
            && self.views.len() == 1
            && let Some(attached) = &mut self.attached
            && attached.configured
        {
            let view = &mut self.views[0];
            if view.configured && (!self.compositor_paced || view.frame_ready) {
                let width = self.output_size.0 as f32;
                let height = self.output_size.1 as f32;
                let crop = [
                    (view.origin.0 - self.output_origin.0) as f32 / width,
                    (view.origin.1 - self.output_origin.1) as f32 / height,
                    view.size.0 as f32 / width,
                    view.size.1 as f32 / height,
                ];
                if let Some((physical_width, physical_height)) = view.physical_size() {
                    let viewport = [0.0, 0.0, physical_width as f32, physical_height as f32];
                    let region = view.input_region(
                        &self.compositor,
                        if input_is_overlay_local {
                            self.output_origin
                        } else {
                            input_origin
                        },
                        &input,
                    );
                    let target_surface = attached.surface().clone();
                    let trace_revision = revision.filter(|revision| {
                        self.last_feedback_revision != Some(*revision) && self.trace_window_follow
                    });
                    let callback = || {
                        submitted_at.get_or_insert_with(Instant::now);
                        let diagnostic_sample = self.diagnostics.as_ref().and_then(|live| {
                            live.pending_presentation(|| {
                                self.outputs.info(&view.output).and_then(|info| info.name)
                            })
                        });
                        if let Some(presentation) = &self.presentation_trace
                            && (trace_revision.is_some() || diagnostic_sample.is_some())
                        {
                            let submitted_ns = self.presentation_clock.and_then(|clock| {
                                let time = clock_gettime(clock).ok()?;
                                Some(
                                    i128::from(time.tv_sec()) * 1_000_000_000
                                        + i128::from(time.tv_nsec()),
                                )
                            });
                            presentation.feedback(
                                &target_surface,
                                qh,
                                PresentationTrace {
                                    revision: trace_revision,
                                    submitted_ns,
                                    diagnostic_sample,
                                },
                            );
                            if trace_revision.is_some() {
                                self.last_feedback_revision = trace_revision;
                            }
                        }
                        if let Some(region) = &region {
                            target_surface.set_input_region(Some(region.wl_region()));
                        }
                        if self.compositor_paced {
                            target_surface.frame(qh, target_surface.clone());
                            view.frame_ready = false;
                        }
                    };
                    let result = attached.presenter.draw_view_region_timed(
                        texture.clone(),
                        viewport,
                        crop,
                        visible,
                        &[],
                        0.0,
                        callback,
                    );
                    if matches!(&result, Ok((true, _))) {
                        attached.presented = true;
                        if let Some(live) = &mut self.diagnostics {
                            live.submitted();
                        }
                        if !self.attached_layer_cleared {
                            let _ = view.presenter.draw_view_region(
                                texture.clone(),
                                viewport,
                                crop,
                                false,
                                &[],
                                0.0,
                                || {
                                    if let Ok(empty) = Region::new(&self.compositor) {
                                        view.layer
                                            .wl_surface()
                                            .set_input_region(Some(empty.wl_region()));
                                    }
                                },
                            );
                            self.attached_layer_cleared = true;
                        }
                    }
                    if let Ok((_, elapsed)) = result {
                        acquire_time = elapsed;
                    }
                }
                return submitted_at.map(|at| (at, acquire_time));
            }
        }
        for (view_index, view) in self.views.iter_mut().enumerate() {
            if !view.configured || (self.compositor_paced && !view.frame_ready) {
                continue;
            }
            let width = self.output_size.0 as f32;
            let height = self.output_size.1 as f32;
            let mut crop = [
                (view.origin.0 - self.output_origin.0) as f32 / width,
                (view.origin.1 - self.output_origin.1) as f32 / height,
                view.size.0 as f32 / width,
                view.size.1 as f32 / height,
            ];
            let Some((physical_width, physical_height)) = view.physical_size() else {
                continue;
            };
            let viewport = if let Some(frame) = self.camera_frame {
                crop = [0.0, 0.0, 1.0, 1.0];
                frame.viewport_pixels((physical_width, physical_height))
            } else {
                [0.0, 0.0, physical_width as f32, physical_height as f32]
            };
            let region = view.input_region(&self.compositor, self.output_origin, &input);
            let surface = view.layer.wl_surface();
            let prepared = if early_frame
                .as_ref()
                .is_some_and(|(index, _, _)| *index == view_index)
            {
                early_frame.take()
            } else {
                None
            };
            let was_prepared = prepared.is_some();
            if let Some((_, _, elapsed)) = &prepared {
                acquire_time = *elapsed;
            }
            let trace_revision = revision.filter(|revision| {
                self.last_feedback_revision != Some(*revision) && self.trace_window_follow
            });
            let callback = || {
                submitted_at.get_or_insert_with(Instant::now);
                let diagnostic_sample = self.diagnostics.as_ref().and_then(|live| {
                    live.pending_presentation(|| {
                        self.outputs.info(&view.output).and_then(|info| info.name)
                    })
                });
                if let Some(presentation) = &self.presentation_trace
                    && (trace_revision.is_some() || diagnostic_sample.is_some())
                {
                    let submitted_ns = self.presentation_clock.and_then(|clock| {
                        let time = clock_gettime(clock).ok()?;
                        Some(i128::from(time.tv_sec()) * 1_000_000_000 + i128::from(time.tv_nsec()))
                    });
                    presentation.feedback(
                        surface,
                        qh,
                        PresentationTrace {
                            revision: trace_revision,
                            submitted_ns,
                            diagnostic_sample,
                        },
                    );
                    if trace_revision.is_some() {
                        self.last_feedback_revision = trace_revision;
                    }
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
                view.presenter
                    .draw_view_region_acquired(
                        texture.clone(),
                        viewport,
                        crop,
                        visible,
                        &[],
                        0.0,
                        frame,
                        callback,
                    )
                    .map(|drawn| (drawn, Duration::ZERO))
            } else {
                view.presenter.draw_view_region_timed(
                    texture.clone(),
                    viewport,
                    crop,
                    visible,
                    &[],
                    0.0,
                    callback,
                )
            };
            if matches!(&result, Ok((true, _)))
                && let Some(live) = &mut self.diagnostics
            {
                live.submitted();
            }
            match result {
                Ok((_, elapsed)) if !was_prepared => acquire_time = elapsed,
                Err(error) => {
                    if let Some(live) = &mut self.diagnostics {
                        live.error("presenter", "submissionFailed", error.to_string());
                    }
                    eprintln!("Shared World presentation failed: {error:#}");
                }
                _ => {}
            }
        }
        submitted_at.map(|at| (at, acquire_time))
    }

    fn update_desktop_extent(&mut self) {
        let mut configured = self.views.iter().filter(|view| view.configured);
        let Some(first) = configured.next() else {
            return;
        };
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
            actor
                .walk
                .reposition(actor.walk.x + dx / new.ppm, left, right);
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
        if self.camera_frame.is_none() {
            self.world_renderer.set_render_extent(size.0, size.1);
        }
    }

    fn hits_pointer(&self, desktop_pos: (f32, f32), surface_pos: (f32, f32)) -> bool {
        if self.paused {
            return false;
        }
        if !self.clip_pointer_region
            && (self.drag_hit_area == DragHitArea::Bounds
                || self.actors.iter().any(|actor| actor.window_hidden))
        {
            return self
                .actors
                .iter()
                .any(|a| a.contains(desktop_pos.0, desktop_pos.1, false));
        }
        if let Some(sil) = &self.silhouette {
            let [x, y, width, height] = self.logical_camera_viewport();
            let nx = (surface_pos.0 - x) / width;
            let ny = (surface_pos.1 - y) / height;
            if (0.0..1.0).contains(&nx)
                && (0.0..1.0).contains(&ny)
                && sil.contains_normalized(nx, ny)
            {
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
        if !self
            .views
            .iter()
            .any(|view| view.configured && (!self.compositor_paced || view.frame_ready))
        {
            return;
        }

        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.001, 0.05);
        self.last_tick = now;

        let (out_w, out_h) = (
            self.output_size.0.max(1) as f32,
            self.output_size.1.max(1) as f32,
        );

        if self.paused {
            self.present_outputs(false, None, qh, None, None);
            return;
        }

        let active_sessions = crate::app::emotes::load_sessions(&self.store).unwrap_or_default();
        let active_preview = if active_sessions.is_empty() {
            crate::app::emotes::load_preview(&self.store).ok().flatten()
        } else {
            None
        };
        let mut input_changed = false;
        for actor in &mut self.actors {
            let id = &actor.character.id;
            let owned = crate::app::emotes::session_for_character(&active_sessions, id).is_some()
                || active_preview.as_ref().is_some_and(|preview| {
                    crate::app::emotes::preview_for_character(preview, id).is_some()
                });
            if owned != actor.emote_owns_input {
                actor.emote_owns_input = owned;
                input_changed = true;
                if owned {
                    actor.hovered = false;
                    if self.drag.as_ref().is_some_and(|drag| drag.actor_id == *id) {
                        if let Some(drag) =
                            self.drag.take().filter(|drag| is_depth_button(drag.button))
                        {
                            actor.base_z_depth = drag.start_z;
                        }
                    }
                }
            }
        }
        // Background-preload the previewed emote's motions into playlist.rs's warm cache
        // so pressing Play starts instantly without stalling on disk/VMD parsing.
        if let Some(preview) = active_preview.as_ref() {
            static LAST_PRELOADED_EMOTE: std::sync::OnceLock<std::sync::Mutex<String>> =
                std::sync::OnceLock::new();
            let last = LAST_PRELOADED_EMOTE.get_or_init(|| std::sync::Mutex::new(String::new()));
            let should_preload = last.lock().ok().is_some_and(|mut g| {
                if *g != preview.emote_id {
                    *g = preview.emote_id.clone();
                    true
                } else {
                    false
                }
            });
            if should_preload {
                let emote_id = preview.emote_id.clone();
                if let Ok(lib) = crate::app::emotes::load_library(&self.store)
                    && let Some(emote) = lib.emotes.into_iter().find(|e| e.id == emote_id)
                {
                    let mut paths = std::collections::BTreeSet::new();
                    if let Some(p) = emote.shared_motion_path.filter(|p| !p.is_empty()) {
                        paths.insert(p);
                    }
                    for slot in emote.slots {
                        if let Some(p) = slot.motion_path.filter(|p| !p.is_empty()) {
                            paths.insert(p);
                        }
                    }
                    if let Some(cam_path) = emote.camera_motion_path.filter(|p| !p.is_empty()) {
                        std::thread::spawn(move || {
                            let _ = crate::app::emotes::load_camera_track_cached(&cam_path);
                        });
                    }
                    if !paths.is_empty() {
                        std::thread::spawn(move || {
                            if let Ok(store) = crate::app::preferences::Store::user() {
                                for p in paths {
                                    super::playlist::preload_dance_clip(&p, &store);
                                }
                            }
                        });
                    }
                }
            }
        }

        let early_started = Instant::now();
        let early_frame = if self.early_acquire {
            self.views
                .iter()
                .enumerate()
                .find(|(_, view)| view.configured && (!self.compositor_paced || view.frame_ready))
                .map(|(index, view)| (index, view.presenter.acquire_frame()))
        } else {
            None
        };
        let early_frame = early_frame.and_then(|(index, result)| match result {
            Ok(frame) => Some((index, frame, early_started.elapsed())),
            Err(error) => {
                eprintln!("Early desktop frame acquisition failed: {error:#}");
                None
            }
        });
        let window_snapshot = self.cursor.as_ref().and_then(|cursor| cursor.windows());
        let windows = window_snapshot
            .as_ref()
            .map_or(&[][..], |snapshot| snapshot.windows.as_slice());
        let env = crate::app::management::environment(&self.store).unwrap_or_default();
        let always_on_top = env.always_on_top;
        if let Some(cursor) = &mut self.cursor {
            let _ = cursor.set_always_on_top(always_on_top);
        }
        use crate::app::emotes::{
            compute_session_time, load_camera_track_cached, monotonic_now_ms,
        };
        let camera_clock = monotonic_now_ms();
        let session_samples: std::collections::HashMap<_, _> = active_sessions
            .iter()
            .map(|session| {
                (
                    session.session_id.as_str(),
                    compute_session_time(session, camera_clock),
                )
            })
            .collect();
        let live_camera = active_sessions
            .iter()
            .filter(|session| {
                session.camera_enabled && !session.preview_only && !session.character_id.is_empty()
            })
            .find_map(|session| {
                let path = session
                    .camera_motion_path
                    .as_deref()
                    .filter(|path| !path.is_empty())?;
                let playback = session_samples[session.session_id.as_str()];
                if playback.finished_return_idle {
                    return None;
                }
                Some(EmoteCameraShot {
                    session_id: Some(&session.session_id),
                    track: load_camera_track_cached(path)?,
                    time: playback.position_seconds,
                    settings: session.camera_settings.unwrap_or_else(|| {
                        EmoteCameraSettings::from_legacy(
                            session.camera_framing,
                            session.camera_fov_deg,
                            session.camera_scale,
                        )
                    }),
                    performers: &session.performers,
                    placement: session.placement_mode,
                    formation: session.formation,
                })
            });
        let preview_emote = if live_camera.is_none()
            && let Some(preview) = active_preview
                .as_ref()
                .filter(|preview| preview.formation == FormationPreset::None)
        {
            crate::app::emotes::load_library(&self.store)
                .ok()
                .and_then(|library| {
                    library
                        .emotes
                        .into_iter()
                        .find(|emote| emote.id == preview.emote_id && emote.camera_enabled)
                })
        } else {
            None
        };
        let emote_camera = live_camera.or_else(|| {
            let (emote, preview) = preview_emote.as_ref().zip(active_preview.as_ref())?;
            let path = emote
                .camera_motion_path
                .as_deref()
                .filter(|path| !path.is_empty())?;
            Some(EmoteCameraShot {
                session_id: None,
                track: load_camera_track_cached(path)?,
                time: 0.0,
                settings: emote.camera_settings.unwrap_or_default(),
                performers: &preview.performers,
                placement: preview.placement_mode,
                formation: preview.formation,
            })
        });
        let emote_camera_active = emote_camera.is_some();
        let previous_desktop_fov = self.desktop_fov;
        self.desktop_fov =
            if emote_camera_active || env.camera_projection != CameraProjection::Perspective {
                None
            } else {
                active_sessions
                    .iter()
                    .find(|session| {
                        !session.preview_only
                            && !session_samples[session.session_id.as_str()].finished_return_idle
                    })
                    .and_then(|session| {
                        session
                            .camera_settings
                            .unwrap_or_else(|| {
                                EmoteCameraSettings::from_legacy(
                                    session.camera_framing,
                                    session.camera_fov_deg,
                                    session.camera_scale,
                                )
                            })
                            .fov_deg
                    })
                    .and_then(|value| crate::app::rendering::valid_fov(Some(value)))
            };
        let projected_input = emote_camera_active || self.desktop_fov.is_some();
        let camera_owner = emote_camera.as_ref().and_then(|shot| shot.session_id);
        let emote_frames: std::collections::HashMap<_, _> = active_sessions
            .iter()
            .map(|dance| {
                (
                    dance.session_id.as_str(),
                    EmoteFrame::new(
                        dance,
                        session_samples[dance.session_id.as_str()],
                        camera_owner == Some(dance.session_id.as_str()),
                    ),
                )
            })
            .collect();

        let desktop_layouts: std::collections::HashMap<_, _> = active_sessions
            .iter()
            .filter(|dance| {
                dance.placement_mode == PlacementMode::Automatic
                    && dance.formation == FormationPreset::None
                    && camera_owner != Some(dance.session_id.as_str())
                    && !session_samples[dance.session_id.as_str()].finished_return_idle
            })
            .map(|dance| {
                let offsets = crate::app::root_motion::desktop_formation(&dance.performers);
                let initial_half_span = offsets
                    .iter()
                    .map(|offset| offset.x.abs())
                    .fold(0.0_f32, f32::max);
                let motion_half_span = emote_frames[dance.session_id.as_str()].desktop_half_span();
                let half_span = initial_half_span.max(motion_half_span);
                let half_width = out_w * 0.43 / WORLD_PIXELS_PER_UNIT;
                let scale = if half_span > half_width {
                    half_width / half_span
                } else {
                    1.0
                };
                (dance.session_id.as_str(), (offsets, scale))
            })
            .collect();

        let cursor_point = self.cursor.as_ref().and_then(|c| c.point());
        let single_attached_win = if !projected_input
            && desktop_layouts.is_empty()
            && self.views.len() == 1
            && self.drag.is_none()
            && !self.actors.is_empty()
        {
            let mut found: Option<String> = None;
            let mut ok = true;
            for actor in &self.actors {
                if actor.window_hidden {
                    continue;
                }
                match actor
                    .character
                    .taskbar_placement
                    .as_ref()
                    .and_then(|s| s.window.as_deref())
                {
                    Some(id) if found.as_deref().is_none_or(|prev| prev == id) => {
                        found = Some(id.to_owned())
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                found.and_then(|id| {
                    windows
                        .iter()
                        .find(|w| w.id == id && w.visible)
                        .map(|w| (id, (w.x, w.y)))
                })
            } else {
                None
            }
        } else {
            None
        };
        if single_attached_win.is_some()
            && self.attached.is_none()
            && self.xdg_shell.is_some()
            && self.views.len() == 1
        {
            let view = &self.views[0];
            if view.configured {
                let app_id = format!("desktop-companion-attached-{}", std::process::id());
                if let Some(xdg_shell) = &self.xdg_shell {
                    match super::attach_surface::AttachedSurface::create(
                        &self.world_renderer.app,
                        self.connection.clone(),
                        &self.compositor,
                        xdg_shell,
                        qh,
                        app_id,
                        view.size,
                        view.scale.max(1),
                    ) {
                        Ok(surface) => self.attached = Some(surface),
                        Err(error) => {
                            eprintln!("Shared World attached XDG overlay unavailable: {error:#}")
                        }
                    }
                }
            }
        }
        let mut use_attached = false;
        let (overlay_delta, pane_origin) = if let (Some((win_id, win_origin)), Some(attached)) =
            (&single_attached_win, &mut self.attached)
            && attached.configured
        {
            let anchor = attached.sync_attachment(
                self.cursor.as_mut(),
                win_id,
                *win_origin,
                self.output_origin,
            );
            let acked = self
                .cursor
                .as_ref()
                .map_or(0, |c| c.attached_ack(&attached.app_id));
            if attached.is_positioned(acked) {
                use_attached = true;
                let dx = win_origin.0 - anchor.0;
                let dy = win_origin.1 - anchor.1;
                (
                    (dx, dy),
                    (
                        self.output_origin.0 + dx.round() as i32,
                        self.output_origin.1 + dy.round() as i32,
                    ),
                )
            } else {
                // Map a transparent frame so KWin adds the toplevel to windowList() and can ack placement.
                attached.ensure_mapped(&self.compositor, self.world_renderer.source_view());
                self.attached_layer_cleared = false;
                ((0.0, 0.0), self.output_origin)
            }
        } else {
            if let Some(attached) = &mut self.attached {
                if attached.active || attached.presented {
                    attached.detach(
                        self.cursor.as_mut(),
                        &self.compositor,
                        self.world_renderer.source_view(),
                    );
                }
            }
            self.attached_layer_cleared = false;
            ((0.0, 0.0), self.output_origin)
        };
        let mut scene_lighting: Option<(LightingSettings, Option<BackdropSample>)> = None;
        let mut pending_looks: Vec<(usize, Option<[f32; 2]>, (f32, f32), f32)> = Vec::new();
        let mut panes = Vec::with_capacity(self.actors.len());
        let desktop_panes = super::panels::WindowPanes::new(
            if always_on_top { &[] } else { windows },
            pane_origin,
            (out_w, out_h),
        );
        let mut attached_window_ids = Vec::new();
        let mut rendered_window: Option<(String, (f32, f32))> = None;
        let mut trace_anchor = None;
        let hover_target = self.pointer_pos.and_then(|(x, y)| {
            let px = x as f32 + self.output_origin.0 as f32;
            let py = y as f32 + self.output_origin.1 as f32;
            self.views
                .iter()
                .find(|view| {
                    let (left, top) = (view.origin.0 as f32, view.origin.1 as f32);
                    view.configured
                        && (left..left + view.size.0 as f32).contains(&px)
                        && (top..top + view.size.1 as f32).contains(&py)
                })
                .map(|view| ((px, py), view))
        });

        // Compute a single fit for each Circle, using the widest participant's
        // margin. Formation offsets already include the group scale.
        let fit_circle = |performers: &[ActivePerformer]| {
            let width = self
                .actors
                .iter()
                .filter(|actor| {
                    performers
                        .iter()
                        .any(|p| p.character_id == actor.character.id)
                })
                .map(|actor| actor.screen_size().0)
                .fold(0.0_f32, f32::max);
            circle_fit(
                performers,
                (out_w * 0.5 - width * 0.30).max(0.0) / WORLD_PIXELS_PER_UNIT,
            )
        };
        let circle_fits = active_sessions
            .iter()
            .filter(|session| {
                session.formation == FormationPreset::Circle
                    && session.placement_mode == PlacementMode::Automatic
            })
            .map(|session| (session.session_id.as_str(), fit_circle(&session.performers)))
            .collect::<std::collections::HashMap<_, _>>();
        let preview_circle_fit = active_preview
            .as_ref()
            .filter(|preview| {
                preview.formation == FormationPreset::Circle
                    && preview.placement_mode == PlacementMode::Automatic
            })
            .map(|preview| fit_circle(&preview.performers));

        for (idx, actor) in self.actors.iter_mut().enumerate() {
            let is_dragging = self
                .drag
                .as_ref()
                .is_some_and(|d| d.actor_id == actor.character.id);
            let stage = emote_camera
                .as_ref()
                .filter(|shot| !is_dragging && shot.placement == PlacementMode::Automatic)
                .and_then(|shot| {
                    let (index, performer) = shot
                        .performers
                        .iter()
                        .enumerate()
                        .find(|(_, performer)| performer.character_id == actor.character.id)?;
                    Some((shot, index, performer))
                });
            let on_camera_stage = stage.is_some();
            let participating_dance =
                crate::app::emotes::session_for_character(&active_sessions, &actor.character.id);
            let emote_frame =
                participating_dance.and_then(|dance| emote_frames.get(dance.session_id.as_str()));
            let desktop_stage = participating_dance.and_then(|dance| {
                let (offsets, scale) = desktop_layouts.get(dance.session_id.as_str())?;
                let index = dance
                    .performers
                    .iter()
                    .position(|p| p.character_id == actor.character.id)?;
                Some((offsets[index], *scale))
            });
            let stage_placed = on_camera_stage || desktop_stage.is_some();
            let placement = actor.placement(self.output_size);
            let width = placement.width;
            let height = placement.height;
            let ppm = placement.ppm;
            let floor = placement.floor;
            let bounds = placement.wander_bounds(&actor.character.settings, self.output_origin);
            let needs_placement = !actor.placed;

            let hover_snap = self
                .drag
                .as_ref()
                .filter(|drag| drag.actor_id == actor.character.id && is_snap_button(drag.button))
                .zip(hover_target)
                .and_then(|(_, (pointer, view))| {
                    super::panels::snap_target(
                        pointer,
                        view.origin,
                        &actor.placement(view.size),
                        windows,
                    )
                });
            let saved_snap = actor.character.taskbar_placement.clone();
            let snap = if stage_placed {
                None
            } else {
                hover_snap.as_ref().or(saved_snap.as_ref())
            };
            if let Some(window_id) = snap.and_then(|snap| snap.window.as_deref()) {
                attached_window_ids.push(window_id.to_owned());
            }
            let support = snap
                .and_then(|snap| super::panels::resolve(snap, windows, self.output_origin, width));
            actor.window_hidden = snap
                .and_then(|snap| snap.surface_id())
                .and_then(|id| windows.iter().find(|window| window.id == id))
                .map_or_else(
                    || snap.is_some_and(|snap| snap.panel.is_some()),
                    |window| !window.visible,
                );
            let support_edge =
                snap.is_some_and(|snap| snap.support_edge && !super::panels::is_floor(snap));
            let snap_kind = support
                .and(snap)
                .filter(|snap| !super::panels::is_floor(snap))
                .map(|snap| snap.window.clone());
            if !stage_placed
                && saved_snap
                    .as_ref()
                    .is_some_and(|snap| snap.window.is_some())
                && support.is_none()
                && window_snapshot.is_some()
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
                if let Some(position) = actor.character.canvas_position {
                    let projection_scale =
                        canvas_depth_scale(env.camera_projection, actor.base_z_depth);
                    let x = out_w * 0.5
                        + (position.x - self.output_origin.0 as f32 - out_w * 0.5)
                            * projection_scale;
                    let y = out_h * 0.5
                        + (position.y - self.output_origin.1 as f32 - out_h * 0.5)
                            * projection_scale;
                    actor.drop_offset = placement.put(
                        &mut actor.walk,
                        (
                            x.clamp(0.0, out_w) - width * 0.5,
                            y.clamp(0.0, out_h) - (out_h - floor),
                        ),
                    );
                }
                actor.placed = true;
            }

            if is_dragging && let Some(drag) = &self.drag {
                actor.walk.yaw *= (-10.0 * dt).exp();
                actor.drop_offset = placement.put(&mut actor.walk, drag.target);
            }

            let dancing = participating_dance.is_some();

            let settings = &actor.character.settings;
            let shared = &settings.shared;
            let snapped = support.is_some();
            let locomotion = (!snapped)
                .then(|| locomotion_from_settings(settings))
                .flatten();
            if let Some(behavior) = locomotion.clone() {
                let _ = actor.walk.configure_behavior(behavior);
            }
            let root = actor.handle.root;
            let world_scale = if on_camera_stage {
                1.0
            } else {
                actor.world_scale(self.output_size)
            };

            let drag_settled = {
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

                playback.ragdoll.sample_pointer(
                    self.drag
                        .as_ref()
                        .filter(|drag| {
                            drag.actor_id == actor.character.id && is_snap_button(drag.button)
                        })
                        .map(|drag| drag.target),
                    dt,
                );
                playback.foot_ik = shared.foot_ik;
                playback.seconds += dt;

                let input = MotionInput {
                    dt,
                    animated: !snapped,
                    dragging: is_dragging,
                    drag_gravity: if snapped || stage_placed || actor.pre_emote_pose.is_some() {
                        0.0
                    } else {
                        shared.drag_gravity as f32
                    },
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
                    emote_frame,
                    WORLD_PIXELS_PER_UNIT,
                    needs_placement || is_dragging,
                    dt,
                    actor.walk.walking(),
                    motion.traveling && actor.walk.blend > 0.0,
                    snap_kind.as_ref().map(|id| id.as_deref()),
                    is_dragging,
                );
                playback.vmd_stage_travel = if stage.is_some_and(|(_, _, performer)| {
                    crate::app::emotes::is_vmd_path(std::path::Path::new(&performer.motion_path))
                }) {
                    Some(1.0)
                } else if participating_dance.is_some_and(|dance| {
                    dance.performers.iter().any(|performer| {
                        performer.character_id == actor.character.id
                            && crate::app::emotes::is_vmd_path(std::path::Path::new(
                                &performer.motion_path,
                            ))
                    })
                }) {
                    desktop_stage.map(|(_, scale)| scale / world_scale.max(0.0001))
                } else {
                    None
                };
                motion.drag_settled
            };

            // The sampled skeleton carries dance translation. Keep the actor
            // anchored at its desktop position through animation and rendering.
            if let Some((x, y)) = support {
                let seat_height = self
                    .world_renderer
                    .app
                    .world()
                    .get::<ActorPlayback>(root)
                    .and_then(|playback| playback.seat_height);
                let seat = if support_edge {
                    placement.support_offset(seat_height, WORLD_PIXELS_PER_UNIT)
                } else {
                    0.0
                };
                let (left, right) = placement.horizontal_limits();
                actor.walk.reposition(x / ppm, left, right);
                actor.drop_offset = if snap.is_some_and(super::panels::is_floor) {
                    0.0
                } else {
                    y - seat - floor
                };
                if let Some(window_id) = snap.and_then(|snap| snap.window.as_deref()) {
                    rendered_window = Some((window_id.to_owned(), (x, y)));
                }
            }
            actor.position = (actor.walk.x * ppm, floor + actor.drop_offset);
            if self.trace_anchor
                && trace_anchor.is_none()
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
                actor
                    .backdrop
                    .sample(&shared.lighting_settings.backdrop, norm_x, norm_y)
            };
            if idx == 0
                && (actor.last_lighting_settings.as_ref() != Some(&shared.lighting_settings)
                    || actor.last_backdrop_sample != sample)
            {
                scene_lighting = Some((shared.lighting_settings.clone(), sample));
                actor.last_lighting_settings = Some(shared.lighting_settings.clone());
                actor.last_backdrop_sample = sample;
            }

            // Update Transform of CharacterRoot in the shared orthographic/perspective world.
            let (mut ax, mut ay, aw, ah) = actor.rect();
            let mut actor_z = placement_depth(actor.base_z_depth, None) + idx as f32 * 0.001;
            let mut actor_yaw_rad = 0.0_f32;
            let layout_source = if let Some(dance) = participating_dance {
                Some((
                    dance.placement_mode,
                    dance.formation,
                    dance.performers.as_slice(),
                    circle_fits.get(dance.session_id.as_str()).copied(),
                ))
            } else {
                active_preview.as_ref().map(|preview| {
                    (
                        preview.placement_mode,
                        preview.formation,
                        preview.performers.as_slice(),
                        preview_circle_fit,
                    )
                })
            };
            let mut in_layout_mode = stage_placed;
            if let Some((offset, scale)) = desktop_stage {
                ax = out_w * 0.5 + offset.x * scale * WORLD_PIXELS_PER_UNIT - aw * 0.5;
                // Positive stage depth brings feet closer to the camera and
                // toward the screen edge. Leave room on the fixed desktop floor.
                ay = floor - out_h * DESKTOP_STAGE_BOTTOM_INSET;
                actor_z = offset.z * scale;
                actor.position = (ax, ay);
                if let Some(perf) = participating_dance.and_then(|dance| {
                    dance
                        .performers
                        .iter()
                        .find(|p| p.character_id == actor.character.id)
                }) {
                    actor_yaw_rad = perf.yaw_degrees.to_radians();
                }
            }
            if !in_layout_mode
                && let Some((placement_mode, formation, performers, circle_fit)) = layout_source
                && let Some(perf) = performers
                    .iter()
                    .find(|p| p.character_id == actor.character.id)
            {
                actor_yaw_rad = perf.yaw_degrees.to_radians();
                if !is_dragging && uses_stage_placement(placement_mode, formation, performers) {
                    in_layout_mode = true;
                    let (_, orig_y) = *actor.pre_emote_pose.get_or_insert((ax, ay));
                    // Formation offsets already have their own spacing. Keep the
                    // prior layout calibration when changing model framing.
                    let legacy_world_scale = HEIGHT as f32 * (shared.size as f32 / 100.0)
                        / (actor.handle.vertical * WORLD_PIXELS_PER_UNIT);
                    let px_scale = legacy_world_scale.max(0.35) * WORLD_PIXELS_PER_UNIT;
                    let (offset_x_px, stage_z) = if let Some(fit) = circle_fit {
                        (
                            perf.offset_x * WORLD_PIXELS_PER_UNIT * fit,
                            perf.offset_z * fit,
                        )
                    } else {
                        let half_w = (out_w * 0.5 - aw * 0.30).max(0.0);
                        let max_abs_x = performers
                            .iter()
                            .map(|p| (p.offset_x * px_scale).abs())
                            .fold(0.0_f32, f32::max);
                        let fit = if max_abs_x > half_w && max_abs_x > 1.0 {
                            half_w / max_abs_x
                        } else {
                            1.0
                        };
                        (perf.offset_x * px_scale * fit, perf.offset_z)
                    };
                    let target_ax = out_w * 0.5 + offset_x_px - aw * 0.5;
                    let min_cy = (ah * 0.5).min(out_h * 0.5);
                    let max_cy = (out_h - ah * 0.25).max(min_cy);
                    let target_ay = (orig_y + ah * 0.5 - perf.offset_y * px_scale)
                        .clamp(min_cy, max_cy)
                        - ah * 0.5;
                    // The stage owns Z while the performer has a slot. The saved
                    // desktop depth is only used when returning to the desktop.
                    let target_z = placement_depth(actor.base_z_depth, Some(stage_z));
                    let alpha = if participating_dance.is_some() {
                        1.0
                    } else {
                        1.0 - (-12.0 * dt).exp()
                    };
                    ax += (target_ax - ax) * alpha;
                    ay += (target_ay - ay) * alpha;
                    actor_z = actor.effective_z + (target_z - actor.effective_z) * alpha;
                    actor.position = (ax, ay);
                    actor.drop_offset = ay - floor;
                    let (left, right) = placement.horizontal_limits();
                    actor.walk.reposition(ax / ppm, left, right);
                }
            }
            if !in_layout_mode
                && !is_dragging
                && let Some((orig_x, orig_y)) = actor.pre_emote_pose
            {
                let target_z = actor_z;
                // Restore vertical height relative to current floor (clamped to screen) so scaling
                // during a performance never creates an unreachable `orig_y` that jitters forever.
                let target_y = orig_y.min(floor).clamp(0.0, (out_h - ah * 0.25).max(0.0));
                let dx = orig_x - ax;
                let dy = target_y - ay;
                let dz = target_z - actor.effective_z;
                if dx.abs() > 1.5 || dy.abs() > 1.5 || dz.abs() > 0.01 {
                    let alpha = 1.0 - (-12.0 * dt).exp();
                    ax += dx * alpha;
                    ay += dy * alpha;
                    actor_z = actor.effective_z + dz * alpha;
                    actor.position = (ax, ay);
                    actor.drop_offset = (ay - floor).min(0.0);
                    let (left, right) = placement.horizontal_limits();
                    actor.walk.reposition(ax / ppm, left, right);
                } else {
                    ax = orig_x;
                    ay = target_y;
                    actor_z = target_z;
                    actor.position = (orig_x, target_y);
                    actor.drop_offset = (target_y - floor).min(0.0);
                    actor.pre_emote_pose = None;
                    let (left, right) = placement.horizontal_limits();
                    actor.walk.reposition(orig_x / ppm, left, right);
                }
            }
            if (needs_placement || drag_settled) && !in_layout_mode && !is_dragging {
                let scale = canvas_depth_scale(env.camera_projection, actor_z);
                let feet_x = out_w * 0.5 + (ax + aw * 0.5 - out_w * 0.5) / scale;
                let feet_y = out_h * 0.5 + (ay + out_h - floor - out_h * 0.5) / scale;
                crate::app::management::report_canvas_position(
                    &self.store,
                    &actor.character,
                    feet_x + self.output_origin.0 as f32,
                    feet_y + self.output_origin.1 as f32,
                );
            }
            let center_px_x = ax - overlay_delta.0 + aw * 0.5;
            let center_px_y = ay - overlay_delta.1 + ah * 0.5;
            let desktop_x = (center_px_x - out_w * 0.5) / WORLD_PIXELS_PER_UNIT;
            let desktop_y = (out_h * 0.5 - center_px_y) / WORLD_PIXELS_PER_UNIT;
            let (world_x, world_y, model_y_offset) = if let Some((shot, index, performer)) = stage {
                actor_yaw_rad = performer.yaw_degrees.to_radians();
                let mut anchor =
                    Vec3::new(performer.offset_x, performer.offset_y, performer.offset_z);
                if shot.formation == FormationPreset::None {
                    let shared_track = shot.performers.len() > 1
                        && shot
                            .performers
                            .iter()
                            .all(|other| other.motion_path == performer.motion_path);
                    if let Some(origin) =
                        crate::app::root_motion::authored_origin(&performer.motion_path)
                    {
                        anchor = origin;
                        if shared_track {
                            // A shared motion has no individual stage marks.
                            let center = (shot.performers.len() - 1) as f32 * 0.5;
                            anchor.x += index as f32 - center;
                        }
                    }
                }
                actor_z = anchor.z;
                (
                    anchor.x,
                    anchor.y + actor.handle.model_extent.y * 0.5,
                    actor.handle.model_center.y,
                )
            } else {
                (
                    desktop_x,
                    desktop_y,
                    actor.handle.model_center.y * world_scale,
                )
            };
            actor.effective_z = actor_z;
            let pane_depth = WORLD_CAMERA_Z - actor_z
                + if shared.window_offset_enabled {
                    shared.window_pane_depth as f32 * world_scale
                } else {
                    0.0
                };
            let window_id = snap.and_then(|snap| snap.surface_id());
            let pane =
                window_id.and_then(|window_id| desktop_panes.for_actor(window_id, pane_depth));
            if self.diagnostics.is_some() {
                use crate::diagnostics::OcclusionMode;
                let mode = if actor.window_hidden {
                    OcclusionMode::Hidden
                } else if pane.is_some() {
                    OcclusionMode::DepthPanes
                } else {
                    OcclusionMode::Unmasked
                };
                let mut mask = super::diagnostics::AppliedOcclusion::masking(
                    mode,
                    window_snapshot
                        .as_ref()
                        .and_then(|snapshot| snapshot.revision),
                    window_id,
                    self.output_origin,
                    self.output_size,
                );
                if let Some(pane) = &pane {
                    mask.attachment_depth_world = Some(pane.depth);
                    for rect in desktop_panes.rectangles.iter().take(pane.higher_count) {
                        mask.append(super::panels::xywh(*rect));
                    }
                    if pane.pane[2] > pane.pane[0] && pane.pane[3] > pane.pane[1] {
                        mask.append(super::panels::xywh(pane.pane));
                    }
                }
                actor.diagnostic_occlusion = Some(mask);
            }
            panes.push((root, pane));
            let offset_y = if snap.and_then(|snap| snap.surface_id()).is_some()
                && shared.window_offset_enabled
            {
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
                look.0.enabled = shared.follow_cursor && !actor.emote_owns_input;
                look.0.transition_seconds = shared.look_transition as f32;
            }
            let simulated_pointer = if self.diagnostics.is_some() {
                self.world_renderer
                    .app
                    .world()
                    .get::<ActorPlayback>(root)
                    .and_then(|playback| {
                        playback
                            .diagnostic_pointer
                            .as_ref()
                            .and_then(|layer| layer.get())
                    })
                    .map(|[x, y]| super::cursor::Point { x, y })
            } else {
                None
            };
            let look_point = normalized_look_point(
                simulated_pointer.or(cursor_point),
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
                tf.translation =
                    bevy::prelude::Vec3::new(world_x, world_y + offset_y - model_y_offset, actor_z);
                tf.rotation = bevy::prelude::Quat::from_rotation_y(actor_yaw_rad);
                tf.scale = bevy::prelude::Vec3::splat(world_scale);
            }
        }

        let previous_camera_frame = self.camera_frame;
        self.update_emote_camera(emote_camera, env);

        for (idx, point, world_center, world_scale) in pending_looks {
            let handle = &self.actors[idx].handle;
            self.world_renderer
                .set_actor_look_at(handle, point, world_center, world_scale);
        }

        if let Some((ls, sample)) = scene_lighting {
            self.world_renderer.set_scene_lighting(&ls, sample);
        }

        self.clip_pointer_region = projected_input || panes.iter().any(|(_, pane)| pane.is_some());
        let mask_enabled =
            self.clip_pointer_region || self.drag_hit_area == DragHitArea::Silhouette;
        let changed = match self
            .world_renderer
            .set_attachment_panes(panes, &desktop_panes.rectangles)
        {
            Ok(changed) => changed,
            Err(error) => {
                if let Some(live) = &mut self.diagnostics {
                    live.error("renderer", "attachmentMaskRejected", error.to_string());
                    for actor in &mut self.actors {
                        actor.diagnostic_occlusion = None;
                    }
                }
                eprintln!("Shared World attachment data unavailable: {error:#}");
                self.clip_pointer_region = true;
                self.silhouette = None;
                self.present_outputs(false, None, qh, None, None);
                return;
            }
        };
        if self.trace_anchor {
            self.world_renderer
                .set_attachment_anchor_trace(trace_anchor);
        }
        if changed {
            self.last_pane_change = Some(now);
        }
        let stable_pane = self
            .last_pane_change
            .is_none_or(|last_change| now.duration_since(last_change) >= Duration::from_millis(18));
        for actor in &self.actors {
            self.world_renderer
                .set_actor_hit_capture(actor.handle.root, actor.interactive());
        }
        let mask_extent = self
            .camera_frame
            .map_or(self.output_size, |frame| frame.source_aspect);
        self.world_renderer.update_hit_capture(
            mask_enabled && stable_pane && self.actors.iter().any(WorldActor::interactive),
            now,
            changed
                || input_changed
                || previous_camera_frame != self.camera_frame
                || previous_desktop_fov != self.desktop_fov,
            mask_extent,
        );
        let update_started = Instant::now();
        self.world_renderer.app.update();
        self.pointer_camera = if projected_input {
            self.world_renderer.hit_camera()
        } else {
            None
        };
        let [view_x, view_y, view_width, view_height] = self.logical_camera_viewport();
        if let Some((camera, camera_transform)) = &self.pointer_camera {
            for actor in &mut self.actors {
                actor.camera_hit_rect = None;
                if !actor.interactive() {
                    continue;
                }
                let world = self.world_renderer.app.world();
                let Some(transform) = world.get::<Transform>(actor.handle.root) else {
                    continue;
                };
                let center = transform.translation
                    + Vec3::Y * actor.handle.model_center.y * transform.scale.y;
                let (width, height) = actor.screen_size();
                let half = Vec2::new(width, height) * (0.5 / WORLD_PIXELS_PER_UNIT);
                let mut min = Vec2::splat(f32::INFINITY);
                let mut max = Vec2::splat(f32::NEG_INFINITY);
                for x in [-half.x, half.x] {
                    for y in [-half.y, half.y] {
                        if let Some(ndc) =
                            camera.world_to_ndc(camera_transform, center + Vec3::new(x, y, 0.0))
                            && (0.0..=1.0).contains(&ndc.z)
                        {
                            let pos = Vec2::new(
                                view_x + (ndc.x + 1.0) * 0.5 * view_width,
                                view_y + (1.0 - ndc.y) * 0.5 * view_height,
                            );
                            min = min.min(pos);
                            max = max.max(pos);
                        }
                    }
                }
                if min.is_finite() && max.is_finite() {
                    actor.camera_hit_rect = Some((min.x, min.y, max.x - min.x, max.y - min.y));
                }
            }
        }
        let update_elapsed = update_started.elapsed();
        if let Some(profile) = &mut self.diagnostic_profile {
            profile.record(update_elapsed);
        }
        if let Some(live) = &mut self.diagnostics {
            live.updated(update_elapsed, window_snapshot.as_ref());
        }
        let debug_now = Instant::now();
        for actor in &mut self.actors {
            let world = self.world_renderer.app.world();
            let offset = world
                .get::<ActorPlayback>(actor.handle.root)
                .map_or(bevy::prelude::Vec3::ZERO, |playback| {
                    playback.dance_root_offset
                });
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
                if let Some(playback) = world.get::<ActorPlayback>(actor.handle.root) {
                    let mask_pixels = self
                        .world_renderer
                        .hit_mask()
                        .map(|mask| mask.pixels().filter(|pixel| pixel.0[3] > 0).count());
                    eprintln!(
                        "Shared World debug [{}]: dragging={} debug_ik={} debug_skeleton={} debug_gaze={} mask_pixels={:?} {}",
                        actor.character.id,
                        dragging,
                        actor.character.settings.debug_ik,
                        actor.character.settings.debug_skeleton,
                        actor.character.settings.debug_gaze,
                        mask_pixels,
                        crate::app::animation::debug_snapshot(world, playback, actor.handle.root,)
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

        self.last_rendered_window = if !emote_camera_active
            && active_sessions.is_empty()
            && active_preview.is_none()
            && self.actors.len() == 1
            && self.drag.is_none()
        {
            rendered_window
        } else {
            None
        };
        let revision = if attached_window_ids.is_empty() {
            None
        } else {
            window_snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.revision)
        };
        let submitted = self.present_outputs(
            !self.actors.is_empty(),
            revision,
            qh,
            early_frame,
            use_attached.then_some(pane_origin),
        );
        if let Some((submitted_at, acquire_elapsed)) = submitted
            && let Some(snapshot) = &window_snapshot
            && let Some(window_id) = attached_window_ids.first()
            && let Some(cursor) = &mut self.cursor
        {
            cursor.trace_window_submission(
                snapshot,
                window_id,
                submitted_at,
                update_elapsed,
                acquire_elapsed,
            );
        }
    }
}

struct PresentationTrace {
    revision: Option<u64>,
    submitted_ns: Option<i128>,
    diagnostic_sample: Option<crate::diagnostics::Sample>,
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
        state: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        trace: &PresentationTrace,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let presented = matches!(event, wp_presentation_feedback::Event::Presented { .. });
        if (presented || matches!(event, wp_presentation_feedback::Event::Discarded))
            && let (Some(live), Some(sample)) = (&mut state.diagnostics, &trace.diagnostic_sample)
        {
            let time = match &event {
                wp_presentation_feedback::Event::Presented {
                    tv_sec_hi,
                    tv_sec_lo,
                    tv_nsec,
                    ..
                } => state.presentation_clock.and_then(|clock| {
                    Some(crate::diagnostics::PresentationTime {
                        clock_id: clock.as_raw().try_into().ok()?,
                        seconds: (u64::from(*tv_sec_hi) << 32) | u64::from(*tv_sec_lo),
                        nanoseconds: *tv_nsec,
                    })
                }),
                _ => None,
            };
            live.presentation(sample.clone(), presented, time);
        }
        let Some(revision) = trace.revision else {
            return;
        };
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => {
                let seconds = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                let sequence = (u64::from(seq_hi) << 32) | u64::from(seq_lo);
                let submit_to_present_us = trace.submitted_ns.map(|submitted_ns| {
                    (i128::from(seconds) * 1_000_000_000 + i128::from(tv_nsec) - submitted_ns)
                        / 1_000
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
            if view.configured
                && let Err(error) = view.configure()
            {
                eprintln!("Shared World fractional output scaling failed: {error:#}");
            }
        }
    }
}

impl CompositorHandler for WorldState {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        scale: i32,
    ) {
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.layer.wl_surface() == surface)
            && scale > 0
            && view.scale != scale as u32
        {
            view.scale = scale as u32;
            if view.configured
                && let Err(error) = view.configure()
            {
                eprintln!("Shared World output scaling failed: {error:#}");
            }
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.layer.wl_surface() == surface)
        {
            view.frame_ready = true;
            if self.compositor_paced && self.last_tick.elapsed() >= Duration::from_millis(4) {
                self.tick(qh);
            }
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WorldState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(
        &mut self,
        connection: &Connection,
        qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        let Some(info) = self.outputs.info(&output) else {
            return;
        };
        let surface = self.compositor.create_surface(qh);
        let layer = self.shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("dock"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        if let Ok(region) = Region::new(&self.compositor) {
            layer
                .wl_surface()
                .set_input_region(Some(region.wl_region()));
        }
        let fractional = self
            .fractional
            .as_ref()
            .map(|(manager, viewporter)| FractionalOutput {
                viewport: viewporter.get_viewport(layer.wl_surface(), qh, ()),
                subscription: manager.get_fractional_scale(layer.wl_surface(), qh, output.clone()),
                scale_120: None,
            });
        layer.commit();
        match Presenter::from_app(&self.world_renderer.app, connection.clone(), layer.clone()) {
            Ok(presenter) => self.views.push(WorldOutput {
                presenter,
                layer,
                output,
                origin: info.logical_position.unwrap_or(info.location),
                size: info.logical_size.map_or((0, 0), |(width, height)| {
                    (width.max(0) as u32, height.max(0) as u32)
                }),
                scale: info.scale_factor.max(1) as u32,
                configured: false,
                frame_ready: true,
                fractional,
            }),
            Err(error) => eprintln!(
                "Shared World could not open output {:?}: {error:#}",
                info.name
            ),
        }
    }

    fn update_output(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(info) = self.outputs.info(&output)
            && let Some(view) = self.views.iter_mut().find(|view| view.output == output)
        {
            view.origin = info.logical_position.unwrap_or(info.location);
            self.update_desktop_extent();
        }
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.views.retain(|view| view.output != output);
        self.update_desktop_extent();
    }
}

impl LayerShellHandler for WorldState {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.views.retain(|view| view.layer != *layer);
        self.update_desktop_extent();
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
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
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self
                .seats
                .get_pointer_with_theme(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    self.compositor.create_surface(qh),
                    ThemeSpec::System,
                )
                .ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && let Some(p) = self.pointer.take()
        {
            drop(p);
            self.cursor_icon = None;
            self.drag = None;
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for WorldState {
    fn pointer_frame(
        &mut self,
        connection: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            let view_match = self
                .views
                .iter()
                .find(|view| *view.layer.wl_surface() == ev.surface);
            let on_attached = view_match.is_none()
                && self
                    .attached
                    .as_ref()
                    .is_some_and(|a| *a.surface() == ev.surface)
                && !self.views.is_empty();
            let Some(view) = view_match.or_else(|| on_attached.then(|| &self.views[0])) else {
                continue;
            };
            let (raw_x, raw_y) = ev.position;
            let (adj_x, adj_y) = if on_attached
                && let Some(attached) = &self.attached
                && let Some(win_id) = attached.anchor_window_id.as_deref()
                && let Some(snap) = self.cursor.as_ref().and_then(|c| c.windows())
                && let Some(win) = snap.windows.iter().find(|w| w.id == win_id)
            {
                let (dx, dy) = attached.window_delta((win.x, win.y));
                (raw_x + f64::from(dx), raw_y + f64::from(dy))
            } else {
                (raw_x, raw_y)
            };
            let surface_pos = (
                (raw_x + f64::from(view.origin.0 - self.output_origin.0)) as f32,
                (raw_y + f64::from(view.origin.1 - self.output_origin.1)) as f32,
            );
            let position = (
                adj_x + f64::from(view.origin.0 - self.output_origin.0),
                adj_y + f64::from(view.origin.1 - self.output_origin.1),
            );
            self.pointer_pos = Some(position);
            let (px, py) = (position.0 as f32, position.1 as f32);
            let emote_view = self.pointer_camera.is_some();
            let drag_position = self.drag.as_ref().and_then(|drag| {
                let actor = self
                    .actors
                    .iter()
                    .find(|actor| actor.character.id == drag.actor_id)?;
                self.pointer_at_actor_depth(position, actor.effective_z)
            });
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if matches!(ev.kind, PointerEventKind::Enter { .. }) {
                        self.cursor_icon = None;
                    }
                    let hit_ok = self.hits_pointer((px, py), surface_pos);
                    for a in &mut self.actors {
                        a.hovered = hit_ok && a.contains(px, py, emote_view);
                    }
                    if let Some(drag) = &mut self.drag {
                        if is_depth_button(drag.button) {
                            let dy = (position.1 - drag.start_y) as f32;
                            // Up (-dy) pushes back into the screen (-Z); down (+dy) pulls forward (+Z).
                            let next_z = (drag.start_z + dy * Z_METERS_PER_PIXEL)
                                .clamp(-Z_DEPTH_LIMIT, Z_DEPTH_LIMIT);
                            if let Some(actor) = self
                                .actors
                                .iter_mut()
                                .find(|a| a.character.id == drag.actor_id)
                            {
                                actor.base_z_depth = next_z;
                            }
                        } else if let Some((x, y)) = drag_position {
                            drag.target = (
                                (x - drag.grab_offset.0) as f32,
                                (y - drag.grab_offset.1) as f32,
                            );
                        }
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_pos = None;
                    self.cursor_icon = None;
                    for a in &mut self.actors {
                        a.hovered = false;
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if self.hits_pointer((px, py), surface_pos)
                        && let Some(hit_idx) = resolve_hit_index(&self.actors, px, py, emote_view)
                    {
                        let hit = &self.actors[hit_idx];
                        let id = hit.character.id.clone();
                        let pos = hit.position;
                        let start_z = hit.base_z_depth;
                        let debug_pick = crate::app::management::environment(&self.store)
                            .is_ok_and(|e| e.picking_debug);
                        if debug_pick {
                            let candidates: Vec<String> = self
                                .actors
                                .iter()
                                .filter(|a| a.contains(px, py, emote_view))
                                .map(|a| {
                                    format!("{}(z={:.2})", a.character.identity.name, a.effective_z)
                                })
                                .collect();
                            eprintln!(
                                "[pick] button={button} pos=({px:.0},{py:.0}) winner={} (id={id}, z={:.2}) candidates=[{}]",
                                hit.character.identity.name,
                                hit.effective_z,
                                candidates.join(", ")
                            );
                        }
                        if (is_snap_button(button) || is_depth_button(button))
                            && let Some(grab_position) =
                                self.pointer_at_actor_depth(position, hit.effective_z)
                        {
                            if is_snap_button(button)
                                && let Some(actor) =
                                    self.actors.iter_mut().find(|a| a.character.id == id)
                                && actor.character.taskbar_placement.take().is_some()
                            {
                                let _ = crate::app::management::set_taskbar_placement(&id, None);
                            }
                            self.drag = Some(DragState {
                                actor_id: id.clone(),
                                grab_offset: (
                                    grab_position.0 - f64::from(pos.0),
                                    grab_position.1 - f64::from(pos.1),
                                ),
                                target: pos,
                                button,
                                start_y: position.1,
                                start_z,
                            });
                            if let Some(actor) =
                                self.actors.iter_mut().find(|a| a.character.id == id)
                            {
                                actor.pre_emote_pose = None;
                                if is_snap_button(button) {
                                    actor.walk.interrupt_for_drag();
                                }
                            }
                        }
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    if self.drag.as_ref().is_none_or(|drag| drag.button != button) {
                        continue;
                    }
                    let drag = self.drag.take().expect("matching drag");
                    if let Some(actor) = self
                        .actors
                        .iter_mut()
                        .find(|a| a.character.id == drag.actor_id)
                    {
                        if is_depth_button(button) {
                            let _ = crate::app::management::set_character_z_depth(
                                &mut self.store,
                                &drag.actor_id,
                                actor.base_z_depth,
                            );
                        } else {
                            let placement = actor.placement(self.output_size);
                            actor.drop_offset = placement.put(&mut actor.walk, drag.target);
                            if is_snap_button(button) {
                                let pointer = (
                                    px + self.output_origin.0 as f32,
                                    py + self.output_origin.1 as f32,
                                );
                                let windows = self
                                    .cursor
                                    .as_ref()
                                    .and_then(|cursor| cursor.windows())
                                    .map(|snapshot| snapshot.windows)
                                    .unwrap_or_default();
                                if let Some(snap) = super::panels::snap_target(
                                    pointer,
                                    view.origin,
                                    &actor.placement(view.size),
                                    &windows,
                                ) && !super::panels::is_floor(&snap)
                                    && crate::app::management::set_taskbar_placement(
                                        &drag.actor_id,
                                        Some(snap.clone()),
                                    )
                                    .is_ok()
                                {
                                    actor.character.taskbar_placement = Some(snap);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            if self.pointer_pos.is_some()
                && let Some(pointer) = &self.pointer
            {
                let icon = if self.drag.is_some() {
                    CursorIcon::Grabbing
                } else if self.actors.iter().any(|actor| actor.hovered) {
                    CursorIcon::Grab
                } else {
                    CursorIcon::Default
                };
                if self.cursor_icon != Some(icon) {
                    if pointer.set_cursor(connection, icon).is_err() {
                        let _ = pointer.set_cursor(connection, CursorIcon::Default);
                    }
                    self.cursor_icon = Some(icon);
                }
            }
        }
    }
}

impl WindowHandler for WorldState {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {}
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        window: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        if let Some(attached) = &mut self.attached
            && attached.surface() == window.wl_surface()
        {
            let fallback = self.views.first().map_or(self.output_size, |v| v.size);
            let scale = self.views.first().map_or(1, |v| v.scale.max(1));
            let size = (
                configure
                    .new_size
                    .0
                    .map_or(fallback.0, std::num::NonZeroU32::get),
                configure
                    .new_size
                    .1
                    .map_or(fallback.1, std::num::NonZeroU32::get),
            );
            let _ = attached.on_configure(size, scale);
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
delegate_xdg_shell!(WorldState);
delegate_xdg_window!(WorldState);
delegate_seat!(WorldState);
delegate_pointer!(WorldState);
delegate_shm!(WorldState);
delegate_registry!(WorldState);

pub(crate) fn run() -> Result<()> {
    let store = Store::user()?;
    let (characters, drag_hit_area, render_scale) = active_world(&store)?;
    anyhow::ensure!(
        !characters.is_empty(),
        "No active characters for Shared World"
    );

    let _ = Selection::read(&store, None);

    let connection = Connection::connect_to_env().context("connecting to Wayland display")?;
    let (globals, event_queue) = registry_queue_init(&connection)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh).context("binding wl_compositor")?;
    let layer_shell = LayerShell::bind(&globals, &qh).context("binding zwlr_layer_shell_v1")?;
    let xdg_shell = XdgShell::bind(&globals, &qh).ok();
    let shm = Shm::bind(&globals, &qh).context("binding wl_shm")?;
    let outputs = OutputState::new(&globals, &qh);
    let seats = SeatState::new(&globals, &qh);
    let fractional = globals
        .bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ())
        .ok()
        .zip(globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok());

    let mut event_loop: EventLoop<WorldState> = EventLoop::try_new()?;
    let loop_signal = event_loop.get_signal();

    let output_size = (1920, 1080);
    let model_gpu = crate::app::management::configured_model_gpu(&store);
    let world_renderer = SharedWorldRenderer::new(output_size, render_scale, model_gpu.as_deref())?;
    crate::app::management::record_model_gpu_status(&store, &world_renderer.gpu_status);
    let pacing = std::env::var("DESKTOP_COMPANION_EXPERIMENT_PACING").ok();
    let compositor_paced = matches!(
        pacing.as_deref(),
        Some("compositor" | "wake-compositor" | "coalesced-compositor")
    );
    let early_acquire = std::env::var_os("DESKTOP_COMPANION_EXPERIMENT_EARLY_ACQUIRE").is_some();
    let coalesced = matches!(
        pacing.as_deref(),
        Some("coalesced" | "coalesced-compositor")
    );
    let wake_disabled = matches!(pacing.as_deref(), Some("timer" | "compositor"));
    let frame_queue = qh.clone();
    let clock = Dispatcher::new(
        Timer::from_duration(Duration::from_millis(16)),
        move |_, _, state: &mut WorldState| {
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
                TimeoutAction::ToInstant(
                    (start + interval).max(Instant::now() + Duration::from_micros(500)),
                )
            }
        },
    );
    let frame_token = event_loop
        .handle()
        .register_dispatcher(clock.clone())
        .map_err(|error| anyhow::anyhow!("registering frame clock: {error}"))?;
    let wake = if !wake_disabled {
        let (wake, source) = make_ping()?;
        let handle = qh.clone();
        let loop_handle = event_loop.handle();
        let clock_handle = loop_handle.clone();
        loop_handle
            .insert_source(source, move |_, _, state| {
                let shifted = state.present_window_move(&handle);
                if !shifted && !coalesced && state.last_tick.elapsed() >= Duration::from_millis(4) {
                    state.tick(&handle);
                } else {
                    let earliest = (state.last_tick + Duration::from_millis(4)).max(Instant::now());
                    let deadline = clock.as_source_ref().current_deadline();
                    if deadline.is_none_or(|deadline| earliest < deadline) {
                        clock.as_source_mut().set_deadline(earliest);
                        if let Err(error) = clock_handle.update(&frame_token) {
                            eprintln!("Desktop-state wakeup failed: {error}");
                        }
                    }
                }
            })
            .map_err(|error| anyhow::anyhow!("registering desktop-state wakeup: {error}"))?;
        Some(wake)
    } else {
        None
    };
    let cursor = Cursor::start(wake).ok();
    let trace_window_follow = std::env::var_os("DESKTOP_COMPANION_TRACE_WINDOW_FOLLOW").is_some();
    let presentation_trace = if trace_window_follow
        || std::env::var_os("DESKTOP_COMPANION_LIVE_DEBUG").as_deref() == Some("1".as_ref())
    {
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

    let diagnostics = super::diagnostics::Live::attach(
        event_loop.handle(),
        "sharedWorld",
        WorldState::inspect_diagnostics,
        WorldState::capture_diagnostics,
    );
    let mut state = WorldState {
        diagnostics,
        diagnostic_controls: Default::default(),
        diagnostic_profile: super::diagnostics_profile::Profile::open(),
        store,
        registry: RegistryState::new(&globals),
        outputs,
        compositor,
        connection: connection.clone(),
        xdg_shell,
        attached: None,
        attached_layer_cleared: false,
        shm,
        seats,
        pointer: None,
        cursor_icon: None,
        cursor,
        shell: layer_shell,
        fractional,
        views: Vec::new(),
        world_renderer,
        presentation_trace,
        trace_window_follow,
        last_feedback_revision: None,
        presentation_clock: None,
        trace_anchor: std::env::var_os("DESKTOP_COMPANION_TRACE_ANCHOR").is_some(),
        last_pane_change: None,
        last_rendered_window: None,
        actors: Vec::new(),
        output_size,
        output_origin: (0, 0),
        compositor_paced,
        early_acquire,
        reported_frame_interval: None,
        paused: false,
        pointer_pos: None,
        drag: None,
        drag_hit_area,
        silhouette: None,
        clip_pointer_region: false,
        camera_frame: None,
        desktop_fov: None,
        pointer_camera: None,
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

#[cfg(test)]
mod stage_placement_tests {
    use super::*;

    fn performer(x: f32, z: f32) -> ActivePerformer {
        ActivePerformer {
            character_id: "performer".into(),
            slot_id: None,
            slot_label: None,
            motion_path: "motion.vmd".into(),
            timing_offset_ms: 0,
            pre_start: Default::default(),
            offset_x: x,
            offset_y: 0.0,
            offset_z: z,
            yaw_degrees: 0.0,
        }
    }

    #[test]
    fn stage_placement_uses_zero_depth_and_restores_saved_desktop_depth() {
        let slots = [performer(0.0, 0.0), performer(0.0, -1.0)];
        assert!(uses_stage_placement(
            PlacementMode::Automatic,
            FormationPreset::Line,
            &slots[..1]
        ));
        assert!(uses_stage_placement(
            PlacementMode::Automatic,
            FormationPreset::None,
            &slots
        ));
        assert!(!uses_stage_placement(
            PlacementMode::Automatic,
            FormationPreset::None,
            &slots[..1]
        ));
        assert!(!uses_stage_placement(
            PlacementMode::Manual,
            FormationPreset::Circle,
            &slots
        ));
        for desktop_z in [-4.0, 3.0] {
            assert_eq!(placement_depth(desktop_z, Some(slots[0].offset_z)), 0.0);
            assert_eq!(placement_depth(desktop_z, Some(slots[1].offset_z)), -1.0);
            assert_eq!(placement_depth(desktop_z, None), desktop_z);
        }
    }

    #[test]
    fn stage_circle_fit_preserves_radius_across_axes() {
        let slots = [performer(6.0, 8.0), performer(-10.0, 0.0)];
        let fit = circle_fit(&slots, 5.0);
        assert_eq!(fit, 0.5);
        for slot in slots {
            assert_eq!((slot.offset_x * fit).hypot(slot.offset_z * fit), 5.0);
        }
        assert_eq!(circle_fit(&[performer(0.0, 20.0)], 30.0), 0.5);
        assert_eq!(circle_fit(&[performer(0.0, 0.0)], 0.0), 1.0);
    }
}
