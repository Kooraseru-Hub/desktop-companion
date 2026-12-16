fn main() {
    let commands = tauri_build::AppManifest::new().commands(&[
        "management_request",
        "management_palette",
        "management_destination",
        "pick_wander_area",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("building the management shell");
}
