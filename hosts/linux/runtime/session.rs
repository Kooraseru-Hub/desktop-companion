use super::behavior::{DragDancePause, sync_drag_dance_pause};
use super::frame::Frame;
use super::hit_area::{Rect, Silhouette};
use super::present::Presenter;
use crate::app::rendering::{HEIGHT, MAX_TARGET_DIMENSION, Renderer};
use crate::app::{
    management::{
        FOOT_PLANT_STATUS, OVERLAY_PAUSED, RENDERER_STATUS, active_character, character_key,
    },
    navigation::Walk,
    preferences::Store,
};
use crate::management::{Behavior, Character, DragHitArea, WanderArea};
use anyhow::{Context, Result, anyhow, ensure};
use calloop::{
    EventLoop,
    signals::{Signal, Signals},
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputInfo, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{
            CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
        },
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
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, EventQueue, QueueHandle,
    globals::{GlobalList, registry_queue_init},
    protocol::{wl_output, wl_pointer, wl_seat, wl_surface},
};

/// Owns the Wayland connection, event queue and signal lifecycle for a desktop session.
pub struct Host {
    connection: Connection,
    globals: GlobalList,
    queue: EventQueue<State>,
    signals: Signals,
    shell: LayerShell,
}
impl Host {
    /// Connects a layer-shell host and establishes its signal mask before renderer threads start.
    ///
    /// # Errors
    /// Reports missing Wayland services, layer-shell support or signal setup failure.
    pub fn connect() -> Result<Self> {
        let connection = Connection::connect_to_env()
            .context("connect to Wayland; a live session is required")?;
        let (globals, queue) = registry_queue_init::<State>(&connection)?;
        let shell = LayerShell::bind(&globals, &queue.handle())
            .context("compositor has no layer-shell; refusing a conventional window fallback")?;
        // All later renderer threads inherit this mask; calloop consumes the signals.
        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?;
        Ok(Self {
            connection,
            globals,
            queue,
            signals,
            shell,
        })
    }

    /// Runs click-through presentation and commits selection only after a usable frame.
    ///
    /// # Errors
    /// Reports compositor, renderer, configuration or native presentation failure.
    pub fn show(
        mut self,
        mut renderer: Renderer,
        run_for: Option<Duration>,
        capture: Option<PathBuf>,
        selection: crate::app::content::selection::Selection,
        managed: Option<Character>,
    ) -> Result<bool> {
        let qh = self.queue.handle();
        let compositor = CompositorState::bind(&self.globals, &qh)?;
        let shm = Shm::bind(&self.globals, &qh)?;
        if capture.is_some() {
            renderer.request_capture();
        }
        let mut state = State {
            selection,
            managed: managed
                .map(|character| Store::user().map(|store| ManagedSession::new(character, store)))
                .transpose()?,
            reload: false,
            paused: false,
            presenter: None,
            cursor: match super::cursor::Cursor::start(None) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("Cursor tracking unavailable: {e:#}");
                    None
                }
            },
            seats: SeatState::new(&self.globals, &qh),
            shm,
            pointer: None,
            pointer_position: None,
            cursor_icon: None,
            hit_area: DragHitArea::default(),
            silhouette: Silhouette::default(),
            input: Vec::new(),
            hovered: false,
            window_hidden: false,
            drag: None,
            position: (0.0, 0.0),
            drop_offset: 0.0,
            placed: false,
            output_origin: (0, 0),
            renderer,
            layer: None,
            shell: self.shell,
            compositor,
            connection: self.connection.clone(),
            frame: None,
            output_name: String::new(),
            last_frame_poll: Instant::now() - Duration::from_secs(1),
            last_update: Instant::now(),
            walk: Walk::default(),
            avatar_scale: 1.0,
            last_behavior: "",
            last_dancing: false,
            drag_dance_pause: None,
            registry: RegistryState::new(&self.globals),
            outputs: OutputState::new(&self.globals, &qh),
            configured: false,
            frame_ready: true,
            resized: true,
            exit: false,
            error: None,
            scale: 1,
            size: (480, 560),
            started: Instant::now(),
            frames: 0,
            capture,
        };
        self.queue.roundtrip(&mut state)?;
        self.queue.roundtrip(&mut state)?;
        let frame = match &state.managed {
            Some(session) => Some(state.managed_frame(&session.character)?),
            None => Frame::read()?,
        };
        state.apply_frame(frame, &qh)?;
        let mut events = EventLoop::<State>::try_new()?;
        WaylandSource::new(self.connection.clone(), self.queue)
            .insert(events.handle())
            .map_err(|e| anyhow!("register Wayland events: {e}"))?;
        events
            .handle()
            .insert_source(self.signals, |event, _, state| {
                eprintln!("Shutdown: {:?}", event.signal());
                state.exit = true;
            })
            .map_err(|e| anyhow!("register signals: {e}"))?;
        if let Some(duration) = run_for {
            events
                .handle()
                .insert_source(Timer::from_duration(duration), |_, _, state| {
                    state.exit = true;
                    TimeoutAction::Drop
                })
                .map_err(|e| anyhow!("register deadline: {e}"))?;
        }
        let interval = Duration::from_secs_f64(1.0 / 60.0);
        events
            .handle()
            .insert_source(Timer::from_duration(Duration::ZERO), move |_, _, state| {
                if let Err(error) = state.draw(&qh) {
                    state.selection.failure = Some(crate::app::content::selection::Failure {
                        kind: crate::app::content::selection::FailureKind::LoaderFailure,
                        detail: format!("{error:#}"),
                    });
                    state.selection.active = None;
                    let _ = state.publish_selection();
                    state.error = Some(error);
                    state.exit = true;
                }
                TimeoutAction::ToDuration(interval)
            })
            .map_err(|e| anyhow!("register frame pacing: {e}"))?;
        while !state.exit {
            events
                .dispatch(None, &mut state)
                .context("dispatch desktop events")?;
        }
        if state.managed.is_some() {
            let playback = state
                .renderer
                .app
                .world()
                .resource::<crate::app::animation::Playback>();
            for (label, (samples, drift)) in ["off", "on"].into_iter().zip(playback.plant_report())
            {
                eprintln!(
                    "Foot planting {label}: {samples} stance samples, {drift:.3}px RMS desktop drift"
                );
            }
        }
        eprintln!(
            "Desktop stopped: {} GPU frames in {:.2}s; maximum foot IK error {:.6}m",
            state.frames,
            state.started.elapsed().as_secs_f32(),
            state.renderer.max_foot_error()
        );
        state.selection.active = None;
        state.publish_selection()?;
        let failure = state.error.take();
        let reload = state.reload;
        drop(state);
        self.connection.flush()?;
        if let Some(error) = failure {
            return Err(error);
        }
        eprintln!("Desktop surface destroyed cleanly");
        Ok(reload)
    }
}

