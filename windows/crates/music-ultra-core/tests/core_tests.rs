use music_ultra_core::downloads::{build_destination_path, download_file_atomic};
use music_ultra_core::eq::ParametricEqProcessor;
use music_ultra_core::library::scan_folders;
use music_ultra_core::models::{
    AudioQualityClassifier, AudioQualityTier, DownloadItem, DownloadStatus,
    DownloadsPlaylistSorter, Playlist, Track, TrackSource,
};
use music_ultra_core::providers::{
    build_subsonic_url, subsonic_auth_token, InternetArchiveClient, LosslessTrackMatcher,
    SubsonicConfig,
};
use music_ultra_core::security::{
    default_secret_store, redact_url, sanitize_filename, validate_https_url,
    validate_redirect_target, MemorySecretStore,
};
use music_ultra_core::storage::{Database, SUBSONIC_SECRET_KEY};
use music_ultra_core::{AppSettings, ParametricEqSettings};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn audio_quality_classifier_is_truthful() {
    let yt_lossy = AudioQualityClassifier::classify(
        "YouTube Music",
        Some("audio/mp4; codecs=\"mp4a.40.2\""),
        Some("mp4a.40.2"),
        Some(256_000),
        Some(48_000),
        None,
        Some(2),
        false,
    );
    assert_eq!(yt_lossy.tier, AudioQualityTier::HighQualityLossy);
    assert!(!yt_lossy.is_hi_res_verified());

    let cd_flac = AudioQualityClassifier::classify(
        "Local file",
        Some("audio/flac"),
        Some("flac"),
        None,
        Some(44_100),
        Some(16),
        Some(2),
        true,
    );
    assert_eq!(cd_flac.tier, AudioQualityTier::Lossless);
    assert!(!cd_flac.is_hi_res_verified());

    let hi_res = AudioQualityClassifier::classify(
        "Subsonic / Navidrome",
        Some("audio/flac"),
        Some("flac"),
        None,
        Some(96_000),
        Some(24),
        Some(2),
        true,
    );
    assert_eq!(hi_res.tier, AudioQualityTier::HiResLossless);
    assert!(hi_res.is_hi_res_verified());
}

#[test]
fn downloads_playlist_sorter_ranks_downloaded_and_larger_first() {
    let playlists = vec![
        Playlist {
            id: "zero_small".into(),
            title: "Zero Small".into(),
            author: None,
            total_count: 10,
            track_ids: vec![],
        },
        Playlist {
            id: "dl_3_of_20".into(),
            title: "DL 3".into(),
            author: None,
            total_count: 20,
            track_ids: vec![],
        },
        Playlist {
            id: "zero_large".into(),
            title: "Zero Large".into(),
            author: None,
            total_count: 100,
            track_ids: vec![],
        },
        Playlist {
            id: "dl_3_of_50".into(),
            title: "DL 3 Larger".into(),
            author: None,
            total_count: 50,
            track_ids: vec![],
        },
        Playlist {
            id: "dl_10".into(),
            title: "DL 10".into(),
            author: None,
            total_count: 12,
            track_ids: vec![],
        },
    ];
    let mut downloaded = HashMap::new();
    downloaded.insert(
        "playlist:dl_10".into(),
        (0..10).map(|i| format!("s{i}")).collect(),
    );
    downloaded.insert(
        "playlist:dl_3_of_20".into(),
        vec!["a".into(), "b".into(), "c".into()],
    );
    downloaded.insert(
        "playlist:dl_3_of_50".into(),
        vec!["x".into(), "y".into(), "z".into()],
    );

    let sorted = DownloadsPlaylistSorter::sort_playlists(&playlists, &downloaded);
    let ids: Vec<&str> = sorted.iter().map(|(p, _)| p.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "dl_10",
            "dl_3_of_50",
            "dl_3_of_20",
            "zero_large",
            "zero_small"
        ]
    );
}

