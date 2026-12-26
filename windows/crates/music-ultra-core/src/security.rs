use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use std::collections::HashMap;
use std::sync::Mutex;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SecurityError {
    #[error("Endpoint must use HTTPS")]
    HttpsRequired,
    #[error("Invalid URL: {0}")]
    InvalidUrl(String),
    #[error("Redirect rejected: {0}")]
    RedirectRejected(String),
    #[error("Secret storage error: {0}")]
    SecretStorage(String),
}

/// Removes query parameters, fragments, and embedded userinfo before logging or displaying any URL.
pub fn redact_url(raw: &str) -> String {
    match Url::parse(raw.trim()) {
        Ok(mut parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => raw
            .split('?')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("")
            .to_string(),
    }
}

/// Validates that a provider base URL uses HTTPS, has a valid host, and embeds no credentials.
pub fn validate_https_url(raw: &str) -> Result<Url, SecurityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SecurityError::InvalidUrl("URL is empty".to_string()));
    }
    let parsed = Url::parse(trimmed).map_err(|e| SecurityError::InvalidUrl(e.to_string()))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err(SecurityError::HttpsRequired);
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(SecurityError::InvalidUrl("Missing host".to_string()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SecurityError::InvalidUrl(
            "Embedded credentials in URL are not allowed".to_string(),
        ));
    }
    Ok(parsed)
}

/// Strict redirect validator for authenticated requests:
/// - Must have a non-blank `Location`.
/// - Must remain HTTPS (rejects HTTPS -> HTTP downgrade).
/// - Must match original host and effective port (rejects cross-origin credential forwarding).
/// - Must not embed userinfo credentials.
pub fn validate_redirect_target(
    original_url: &str,
    location_header: Option<&str>,
) -> Result<Url, SecurityError> {
    let location = location_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SecurityError::RedirectRejected("Missing Location header".to_string()))?;

    let original = validate_https_url(original_url)?;
    let target = validate_https_url(location)
        .map_err(|e| SecurityError::RedirectRejected(format!("Invalid redirect target: {e}")))?;

    let orig_host = original.host_str().unwrap_or("").to_ascii_lowercase();
    let tgt_host = target.host_str().unwrap_or("").to_ascii_lowercase();
    if orig_host != tgt_host {
        return Err(SecurityError::RedirectRejected(format!(
            "Cross-host redirect blocked ({orig_host} -> {tgt_host})"
        )));
    }
    if original.port_or_known_default() != target.port_or_known_default() {
        return Err(SecurityError::RedirectRejected(
            "Cross-port redirect blocked".to_string(),
        ));
    }
    Ok(target)
}

/// Sanitizes a track title or filename for safe Windows filesystem writes (no path traversal).
pub fn sanitize_filename(raw: &str) -> String {
    let forbidden = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || forbidden.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "track".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// Abstraction for encrypted credential storage so unit tests stay deterministic without touching OS state.
pub trait SecretStore: Send + Sync {
    fn protect(&self, key: &str, plaintext: &str) -> Result<String, SecurityError>;
    fn unprotect(&self, key: &str, stored: &str) -> Result<String, SecurityError>;
}

pub const DPAPI_PREFIX: &str = "dpapi:v1:";

/// In-memory reversible test store (never used in production release builds).
#[derive(Default)]
pub struct MemorySecretStore {
    values: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn protect(&self, key: &str, plaintext: &str) -> Result<String, SecurityError> {
        let encoded = format!("mem:v1:{}", BASE64.encode(plaintext.as_bytes()));
        self.values
            .lock()
            .map_err(|_| SecurityError::SecretStorage("Lock poisoned".to_string()))?
            .insert(key.to_string(), plaintext.to_string());
        Ok(encoded)
    }

    fn unprotect(&self, _key: &str, stored: &str) -> Result<String, SecurityError> {
        let payload = stored
            .strip_prefix("mem:v1:")
            .ok_or_else(|| SecurityError::SecretStorage("Unsupported secret prefix".to_string()))?;
        let bytes = BASE64
            .decode(payload)
            .map_err(|e| SecurityError::SecretStorage(format!("Invalid base64: {e}")))?;
        String::from_utf8(bytes)
            .map_err(|e| SecurityError::SecretStorage(format!("Invalid UTF-8: {e}")))
    }
}

/// Windows DPAPI-backed secret protection scoped to the current Windows user account.
/// Produces `dpapi:v1:<base64>` blobs that cannot be decrypted by other users or machines.
#[cfg(windows)]
pub struct DpapiSecretStore;

#[cfg(windows)]
impl SecretStore for DpapiSecretStore {
    fn protect(&self, key: &str, plaintext: &str) -> Result<String, SecurityError> {
        use std::ptr;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let mut input = plaintext.as_bytes().to_vec();
        let mut entropy = key.as_bytes().to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(input.len())
                .map_err(|_| SecurityError::SecretStorage("Secret too large".to_string()))?,
            pbData: input.as_mut_ptr(),
        };
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len())
                .map_err(|_| SecurityError::SecretStorage("Key too large".to_string()))?,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and `entropy_blob` reference live mutable buffers for the call duration.
        // On success, Windows allocates `out_blob.pbData` with LocalAlloc, which we copy out and free
        // unconditionally with `LocalFree`.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                &entropy_blob,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(SecurityError::SecretStorage(
                "Windows DPAPI CryptProtectData failed".to_string(),
            ));
        }

        let protected = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let encoded = format!("{DPAPI_PREFIX}{}", BASE64.encode(slice));
            LocalFree(out_blob.pbData.cast());
            encoded
        };
        Ok(protected)
    }

    fn unprotect(&self, key: &str, stored: &str) -> Result<String, SecurityError> {
        use std::ptr;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{
            CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        };

        let payload = stored
            .strip_prefix(DPAPI_PREFIX)
            .ok_or_else(|| SecurityError::SecretStorage("Unsupported DPAPI prefix".to_string()))?;
        let mut cipher = BASE64
            .decode(payload)
            .map_err(|e| SecurityError::SecretStorage(format!("Invalid base64: {e}")))?;
        let mut entropy = key.as_bytes().to_vec();

        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(cipher.len())
                .map_err(|_| SecurityError::SecretStorage("Ciphertext too large".to_string()))?,
            pbData: cipher.as_mut_ptr(),
        };
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(entropy.len())
                .map_err(|_| SecurityError::SecretStorage("Key too large".to_string()))?,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        // SAFETY: `in_blob` and `entropy_blob` remain valid for the duration of the call.
        // On success, Windows allocates `out_blob.pbData` with LocalAlloc; we copy it into a Vec
        // and immediately release it with `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                &entropy_blob,
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(SecurityError::SecretStorage(
                "Windows DPAPI CryptUnprotectData failed".to_string(),
            ));
        }

        let plaintext_bytes = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let copied = slice.to_vec();
            LocalFree(out_blob.pbData.cast());
            copied
        };
        String::from_utf8(plaintext_bytes)
            .map_err(|e| SecurityError::SecretStorage(format!("Invalid UTF-8: {e}")))
    }
}

pub fn default_secret_store() -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        Box::new(DpapiSecretStore)
    }
    #[cfg(not(windows))]
    {
        Box::new(MemorySecretStore::new())
    }
}
