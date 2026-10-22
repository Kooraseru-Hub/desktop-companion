//! Durable preferences and model-selection coordination. Filesystem presence is never a DB fact.
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// Shared per-user data root; an explicit override supports portable/development instances.
pub fn root() -> Result<PathBuf> {
    if let Some(root) = std::env::var_os("DESKTOP_COMPANION_DATA") {
        return Ok(PathBuf::from(root));
    }
    #[cfg(target_os = "windows")]
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unset")?);
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?)
        .join("Library/Application Support");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(
            PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?).join(".local/share"),
        );
    Ok(base.join("desktop-companion"))
}
/// One SQLite preference owner. Corruption is reported without replacing the database.
pub struct Store {
    connection: Connection,
}
impl Store {
    /// Opens an additive, versionless preference schema, preserving unrelated user data.
    pub fn open(path: &Path) -> Result<Self> {
        std::fs::create_dir_all(path.parent().context("database has no parent")?)?;
        let connection = Connection::open(path)
            .context("opening user state; preserve the database when repairing")?;
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS preferences (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);")?;
        Ok(Self { connection })
    }
    /// Opens the shared persistent store outside the deletable Workshop library.
    pub fn user() -> Result<Self> {
        Self::open(&root()?.join("state.sqlite"))
    }
    /// Reads a typed preference without modifying missing or invalid values.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let value: Option<String> = self
            .connection
            .query_row("SELECT value FROM preferences WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        value
            .filter(|v| v.trim() != "null")
            .map(|v| serde_json::from_str(&v).context("invalid persisted preference"))
            .transpose()
    }
    /// Atomically writes a user choice. Asset deletion never calls this operation.
    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        ensure!(
            !key.is_empty() && key.len() <= 200,
            "invalid preference key"
        );
        self.connection.execute("INSERT INTO preferences(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,serde_json::to_string(value)?])?;
        Ok(())
    }
    /// Returns a preference snapshot for native controls; callers never write SQLite directly.
    pub fn all(&self) -> Result<serde_json::Map<String, serde_json::Value>> {
        let mut query = self
            .connection
            .prepare("SELECT key,value FROM preferences ORDER BY key")?;
        let rows = query.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut values = serde_json::Map::new();
        for row in rows {
            let (key, value) = row?;
            values.insert(key, serde_json::from_str(&value)?);
        }
        Ok(values)
    }
    /// Imports legacy preferences once, transactionally, without overriding newer choices.
    pub fn import(
        &mut self,
        origin: &str,
        values: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<()> {
        let marker = format!("migration.{origin}");
        if self.get::<bool>(&marker)?.unwrap_or(false) {
            return Ok(());
        }
        let transaction = self.connection.transaction()?;
        for (key, value) in values {
            transaction.execute(
                "INSERT OR IGNORE INTO preferences(key,value) VALUES (?1,?2)",
                params![key, serde_json::to_string(value)?],
            )?;
        }
        transaction.execute(
            "INSERT INTO preferences(key,value) VALUES (?1,'true')",
            [marker],
        )?;
        transaction.commit()?;
        Ok(())
    }
}

/// A remembered locator remains meaningful when its file is temporarily absent.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AssetRef {
    pub path: PathBuf,
}
/// Structured selection failures for native UI and command clients.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    MissingAsset,
    MissingPlugin,
    MissingExternalDependency,
    UnsupportedFormat,
    DisabledPlugin,
    InvalidAsset,
    LoaderFailure,
}
#[derive(Debug, Serialize)]
pub struct Failure {
    pub kind: FailureKind,
    pub detail: String,
}
/// Low-frequency selection state; simulation and rendering retain their own clocks/resources.
#[derive(Default, Serialize)]
pub struct Selection {
    pub factory_default: Option<AssetRef>,
    #[serde(skip)]
    factory_context: Option<crate::resources::Factory>,
    pub primary: Option<AssetRef>,
    pub desired: Option<AssetRef>,
    pub active: Option<AssetRef>,
    pub failure: Option<Failure>,
}
impl Selection {
    /// No primary means factory selection; a missing primary is not silently substituted.
    pub fn read(store: &Store, factory: Option<&crate::resources::Factory>) -> Result<Self> {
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
    pub fn request(&mut self, path: PathBuf) {
        self.desired = Some(AssetRef { path });
        self.failure = None;
    }
    /// Resolves support and validates through the existing registered loader.
    pub fn prepare(&mut self, store: &Store) -> Result<Option<crate::model::Model>> {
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
            crate::packages::model_requirement(path, store)?
        };
        if let Some(failure) = failure {
            self.failure = Some(failure);
            return Ok(None);
        }
        if let Ok(missing) = crate::model::missing_dependencies(path)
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
        match crate::packages::model(path) {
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
    pub fn activate(&mut self) {
        self.active = self.desired.clone();
        self.failure = None;
    }
}

/// Headless state/library commands use the same persistence and loaders as the hosts.
pub fn command() -> Result<bool> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(command) = args.first().and_then(|a| a.to_str()) else {
        return Ok(false);
    };
    if !matches!(
        command,
        "--preferences"
            | "--library-state"
            | "--primary-model"
            | "--clear-primary"
            | "--preference-get"
            | "--preference-set"
            | "--import-preferences"
            | "--initialize-primary"
            | "--restore-factory"
    ) {
        return Ok(false);
    }
    let mut store = Store::user()?;
    match command {
        "--preferences" => {
            ensure!(args.len() == 1, "--preferences takes no arguments");
            println!("{}", serde_json::to_string(&store.all()?)?);
        }
        "--library-state" => {
            ensure!(args.len() == 1, "--library-state takes no arguments");
            let factory = crate::resources::Factory::locate()?;
            let mut selection = Selection::read(&store, factory.as_ref())?;
            selection.prepare(&store)?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({"selection":selection,"workshop":crate::library::discover(&root()?.join("workshop"))?})
                )?
            );
        }
        "--primary-model" => {
            ensure!(
                args.len() == 2,
                "--primary-model requires a path; it records preference without starting a renderer"
            );
            let path = PathBuf::from(&args[1]);
            let path = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()?.join(path)
            };
            store.set("model.primary", &AssetRef { path })?;
        }
        "--clear-primary" => {
            ensure!(args.len() == 1, "--clear-primary takes no arguments");
            store.set("model.primary", &Option::<AssetRef>::None)?;
        }
        "--initialize-primary" => {
            ensure!(
                args.len() == 2,
                "--initialize-primary requires the legacy development path"
            );
            let mut values = serde_json::Map::new();
            if Path::new(&args[1]).is_file() {
                values.insert(
                    "model.primary".into(),
                    serde_json::to_value(AssetRef {
                        path: PathBuf::from(&args[1]),
                    })?,
                );
            }
            store.import("development-primary", &values)?;
        }
        "--preference-get" => {
            ensure!(args.len() == 2, "--preference-get requires a key");
            let value = store.get::<serde_json::Value>(args[1].to_str().context("invalid key")?)?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({"value":value}))?
            );
        }
        "--preference-set" => {
            ensure!(
                args.len() == 3,
                "--preference-set requires a key and JSON value"
            );
            let value: serde_json::Value =
                serde_json::from_str(args[2].to_str().context("invalid JSON")?)?;
            let key = args[1].to_str().context("invalid key")?;
            if key == "locomotion" {
                serde_json::from_value::<crate::frame::Behavior>(value.clone())?.validate()?;
            }
            if key == "avatar_scale" {
                ensure!(
                    value
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && (0.25..=2.0).contains(&v)),
                    "avatar scale must be 0.25–2.0"
                );
            }
            if key == "look_transition" {
                ensure!(
                    value
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && (0.2..=3.0).contains(&v)),
                    "look transition must be 0.2–3 seconds"
                );
            }
            store.set(key, &value)?;
        }
        "--import-preferences" => {
            ensure!(
                args.len() == 3,
                "--import-preferences requires an origin and JSON object"
            );
            let values = serde_json::from_str(args[2].to_str().context("invalid JSON")?)?;
            store.import(args[1].to_str().context("invalid origin")?, &values)?;
        }
        "--restore-factory" => {
            ensure!(
                args.len() == 2,
                "--restore-factory requires a new collection name"
            );
            let name = Path::new(&args[1]);
            ensure!(
                name.components().count() == 1
                    && matches!(
                        name.components().next(),
                        Some(std::path::Component::Normal(_))
                    ),
                "restore name must be a single directory name"
            );
            crate::resources::Factory::locate()?
                .context("No packaged baseline; repair the application")?
                .restore(&root()?.join("workshop/collections").join(name))?;
        }
        _ => unreachable!(),
    }
    Ok(true)
}

impl Selection {
    /// Publishes observed session state for native controls; this file is not a preference authority.
    pub fn publish(&self) -> Result<()> {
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
