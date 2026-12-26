use crate::models::{AudioQualityClassifier, Track, TrackSource};
use crate::security::{redact_url, validate_https_url, validate_redirect_target, SecurityError};
use md5::{Digest, Md5};
use rand::distributions::Alphanumeric;
use rand::Rng;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::time::Duration;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Provider not configured")]
    NotConfigured,
    #[error("Security error: {0}")]
    Security(#[from] SecurityError),
    #[error("Authentication failed")]
    Unauthorized,
    #[error("Endpoint not found")]
    NotFound,
    #[error("Server unavailable (HTTP {0})")]
    HttpStatus(u16),
    #[error("Network error: {0}")]
    Network(String),
    #[error("Invalid server response: {0}")]
    Malformed(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SubsonicConfig {
    pub server_url: String,
    pub username: String,
    pub password: String,
    pub client_name: String,
    pub api_version: String,
}

impl SubsonicConfig {
    pub fn new(
        server_url: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Self {
            server_url: server_url.into(),
            username: username.into(),
            password: password.into(),
            client_name: "MusicUltraWindows".to_string(),
            api_version: "1.16.1".to_string(),
        }
    }
}

/// Redacts password and URL query secrets from debug output and logs.
impl fmt::Debug for SubsonicConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubsonicConfig")
            .field("server_url", &redact_url(&self.server_url))
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("client_name", &self.client_name)
            .field("api_version", &self.api_version)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubsonicPingResult {
    pub api_version: String,
    pub server_type: Option<String>,
    pub server_version: Option<String>,
    pub open_subsonic: bool,
}

pub fn subsonic_salt(len: usize) -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(len.max(6))
        .map(char::from)
        .collect::<String>()
        .to_lowercase()
}

pub fn subsonic_auth_token(password: &str, salt: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn build_subsonic_url(
    config: &SubsonicConfig,
    endpoint: &str,
    extra_params: &[(&str, &str)],
    salt: &str,
) -> Result<String, ProviderError> {
    let mut base = validate_https_url(config.server_url.trim().trim_end_matches('/'))?;
    let path = format!("{}/rest/{endpoint}", base.path().trim_end_matches('/'));
    base.set_path(&path);
    let token = subsonic_auth_token(&config.password, salt);
    {
        let mut pairs = base.query_pairs_mut();
        pairs.append_pair("u", config.username.trim());
        pairs.append_pair("t", &token);
        pairs.append_pair("s", salt);
        pairs.append_pair("v", &config.api_version);
        pairs.append_pair("c", &config.client_name);
        pairs.append_pair("f", "json");
        for (k, v) in extra_params {
            pairs.append_pair(k, v);
        }
    }
    Ok(base.to_string())
}

pub struct SubsonicClient {
    http: Client,
}

impl SubsonicClient {
    pub fn new() -> Result<Self, ProviderError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .redirect(Policy::none())
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self { http })
    }

    fn get_json(&self, url: &str) -> Result<serde_json::Value, ProviderError> {
        validate_https_url(url)?;
        let resp = self
            .http
            .get(url)
            .send()
            .map_err(|e| ProviderError::Network(redact_url(&e.to_string())))?;

        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok());
            // Validate strictly and still reject redirect on authenticated calls.
            let _ = validate_redirect_target(url, loc)?;
            return Err(ProviderError::Security(SecurityError::RedirectRejected(
                "Redirects are disabled for authenticated Subsonic requests".to_string(),
            )));
        }
        if status == 401 || status == 403 {
            return Err(ProviderError::Unauthorized);
        }
        if status == 404 {
            return Err(ProviderError::NotFound);
        }
        if !resp.status().is_success() {
            return Err(ProviderError::HttpStatus(status));
        }

        let body: serde_json::Value = resp
            .json()
            .map_err(|e| ProviderError::Malformed(e.to_string()))?;
        let sr = body
            .get("subsonic-response")
            .ok_or_else(|| ProviderError::Malformed("Missing subsonic-response".to_string()))?;
        if sr.get("status").and_then(|v| v.as_str()) == Some("failed") {
            let code = sr
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if code == 40 || code == 41 {
                return Err(ProviderError::Unauthorized);
            }
            let msg = sr
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Server returned failure");
            return Err(ProviderError::Malformed(msg.to_string()));
        }
        Ok(sr.clone())
    }

    pub fn ping(&self, config: &SubsonicConfig) -> Result<SubsonicPingResult, ProviderError> {
        if config.server_url.trim().is_empty() || config.username.trim().is_empty() {
            return Err(ProviderError::NotConfigured);
        }
        let salt = subsonic_salt(12);
        let url = build_subsonic_url(config, "ping.view", &[], &salt)?;
        let sr = self.get_json(&url)?;
        Ok(SubsonicPingResult {
            api_version: sr
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            server_type: sr.get("type").and_then(|v| v.as_str()).map(str::to_string),
            server_version: sr
                .get("serverVersion")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            open_subsonic: sr
                .get("openSubsonic")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }

    pub fn search(
        &self,
        config: &SubsonicConfig,
        query: &str,
    ) -> Result<Vec<Track>, ProviderError> {
        if config.server_url.trim().is_empty() || config.username.trim().is_empty() {
            return Err(ProviderError::NotConfigured);
        }
        let salt = subsonic_salt(12);
        let url = build_subsonic_url(
            config,
            "search3.view",
            &[("query", query), ("songCount", "25")],
            &salt,
        )?;
        let sr = self.get_json(&url)?;
        let songs = sr
            .get("searchResult3")
            .and_then(|s| s.get("song"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut tracks = Vec::new();
        for s in songs {
            let Some(id) = s.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let title = s
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(id)
                .to_string();
            let artist = s
                .get("artist")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown Artist")
                .to_string();
            let album = s.get("album").and_then(|v| v.as_str()).map(str::to_string);
            let duration_secs = s.get("duration").and_then(|v| v.as_u64());
            let suffix = s.get("suffix").and_then(|v| v.as_str());
            let content_type = s.get("contentType").and_then(|v| v.as_str());
            let bitrate_bps = s
                .get("bitRate")
                .and_then(|v| v.as_u64())
                .map(|kbps| (kbps * 1000) as u32);
            let sample_rate_hz = s
                .get("samplingRate")
                .and_then(|v| v.as_u64())
                .map(|r| r as u32);
            let bit_depth = s.get("bitDepth").and_then(|v| v.as_u64()).map(|b| b as u16);
            let channels = s
                .get("channelCount")
                .and_then(|v| v.as_u64())
                .map(|c| c as u16);
            let verified_lossless = suffix.is_some_and(|x| {
                matches!(
                    x.to_ascii_lowercase().as_str(),
                    "flac" | "alac" | "wav" | "aiff"
                )
            });
            let stream_salt = subsonic_salt(12);
            let stream_url = build_subsonic_url(
                config,
                "stream.view",
                &[("id", id), ("format", "raw")],
                &stream_salt,
            )
            .ok();

            tracks.push(Track {
                id: format!("subsonic:{id}"),
                title,
                artist,
                album,
                duration_secs,
                file_path: None,
                stream_url,
                source: TrackSource::Subsonic {
                    song_id: id.to_string(),
                },
                quality: AudioQualityClassifier::classify(
                    "Subsonic / Navidrome",
                    content_type,
                    suffix,
                    bitrate_bps,
                    sample_rate_hz,
                    bit_depth,
                    channels,
                    verified_lossless,
                ),
                license_url: None,
                missing_on_disk: false,
            });
        }
        Ok(tracks)
    }
}

/// Official public zero-key HTTPS client for Internet Archive audio/FLAC metadata.
pub struct InternetArchiveClient {
    http: Client,
}

impl InternetArchiveClient {
    pub fn new() -> Result<Self, ProviderError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| ProviderError::Network(e.to_string()))?;
        Ok(Self { http })
    }

    pub fn build_search_url(query: &str, rows: usize) -> String {
        let safe_rows = rows.clamp(1, 25);
        let lucene = format!("mediatype:audio AND format:FLAC AND ({})", query.trim());
        let mut url =
            Url::parse("https://archive.org/advancedsearch.php").expect("valid constant URL");
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", &lucene);
            pairs.append_pair("fl[]", "identifier");
            pairs.append_pair("fl[]", "title");
            pairs.append_pair("fl[]", "creator");
            pairs.append_pair("rows", &safe_rows.to_string());
            pairs.append_pair("output", "json");
        }
        url.to_string()
    }

    pub fn search_flac(&self, query: &str, max_items: usize) -> Result<Vec<Track>, ProviderError> {
        let url = Self::build_search_url(query, max_items);
        let resp: serde_json::Value = self
            .http
            .get(&url)
            .send()
            .map_err(|e| ProviderError::Network(e.to_string()))?
            .json()
            .map_err(|e| ProviderError::Malformed(e.to_string()))?;

        let docs = resp
            .get("response")
            .and_then(|r| r.get("docs"))
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();

        let mut results = Vec::new();
        for doc in docs.into_iter().take(5) {
            let Some(id) = doc.get("identifier").and_then(|v| v.as_str()) else {
                continue;
            };
            let creator = doc
                .get("creator")
                .and_then(|v| v.as_str())
                .unwrap_or("Internet Archive")
                .to_string();
            let meta_url = format!("https://archive.org/metadata/{id}");
            let Ok(meta_resp) = self.http.get(&meta_url).send() else {
                continue;
            };
            let Ok(meta_json) = meta_resp.json::<serde_json::Value>() else {
                continue;
            };
            let Some(server) = meta_json.get("server").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(dir) = meta_json
                .get("dir")
                .and_then(|v| v.as_str())
                .filter(|d| d.starts_with('/'))
            else {
                continue;
            };
            let license_url = meta_json
                .get("metadata")
                .and_then(|m| m.get("licenseurl"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let files = meta_json
                .get("files")
                .and_then(|f| f.as_array())
                .cloned()
                .unwrap_or_default();

            for file in files
                .into_iter()
                .filter(|f| {
                    f.get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".flac"))
                })
                .take(5)
            {
                let Some(name) = file.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let title = file
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| name.rsplit_once('.').map(|(a, _)| a).unwrap_or(name))
                    .to_string();
                let mut dl_url = format!("https://{server}{dir}/{name}");
                if let Ok(parsed) = Url::parse(&dl_url) {
                    dl_url = parsed.to_string();
                }
                results.push(Track {
                    id: format!("archive:{id}:{name}"),
                    title,
                    artist: creator.clone(),
                    album: doc
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    duration_secs: None,
                    file_path: None,
                    stream_url: Some(dl_url),
                    source: TrackSource::InternetArchive {
                        identifier: id.to_string(),
                        file_name: name.to_string(),
                    },
                    quality: AudioQualityClassifier::classify(
                        "Internet Archive",
                        Some("audio/flac"),
                        Some("flac"),
                        None,
                        None,
                        None,
                        None,
                        true,
                    ),
                    license_url: license_url.clone(),
                    missing_on_disk: false,
                });
            }
        }
        Ok(results)
    }
}

