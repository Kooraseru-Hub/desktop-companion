//! Selects a host by the filesystem contract shared with local and CI discovery.

use std::{collections::BTreeMap, env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?)
        .join("../..")
        .canonicalize()?;
    let hosts = root.join("hosts");
    // Watching the directory catches newly added or removed host entries.
    println!("cargo:rerun-if-changed={}", hosts.display());
    let os = env::var("CARGO_CFG_TARGET_OS")?;
    let architecture = env::var("CARGO_CFG_TARGET_ARCH")?;
    let host = hosts.join(&os);
    let runtime = host.join("runtime/mod.rs");
    let selected = host.join("build.luau").is_file();
    let module = if selected {
        assert!(runtime.is_file(), "host has no runtime entry for {os}");
        assert!(
            host.join("targets")
                .join(&architecture)
                .join("build.toml")
                .is_file(),
            "host has no target implementation for {os}/{architecture}"
        );
        runtime
    } else {
        hosts.join("unsupported.rs")
    }
    .canonicalize()?;
    assert!(
        module.starts_with(&hosts),
        "host runtime escapes the checkout"
    );
    let generated = format!(
        "#[path = {module:?}]\npub(crate) mod implementation;\npub(crate) use implementation::Native;\n",
        module = module.to_string_lossy(),
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("desktop_host.rs"),
        generated,
    )?;

    // Platform linker policy belongs beside its runtime, never in a host inventory.
    let link = host.join("runtime/link.json");
    if selected && link.is_file() {
        let profiles: BTreeMap<String, BTreeMap<String, Vec<String>>> =
            serde_json::from_slice(&fs::read(link)?)?;
        let profile = env::var("PROFILE")?;
        let environment = env::var("CARGO_CFG_TARGET_ENV")?;
        if let Some(arguments) = profiles
            .get(&profile)
            .and_then(|settings| settings.get(&environment))
        {
            for argument in arguments {
                assert!(
                    !argument.contains(['\n', '\r']),
                    "invalid host link argument"
                );
                println!("cargo:rustc-link-arg-bin=desktop-companion={argument}");
            }
        }
    }
    Ok(())
}
