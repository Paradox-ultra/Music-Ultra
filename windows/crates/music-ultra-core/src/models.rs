use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AudioQualityTier {
    #[default]
    Unknown,
    StandardLossy,
    HighQualityLossy,
    Lossless,
    HiResLossless,
}

impl AudioQualityTier {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::StandardLossy => "Standard (lossy)",
            Self::HighQualityLossy => "High quality (lossy)",
            Self::Lossless => "Lossless",
            Self::HiResLossless => "Hi-Res lossless",
        }
    }

    pub fn is_lossless(self) -> bool {
        matches!(self, Self::Lossless | Self::HiResLossless)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioQualityInfo {
    pub source_label: String,
    pub codec_label: Option<String>,
    pub mime_type: Option<String>,
    pub bitrate_bps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub channel_count: Option<u16>,
    pub verified_container_lossless: bool,
    pub tier: AudioQualityTier,
}

impl Default for AudioQualityInfo {
    fn default() -> Self {
        Self {
            source_label: "Unknown".to_string(),
            codec_label: None,
            mime_type: None,
            bitrate_bps: None,
            sample_rate_hz: None,
            bit_depth: None,
            channel_count: None,
            verified_container_lossless: false,
            tier: AudioQualityTier::Unknown,
        }
    }
}

impl AudioQualityInfo {
    pub fn is_hi_res_verified(&self) -> bool {
        self.tier == AudioQualityTier::HiResLossless
    }

    pub fn compact_summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(codec) = self.codec_label.as_deref().filter(|s| !s.trim().is_empty()) {
            parts.push(codec.to_string());
        }
        match (self.bit_depth, self.sample_rate_hz, self.bitrate_bps) {
            (Some(depth), Some(rate), _) => {
                parts.push(format!("{depth}-bit / {}", format_sample_rate_khz(rate)));
            }
            (None, Some(rate), _) if self.tier.is_lossless() => {
                parts.push(format_sample_rate_khz(rate));
            }
            (_, _, Some(bps)) if bps > 0 => {
                parts.push(format!("{} kbps", bps / 1000));
            }
            _ => {}
        }
        if parts.is_empty() {
            "Quality unavailable".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

pub fn format_sample_rate_khz(sample_rate_hz: u32) -> String {
    let khz = sample_rate_hz as f64 / 1000.0;
    let rounded = (khz * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < f64::EPSILON {
        format!("{} kHz", rounded as u32)
    } else {
        format!("{rounded:.1} kHz")
    }
}

pub struct AudioQualityClassifier;

impl AudioQualityClassifier {
    const LOSSLESS_TOKENS: &'static [&'static str] = &[
        "flac", "alac", "pcm", "lpcm", "wav", "aiff", "aif", "ape", "wv", "dsd", "dsf", "dff",
    ];
    const LOSSY_TOKENS: &'static [&'static str] = &[
        "opus", "vorbis", "aac", "mp4a", "mp3", "mpeg", "ac3", "eac3", "ec-3", "wma",
    ];

    /// Truthful audio quality classifier mirroring Music Ultra's Android/KMP contract.
    /// Never promotes lossy codecs to lossless or Hi-Res. Unknown values stay Unknown.
    #[allow(clippy::too_many_arguments)]
    pub fn classify(
        source_label: impl Into<String>,
        mime_type: Option<&str>,
        codecs: Option<&str>,
        bitrate_bps: Option<u32>,
        sample_rate_hz: Option<u32>,
        bit_depth: Option<u16>,
        channel_count: Option<u16>,
        verified_container_lossless: bool,
    ) -> AudioQualityInfo {
        let norm = codecs
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| mime_type.map(str::trim).filter(|s| !s.is_empty()))
            .map(str::to_lowercase);

        let has_lossy = norm
            .as_deref()
            .is_some_and(|s| Self::LOSSY_TOKENS.iter().any(|t| s.contains(t)));
        let has_lossless = norm
            .as_deref()
            .is_some_and(|s| Self::LOSSLESS_TOKENS.iter().any(|t| s.contains(t)));

        let is_lossless = !has_lossy && (verified_container_lossless || has_lossless);
        let is_hi_res = is_lossless
            && (bit_depth.is_some_and(|d| d > 16) || sample_rate_hz.is_some_and(|r| r > 48_000));

        let tier = if is_hi_res {
            AudioQualityTier::HiResLossless
        } else if is_lossless {
            AudioQualityTier::Lossless
        } else if bitrate_bps.is_some_and(|b| b >= 192_000) {
            AudioQualityTier::HighQualityLossy
        } else if bitrate_bps.is_some_and(|b| b > 0) || has_lossy {
            AudioQualityTier::StandardLossy
        } else {
            AudioQualityTier::Unknown
        };

        AudioQualityInfo {
            source_label: source_label.into(),
            codec_label: Self::friendly_codec_name(mime_type, codecs),
            mime_type: mime_type
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            bitrate_bps: bitrate_bps.filter(|&b| b > 0),
            sample_rate_hz: sample_rate_hz.filter(|&r| r > 0),
            bit_depth: bit_depth.filter(|&d| d > 0),
            channel_count: channel_count.filter(|&c| c > 0),
            verified_container_lossless: is_lossless,
            tier,
        }
    }

    pub fn friendly_codec_name(mime_type: Option<&str>, codecs: Option<&str>) -> Option<String> {
        let combined =
            format!("{} {}", codecs.unwrap_or(""), mime_type.unwrap_or("")).to_lowercase();
        if combined.contains("opus") {
            Some("Opus".to_string())
        } else if combined.contains("alac") {
            Some("ALAC".to_string())
        } else if combined.contains("flac") {
            Some("FLAC".to_string())
        } else if combined.contains("mp4a") || combined.contains("aac") {
            Some("AAC".to_string())
        } else if combined.contains("vorbis") {
            Some("Vorbis".to_string())
        } else if combined.contains("wav") || combined.contains("x-wav") || combined.contains("pcm")
        {
            Some("WAV / PCM".to_string())
        } else if combined.contains("aiff") || combined.contains("x-aiff") {
            Some("AIFF".to_string())
        } else if combined.contains("mpeg") || combined.contains("mp3") {
            Some("MP3".to_string())
        } else if let Some(c) = codecs.map(str::trim).filter(|s| !s.is_empty()) {
            Some(c.split('.').next().unwrap_or(c).to_uppercase())
        } else if let Some(m) = mime_type.map(str::trim).filter(|s| !s.is_empty()) {
            let after_slash = m.split('/').nth(1).unwrap_or(m);
            Some(
                after_slash
                    .split(';')
                    .next()
                    .unwrap_or(after_slash)
                    .to_uppercase(),
            )
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackSource {
    LocalFile,
    Downloaded,
    Subsonic {
        song_id: String,
    },
    InternetArchive {
        identifier: String,
        file_name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u64>,
    pub file_path: Option<String>,
    pub stream_url: Option<String>,
    pub source: TrackSource,
    pub quality: AudioQualityInfo,
    pub license_url: Option<String>,
    pub missing_on_disk: bool,
}

impl Track {
    pub fn display_duration(&self) -> String {
        match self.duration_secs {
            Some(secs) => format_duration(secs),
            None => "--:--".to_string(),
        }
    }
}

pub fn format_duration(secs: u64) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    if mins >= 60 {
        format!("{}:{:02}:{:02}", mins / 60, mins % 60, rem)
    } else {
        format!("{mins}:{rem:02}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub total_count: usize,
    pub track_ids: Vec<String>,
}

/// Deterministic, display-only sorting for downloaded playlists:
/// 1. Playlists with >= 1 downloaded song always appear above playlists with 0.
/// 2. Among downloaded playlists, sort by `downloaded_count` descending.
/// 3. Tie-breaker: `total_count` descending.
/// 4. Zero-download playlists appear at the bottom, sorted by `total_count` descending.
/// 5. Equal ranking values preserve original relative order (stable sort).
pub struct DownloadsPlaylistSorter;

impl DownloadsPlaylistSorter {
    pub fn downloaded_count_for(
        playlist: &Playlist,
        downloaded_by_collection: &HashMap<String, Vec<String>>,
    ) -> usize {
        let normalized = playlist.id.strip_prefix("VL").unwrap_or(&playlist.id);
        let candidates = [
            format!("playlist:{}", playlist.id),
            format!("playlist:{normalized}"),
            playlist.id.clone(),
            normalized.to_string(),
        ];
        for key in &candidates {
            if let Some(ids) = downloaded_by_collection.get(key) {
                let unique: HashSet<&str> = ids
                    .iter()
                    .map(String::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                return unique.len();
            }
        }
        0
    }

    pub fn sort_playlists(
        playlists: &[Playlist],
        downloaded_by_collection: &HashMap<String, Vec<String>>,
    ) -> Vec<(Playlist, usize)> {
        let mut ranked: Vec<(usize, Playlist, usize)> = playlists
            .iter()
            .cloned()
            .enumerate()
            .map(|(idx, pl)| {
                let dl = Self::downloaded_count_for(&pl, downloaded_by_collection);
                (idx, pl, dl)
            })
            .collect();

        ranked.sort_by(|(idx_a, pl_a, dl_a), (idx_b, pl_b, dl_b)| {
            let group_a = u8::from(*dl_a == 0);
            let group_b = u8::from(*dl_b == 0);
            group_a
                .cmp(&group_b)
                .then_with(|| dl_b.cmp(dl_a))
                .then_with(|| pl_b.total_count.cmp(&pl_a.total_count))
                .then_with(|| idx_a.cmp(idx_b))
        });

        ranked.into_iter().map(|(_, pl, dl)| (pl, dl)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LosslessQualityPreference {
    #[default]
    Auto,
    HiResPreferred,
    CdLossless,
    HighQualityStreaming,
    DataSaver,
}

impl LosslessQualityPreference {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::HiResPreferred => "Hi-Res Preferred",
            Self::CdLossless => "CD Lossless",
            Self::HighQualityStreaming => "High Quality Streaming",
            Self::DataSaver => "Data Saver",
        }
    }

    pub fn should_query_lossless_provider(self) -> bool {
        !matches!(self, Self::DataSaver)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading {
        bytes_done: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        file_path: String,
    },
    Failed {
        reason: String,
    },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadItem {
    pub id: String,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub url: String,
    pub destination_path: String,
    pub status: DownloadStatus,
}

impl DownloadItem {
    pub fn progress_fraction(&self) -> Option<f32> {
        match &self.status {
            DownloadStatus::Downloading {
                bytes_done,
                total_bytes: Some(total),
            } if *total > 0 => Some((*bytes_done as f32 / *total as f32).clamp(0.0, 1.0)),
            DownloadStatus::Completed { .. } => Some(1.0),
            _ => None,
        }
    }
}
