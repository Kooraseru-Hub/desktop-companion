//! Isolated experimental presentation path using a transparent, borderless XDG toplevel
//! whose screen position is updated directly by KWin via writable `frameGeometry`.

use super::{cursor::Cursor, present::Presenter};
use crate::app::{
    self,
    animation::Playback,
    cli::Options,
    content::{motions, resources, selection::Selection},
    preferences::Store,
    rendering::Renderer,
};
use anyhow::{Context, Result};
use calloop::{
    EventLoop,
    signals::{Signal, Signals},
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_output, delegate_registry, delegate_shm, delegate_xdg_shell,
    delegate_xdg_window,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell, XdgSurface,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{Shm, ShmHandler},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_output, wl_surface},
};

const WIDTH: u32 = 360;
const HEIGHT: u32 = 420;
const DEFAULT_OFFSET: (i32, i32) = (40, -290);
const APP_ID: &str = "desktop-companion-experimental";

struct ExperimentalState {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    window: Window,
    presenter: Presenter,
    renderer: Renderer,
    sit_clip: Option<Arc<crate::app::clip::Clip>>,
    sit_time: f32,
    configured: bool,
    scale: i32,
    paused: bool,
    pause_after: Option<Duration>,
    started_at: Instant,
    last_frame: Instant,
    frames: u64,
    running: bool,
    cursor: Option<Cursor>,
    target: Option<String>,
    offset: (i32, i32),
}

