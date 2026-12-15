//! Windows controller: native tray, bounded render readbacks and transactional models.

/// Compiled Windows backend; owns the native session without owning content decoding.
pub(crate) struct Native;

impl crate::host_api::DesktopHost for Native {
    fn run(options: Options) -> Result<()> {
        run(options)
    }

    fn diagnostics() -> Result<bool> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let Some(command) = args.first().and_then(|value| value.to_str()) else {
            return Ok(false);
        };
        match command {
            "--windows-host-check" => {
                ensure!(args.len() == 1, "--windows-host-check takes no arguments");
                companion_windows_host::probe()?;
            }
            "--windows-controls-preview" | "--windows-selection-preview" => {
                ensure!(
                    args.len() == 2,
                    "Windows preview requires exactly one PNG path"
                );
                let (width, height, pixels) = if command == "--windows-selection-preview" {
                    companion_windows_host::selection_preview()?
                } else {
                    companion_windows_host::controls_preview()?
                };
                image::RgbaImage::from_raw(width, height, pixels)
                    .context("invalid controls preview")?
                    .save(&args[1])?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
use crate::app::animation;
use crate::app::animation::look;
use crate::app::cli::Options;
use crate::app::clip;
use crate::app::content::motions;
use crate::app::content::providers as packages;
use crate::app::navigation::Walk;
use crate::app::rendering::Renderer;
use anyhow::{Context, Result, bail, ensure};
use companion_windows_host::{Controls, Event, Host, Rect};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    model: Option<PathBuf>,
    visible: bool,
    tracking: bool,
    foot_ik: bool,
    roaming: bool,
    frame_limit: u32,
    area: Option<Rect>,
    look_transition: f32,
    animations: Option<motions::Selection>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: None,
            visible: true,
            tracking: true,
            foot_ik: false,
            roaming: false,
            frame_limit: 60,
            area: None,
            look_transition: 0.65,
            animations: None,
        }
    }
}

impl Settings {
    fn controls(&self, running: bool) -> Controls {
        Controls {
            running,
            tracking: self.tracking,
            foot_ik: self.foot_ik,
            roaming: self.roaming,
            frame_limit: self.frame_limit,
            look_transition_ms: (self.look_transition * 1000.0).round() as u32,
            area: self.area,
        }
    }
    fn path() -> Result<PathBuf> {
        Ok(
            PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unavailable")?)
                .join("desktop-companion/settings.json"),
        )
    }

    fn read() -> Result<Self> {
        let mut store = crate::app::preferences::Store::user()?;
        if store.get::<Self>("platform.windows")?.is_none() {
            let legacy = Self::path()?;
            let initial = if legacy.is_file() {
                ensure!(
                    std::fs::metadata(&legacy)?.len() <= 16 * 1024,
                    "Windows settings exceed size limit"
                );
                let settings: Self = serde_json::from_slice(&std::fs::read(legacy)?)?;
                settings.validate()?;
                settings
            } else {
                Self::default()
            };
            let mut values = serde_json::Map::new();
            values.insert("platform.windows".into(), serde_json::to_value(&initial)?);
            values.insert("mouse_tracking".into(), serde_json::json!(initial.tracking));
            values.insert("foot_ik".into(), serde_json::json!(initial.foot_ik));
            values.insert(
                "look_transition".into(),
                serde_json::json!(initial.look_transition),
            );
            if let Some(path) = initial.model.clone() {
                values.insert(
                    "model.primary".into(),
                    serde_json::to_value(crate::app::content::selection::AssetRef { path })?,
                );
            }
            store.import("windows-json", &values)?;
        }
        let mut settings = store.get::<Self>("platform.windows")?.unwrap_or_default();
        settings.tracking = store.get("mouse_tracking")?.unwrap_or(settings.tracking);
        settings.foot_ik = store.get("foot_ik")?.unwrap_or(settings.foot_ik);
        settings.look_transition = store
            .get("look_transition")?
            .unwrap_or(settings.look_transition);
        settings.validate()?;
        Ok(settings)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.frame_limit <= 1000,
            "frame limit must be 0 (Unlimited) through 1000"
        );
        ensure!(
            self.look_transition.is_finite() && (0.2..=3.0).contains(&self.look_transition),
            "look transition must be 0.2 through 3.0 seconds"
        );
        Ok(())
    }

    fn save(&self) -> Result<()> {
        self.validate()?;
        let store = crate::app::preferences::Store::user()?;
        store.set("platform.windows", self)?;
        store.set("mouse_tracking", &self.tracking)?;
        store.set("foot_ik", &self.foot_ik)?;
        store.set("look_transition", &self.look_transition)?;
        Ok(())
    }
}

