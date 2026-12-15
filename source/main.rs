mod app;
#[path = "api/host.rs"]
mod host_api;
#[path = "../hosts/mod.rs"]
mod hosts;
#[path = "api/management/mod.rs"]
mod management;

fn main() -> anyhow::Result<()> {
    if std::env::args_os().skip(1).eq(["--management-probe"]) {
        println!(
            "{}",
            serde_json::json!({
                "protocolVersion": 1,
                "runtimeVersion": env!("CARGO_PKG_VERSION"),
            })
        );
        return Ok(());
    }
    if std::env::args_os()
        .skip(1)
        .eq([management::REQUEST_ARGUMENT])
    {
        return app::management::run();
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().skip(1).eq(["--managed-renderer"]) {
        return hosts::implementation::run_managed();
    }
    app::run::<hosts::Native>()
}