impl ExperimentalState {
    fn step(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        if !self.configured || !self.running {
            return Ok(());
        }
        if let Some(pause_after) = self.pause_after
            && !self.paused
            && self.started_at.elapsed() >= pause_after
        {
            self.paused = true;
            eprintln!(
                "Experimental XDG: paused character rendering at {:.2}s (retaining last submitted buffer; frameGeometry placement remains active)",
                self.started_at.elapsed().as_secs_f32()
            );
        }
        if self.paused {
            return Ok(());
        }
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0, 0.1);
        self.last_frame = now;
        if let Some(sit_clip) = &self.sit_clip {
            self.sit_time = (self.sit_time + dt).rem_euclid(sit_clip.duration.max(0.001));
            let mut playback = self.renderer.app.world_mut().resource_mut::<Playback>();
            playback.snapping = true;
            playback.managed_walk = None;
            playback.managed_idle = Some((Arc::clone(sit_clip), self.sit_time));
        } else {
            let mut playback = self.renderer.app.world_mut().resource_mut::<Playback>();
            playback.snapping = true;
        }
        self.renderer.update(dt)?;
        let phys_w = WIDTH * self.scale.max(1) as u32;
        let phys_h = HEIGHT * self.scale.max(1) as u32;
        let viewport = [0.0, 0.0, phys_w as f32, phys_h as f32];
        let surface = self.window.wl_surface().clone();
        if self
            .presenter
            .draw(&self.renderer, viewport, true, &[], 0.0, || {
                surface.frame(qh, surface.clone());
            })?
        {
            self.frames += 1;
            if self.frames == 1 {
                eprintln!(
                    "Experimental XDG ready: {}x{} (scale {}) app_id={APP_ID}, seated pose, empty input region",
                    WIDTH, HEIGHT, self.scale
                );
                if let Some(cursor) = &mut self.cursor {
                    let (target_id, target_class) = match self.target.as_deref() {
                        Some(t) if !t.is_empty() && t.starts_with('{') => (Some(t), None),
                        Some(t) if !t.is_empty() => (None, Some(t)),
                        _ => (None, None),
                    };
                    let _ = cursor.set_experimental_attachment(
                        true,
                        target_id,
                        target_class,
                        self.offset.0,
                        self.offset.1,
                    );
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn run(options: Options) -> Result<()> {
    let store = Store::user()?;
    let factory = resources::Factory::locate()?;
    let mut selection = Selection::read(&store, factory.as_ref())?;
    if !options.model.as_os_str().is_empty() {
        selection.request(options.model.clone());
    }
    let prepared = selection
        .prepare(&store)?
        .context("No character model configured for experimental XDG prototype")?;
    let clip = app::idle_clip(&options)?;
    let sit_list = motions::support_poses(true);
    let sit_clip = sit_list
        .clips
        .first()
        .and_then(|first| motions::load(std::path::Path::new(first)).ok())
        .map(Arc::new);

    let connection =
        Connection::connect_to_env().context("connect to Wayland; a live session is required")?;
    let (globals, queue) = registry_queue_init::<ExperimentalState>(&connection)?;
    let qh = queue.handle();
    let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM, Signal::SIGUSR1])?;

    let compositor = CompositorState::bind(&globals, &qh)?;
    let xdg_shell = XdgShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let outputs = OutputState::new(&globals, &qh);
    let registry = RegistryState::new(&globals);

    let renderer = Renderer::new(prepared, clip, options.foot_ik)?;

    let surface = compositor.create_surface(&qh);
    if let Ok(empty_input) = Region::new(&compositor) {
        surface.set_input_region(Some(empty_input.wl_region()));
    }
    let window = xdg_shell.create_window(surface, WindowDecorations::None, &qh);
    window.set_app_id(APP_ID);
    window.set_title("Desktop Companion Experimental");
    window.set_min_size(Some((WIDTH, HEIGHT)));
    window.set_max_size(Some((WIDTH, HEIGHT)));
    window.commit();

    let presenter = Presenter::from_app_xdg(&renderer.app, connection.clone(), window.clone())?;
    let mut cursor = Cursor::start(None).ok();
    let offset = options.attach_offset.unwrap_or(DEFAULT_OFFSET);
    if let Some(cursor) = &mut cursor {
        let (target_id, target_class) = match options.attach_target.as_deref() {
            Some(t) if !t.is_empty() && t.starts_with('{') => (Some(t), None),
            Some(t) if !t.is_empty() => (None, Some(t)),
            _ => (None, None),
        };
        let _ =
            cursor.set_experimental_attachment(true, target_id, target_class, offset.0, offset.1);
    }

    let mut event_loop: EventLoop<ExperimentalState> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();
    WaylandSource::new(connection.clone(), queue).insert(loop_handle.clone())?;

    loop_handle.insert_source(signals, |event, _, state| match event.signal() {
        Signal::SIGUSR1 => {
            state.paused = !state.paused;
            eprintln!("Experimental XDG: rendering paused={}", state.paused);
        }
        _ => {
            state.running = false;
        }
    })?;

    loop_handle
        .insert_source(
            Timer::from_duration(Duration::from_millis(33)),
            |_, _, _state| TimeoutAction::ToDuration(Duration::from_millis(33)),
        )
        .map_err(|error| anyhow::anyhow!("inserting frame timer: {error}"))?;

    let mut state = ExperimentalState {
        registry,
        outputs,
        compositor,
        shm,
        window,
        presenter,
        renderer,
        sit_clip,
        sit_time: 0.0,
        configured: false,
        scale: 1,
        paused: false,
        pause_after: options.pause_render_after.map(Duration::from_secs_f32),
        started_at: Instant::now(),
        last_frame: Instant::now(),
        frames: 0,
        running: true,
        cursor,
        target: options.attach_target,
        offset,
    };

    let deadline = options.run_for.map(|d| Instant::now() + d);
    while state.running {
        if let Some(deadline) = deadline
            && Instant::now() >= deadline
        {
            break;
        }
        event_loop.dispatch(Some(Duration::from_millis(16)), &mut state)?;
        if let Err(error) = state.step(&qh) {
            eprintln!("Experimental XDG step error: {error:#}");
            break;
        }
    }

    if let Some(cursor) = &mut state.cursor {
        let _ = cursor.set_experimental_attachment(false, None, None, 0, 0);
    }
    Ok(())
}

impl CompositorHandler for ExperimentalState {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        self.scale = new_factor.max(1);
        self.window.wl_surface().set_buffer_scale(self.scale);
        let phys_w = WIDTH * self.scale as u32;
        let phys_h = HEIGHT * self.scale as u32;
        let _ = self.presenter.configure(phys_w, phys_h);
        let _ = self.renderer.resize_target(phys_w, phys_h);
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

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

impl OutputHandler for ExperimentalState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl WindowHandler for ExperimentalState {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.running = false;
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        window: &Window,
        _configure: WindowConfigure,
        _serial: u32,
    ) {
        window
            .xdg_surface()
            .set_window_geometry(0, 0, WIDTH as i32, HEIGHT as i32);
        window.wl_surface().set_buffer_scale(self.scale.max(1));
        if let Ok(empty_input) = Region::new(&self.compositor) {
            window
                .wl_surface()
                .set_input_region(Some(empty_input.wl_region()));
        }
        let phys_w = WIDTH * self.scale.max(1) as u32;
        let phys_h = HEIGHT * self.scale.max(1) as u32;
        if let Err(error) = self.presenter.configure(phys_w, phys_h) {
            eprintln!("Experimental XDG configure error: {error:#}");
            self.running = false;
            return;
        }
        let _ = self.renderer.resize_target(phys_w, phys_h);
        self.configured = true;
        let _ = self.step(qh);
    }
}

impl ShmHandler for ExperimentalState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for ExperimentalState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState];
}

delegate_compositor!(ExperimentalState);
delegate_output!(ExperimentalState);
delegate_shm!(ExperimentalState);
delegate_xdg_shell!(ExperimentalState);
delegate_xdg_window!(ExperimentalState);
delegate_registry!(ExperimentalState);
