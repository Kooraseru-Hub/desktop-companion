//! Fallback for undeclared platforms; headless application operations remain available.

/// Rejects desktop sessions when the host folders contain no matching implementation.
pub(crate) struct Native;

impl crate::host_api::DesktopHost for Native {
    fn run(_options: crate::app::cli::Options) -> anyhow::Result<()> {
        anyhow::bail!("Desktop hosting is not implemented for this platform")
    }
}