/// Strict version-preserving track matcher ported from Music Ultra KMP.
pub struct LosslessTrackMatcher;

impl LosslessTrackMatcher {
    const MAX_DURATION_DIFF_SECS: i64 = 8;
    const VERSION_TAGS: &'static [&'static str] = &[
        "live",
        "remix",
        "remaster",
        "remastered",
        "acoustic",
        "instrumental",
        "karaoke",
        "cover",
        "slowed",
        "reverb",
        "sped",
        "nightcore",
        "radio",
        "demo",
        "unplugged",
    ];

    pub fn select_best_match<'a>(
        query_title: &str,
        query_artist: &str,
        query_duration_secs: Option<u64>,
        candidates: &'a [Track],
    ) -> Option<&'a Track> {
        let norm_q_title = normalize(query_title);
        let norm_q_artist = normalize(query_artist);
        if norm_q_title.is_empty() || norm_q_artist.is_empty() {
            return None;
        }
        let q_tags = version_tags(query_title);
        let q_artist_tokens: HashSet<&str> = norm_q_artist
            .split_whitespace()
            .filter(|t| t.len() >= 2)
            .collect();

        candidates
            .iter()
            .filter_map(|cand| {
                let score = score_candidate(
                    &norm_q_title,
                    &q_artist_tokens,
                    &q_tags,
                    query_duration_secs,
                    cand,
                )?;
                (score >= 80).then_some((cand, score))
            })
            .max_by_key(|(_, s)| *s)
            .map(|(c, _)| c)
    }
}

