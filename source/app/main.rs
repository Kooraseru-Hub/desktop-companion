#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod animation;
use companion_vrm::animation as clip;
#[cfg(target_os = "linux")]
mod cursor;
mod frame;
mod ik;
mod look;
mod mate;
use companion_vrm::model;
mod library;
mod motions;
mod packages;
#[cfg(target_os = "linux")]
mod present;
mod render;
mod resources;
mod skin;
mod state;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "windows")]
mod windows;

use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;

#[derive(Clone)]
struct Options {
    model: PathBuf,
    #[cfg(target_os = "windows")]
    model_explicit: bool,
    capture: Option<PathBuf>,
    render_only: bool,
    run_for: Option<std::time::Duration>,
    animation: Option<PathBuf>,
    walk_animation: Option<PathBuf>,
    tpose: bool,
    preview_walk: bool,
    record_motion: Option<PathBuf>,
    foot_ik: bool,
    #[cfg(target_os = "windows")]
    foot_ik_explicit: bool,
    seconds: f32,
}

fn options() -> Result<Options> {
    let mut options = Options {
        model: PathBuf::new(),
        #[cfg(target_os = "windows")]
        model_explicit: false,
        capture: None,
        render_only: false,
        run_for: None,
        animation: None,
        walk_animation: None,
        tpose: false,
        preview_walk: false,
        record_motion: None,
        foot_ik: false,
        #[cfg(target_os = "windows")]
        foot_ik_explicit: false,
        seconds: 0.0,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--model") => {
                options.model = args.next().context("--model requires a path")?.into();
                #[cfg(target_os = "windows")]
                {
                    options.model_explicit = true;
                }
            }
            Some("--capture") => {
                options.capture = Some(args.next().context("--capture requires a PNG path")?.into())
            }
            Some("--animation") => {
                options.animation = Some(
                    args.next()
                        .context("--animation requires a file path or library ID")?
                        .into(),
                )
            }
            Some("--walk-animation") => {
                options.walk_animation = Some(
                    args.next()
                        .context("--walk-animation requires a file path or library ID")?
                        .into(),
                );
            }
            Some("--tpose") => options.tpose = true,
            Some("--preview-walk") => options.preview_walk = true,
            Some("--record-motion") => {
                options.record_motion = Some(
                    args.next()
                        .context("--record-motion requires a directory")?
                        .into(),
                );
                options.render_only = true;
            }
            Some("--foot-ik") => {
                options.foot_ik = true;
                #[cfg(target_os = "windows")]
                {
                    options.foot_ik_explicit = true;
                }
            }
            Some("--no-foot-ik") => {
                options.foot_ik = false;
                #[cfg(target_os = "windows")]
                {
                    options.foot_ik_explicit = true;
                }
            }
            Some("--time") => {
                options.seconds = args
                    .next()
                    .context("--time requires seconds")?
                    .to_str()
                    .context("invalid animation time")?
                    .parse()?;
                ensure!(
                    options.seconds.is_finite() && options.seconds >= 0.0,
                    "animation time must be finite and nonnegative"
                );
            }
            Some("--render-only") => options.render_only = true,
            Some("--run-for") => {
                let value = args.next().context("--run-for requires seconds")?;
                let seconds: u64 = value.to_str().context("invalid seconds")?.parse()?;
                ensure!(seconds > 0, "--run-for must be positive");
                options.run_for = Some(std::time::Duration::from_secs(seconds));
            }
            Some("--help" | "-h") => {
                println!(
                    "desktop-companion --check-live-motion MODEL.vrm | --decode-animation FILE.anim [SECONDS] | --list-packages | --list-animations | --import-animation FILE ID | --set-walk-animation FILE_OR_ID\n desktop-companion [--model FILE.vrm] [--animation FILE_OR_ID | --tpose] [--walk-animation FILE_OR_ID] [--foot-ik | --no-foot-ik] [--capture FILE.png] [--render-only --time SECONDS] [--run-for SECONDS]\nWindows: native notification-area controls and click-through overlay. Linux: Wayland layer-shell. --windows-host-check exercises hidden Windows host setup without GPU/model requirements."
                );
                std::process::exit(0);
            }
            _ => bail!("unknown argument: {}", arg.to_string_lossy()),
        }
    }
    ensure!(
        !options.render_only || options.capture.is_some() || options.record_motion.is_some(),
        "--render-only requires --capture"
    );
    Ok(options)
}

