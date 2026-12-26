#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use music_ultra_audio::{list_output_devices, AudioEngine};
use music_ultra_core::downloads::{build_destination_path, download_file_atomic};
use music_ultra_core::library::{probe_local_track, scan_folders};
use music_ultra_core::models::{
    format_duration, format_sample_rate_khz, DownloadItem, DownloadStatus, DownloadsPlaylistSorter,
    LosslessQualityPreference, Playlist, RepeatMode, Track, TrackSource,
};
use music_ultra_core::providers::{InternetArchiveClient, SubsonicClient, SubsonicConfig};
use music_ultra_core::security::{default_secret_store, SecretStore};
use music_ultra_core::storage::{Database, SUBSONIC_SECRET_KEY};
use music_ultra_core::{AppPaths, AppSettings};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Discover,
    Library,
    Playlists,
    Downloads,
    Equalizer,
    Settings,
}

enum BgEvent {
    LibraryScanned(Vec<Track>),
    SearchResults {
        source: String,
        tracks: Result<Vec<Track>, String>,
    },
    SubsonicTest(Result<String, String>),
    DownloadFinished {
        id: String,
        result: Result<PathBuf, String>,
    },
}

struct MusicUltraApp {
    paths: AppPaths,
    db: Database,
    secret_store: Box<dyn SecretStore>,
    settings: AppSettings,
    audio: AudioEngine,
    output_devices: Vec<String>,

    tab: NavTab,
    tracks: Vec<Track>,
    playlists: Vec<Playlist>,
    downloads: Vec<DownloadItem>,
    queue: Vec<Track>,
    queue_index: Option<usize>,
    repeat_mode: RepeatMode,
    shuffle: bool,

    search_query: String,
    library_filter: String,
    search_results: Vec<Track>,
    search_busy: bool,
    search_status: Option<String>,
    library_busy: bool,

    new_playlist_name: String,
    selected_playlist_id: Option<String>,

    subsonic_password_input: String,
    subsonic_has_saved_secret: bool,
    subsonic_test_status: Option<(bool, String)>,

    status_banner: Option<String>,
    bg_rx: Receiver<BgEvent>,
    bg_tx: mpsc::Sender<BgEvent>,
}

