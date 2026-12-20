use lexis_core::api::HostStore;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const PREFS_KEY: &str = "lexis.prefs.v1";

/// Persisted UI and playback preferences stored beside `LexisCore`'s durable
/// keys in `<data_dir>/store.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostPrefs {
    /// "system" follows the language the browser prefers; "en" or "fr" pins one.
    pub language: String,
    pub subtitles_enabled: bool,
    pub preferred_audio_lang: String,
    pub preferred_subtitle_lang: String,
    pub autoplay_next: bool,
    pub skip_intro: bool,
    /// "system" sends Dolby as it is where the output takes it; "decoded" always decodes.
    pub audio_route: String,
    pub upscaling: bool,
    pub neural_upscaling: bool,
    /// Dolby Vision where a film has it; false plays its HDR10 base.
    pub dolby_vision: bool,
}

impl Default for HostPrefs {
    fn default() -> Self {
        Self {
            language: "system".to_string(),
            subtitles_enabled: true,
            preferred_audio_lang: String::new(),
            preferred_subtitle_lang: String::new(),
            autoplay_next: true,
            skip_intro: true,
            audio_route: "system".to_string(),
            upscaling: true,
            neural_upscaling: true,
            dolby_vision: true,
        }
    }
}

/// Durable JSON-backed `HostStore` for the native Rust host. Replaces the file
/// atomically on writes so a crash never leaves a truncated store.
pub struct FileHostStore {
    path: PathBuf,
    entries: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl FileHostStore {
    pub fn open(data_dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(data_dir)?;
        let path = data_dir.join("store.json");
        let entries = match fs::read(&path) {
            Ok(bytes) => {
                let raw: BTreeMap<String, String> =
                    serde_json::from_slice(&bytes).unwrap_or_default();
                raw.into_iter()
                    .filter_map(|(k, v)| decode_hex(&v).map(|b| (k, b)))
                    .collect()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Self {
            path,
            entries: Mutex::new(entries),
        })
    }

    pub fn load_prefs(&self) -> HostPrefs {
        self.get(PREFS_KEY.to_string())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_prefs(&self, prefs: &HostPrefs) {
        if let Ok(bytes) = serde_json::to_vec(prefs) {
            self.set(PREFS_KEY.to_string(), bytes);
        }
    }

    fn persist_locked(&self, map: &BTreeMap<String, Vec<u8>>) {
        let encoded: BTreeMap<&str, String> = map
            .iter()
            .map(|(k, v)| (k.as_str(), encode_hex(v)))
            .collect();
        let Ok(json) = serde_json::to_vec_pretty(&encoded) else {
            return;
        };
        let tmp = self.path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &self.path);
        }
    }
}

impl HostStore for FileHostStore {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.entries
            .lock()
            .get(&key)
            .filter(|v| !v.is_empty())
            .cloned()
    }

    fn set(&self, key: String, value: Vec<u8>) {
        let mut map = self.entries.lock();
        if value.is_empty() {
            map.remove(&key);
        } else {
            map.insert(key, value);
        }
        self.persist_locked(&map);
    }
}

/// Cryptographically random 128-bit hex token from the OS CSPRNG.
pub fn random_token_128() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut f) = File::open("/dev/urandom")
        && f.read_exact(&mut bytes).is_ok()
    {
        return encode_hex(&bytes);
    }
    // Fallback only if /dev/urandom is unavailable (should never occur on macOS/Unix).
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = u128::from(std::process::id());
    let mixed = now ^ (pid << 64) ^ (&bytes as *const _ as usize as u128);
    encode_hex(&mixed.to_le_bytes())
}

/// Constant-time comparison for authentication tokens.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Default application data directory (`~/Library/Application Support/Lexis` on macOS).
pub fn default_data_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        let base = PathBuf::from(home);
        #[cfg(target_os = "macos")]
        return base.join("Library/Application Support/Lexis");
        #[cfg(not(target_os = "macos"))]
        return base.join(".local/share/lexis");
    }
    std::env::temp_dir().join("lexis-data")
}