fn main() -> Result<()> {
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--windows-host-check")) {
        ensure!(
            std::env::args_os().len() == 2,
            "--windows-host-check takes no arguments"
        );
        return companion_windows_host::probe();
    }
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--windows-controls-preview"))
        || std::env::args_os().nth(1).as_deref()
            == Some(std::ffi::OsStr::new("--windows-selection-preview"))
    {
        let path = std::env::args_os()
            .nth(2)
            .context("Windows preview requires a PNG path")?;
        ensure!(
            std::env::args_os().len() == 3,
            "Windows preview requires exactly one path"
        );
        let (width, height, pixels) = if std::env::args_os().nth(1).as_deref()
            == Some(std::ffi::OsStr::new("--windows-selection-preview"))
        {
            companion_windows_host::selection_preview()?
        } else {
            companion_windows_host::controls_preview()?
        };
        image::RgbaImage::from_raw(width, height, pixels)
            .context("invalid controls preview")?
            .save(path)?;
        return Ok(());
    }
    if state::command()? {
        return Ok(());
    }
    if motions::command()? {
        return Ok(());
    }
    let options = options()?;
    #[cfg(target_os = "windows")]
    if !options.render_only {
        return windows::run(options);
    }
    let store = state::Store::user()?;
    let factory = resources::Factory::locate()?;
    let mut selection = state::Selection::read(&store, factory.as_ref())?;
    if !options.model.as_os_str().is_empty() {
        selection.request(options.model.clone());
    }
    let prepared = selection.prepare(&store)?;
    selection.publish()?;
    let Some(model) = prepared else {
        #[cfg(target_os = "linux")]
        if !options.render_only {
            return wayland::wait_for_model(options.run_for);
        }
        bail!("No usable model: {}", serde_json::to_string(&selection)?);
    };
    #[cfg(target_os = "linux")]
    let host = if options.render_only {
        None
    } else {
        Some(wayland::Host::connect()?)
    };
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    ensure!(
        options.render_only,
        "Desktop hosting is not implemented for this platform"
    );
    let selected_idle = motions::selection()?.idle.map(PathBuf::from);
    let clip = if options.tpose {
        None
    } else {
        Some(
            if let Some(path) = options.animation.as_ref().or(selected_idle.as_ref()) {
                motions::load(path)?
            } else if let Some(path) = resources::default_asset("idle")? {
                motions::load(&path)?
            } else {
                clip::Clip::bundled_idle()?
            },
        )
    };
    if let Some(directory) = options.record_motion {
        render::record_motion(model, clip, &directory)?;
    } else if options.render_only {
        let pixels = render::avatar(
            model,
            clip,
            options.foot_ik,
            options.seconds,
            options.preview_walk,
        )?;
        if let Some(path) = options.capture {
            pixels
                .save(&path)
                .with_context(|| format!("saving {}", path.display()))?;
        }
    } else {
        let mut renderer = render::Renderer::new(model, clip, options.foot_ik)?;
        let walk_animation = options
            .walk_animation
            .or(motions::selection()?.walk.map(PathBuf::from));
        let walk_animation = match walk_animation {
            Some(path) => Some(path),
            None => resources::default_asset("walk")?,
        };
        if let Some(path) = walk_animation
            && renderer
                .app
                .world()
                .resource::<animation::Playback>()
                .reference
                .is_none()
        {
            renderer
                .app
                .world_mut()
                .resource_mut::<animation::Playback>()
                .live = None;
            renderer
                .app
                .world_mut()
                .resource_mut::<animation::Playback>()
                .walk_clip = motions::load(&path)?;
        }
        #[cfg(target_os = "linux")]
        if let Some(host) = host {
            host.show(renderer, options.run_for, options.capture, selection)?;
        }
    }
    Ok(())
}
