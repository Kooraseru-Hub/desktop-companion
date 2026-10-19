mod animation;
mod clip;
mod frame;
mod ik;
mod model;
#[cfg(target_os = "linux")]
mod present;
mod render;
mod skin;
#[cfg(target_os = "linux")]
mod wayland;

use anyhow::{Context, Result, bail, ensure};
use std::path::PathBuf;

struct Options {
    model: PathBuf,
    capture: Option<PathBuf>,
    render_only: bool,
    run_for: Option<std::time::Duration>,
    animation: Option<PathBuf>,
    tpose: bool,
    foot_ik: bool,
    seconds: f32,
}

fn options() -> Result<Options> {
    let mut options = Options {
        model: PathBuf::from("mambo.vrm"),
        capture: None,
        render_only: false,
        run_for: None,
        animation: None,
        tpose: false,
        foot_ik: true,
        seconds: 0.0,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--model") => {
                options.model = args.next().context("--model requires a path")?.into()
            }
            Some("--capture") => {
                options.capture = Some(args.next().context("--capture requires a PNG path")?.into())
            }
            Some("--animation") => {
                options.animation = Some(
                    args.next()
                        .context("--animation requires a VRMA path")?
                        .into(),
                )
            }
            Some("--tpose") => options.tpose = true,
            Some("--no-foot-ik") => options.foot_ik = false,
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
                    "desktop-companion [--model FILE.vrm] [--animation FILE.vrma | --tpose] [--no-foot-ik] [--capture FILE.png] [--render-only --time SECONDS] [--run-for SECONDS]\nRun from the repository root. Stop with Ctrl+C or SIGTERM. Requires Wayland layer-shell; no window fallback."
                );
                std::process::exit(0);
            }
            _ => bail!("unknown argument: {}", arg.to_string_lossy()),
        }
    }
    ensure!(
        !options.render_only || options.capture.is_some(),
        "--render-only requires --capture"
    );
    Ok(options)
}

fn main() -> Result<()> {
    let options = options()?;
    #[cfg(target_os = "linux")]
    let host = if options.render_only {
        None
    } else {
        Some(wayland::Host::connect()?)
    };
    #[cfg(not(target_os = "linux"))]
    ensure!(
        options.render_only,
        "Desktop hosting is currently implemented for Linux Wayland only"
    );
    let model = model::inspect(&options.model)?;
    let clip = if options.tpose {
        None
    } else {
        let bytes = if let Some(path) = &options.animation {
            std::fs::read(path).with_context(|| format!("reading animation {}", path.display()))?
        } else {
            include_bytes!("../assets/idle.vrma").to_vec()
        };
        Some(clip::Clip::from_bytes(&bytes)?)
    };
    if options.render_only {
        let pixels = render::avatar(model, clip, options.foot_ik, options.seconds)?;
        if let Some(path) = options.capture {
            pixels
                .save(&path)
                .with_context(|| format!("saving {}", path.display()))?;
        }
    } else {
        let renderer = render::Renderer::new(model, clip, options.foot_ik)?;
        #[cfg(target_os = "linux")]
        if let Some(host) = host {
            host.show(renderer, options.run_for, options.capture)?;
        }
    }
    Ok(())
}
