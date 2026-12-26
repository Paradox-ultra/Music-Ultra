use crate::models::{DownloadItem, Playlist, Track};
use crate::security::{SecretStore, SecurityError};
use crate::settings::AppSettings;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;

const LATEST_SCHEMA_VERSION: i64 = 1;
pub const SUBSONIC_SECRET_KEY: &str = "subsonic_password";

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Security error: {0}")]
    Security(#[from] SecurityError),
}

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        if let Some(parent) = path.as_ref().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn schema_version(&self) -> Result<i64, StorageError> {
        self.conn
            .execute_batch("CREATE TABLE IF NOT EXISTS schema_meta (id INTEGER PRIMARY KEY CHECK (id = 1), version INTEGER NOT NULL);")?;
        let ver: Option<i64> = self
            .conn
            .query_row("SELECT version FROM schema_meta WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(ver.unwrap_or(0))
    }

    fn migrate(&self) -> Result<(), StorageError> {
        let current = self.schema_version()?;
        if current < 1 {
            let tx = self.conn.unchecked_transaction()?;
            tx.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value_json TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS secrets (
                    key TEXT PRIMARY KEY,
                    protected_value TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS tracks (
                    id TEXT PRIMARY KEY,
                    file_path TEXT UNIQUE,
                    json_data TEXT NOT NULL,
                    missing_on_disk INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS playlists (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    author TEXT,
                    total_count INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS playlist_tracks (
                    playlist_id TEXT NOT NULL,
                    track_id TEXT NOT NULL,
                    position INTEGER NOT NULL,
                    PRIMARY KEY (playlist_id, track_id),
                    FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE
                );
                CREATE TABLE IF NOT EXISTS downloads (
                    id TEXT PRIMARY KEY,
                    track_id TEXT NOT NULL,
                    destination_path TEXT NOT NULL,
                    json_data TEXT NOT NULL
                );
                INSERT OR REPLACE INTO schema_meta (id, version) VALUES (1, 1);
                ",
            )?;
            tx.commit()?;
        }
        debug_assert!(self.schema_version()? >= LATEST_SCHEMA_VERSION);
        Ok(())
    }

    pub fn load_settings(&self) -> Result<AppSettings, StorageError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), StorageError> {
        let json = serde_json::to_string(settings)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value_json) VALUES ('app_settings', ?1)",
            params![json],
        )?;
        Ok(())
    }

    /// Encrypts and persists a secret via `SecretStore` (Windows DPAPI in production).
    /// Passing an empty string deletes the stored secret without touching other keys.
    pub fn set_secret(
        &self,
        store: &dyn SecretStore,
        key: &str,
        plaintext: &str,
    ) -> Result<(), StorageError> {
        if plaintext.is_empty() {
            self.remove_secret(key)?;
            return Ok(());
        }
        let protected = store.protect(key, plaintext)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO secrets (key, protected_value) VALUES (?1, ?2)",
            params![key, protected],
        )?;
        Ok(())
    }

    pub fn get_secret(
        &self,
        store: &dyn SecretStore,
        key: &str,
    ) -> Result<Option<String>, StorageError> {
        let stored: Option<String> = self
            .conn
            .query_row(
                "SELECT protected_value FROM secrets WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        match stored {
            Some(cipher) => Ok(Some(store.unprotect(key, &cipher)?)),
            None => Ok(None),
        }
    }

    pub fn remove_secret(&self, key: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM secrets WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn upsert_track(&self, track: &Track) -> Result<(), StorageError> {
        let json = serde_json::to_string(track)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO tracks (id, file_path, json_data, missing_on_disk) VALUES (?1, ?2, ?3, ?4)",
            params![
                track.id,
                track.file_path,
                json,
                i32::from(track.missing_on_disk)
            ],
        )?;
        Ok(())
    }

    pub fn list_tracks(&self) -> Result<Vec<Track>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json_data, missing_on_disk FROM tracks ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| {
            let json: String = r.get(0)?;
            let missing: i32 = r.get(1)?;
            Ok((json, missing != 0))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (json, missing) = row?;
            let mut track: Track = serde_json::from_str(&json)?;
            track.missing_on_disk = missing;
            out.push(track);
        }
        Ok(out)
    }

    pub fn mark_track_missing(&self, id: &str, missing: bool) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE tracks SET missing_on_disk = ?2 WHERE id = ?1",
            params![id, i32::from(missing)],
        )?;
        Ok(())
    }

    pub fn upsert_playlist(&self, playlist: &Playlist) -> Result<(), StorageError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO playlists (id, title, author, total_count) VALUES (?1, ?2, ?3, ?4)",
            params![
                playlist.id,
                playlist.title,
                playlist.author,
                playlist.total_count as i64
            ],
        )?;
        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist.id],
        )?;
        for (idx, track_id) in playlist.track_ids.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position) VALUES (?1, ?2, ?3)",
                params![playlist.id, track_id, idx as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<Playlist>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, author, total_count FROM playlists ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Playlist {
                id: r.get(0)?,
                title: r.get(1)?,
                author: r.get(2)?,
                total_count: r.get::<_, i64>(3)?.max(0) as usize,
                track_ids: Vec::new(),
            })
        })?;
        let mut playlists = Vec::new();
        for row in rows {
            playlists.push(row?);
        }
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut tstmt = self.conn.prepare(
            "SELECT playlist_id, track_id FROM playlist_tracks ORDER BY playlist_id, position ASC",
        )?;
        let trows =
            tstmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for tr in trows {
            let (pid, tid) = tr?;
            map.entry(pid).or_default().push(tid);
        }
        for pl in &mut playlists {
            if let Some(ids) = map.remove(&pl.id) {
                pl.total_count = pl.total_count.max(ids.len());
                pl.track_ids = ids;
            }
        }
        Ok(playlists)
    }

    pub fn upsert_download(&self, item: &DownloadItem) -> Result<(), StorageError> {
        let json = serde_json::to_string(item)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO downloads (id, track_id, destination_path, json_data) VALUES (?1, ?2, ?3, ?4)",
            params![item.id, item.track_id, item.destination_path, json],
        )?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadItem>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json_data FROM downloads ORDER BY rowid DESC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn delete_download_record(&self, id: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }
}
