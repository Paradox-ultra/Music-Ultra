use crate::eq::ParametricEqSettings;
use crate::models::LosslessQualityPreference;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub volume: f32,
    pub quality_preference: LosslessQualityPreference,
    pub eq: ParametricEqSettings,
    pub output_device_name: Option<String>,
    pub library_folders: Vec<String>,
    pub downloads_dir_override: Option<String>,
    pub subsonic_enabled: bool,
    pub subsonic_server_url: String,
    pub subsonic_username: String,
    pub dark_theme: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 0.85,
            quality_preference: LosslessQualityPreference::Auto,
            eq: ParametricEqSettings::default(),
            output_device_name: None,
            library_folders: Vec::new(),
            downloads_dir_override: None,
            subsonic_enabled: false,
            subsonic_server_url: String::new(),
            subsonic_username: String::new(),
            dark_theme: true,
        }
    }
}
