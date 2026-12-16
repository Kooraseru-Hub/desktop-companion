use super::frame::Frame;
use super::hit_area::{Rect, Silhouette};
use super::present::Presenter;
use crate::app::rendering::{HEIGHT, MAX_TARGET_DIMENSION, Renderer, WIDTH};
use crate::app::{
    management::{
        FOOT_PLANT_STATUS, OVERLAY_PAUSED, RENDERER_STATUS, active_character, character_key,
    },
    navigation::Walk,
    preferences::Store,
};
use crate::management::{
    Behavior, BehaviorProfile, Character, CharacterSettings, DragHitArea, HoverBehavior, WanderArea,
    WanderMode,
};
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
            cursor: match super::cursor::Cursor::start() {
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
        let interval = Duration::from_secs_f64(1.0 / 30.0);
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

/// Keep the output-wide drag limits separate from the autonomous walk limits.
struct Placement {
    ppm: f32,
    floor: f32,
    top: f32,
    width: f32,
    screen: (u32, u32),
}

impl Placement {
    fn horizontal_limits(&self) -> (f32, f32) {
        (
            -self.width * 0.75 / self.ppm,
            (self.screen.0 as f32 - self.width * 0.25) / self.ppm,
        )
    }

    fn top_offset(&self) -> f32 {
        (-self.floor - self.top).min(0.0)
    }

    fn put(&self, walk: &mut Walk, target: (f32, f32)) -> f32 {
        let (left, right) = self.horizontal_limits();
        walk.reposition(target.0 / self.ppm, left, right);
        (target.1 - self.floor).clamp(self.top_offset(), 0.0)
    }

    fn wander_bounds(
        &self,
        settings: &CharacterSettings,
        origin: (i32, i32),
    ) -> (f32, f32, f32, f32) {
        let (ox, oy) = origin;
        let (width, height) = self.screen;
        match settings.shared.wander_mode {
            WanderMode::InArea => {
                let rect = settings.wander_area.and_then(|area| {
                    let x = i64::from(area.x) - i64::from(ox);
                    let y = i64::from(area.y) - i64::from(oy);
                    (x >= 0
                        && y >= 0
                        && x + i64::from(area.width) <= i64::from(width)
                        && y + i64::from(area.height) <= i64::from(height))
                    .then_some((x as f32, y as f32, area.width as f32, area.height as f32))
                });
                let (x, y, w, h) = rect.unwrap_or_else(|| {
                    let w = settings.roaming_width.min(width);
                    let h = settings.roaming_height.min(height);
                    ((width - w) as f32, (height - h) as f32, w as f32, h as f32)
                });
                let (min_x, max_x) = self.horizontal_limits();
                let half = self.width * 0.5;
                let left = ((x - half) / self.ppm).clamp(min_x, max_x);
                let right = ((x + w - half) / self.ppm).clamp(left, max_x);
                let bottom = (y + h - height as f32).clamp(self.top_offset(), 0.0);
                let upper = (y - self.floor - self.top).clamp(self.top_offset(), bottom);
                (left, right, upper, bottom)
            }
            WanderMode::FullScreen => {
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

struct Drag {
    grab_offset: (f64, f64),
    target: (f32, f32),
    last_target: (f32, f32),
}

struct ManagedSession {
    character: Character,
    store: Store,
    lists: super::playlist::PlaybackLists,
    stance_detected: Option<bool>,
    audio: Option<crate::app::audio::AudioPlayer>,
    last_dance_update: u64,
}

impl ManagedSession {
    fn new(character: Character, store: Store) -> Self {
        let settings = &character.settings.shared;
        let lists = super::playlist::PlaybackLists::new(
            &settings.idle_playlist,
            &settings.walk_playlist,
            &store,
        );
        Self {
            character,
            store,
            lists,
            stance_detected: None,
            audio: None,
            last_dance_update: 0,
        }
    }

    fn publish_status(&self) -> Result<()> {
        let name = &self.character.identity.name;
        let status = self.lists.warning.as_ref().map_or_else(
            || format!("Rendering {name}"),
            |warning| format!("Rendering {name} · {warning}"),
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
impl State {
    fn managed_frame(&self, character: &Character) -> Result<Frame> {
        let outputs = self
            .outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output));
        let mut fallback = None;
        for output in outputs.filter(|info| info.name.is_some()) {
            if let Some(area) = character.settings.wander_area
                && area_origin(area, &output).is_some()
            {
                let frame =
                    super::managed::frame(character, output.name.unwrap(), output.logical_size);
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
        let frame = super::managed::frame(character, output.name.unwrap(), output.logical_size);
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
        let status_changed = idle.is_some()
            || walk.is_some()
            || character.identity.name != session.character.identity.name;
        if idle.is_some() || walk.is_some() {
            session.lists.replace(idle, walk, &session.store);
        }
        let reset_position = character.position_revision != session.character.position_revision;
        session.character = character;
        if self.frames > 0 && status_changed {
            session.publish_status()?;
        }
        if reset_position {
            self.placed = false;
            self.drag = None;
            self.refresh_pointer_cursor();
        }
        if self.frame.as_ref() != Some(&frame) {
            self.apply_frame(Some(frame), qh)?;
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
        self.managed.as_ref().is_some_and(|session| {
            session.character.settings.shared.behavior_profile != BehaviorProfile::Ambient
        })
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
        let height = HEIGHT as f32 * self.avatar_scale;
        let width = WIDTH as f32 * self.avatar_scale;
        Placement {
            ppm: height / self.renderer.vertical,
            floor: self.size.1 as f32 - height * self.renderer.floor_fraction,
            top: height * (1.0 - self.renderer.floor_fraction),
            width,
            screen: self.size,
        }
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
        let mut drag_delta = bevy::math::Vec2::ZERO;
        if let Some(drag) = &mut self.drag {
            drag_delta = bevy::math::Vec2::new(
                (drag.target.0 - drag.last_target.0) / pixels_per_meter.max(1.0),
                (drag.target.1 - drag.last_target.1) / pixels_per_meter.max(1.0),
            );
            drag.last_target = drag.target;
            self.walk.yaw *= (-10.0 * dt).exp();
            self.drop_offset = placement.put(&mut self.walk, drag.target);
        }
        let drag_gravity = self
            .frame
            .as_ref()
            .and_then(|frame| frame.drag_gravity)
            .unwrap_or(0.0);
        let ragdoll_active = {
            let mut playback = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            playback.ragdoll.step(
                self.drag.is_some(),
                drag_delta,
                if self.frames > 0 { dt } else { 0.0 },
                &mut self.drop_offset,
                pixels_per_meter,
                drag_gravity,
            );
            playback.ragdoll.is_active()
        };
        let (start, end, inside) =
            bounds.map_or((0.0, legacy_span, true), |(left, right, upper, bottom)| {
                let inside = (left..=right).contains(&self.walk.x)
                    && (upper..=bottom).contains(&self.drop_offset);
                (left, right, inside)
            });
        let roaming = self.frame.is_some()
            && inside
            && self
                .managed
                .as_ref()
                .is_none_or(|session| session.character.settings.shared.behavior == Behavior::Roam);
        let hover_stops_travel = self.hovered
            && self.managed.as_ref().is_none_or(|session| {
                session.character.settings.shared.hover_behavior == HoverBehavior::Stop
            });
        let active_dance = self.managed.as_ref().and_then(|session| {
            let dance = session
                .store
                .get::<crate::management::DancePlayback>(crate::app::management::DANCE_PLAYBACK)
                .ok()
                .flatten()?;
            (dance.character_id == session.character.id).then_some(dance)
        });
        let dancing = active_dance.is_some();
        let traveling =
            roaming && !hover_stops_travel && self.drag.is_none() && !ragdoll_active && !dancing;
        if dancing && self.drag.is_none() {
            self.walk.yaw *= (-8.0 * dt).exp();
        }
        if traveling && self.renderer.animated {
            let playback = self
                .renderer
                .app
                .world()
                .resource::<crate::app::animation::Playback>();
            let duration = self
                .frame
                .as_ref()
                .and_then(|frame| frame.locomotion.as_ref())
                .map_or_else(
                    || playback.walk_duration(),
                    |behavior| playback.walk_period(behavior.speed / pixels_per_meter),
                );
            self.walk.configure_motion(pixels_per_meter, duration);
            self.walk.x -= start;
            self.walk.advance(dt, end - start);
            self.walk.x = (self.walk.x + start).clamp(start, end);
            let phase = self.walk.phase_name();
            if phase != self.last_behavior {
                eprintln!(
                    "Behavior: {phase}; x={:.3}m, facing={:.1}deg",
                    self.walk.x,
                    self.walk.yaw.to_degrees()
                );
                self.last_behavior = phase;
            }
            self.renderer
                .locomotion(crate::app::animation::Travel::from(&self.walk));
        }
        if !roaming && self.managed.is_none() {
            self.walk = Walk::default();
            self.renderer
                .locomotion(crate::app::animation::Travel::default());
        } else if !traveling {
            if self.drag.is_some() {
                self.walk.x = self.walk.x.clamp(drag_bounds.0, drag_bounds.1);
            }
            self.renderer.locomotion(crate::app::animation::Travel {
                x: self.walk.x,
                yaw: self.walk.yaw,
                idle: true,
                reset_plants: self.drag.is_some(),
                ..Default::default()
            });
        }
        let dance_hips_x = if dancing {
            let dance_x = self
                .renderer
                .app
                .world()
                .resource::<crate::app::animation::Playback>()
                .dance_hips_x;
            let followed_x = (self.walk.x + dance_x).clamp(start, end);
            self.renderer.set_camera_x(followed_x);
            followed_x
        } else {
            self.walk.x
        };
        self.drop_offset = self.drop_offset.clamp(placement.top_offset(), 0.0);
        self.position = (dance_hips_x * pixels_per_meter, floor + self.drop_offset);
        let scale = self.scale as f32;
        let viewport = [
            self.position.0 * scale,
            self.position.1 * scale,
            width * scale,
            height * scale,
        ];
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
        let point = self.cursor.as_ref().and_then(|c| c.point()).map(|p| {
            let (fx, fy) = self.frame.as_ref().map_or((0, 0), |f| (f.x, f.y));
            let x = p.x - (self.output_origin.0 + fx) as f32 - self.position.0;
            let y = p.y - (self.output_origin.1 + fy) as f32 - self.position.1;
            [x / width * 2.0 - 1.0, y / height * 2.0 - 1.0]
        });
        if let Some(frame) = &self.frame {
            let mut look = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::look::Look>();
            look.debug = frame.debug_gaze;
            look.track_while_moving = self.managed.is_some();
            look.enabled = frame.mouse_tracking.unwrap_or(true) && self.drag.is_none() && !dancing;
            look.transition_seconds = frame.look_transition.unwrap_or(0.65);
        }
        if let Some(session) = &mut self.managed {
            let mut playback = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            playback.dancing = dancing;
            playback.dance_locks = self.frame.as_ref().map_or([false; 3], |frame| {
                [frame.dance_lock_x, frame.dance_lock_y, frame.dance_lock_z]
            });
            playback.plant_pixels_per_meter = pixels_per_meter;
            if scale_changed || needs_placement || self.drag.is_some() || dancing {
                playback.clear_foot_plants();
            }
            if let Some(dance) = active_dance {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let mut dance_time = if dance.playing {
                    dance.position_seconds
                        + (now_ms.saturating_sub(dance.updated_unix_ms)) as f64 / 1000.0
                } else {
                    dance.position_seconds
                };
                let audio_file =
                    crate::app::content::motions::audio_path(std::path::Path::new(&dance.clip));
                if audio_file.is_some() && session.audio.is_none() {
                    session.audio = crate::app::audio::AudioPlayer::new().ok();
                }
                let seek_hint = dance.updated_unix_ms != session.last_dance_update;
                session.last_dance_update = dance.updated_unix_ms;
                if let Some(audio) = &mut session.audio {
                    audio.sync(
                        audio_file.as_deref(),
                        dance.playing,
                        dance_time,
                        dance.volume,
                        seek_hint,
                    );
                    if dance.playing
                        && !seek_hint
                        && let Some(audio_pos) = audio.position()
                    {
                        dance_time = audio_pos;
                    }
                }
                if dance_time >= dance.duration_seconds {
                    let _ = session.store.set(
                        crate::app::management::DANCE_PLAYBACK,
                        &Option::<crate::management::DancePlayback>::None,
                    );
                    if let Some(audio) = &mut session.audio {
                        audio.stop();
                    }
                    session.lists.advance(
                        &mut playback,
                        if self.frames > 0 { dt } else { 0.0 },
                        self.walk.walking(),
                        traveling && self.walk.blend > 0.0,
                    );
                } else {
                    session.lists.play_dance(
                        &mut playback,
                        &dance.clip,
                        dance_time as f32,
                        &session.store,
                    );
                }
            } else {
                if let Some(audio) = &mut session.audio {
                    audio.stop();
                }
                session.lists.advance(
                    &mut playback,
                    if self.frames > 0 { dt } else { 0.0 },
                    self.walk.walking(),
                    traveling && self.walk.blend > 0.0,
                );
            }
        }
        self.renderer.look_at(point);
        let sample_silhouette =
            accepts_pointer && self.pointer.is_some() && self.hit_area == DragHitArea::Silhouette;
        if self.managed.is_some() {
            self.renderer.update_hit_capture(sample_silhouette, now);
        }
        let target_scale = (avatar_scale * scale)
            .min(MAX_TARGET_DIMENSION as f32 / WIDTH.max(HEIGHT) as f32);
        self.renderer.resize_target(
            (WIDTH as f32 * target_scale).round() as u32,
            (HEIGHT as f32 * target_scale).round() as u32,
        )?;
        self.renderer.update(self.started.elapsed().as_secs_f32())?;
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
        let hit_rects = if !accepts_pointer || self.pointer.is_none() {
            Vec::new()
        } else if self.hit_area == DragHitArea::Silhouette {
            self.silhouette
                .project(self.position, (width, height), self.size)
        } else {
            let body_width = width * self.renderer.body_width_fraction;
            let padding = 0.1 * body_width;
            let left = self.position.0 + (width - body_width) * 0.5 + padding;
            let top = self.position.1 + height * (1.0 - self.renderer.floor_fraction);
            let right = left + body_width - 2.0 * padding;
            let bottom = top + height * (2.0 * self.renderer.floor_fraction - 1.0);
            Rect::clipped([left, top, right, bottom], self.size)
                .into_iter()
                .collect()
        };
        let changed = hit_rects != self.input;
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
        if presenter.draw(
            &self.renderer,
            viewport,
            self.frame.as_ref().is_none_or(|f| f.enabled),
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
                self.input = hit_rects;
                self.refresh_pointer_cursor();
            }
            self.frame_ready = false;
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
        const PRIMARY_BUTTON: u32 = 0x110;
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
                PointerEventKind::Press {
                    button: PRIMARY_BUTTON,
                    ..
                } if self.hovered => {
                    self.walk.interrupt_for_drag();
                    self.drag = Some(Drag {
                        grab_offset: (
                            x - f64::from(self.position.0),
                            y - f64::from(self.position.1),
                        ),
                        target: self.position,
                        last_target: self.position,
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
                PointerEventKind::Release {
                    button: PRIMARY_BUTTON,
                    ..
                } => {
                    if let Some(drag) = self.drag.take() {
                        self.drop_offset = self.placement().put(&mut self.walk, drag.target);
                        self.pointer_position = Some(event.position);
                        self.refresh_pointer_cursor();
                    }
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

    #[test]
    fn manual_drop_can_leave_and_reenter_the_wander_rectangle() {
        let placement = Placement {
            ppm: 100.0,
            floor: 640.0,
            top: 40.0,
            width: 200.0,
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
