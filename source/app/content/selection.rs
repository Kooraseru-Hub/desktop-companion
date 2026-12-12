//! Desired and active model selection; failures preserve the active candidate.
use crate::app::preferences::{Store, root};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A remembered locator remains meaningful when its file is temporarily absent.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct AssetRef {
    pub(crate) path: PathBuf,
}
/// Structured selection failures for native UI and command clients.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailureKind {
    MissingAsset,
    MissingPlugin,
    MissingExternalDependency,
    UnsupportedFormat,
    DisabledPlugin,
    InvalidAsset,
    LoaderFailure,
}
/// Actionable selection failure retained alongside the desired and active identities.
#[derive(Debug, Serialize)]
pub(crate) struct Failure {
    pub(crate) kind: FailureKind,
    pub(crate) detail: String,
}
/// Low-frequency selection state; simulation and rendering retain their own clocks/resources.
#[derive(Default, Serialize)]
pub(crate) struct Selection {
    pub(crate) factory_default: Option<AssetRef>,
    #[serde(skip)]
    factory_context: Option<crate::app::content::resources::Factory>,
    pub(crate) primary: Option<AssetRef>,
    pub(crate) desired: Option<AssetRef>,
    pub(crate) active: Option<AssetRef>,
    pub(crate) failure: Option<Failure>,
}
impl Selection {
    /// No primary means factory selection; a missing primary is not silently substituted.
    pub(crate) fn read(
        store: &Store,
        factory: Option<&crate::app::content::resources::Factory>,
    ) -> Result<Self> {
        let primary = store.get::<AssetRef>("model.primary")?;
        let factory_default = factory
            .and_then(|f| f.default_path("model"))
            .map(|path| AssetRef { path });
        let desired = primary.clone().or_else(|| factory_default.clone());
        Ok(Self {
            primary,
            factory_context: factory.cloned(),
            factory_default,
            desired,
            ..Default::default()
        })
    }
    /// Requests a session model without altering the saved primary preference.
    pub(crate) fn request(&mut self, path: PathBuf) {
        self.desired = Some(AssetRef { path });
        self.failure = None;
    }
    /// Resolves support and validates through the existing registered loader.
    pub(crate) fn prepare(&mut self, store: &Store) -> Result<Option<crate::app::model::Model>> {
        self.failure = None;
        let Some(asset) = &self.desired else {
            return Ok(None);
        };
        let path = &asset.path;
        if let Some(factory) = &self.factory_context
            && factory.default_path("model").as_ref() == Some(path)
            && let Some(relative) = factory.manifest.defaults.get("model")
            && let Err(error) = factory.validate(relative)
        {
            self.failure = Some(Failure {
                kind: FailureKind::InvalidAsset,
                detail: format!("Factory resource unavailable: {error:#}"),
            });
            return Ok(None);
        }

        let failure = if !path.is_file() {
            Some(Failure {
                kind: FailureKind::MissingAsset,
                detail: format!("Model is missing: {}", path.display()),
            })
        } else {
            crate::app::content::providers::model_requirement(path, store)?
        };
        if let Some(failure) = failure {
            self.failure = Some(failure);
            return Ok(None);
        }
        if let Ok(missing) = crate::app::model::missing_dependencies(path)
            && !missing.is_empty()
        {
            self.failure = Some(Failure {
                kind: FailureKind::MissingExternalDependency,
                detail: format!(
                    "Missing model dependencies: {}",
                    missing
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            });
            return Ok(None);
        }
        match crate::app::content::providers::model(path) {
            Ok(model) => Ok(Some(model)),
            Err(error) => {
                self.failure = Some(Failure {
                    kind: FailureKind::InvalidAsset,
                    detail: format!("{error:#}"),
                });
                Ok(None)
            }
        }
    }
    /// Commits only after the host confirms a usable presented candidate.
    pub(crate) fn activate(&mut self) {
        self.active = self.desired.clone();
        self.failure = None;
    }
}

impl Selection {
    /// Publishes observed session state for native controls; this file is not a preference authority.
    pub(crate) fn publish(&self) -> Result<()> {
        let directory = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or(root()?.join("runtime"))
            .join("desktop-companion");
        std::fs::create_dir_all(&directory)?;
        let next = directory.join("selection.json.next");
        std::fs::write(&next, serde_json::to_vec(self)?)?;
        std::fs::rename(next, directory.join("selection.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Deserialize)]
    struct Fixture {
        primary: String,
        newer_speed: serde_json::Value,
        legacy_speed: serde_json::Value,
        malformed_content: String,
        corrupt_database: String,
    }
    #[test]
    fn missing_assets_retain_preferences_and_imports_never_overwrite_newer_choices() -> Result<()> {
        let fixture: Fixture = serde_json::from_str(include_str!("tests/state-cases.json"))?;
        let directory = std::env::temp_dir().join(format!(
            "companion-state-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&directory)?;
        let result = (|| -> Result<()> {
            let database = directory.join("state.sqlite");
            let asset = AssetRef {
                path: directory.join(&fixture.primary),
            };
            let mut store = Store::open(&database)?;
            store.set("model.primary", &asset)?;
            store.set("locomotion", &fixture.newer_speed)?;
            let mut legacy = serde_json::Map::new();
            legacy.insert("locomotion".into(), fixture.legacy_speed);
            store.import("fixture", &legacy)?;
            assert_eq!(
                store.get::<serde_json::Value>("locomotion")?,
                Some(fixture.newer_speed)
            );
            let mut selection = Selection::read(&store, None)?;
            selection.active = Some(AssetRef {
                path: directory.join("previous-active.vrm"),
            });
            assert!(selection.prepare(&store)?.is_none());
            assert_eq!(
                selection.failure.as_ref().unwrap().kind,
                FailureKind::MissingAsset
            );
            std::fs::create_dir_all(asset.path.parent().unwrap())?;
            std::fs::write(&asset.path, fixture.malformed_content)?;
            assert!(selection.prepare(&store)?.is_none());
            assert_eq!(
                selection.failure.as_ref().unwrap().kind,
                FailureKind::InvalidAsset
            );
            assert!(
                selection.active.is_some(),
                "failed candidates must not evict the active asset"
            );
            std::fs::remove_dir_all(directory.join("workshop"))?;
            drop(store);
            let store = Store::open(&database)?;
            assert_eq!(
                store.get::<AssetRef>("model.primary")?.unwrap().path,
                asset.path
            );
            assert!(
                database.is_file(),
                "Workshop deletion must not delete persistent state"
            );
            store.set("model.primary", &Option::<AssetRef>::None)?;
            assert!(
                Selection::read(&store, None)?.desired.is_none(),
                "explicitly clearing primary must be a valid unset preference"
            );
            let corrupt = directory.join("corrupt.sqlite");
            std::fs::write(&corrupt, &fixture.corrupt_database)?;
            assert!(Store::open(&corrupt).is_err());
            assert_eq!(
                std::fs::read_to_string(corrupt)?,
                fixture.corrupt_database,
                "corruption must not trigger silent reset"
            );
            Ok(())
        })();
        std::fs::remove_dir_all(directory)?;
        result
    }
}