struct Avatar {
    renderer: Renderer,
    path: PathBuf,
    started: Instant,
    walk: Walk,
    pixels: Option<RgbaImage>,
    last_phase: &'static str,
    metrics: Metrics,
    upload: Option<Rect>,
}

#[derive(Default)]
struct Metrics {
    updates: u64,
    captures: u64,
    presents: u64,
    render: Duration,
    presentation: Duration,
    first_capture: Option<Instant>,
    first_present: Option<Instant>,
    last_capture: Option<Instant>,
    model_load: Duration,
    animation_load: Duration,
    capture_intervals: Vec<f64>,
    render_samples: Vec<f64>,
    profiling: bool,
}

impl Metrics {
    fn percentile(samples: &[f64], quantile: f64) -> f64 {
        if samples.is_empty() {
            return 0.0;
        }
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let index = ((sorted.len() as f64 * quantile).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        sorted[index]
    }

    fn report(&self) -> serde_json::Value {
        let seconds = self
            .first_capture
            .zip(self.last_capture)
            .map_or(0.0, |(first, last)| (last - first).as_secs_f64());
        serde_json::json!({
            "updates": self.updates, "captures": self.captures, "presents": self.presents,
            "capture_fps": if seconds > 0.0 { self.captures.saturating_sub(1) as f64 / seconds } else { 0.0 },
            "render_ms_per_update": self.render.as_secs_f64() * 1000.0 / self.updates.max(1) as f64,
            "model_load_ms": self.model_load.as_secs_f64() * 1000.0,
            "animation_load_ms": self.animation_load.as_secs_f64() * 1000.0,
            "capture_interval_p95_ms": Self::percentile(&self.capture_intervals, 0.95),
            "capture_interval_p99_ms": Self::percentile(&self.capture_intervals, 0.99),
            "render_p95_ms": Self::percentile(&self.render_samples, 0.95),
            "render_p99_ms": Self::percentile(&self.render_samples, 0.99),
            "capture_interval_samples": self.capture_intervals.len(),
            "render_samples": self.render_samples.len(),
            "presentation_ms_per_upload": self.presentation.as_secs_f64() * 1000.0 / self.presents.max(1) as f64,
        })
    }
}

impl Avatar {
    fn load(path: &Path, options: &Options, settings: &Settings) -> Result<Self> {
        let load_started = Instant::now();
        if let Some(failure) =
            packages::model_requirement(path, &crate::app::preferences::Store::user()?)?
        {
            bail!("{}", failure.detail);
        }
        let model = packages::model(path)?;
        let path = model.path.clone();
        let selected = settings
            .animations
            .clone()
            .map(Ok)
            .unwrap_or_else(motions::selection)?;
        let idle_started = Instant::now();
        let idle_path = options
            .animation
            .clone()
            .or(selected.idle.as_ref().map(PathBuf::from));
        let idle = if options.tpose {
            None
        } else {
            Some(if let Some(path) = &idle_path {
                motions::load(path)?
            } else if let Some(path) = crate::app::content::resources::default_asset("idle")? {
                motions::load(&path)?
            } else {
                clip::Clip::bundled_idle()?
            })
        };
        let reference =
            if options.tpose || options.animation.is_some() || options.walk_animation.is_some() {
                None
            } else {
                selected
                    .mate_reference
                    .as_ref()
                    .map(|path| {
                        crate::app::animation::mate::Reference::load(Path::new(path), &model.path)
                    })
                    .transpose()?
            };
        let idle_load = if options.tpose {
            Duration::ZERO
        } else {
            idle_started.elapsed()
        };
        let mut renderer = Renderer::with_reference(model, idle, settings.foot_ik, reference)?;
        let mut animation_load = idle_load;
        let walk = options
            .walk_animation
            .clone()
            .or(selected.walk.map(PathBuf::from));
        let walk = match walk {
            Some(path) => Some(path),
            None => crate::app::content::resources::default_asset("walk")?,
        };
        if let Some(path) = walk {
            let mut playback = renderer
                .app
                .world_mut()
                .resource_mut::<animation::Playback>();
            if playback.reference.is_none() {
                playback.live = None;
                let walk_started = Instant::now();
                playback.walk_clip = motions::load(&path)?;
                animation_load += walk_started.elapsed();
            }
        }
        renderer.stream_frames();
        let mut walk = Walk::default();
        if let Some(behavior) = crate::app::preferences::Store::user()?
            .get::<crate::app::navigation::Behavior>("locomotion")?
        {
            walk.configure_behavior(behavior)?;
        }
        Ok(Self {
            renderer,
            path,
            started: Instant::now(),
            walk,
            pixels: None,
            last_phase: "idle",
            metrics: Metrics {
                model_load: load_started.elapsed(),
                animation_load,
                profiling: std::env::var_os("DESKTOP_COMPANION_PROFILE").is_some(),
                ..Metrics::default()
            },
            upload: None,
        })
    }

