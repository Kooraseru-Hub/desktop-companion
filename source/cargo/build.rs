//! Selects a host runtime and optional linker policy from the canonical target descriptor.

use serde_json::Value;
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
    let manifest_path = hosts
        .join(&os)
        .join("targets")
        .join(&architecture)
        .join("target.json");
    let (module, link_policy) = if manifest_path.is_file() {
        let descriptor: Value = serde_json::from_slice(&fs::read(&manifest_path)?)?;
        let version = descriptor
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .expect("missing numeric schemaVersion");
        assert_eq!(
            version,
            1,
            "unsupported target schemaVersion in {}",
            manifest_path.display()
        );
        let runtime = descriptor
            .get("runtime")
            .and_then(Value::as_object)
            .expect("missing runtime object in target descriptor");
        let entry_rel = runtime
            .get("entry")
            .and_then(Value::as_str)
            .expect("missing runtime.entry in target descriptor");
        let owner_prefix = format!("hosts/{os}/");
        assert!(
            entry_rel.starts_with(&owner_prefix),
            "host runtime entry escapes {owner_prefix}: {entry_rel}"
        );
        let entry = root.join(entry_rel);
        assert!(
            entry.is_file(),
            "host has no runtime entry at {}",
            entry.display()
        );
        let link = runtime
            .get("linkPolicy")
            .and_then(Value::as_str)
            .map(|rel| {
                assert!(
                    rel.starts_with(&owner_prefix),
                    "host linkPolicy escapes {owner_prefix}: {rel}"
                );
                root.join(rel)
            });
        (entry, link)
    } else {
        (hosts.join("unsupported.rs"), None)
    };
    let module = module.canonicalize()?;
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
    if let Some(link) = link_policy
        && link.is_file()
    {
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
