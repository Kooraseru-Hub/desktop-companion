//! Shared application startup and headless rendering; native sessions belong to hosts.

#[path = "../animation/mod.rs"]
pub(crate) mod animation;
pub(crate) mod audio;
pub(crate) mod cli;
pub(crate) mod content;
pub(crate) mod emotes;
pub(crate) mod management;
pub(crate) mod navigation;
#[allow(dead_code)]
#[path = "../runtime/prediction.rs"]
pub(crate) mod prediction;
pub(crate) mod preferences;
#[path = "../rendering/mod.rs"]
pub(crate) mod rendering;
#[path = "../animation/root_motion/mod.rs"]
pub(crate) mod root_motion;

// Existing provider-specific model preparation remains explicit until the
// rendering handoff supports other model representations.
pub(crate) use companion_vrm::{animation as clip, model};

use anyhow::{Context, Result, bail};
use cli::Options;
use content::{motions, resources, selection::Selection};
use preferences::Store;

/// Dispatches diagnostics and headless work, or transfers control to the selected host.
///
/// # Errors
/// Reports invalid input, unavailable assets and failures from the selected backend.
pub(crate) fn run<H: crate::host_api::DesktopHost>() -> Result<()> {
    if H::diagnostics()? || cli::state_command()? || motions::command()? {
        return Ok(());
    }
    let options = cli::parse()?;
    if !options.render_only {
        return H::run(options);
    }

    let store = Store::user()?;
    let factory = resources::Factory::locate()?;
    let mut selection = Selection::read(&store, factory.as_ref())?;
    if !options.model.as_os_str().is_empty() {
        selection.request(options.model.clone());
    }
    let prepared = selection.prepare(&store)?;
    selection.publish()?;
    let Some(model) = prepared else {
        bail!("No usable model: {}", serde_json::to_string(&selection)?);
    };
    let clip = idle_clip(&options)?;
    if let Some(directory) = options.record_motion {
        return rendering::record_motion(model, clip, &directory);
    }

    let walk_clip = options
        .walk_animation
        .as_deref()
        .map(motions::load)
        .transpose()?;
    let pixels = rendering::avatar(
        model,
        clip,
        options.foot_ik,
        options.seconds,
        options.preview_walk,
        options.preview_direction,
        walk_clip,
    )?;
    if let Some(path) = options.capture {
        pixels
            .save(&path)
            .with_context(|| format!("saving {}", path.display()))?;
    }
    Ok(())
}

/// Resolves the explicit, remembered or factory idle clip without selecting a host.
///
/// # Errors
/// Reports a missing or invalid requested motion or a corrupt factory resource.
pub(crate) fn idle_clip(options: &Options) -> Result<Option<clip::Clip>> {
    if options.tpose {
        return Ok(None);
    }
    let remembered = motions::selection()?.idle.map(std::path::PathBuf::from);
    let clip = if let Some(path) = options.animation.as_ref().or(remembered.as_ref()) {
        motions::load(path)?
    } else if let Some(path) = resources::default_asset("idle")? {
        motions::load(&path)?
    } else {
        clip::Clip::bundled_idle()?
    };
    Ok(Some(clip))
}