fn area_origin(area: WanderArea, output: &OutputInfo) -> Option<(i32, i32)> {
    let ((ox, oy), (width, height)) = (output.logical_position?, output.logical_size?);
    let x = i64::from(area.x) - i64::from(ox);
    let y = i64::from(area.y) - i64::from(oy);
    (output.name.is_some()
        && x >= 0
        && y >= 0
        && x + i64::from(area.width) <= i64::from(width)
        && y + i64::from(area.height) <= i64::from(height))
    .then_some((x as i32, y as i32))
}

struct AreaOutputs {
    registry: RegistryState,
    outputs: OutputState,
}

impl OutputHandler for AreaOutputs {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for AreaOutputs {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_output!(AreaOutputs);
delegate_registry!(AreaOutputs);

pub(crate) fn validate_wander_area(area: WanderArea) -> Result<()> {
    let connection =
        Connection::connect_to_env().context("Connect to Wayland to select a wander area")?;
    let (globals, mut queue) = registry_queue_init::<AreaOutputs>(&connection)?;
    let mut state = AreaOutputs {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &queue.handle()),
    };
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;
    ensure!(
        state
            .outputs
            .outputs()
            .filter_map(|output| state.outputs.info(&output))
            .any(|output| area_origin(area, &output).is_some()),
        "Choose a wander area that fits entirely on one screen"
    );
    Ok(())
}

use super::behavior::{
    MotionInput, Placement, normalized_look_point, step_motion, sync_managed_playback,
};
const PRIMARY_BUTTON: u32 = 0x110;
const MIDDLE_BUTTON: u32 = 0x112;

fn is_snap_button(button: u32) -> bool {
    button == PRIMARY_BUTTON || button == MIDDLE_BUTTON
}

struct Drag {
    grab_offset: (f64, f64),
    target: (f32, f32),
    button: u32,
}

struct ManagedSession {
    character: Character,
    store: Store,
    lists: super::playlist::PlaybackLists,
    stance_detected: Option<bool>,
    audio: Option<crate::app::audio::AudioPlayer>,
    last_dance_update: u64,
    backdrop: super::backdrop::BackdropSampler,
    last_lighting_settings: Option<crate::management::LightingSettings>,
    last_backdrop_sample: Option<crate::app::rendering::BackdropSample>,
}

impl ManagedSession {
    fn new(character: Character, store: Store) -> Self {
        let settings = &character.settings.shared;
        let lists = super::playlist::PlaybackLists::new(
            &settings.idle_playlist,
            &settings.walk_playlist,
            &settings.sit_playlist,
            &settings.lay_playlist,
            &store,
        );
        Self {
            character,
            store,
            lists,
            stance_detected: None,
            audio: None,
            last_dance_update: 0,
            backdrop: super::backdrop::BackdropSampler::default(),
            last_lighting_settings: None,
            last_backdrop_sample: None,
        }
    }

