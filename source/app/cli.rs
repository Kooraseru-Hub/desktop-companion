//! Command parsing and low-frequency preference operations.
use crate::app::content::selection::{AssetRef, Selection};
use crate::app::preferences::{Store, root};
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

/// Validated startup choices shared with the selected desktop host.
#[derive(Clone)]
pub(crate) struct Options {
    pub(crate) model: PathBuf,
    #[cfg(target_os = "windows")]
    pub(crate) model_explicit: bool,
    pub(crate) capture: Option<PathBuf>,
    pub(crate) render_only: bool,
    pub(crate) run_for: Option<std::time::Duration>,
    pub(crate) animation: Option<PathBuf>,
    pub(crate) walk_animation: Option<PathBuf>,
    pub(crate) tpose: bool,
    pub(crate) preview_walk: bool,
    pub(crate) preview_direction: Option<f32>,
    pub(crate) record_motion: Option<PathBuf>,
    pub(crate) foot_ik: bool,
    #[cfg(target_os = "windows")]
    pub(crate) foot_ik_explicit: bool,
    pub(crate) seconds: f32,
}

/// Parses startup arguments and rejects incompatible headless options.
///
/// # Errors
/// Reports unknown arguments, missing values and invalid numeric ranges.
pub(crate) fn parse() -> Result<Options> {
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
        preview_direction: None,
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
            Some("--preview-direction") => {
                options.preview_walk = true;
                options.preview_direction = Some(
                    match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("left") => -1.0,
                        Some("right") => 1.0,
                        _ => anyhow::bail!("--preview-direction requires left or right"),
                    },
                );
            }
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

/// Headless state/library commands use the same persistence and loaders as the hosts.
pub(crate) fn state_command() -> Result<bool> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(command) = args.first().and_then(|a| a.to_str()) else {
        return Ok(false);
    };
    if !matches!(
        command,
        "--preferences"
            | "--library-state"
            | "--primary-model"
            | "--clear-primary"
            | "--preference-get"
            | "--preference-set"
            | "--import-preferences"
            | "--initialize-primary"
            | "--restore-factory"
            | "--diagnose-vmd"
    ) {
        return Ok(false);
    }
    let mut store = Store::user()?;
    match command {
        "--preferences" => {
            ensure!(args.len() == 1, "--preferences takes no arguments");
            println!("{}", serde_json::to_string(&store.all()?)?);
        }
        "--library-state" => {
            ensure!(args.len() == 1, "--library-state takes no arguments");
            let factory = crate::app::content::resources::Factory::locate()?;
            let mut selection = Selection::read(&store, factory.as_ref())?;
            selection.prepare(&store)?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({"selection":selection,"workshop":crate::app::content::workshop::discover(&root()?.join("workshop"))?})
                )?
            );
        }
        "--primary-model" => {
            ensure!(
                args.len() == 2,
                "--primary-model requires a path; it records preference without starting a renderer"
            );
            let path = PathBuf::from(&args[1]);
            let path = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()?.join(path)
            };
            store.set("model.primary", &AssetRef { path })?;
        }
        "--clear-primary" => {
            ensure!(args.len() == 1, "--clear-primary takes no arguments");
            store.set("model.primary", &Option::<AssetRef>::None)?;
        }
        "--initialize-primary" => {
            ensure!(
                args.len() == 2,
                "--initialize-primary requires the legacy development path"
            );
            let mut values = serde_json::Map::new();
            if Path::new(&args[1]).is_file() {
                values.insert(
                    "model.primary".into(),
                    serde_json::to_value(AssetRef {
                        path: PathBuf::from(&args[1]),
                    })?,
                );
            }
            store.import("development-primary", &values)?;
        }
        "--preference-get" => {
            ensure!(args.len() == 2, "--preference-get requires a key");
            let value = store.get::<serde_json::Value>(args[1].to_str().context("invalid key")?)?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({"value":value}))?
            );
        }
        "--preference-set" => {
            ensure!(
                args.len() == 3,
                "--preference-set requires a key and JSON value"
            );
            let value: serde_json::Value =
                serde_json::from_str(args[2].to_str().context("invalid JSON")?)?;
            let key = args[1].to_str().context("invalid key")?;
            if key == "locomotion" {
                serde_json::from_value::<crate::app::navigation::Behavior>(value.clone())?
                    .validate()?;
            }
            if key == "avatar_scale" {
                ensure!(
                    value
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && (0.25..=2.0).contains(&v)),
                    "avatar scale must be 0.25–2.0"
                );
            }
            if key == "look_transition" {
                ensure!(
                    value
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && (0.2..=3.0).contains(&v)),
                    "look transition must be 0.2–3 seconds"
                );
            }
            store.set(key, &value)?;
        }
        "--import-preferences" => {
            ensure!(
                args.len() == 3,
                "--import-preferences requires an origin and JSON object"
            );
            let values = serde_json::from_str(args[2].to_str().context("invalid JSON")?)?;
            store.import(args[1].to_str().context("invalid origin")?, &values)?;
        }
        "--restore-factory" => {
            ensure!(
                args.len() == 2,
                "--restore-factory requires a new collection name"
            );
            let name = Path::new(&args[1]);
            ensure!(
                name.components().count() == 1
                    && matches!(
                        name.components().next(),
                        Some(std::path::Component::Normal(_))
                    ),
                "restore name must be a single directory name"
            );
            crate::app::content::resources::Factory::locate()?
                .context("No packaged baseline; repair the application")?
                .restore(&root()?.join("workshop/collections").join(name))?;
        }
        "--diagnose-vmd" => {
            ensure!(args.len() >= 2, "--diagnose-vmd requires a .vmd path [seconds]");
            let seconds = args
                .get(2)
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            print!(
                "{}",
                crate::app::animation::vmd::diagnose_file(Path::new(&args[1]), seconds)?
            );
        }
        _ => unreachable!(),
    }
    Ok(true)
}
