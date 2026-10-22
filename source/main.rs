#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
#[path = "api/host.rs"]
mod host_api;
#[path = "../hosts/mod.rs"]
mod hosts;

fn main() -> anyhow::Result<()> {
    app::run::<hosts::Native>()
}
