mod app;
#[path = "api/host.rs"]
mod host_api;
#[path = "../hosts/mod.rs"]
mod hosts;

fn main() -> anyhow::Result<()> {
    app::run::<hosts::Native>()
}
