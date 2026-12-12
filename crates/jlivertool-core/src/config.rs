//! Configuration storage with persistence and change notifications

use crate::types::{Cookies, RoomId, WindowType};
use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use parking_lot::RwLock;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

/// Configuration store version
const CONFIG_VERSION: u32 = 2;
const CONFIG_FILENAME: &str = "config_v2.json";

/// Custom serialization for cookies - encodes as base64
mod encoded_cookies {
    use super::*;

    pub fn serialize<S>(cookies: &Option<Cookies>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match cookies {
            Some(c) => {
                // Serialize cookies to JSON, then base64 encode
                let json = serde_json::to_string(c).map_err(serde::ser::Error::custom)?;
                let encoded = BASE64.encode(json.as_bytes());
                serializer.serialize_some(&encoded)
            }
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Cookies>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let opt: Option<Value> = Option::deserialize(deserializer)?;
        match opt {
            Some(Value::String(encoded)) => {
                let bytes = BASE64.decode(encoded).map_err(serde::de::Error::custom)?;
                serde_json::from_slice(&bytes)
                    .map(Some)
                    .map_err(serde::de::Error::custom)
            }
            Some(Value::Object(map)) => {
                // Old format: cookies stored as plain JSON object
                // Convert to Cookies struct
                let cookies: Cookies =
                    serde_json::from_value(Value::Object(map)).map_err(serde::de::Error::custom)?;
                Ok(Some(cookies))
            }
            None => Ok(None),
            Some(_) => Err(serde::de::Error::custom("invalid cookie format")),
        }
    }
}

/// Window position and size
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WindowConfig {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// TTS provider type
#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TtsProvider {
    // Both legacy placeholder selections used the native synthesizer.
    #[default]
    #[serde(alias = "none", alias = "custom")]
    System,
    Aliyun,
    OpenRouter,
    Volcengine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechModel {
    pub id: String,
    pub voice: Option<String>,
    pub format: String,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TtsProfile {
    pub api_key: String,
    pub model: Option<SpeechModel>,
}

impl std::fmt::Debug for TtsProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TtsProfile")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl TtsProvider {
    pub fn profile_key(self) -> Option<&'static str> {
        match self {
            Self::System => None,
            Self::Aliyun => Some("tts_aliyun"),
            Self::OpenRouter => Some("tts_openrouter"),
            Self::Volcengine => Some("tts_volcengine"),
        }
    }
}

/// Application configuration
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub version: u32,

    #[serde(default, with = "encoded_cookies")]
    pub cookies: Option<Cookies>,

    #[serde(default)]
    pub room: Option<RoomId>,

    #[serde(default)]
    pub login: bool,

    #[serde(default)]
    pub merge: bool,

    #[serde(default)]
    pub merge_rooms: Vec<RoomId>,

    #[serde(default)]
    pub always_on_top: bool,

    #[serde(default = "default_max_detail_entry")]
    pub max_detail_entry: usize,

    #[serde(default)]
    pub guard_effect: bool,

    #[serde(default)]
    pub level_effect: bool,

    #[serde(default = "default_opacity")]
    pub opacity: f32,

    #[serde(default)]
    pub lite_mode: bool,

    #[serde(default = "default_medal_display")]
    pub medal_display: bool,

    #[serde(default)]
    pub interact_display: bool,

    #[serde(default = "default_gift_display")]
    pub gift_display: bool,

    #[serde(default = "default_theme")]
    pub theme: String,

    #[serde(default = "default_font_size")]
    pub font_size: f32,

    #[serde(default)]
    pub plugin_list: Vec<String>,

    #[serde(default)]
    pub windows: HashMap<String, WindowConfig>,

    /// Serialized gpui-component DockArea layout for dashboard mode.
    #[serde(default)]
    pub dashboard_layout: Option<Value>,

    #[serde(default = "default_log_level")]
    pub log_level: String,

    #[serde(default = "default_max_danmu_count")]
    pub max_danmu_count: usize,

    #[serde(default)]
    pub tts_provider: TtsProvider,

