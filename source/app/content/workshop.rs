//! Rebuildable discovery of user-owned content. A candidate is not a validated asset.
use anyhow::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Discovered content locator; discovery alone establishes neither validity nor executable authority.
#[derive(Serialize)]
pub(crate) struct Candidate {
    pub(crate) path: PathBuf,
    pub(crate) category: &'static str,
    pub(crate) validation: &'static str,
}
/// Rebuildable content inventory with diagnostics for unreadable or bounded-out entries.
#[derive(Default, Serialize)]
pub(crate) struct Inventory {
    pub(crate) assets: Vec<Candidate>,
    pub(crate) diagnostics: Vec<String>,
}
/// Scans loose files and dependency folders without manifests or following symlinks.
/// A missing library is empty; unreadable folders and bounded-scan limits become diagnostics.
pub(crate) fn discover(root: &Path) -> Result<Inventory> {
    let mut inventory = Inventory::default();
    let mut pending = vec![(root.to_path_buf(), 0)];
    let mut visited = 0;
    while let Some((directory, depth)) = pending.pop() {
        if depth > 16 {
            inventory
                .diagnostics
                .push(format!("Folder nesting limit: {}", directory.display()));
            continue;
        }
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(e) if directory == root && e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                inventory
                    .diagnostics
                    .push(format!("{}: {e}", directory.display()));
                continue;
            }
        };
        for entry in entries {
            visited += 1;
            if visited > 10_000 {
                inventory
                    .diagnostics
                    .push("Library scan entry budget reached".into());
                return Ok(inventory);
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    inventory.diagnostics.push(e.to_string());
                    continue;
                }
            };
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) => {
                    inventory.diagnostics.push(e.to_string());
                    continue;
                }
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                pending.push((entry.path(), depth + 1));
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = entry.path();
            let extension = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let category = match extension.as_str() {
                "vrm" | "glb" | "gltf" | "fbx" | "pmx" | "pmd" | "me" => "model",
                "vrma" | "vmd" | "vpd" | "anim" => "animation",
                _ => continue,
            };
            inventory.assets.push(Candidate {
                path,
                category,
                validation: "not_checked",
            });
        }
    }
    inventory.assets.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(inventory)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(serde::Deserialize)]
    struct Fixture {
        files: Vec<String>,
        expected_candidates: usize,
        depth: usize,
    }
    #[test]
    fn loose_content_discovery_survives_deletion_and_limits_nested_input() -> Result<()> {
        let fixture: Fixture = serde_json::from_str(include_str!("tests/library-cases.json"))?;
        let root = std::env::temp_dir().join(format!(
            "companion-library-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        assert!(discover(&root)?.assets.is_empty());
        std::fs::create_dir(&root)?;
        let result = (|| -> Result<()> {
            for relative in fixture.files {
                let path = root.join(relative);
                std::fs::create_dir_all(path.parent().unwrap())?;
                std::fs::write(path, b"arbitrary user bytes")?;
            }
            let inventory = discover(&root)?;
            assert_eq!(inventory.assets.len(), fixture.expected_candidates);
            assert!(
                inventory
                    .assets
                    .iter()
                    .all(|a| a.validation == "not_checked"),
                "discovery must not claim malformed candidates are ready"
            );
            let mut deep = root.clone();
            for _ in 0..fixture.depth {
                deep = deep.join("nested");
            }
            std::fs::create_dir_all(deep)?;
            assert!(!discover(&root)?.diagnostics.is_empty());
            Ok(())
        })();
        std::fs::remove_dir_all(&root)?;
        assert!(discover(&root)?.assets.is_empty());
        result
    }
}
