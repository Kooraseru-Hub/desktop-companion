//! Build-selected native hosts. This module grants no content-plugin authority.

#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::Linux as Native;
#[cfg(target_os = "windows")]
pub(crate) use windows::Windows as Native;

/// Unsupported-platform backend that permits headless work but rejects desktop hosting.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) struct Native;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl crate::host_api::DesktopHost for Native {
    fn run(_options: crate::app::cli::Options) -> anyhow::Result<()> {
        anyhow::bail!("Desktop hosting is not implemented for this platform")
    }
}
