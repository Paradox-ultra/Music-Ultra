pub mod downloads;
pub mod eq;
pub mod library;
pub mod models;
pub mod paths;
pub mod providers;
pub mod security;
pub mod settings;
pub mod storage;

pub use eq::{EqBand, FilterType, ParametricEqProcessor, ParametricEqSettings};
pub use models::{
    format_duration, format_sample_rate_khz, AudioQualityClassifier, AudioQualityInfo,
    AudioQualityTier, DownloadItem, DownloadStatus, DownloadsPlaylistSorter,
    LosslessQualityPreference, Playlist, RepeatMode, Track, TrackSource,
};
pub use paths::AppPaths;
pub use providers::{
    build_subsonic_url, subsonic_auth_token, subsonic_salt, InternetArchiveClient,
    LosslessTrackMatcher, ProviderError, SubsonicClient, SubsonicConfig, SubsonicPingResult,
};
pub use security::{
    default_secret_store, redact_url, sanitize_filename, validate_https_url,
    validate_redirect_target, MemorySecretStore, SecretStore, SecurityError, DPAPI_PREFIX,
};
pub use settings::AppSettings;
pub use storage::{Database, StorageError, SUBSONIC_SECRET_KEY};
