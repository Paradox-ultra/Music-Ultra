use crate::models::{AudioQualityClassifier, Track, TrackSource};
use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::{
    CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_PCM_F32LE,
    CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S24LE, CODEC_TYPE_PCM_S32LE, CODEC_TYPE_VORBIS,
};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;
use walkdir::WalkDir;

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "flac", "wav", "mp3", "m4a", "aac", "alac", "ogg", "aiff", "aif",
];

pub fn is_supported_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| SUPPORTED_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Recursively scans ONLY the explicitly user-selected folders. Never scans the whole drive.
pub fn scan_folders(folders: &[String]) -> Vec<Track> {
    let mut tracks = Vec::new();
    for folder in folders {
        let root = Path::new(folder);
        if !root.exists() || !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.is_file() && is_supported_audio_file(path) {
                if let Some(track) = probe_local_track(path, TrackSource::LocalFile) {
                    tracks.push(track);
                }
            }
        }
    }
    tracks.sort_by(|a, b| a.artist.cmp(&b.artist).then_with(|| a.title.cmp(&b.title)));
    tracks
}

/// Probes real container headers & tags via Symphonia.
/// Unknown sample rate / bit depth / bitrate remain `None` (never fabricated).
pub fn probe_local_track(path: &Path, source: TrackSource) -> Option<Track> {
    let file_name_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Title")
        .to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut title = file_name_stem;
    let mut artist = "Unknown Artist".to_string();
    let mut album: Option<String> = None;
    let mut duration_secs: Option<u64> = None;
    let mut sample_rate_hz: Option<u32> = None;
    let mut bit_depth: Option<u16> = None;
    let mut channels: Option<u16> = None;
    let mut codec_str: Option<&'static str> = None;
    let mut verified_lossless = false;

    if let Ok(file) = File::open(path) {
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(&ext);
        }
        if let Ok(mut probed) = symphonia::default::get_probe().format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        ) {
            // Read tags from container or probe metadata
            let mut apply_meta = |meta: &symphonia::core::meta::MetadataRevision| {
                for tag in meta.tags() {
                    let val = tag.value.to_string();
                    if val.trim().is_empty() {
                        continue;
                    }
                    match tag.std_key {
                        Some(StandardTagKey::TrackTitle) => title = val.trim().to_string(),
                        Some(StandardTagKey::Artist) | Some(StandardTagKey::AlbumArtist) => {
                            if artist == "Unknown Artist"
                                || tag.std_key == Some(StandardTagKey::Artist)
                            {
                                artist = val.trim().to_string();
                            }
                        }
                        Some(StandardTagKey::Album) => album = Some(val.trim().to_string()),
                        _ => {}
                    }
                }
            };
            if let Some(meta) = probed.format.metadata().current() {
                apply_meta(meta);
            } else if let Some(extra) = probed.metadata.get() {
                if let Some(meta) = extra.current() {
                    apply_meta(meta);
                }
            }

            if let Some(track) = probed.format.default_track() {
                let p = &track.codec_params;
                sample_rate_hz = p.sample_rate;
                bit_depth = p.bits_per_sample.map(|b| b as u16);
                channels = p.channels.map(|c| c.count() as u16);
                if let (Some(n_frames), Some(rate)) = (p.n_frames, p.sample_rate) {
                    if rate > 0 {
                        duration_secs = Some(n_frames / u64::from(rate));
                    }
                }
                match p.codec {
                    CODEC_TYPE_FLAC => {
                        codec_str = Some("flac");
                        verified_lossless = true;
                    }
                    CODEC_TYPE_ALAC => {
                        codec_str = Some("alac");
                        verified_lossless = true;
                    }
                    CODEC_TYPE_PCM_S16LE | CODEC_TYPE_PCM_S24LE | CODEC_TYPE_PCM_S32LE
                    | CODEC_TYPE_PCM_F32LE => {
                        codec_str = Some("pcm");
                        verified_lossless = true;
                    }
                    CODEC_TYPE_MP3 => codec_str = Some("mp3"),
                    CODEC_TYPE_AAC => codec_str = Some("aac"),
                    CODEC_TYPE_VORBIS => codec_str = Some("vorbis"),
                    _ => {}
                }
            }
        }
    }

    let path_str = path.to_string_lossy().to_string();
    let quality = AudioQualityClassifier::classify(
        match source {
            TrackSource::Downloaded => "Downloaded file",
            _ => "Local file",
        },
        None,
        codec_str.or(Some(ext.as_str())),
        None,
        sample_rate_hz,
        bit_depth,
        channels,
        verified_lossless,
    );

    Some(Track {
        id: format!("local:{path_str}"),
        title,
        artist,
        album,
        duration_secs,
        file_path: Some(path_str),
        stream_url: None,
        source,
        quality,
        license_url: None,
        missing_on_disk: false,
    })
}