#[test]
fn url_and_redirect_security_block_downgrades_and_cross_origin() {
    assert!(validate_https_url("https://music.example.org").is_ok());
    assert!(validate_https_url("http://music.example.org").is_err());
    assert!(validate_https_url("https://user:pass@music.example.org").is_err());

    let orig = "https://music.example.org/rest/ping.view?u=alice&t=abc&s=xyz";
    assert!(
        validate_redirect_target(orig, Some("https://music.example.org/rest/ping.view")).is_ok()
    );
    assert!(
        validate_redirect_target(orig, Some("http://music.example.org/rest/ping.view")).is_err()
    );
    assert!(
        validate_redirect_target(orig, Some("https://evil.example.net/rest/ping.view")).is_err()
    );
    assert!(
        validate_redirect_target(orig, Some("https://music.example.org:8443/rest/ping.view"))
            .is_err()
    );
    assert!(validate_redirect_target(orig, None).is_err());

    let redacted = redact_url(orig);
    assert!(!redacted.contains("t=abc"));
    assert!(!redacted.contains("s=xyz"));
}

#[test]
fn subsonic_config_debug_redacts_password_and_uses_token_auth() {
    let cfg = SubsonicConfig::new("https://music.example.org?secret=1", "alice", "my-pass-999");
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("my-pass-999"));
    assert!(!dbg.contains("secret=1"));
    assert!(dbg.contains("[REDACTED]"));

    let url = build_subsonic_url(&cfg, "ping.view", &[], "saltsalt").unwrap();
    assert!(!url.contains("my-pass-999"));
    assert!(url.contains(&subsonic_auth_token("my-pass-999", "saltsalt")));
}

#[test]
fn internet_archive_search_url_requests_flac_over_https() {
    let url = InternetArchiveClient::build_search_url("classical piano", 50);
    assert!(url.starts_with("https://archive.org/advancedsearch.php"));
    assert!(url.contains("FLAC"));
    assert!(url.contains("rows=25"));
}

#[test]
fn track_matcher_rejects_wrong_version_tags() {
    let studio = Track {
        id: "1".into(),
        title: "Aurora".into(),
        artist: "Blue Horizon".into(),
        album: None,
        duration_secs: Some(210),
        file_path: None,
        stream_url: None,
        source: TrackSource::LocalFile,
        quality: Default::default(),
        license_url: None,
        missing_on_disk: false,
    };
    let live = Track {
        id: "2".into(),
        title: "Aurora (Live)".into(),
        ..studio.clone()
    };
    assert_eq!(
        LosslessTrackMatcher::select_best_match(
            "Aurora",
            "Blue Horizon",
            Some(210),
            std::slice::from_ref(&live)
        )
        .map(|t| t.id.as_str()),
        None
    );
    assert_eq!(
        LosslessTrackMatcher::select_best_match(
            "Aurora",
            "Blue Horizon",
            Some(210),
            &[live, studio]
        )
        .map(|t| t.id.as_str()),
        Some("1")
    );
}

#[test]
fn eq_processor_handles_bypass_nan_and_clipping() {
    let mut settings = ParametricEqSettings::default();
    let mut eq = ParametricEqProcessor::new(48_000.0, &settings);
    let (mut l, mut r) = (0.4, -0.4);
    eq.process_stereo_frame(&mut l, &mut r);
    assert_eq!((l, r), (0.4, -0.4));

    settings.enabled = true;
    settings.preamp_db = 12.0;
    settings.bands[0].gain_db = 12.0;
    eq.update_settings(&settings);

    let (mut nl, mut nr) = (f32::NAN, f32::INFINITY);
    eq.process_stereo_frame(&mut nl, &mut nr);
    assert_eq!((nl, nr), (0.0, 0.0));

    let (mut cl, mut cr) = (0.95, -0.95);
    eq.process_stereo_frame(&mut cl, &mut cr);
    assert!((-1.0..=1.0).contains(&cl));
    assert!((-1.0..=1.0).contains(&cr));
}

