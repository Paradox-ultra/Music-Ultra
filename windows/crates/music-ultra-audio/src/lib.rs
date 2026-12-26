use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use music_ultra_core::{ParametricEqProcessor, ParametricEqSettings};
use std::collections::VecDeque;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("No audio output device available")]
    NoOutputDevice,
    #[error("Device error: {0}")]
    Device(String),
    #[error("Unsupported or unreadable audio file: {0}")]
    Decode(String),
}

#[derive(Debug, Clone, Default)]
pub struct OutputFormatInfo {
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub sample_format: String,
}

#[derive(Debug, Clone)]
pub struct PlaybackSnapshot {
    pub is_playing: bool,
    pub is_paused: bool,
    pub finished: bool,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub output_info: Option<OutputFormatInfo>,
    pub source_sample_rate_hz: Option<u32>,
    pub source_bit_depth: Option<u16>,
    pub last_error: Option<String>,
}

enum EngineCommand {
    Pause,
    Resume,
    Seek(f64),
    Stop,
    UpdateEq(ParametricEqSettings),
}

pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    devices.filter_map(|d| d.name().ok()).collect()
}

pub struct AudioEngine {
    shared: Arc<SharedState>,
    cmd_tx: Mutex<Option<std::sync::mpsc::Sender<EngineCommand>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

struct SharedState {
    is_playing: AtomicBool,
    is_paused: AtomicBool,
    finished: AtomicBool,
    stop_flag: AtomicBool,
    volume_bits: AtomicU32,
    played_frames: AtomicU64,
    duration_millis: AtomicU64,
    source_sample_rate: AtomicU32,
    source_bit_depth: AtomicU32,
    output_info: Mutex<Option<OutputFormatInfo>>,
    last_error: Mutex<Option<String>>,
}

impl Default for SharedState {
    fn default() -> Self {
        Self {
            is_playing: AtomicBool::new(false),
            is_paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            stop_flag: AtomicBool::new(false),
            volume_bits: AtomicU32::new(0.85_f32.to_bits()),
            played_frames: AtomicU64::new(0),
            duration_millis: AtomicU64::new(0),
            source_sample_rate: AtomicU32::new(0),
            source_bit_depth: AtomicU32::new(0),
            output_info: Mutex::new(None),
            last_error: Mutex::new(None),
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(SharedState::default()),
            cmd_tx: Mutex::new(None),
            worker: Mutex::new(None),
        }
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume_bits
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn play_file(
        &self,
        path: PathBuf,
        device_name: Option<String>,
        eq: ParametricEqSettings,
    ) -> Result<(), AudioError> {
        self.stop();

        let shared = Arc::clone(&self.shared);
        shared.stop_flag.store(false, Ordering::SeqCst);
        shared.finished.store(false, Ordering::SeqCst);
        shared.is_paused.store(false, Ordering::SeqCst);
        shared.is_playing.store(true, Ordering::SeqCst);
        shared.played_frames.store(0, Ordering::SeqCst);
        shared.duration_millis.store(0, Ordering::SeqCst);
        shared.source_sample_rate.store(0, Ordering::SeqCst);
        shared.source_bit_depth.store(0, Ordering::SeqCst);
        if let Ok(mut e) = shared.last_error.lock() {
            *e = None;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        if let Ok(mut guard) = self.cmd_tx.lock() {
            *guard = Some(tx);
        }

        let handle = thread::Builder::new()
            .name("music-ultra-audio".to_string())
            .spawn(move || {
                if let Err(err) =
                    run_playback_worker(path, device_name, eq, Arc::clone(&shared), rx)
                {
                    log::error!("Audio playback error: {err}");
                    if let Ok(mut e) = shared.last_error.lock() {
                        *e = Some(err.to_string());
                    }
                }
                shared.is_playing.store(false, Ordering::SeqCst);
                shared.is_paused.store(false, Ordering::SeqCst);
            })
            .map_err(|e| AudioError::Device(e.to_string()))?;

        if let Ok(mut guard) = self.worker.lock() {
            *guard = Some(handle);
        }
        Ok(())
    }

    pub fn pause(&self) {
        self.send(EngineCommand::Pause);
        self.shared.is_paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.send(EngineCommand::Resume);
        self.shared.is_paused.store(false, Ordering::SeqCst);
    }

    pub fn seek(&self, secs: f64) {
        self.send(EngineCommand::Seek(secs.max(0.0)));
    }

    pub fn update_eq(&self, eq: ParametricEqSettings) {
        self.send(EngineCommand::UpdateEq(eq));
    }

    pub fn stop(&self) {
        self.shared.stop_flag.store(true, Ordering::SeqCst);
        self.send(EngineCommand::Stop);
        if let Ok(mut tx) = self.cmd_tx.lock() {
            *tx = None;
        }
        if let Ok(mut w) = self.worker.lock() {
            if let Some(handle) = w.take() {
                let _ = handle.join();
            }
        }
        self.shared.is_playing.store(false, Ordering::SeqCst);
        self.shared.is_paused.store(false, Ordering::SeqCst);
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        let output_info = self.shared.output_info.lock().ok().and_then(|g| g.clone());
        let out_rate = output_info
            .as_ref()
            .map(|o| o.sample_rate_hz)
            .filter(|&r| r > 0)
            .unwrap_or(48_000);
        let frames = self.shared.played_frames.load(Ordering::Relaxed);
        let dur_ms = self.shared.duration_millis.load(Ordering::Relaxed);
        let src_rate = self.shared.source_sample_rate.load(Ordering::Relaxed);
        let src_depth = self.shared.source_bit_depth.load(Ordering::Relaxed);
        let last_error = self.shared.last_error.lock().ok().and_then(|g| g.clone());

        PlaybackSnapshot {
            is_playing: self.shared.is_playing.load(Ordering::Relaxed),
            is_paused: self.shared.is_paused.load(Ordering::Relaxed),
            finished: self.shared.finished.load(Ordering::Relaxed),
            position_secs: frames as f64 / f64::from(out_rate),
            duration_secs: (dur_ms > 0).then_some(dur_ms as f64 / 1000.0),
            output_info,
            source_sample_rate_hz: (src_rate > 0).then_some(src_rate),
            source_bit_depth: (src_depth > 0).then_some(src_depth as u16),
            last_error,
        }
    }

    fn send(&self, cmd: EngineCommand) {
        if let Ok(guard) = self.cmd_tx.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(cmd);
            }
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn select_output_device(preferred: Option<&str>) -> Result<cpal::Device, AudioError> {
    let host = cpal::default_host();
    if let Some(want) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(mut devices) = host.output_devices() {
            if let Some(found) = devices.find(|d| d.name().ok().as_deref() == Some(want)) {
                return Ok(found);
            }
        }
    }
    host.default_output_device()
        .ok_or(AudioError::NoOutputDevice)
}

fn run_playback_worker(
    path: PathBuf,
    device_name: Option<String>,
    initial_eq: ParametricEqSettings,
    shared: Arc<SharedState>,
    rx: std::sync::mpsc::Receiver<EngineCommand>,
) -> Result<(), AudioError> {
    let file = File::open(&path).map_err(|e| AudioError::Decode(e.to_string()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| AudioError::Decode("No playable audio track found".to_string()))?;
    let track_id = track.id;
    let src_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let src_channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2)
        .max(1);
    let src_depth = track.codec_params.bits_per_sample.unwrap_or(0);
    shared.source_sample_rate.store(src_rate, Ordering::Relaxed);
    shared.source_bit_depth.store(src_depth, Ordering::Relaxed);
    if let Some(n_frames) = track.codec_params.n_frames {
        let dur_ms = (n_frames as f64 / f64::from(src_rate.max(1)) * 1000.0) as u64;
        shared.duration_millis.store(dur_ms, Ordering::Relaxed);
    }

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| AudioError::Decode(e.to_string()))?;

    let device = select_output_device(device_name.as_deref())?;
    let dev_name = device
        .name()
        .unwrap_or_else(|_| "Default output".to_string());
    let default_cfg = device
        .default_output_config()
        .map_err(|e| AudioError::Device(e.to_string()))?;

    let out_rate = default_cfg.sample_rate().0;
    let out_channels = usize::from(default_cfg.channels()).max(1);
    if let Ok(mut info) = shared.output_info.lock() {
        *info = Some(OutputFormatInfo {
            device_name: dev_name,
            sample_rate_hz: out_rate,
            channels: out_channels as u16,
            sample_format: format!("{:?}", default_cfg.sample_format()),
        });
    }

    let ring = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(
        out_rate as usize * 2,
    )));
    let ring_cb = Arc::clone(&ring);
    let eq_proc = Arc::new(Mutex::new(ParametricEqProcessor::new(
        out_rate as f32,
        &initial_eq,
    )));
    let eq_cb = Arc::clone(&eq_proc);
    let shared_cb = Arc::clone(&shared);

