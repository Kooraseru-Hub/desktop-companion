//! Linux application integration and native Wayland/Plasma coordination.

pub(crate) mod attach_surface;
pub(crate) mod backdrop;
mod behavior;
pub(crate) mod diagnostics;
mod diagnostics_control;
mod diagnostics_profile;
pub(crate) mod cursor;
mod frame;
mod hit_area;
mod managed;
pub(crate) use managed::{
    run_managed, run_shared_world, start_managed, start_shared_world, stop_managed,
};
mod playlist;
pub(crate) mod panels;
pub(crate) mod present;
mod session;
mod world;
mod xdg_experimental;
pub(crate) use session::validate_wander_area;
mod area_picker;
use crate::management::WanderArea;
pub(crate) use area_picker::pick as pick_wander_area;

use crate::app::{
    self, animation,
    cli::Options,
    content::{motions, resources, selection::Selection},
    preferences::Store,
    rendering::Renderer,
};
use crate::host_api::DesktopHost;
use anyhow::Result;

/// Compiled Linux desktop backend; renderer and content providers remain shared.
pub(crate) struct Native;

impl DesktopHost for Native {
    fn run(options: Options) -> Result<()> {
        if options.experimental_xdg_attach {
            return xdg_experimental::run(options);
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
            return session::wait_for_model(options.run_for);
        };

        // Connect before creating renderer threads so they inherit the host's
        // signal mask. Model activation still waits for successful presentation.
        let host = session::Host::connect()?;
        let clip = app::idle_clip(&options)?;
        let mut renderer = Renderer::new(model, clip, options.foot_ik)?;
        let walk = options
            .walk_animation
            .or(motions::selection()?.walk.map(std::path::PathBuf::from));
        let walk = match walk {
            Some(path) => Some(path),
            None => resources::default_asset("walk")?,
        };
        if let Some(path) = walk
            && renderer
                .app
                .world()
                .resource::<animation::Playback>()
                .reference
                .is_none()
        {
            let mut playback = renderer
                .app
                .world_mut()
                .resource_mut::<animation::Playback>();
            playback.live = None;
            playback.walk_clip = motions::load(&path)?;
        }
        host.show(renderer, options.run_for, options.capture, selection, None)
            .map(|_| ())
    }
}