#[test]
fn sqlite_migrations_secrets_and_playlists_round_trip() {
    let db = Database::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), 1);

    let settings = AppSettings {
        subsonic_username: "alice".into(),
        ..Default::default()
    };
    db.save_settings(&settings).unwrap();
    assert_eq!(db.load_settings().unwrap().subsonic_username, "alice");

    let mem_store = MemorySecretStore::new();
    db.set_secret(&mem_store, SUBSONIC_SECRET_KEY, "secret-xyz")
        .unwrap();
    assert_eq!(
        db.get_secret(&mem_store, SUBSONIC_SECRET_KEY)
            .unwrap()
            .as_deref(),
        Some("secret-xyz")
    );
    db.set_secret(&mem_store, SUBSONIC_SECRET_KEY, "").unwrap();
    assert_eq!(
        db.get_secret(&mem_store, SUBSONIC_SECRET_KEY).unwrap(),
        None
    );

    #[cfg(windows)]
    {
        let dpapi = default_secret_store();
        db.set_secret(dpapi.as_ref(), SUBSONIC_SECRET_KEY, "win-dpapi-roundtrip")
            .unwrap();
        assert_eq!(
            db.get_secret(dpapi.as_ref(), SUBSONIC_SECRET_KEY)
                .unwrap()
                .as_deref(),
            Some("win-dpapi-roundtrip")
        );
    }

    let pl = Playlist {
        id: "pl1".into(),
        title: "Favorites".into(),
        author: Some("Local".into()),
        total_count: 2,
        track_ids: vec!["t1".into(), "t2".into()],
    };
    db.upsert_playlist(&pl).unwrap();
    let list = db.list_playlists().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].track_ids, vec!["t1", "t2"]);
}

#[test]
fn local_scanner_probes_real_wav_header() {
    let dir = tempdir().unwrap();
    let wav_path = dir.path().join("Test Tone.wav");
    write_pcm16_wav(&wav_path, 44_100, 2, 4_410);

    let tracks = scan_folders(&[dir.path().to_string_lossy().to_string()]);
    assert_eq!(tracks.len(), 1);
    let t = &tracks[0];
    assert_eq!(t.quality.tier, AudioQualityTier::Lossless);
    assert_eq!(t.quality.sample_rate_hz, Some(44_100));
    assert_eq!(t.quality.bit_depth, Some(16));
    assert_eq!(t.quality.channel_count, Some(2));
}

#[test]
fn sanitize_filename_blocks_path_traversal() {
    assert!(!sanitize_filename("../../evil:file?.flac").contains('/'));
    assert!(!sanitize_filename("../../evil:file?.flac").contains('\\'));
    assert!(!sanitize_filename("../../evil:file?.flac").contains(':'));
    let dest = build_destination_path(Path::new("C:\\Music"), "A/B", "Song*1", "flac");
    assert!(dest
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with(".flac"));
}

#[test]
fn download_rejects_plaintext_http_url() {
    let dir = tempdir().unwrap();
    let mut item = DownloadItem {
        id: "d1".into(),
        track_id: "t1".into(),
        title: "Test".into(),
        artist: "Artist".into(),
        url: "http://example.org/file.flac".into(),
        destination_path: dir.path().join("file.flac").to_string_lossy().to_string(),
        status: DownloadStatus::Queued,
    };
    let err = download_file_atomic(&mut item, true, |_, _| {}).unwrap_err();
    assert!(err.to_lowercase().contains("https"));
}

fn write_pcm16_wav(path: &Path, sample_rate: u32, channels: u16, frames: u32) {
    let data_bytes = frames * u32::from(channels) * 2;
    let mut f = File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    f.write_all(b"WAVEfmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
    f.write_all(&channels.to_le_bytes()).unwrap();
    f.write_all(&sample_rate.to_le_bytes()).unwrap();
    f.write_all(&(sample_rate * u32::from(channels) * 2).to_le_bytes())
        .unwrap();
    f.write_all(&(channels * 2).to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&data_bytes.to_le_bytes()).unwrap();
    for _ in 0..(frames * u32::from(channels)) {
        f.write_all(&0i16.to_le_bytes()).unwrap();
    }
    let _ = fs::metadata(path).unwrap();
}
