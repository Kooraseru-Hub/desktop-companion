//! SQLite preference ownership and non-destructive legacy imports.
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// Shared per-user data root; an explicit override supports portable/development instances.
pub(crate) fn root() -> Result<PathBuf> {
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
pub(crate) struct Store {
    connection: Connection,
}
impl Store {
    /// Opens an additive, versionless preference schema, preserving unrelated user data.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        std::fs::create_dir_all(path.parent().context("database has no parent")?)?;
        let connection = Connection::open(path)
            .context("opening user state; preserve the database when repairing")?;
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS preferences (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);")?;
        Ok(Self { connection })
    }
    /// Opens the shared persistent store outside the deletable Workshop library.
    pub(crate) fn user() -> Result<Self> {
        Self::open(&root()?.join("state.sqlite"))
    }
    /// Reads a typed preference without modifying missing or invalid values.
    pub(crate) fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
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
    pub(crate) fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        ensure!(
            !key.is_empty() && key.len() <= 200,
            "invalid preference key"
        );
        self.connection.execute("INSERT INTO preferences(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,serde_json::to_string(value)?])?;
        Ok(())
    }
    /// Updates one preference under a write lock so independent clients cannot lose changes.
    pub(crate) fn update<T: Default + Serialize + DeserializeOwned>(
        &mut self,
        key: &str,
        change: impl FnOnce(&mut T) -> Result<()>,
    ) -> Result<T> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let stored: Option<String> = transaction
            .query_row("SELECT value FROM preferences WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        let mut value = stored
            .map(|json| serde_json::from_str(&json))
            .transpose()?
            .unwrap_or_default();
        change(&mut value)?;
        transaction.execute("INSERT INTO preferences(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, serde_json::to_string(&value)?])?;
        transaction.commit()?;
        Ok(value)
    }

    /// Returns a preference snapshot for native controls; callers never write SQLite directly.
    pub(crate) fn all(&self) -> Result<serde_json::Map<String, serde_json::Value>> {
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
    pub(crate) fn import(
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