    fn publish_status(&self) -> Result<()> {
        let name = &self.character.identity.name;
        let status = self.lists.warning.as_ref().map_or_else(
            || format!("Rendering {name}"),
            |warning| format!("Rendering {name}: {warning}"),
        );
        self.store
            .set(&character_key(RENDERER_STATUS, &self.character.id), &status)
    }
}

// GPU presentation drops before its engine, layer role, and connection.
struct State {
    selection: crate::app::content::selection::Selection,
    managed: Option<ManagedSession>,
    reload: bool,
    paused: bool,
    presenter: Option<Presenter>,
    cursor: Option<super::cursor::Cursor>,
    seats: SeatState,
    shm: Shm,
    pointer: Option<(wl_seat::WlSeat, ThemedPointer)>,
    pointer_position: Option<(f64, f64)>,
    cursor_icon: Option<CursorIcon>,
    hit_area: DragHitArea,
    silhouette: Silhouette,
    input: Vec<Rect>,
    hovered: bool,
    window_hidden: bool,
    drag: Option<Drag>,
    position: (f32, f32),
    drop_offset: f32,
    placed: bool,
    output_origin: (i32, i32),
    renderer: Renderer,
    layer: Option<LayerSurface>,
    shell: LayerShell,
    compositor: CompositorState,
    connection: Connection,
    frame: Option<Frame>,
    output_name: String,
    last_frame_poll: Instant,
    last_update: Instant,
    walk: Walk,
    avatar_scale: f32,
    last_behavior: &'static str,
    last_dancing: bool,
    drag_dance_pause: Option<DragDancePause>,
    registry: RegistryState,
    outputs: OutputState,
    configured: bool,
    frame_ready: bool,
    resized: bool,
    exit: bool,
    error: Option<anyhow::Error>,
    scale: i32,
    size: (u32, u32),
    started: Instant,
    frames: u64,
    capture: Option<PathBuf>,
}

fn input_region_needs_refresh(previous: &[Rect], next: &[Rect], dance_changed: bool) -> bool {
    previous != next || dance_changed
}

impl State {
    fn managed_frame(&self, character: &Character) -> Result<Frame> {
        let always_on_top = self.managed.as_ref()
            .and_then(|session| crate::app::management::environment(&session.store).ok())
            .is_some_and(|environment| environment.always_on_top);
        let outputs = self
            .outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output));
        let mut fallback = None;
        for output in outputs.filter(|info| info.name.is_some()) {
            if let Some(area) = character.settings.wander_area
                && area_origin(area, &output).is_some()
            {
                let frame = super::managed::frame(character, output.name.unwrap(), output.logical_size, always_on_top);
                frame.validate()?;
                return Ok(frame);
            }
            let key =
                |info: &OutputInfo| (info.logical_position.unwrap_or_default(), info.name.clone());
            if fallback
                .as_ref()
                .is_none_or(|current| key(&output) < key(current))
            {
                fallback = Some(output);
            }
        }
        let output = fallback.context("No named Wayland output is connected")?;
        let frame = super::managed::frame(character, output.name.unwrap(), output.logical_size, always_on_top);
        frame.validate()?;
        Ok(frame)
    }

    fn refresh_managed(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        if let Some(owner) = std::env::var("DESKTOP_COMPANION_OWNER_PID")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            && !std::path::Path::new(&format!("/proc/{owner}")).exists()
        {
            self.exit = true;
            return Ok(());
        }
        let session = self.managed.as_ref().expect("managed session");
        self.paused = session.store.get::<bool>(OVERLAY_PAUSED)?.unwrap_or(false);
        let (character, hit_area) = active_character(&session.store, &session.character.id)?;
        let Some(character) = character else {
            self.reload = true;
            self.exit = true;
            return Ok(());
        };
        if character.id != session.character.id
            || character.identity.model != session.character.identity.model
            || character.identity.provider != session.character.identity.provider
            || character.settings.rig.mapping_overrides
                != session.character.settings.rig.mapping_overrides
        {
            self.reload = true;
            self.exit = true;
            return Ok(());
        }
        if character.settings.shared.lighting_technology
            != session.character.settings.shared.lighting_technology
            && !self
                .renderer
                .set_lighting(character.settings.shared.lighting_technology)
        {
            self.reload = true;
            self.exit = true;
            return Ok(());
        }
        if self.drag.is_none() {
            self.hit_area = hit_area;
        }
        let frame = self.managed_frame(&character)?;
        let session = self.managed.as_mut().expect("managed session");
        let new = &character.settings.shared;
        let old = &session.character.settings.shared;
        let idle = (new.idle_playlist != old.idle_playlist).then_some(&new.idle_playlist);
        let walk = (new.walk_playlist != old.walk_playlist).then_some(&new.walk_playlist);
        let sit = (new.sit_playlist != old.sit_playlist).then_some(&new.sit_playlist);
        let lay = (new.lay_playlist != old.lay_playlist).then_some(&new.lay_playlist);
        let status_changed = idle.is_some()
            || walk.is_some()
            || sit.is_some()
            || lay.is_some()
            || character.identity.name != session.character.identity.name;
        if idle.is_some() || walk.is_some() || sit.is_some() || lay.is_some() {
            session.lists.replace(idle, walk, sit, lay, &session.store);
        }
        let reset_position = character.position_revision != session.character.position_revision
            || character.settings.wander_area != session.character.settings.wander_area
            || character.settings.shared.wander_mode != session.character.settings.shared.wander_mode;
        session.character = character;
        if self.frames > 0 && status_changed {
            session.publish_status()?;
        }
        if reset_position && self.drag.is_none() {
            self.placed = false;
            self.refresh_pointer_cursor();
        }
        if self.frame.as_ref() != Some(&frame) {
            self.apply_frame(Some(frame), qh)?;
        }
        if let Some(session) = &mut self.managed {
            let (w, h) = self
                .frame
                .as_ref()
                .map_or((1920.0_f32, 1080.0_f32), |f| (f.width.max(1) as f32, f.height.max(1) as f32));
            let (cw, ch) = self.size;
            let norm_x = ((self.position.0 + cw as f32 * 0.5) / w).clamp(0.0, 1.0);
            let norm_y = ((self.position.1 + ch as f32 * 0.5) / h).clamp(0.0, 1.0);
            let lighting_settings = session.character.settings.shared.lighting_settings.clone();
            let sample = if session.character.settings.shared.lighting_technology
                == crate::management::LightingTechnology::Unlit
            {
                None
            } else {
                session
                    .backdrop
                    .sample(&lighting_settings.backdrop, norm_x, norm_y)
            };
            if session.last_lighting_settings.as_ref() != Some(&lighting_settings)
                || session.last_backdrop_sample != sample
            {
                self.renderer.set_lighting_settings(&lighting_settings, sample);
                session.last_lighting_settings = Some(lighting_settings);
                session.last_backdrop_sample = sample;
            }
        }
        Ok(())
    }

    fn publish_selection(&self) -> Result<()> {
        if self.managed.is_none() {
            self.selection.publish()?;
        }
        Ok(())
    }

    fn apply_frame(&mut self, frame: Option<Frame>, qh: &QueueHandle<Self>) -> Result<()> {
        let output = self
            .outputs
            .outputs()
            .find(|output| {
                self.outputs.info(output).is_some_and(|info| {
                    frame
                        .as_ref()
                        .is_none_or(|frame| info.name.as_deref() == Some(frame.output.as_str()))
                })
            })
            .context("selected frame output is not connected")?;
        if let Some(frame) = &frame
            && let Some((width, height)) = self
                .outputs
                .info(&output)
                .and_then(|info| info.logical_size)
        {
            ensure!(
                i64::from(frame.x) + i64::from(frame.width) <= i64::from(width)
                    && i64::from(frame.y) + i64::from(frame.height) <= i64::from(height),
                "frame extends beyond the selected output"
            );
        }
        self.output_origin = self
            .outputs
            .info(&output)
            .and_then(|i| i.logical_position)
            .unwrap_or((0, 0));
        let name = self
            .outputs
            .info(&output)
            .and_then(|info| info.name)
            .unwrap_or_default();
        if self.layer.is_none() || name != self.output_name {
            // Drop the GPU surface before destroying the old native layer role.
            self.presenter.take();
            self.layer.take();
            self.clear_pointer();
            self.input.clear();
            let surface = self.compositor.create_surface(qh);
            let input = Region::new(&self.compositor)?;
            surface.set_input_region(Some(input.wl_region()));
            let layer = self.shell.create_layer_surface(
                qh,
                surface,
                Layer::Overlay,
                // KWin maps this scope to its non-focusable dock window type.
                // Custom scopes become Normal windows and Peek at Desktop hides them.
                Some("dock"),
                Some(&output),
            );
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_exclusive_zone(-1);
            self.presenter = Some(Presenter::new(
                &self.renderer,
                self.connection.clone(),
                layer.clone(),
            )?);
            self.layer = Some(layer);
            self.output_name = name;
            self.configured = false;
        }
        let layer = self.layer.as_ref().context("missing frame layer")?;
        if let Some(frame) = &frame {
            layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            layer.set_size(frame.width, frame.height);
            layer.set_margin(frame.y, 0, 0, frame.x);
            self.size = (frame.width, frame.height);
            eprintln!(
                "Roaming frame: {} {},{} {}x{}",
                frame.output, frame.x, frame.y, frame.width, frame.height
            );
        } else {
            layer.set_anchor(Anchor::BOTTOM | Anchor::RIGHT);
            layer.set_size(480, 560);
            layer.set_margin(0, 24, 64, 0);
            self.size = (480, 560);
        }
        layer.commit();
        if self
            .frame
            .as_ref()
            .map(|f| (&f.output, f.x, f.y, f.width, f.height))
            != frame
                .as_ref()
                .map(|f| (&f.output, f.x, f.y, f.width, f.height))
        {
            self.drag = None;
            self.refresh_pointer_cursor();
            self.drop_offset = 0.0;
            self.placed = false;
            self.renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>()
                .clear_foot_plants();
        }
        self.frame = frame;
        self.redraw();
        Ok(())
    }
    fn accepts_pointer(&self) -> bool {
        self.managed.is_some() && !self.window_hidden
    }

    fn clear_pointer(&mut self) {
        self.pointer_position = None;
        self.cursor_icon = None;
        self.hovered = false;
        self.drag = None;
    }

    fn refresh_pointer_cursor(&mut self) {
        self.hovered = self.accepts_pointer()
            && self
                .pointer_position
                .is_some_and(|position| self.input.iter().any(|rect| rect.contains(position)));
        let Some((_, pointer)) = self.pointer.as_ref() else {
            return;
        };
        if self.pointer_position.is_none() {
            return;
        }
        let icon = if self.drag.is_some() {
            CursorIcon::Grabbing
        } else if self.hovered {
            CursorIcon::Grab
        } else {
            CursorIcon::Default
        };
        if self.cursor_icon != Some(icon) {
            self.cursor_icon = Some(icon);
            if let Err(error) = pointer.set_cursor(&self.connection, icon) {
                eprintln!("Could not set companion pointer cursor: {error}");
                let _ = pointer.set_cursor(&self.connection, CursorIcon::Default);
            }
        }
    }

    fn placement(&self) -> Placement {
        Placement::new(
            self.size,
            self.avatar_scale,
            self.renderer.vertical,
            self.renderer.floor_fraction,
        )
    }

    fn draw(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        if self.last_frame_poll.elapsed() >= Duration::from_millis(80) {
            self.last_frame_poll = Instant::now();
            if self.managed.is_some() {
                self.refresh_managed(qh)?;
                if self.exit {
                    return Ok(());
                }
            } else {
                match Frame::read() {
                    Ok(frame) if frame != self.frame => {
                        if let Err(error) = self.apply_frame(frame, qh) {
                            eprintln!("Frame update rejected: {error}");
                        }
                    }
                    Err(error) => eprintln!("Frame update rejected: {error}"),
                    _ => {}
                }
            }
        }
        if !self.configured || !self.frame_ready {
            return Ok(());
        }
        if self.frames > 0
            && !self.renderer.animated
            && !self.resized
            && self.capture.is_none()
            && self.managed.is_none()
        {
            return Ok(());
        }
        let layer = self.layer.as_ref().context("missing frame layer")?.clone();
        let accepts_pointer = self.accepts_pointer();
        if self.resized {
            let scale = u32::try_from(self.scale).context("invalid output scale")?;
            let width = self
                .size
                .0
                .checked_mul(scale)
                .context("surface width overflow")?;
            let height = self
                .size
                .1
                .checked_mul(scale)
                .context("surface height overflow")?;
            layer.wl_surface().set_buffer_scale(self.scale);
            self.presenter
                .as_mut()
                .context("missing GPU presenter")?
                .configure(width, height)?;
            self.resized = false;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_update).as_secs_f32();
        self.last_update = now;
        if self.paused && self.renderer.ready() {
            let changed = !self.input.is_empty();
            let region = if changed {
                Some(Region::new(&self.compositor)?)
            } else {
                None
            };
            let presenter = self.presenter.as_mut().context("missing GPU presenter")?;
            if presenter.draw(
                &self.renderer,
                [0.0, 0.0, 1.0, 1.0],
                false,
                &[],
                0.0,
                || {
                    if let Some(region) = region.as_ref() {
                        layer
                            .wl_surface()
                            .set_input_region(Some(region.wl_region()));
                    }
                    layer.wl_surface().frame(qh, layer.wl_surface().clone());
                },
            )? {
                if changed {
                    self.input.clear();
                    self.refresh_pointer_cursor();
                }
                self.frame_ready = false;
            }
            return Ok(());
        }
        // Frame bounds clip the character; they never change her logical size.
        let avatar_scale = self
            .frame
            .as_ref()
            .and_then(|f| f.avatar_scale)
            .unwrap_or(1.0);
        let scale_changed = avatar_scale != self.avatar_scale;
        if scale_changed {
            self.walk.rescale(
                self.avatar_scale,
                avatar_scale,
                self.renderer.vertical,
                self.size.0 as f32,
            );
            self.avatar_scale = avatar_scale;
        }
        if let Some(behavior) = self.frame.as_ref().and_then(|f| f.locomotion.clone()) {
            self.walk.configure_behavior(behavior)?;
        }
        let height = HEIGHT as f32 * avatar_scale;
        let placement = self.placement();
        let width = placement.width;
        let pixels_per_meter = placement.ppm;
        let floor = placement.floor;
        let legacy_span = (self.size.0 as f32 - width).max(0.0) / pixels_per_meter;
        let drag_bounds = placement.horizontal_limits();
        let bounds = self.managed.as_ref().map(|session| {
            placement.wander_bounds(&session.character.settings, self.output_origin)
        });
        let needs_placement = !self.placed;
        if let Some((left, right, _, bottom)) = bounds
            && !self.placed
        {
            let session = self.managed.as_ref().expect("managed placement");
            let wandering = session.character.settings.shared.behavior == Behavior::Roam;
            let visible_left = 0.0_f32;
            let visible_right = ((self.size.0 as f32 - width) / pixels_per_meter).max(visible_left);
            let place_left = left.max(visible_left);
            let place_right = right.min(visible_right).max(place_left);
            let slot = crate::app::management::enabled_slot(&session.store, &session.character.id)?
                .unwrap_or(if wandering { 0.5 } else { 0.0 });
            let slot = if !wandering && slot == 0.0 { 0.5 } else { slot };
            self.walk.reposition(
                place_left + (place_right - place_left) * slot,
                drag_bounds.0,
                drag_bounds.1,
            );
            self.drop_offset = bottom;
            self.placed = true;
        }
        if !accepts_pointer && self.drag.take().is_some() {
            self.refresh_pointer_cursor();
        }
        let dragged_character = self
            .drag
            .as_ref()
            .and_then(|_| self.managed.as_ref().map(|session| session.character.id.as_str()));
        if let Some(session) = &self.managed {
            sync_drag_dance_pause(
                &mut self.drag_dance_pause,
                dragged_character,
                &session.store,
            );
        }
        if let Some(drag) = &self.drag {
            self.walk.yaw *= (-10.0 * dt).exp();
            self.drop_offset = placement.put(&mut self.walk, drag.target);
        }
        let drag_gravity = self
            .frame
            .as_ref()
            .and_then(|frame| frame.drag_gravity)
            .unwrap_or(0.0);
        let active_dance = self.managed.as_ref().and_then(|session| {
            let dance = session
                .store
                .get::<crate::management::DancePlayback>(crate::app::management::DANCE_PLAYBACK)
                .ok()
                .flatten()?;
            let participating = dance.character_id == session.character.id
                || dance.assignments.contains_key(&session.character.id);
            participating.then_some(dance)
        });
        let dancing = active_dance.is_some();
        let dance_changed = self.last_dancing != dancing;
        self.last_dancing = dancing;
        let window_snapshot = self.cursor.as_ref().and_then(|cursor| cursor.windows());
        let windows = window_snapshot.as_ref().map_or(&[][..], |snapshot| snapshot.windows.as_slice());
        let always_on_top = self.frame.as_ref().is_some_and(|frame| frame.always_on_top);
        if let Some(cursor) = &mut self.cursor {
            let _ = cursor.set_always_on_top(always_on_top);
        }
        let hover_snap = self.drag.as_ref().filter(|drag| is_snap_button(drag.button))
            .zip(self.pointer_position)
            .and_then(|(_, (x, y))| super::panels::snap_target(
                (x as f32 + self.output_origin.0 as f32, y as f32 + self.output_origin.1 as f32),
                self.output_origin, &placement, windows,
            ));
        let saved_snap = self.managed.as_ref().and_then(|session| session.character.taskbar_placement.clone());
        let snap = hover_snap.as_ref().or(saved_snap.as_ref());
        let support = snap.and_then(|snap| super::panels::resolve(snap, windows, self.output_origin, width));
        let window_attached = snap.and_then(|snap| snap.surface_id()).is_some();
        let attached_window_id = snap.and_then(|snap| snap.window.clone());
        self.window_hidden = snap
            .and_then(|snap| snap.surface_id())
            .and_then(|id| windows.iter().find(|window| window.id == id))
            .map_or_else(|| snap.is_some_and(|snap| snap.panel.is_some()), |window| !window.visible);
        let support_edge = snap.is_some_and(|snap| snap.support_edge);
        let snap_kind = support.and(snap).map(|snap| snap.window.clone());
        if saved_snap.as_ref().is_some_and(|snap| snap.window.is_some()) && support.is_none()
            && window_snapshot.is_some()
            && let Some(session) = &mut self.managed
        {
            let _ = crate::app::management::set_taskbar_placement(&session.character.id, None);
            session.character.taskbar_placement = None;
        }
        let snapped = support.is_some();
        let drag_gravity = if snapped { 0.0 } else { drag_gravity };
        let motion = {
            let mut playback = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            let input = MotionInput {
                dt: if self.frames > 0 { dt } else { 0.0 },
                animated: self.renderer.animated && !snapped,
                dragging: self.drag.is_some(),
                drag_gravity,
                hovered: self.hovered,
                dancing,
                has_frame: self.frame.is_some(),
                managed_settings: self.managed.as_ref().map(|s| &s.character.settings),
                locomotion: if snapped { None } else { self.frame.as_ref().and_then(|f| f.locomotion.as_ref()) },
                bounds,
                legacy_span,
            };
            step_motion(
                &mut self.walk,
                &mut self.drop_offset,
                &mut self.last_behavior,
                &mut playback,
                &placement,
                &input,
            )
        };
        let traveling = motion.traveling;
        if let Some(travel) = motion.travel {
            self.renderer.locomotion(travel);
        }
        if let Some((x, y)) = support {
            self.walk.reposition(x / pixels_per_meter, drag_bounds.0, drag_bounds.1);
            let seat_height = self.renderer.app.world().resource::<crate::app::animation::Playback>().seat_height;
            let inset = if support_edge {
                placement.support_offset(seat_height, pixels_per_meter)
            } else {
                0.0
            };
            self.drop_offset = y - inset - floor;
        }
        self.position = (self.walk.x * pixels_per_meter, floor + self.drop_offset);
        let window_offset = self.managed.as_ref()
            .map(|session| &session.character.settings.shared)
            .filter(|settings| settings.window_offset_enabled && snap.is_some())
            .map_or((0.0, 0.0), |settings| {
                let scale = self.scale as f32;
                (settings.window_offset_y as f32 * scale, 0.0)
            });
        self.renderer.set_camera_window_offset(window_offset.0, window_offset.1);
        let scale = self.scale as f32;
        if let Some(enabled) = self.frame.as_ref().and_then(|frame| frame.foot_ik) {
            self.renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>()
                .foot_ik = enabled;
        }
        self.renderer
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .debug_ik = self.frame.as_ref().is_some_and(|frame| frame.debug_ik);
        self.renderer
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .debug_skeleton = self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.debug_skeleton);
        let frame_offset = self.frame.as_ref().map_or((0, 0), |f| (f.x, f.y));
        let point = normalized_look_point(
            self.cursor.as_ref().and_then(|c| c.point()),
            self.output_origin,
            frame_offset,
            self.position,
            width,
            height,
        );
        if let Some(frame) = &self.frame {
            let mut look = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::look::Look>();
            look.debug = frame.debug_gaze;
            look.track_while_moving = self.managed.is_some();
            look.enabled = frame.mouse_tracking.unwrap_or(true);
            look.transition_seconds = frame.look_transition.unwrap_or(0.65);
        }
        if let Some(session) = &mut self.managed {
            let mut playback = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            sync_managed_playback(
                &session.character.id,
                &session.character.settings,
                &session.store,
                &mut session.lists,
                &mut session.audio,
                &mut session.last_dance_update,
                &mut playback,
                active_dance.as_ref(),
                pixels_per_meter,
                scale_changed || needs_placement || self.drag.is_some(),
                if self.frames > 0 { dt } else { 0.0 },
                self.walk.walking(),
                traveling && self.walk.blend > 0.0,
                snap_kind.as_ref().map(|id| id.as_deref()),
                self.drag.is_some(),
            );
        }
        self.renderer.look_at(point);
        let sample_silhouette =
            accepts_pointer && self.pointer.is_some() && self.hit_area == DragHitArea::Silhouette;
        // Widen the perspective camera's image during dances while keeping
        // its position, vertical field of view and screen-space center. A
        // moving camera cannot be cancelled by shifting a flat image: joints
        // at different depths would move by different amounts.
        let capture_width = if dancing { 2.0 * self.size.0 as f32 + width } else { width };
        let capture_left = self.position.0 + (width - capture_width) * 0.5;
        let viewport = [
            capture_left * scale,
            self.position.1 * scale,
            capture_width * scale,
            height * scale,
        ];
        let target_scale = scale.min(MAX_TARGET_DIMENSION as f32 / capture_width.max(height));
        self.renderer.resize_target(
            (capture_width * target_scale).round() as u32,
            (height * target_scale).round() as u32,
        )?;
        if self.managed.is_some() {
            if dance_changed {
                self.silhouette = Silhouette::default();
            }
            self.renderer.update_hit_capture(sample_silhouette, now, capture_width / width);
        }
        self.renderer.update(self.started.elapsed().as_secs_f32())?;
        let dance_offset = self.renderer.app.world()
            .resource::<crate::app::animation::Playback>()
            .dance_root_offset;
        let visual_position = (
            self.position.0 + dance_offset.x * pixels_per_meter,
            self.position.1 - dance_offset.y * pixels_per_meter,
        );
        if self.managed.is_some() {
            let (image, failed) = self.renderer.take_hit_capture();
            if !sample_silhouette || failed {
                self.silhouette = Silhouette::default();
            } else if let Some(image) = image {
                if std::env::var_os("DC_PMX_TRACE").is_some() {
                    eprintln!("mask alpha={} pos={:?} dimensions={width}x{height}", image.pixels().map(|p| p[3]).max().unwrap_or(0), self.position);
                }
                self.silhouette = Silhouette::from_image(&image);
            }
        }
        if let Some(session) = &mut self.managed {
            let stance = self
                .renderer
                .app
                .world()
                .resource::<crate::app::animation::Playback>()
                .stance_detected();
            if stance != session.stance_detected {
                let status = stance.map(|stance_detected| crate::management::FootPlantStatus {
                    character_id: session.character.id.clone(),
                    stance_detected,
                });
                if let Err(error) = session.store.set(
                    &character_key(FOOT_PLANT_STATUS, &session.character.id),
                    &status,
                ) {
                    eprintln!("Could not publish foot planting status: {error:#}");
                }
                session.stance_detected = stance;
            }
        }
        ensure!(
            self.frames > 0 || self.started.elapsed() < Duration::from_secs(90),
            "avatar startup timed out"
        );
        if let Some(image) = self.renderer.take_capture() {
            let image = image.map_err(anyhow::Error::msg)?;
            if let Some(path) = self.capture.take() {
                image
                    .save(&path)
                    .with_context(|| format!("saving {}", path.display()))?;
            }
        }
        if !self.renderer.ready() {
            return Ok(());
        }
        let hit_rects = if self.drag.is_some() && accepts_pointer {
            vec![Rect { x: 0, y: 0, width: self.size.0 as i32, height: self.size.1 as i32 }]
        } else if !accepts_pointer || self.pointer.is_none() {
            Vec::new()
        } else if self.hit_area == DragHitArea::Silhouette {
            self.silhouette
                .project((capture_left, self.position.1), (capture_width, height), self.size)
        } else {
            let body_width = width * self.renderer.body_width_fraction;
            let padding = 0.1 * body_width;
            let left = visual_position.0 + (width - body_width) * 0.5 + padding;
            let top = visual_position.1 + height * (1.0 - self.renderer.floor_fraction);
            let right = left + body_width - 2.0 * padding;
            let bottom = top + height * (2.0 * self.renderer.floor_fraction - 1.0);
            Rect::clipped([left, top, right, bottom], self.size)
                .into_iter()
                .collect()
        };
        let changed = input_region_needs_refresh(&self.input, &hit_rects, dance_changed);
        let region = if changed {
            let region = Region::new(&self.compositor)?;
            for rect in &hit_rects {
                region.add(rect.x, rect.y, rect.width, rect.height);
            }
            Some(region)
        } else {
            None
        };
        let presenter = self.presenter.as_mut().context("missing GPU presenter")?;
        // Free-roaming avatars and screen-bottom attachments stay above normal
        // windows. The pane mask applies only while following a window.
        let occlusion = if window_attached && !always_on_top {
            snap.and_then(|snap| snap.surface_id()).map_or_else(Vec::new, |window_id| {
                super::panels::occlusion_rects(windows, window_id, self.output_origin, (self.size.0 as f32, self.size.1 as f32))
            })
        } else {
            Vec::new()
        };
        let foreground_fraction = self.managed.as_ref().map_or(0.0, |session| {
            let settings = &session.character.settings.shared;
            if window_attached && settings.window_offset_enabled {
                (settings.window_offset_z as f32 / self.renderer.vertical.max(0.01)).clamp(0.0, 1.0)
            } else { 0.0 }
        });
        let mut submitted_at = None;
        if presenter.draw(
            &self.renderer,
            viewport,
            self.frame.as_ref().is_none_or(|f| f.enabled) && !self.window_hidden,
            &occlusion,
            foreground_fraction,
            || {
                submitted_at = Some(Instant::now());
                if let Some(region) = region.as_ref() {
                    layer
                        .wl_surface()
                        .set_input_region(Some(region.wl_region()));
                }
                layer.wl_surface().frame(qh, layer.wl_surface().clone());
            },
        )? {
            if changed {
                self.input = hit_rects;
                self.refresh_pointer_cursor();
            }
            self.frame_ready = false;
            if let Some(submitted_at) = submitted_at
                && let Some(snapshot) = &window_snapshot
                && let Some(window_id) = attached_window_id.as_deref()
                && let Some(cursor) = &mut self.cursor
            {
                cursor.trace_window_submission(snapshot, window_id, submitted_at, Duration::ZERO, Duration::ZERO);
            }
            self.frames += 1;
            if self.frames == 1 {
                self.selection.activate();
                self.publish_selection()?;
                if let Some(session) = &self.managed {
                    session.publish_status()?;
                }
                eprintln!(
                    "Desktop ready: live GPU layer-shell overlay; 30 FPS cap, keyboard=none, input=surface region, GPU presentation"
                );
            }
        }
        Ok(())
    }
    fn redraw(&mut self) {
        self.resized = true;
        self.frame_ready = true;
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl SeatHandler for State {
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
        if self.managed.is_some()
            && capability == Capability::Pointer
            && self.pointer.is_none()
            && let Ok(pointer) = self.seats.get_pointer_with_theme(
                qh,
                &seat,
                self.shm.wl_shm(),
                self.compositor.create_surface(qh),
                ThemeSpec::System,
            )
        {
            self.pointer = Some((seat, pointer));
        }
    }

    fn remove_capability(
        &mut self,
        connection: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.remove_seat(connection, qh, seat);
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self
            .pointer
            .as_ref()
            .is_some_and(|(current, _)| *current == seat)
        {
            self.pointer.take();
            self.clear_pointer();
        }
    }
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if !self
                .layer
                .as_ref()
                .is_some_and(|layer| *layer.wl_surface() == event.surface)
            {
                continue;
            }
            let (x, y) = event.position;
            match event.kind {
                PointerEventKind::Enter { .. } => {
                    self.pointer_position = Some(event.position);
                    self.cursor_icon = None;
                    self.refresh_pointer_cursor();
                }
                PointerEventKind::Leave { .. } => self.clear_pointer(),
                PointerEventKind::Press { button, .. }
                    if self.hovered && is_snap_button(button) =>
                {
                    if let Some(session) = &mut self.managed
                        && session.character.taskbar_placement.take().is_some()
                    {
                        let _ = crate::app::management::set_taskbar_placement(&session.character.id, None);
                    }
                    self.pointer_position = Some(event.position);
                    self.walk.interrupt_for_drag();
                    self.drag = Some(Drag {
                        grab_offset: (x - f64::from(self.position.0), y - f64::from(self.position.1)),
                        target: self.position,
                        button,
                    });
                    self.refresh_pointer_cursor();
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_position = Some(event.position);
                    if let Some(drag) = &mut self.drag {
                        drag.target = (
                            (x - drag.grab_offset.0) as f32,
                            (y - drag.grab_offset.1) as f32,
                        );
                    }
                    self.refresh_pointer_cursor();
                }
                PointerEventKind::Release { button, .. }
                    if self.drag.as_ref().is_some_and(|drag| drag.button == button) =>
                {
                    let drag = self.drag.take().expect("matching drag");
                    let placement = self.placement();
                    self.drop_offset = placement.put(&mut self.walk, drag.target);
                    if is_snap_button(button) {
                        let pointer = (x as f32 + self.output_origin.0 as f32, y as f32 + self.output_origin.1 as f32);
                        let windows = self.cursor.as_ref().and_then(|cursor| cursor.windows()).map(|snapshot| snapshot.windows).unwrap_or_default();
                        if let Some(snap) = super::panels::snap_target(pointer, self.output_origin, &placement, &windows)
                            && let Some(session) = &mut self.managed
                            && crate::app::management::set_taskbar_placement(&session.character.id, Some(snap.clone())).is_ok()
                        {
                            session.character.taskbar_placement = Some(snap);
                        }
                    }
                    self.pointer_position = Some(event.position);
                    self.refresh_pointer_cursor();
                }
                _ => {}
            }
        }
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        if self
            .layer
            .as_ref()
            .is_some_and(|layer| layer.wl_surface() == surface)
        {
            self.scale = factor;
            self.redraw();
        } else if self
            .pointer
            .as_ref()
            .is_some_and(|(_, pointer)| pointer.surface() == surface)
        {
            self.cursor_icon = None;
            self.refresh_pointer_cursor();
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
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_ready = true;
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
impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.configured = true;
        if configure.new_size.0 > 0 {
            self.size.0 = configure.new_size.0;
        }
        if configure.new_size.1 > 0 {
            self.size.1 = configure.new_size.1;
        }
        self.redraw();
    }
}
impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}
delegate_compositor!(State);
delegate_layer!(State);
delegate_output!(State);
delegate_seat!(State);
delegate_pointer!(State);
delegate_shm!(State);
delegate_registry!(State);