    fn tick(
        &mut self,
        host: &mut Host,
        settings: &Settings,
        dt: f32,
        display: bool,
    ) -> Result<bool> {
        let area = host.resolve_area(settings.area)?;
        let rect = placement(area, host.scale(), 0.0);
        self.renderer.resize_target(rect.width, rect.height)?;
        let pixels_per_meter = rect.height as f32 / self.renderer.vertical;
        if settings.roaming && self.renderer.animated {
            let playback = self.renderer.app.world().resource::<animation::Playback>();
            let duration = playback.walk_duration();
            self.walk.configure_motion(pixels_per_meter, duration);
            self.walk.advance(
                dt,
                area.width.saturating_sub(rect.width) as f32 / pixels_per_meter,
            );
            self.renderer
                .locomotion(animation::Travel::from(&self.walk));
            let phase = self.walk.phase_name();
            if phase != self.last_phase {
                eprintln!("Behavior: {phase}");
                self.last_phase = phase;
            }
        } else {
            self.renderer.locomotion(animation::Travel::default());
        }
        let rect = if settings.roaming {
            placement(
                area,
                host.scale(),
                self.walk.x * pixels_per_meter - area.width.saturating_sub(rect.width) as f32,
            )
        } else {
            rect
        };
        self.renderer
            .app
            .world_mut()
            .resource_mut::<animation::Playback>()
            .foot_ik = settings.foot_ik;
        {
            let mut look = self.renderer.app.world_mut().resource_mut::<look::Look>();
            look.enabled = settings.tracking;
            look.transition_seconds = settings.look_transition;
        }
        self.renderer.look_at(if settings.tracking {
            host.cursor().map(|(x, y)| {
                [
                    (x - rect.x) as f32 / rect.width as f32 * 2.0 - 1.0,
                    (y - rect.y) as f32 / rect.height as f32 * 2.0 - 1.0,
                ]
            })
        } else {
            None
        });
        let render_start = Instant::now();
        self.renderer.update(self.started.elapsed().as_secs_f32())?;
        let render_duration = render_start.elapsed();
        self.metrics.render += render_duration;
        self.metrics.updates += 1;
        if self.metrics.profiling && self.metrics.render_samples.len() < 100_000 {
            self.metrics
                .render_samples
                .push(render_duration.as_secs_f64() * 1000.0);
        }
        let mut received = false;
        if let Some(pixels) = self.renderer.take_capture() {
            let pixels = pixels.map_err(anyhow::Error::msg)?;
            // Readbacks queued before a DPI change may complete at the previous size.
            if pixels.dimensions() != (rect.width, rect.height) {
                return Ok(false);
            }
            if self.pixels.is_none() {
                ensure!(
                    pixels.pixels().any(|pixel| pixel[3] > 0),
                    "model rendered no visible pixels"
                );
                ensure!(
                    pixels.pixels().any(|pixel| pixel[3] == 0),
                    "model render has no transparent background"
                );
            }
            self.pixels = Some(pixels);
            let now = Instant::now();
            self.metrics.first_capture.get_or_insert(now);
            if self.metrics.profiling
                && self.metrics.capture_intervals.len() < 100_000
                && let Some(previous) = self.metrics.last_capture
            {
                self.metrics
                    .capture_intervals
                    .push((now - previous).as_secs_f64() * 1000.0);
            }
            self.metrics.last_capture = Some(now);
            self.metrics.captures += 1;
            received = true;
        }
        ensure!(
            self.pixels.is_some() || self.started.elapsed() < Duration::from_secs(90),
            "Windows model render timed out"
        );
        if display
            && self.renderer.ready()
            && let Some(pixels) = &self.pixels
            && pixels.dimensions() == (rect.width, rect.height)
        {
            let resized = self.upload.as_ref().is_none_or(|previous| {
                previous.width != rect.width || previous.height != rect.height
            });
            if received || resized {
                let presentation_start = Instant::now();
                let pixels = premultiplied(pixels);
                host.present(rect, pixels.as_raw())?;
                self.upload = Some(rect);
                let presented = Instant::now();
                self.metrics.first_present.get_or_insert(presented);
                self.metrics.presentation += presented - presentation_start;
                self.metrics.presents += 1;
            } else if let Some(previous) = self.upload.as_mut()
                && *previous != rect
            {
                host.move_to(rect.x, rect.y)?;
                *previous = rect;
            }
        }
        Ok(received)
    }
}

fn reset_walk(active: &mut Option<Avatar>, pending: &mut Option<Avatar>) {
    for avatar in active.iter_mut().chain(pending.iter_mut()) {
        avatar.walk = Walk::default();
    }
}

/// Keep the avatar inside the primary monitor work area; negative desktop origins are valid.
fn placement(area: Rect, scale: f32, offset: f32) -> Rect {
    let height = (560.0 * scale)
        .min(area.height as f32)
        .min(area.width as f32 * 560.0 / 480.0)
        .max(1.0) as u32;
    let width = (height as f32 * 480.0 / 560.0).max(1.0) as u32;
    Rect {
        x: area.x + (area.width - width) as i32 + offset.round() as i32,
        y: area.y + (area.height - height) as i32,
        width,
        height,
    }
}

/// UpdateLayeredWindow consumes premultiplied BGRA. Premultiply before resizing edges.
fn premultiplied(pixels: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(pixels.width(), pixels.height(), |x, y| {
        let [r, g, b, a] = pixels.get_pixel(x, y).0;
        let channel = |value: u8| ((value as u16 * a as u16 + 127) / 255) as u8;
        image::Rgba([channel(b), channel(g), channel(r), a])
    })
}

fn frame_budget(limit: u32) -> Option<Duration> {
    (limit != 0).then(|| Duration::from_secs_f64(1.0 / limit as f64))
}

/// Runs the native Windows controls and transactional avatar presentation loop.
///
/// # Errors
/// Reports invalid preferences, unavailable native APIs or unrecoverable presentation failure.
pub fn run(mut options: Options) -> Result<()> {
    let start = Instant::now();
    let mut host = Host::new()?;
    let mut settings = Settings::read()?;
    let factory = crate::app::content::resources::Factory::locate()?;
    let mut selection = crate::app::content::selection::Selection::read(
        &crate::app::preferences::Store::user()?,
        factory.as_ref(),
    )?;
    let inherited_animations = motions::selection().unwrap_or_else(|error| {
        host.notify_error(&format!(
            "Animation selection: {error:#}. Choose animations in Quick controls to replace it."
        ));
        motions::Selection::default()
    });
    if options.foot_ik_explicit {
        settings.foot_ik = options.foot_ik;
    }
    let selected = if options.model_explicit {
        settings.visible = true;
        Some(options.model.clone())
    } else {
        selection.desired.as_ref().map(|a| a.path.clone())
    };
    let mut pending = None;
    if settings.visible
        && let Some(path) = selected.as_ref()
    {
        match Avatar::load(path, &options, &settings) {
            Ok(avatar) => pending = Some(avatar),
            Err(error) => {
                selection.failure = Some(crate::app::content::selection::Failure {
                    kind: crate::app::content::selection::FailureKind::LoaderFailure,
                    detail: format!("{error:#}"),
                });
                selection.publish()?;
                host.notify_error(&format!("Loading model: {error:#}"));
            }
        }
    }
    let mut pending_animations: Option<motions::Selection> = None;
    let mut active: Option<Avatar> = None;
    host.controls(settings.controls(pending.is_some()));
    let mut previous = Instant::now();
    let mut capture = options.capture.clone();
    let mut rendered = false;
    let mut next_frame = Instant::now();
    loop {
        if options
            .run_for
            .is_some_and(|duration| start.elapsed() >= duration)
        {
            break;
        }
        let mut quit = false;
        for event in host.pump()? {
            let result = (|| -> Result<()> {
                match event {
                    Event::Quit => quit = true,
                    Event::ChooseModel => {
                        if let Some(path) = host.choose_model()? {
                            pending = Some(Avatar::load(&path, &options, &settings)?);
                            pending_animations = None;
                        }
                    }
                    Event::Toggle => {
                        if active.is_some() || pending.is_some() {
                            active = None;
                            pending = None;
                            pending_animations = None;
                            settings.visible = false;
                            host.hide();
                            settings.save()?;
                        } else {
                            let path = match settings.model.clone().or(selected.clone()) {
                                Some(path) => Some(path),
                                None => host.choose_model()?,
                            };
                            if let Some(path) = path {
                                pending = Some(Avatar::load(&path, &options, &settings)?);
                                pending_animations = None;
                            }
                        }
                    }
                    Event::Tracking => {
                        settings.tracking = !settings.tracking;
                        settings.save()?;
                    }
                    Event::FootIk => {
                        settings.foot_ik = !settings.foot_ik;
                        settings.save()?;
                    }
                    Event::Roaming => {
                        settings.roaming = !settings.roaming;
                        if let Some(avatar) = active.as_mut() {
                            avatar.walk = Walk::default();
                        }
                        if let Some(avatar) = pending.as_mut() {
                            avatar.walk = Walk::default();
                        }
                        settings.save()?;
                    }
                    Event::ChooseArea => host.choose_area()?,
                    Event::Area(area) => {
                        host.validate_area(area)?;
                        settings.area = Some(area);
                        settings.roaming = true;
                        reset_walk(&mut active, &mut pending);
                        settings.save()?;
                    }
                    Event::ResizeArea { width, height } => {
                        let mut area = host.resolve_area(settings.area)?;
                        area.width = width;
                        area.height = height;
                        host.validate_area(area)?;
                        settings.area = Some(area);
                        reset_walk(&mut active, &mut pending);
                        settings.save()?;
                    }
                    Event::ResetArea => {
                        settings.area = None;
                        reset_walk(&mut active, &mut pending);
                        settings.save()?;
                    }
                    Event::LookTransition {
                        milliseconds,
                        commit,
                    } => {
                        ensure!(
                            (200..=3000).contains(&milliseconds),
                            "look transition out of range"
                        );
                        settings.look_transition = milliseconds as f32 / 1000.0;
                        if commit {
                            settings.save()?;
                        }
                    }
                    Event::ChooseIdle
                    | Event::ChooseWalk
                    | Event::ChooseReference
                    | Event::ResetAnimations => {
                        let mut selection = pending_animations
                            .clone()
                            .or(settings.animations.clone())
                            .map(Ok)
                            .unwrap_or_else(motions::selection)?;
                        if event == Event::ResetAnimations {
                            selection = motions::Selection::default();
                        } else if let Some(path) =
                            host.choose_animation(event == Event::ChooseReference)?
                        {
                            let path = path
                                .canonicalize()?
                                .to_str()
                                .context("animation path is not UTF-8")?
                                .to_owned();
                            if event == Event::ChooseReference {
                                selection.mate_reference = Some(path);
                            } else {
                                motions::load(Path::new(&path))?;
                                selection.mate_reference = None;
                                if event == Event::ChooseIdle {
                                    selection.idle = Some(path);
                                } else {
                                    selection.walk = Some(path);
                                }
                            }
                        } else {
                            return Ok(());
                        }
                        let path = active
                            .as_ref()
                            .or(pending.as_ref())
                            .map(|a| a.path.clone())
                            .or(settings.model.clone())
                            .or(selected.clone())
                            .context("Choose a model before selecting animations")?;
                        let mut candidate_settings = settings.clone();
                        candidate_settings.animations = Some(selection.clone());
                        // Explicit CLI motions apply only to the initial session. UI choices supersede them.
                        let mut candidate_options = options.clone();
                        candidate_options.animation = None;
                        candidate_options.walk_animation = None;
                        candidate_options.tpose = false;
                        pending = Some(Avatar::load(
                            &path,
                            &candidate_options,
                            &candidate_settings,
                        )?);
                        pending_animations = Some(selection);
                    }
                    Event::FrameLimit { value, commit } => {
                        settings.frame_limit = value;
                        if commit {
                            settings.save()?;
                        }
                    }
                    Event::OpenMenu | Event::OpenControls => {
                        unreachable!("native menu events are consumed by the host")
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                host.notify_error(&format!("Controller: {error:#}"));
            }
        }
        if quit {
            break;
        }
        if host.selecting_area() {
            // Do not repeatedly present/topmost-order the avatar against the native
            // sizing window. This also suspends roaming during interactive selection.
            host.wait(Duration::from_millis(50))?;
            previous = Instant::now();
            continue;
        }
        if (active.is_some() || pending.is_some())
            && settings.frame_limit != 0
            && Instant::now() < next_frame
        {
            host.wait(next_frame.saturating_duration_since(Instant::now()))?;
            continue;
        }
        let frame_start = Instant::now();
        let now = Instant::now();
        let dt = (now - previous).as_secs_f32().min(0.1);
        previous = now;
        if let Some(avatar) = active.as_mut()
            && let Err(error) = avatar.tick(&mut host, &settings, dt, true)
        {
            host.notify_error(&format!("Presentation stopped: {error:#}"));
            active = None;
            host.hide();
        }
        if let Some(avatar) = pending.as_mut() {
            match avatar.tick(&mut host, &settings, dt, false) {
                Ok(true) => {
                    if let Some(path) = capture.take() {
                        avatar.pixels.as_ref().unwrap().save(path)?;
                    }
                    if let Some(animations) = pending_animations.take() {
                        settings.animations = Some(animations);
                        options.animation = None;
                        options.walk_animation = None;
                        options.tpose = false;
                    }
                    settings.model = Some(avatar.path.clone());
                    settings.visible = true;
                    // Commit only after a real, transparent frame has rendered successfully.
                    selection.request(avatar.path.clone());
                    selection.activate();
                    selection.publish()?;
                    active = pending.take();
                    rendered = true;
                    host.clear_error();
                    if let Err(error) = settings.save() {
                        host.notify_error(&format!("Saving settings: {error:#}"));
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    host.notify_error(&format!("Model replacement rejected: {error:#}"));
                    pending = None;
                    pending_animations = None;
                }
            }
        }
        host.controls(settings.controls(active.is_some() || pending.is_some()));
        let model_label = active
            .as_ref()
            .map(|a| {
                a.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| "No model running".into());
        let selected_motion = settings
            .animations
            .as_ref()
            .unwrap_or(&inherited_animations);
        let live = active.as_ref().or(pending.as_ref()).is_some_and(|avatar| {
            avatar
                .renderer
                .app
                .world()
                .resource::<animation::Playback>()
                .live
                .is_some()
        });
        let animation_label = if live {
            "Unity live playback: Mate idle / walk".into()
        } else if let Some(path) = &selected_motion.mate_reference {
            format!(
                "Pose cache (not native Mate playback): {}",
                Path::new(&path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            )
        } else {
            format!(
                "VRMA playback: idle {} / walk {}",
                selected_motion
                    .idle
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name())
                    .map(|p| p.to_string_lossy())
                    .unwrap_or("bundled".into()),
                selected_motion
                    .walk
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name())
                    .map(|p| p.to_string_lossy())
                    .unwrap_or("bundled".into())
            )
        };
        host.status(&model_label, &animation_label);
        next_frame = frame_start + frame_budget(settings.frame_limit).unwrap_or(Duration::ZERO);
        host.wait(if active.is_some() || pending.is_some() {
            next_frame.saturating_duration_since(Instant::now())
        } else {
            Duration::from_millis(250)
        })?;
    }
    if let Some(avatar) = active {
        if let Some(path) = std::env::var_os("DESKTOP_COMPANION_PROFILE") {
            let path = PathBuf::from(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut report = avatar.metrics.report();
            report["frame_limit"] = settings.frame_limit.into();
            if let Some(first) = avatar.metrics.first_capture {
                report["startup_first_capture_ms"] =
                    serde_json::json!(first.duration_since(start).as_secs_f64() * 1000.0);
            }
            if let Some(first) = avatar.metrics.first_present {
                report["startup_first_present_ms"] =
                    serde_json::json!(first.duration_since(start).as_secs_f64() * 1000.0);
            }
            report["capture_intervals_ms"] = serde_json::json!(avatar.metrics.capture_intervals);
            report["render_durations_ms"] = serde_json::json!(avatar.metrics.render_samples);
            if let Some(rect) = avatar.upload {
                report["viewport"] = serde_json::json!([rect.width, rect.height]);
            }
            std::fs::write(path, serde_json::to_vec_pretty(&report)?)?;
        }
        eprintln!(
            "Windows companion stopped; max foot error: {:.6}m",
            avatar.renderer.max_foot_error()
        );
    }
    ensure!(
        capture.is_none(),
        "session ended before the requested model capture completed"
    );
    ensure!(
        options.run_for.is_none() || selected.is_none() || rendered,
        "bounded Windows session ended without rendering the selected model"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_percentiles_are_nearest_rank() {
        let samples = (1..=100).map(f64::from).collect::<Vec<_>>();
        assert_eq!(Metrics::percentile(&samples, 0.95), 95.0);
        assert_eq!(Metrics::percentile(&samples, 0.99), 99.0);
        assert_eq!(Metrics::percentile(&[], 0.99), 0.0);
    }

    #[test]
    fn windows_alpha_is_premultiplied_bgra() {
        let input = RgbaImage::from_raw(2, 1, vec![255, 80, 20, 128, 255, 255, 255, 0]).unwrap();
        assert_eq!(
            premultiplied(&input).into_raw(),
            vec![10, 40, 128, 128, 0, 0, 0, 0]
        );
    }

    #[test]
    fn overlay_fits_small_and_negative_origin_work_areas() {
        for scale in [1.0, 1.5, 2.0] {
            let area = Rect {
                x: -800,
                y: -100,
                width: 320,
                height: 200,
            };
            let rect = placement(area, scale, 0.0);
            assert!(rect.x >= area.x && rect.y >= area.y);
            assert!(rect.x + rect.width as i32 <= area.x + area.width as i32);
            assert!(rect.y + rect.height as i32 <= area.y + area.height as i32);
        }
    }

    #[test]
    fn controller_settings_reject_unknown_authority() {
        assert!(serde_json::from_str::<Settings>(r#"{"administrator":true}"#).is_err());
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.roaming && settings.tracking);
        assert_eq!(settings.frame_limit, 60);
        let unlimited: Settings = serde_json::from_str(r#"{"frame_limit":0}"#).unwrap();
        assert!(frame_budget(unlimited.frame_limit).is_none());
        assert_eq!(frame_budget(60), Some(Duration::from_secs_f64(1.0 / 60.0)));
        assert_eq!(
            frame_budget(120),
            Some(Duration::from_secs_f64(1.0 / 120.0))
        );
    }

    #[test]
    fn restored_settings_keep_region_tracking_and_animation_choices() {
        let settings: Settings = serde_json::from_value(serde_json::json!({
            "roaming": true,
            "foot_ik": true,
            "tracking": false,
            "look_transition": 1.25,
            "area": {"x": -1920, "y": 80, "width": 1600, "height": 900},
            "animations": {"version": 1, "idle": "idle", "walk": "walk", "mate_reference": null}
        }))
        .unwrap();
        settings.validate().unwrap();
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.area, settings.area);
        assert_eq!(restored.controls(true).look_transition_ms, 1250);
        assert!(restored.roaming && restored.foot_ik && !restored.tracking);
        assert_eq!(restored.animations.unwrap().idle.as_deref(), Some("idle"));
        for bad in [
            serde_json::json!({"look_transition":0.1}),
            serde_json::json!({"frame_limit":1001}),
        ] {
            assert!(
                serde_json::from_value::<Settings>(bad)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }

    #[test]
    fn roaming_uses_shared_directional_controller_inside_selected_area() {
        let area = Rect {
            x: -1600,
            y: 100,
            width: 1500,
            height: 800,
        };
        let avatar = placement(area, 1.0, 0.0);
        let pixels_per_meter = avatar.height as f32 / 2.0;
        let span = area.width.saturating_sub(avatar.width) as f32 / pixels_per_meter;
        let mut walk = Walk::default();
        walk.configure_motion(pixels_per_meter, 1.4166666);
        let mut saw_walk = false;
        let mut saw_idle = false;
        for _ in 0..10000 {
            walk.advance(1.0 / 60.0, span);
            let travel = animation::Travel::from(&walk);
            saw_walk |= walk.moving && travel.blend > 0.0;
            saw_idle |= travel.idle;
            let rect = placement(
                area,
                1.0,
                walk.x * pixels_per_meter - area.width.saturating_sub(avatar.width) as f32,
            );
            assert!(rect.x >= area.x && rect.x + rect.width as i32 <= area.x + area.width as i32);
            assert!(rect.y >= area.y && rect.y + rect.height as i32 <= area.y + area.height as i32);
        }
        assert!(saw_walk && saw_idle);
    }

    #[test]
    fn hidden_native_host_lifecycle() {
        companion_windows_host::probe().unwrap();
    }
}
