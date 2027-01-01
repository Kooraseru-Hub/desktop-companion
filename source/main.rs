mod app;
#[cfg(target_os = "linux")]
#[path = "diagnostics/artifacts.rs"]
mod debug_artifacts;
#[cfg(target_os = "linux")]
#[path = "diagnostics/cli.rs"]
mod debug_cli;
#[cfg(target_os = "linux")]
#[path = "diagnostics/mcp.rs"]
mod debug_mcp;
#[cfg(target_os = "linux")]
#[path = "diagnostics/scenario.rs"]
mod debug_scenario;
#[cfg(target_os = "linux")]
#[path = "api/diagnostics/mod.rs"]
mod diagnostics;
#[path = "api/host.rs"]
mod host_api;
#[path = "../hosts/mod.rs"]
mod hosts;
#[path = "api/management/mod.rs"]
mod management;

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() == Some(std::ffi::OsStr::new("--pmx-import-native")) {
            use std::io::Write;
            let path = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("Missing PMX path"))?;
            anyhow::ensure!(args.next().is_none(), "Unexpected PMX import arguments");
            let limit = 2 * 1024 * 1024 * 1024;
            nix::sys::resource::setrlimit(nix::sys::resource::Resource::RLIMIT_AS, limit, limit)?;
            let asset = companion_pmx::import(std::path::Path::new(&path))?;
            let bytes =
                virtual_character_asset::encode(&asset, virtual_character_asset::Encoding::Binary)?;
            std::io::stdout().lock().write_all(&bytes)?;
            return Ok(());
        }
    }
    if std::env::args_os().skip(1).eq(["--management-probe"]) {
        use host_api::DesktopHost;
        println!(
            "{}",
            serde_json::json!({
                "protocolVersion": 1,
                "runtimeVersion": env!("CARGO_PKG_VERSION"),
                "compositorEffect": hosts::Native::control().compositor_effect_status(),
            })
        );
        return Ok(());
    }
    if std::env::args_os()
        .skip(1)
        .eq([management::REQUEST_ARGUMENT])
    {
        use host_api::DesktopHost;
        return app::management::run(hosts::Native::control());
    }
    #[cfg(target_os = "linux")]
    {
        let mut arguments = std::env::args().skip(1);
        let first = arguments.next();
        if first.as_deref() == Some("debug") {
            return debug_cli::run(arguments);
        }
        if first.as_deref() == Some("--shared-world") {
            anyhow::ensure!(
                arguments.next().is_none(),
                "Unexpected shared world arguments"
            );
            return hosts::implementation::run_shared_world();
        }
        if first.as_deref() == Some("--managed-renderer") {
            let id = arguments
                .next()
                .ok_or_else(|| anyhow::anyhow!("Missing managed companion ID"))?;
            anyhow::ensure!(
                arguments.next().is_none(),
                "Unexpected managed renderer arguments"
            );
            return hosts::implementation::run_managed(&id);
        }
    }
    app::run::<hosts::Native>()
}