    #[serde(default)]
    pub tts_aliyun: TtsProfile,
    #[serde(default)]
    pub tts_openrouter: TtsProfile,
    #[serde(default)]
    pub tts_volcengine: TtsProfile,

    #[serde(default)]
    pub tts_aliyun_app_key: String,

    #[serde(default)]
    pub tts_aliyun_access_key_id: String,

    #[serde(default)]
    pub tts_aliyun_access_key_secret: String,

    #[serde(default)]
    pub tts_custom_url: String,

    #[serde(default)]
    pub tts_enabled: bool,

    #[serde(default)]
    pub tts_gift_enabled: bool,

    #[serde(default)]
    pub tts_sc_enabled: bool,

    #[serde(default = "default_tts_volume")]
    pub tts_volume: f32,

    #[serde(default)]
    pub obs: crate::obs::ObsConfig,

    #[serde(default = "default_auto_update_check")]
    pub auto_update_check: bool,

    #[serde(default = "default_plugin_ws_port")]
    pub plugin_ws_port: u16,

    #[serde(default = "default_plugin_http_port")]
    pub plugin_http_port: u16,

    // Extra fields for extensibility
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

// Cookies, legacy provider keys and extension settings are private.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

fn default_auto_update_check() -> bool {
    true
}

fn default_plugin_ws_port() -> u16 {
    8081
}

fn default_plugin_http_port() -> u16 {
    8080
}

fn default_max_detail_entry() -> usize {
    100
}

fn default_log_level() -> String {
    "info".to_string()
}

pub const DANMU_COUNT_OPTIONS: [usize; 5] = [50, 100, 200, 500, 1000];

pub fn default_max_danmu_count() -> usize {
    200
}

fn default_opacity() -> f32 {
    1.0
}

fn default_medal_display() -> bool {
    true
}

fn default_gift_display() -> bool {
    true
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_font_size() -> f32 {
    14.0
}

fn default_tts_volume() -> f32 {
    1.0
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            cookies: None,
            room: None,
            login: false,
            merge: false,
            merge_rooms: Vec::new(),
            always_on_top: false,
            max_detail_entry: default_max_detail_entry(),
            guard_effect: false,
            level_effect: false,
            opacity: default_opacity(),
            lite_mode: false,
            medal_display: default_medal_display(),
            interact_display: false,
            gift_display: default_gift_display(),
            theme: default_theme(),
            font_size: default_font_size(),
            plugin_list: Vec::new(),
            windows: HashMap::new(),
            dashboard_layout: None,
            log_level: default_log_level(),
            max_danmu_count: default_max_danmu_count(),
            tts_provider: TtsProvider::System,
            tts_aliyun: TtsProfile::default(),
            tts_openrouter: TtsProfile::default(),
            tts_volcengine: TtsProfile::default(),
            tts_aliyun_app_key: String::new(),
            tts_aliyun_access_key_id: String::new(),
            tts_aliyun_access_key_secret: String::new(),
            tts_custom_url: String::new(),
            tts_enabled: false,
            tts_gift_enabled: false,
            tts_sc_enabled: false,
            tts_volume: default_tts_volume(),
            obs: Default::default(),
            auto_update_check: default_auto_update_check(),
            plugin_ws_port: default_plugin_ws_port(),
            plugin_http_port: default_plugin_http_port(),
            extra: HashMap::new(),
        }
    }
}

/// Configuration change event
#[derive(Debug, Clone)]
pub struct ConfigChangeEvent {
    pub key: String,
    pub value: Value,
}

fn setting_at<'a>(snapshot: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(snapshot, |v, part| v.get(part))
}

fn private_setting(key: &str) -> bool {
    let root = key.split('.').next().unwrap();
    // Only public TTS controls are safe; profiles and legacy settings
    // can contain provider keys, including on nested edits.
    match root {
        "cookies" | "obs" => true,
        "tts_provider" | "tts_enabled" | "tts_gift_enabled" | "tts_sc_enabled" | "tts_volume" => false,
        _ => root.starts_with("tts_"),
    }
}

/// Configuration store with persistence
#[derive(Clone)]
pub struct ConfigStore {
    inner: Arc<ConfigStoreInner>,
}

