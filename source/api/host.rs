//! Compiled desktop-backend contract, independent of content-provider authority.

use crate::app::cli::Options;
use anyhow::Result;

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

    /// Handles platform-specific diagnostics before creating a desktop session.
    ///
    /// Returns false when the arguments are not a platform diagnostic command.
    /// # Errors
    /// Reports malformed diagnostic arguments or a failed native check.
    fn diagnostics() -> Result<bool> {
        Ok(false)
    }
}