impl MusicUltraApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let paths = AppPaths::resolve();
        let _ = paths.ensure_dirs();
        let db = Database::open(&paths.db_path).unwrap_or_else(|e| {
            log::error!("Failed to open database, falling back to in-memory: {e}");
            Database::open_in_memory().expect("in-memory sqlite")
        });
        let secret_store = default_secret_store();
        let settings = db.load_settings().unwrap_or_default();
        let tracks = db.list_tracks().unwrap_or_default();
        let playlists = db.list_playlists().unwrap_or_default();
        let downloads = db.list_downloads().unwrap_or_default();
        let subsonic_has_saved_secret = db
            .get_secret(secret_store.as_ref(), SUBSONIC_SECRET_KEY)
            .ok()
            .flatten()
            .is_some();

        let audio = AudioEngine::new();
        audio.set_volume(settings.volume);
        let output_devices = list_output_devices();
        let (bg_tx, bg_rx) = mpsc::channel();

        Self {
            paths,
            db,
            secret_store,
            settings,
            audio,
            output_devices,
            tab: NavTab::Library,
            tracks,
            playlists,
            downloads,
            queue: Vec::new(),
            queue_index: None,
            repeat_mode: RepeatMode::Off,
            shuffle: false,
            search_query: String::new(),
            library_filter: String::new(),
            search_results: Vec::new(),
            search_busy: false,
            search_status: None,
            library_busy: false,
            new_playlist_name: String::new(),
            selected_playlist_id: None,
            subsonic_password_input: String::new(),
            subsonic_has_saved_secret,
            subsonic_test_status: None,
            status_banner: None,
            bg_rx,
            bg_tx,
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.db.save_settings(&self.settings) {
            self.status_banner = Some(format!("Failed to save settings: {e}"));
        }
    }

    fn current_track(&self) -> Option<&Track> {
        self.queue_index.and_then(|i| self.queue.get(i))
    }

    fn play_track_in_queue(&mut self, track: Track, queue: Vec<Track>, index: usize) {
        self.queue = queue;
        self.queue_index = Some(index);
        if let Some(ref path) = track.file_path {
            if let Err(e) = self.audio.play_file(
                PathBuf::from(path),
                self.settings.output_device_name.clone(),
                self.settings.eq.clone(),
            ) {
                self.status_banner = Some(format!("Playback error: {e}"));
            } else {
                self.status_banner = None;
            }
        } else {
            self.status_banner = Some(
                "This remote track must be downloaded first for internal WASAPI playback."
                    .to_string(),
            );
        }
    }

    fn play_next(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let next = match self.queue_index {
            Some(i) if self.repeat_mode == RepeatMode::One => i,
            Some(i) if i + 1 < self.queue.len() => i + 1,
            Some(_) if self.repeat_mode == RepeatMode::All => 0,
            _ => return,
        };
        let track = self.queue[next].clone();
        self.queue_index = Some(next);
        if let Some(ref path) = track.file_path {
            if let Err(e) = self.audio.play_file(
                PathBuf::from(path),
                self.settings.output_device_name.clone(),
                self.settings.eq.clone(),
            ) {
                self.status_banner = Some(format!("Playback error: {e}"));
            }
        }
    }

    fn play_prev(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let prev = match self.queue_index {
            Some(i) if i > 0 => i - 1,
            _ => 0,
        };
        let track = self.queue[prev].clone();
        self.queue_index = Some(prev);
        if let Some(ref path) = track.file_path {
            let _ = self.audio.play_file(
                PathBuf::from(path),
                self.settings.output_device_name.clone(),
                self.settings.eq.clone(),
            );
        }
    }

    fn start_library_scan(&mut self) {
        if self.settings.library_folders.is_empty() {
            self.status_banner = Some("Add a local music folder first.".to_string());
            return;
        }
        self.library_busy = true;
        self.status_banner = Some("Scanning selected folders...".to_string());
        let folders = self.settings.library_folders.clone();
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let found = scan_folders(&folders);
            let _ = tx.send(BgEvent::LibraryScanned(found));
        });
    }

    fn start_internet_archive_search(&mut self) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.search_busy = true;
        self.search_status =
            Some("Searching Internet Archive (public FLAC catalog)...".to_string());
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = InternetArchiveClient::new()
                .and_then(|c| c.search_flac(&q, 10))
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::SearchResults {
                source: "Internet Archive".to_string(),
                tracks: res,
            });
        });
    }

    fn start_subsonic_search(&mut self) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() || !self.settings.subsonic_enabled {
            return;
        }
        let pass = match self
            .db
            .get_secret(self.secret_store.as_ref(), SUBSONIC_SECRET_KEY)
        {
            Ok(Some(p)) => p,
            _ => {
                self.search_status =
                    Some("Save Subsonic credentials in Settings first.".to_string());
                return;
            }
        };
        let cfg = SubsonicConfig::new(
            self.settings.subsonic_server_url.clone(),
            self.settings.subsonic_username.clone(),
            pass,
        );
        self.search_busy = true;
        self.search_status = Some("Searching Subsonic / Navidrome...".to_string());
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = SubsonicClient::new()
                .and_then(|c| c.search(&cfg, &q))
                .map_err(|e| e.to_string());
            let _ = tx.send(BgEvent::SearchResults {
                source: "Subsonic / Navidrome".to_string(),
                tracks: res,
            });
        });
    }

    fn enqueue_download(&mut self, track: &Track) {
        let Some(url) = track.stream_url.clone() else {
            return;
        };
        let dest_dir = self
            .settings
            .downloads_dir_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.paths.downloads_dir.clone());
        let ext = track
            .quality
            .codec_label
            .as_deref()
            .map(|c| c.to_ascii_lowercase())
            .unwrap_or_else(|| "flac".to_string());
        let ext = if ext.contains("flac") { "flac" } else { "bin" };
        let dest = build_destination_path(&dest_dir, &track.artist, &track.title, ext);
        let id = format!("dl:{}", track.id);
        let mut item = DownloadItem {
            id: id.clone(),
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            url,
            destination_path: dest.to_string_lossy().to_string(),
            status: DownloadStatus::Queued,
        };
        let _ = self.db.upsert_download(&item);
        self.downloads.retain(|d| d.id != id);
        self.downloads.insert(0, item.clone());
        let strict = matches!(track.source, TrackSource::Subsonic { .. });
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = download_file_atomic(&mut item, strict, |_, _| {});
            let _ = tx.send(BgEvent::DownloadFinished { id, result: res });
        });
        self.status_banner = Some(format!("Downloading \"{}\"...", track.title));
    }

    fn poll_bg_events(&mut self) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                BgEvent::LibraryScanned(found) => {
                    self.library_busy = false;
                    let count = found.len();
                    for t in &found {
                        let _ = self.db.upsert_track(t);
                    }
                    self.tracks = self.db.list_tracks().unwrap_or(found);
                    self.status_banner =
                        Some(format!("Library scan complete: {count} tracks found."));
                }
                BgEvent::SearchResults { source, tracks } => {
                    self.search_busy = false;
                    match tracks {
                        Ok(list) => {
                            self.search_status =
                                Some(format!("{source}: {} track(s) found.", list.len()));
                            self.search_results = list;
                        }
                        Err(e) => {
                            self.search_status = Some(format!("{source} error: {e}"));
                        }
                    }
                }
                BgEvent::SubsonicTest(res) => match res {
                    Ok(msg) => self.subsonic_test_status = Some((true, msg)),
                    Err(err) => self.subsonic_test_status = Some((false, err)),
                },
                BgEvent::DownloadFinished { id, result } => {
                    if let Some(d) = self.downloads.iter_mut().find(|x| x.id == id) {
                        match result {
                            Ok(path) => {
                                let p_str = path.to_string_lossy().to_string();
                                d.status = DownloadStatus::Completed {
                                    file_path: p_str.clone(),
                                };
                                if let Some(t) = probe_local_track(&path, TrackSource::Downloaded) {
                                    let _ = self.db.upsert_track(&t);
                                    self.tracks = self.db.list_tracks().unwrap_or_default();
                                }
                                self.status_banner = Some(format!("Downloaded: {}", d.title));
                            }
                            Err(reason) => {
                                d.status = DownloadStatus::Failed {
                                    reason: reason.clone(),
                                };
                                self.status_banner = Some(format!("Download failed: {reason}"));
                            }
                        }
                        let _ = self.db.upsert_download(d);
                    }
                }
            }
        }
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        if self.settings.dark_theme {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = egui::Color32::from_rgb(14, 14, 16);
            visuals.window_fill = egui::Color32::from_rgb(20, 20, 24);
            visuals.selection.bg_fill = egui::Color32::from_rgb(122, 92, 255);
            ctx.set_visuals(visuals);
        } else {
            ctx.set_visuals(egui::Visuals::light());
        }
    }

    fn render_discover(&mut self, ui: &mut egui::Ui) {
        ui.heading("Discover & Search");
        ui.label("Search Internet Archive (public FLAC catalog) or your own HTTPS Subsonic / Navidrome server.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text("Search artist, album, or track...")
                    .desired_width(360.0),
            );
            if ui
                .add_enabled(
                    !self.search_busy,
                    egui::Button::new("Search Internet Archive"),
                )
                .clicked()
            {
                self.start_internet_archive_search();
            }
            if ui
                .add_enabled(
                    !self.search_busy && self.settings.subsonic_enabled,
                    egui::Button::new("Search Subsonic"),
                )
                .clicked()
            {
                self.start_subsonic_search();
            }
        });
        if let Some(ref status) = self.search_status {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(status).small().weak());
        }
        ui.separator();
        let results = self.search_results.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if results.is_empty() {
                ui.weak("No remote results yet. Enter a query above.");
            }
            for track in &results {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.strong(&track.title);
                        ui.weak(format!(
                            "{} · {}",
                            track.artist,
                            track.quality.compact_summary()
                        ));
                        if let Some(ref lic) = track.license_url {
                            ui.hyperlink_to("License / Attribution", lic);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Download").clicked() {
                            self.enqueue_download(track);
                        }
                    });
                });
                ui.separator();
            }
        });
    }

    fn render_library(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Local Library");
            if ui.button("Add Folder...").clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    let s = folder.to_string_lossy().to_string();
                    if !self.settings.library_folders.contains(&s) {
                        self.settings.library_folders.push(s);
                        self.save_settings();
                    }
                    self.start_library_scan();
                }
            }
            if ui
                .add_enabled(!self.library_busy, egui::Button::new("Rescan"))
                .clicked()
            {
                self.start_library_scan();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.library_filter)
                        .hint_text("Filter tracks...")
                        .desired_width(220.0),
                );
            });
        });

        let filter = self.library_filter.to_ascii_lowercase();
        let filtered: Vec<Track> = self
            .tracks
            .iter()
            .filter(|t| {
                filter.is_empty()
                    || t.title.to_ascii_lowercase().contains(&filter)
                    || t.artist.to_ascii_lowercase().contains(&filter)
                    || t.album
                        .as_deref()
                        .is_some_and(|a| a.to_ascii_lowercase().contains(&filter))
            })
            .cloned()
            .collect();

        ui.label(
            egui::RichText::new(format!("{} track(s)", filtered.len()))
                .small()
                .weak(),
        );
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            if filtered.is_empty() {
                ui.weak(
                    "No local tracks yet. Click \"Add Folder...\" to select a music directory.",
                );
            }
            for (idx, track) in filtered.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button("▶").clicked() {
                        self.play_track_in_queue(track.clone(), filtered.clone(), idx);
                    }
                    ui.vertical(|ui| {
                        ui.strong(&track.title);
                        ui.weak(format!(
                            "{} · {} · {}",
                            track.artist,
                            track.quality.tier.display_label(),
                            track.quality.compact_summary()
                        ));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(track.display_duration());
                        if let Some(sel) = self.selected_playlist_id.clone() {
                            if ui.small_button("+ Playlist").clicked() {
                                if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == sel) {
                                    if !pl.track_ids.contains(&track.id) {
                                        pl.track_ids.push(track.id.clone());
                                        pl.total_count = pl.track_ids.len();
                                        let _ = self.db.upsert_playlist(pl);
                                    }
                                }
                            }
                        }
                    });
                });
                ui.separator();
            }
        });
    }

    fn render_playlists(&mut self, ui: &mut egui::Ui) {
        ui.heading("Playlists");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_playlist_name)
                    .hint_text("New playlist name")
                    .desired_width(240.0),
            );
            if ui.button("Create").clicked() {
                let name = self.new_playlist_name.trim().to_string();
                if !name.is_empty() {
                    let pl = Playlist {
                        id: format!("pl:{}", rand::random::<u64>()),
                        title: name,
                        author: Some("Local".to_string()),
                        total_count: 0,
                        track_ids: Vec::new(),
                    };
                    let _ = self.db.upsert_playlist(&pl);
                    self.selected_playlist_id = Some(pl.id.clone());
                    self.playlists.push(pl);
                    self.new_playlist_name.clear();
                }
            }
        });
        ui.separator();

        // Sort using Music Ultra's exact DownloadsPlaylistSorter rules.
        let mut dl_map: HashMap<String, Vec<String>> = HashMap::new();
        for pl in &self.playlists {
            let dl_ids: Vec<String> = pl
                .track_ids
                .iter()
                .filter(|tid| {
                    self.tracks
                        .iter()
                        .any(|t| &t.id == *tid && t.file_path.is_some())
                })
                .cloned()
                .collect();
            dl_map.insert(format!("playlist:{}", pl.id), dl_ids);
        }
        let sorted = DownloadsPlaylistSorter::sort_playlists(&self.playlists, &dl_map);

        egui::ScrollArea::vertical().show(ui, |ui| {
            if sorted.is_empty() {
                ui.weak("No playlists yet. Create one above.");
            }
            for (pl, dl_count) in sorted {
                let is_sel = self.selected_playlist_id.as_deref() == Some(pl.id.as_str());
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(
                            is_sel,
                            format!("{} ({dl_count}/{} local)", pl.title, pl.total_count),
                        )
                        .clicked()
                    {
                        self.selected_playlist_id = Some(pl.id.clone());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Delete").clicked() {
                            let _ = self.db.delete_playlist(&pl.id);
                            self.playlists.retain(|p| p.id != pl.id);
                            if is_sel {
                                self.selected_playlist_id = None;
                            }
                        }
                        if ui.small_button("Play").clicked() {
                            let pl_tracks: Vec<Track> = pl
                                .track_ids
                                .iter()
                                .filter_map(|id| self.tracks.iter().find(|t| &t.id == id).cloned())
                                .collect();
                            if let Some(first) = pl_tracks.first().cloned() {
                                self.play_track_in_queue(first, pl_tracks, 0);
                            }
                        }
                    });
                });
                ui.separator();
            }
        });
    }

    fn render_downloads(&mut self, ui: &mut egui::Ui) {
        ui.heading("Downloads");
        let dest = self
            .settings
            .downloads_dir_override
            .clone()
            .unwrap_or_else(|| self.paths.downloads_dir.to_string_lossy().to_string());
        ui.horizontal(|ui| {
            ui.weak(format!("Folder: {dest}"));
            if ui.small_button("Change...").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.settings.downloads_dir_override = Some(dir.to_string_lossy().to_string());
                    self.save_settings();
                }
            }
        });
        ui.separator();

        let items = self.downloads.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if items.is_empty() {
                ui.weak("No downloads yet. Search in Discover to download public FLAC tracks.");
            }
            for item in &items {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.strong(&item.title);
                        let status_text = match &item.status {
                            DownloadStatus::Queued => "Queued".to_string(),
                            DownloadStatus::Downloading {
                                bytes_done,
                                total_bytes,
                            } => match total_bytes {
                                Some(total) => {
                                    format!("{} / {} KB", bytes_done / 1024, total / 1024)
                                }
                                None => format!("{} KB", bytes_done / 1024),
                            },
                            DownloadStatus::Completed { .. } => {
                                "Completed (offline ready)".to_string()
                            }
                            DownloadStatus::Failed { reason } => format!("Failed: {reason}"),
                            DownloadStatus::Cancelled => "Cancelled".to_string(),
                        };
                        ui.weak(format!("{} · {status_text}", item.artist));
                        if let Some(frac) = item.progress_fraction() {
                            ui.add(egui::ProgressBar::new(frac).desired_width(240.0));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove record").clicked() {
                            let _ = self.db.delete_download_record(&item.id);
                            self.downloads.retain(|d| d.id != item.id);
                        }
                        if let DownloadStatus::Completed { file_path } = &item.status {
                            if ui.small_button("Play").clicked() {
                                if let Some(t) = probe_local_track(
                                    &PathBuf::from(file_path),
                                    TrackSource::Downloaded,
                                ) {
                                    self.play_track_in_queue(t.clone(), vec![t], 0);
                                }
                            }
                        }
                    });
                });
                ui.separator();
            }
        });
    }

    fn render_equalizer(&mut self, ui: &mut egui::Ui) {
        ui.heading("Parametric Equalizer");
        ui.weak("Real-time 5-band biquad EQ with preamp and soft clipping protection (allocation-free in audio callback).");
        ui.add_space(8.0);

        let mut changed = false;
        changed |= ui
            .checkbox(&mut self.settings.eq.enabled, "Enable Parametric EQ")
            .changed();
        changed |= ui
            .add(
                egui::Slider::new(&mut self.settings.eq.preamp_db, -18.0..=12.0)
                    .text("Preamp (dB)"),
            )
            .changed();
        ui.separator();
        for band in &mut self.settings.eq.bands {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut band.enabled, "").changed();
                ui.label(format!("{:>6.0} Hz", band.freq_hz));
                changed |= ui
                    .add(egui::Slider::new(&mut band.gain_db, -12.0..=12.0).text("dB"))
                    .changed();
                changed |= ui
                    .add(egui::Slider::new(&mut band.q, 0.25..=6.0).text("Q"))
                    .changed();
            });
        }
        if ui.button("Reset Flat").clicked() {
            self.settings.eq = Default::default();
            changed = true;
        }
        if changed {
            self.audio.update_eq(self.settings.eq.clone());
            self.save_settings();
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Settings");
            ui.add_space(4.0);

            if ui
                .checkbox(&mut self.settings.dark_theme, "Dark theme")
                .changed()
            {
                self.save_settings();
            }

            ui.separator();
            ui.heading("Audio & Output");
            egui::ComboBox::from_label("Quality preference")
                .selected_text(self.settings.quality_preference.display_label())
                .show_ui(ui, |ui| {
                    for pref in [
                        LosslessQualityPreference::Auto,
                        LosslessQualityPreference::HiResPreferred,
                        LosslessQualityPreference::CdLossless,
                        LosslessQualityPreference::HighQualityStreaming,
                        LosslessQualityPreference::DataSaver,
                    ] {
                        if ui
                            .selectable_value(
                                &mut self.settings.quality_preference,
                                pref,
                                pref.display_label(),
                            )
                            .changed()
                        {
                            self.save_settings();
                        }
                    }
                });

            let current_dev = self
                .settings
                .output_device_name
                .clone()
                .unwrap_or_else(|| "System Default".to_string());
            egui::ComboBox::from_label("Output device (WASAPI)")
                .selected_text(current_dev)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.settings.output_device_name.is_none(), "System Default")
                        .clicked()
                    {
                        self.settings.output_device_name = None;
                        self.save_settings();
                    }
                    for dev in &self.output_devices.clone() {
                        if ui
                            .selectable_label(
                                self.settings.output_device_name.as_deref() == Some(dev.as_str()),
                                dev,
                            )
                            .clicked()
                        {
                            self.settings.output_device_name = Some(dev.clone());
                            self.save_settings();
                        }
                    }
                });

            let snap = self.audio.snapshot();
            if let Some(info) = snap.output_info {
                ui.weak(format!(
                    "Windows shared-mode output: {} ({} Hz · {} ch · {}) — not a bit-perfect claim.",
                    info.device_name, info.sample_rate_hz, info.channels, info.sample_format
                ));
            }

            ui.separator();
            ui.heading("Advanced — Navidrome / Subsonic (HTTPS)");
            ui.weak("Passwords are encrypted at rest with Windows DPAPI (current user scope). Never stored in plaintext.");
            if ui
                .checkbox(&mut self.settings.subsonic_enabled, "Enable Subsonic / Navidrome")
                .changed()
            {
                self.save_settings();
            }
            ui.horizontal(|ui| {
                ui.label("Server URL:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.subsonic_server_url)
                            .hint_text("https://music.example.org")
                            .desired_width(300.0),
                    )
                    .changed()
                {
                    self.save_settings();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Username:  ");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.settings.subsonic_username)
                            .desired_width(240.0),
                    )
                    .changed()
                {
                    self.save_settings();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Password:  ");
                ui.add(
                    egui::TextEdit::singleline(&mut self.subsonic_password_input)
                        .password(true)
                        .hint_text(if self.subsonic_has_saved_secret {
                            "Saved securely (enter to replace)"
                        } else {
                            "Enter password / API token"
                        })
                        .desired_width(240.0),
                );
                if ui.button("Save Secret").clicked() && !self.subsonic_password_input.is_empty() {
                    match self.db.set_secret(
                        self.secret_store.as_ref(),
                        SUBSONIC_SECRET_KEY,
                        &self.subsonic_password_input,
                    ) {
                        Ok(()) => {
                            self.subsonic_password_input.clear();
                            self.subsonic_has_saved_secret = true;
                            self.subsonic_test_status =
                                Some((true, "Password encrypted and saved via Windows DPAPI.".to_string()));
                        }
                        Err(e) => {
                            self.subsonic_test_status = Some((false, format!("Save failed: {e}")));
                        }
                    }
                }
                if self.subsonic_has_saved_secret && ui.button("Disconnect").clicked() {
                    let _ = self.db.remove_secret(SUBSONIC_SECRET_KEY);
                    self.subsonic_has_saved_secret = false;
                    self.subsonic_test_status = Some((true, "Secret removed.".to_string()));
                }
            });
            if ui.button("Test Connection").clicked() {
                match self
                    .db
                    .get_secret(self.secret_store.as_ref(), SUBSONIC_SECRET_KEY)
                {
                    Ok(Some(pass)) => {
                        let cfg = SubsonicConfig::new(
                            self.settings.subsonic_server_url.clone(),
                            self.settings.subsonic_username.clone(),
                            pass,
                        );
                        let tx = self.bg_tx.clone();
                        self.subsonic_test_status = Some((true, "Testing HTTPS connection...".to_string()));
                        thread::spawn(move || {
                            let res = SubsonicClient::new()
                                .and_then(|c| c.ping(&cfg))
                                .map(|p| {
                                    format!(
                                        "Connected — {} (API {})",
                                        p.server_type.unwrap_or_else(|| "Subsonic".to_string()),
                                        p.api_version
                                    )
                                })
                                .map_err(|e| e.to_string());
                            let _ = tx.send(BgEvent::SubsonicTest(res));
                        });
                    }
                    _ => {
                        self.subsonic_test_status =
                            Some((false, "Save a password first.".to_string()));
                    }
                }
            }
            if let Some((ok, ref msg)) = self.subsonic_test_status {
                let color = if ok {
                    egui::Color32::from_rgb(100, 210, 140)
                } else {
                    egui::Color32::from_rgb(240, 100, 100)
                };
                ui.colored_label(color, msg);
            }

            ui.separator();
            ui.heading("Storage Locations");
            ui.weak(format!("Database: {}", self.paths.db_path.display()));
            ui.weak(format!("Cache:    {}", self.paths.cache_dir.display()));
            ui.weak(format!("Downloads: {}", self.paths.downloads_dir.display()));
        });
    }

    fn render_player_bar(&mut self, ui: &mut egui::Ui) {
        let snap = self.audio.snapshot();
        if snap.finished && !snap.is_playing {
            self.play_next();
        }
        if let Some(ref err) = snap.last_error {
            ui.colored_label(egui::Color32::from_rgb(240, 100, 100), err);
        }

        ui.horizontal(|ui| {
            // Track info
            ui.vertical(|ui| {
                if let Some(track) = self.current_track() {
                    ui.strong(&track.title);
                    let src_meta = match (snap.source_sample_rate_hz, snap.source_bit_depth) {
                        (Some(r), Some(d)) => {
                            format!("{} · {d}-bit / {}", track.artist, format_sample_rate_khz(r))
                        }
                        (Some(r), None) => {
                            format!("{} · {}", track.artist, format_sample_rate_khz(r))
                        }
                        _ => track.artist.clone(),
                    };
                    ui.weak(src_meta);
                } else {
                    ui.weak("Nothing playing");
                }
            });

            ui.add_space(16.0);
            if ui.button("⏮").clicked() {
                self.play_prev();
            }
            if snap.is_playing && !snap.is_paused {
                if ui.button("⏸ Pause").clicked() {
                    self.audio.pause();
                }
            } else if ui.button("▶ Play").clicked() {
                if snap.is_paused {
                    self.audio.resume();
                } else if let Some(track) = self.current_track().cloned() {
                    let idx = self.queue_index.unwrap_or(0);
                    let q = self.queue.clone();
                    self.play_track_in_queue(track, q, idx);
                }
            }
            if ui.button("⏭").clicked() {
                self.play_next();
            }
            if ui.button("⏹").clicked() {
                self.audio.stop();
            }

            // Seek bar
            if let Some(dur) = snap.duration_secs {
                let mut pos = snap.position_secs.min(dur);
                ui.label(format_duration(pos as u64));
                if ui
                    .add(egui::Slider::new(&mut pos, 0.0..=dur).show_value(false))
                    .drag_stopped()
                {
                    self.audio.seek(pos);
                }
                ui.label(format_duration(dur as u64));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut self.settings.volume, 0.0..=1.0)
                            .text("Vol")
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    self.audio.set_volume(self.settings.volume);
                    self.save_settings();
                }
                let rep_lbl = match self.repeat_mode {
                    RepeatMode::Off => "Rep: Off",
                    RepeatMode::All => "Rep: All",
                    RepeatMode::One => "Rep: 1",
                };
                if ui.small_button(rep_lbl).clicked() {
                    self.repeat_mode = match self.repeat_mode {
                        RepeatMode::Off => RepeatMode::All,
                        RepeatMode::All => RepeatMode::One,
                        RepeatMode::One => RepeatMode::Off,
                    };
                }
                if ui.selectable_label(self.shuffle, "Shuffle").clicked() {
                    self.shuffle = !self.shuffle;
                }
            });
        });
    }
}