struct ConfigStoreInner {
    config: RwLock<Config>,
    config_path: PathBuf,
    recovery_backup: Option<PathBuf>,
    change_tx: broadcast::Sender<ConfigChangeEvent>,
}

/// All settings have serde defaults. On a schema error, validate each top-level
/// field independently using the same schema, including aliases and extra keys.
/// Keep groups such as OBS connection details together rather than combining
/// a recovered password with a default or otherwise invalid host.
fn recover_fields(bytes: &[u8]) -> Result<Config> {
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(bytes) else {
        return Ok(Config::default());
    };
    // Do not treat an out-of-range future version as a broken field.
    if let Some(version) = fields.get("version").and_then(Value::as_u64) {
        anyhow::ensure!(
            version <= u64::from(CONFIG_VERSION),
            "配置版本较新，请使用新版 JLiverTool 打开"
        );
    }
    fields.retain(|key, value| {
        let single = serde_json::json!({ (key): value });
        serde_json::from_value::<Config>(single).is_ok()
    });
    let mut config: Config = serde_json::from_value(Value::Object(fields))?;
    config.login = config.cookies.is_some();
    Ok(config)
}

fn load_config(path: &Path) -> Result<(Config, Option<PathBuf>)> {
    use std::io::Write;

    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Config::default(), None)),
        Err(e) => return Err(e.into()),
    };
    let (mut config, backup) = match serde_json::from_slice::<Config>(&bytes) {
        Ok(config) => (config, None),
        Err(_) => {
            let recovered = recover_fields(&bytes)?;
            // A window-bounds save can happen on the very first frame. Never
            // return a writable store until the original bytes are safe.
            let mut file = tempfile::Builder::new()
                .prefix("config-recovery-")
                .suffix(".bak")
                .tempfile_in(path.parent().context("Missing configuration directory")?)?;
            file.write_all(&bytes)?;
            file.as_file().sync_all()?;
            let (_, backup) = file.keep()?;
            warn!("Configuration recovered; backup: {backup:?}");
            (recovered, Some(backup))
        }
    };
    // Unversioned and v1 settings use serde defaults, legacy cookie objects
    // and TTS aliases. The next ordinary save writes the current format.
    anyhow::ensure!(
        config.version <= CONFIG_VERSION,
        "配置版本较新，请使用新版 JLiverTool 打开"
    );
    config.version = CONFIG_VERSION;
    Ok((config, backup))
}