    let stream = device
        .build_output_stream(
            &default_cfg.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let paused = shared_cb.is_paused.load(Ordering::Relaxed);
                let vol = f32::from_bits(shared_cb.volume_bits.load(Ordering::Relaxed));
                if paused {
                    data.fill(0.0);
                    return;
                }
                let mut q = match ring_cb.try_lock() {
                    Ok(g) => g,
                    Err(_) => {
                        data.fill(0.0);
                        return;
                    }
                };
                let mut eq = eq_cb.try_lock().ok();
                let mut frames_consumed = 0u64;
                for frame in data.chunks_mut(out_channels) {
                    if q.len() >= out_channels {
                        let mut l = q.pop_front().unwrap_or(0.0);
                        let mut r = if out_channels >= 2 {
                            q.pop_front().unwrap_or(l)
                        } else {
                            l
                        };
                        if let Some(ref mut proc) = eq {
                            proc.process_stereo_frame(&mut l, &mut r);
                        }
                        frame[0] = (l * vol).clamp(-1.0, 1.0);
                        if out_channels >= 2 {
                            frame[1] = (r * vol).clamp(-1.0, 1.0);
                            for ch in &mut frame[2..] {
                                *ch = 0.0;
                            }
                        }
                        for _ in 2..out_channels {
                            let _ = q.pop_front();
                        }
                        frames_consumed += 1;
                    } else {
                        frame.fill(0.0);
                    }
                }
                shared_cb
                    .played_frames
                    .fetch_add(frames_consumed, Ordering::Relaxed);
            },
            |err| log::warn!("cpal output stream error: {err}"),
            None,
        )
        .map_err(|e| AudioError::Device(e.to_string()))?;

    stream
        .play()
        .map_err(|e| AudioError::Device(e.to_string()))?;

    let max_ring_samples = out_rate as usize * out_channels;
    let mut eof = false;

    loop {
        if shared.stop_flag.load(Ordering::Relaxed) {
            break;
        }
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                EngineCommand::Pause => {
                    let _ = stream.pause();
                }
                EngineCommand::Resume => {
                    let _ = stream.play();
                }
                EngineCommand::Stop => {
                    return Ok(());
                }
                EngineCommand::UpdateEq(new_eq) => {
                    if let Ok(mut proc) = eq_proc.lock() {
                        proc.update_settings(&new_eq);
                    }
                }
                EngineCommand::Seek(target_secs) => {
                    let seek_time = Time::from(target_secs);
                    if format
                        .seek(
                            SeekMode::Coarse,
                            SeekTo::Time {
                                time: seek_time,
                                track_id: Some(track_id),
                            },
                        )
                        .is_ok()
                    {
                        decoder.reset();
                        if let Ok(mut q) = ring.lock() {
                            q.clear();
                        }
                        let new_frames = (target_secs * f64::from(out_rate)) as u64;
                        shared.played_frames.store(new_frames, Ordering::Relaxed);
                        eof = false;
                    }
                }
            }
        }

        if shared.is_paused.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(20));
            continue;
        }

        let buffered = ring.lock().map(|q| q.len()).unwrap_or(0);
        if buffered >= max_ring_samples / 2 {
            thread::sleep(Duration::from_millis(12));
            continue;
        }

        if eof {
            if buffered == 0 {
                shared.finished.store(true, Ordering::SeqCst);
                break;
            }
            thread::sleep(Duration::from_millis(15));
            continue;
        }

        match format.next_packet() {
            Ok(packet) => {
                if packet.track_id() != track_id {
                    continue;
                }
                let decoded = match decoder.decode(&packet) {
                    Ok(d) => d,
                    Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
                    Err(_) => {
                        eof = true;
                        continue;
                    }
                };
                let spec = *decoded.spec();
                let mut sample_buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                sample_buf.copy_interleaved_ref(decoded);
                let src = sample_buf.samples();
                let src_ch = spec.channels.count().max(1).min(src_channels);
                let in_frames = src.len() / src_ch;
                if in_frames == 0 {
                    continue;
                }

                // Linear resampler when source sample rate differs from Windows shared-mode mixer rate.
                let ratio = f64::from(src_rate) / f64::from(out_rate.max(1));
                let out_frames = ((in_frames as f64) / ratio).ceil().max(1.0) as usize;
                if let Ok(mut q) = ring.lock() {
                    for i in 0..out_frames {
                        let pos = i as f64 * ratio;
                        let idx0 = (pos.floor() as usize).min(in_frames - 1);
                        let idx1 = (idx0 + 1).min(in_frames - 1);
                        let frac = (pos - idx0 as f64) as f32;
                        let l0 = src[idx0 * src_ch];
                        let l1 = src[idx1 * src_ch];
                        let l = l0 + (l1 - l0) * frac;
                        let r = if src_ch >= 2 {
                            let r0 = src[idx0 * src_ch + 1];
                            let r1 = src[idx1 * src_ch + 1];
                            r0 + (r1 - r0) * frac
                        } else {
                            l
                        };
                        q.push_back(l);
                        if out_channels >= 2 {
                            q.push_back(r);
                        }
                        for _ in 2..out_channels {
                            q.push_back(0.0);
                        }
                    }
                }
            }
            Err(symphonia::core::errors::Error::ResetRequired) => {
                decoder.reset();
            }
            Err(_) => {
                eof = true;
            }
        }
    }

    drop(stream);
    Ok(())
}
