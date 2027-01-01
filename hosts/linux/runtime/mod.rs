//! Linux application integration and native Wayland/Plasma coordination.

pub(crate) mod attach_surface;
#[path = "../../../source/rendering/backdrop.rs"]
pub(crate) mod backdrop;
#[path = "../../../source/runtime/behavior.rs"]
mod behavior;
pub(crate) mod cursor;
pub(crate) mod diagnostics;
mod diagnostics_control;
#[path = "../../../source/diagnostics/profile.rs"]
mod diagnostics_profile;
#[path = "../../../source/rendering/frame.rs"]
mod frame;
#[path = "../../../source/runtime/input.rs"]
mod hit_area;
mod managed;
pub(crate) use managed::{
    run_managed, run_shared_world, start_managed, start_shared_world, stop_managed,
};
#[path = "../../../source/runtime/panels.rs"]
pub(crate) mod panels;
#[path = "../../../source/runtime/playlist.rs"]
mod playlist;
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
use crate::host_api::{DesktopHost, HostCapabilities, HostControl};
use anyhow::Result;

struct LinuxControl;

impl HostControl for LinuxControl {
    fn capabilities(&self) -> HostCapabilities {
        Native::capabilities()
    }

    fn compositor_effect_status(&self) -> crate::host_api::CompositorEffectStatus {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(std::path::Path::to_path_buf));
        let available = exe_dir.as_ref().is_some_and(|dir| {
            dir.join("kwin-glass.so").is_file() && dir.join("qt-material-worker").is_file()
        }) && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let state_home = std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))
            });
        let installed = state_home
            .as_ref()
            .is_some_and(|base| base.join("desktop-companion/kwin-glass/owned").is_file());
        crate::host_api::CompositorEffectStatus {
            available,
            compatible: false,
            installed,
            enabled: false,
            operational: false,
            reason: (!available)
                .then(|| "KWin Glass artifacts or Wayland session unavailable".into()),
        }
    }

    fn stop_managed(&self) -> Result<()> {
        stop_managed()
    }

    fn start_managed(&self, id: &str) -> Result<()> {
        start_managed(id)
    }

    fn start_shared_world(&self) -> Result<()> {
        start_shared_world()
    }

    fn pick_wander_area(&self) -> Result<Option<WanderArea>, String> {
        pick_wander_area()
    }

    fn validate_wander_area(&self, area: WanderArea) -> Result<()> {
        validate_wander_area(area)
    }
}

static CONTROL: LinuxControl = LinuxControl;

/// Compiled Linux desktop backend; renderer and content providers remain shared.
pub(crate) struct Native;

impl DesktopHost for Native {
    fn capabilities() -> HostCapabilities {
        HostCapabilities {
            desktop_session: std::env::var_os("WAYLAND_DISPLAY").is_some(),
            layer_shell: true,
            seat_input: true,
            wander_area_picker: true,
            kwin_bridge: std::env::var("XDG_CURRENT_DESKTOP")
                .is_ok_and(|value| value.contains("KDE")),
            kwin_glass: true,
            plasma_integration: std::env::var("XDG_CURRENT_DESKTOP")
                .is_ok_and(|value| value.contains("KDE")),
        }
    }

    fn control() -> &'static dyn HostControl {
        &CONTROL
    }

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