/// Keeps native controls operational without constructing GPU resources when no model can load.
pub fn wait_for_model(run_for: Option<Duration>) -> Result<()> {
    let mut events = EventLoop::<bool>::try_new()?;
    events
        .handle()
        .insert_source(
            Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?,
            |_, _, exit| *exit = true,
        )
        .map_err(|e| anyhow!("register empty-session signals: {e}"))?;
    if let Some(duration) = run_for {
        events
            .handle()
            .insert_source(Timer::from_duration(duration), |_, _, exit| {
                *exit = true;
                TimeoutAction::Drop
            })
            .map_err(|e| anyhow!("register empty-session deadline: {e}"))?;
    }
    eprintln!(
        "Desktop ready: no usable model; native controls remain available, renderer inactive"
    );
    let mut exit = false;
    while !exit {
        events.dispatch(None, &mut exit)?;
    }
    Ok(())
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::management::CharacterSettings;

    #[test]
    fn dance_stop_reapplies_the_existing_wayland_input_region() {
        let hit_area = [Rect { x: 20, y: 30, width: 40, height: 50 }];
        assert!(!input_region_needs_refresh(&hit_area, &hit_area, false));
        assert!(input_region_needs_refresh(&hit_area, &hit_area, true));
    }

    #[test]
    fn manual_drop_can_leave_and_reenter_the_wander_rectangle() {
        let placement = Placement {
            ppm: 100.0,
            floor: 640.0,
            top: 40.0,
            width: 200.0,
            height: 560.0,
            screen: (1024, 800),
        };
        let settings: CharacterSettings = serde_json::from_value(serde_json::json!({
            "size": 100, "roamingWidth": 1024, "roamingHeight": 800,
            "footIk": false, "debugIk": false, "debugSkeleton": false, "debugGaze": false,
            "wanderMode": "inArea",
            "wanderArea": {"x": -900, "y": 100, "width": 350, "height": 350}
        }))
        .unwrap();
        let (left, right, top, bottom) = placement.wander_bounds(&settings, (-1024, 0));
        let inside = |x, y| (left..=right).contains(&x) && (top..=bottom).contains(&y);
        let mut walk = Walk::default();
        let y = placement.put(&mut walk, (200.0, 180.0));
        assert!(inside(walk.x, y));
        let y = placement.put(&mut walk, (900.0, 580.0));
        assert!(!inside(walk.x, y));
        assert!(walk.x > right);
        let y = placement.put(&mut walk, (-500.0, -500.0));
        assert_eq!(walk.x, placement.horizontal_limits().0);
        assert_eq!(y, placement.top_offset());
    }

    #[test]
    fn full_screen_and_off_screen_modes_reach_and_cross_edges() {
        let placement = Placement {
            ppm: 100.0,
            floor: 640.0,
            top: 40.0,
            width: 200.0,
            height: 560.0,
            screen: (1000, 800),
        };
        let full: CharacterSettings = serde_json::from_value(serde_json::json!({
            "size": 100, "roamingWidth": 1000, "roamingHeight": 800,
            "footIk": false, "debugIk": false, "debugSkeleton": false, "debugGaze": false,
            "wanderMode": "fullScreen"
        }))
        .unwrap();
        let (left, right, _, _) = placement.wander_bounds(&full, (0, 0));
        assert_eq!((left, right), (-1.0, 9.0));
        let mut no_selected_area = full.clone();
        no_selected_area.shared.wander_mode = crate::management::WanderMode::InArea;
        no_selected_area.roaming_width = 300;
        assert_eq!(
            placement.wander_bounds(&no_selected_area, (0, 0)),
            placement.wander_bounds(&full, (0, 0)),
        );

        let off: CharacterSettings = serde_json::from_value(serde_json::json!({
            "size": 100, "roamingWidth": 1000, "roamingHeight": 800,
            "footIk": false, "debugIk": false, "debugSkeleton": false, "debugGaze": false,
            "wanderMode": "offScreen"
        }))
        .unwrap();
        let (left, right, _, _) = placement.wander_bounds(&off, (0, 0));
        assert_eq!((left, right), (-2.0, 10.0));
    }
}
