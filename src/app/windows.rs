//! Windows controller: native tray, bounded render readbacks and transactional models.
use crate::{Options, animation, clip, frame::Walk, look, motions, packages, render::Renderer};
use anyhow::{Context, Result, ensure};
use companion_windows_host::{Controls, Event, Host, Rect};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    model: Option<PathBuf>,
    visible: bool,
    tracking: bool,
    foot_ik: bool,
    roaming: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: None,
            visible: true,
            tracking: true,
            foot_ik: false,
            roaming: false,
        }
    }
}

impl Settings {
    fn path() -> Result<PathBuf> {
        Ok(
            PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unavailable")?)
                .join("desktop-companion/settings.json"),
        )
    }

    fn read() -> Result<Self> {
        let path = Self::path()?;
        match std::fs::read(&path) {
            Ok(bytes) => {
                ensure!(
                    bytes.len() <= 16 * 1024,
                    "Windows settings exceed size limit"
                );
                serde_json::from_slice(&bytes)
                    .with_context(|| format!("reading {}", path.display()))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self) -> Result<()> {
        let path = Self::path()?;
        std::fs::create_dir_all(path.parent().context("settings directory missing")?)?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temporary, path).context("replacing Windows controller settings")
    }
}

struct Avatar {
    renderer: Renderer,
    path: PathBuf,
    started: Instant,
    walk: Walk,
    pixels: Option<RgbaImage>,
    last_phase: &'static str,
}

impl Avatar {
    fn load(path: &Path, options: &Options, foot_ik: bool) -> Result<Self> {
        let model = packages::model(path)?;
        let path = model.path.clone();
        let idle = if options.tpose {
            None
        } else {
            Some(if let Some(path) = &options.animation {
                motions::load(path)?
            } else {
                clip::Clip::from_bytes(include_bytes!("../assets/idle.vrma"))?
            })
        };
        let mut renderer = Renderer::new(model, idle, foot_ik)?;
        let walk = options
            .walk_animation
            .clone()
            .or(motions::selection()?.walk.map(PathBuf::from));
        if let Some(path) = walk {
            let mut playback = renderer
                .app
                .world_mut()
                .resource_mut::<animation::Playback>();
            if playback.reference.is_none() {
                playback.walk_clip = motions::load(&path)?;
            }
        }
        renderer.request_capture();
        Ok(Self {
            renderer,
            path,
            started: Instant::now(),
            walk: Walk::default(),
            pixels: None,
            last_phase: "idle",
        })
    }

    fn tick(
        &mut self,
        host: &mut Host,
        settings: &Settings,
        dt: f32,
        display: bool,
    ) -> Result<bool> {
        let area = host.work_area()?;
        let rect = placement(area, host.scale(), 0.0);
        let pixels_per_meter = rect.height as f32 / self.renderer.vertical;
        if settings.roaming && self.renderer.animated {
            let playback = self.renderer.app.world().resource::<animation::Playback>();
            let duration = playback
                .reference
                .as_ref()
                .map_or(playback.walk_clip.duration, |reference| {
                    reference.walk_duration()
                });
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
                self.walk.x * pixels_per_meter - (area.width - rect.width) as f32,
            )
        } else {
            rect
        };
        self.renderer
            .app
            .world_mut()
            .resource_mut::<animation::Playback>()
            .foot_ik = settings.foot_ik;
        self.renderer
            .app
            .world_mut()
            .resource_mut::<look::Look>()
            .enabled = settings.tracking;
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
        self.renderer.update(self.started.elapsed().as_secs_f32())?;
        let mut received = false;
        if let Some(pixels) = self.renderer.take_capture() {
            let pixels = pixels.map_err(anyhow::Error::msg)?;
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
            received = true;
            // A new readback is requested only after the previous one completed.
            self.renderer.request_capture();
        }
        ensure!(
            self.pixels.is_some() || self.started.elapsed() < Duration::from_secs(90),
            "Windows model render timed out"
        );
        if display
            && self.renderer.ready()
            && let Some(pixels) = &self.pixels
        {
            let pixels = premultiplied(pixels);
            let scaled = image::imageops::resize(
                &pixels,
                rect.width,
                rect.height,
                image::imageops::FilterType::Triangle,
            );
            host.present(rect, scaled.as_raw())?;
        }
        Ok(received)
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

pub fn run(options: Options) -> Result<()> {
    let start = Instant::now();
    let mut host = Host::new()?;
    let mut settings = Settings::read()?;
    if options.foot_ik_explicit {
        settings.foot_ik = options.foot_ik;
    }
    let selected = if options.model_explicit {
        settings.visible = true;
        Some(options.model.clone())
    } else {
        settings
            .model
            .clone()
            .or_else(|| options.model.is_file().then(|| options.model.clone()))
    };
    let mut pending = None;
    if settings.visible
        && let Some(path) = selected.as_ref()
    {
        match Avatar::load(path, &options, settings.foot_ik) {
            Ok(avatar) => pending = Some(avatar),
            Err(error) => host.notify_error(&format!("Loading model: {error:#}")),
        }
    }
    let mut active: Option<Avatar> = None;
    let mut previous = Instant::now();
    let mut capture = options.capture.clone();
    let mut rendered = false;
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
                            pending = Some(Avatar::load(&path, &options, settings.foot_ik)?);
                        }
                    }
                    Event::Toggle => {
                        if active.is_some() || pending.is_some() {
                            active = None;
                            pending = None;
                            settings.visible = false;
                            host.hide();
                            settings.save()?;
                        } else {
                            let path = match settings.model.clone().or(selected.clone()) {
                                Some(path) => Some(path),
                                None => host.choose_model()?,
                            };
                            if let Some(path) = path {
                                pending = Some(Avatar::load(&path, &options, settings.foot_ik)?);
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
                    Event::OpenMenu => unreachable!("native menu events are consumed by the host"),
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
                    settings.model = Some(avatar.path.clone());
                    settings.visible = true;
                    // Commit only after a real, transparent frame has rendered successfully.
                    active = pending.take();
                    rendered = true;
                    if let Err(error) = settings.save() {
                        host.notify_error(&format!("Saving settings: {error:#}"));
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    host.notify_error(&format!("Model replacement rejected: {error:#}"));
                    pending = None;
                }
            }
        }
        host.controls(Controls {
            running: active.is_some() || pending.is_some(),
            tracking: settings.tracking,
            foot_ik: settings.foot_ik,
            roaming: settings.roaming,
        });
        host.wait(if active.is_some() || pending.is_some() {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(250)
        });
    }
    if let Some(avatar) = active {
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
    }

    #[test]
    fn hidden_native_host_lifecycle() {
        companion_windows_host::probe().unwrap();
    }
}