fn score_candidate(
    norm_q_title: &str,
    q_artist_tokens: &HashSet<&str>,
    q_tags: &HashSet<&str>,
    q_dur: Option<u64>,
    cand: &Track,
) -> Option<i32> {
    if let (Some(qd), Some(cd)) = (q_dur, cand.duration_secs) {
        if qd > 0
            && cd > 0
            && (qd as i64 - cd as i64).abs() > LosslessTrackMatcher::MAX_DURATION_DIFF_SECS
        {
            return None;
        }
    }
    if version_tags(&cand.title) != *q_tags {
        return None;
    }
    let norm_c_title = normalize(&cand.title);
    let title_score = if norm_c_title == norm_q_title {
        60
    } else if norm_c_title.starts_with(norm_q_title) || norm_q_title.starts_with(&norm_c_title) {
        45
    } else {
        return None;
    };
    let norm_c_artist = normalize(&cand.artist);
    let c_tokens: HashSet<&str> = norm_c_artist
        .split_whitespace()
        .filter(|t| t.len() >= 2)
        .collect();
    let matches = q_artist_tokens
        .iter()
        .filter(|t| c_tokens.contains(*t))
        .count();
    if matches == 0 {
        return None;
    }
    let artist_score = ((matches as f32 / q_artist_tokens.len().max(1) as f32) * 40.0) as i32;
    Some(title_score + artist_score)
}

fn normalize(raw: &str) -> String {
    let cleaned: String = raw
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn version_tags(raw: &str) -> HashSet<&'static str> {
    let norm = normalize(raw);
    let words: HashSet<&str> = norm.split_whitespace().collect();
    LosslessTrackMatcher::VERSION_TAGS
        .iter()
        .copied()
        .filter(|t| words.contains(*t))
        .collect()
}
