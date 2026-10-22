use super::frame::Frame;
use crate::app::navigation::Walk;
use crate::app::rendering::Renderer;
use crate::hosts::linux::present::Presenter;
use anyhow::{Context, Result, anyhow, ensure};
use calloop::{
    EventLoop,
    signals::{Signal, Signals},
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, EventQueue, QueueHandle,
    globals::{GlobalList, registry_queue_init},
    protocol::{wl_output, wl_surface},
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
    ) -> Result<()> {
        let qh = self.queue.handle();
        let compositor = CompositorState::bind(&self.globals, &qh)?;
        if capture.is_some() {
            renderer.request_capture();
        }
        let mut state = State {
            selection,
            presenter: None,
            cursor: match crate::hosts::linux::cursor::Cursor::start() {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("Cursor tracking unavailable: {e:#}");
                    None
                }
            },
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
        state.apply_frame(Frame::read()?, &qh)?;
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
                    let _ = state.selection.publish();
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
        eprintln!(
            "Desktop stopped: {} GPU frames in {:.2}s; maximum foot IK error {:.6}m",
            state.frames,
            state.started.elapsed().as_secs_f32(),
            state.renderer.max_foot_error()
        );
        state.selection.active = None;
        state.selection.publish()?;
        let failure = state.error.take();
        drop(state);
        self.connection.flush()?;
        if let Some(error) = failure {
            return Err(error);
        }
        eprintln!("Desktop surface destroyed cleanly");
        Ok(())
    }
}

// GPU presentation drops before its engine, layer role, and connection.
struct State {
    selection: crate::app::content::selection::Selection,
    presenter: Option<Presenter>,
    cursor: Option<crate::hosts::linux::cursor::Cursor>,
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
        self.frame = frame;
        self.redraw();
        Ok(())
    }
    fn draw(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        if self.last_frame_poll.elapsed() >= Duration::from_millis(80) {
            self.last_frame_poll = Instant::now();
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
        if !self.configured || !self.frame_ready {
            return Ok(());
        }
        if self.frames > 0 && !self.renderer.animated && !self.resized && self.capture.is_none() {
            return Ok(());
        }
        let layer = self.layer.as_ref().context("missing frame layer")?.clone();
        let presenter = self.presenter.as_mut().context("missing GPU presenter")?;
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
            presenter.configure(width, height)?;
            self.resized = false;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_update).as_secs_f32();
        self.last_update = now;
        // Frame bounds clip the character; they never change her logical size.
        let avatar_scale = self
            .frame
            .as_ref()
            .and_then(|f| f.avatar_scale)
            .unwrap_or(1.0);
        if avatar_scale != self.avatar_scale {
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
        let height = 560.0 * avatar_scale;
        let width = 480.0 * avatar_scale;
        let pixels_per_meter = height / self.renderer.vertical;
        let span = (self.size.0 as f32 - width).max(0.0) / pixels_per_meter;
        if self.frame.is_some() && self.renderer.animated {
            let playback = self
                .renderer
                .app
                .world()
                .resource::<crate::app::animation::Playback>();
            let duration = playback
                .reference
                .as_ref()
                .map_or(playback.walk_clip.duration, |r| r.walk_duration());
            self.walk.configure_motion(pixels_per_meter, duration);
            self.walk.advance(dt, span);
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
        if self.frame.is_none() {
            self.walk = Walk::default();
            self.renderer
                .locomotion(crate::app::animation::Travel::default());
        }
        let scale = self.scale as f32;
        let viewport = [
            self.walk.x * pixels_per_meter * scale,
            (self.size.1 as f32 - height * self.renderer.floor_fraction) * scale,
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
            let x = p.x - (self.output_origin.0 + fx) as f32 - self.walk.x * pixels_per_meter;
            let y = p.y
                - (self.output_origin.1 + fy) as f32
                - (self.size.1 as f32 - height * self.renderer.floor_fraction);
            [x / width * 2.0 - 1.0, y / height * 2.0 - 1.0]
        });
        if let Some(frame) = &self.frame {
            let mut look = self
                .renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::look::Look>();
            look.debug = frame.debug_gaze;
            look.enabled = frame.mouse_tracking.unwrap_or(true);
            look.transition_seconds = frame.look_transition.unwrap_or(0.65);
        }
        self.renderer.look_at(point);
        self.renderer.update(self.started.elapsed().as_secs_f32())?;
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
        if presenter.draw(
            &self.renderer,
            viewport,
            self.frame.as_ref().is_none_or(|f| f.enabled),
            || {
                layer.wl_surface().frame(qh, layer.wl_surface().clone());
            },
        )? {
            self.frame_ready = false;
            self.frames += 1;
            if self.frames == 1 {
                self.selection.activate();
                self.selection.publish()?;
                eprintln!(
                    "Desktop ready: live GPU layer-shell overlay; 30 FPS cap, keyboard=none, input=empty, per-frame CPU readback=none"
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

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.scale = factor;
        self.redraw();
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