impl ConfigStore {
    /// Create a new config store, loading from file if exists
    pub fn new() -> Result<Self> {
        let config_dir = directories::ProjectDirs::from("com", "jlivertool", "JLiverTool")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));

        std::fs::create_dir_all(&config_dir)?;

        Self::with_path(config_dir.join(CONFIG_FILENAME))
    }

    /// Create a config store with a custom path
    pub fn with_path(path: PathBuf) -> Result<Self> {
        info!("Loading config from {:?}", path);
        let (config, recovery_backup) = load_config(&path)?;
        let (change_tx, _) = broadcast::channel(100);

        Ok(Self {
            inner: Arc::new(ConfigStoreInner {
                config: RwLock::new(config),
                config_path: path,
                recovery_backup,
                change_tx,
            }),
        })
    }

    pub fn recovery_backup(&self) -> Option<&Path> {
        self.inner.recovery_backup.as_deref()
    }

    /// Get the entire config
    pub fn get_config(&self) -> Config {
        self.inner.config.read().clone()
    }

    /// Keep the OBS password in the private config, not in change notifications.
    pub fn set_obs(&self, obs: &crate::obs::ObsConfig) -> Result<()> {
        self.set("obs", obs)
    }

    /// Get a specific value by key (supports dot notation)
    pub fn get<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Option<T> {
        serde_json::from_value(self.get_value(key)?).ok()
    }

    /// Get a value as JSON Value
    pub fn get_value(&self, key: &str) -> Option<Value> {
        let config = self.inner.config.read();
        let value = serde_json::to_value(&*config).ok()?;
        setting_at(&value, key).cloned()
    }

    /// Set a value by key and persist
    pub fn set<T: Serialize>(&self, key: &str, value: T) -> Result<()> {
        self.set_many(&[(key, serde_json::to_value(value)?)])
    }

    /// Apply one settings command against the latest snapshot. Keep the writer
    /// through replacement and broadcast so cloned stores cannot race a save.
    pub fn set_many(&self, changes: &[(&str, Value)]) -> Result<()> {
        let mut config = self.inner.config.write();
        let mut draft = serde_json::to_value(&*config)?;
        for (index, &(key, ref value)) in changes.iter().enumerate() {
            anyhow::ensure!(
                !changes[..index].iter().any(|(other, _)| *other == key),
                "Duplicate setting path"
            );
            let mut parts = key.split('.');
            let leaf = parts.next_back().context("Invalid setting path")?;
            let mut parent = &mut draft;
            for part in parts {
                anyhow::ensure!(!part.is_empty(), "Invalid setting path");
                parent = parent.get_mut(part).context("Invalid setting path")?;
            }
            anyhow::ensure!(!leaf.is_empty(), "Invalid setting path");
            parent
                .as_object_mut()
                .context("Invalid setting path")?
                .insert(leaf.to_owned(), value.clone());
        }
        // Deserialization diagnostics can contain the supplied value.
        let candidate: Config = serde_json::from_value(draft)
            .map_err(|_| anyhow::anyhow!("Invalid configuration value"))?;
        anyhow::ensure!(candidate.version == CONFIG_VERSION, "Invalid configuration version");
        // Serde can drop unknown nested fields or canonicalize aliases. Only
        // notify about values that actually exist in the validated snapshot.
        let snapshot = serde_json::to_value(&candidate)?;
        let mut events = Vec::new();
        for &(key, _) in changes {
            let value = setting_at(&snapshot, key).context("Invalid setting path")?;
            if private_setting(key) {
                continue;
            }
            events.push(ConfigChangeEvent {
                key: key.to_owned(),
                value: value.clone(),
            });
        }
        self.persist(&candidate)?;
        *config = candidate;
        for event in events {
            let _ = self.inner.change_tx.send(event);
        }
        Ok(())
    }

    /// Save config to file
    pub fn save(&self) -> Result<()> {
        self.persist(&self.inner.config.read())
    }

    fn persist(&self, config: &Config) -> Result<()> {
        use std::io::Write;

        let content = serde_json::to_string_pretty(config)?;
        // The config contains provider keys. Replace it with a private file
        // (0600 on Unix), including when upgrading an existing installation.
        let mut file = tempfile::NamedTempFile::new_in(self.data_dir())?;
        file.write_all(content.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.inner.config_path)?;
        debug!("Config saved to {:?}", self.inner.config_path);
        Ok(())
    }

    /// Subscribe to config changes
    pub fn subscribe(&self) -> broadcast::Receiver<ConfigChangeEvent> {
        self.inner.change_tx.subscribe()
    }

    // Convenience methods for common config values

    /// Get cookies
    pub fn get_cookies(&self) -> Option<Cookies> {
        self.inner.config.read().cookies.clone()
    }

    /// Set cookies
    pub fn set_cookies(&self, cookies: Option<Cookies>) -> Result<()> {
        self.set_many(&[
            ("login", cookies.is_some().into()),
            ("cookies", serde_json::to_value(cookies)?),
        ])
    }

    /// Revoke local access before attempting to persist an account change.
    /// Even if the disk is unavailable, no later save may restore this session.
    pub fn forget_cookies(&self) {
        let mut config = self.inner.config.write();
        config.cookies = None;
        config.login = false;
    }

    /// Get current room
    pub fn get_room(&self) -> Option<RoomId> {
        self.inner.config.read().room.clone()
    }

    /// Set current room
    pub fn set_room(&self, room: RoomId) -> Result<()> {
        self.set("room", room)
    }

    /// Get opacity directly (avoids JSON serialization)
    pub fn get_opacity(&self) -> f32 {
        self.inner.config.read().opacity
    }

    /// Get font size directly (avoids JSON serialization)
    pub fn get_font_size(&self) -> f32 {
        self.inner.config.read().font_size
    }

    /// Get theme directly (avoids JSON serialization)
    pub fn get_theme(&self) -> String {
        self.inner.config.read().theme.clone()
    }

    /// Get lite mode directly (avoids JSON serialization)
    pub fn get_lite_mode(&self) -> bool {
        self.inner.config.read().lite_mode
    }

    /// Get medal display directly (avoids JSON serialization)
    pub fn get_medal_display(&self) -> bool {
        self.inner.config.read().medal_display
    }

    /// Get interact display directly (avoids JSON serialization)
    pub fn get_interact_display(&self) -> bool {
        self.inner.config.read().interact_display
    }

    /// Get guard effect directly (avoids JSON serialization)
    pub fn get_guard_effect(&self) -> bool {
        self.inner.config.read().guard_effect
    }

    /// Get level effect directly (avoids JSON serialization)
    pub fn get_level_effect(&self) -> bool {
        self.inner.config.read().level_effect
    }

    /// Get window config
    pub fn get_window_config(&self, window_type: WindowType) -> WindowConfig {
        let key = format!("{:?}", window_type).to_lowercase();
        self.inner
            .config
            .read()
            .windows
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    /// Set window config
    pub fn set_window_config(&self, window_type: WindowType, config: WindowConfig) -> Result<()> {
        let key = format!("{:?}", window_type).to_lowercase();
        self.set(&format!("windows.{key}"), config)
    }

    /// Get the serialized dashboard dock layout.
    pub fn get_dashboard_layout(&self) -> Option<Value> {
        self.inner.config.read().dashboard_layout.clone()
    }

    /// Persist the serialized dashboard dock layout.
    pub fn set_dashboard_layout(&self, layout: Value) -> Result<()> {
        self.set("dashboard_layout", layout)
    }

    /// Check if always on top is enabled
    pub fn is_always_on_top(&self) -> bool {
        self.inner.config.read().always_on_top
    }

    /// Set always on top
    pub fn set_always_on_top(&self, value: bool) -> Result<()> {
        self.set("always_on_top", value)
    }

    /// Check if merge rooms is enabled
    pub fn is_merge_enabled(&self) -> bool {
        self.inner.config.read().merge
    }

    /// Get merge rooms
    pub fn get_merge_rooms(&self) -> Vec<RoomId> {
        self.inner.config.read().merge_rooms.clone()
    }

    /// Get plugin list
    pub fn get_plugin_list(&self) -> Vec<String> {
        self.inner.config.read().plugin_list.clone()
    }

    /// Get the data directory path
    pub fn data_dir(&self) -> PathBuf {
        self.inner.config_path.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self::new().expect("Failed to create config store")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_validation_and_replace_failures_publish_nothing_until_retry() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        let store = ConfigStore::with_path(path.clone())?;
        store.set("extension", serde_json::json!({"keep": 42}))?;
        let before = std::fs::read(&path)?;
        let mut events = store.subscribe();
        for invalid in ["plugin_http_port", "theme.subkey", "missing.key", "obs.unknown"] {
            let error = store.set_many(&[
                ("plugin_ws_port", 9001.into()),
                (invalid, "private-value".into()),
            ]).unwrap_err();
            assert!(!format!("{error:#}").contains("private-value"));
        }
        assert_eq!(std::fs::read(&path)?, before);

        // A directory at the target fails at persist, even with elevated permissions.
        let original = dir.path().join("original");
        std::fs::rename(&path, &original)?;
        std::fs::create_dir(&path)?;
        let ports = [("plugin_ws_port", 9001.into()), ("plugin_http_port", 9000.into())];
        assert!(store.set_many(&ports).is_err());
        assert!(store.set("theme", "light").is_err());
        assert!(store.set_cookies(Some(Cookies::default())).is_err());
        assert!(store.set_obs(&crate::obs::ObsConfig {
            enabled: true, ..Default::default()
        }).is_err());
        assert!(store.set_room(RoomId::new(1, 2, 3)).is_err());
        assert!(store.set_always_on_top(true).is_err());
        assert!(store.set_window_config(WindowType::Main, WindowConfig::default()).is_err());
        assert!(store.set_dashboard_layout(serde_json::json!({"panel": 1})).is_err());
        assert_eq!(serde_json::to_vec_pretty(&store.get_config())?, before);
        assert!(events.try_recv().is_err());
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);

        std::fs::remove_dir(&path)?;
        std::fs::rename(&original, &path)?;
        store.clone().set("extension.keep", 43)?;
        assert_eq!(events.try_recv()?.key, "extension.keep");
        store.set_many(&ports)?;
        for (key, value) in ports {
            let event = events.try_recv()?;
            assert_eq!((event.key.as_str(), event.value), (key, value));
        }
        assert!(events.try_recv().is_err());
        let saved = ConfigStore::with_path(path)?.get_config();
        assert_eq!((saved.plugin_ws_port, saved.plugin_http_port), (9001, 9000));
        assert_eq!(saved.extra["extension"]["keep"], 43);
        assert_eq!(saved.theme, default_theme());
        Ok(())
    }

    #[test]
    fn cloned_writers_preserve_both_batches_and_keep_notifications_together() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        let store = ConfigStore::with_path(path.clone())?;
        let mut events = store.subscribe();
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| -> Result<()> {
            let other = store.clone();
            let writer = scope.spawn(|| {
                start.wait();
                store.set_many(&[("lite_mode", true.into()), ("gift_display", false.into())])
            });
            start.wait();
            other.set_many(&[("tts_enabled", true.into()), ("tts_sc_enabled", true.into())])?;
            writer.join().unwrap()
        })?;
        for _ in 0..2 {
            let first = events.try_recv()?.key;
            let second = events.try_recv()?.key;
            assert!(matches!(
                (first.as_str(), second.as_str()),
                ("lite_mode", "gift_display") | ("tts_enabled", "tts_sc_enabled")
            ));
        }
        let saved = ConfigStore::with_path(path)?.get_config();
        assert!(saved.lite_mode && !saved.gift_display && saved.tts_enabled && saved.tts_sc_enabled);
        Ok(())
    }

    #[test]
    fn private_settings_do_not_reach_subscribers_or_debug_output() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        let store = ConfigStore::with_path(path.clone())?;
        let mut events = store.subscribe();
        store.set_many(&[
            ("tts_openrouter", serde_json::json!({"api_key": "private-key"})),
            ("tts_aliyun_access_key_secret", "private-secret".into()),
            ("obs.connection.password", "private-password".into()),
            ("tts_enabled", true.into()),
        ])?;
        store.set("tts_volcengine.api_key", "private-key")?;
        store.set_cookies(Some(Cookies {
            sessdata: "private-cookie".into(), ..Default::default()
        }))?;
        assert_eq!(events.try_recv()?.key, "tts_enabled");
        assert_eq!(events.try_recv()?.key, "login");
        assert!(events.try_recv().is_err());
        let saved = ConfigStore::with_path(path)?.get_config();
        assert!(!format!("{saved:?}").contains("private-"));
        assert_eq!(saved.tts_openrouter.api_key, "private-key");
        assert_eq!(saved.obs.connection.password, "private-password");
        assert_eq!(saved.cookies.unwrap().sessdata, "private-cookie");
        Ok(())
    }

    #[test]
    fn invalid_fields_do_not_reset_unrelated_settings_on_first_window_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        let bytes = br#"{
            "version": 1, "font_size": "bad", "obs": false, "tts_provider": "custom",
            "max_danmu_count": 500, "extra_marker": true,
            "cookies": {"DedeUserID":"123", "DedeUserID__ckMd5":"", "Expires":"",
                        "SESSDATA":"fixture", "bili_jct":"fixture"}
        }"#;
        std::fs::write(&path, bytes)?;
        let store = ConfigStore::with_path(path.clone())?;
        let backup = store.recovery_backup().unwrap();
        assert_eq!(std::fs::read(&path)?, bytes);
        store.set_window_config(WindowType::Main, WindowConfig::default())?;
        assert_eq!(std::fs::read(backup)?, bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(backup.metadata()?.permissions().mode() & 0o077, 0);
        }
        let reopened = ConfigStore::with_path(path)?;
        assert!(reopened.recovery_backup().is_none());
        let config = reopened.get_config();
        assert_eq!(config.version, CONFIG_VERSION);
        assert_eq!(config.font_size, default_font_size());
        assert_eq!(config.max_danmu_count, 500);
        assert_eq!(config.extra["extra_marker"], true);
        assert_eq!(config.tts_provider, TtsProvider::System);
        assert_eq!(config.cookies.unwrap().user_id(), Some(123));
        Ok(())
    }

    #[test]
    fn corrupt_files_are_preserved_separately_including_invalid_utf8() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        let mut backups = Vec::new();
        for bytes in [b"{".as_slice(), b"\xff", b"null", b"[]"] {
            std::fs::write(&path, bytes)?;
            let store = ConfigStore::with_path(path.clone())?;
            backups.push((store.recovery_backup().unwrap().to_owned(), bytes));
            store.save()?;
        }
        for (backup, bytes) in backups {
            assert_eq!(std::fs::read(backup)?, bytes);
        }
        Ok(())
    }

    #[test]
    fn invalid_cookies_require_recovery_and_newer_versions_are_not_overwritten() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(CONFIG_FILENAME);
        std::fs::write(&path, r#"{"cookies":"???","login":true,"theme":"light"}"#)?;
        let store = ConfigStore::with_path(path.clone())?;
        assert!(store.recovery_backup().is_some());
        assert!(!store.get_config().login);
        assert_eq!(store.get_theme(), "light");
        for newer in [
            r#"{"version":99}"#,
            r#"{"version":99,"font_size":"changed"}"#,
            r#"{"version":4294967296}"#,
        ] {
            std::fs::write(&path, newer)?;
            assert!(ConfigStore::with_path(path.clone()).is_err());
            assert_eq!(std::fs::read_to_string(&path)?, newer);
        }
        Ok(())
    }

    #[test]
    fn legacy_tts_selections_keep_native_speech_and_unrelated_settings() {
        for old in ["none", "custom", "system"] {
            let config: Config = serde_json::from_value(serde_json::json!({
                "tts_provider": old, "tts_enabled": true, "tts_volume": 0.4
            })).unwrap();
            assert_eq!(config.tts_provider, TtsProvider::System);
            assert!(config.tts_enabled);
            assert_eq!(config.tts_volume, 0.4);
        }
    }

    #[test]
    fn tts_profile_roundtrips_privately() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILENAME);
        std::fs::write(&path, "{}").unwrap();
        let store = ConfigStore::with_path(path.clone()).unwrap();
        let profile = TtsProfile {
            api_key: "fixture".into(),
            model: Some(SpeechModel {
                id: "example/speech".into(), format: "mp3".into(), voice: None,
            }),
        };
        store.set("tts_openrouter", &profile).unwrap();
        store.set("tts_provider", TtsProvider::OpenRouter).unwrap();
        let saved = ConfigStore::with_path(path.clone()).unwrap().get_config();
        assert_eq!(saved.tts_provider, TtsProvider::OpenRouter);
        assert_eq!(saved.tts_openrouter.api_key, profile.api_key);
        assert_eq!(saved.tts_openrouter.model, profile.model);
        assert!(saved.tts_aliyun.api_key.is_empty());
        assert!(!format!("{:?}", saved.tts_openrouter).contains("fixture"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn gift_display_defaults_on_and_remembers_an_explicit_opt_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILENAME);
        assert!(Config::default().gift_display);

        std::fs::write(&path, r#"{"lite_mode":true}"#).unwrap();
        let store = ConfigStore::with_path(path.clone()).unwrap();
        assert!(store.get_config().gift_display);
        store.set("gift_display", false).unwrap();

        let saved = ConfigStore::with_path(path).unwrap().get_config();
        assert!(!saved.gift_display);
        assert!(saved.lite_mode);
    }
}
