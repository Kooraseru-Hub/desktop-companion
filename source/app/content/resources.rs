//! Packaged factory resources. Build configuration chooses defaults; user state never edits them.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

/// Expected integrity digest for a declared packaged resource.
#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Entry {
    pub(crate) sha256: String,
}
/// Factory-resource identities and defaults, independent of user preferences.
#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Manifest {
    pub(crate) defaults: BTreeMap<String, String>,
    pub(crate) files: BTreeMap<String, Entry>,
}
/// An installed resource root and its build-generated metadata, independent of Workshop.
#[derive(Clone)]
pub(crate) struct Factory {
    pub(crate) root: PathBuf,
    pub(crate) manifest: Manifest,
}
impl Factory {
    /// Finds resources through an explicit development override or the installed layout.
    /// Explicitly configured missing/corrupt metadata is an error, never a CWD fallback.
    pub(crate) fn locate() -> Result<Option<Self>> {
        if let Some(root) = std::env::var_os("DESKTOP_COMPANION_RESOURCES") {
            return Self::open(PathBuf::from(root)).map(Some);
        }
        let executable = std::env::current_exe()?;
        let directory = executable.parent().context("executable has no directory")?;
        for root in [
            directory.join("resources"),
            directory.join("../share/desktop-companion/resources"),
        ] {
            if root.join("manifest.json").is_file() {
                return Self::open(root).map(Some);
            }
        }
        Ok(None)
    }
    /// Reads bounded packaged metadata and validates all relative resource identities.
    pub(crate) fn open(root: PathBuf) -> Result<Self> {
        let path = root.join("manifest.json");
        ensure!(
            std::fs::metadata(&path)?.len() <= 1024 * 1024,
            "factory manifest exceeds budget"
        );
        let manifest: Manifest = serde_json::from_slice(&std::fs::read(path)?)?;
        for (relative, entry) in &manifest.files {
            ensure!(
                !relative.is_empty()
                    && Path::new(relative)
                        .components()
                        .all(|c| matches!(c, Component::Normal(_))),
                "invalid packaged resource path"
            );
            ensure!(
                entry.sha256.len() == 64 && entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid packaged resource digest"
            );
        }
        for relative in manifest.defaults.values() {
            ensure!(
                manifest.files.contains_key(relative),
                "factory default is not packaged"
            );
        }
        Ok(Self { root, manifest })
    }
    /// Returns the declared category default without implying its payload still exists.
    pub(crate) fn default_path(&self, category: &str) -> Option<PathBuf> {
        self.manifest
            .defaults
            .get(category)
            .map(|p| self.root.join(p))
    }
    /// Checks a packaged payload before loading or explicit restoration.
    pub(crate) fn validate(&self, relative: &str) -> Result<PathBuf> {
        let entry = self
            .manifest
            .files
            .get(relative)
            .context("resource is not declared")?;
        let path = self.root.join(relative);
        let canonical = path
            .canonicalize()
            .context("packaged resource is missing; repair the application")?;
        ensure!(
            canonical.starts_with(self.root.canonicalize()?),
            "packaged resource escapes its root"
        );
        ensure!(
            std::fs::metadata(&canonical)?.len() <= 512 * 1024 * 1024,
            "packaged resource exceeds budget"
        );
        ensure!(
            format!("{:x}", Sha256::digest(std::fs::read(&canonical)?)) == entry.sha256,
            "packaged resource is corrupted; repair the application"
        );
        Ok(path)
    }
    /// Restores an explicit baseline copy into a new directory; never overwrites user content.
    pub(crate) fn restore(&self, destination: &Path) -> Result<()> {
        let payloads: Vec<_> = self
            .manifest
            .files
            .keys()
            .map(|p| Ok((p, std::fs::read(self.validate(p)?)?)))
            .collect::<Result<_>>()?;
        std::fs::create_dir_all(
            destination
                .parent()
                .context("restore destination has no parent")?,
        )?;
        std::fs::create_dir(destination)
            .context("restore destination already exists or is not writable")?;
        let result = (|| -> Result<()> {
            for (relative, bytes) in payloads {
                let path = destination.join(relative);
                std::fs::create_dir_all(path.parent().context("resource has no parent")?)?;
                std::fs::write(path, bytes)?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(destination);
        }
        result
    }
}

/// Resolves and verifies a factory category only when a caller needs that default.
pub(crate) fn default_asset(category: &str) -> Result<Option<PathBuf>> {
    let Some(factory) = Factory::locate()? else {
        return Ok(None);
    };
    factory
        .manifest
        .defaults
        .get(category)
        .map(|p| factory.validate(p))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Deserialize)]
    struct Fixture {
        file: String,
        category: String,
        content: String,
        modified: String,
        escape: String,
    }
    #[test]
    fn offline_restore_checks_integrity_and_never_overwrites_user_content() -> Result<()> {
        let fixture: Fixture = serde_json::from_str(include_str!("tests/resource-cases.json"))?;
        let directory = std::env::temp_dir().join(format!(
            "companion-factory-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let baseline = directory.join("resources");
        std::fs::create_dir_all(baseline.join("animations"))?;
        let result = (|| -> Result<()> {
            std::fs::write(baseline.join(&fixture.file), &fixture.content)?;
            let mut manifest = Manifest {
                defaults: BTreeMap::from([(fixture.category.clone(), fixture.file.clone())]),
                files: BTreeMap::from([(
                    fixture.file.clone(),
                    Entry {
                        sha256: format!("{:x}", Sha256::digest(fixture.content.as_bytes())),
                    },
                )]),
            };
            std::fs::write(
                baseline.join("manifest.json"),
                serde_json::to_vec(&manifest)?,
            )?;
            let factory = Factory::open(baseline.clone())?;
            let restored = directory.join("workshop/collections/restored");
            factory.restore(&restored)?;
            std::fs::write(restored.join(&fixture.file), &fixture.modified)?;
            assert!(factory.restore(&restored).is_err());
            assert_eq!(
                std::fs::read_to_string(restored.join(&fixture.file))?,
                fixture.modified
            );
            std::fs::write(baseline.join(&fixture.file), "corrupted")?;
            assert!(factory.restore(&directory.join("failed-restore")).is_err());
            assert!(
                !directory.join("failed-restore").exists(),
                "failed validation must not create a partial restore"
            );
            manifest.files.insert(
                fixture.escape,
                Entry {
                    sha256: "0".repeat(64),
                },
            );
            std::fs::write(
                baseline.join("manifest.json"),
                serde_json::to_vec(&manifest)?,
            )?;
            assert!(Factory::open(baseline).is_err());
            Ok(())
        })();
        std::fs::remove_dir_all(directory)?;
        result
    }
}
