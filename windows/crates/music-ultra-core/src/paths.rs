use directories::ProjectDirs;
use std::path::{Path, PathBuf};

/// Per-user Windows storage directories under `%LOCALAPPDATA%\MusicUltra`.
/// Never writes mutable user data alongside the executable.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub db_path: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let project = ProjectDirs::from("com", "MusicUltra", "MusicUltra");
        let base_local = project
            .as_ref()
            .map(|p| p.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("MusicUltraData"));
        let cache_dir = project
            .as_ref()
            .map(|p| p.cache_dir().to_path_buf())
            .unwrap_or_else(|| base_local.join("cache"));
        let data_dir = base_local.join("data");
        let downloads_dir = base_local.join("downloads");
        let db_path = data_dir.join("music_ultra.sqlite3");

        Self {
            data_dir,
            cache_dir,
            downloads_dir,
            db_path,
        }
    }

    pub fn from_root(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        let data_dir = root.join("data");
        Self {
            data_dir: data_dir.clone(),
            cache_dir: root.join("cache"),
            downloads_dir: root.join("downloads"),
            db_path: data_dir.join("music_ultra.sqlite3"),
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.downloads_dir)?;
        Ok(())
    }
}
