# Music Ultra — Native Windows Edition (Rust)

Native Windows desktop port of **Music Ultra**, built in Rust with `eframe`/`egui`, `cpal` (WASAPI), `symphonia`, `rusqlite` (bundled SQLite), and Windows **DPAPI** credential protection.

## Requirements & Architecture
- **No Electron, no WebView2, no Android emulator, no ADB.**
- Per-user data stored under `%LOCALAPPDATA%\MusicUltra\` (`data\`, `cache\`, `downloads\`) — never written beside the EXE.
- Unsigned binaries: Windows SmartScreen may show an unknown-publisher warning until signed.

## Build Commands
```powershell
cd windows
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --target x86_64-pc-windows-msvc
cargo build --release --target aarch64-pc-windows-msvc
```

> **Note on ARM64:** Requires the Visual Studio 2022 **ARM64 MSVC Build Tools** component (`Microsoft.VisualStudio.Component.VC.Tools.ARM64`) in addition to `rustup target add aarch64-pc-windows-msvc`.

## Supported Audio Formats
Decoded purely in Rust via `symphonia`:
- FLAC (lossless), ALAC (lossless), WAV / PCM (lossless), AIFF (lossless), MP3, AAC / M4A, Ogg Vorbis.
- Output runs through Windows WASAPI shared mode; no bit-perfect claim is made.

## Providers & Security
- **Internet Archive:** Official public zero-key HTTPS FLAC metadata API with license attribution preserved.
- **Navidrome / Subsonic (OpenSubsonic):** HTTPS-only, salted MD5 token authentication (`u`, `t`, `s`), `format=raw`, redirects disabled on authenticated requests, strict origin validation, redacted debug output, and **Windows DPAPI** encrypted secret storage (`dpapi:v1:`).
- **YouTube / YouTube Music:** Not ported (protected stream extraction is excluded by policy).

## License
Licensed under **GPL-3.0-only**, preserving Music Ultra's license. All Rust dependencies are permissively licensed (MIT / Apache-2.0 / BSD / MPL-2.0 / Public Domain for SQLite).