impl eframe::App for MusicUltraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_bg_events();
        self.apply_theme(ctx);

        // Keyboard shortcuts
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            let snap = self.audio.snapshot();
            if snap.is_playing && !snap.is_paused {
                self.audio.pause();
            } else if snap.is_paused {
                self.audio.resume();
            }
        }

        if self.audio.snapshot().is_playing || self.library_busy || self.search_busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        egui::SidePanel::left("nav")
            .default_width(180.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(10.0);
                ui.heading("Music Ultra");
                ui.weak("Windows Native · Rust");
                ui.separator();
                for (tab, label) in [
                    (NavTab::Discover, "Discover"),
                    (NavTab::Library, "Library"),
                    (NavTab::Playlists, "Playlists"),
                    (NavTab::Downloads, "Downloads"),
                    (NavTab::Equalizer, "Equalizer"),
                    (NavTab::Settings, "Settings"),
                ] {
                    if ui.selectable_label(self.tab == tab, label).clicked() {
                        self.tab = tab;
                    }
                }
                if let Some(ref banner) = self.status_banner {
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(banner).small().weak());
                    });
                }
            });

        egui::TopBottomPanel::bottom("player_bar")
            .exact_height(68.0)
            .show(ctx, |ui| {
                ui.add_space(8.0);
                self.render_player_bar(ui);
            });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            NavTab::Discover => self.render_discover(ui),
            NavTab::Library => self.render_library(ui),
            NavTab::Playlists => self.render_playlists(ui),
            NavTab::Downloads => self.render_downloads(ui),
            NavTab::Equalizer => self.render_equalizer(ui),
            NavTab::Settings => self.render_settings(ui),
        });
    }
}

fn main() -> eframe::Result<()> {
    env_logger::init();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Music Ultra")
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([820.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Music Ultra",
        options,
        Box::new(|cc| Ok(Box::new(MusicUltraApp::new(cc)))),
    )
}
