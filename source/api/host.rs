//! Compiled desktop-backend contract, independent of content-provider authority.

use crate::{app::cli::Options, management::WanderArea};
use anyhow::Result;

/// Neutral runtime capabilities reported by the selected host adapter.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct HostCapabilities {
    pub(crate) desktop_session: bool,
    pub(crate) layer_shell: bool,
    pub(crate) seat_input: bool,
    pub(crate) wander_area_picker: bool,
    pub(crate) kwin_bridge: bool,
    pub(crate) kwin_glass: bool,
    pub(crate) plasma_integration: bool,
}

/// Distinct lifecycle states for a host-provided compositor effect backend
/// (for example KWin Glass on KDE Wayland). States are never conflated.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompositorEffectStatus {
    /// Plugin artifacts exist for this installation and host platform.
    pub(crate) available: bool,
    /// Plugin matches the running compositor version and graphics probe.
    pub(crate) compatible: bool,
    /// Owned integration module is installed in the compositor plugin path.
    pub(crate) installed: bool,
    /// Integration is enabled in compositor configuration.
    pub(crate) enabled: bool,
    /// Effect is actively loaded and running without conflicts.
    pub(crate) operational: bool,
    /// Diagnostic explanation when the effect is not operational.
    pub(crate) reason: Option<String>,
}

/// Platform operations injected into application management.
///
/// Tests inject fake implementations so lifecycle, wander-area and renderer
/// control logic never require a live compositor or KWin session.
pub(crate) trait HostControl {
    /// Returns the capabilities declared by this host adapter.
    fn capabilities(&self) -> HostCapabilities;

    /// Returns distinct lifecycle states for the host compositor effect backend.
    fn compositor_effect_status(&self) -> CompositorEffectStatus {
        CompositorEffectStatus::default()
    }

    /// Stops managed renderer processes for this host.
    fn stop_managed(&self) -> Result<()>;

    /// Starts or ensures a managed renderer process for the given character ID.
    fn start_managed(&self, id: &str) -> Result<()>;

    /// Starts or ensures the shared-world renderer process.
    fn start_shared_world(&self) -> Result<()>;

    /// Opens an interactive desktop region selector if supported by the host.
    fn pick_wander_area(&self) -> Result<Option<WanderArea>, String>;

    /// Validates a requested wander area against the current desktop layout.
    fn validate_wander_area(&self, area: WanderArea) -> Result<()>;
}

/// A platform owns its native event loop and presentation lifecycle.
///
/// Implementations consume application options and release native resources on
/// exit. Content providers never implement this interface or gain its authority.
pub(crate) trait DesktopHost {
    /// Runs the interactive desktop session until shutdown or its requested deadline.
    ///
    /// # Errors
    /// Reports unavailable platform services, presentation failure or invalid settings.
    fn run(options: Options) -> Result<()>;

    /// Returns the host's neutral capability descriptor.
    fn capabilities() -> HostCapabilities;

    /// Returns the platform control port injected into application management.
    fn control() -> &'static dyn HostControl;

    /// Handles platform-specific diagnostics before creating a desktop session.
    ///
    /// Returns false when the arguments are not a platform diagnostic command.
    /// # Errors
    /// Reports malformed diagnostic arguments or a failed native check.
    fn diagnostics() -> Result<bool> {
        Ok(false)
    }
}
