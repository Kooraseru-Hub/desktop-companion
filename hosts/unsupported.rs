//! Fallback for undeclared platforms; headless application operations remain available.

use crate::{
    host_api::{DesktopHost, HostCapabilities, HostControl},
    management::WanderArea,
};

struct UnsupportedControl;

impl HostControl for UnsupportedControl {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::default()
    }

    fn compositor_effect_status(&self) -> crate::host_api::CompositorEffectStatus {
        crate::host_api::CompositorEffectStatus {
            reason: Some("Compositor effects are not implemented for this platform".into()),
            ..Default::default()
        }
    }

    fn stop_managed(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn start_managed(&self, _id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Managed rendering is not implemented for this platform")
    }

    fn start_shared_world(&self) -> anyhow::Result<()> {
        anyhow::bail!("Shared World rendering is not implemented for this platform")
    }

    fn pick_wander_area(&self) -> Result<Option<WanderArea>, String> {
        Err("Desktop area selection is currently available on Linux".into())
    }

    fn validate_wander_area(&self, _area: WanderArea) -> anyhow::Result<()> {
        Ok(())
    }
}

static CONTROL: UnsupportedControl = UnsupportedControl;

/// Rejects desktop sessions when the host folders contain no matching implementation.
pub(crate) struct Native;

impl DesktopHost for Native {
    fn run(_options: crate::app::cli::Options) -> anyhow::Result<()> {
        anyhow::bail!("Desktop hosting is not implemented for this platform")
    }

    fn capabilities() -> HostCapabilities {
        HostCapabilities::default()
    }

    fn control() -> &'static dyn HostControl {
        &CONTROL
    }
}
