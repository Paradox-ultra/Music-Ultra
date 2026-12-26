use crate::models::{DownloadItem, DownloadStatus};
use crate::security::{
    redact_url, sanitize_filename, validate_https_url, validate_redirect_target,
};
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn build_destination_path(dir: &Path, artist: &str, title: &str, ext: &str) -> PathBuf {
    let safe_artist = sanitize_filename(artist);
    let safe_title = sanitize_filename(title);
    let safe_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let ext = if safe_ext.is_empty() {
        "flac"
    } else {
        &safe_ext
    };
    dir.join(format!("{safe_artist} - {safe_title}.{ext}"))
}

/// Downloads an HTTPS resource to a `.part` temporary file and atomically renames on success.
/// Never leaves half-written files at the final path and never follows unsafe redirects.
pub fn download_file_atomic<F>(
    item: &mut DownloadItem,
    strict_same_origin_redirects: bool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, Option<u64>),
{
    validate_https_url(&item.url).map_err(|e| e.to_string())?;
    let dest = PathBuf::from(&item.destination_path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create folder: {e}"))?;
    }
    let temp = dest.with_extension("part");

    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(if strict_same_origin_redirects {
            Policy::none()
        } else {
            Policy::limited(5)
        })
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(&item.url)
        .send()
        .map_err(|e| redact_url(&e.to_string()))?;

    let status = resp.status().as_u16();
    if strict_same_origin_redirects && (300..400).contains(&status) {
        let loc = resp.headers().get("location").and_then(|v| v.to_str().ok());
        validate_redirect_target(&item.url, loc).map_err(|e| e.to_string())?;
        return Err("Authenticated redirect blocked for safety".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("Download failed (HTTP {status})"));
    }

    let total = resp.content_length();
    let mut file = File::create(&temp).map_err(|e| format!("Cannot create temp file: {e}"))?;
    let mut buf = [0u8; 32 * 1024];
    let mut done = 0u64;

    loop {
        match resp.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Err(e) = file.write_all(&buf[..n]) {
                    let _ = fs::remove_file(&temp);
                    return Err(format!("Write error: {e}"));
                }
                done += n as u64;
                item.status = DownloadStatus::Downloading {
                    bytes_done: done,
                    total_bytes: total,
                };
                on_progress(done, total);
            }
            Err(e) => {
                let _ = fs::remove_file(&temp);
                return Err(format!("Read error: {e}"));
            }
        }
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    drop(file);

    if dest.exists() {
        fs::remove_file(&dest).map_err(|e| format!("Replace error: {e}"))?;
    }
    fs::rename(&temp, &dest).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("Rename error: {e}")
    })?;
    item.status = DownloadStatus::Completed {
        file_path: dest.to_string_lossy().to_string(),
    };
    Ok(dest)
}
