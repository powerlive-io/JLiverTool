//! JLiverTool - Bilibili Live Tool
//!
//! A desktop application for viewing Bilibili live stream danmaku, gifts, and more.

// Hide console window on Windows in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
mod live_stress;
mod qr_login;
mod room_session;

use anyhow::Result;
use jlivertool_core::app_log;
use jlivertool_core::bilibili::api::{BiliApi, NavData};
use jlivertool_core::config::ConfigStore;
use jlivertool_core::database::Database;
use jlivertool_core::events::{Event, RoomEvent};
use jlivertool_core::messages::{
    CutOffMessage, DanmuMessage, EntryEffectMessage, GiftMessage, GuardMessage, InteractMessage,
    OnlineRankCountMessage, RoomChangeMessage, SuperChatMessage, WarningMessage,
};
use jlivertool_core::tts::{TtsEnabled, TtsManager, TtsMessage};
use jlivertool_core::types::{Cookies, MedalInfo, Sender};
use jlivertool_plugin::PluginManager;
use jlivertool_ui::{run_app_with_tray, PluginInfo, UiCommand};
use notify_rust::Notification;
use parking_lot::RwLock;
use room_session::RoomSession;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tracing::{error, info, warn};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, prelude::*, reload, EnvFilter, Registry};

/// Get the data directory for the application
fn get_data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "jlivertool", "JLiverTool")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

struct LogFilter(Option<reload::Handle<EnvFilter, Registry>>);

impl LogFilter {
    fn layer(rust_log: Option<&str>) -> (reload::Layer<EnvFilter, Registry>, Self) {
        // An explicit RUST_LOG owns the filter for the entire session.
        if let Some(filter) = rust_log
            .filter(|value| !value.trim().is_empty())
            .and_then(|value| EnvFilter::try_new(value).ok())
        {
            let (layer, _) = reload::Layer::new(filter);
            return (layer, Self(None));
        }

        // Keep config load warnings visible before we know the saved level.
        let (layer, handle) = reload::Layer::new(Self::app_filter("warn"));
        (layer, Self(Some(handle)))
    }

    fn app_filter(level: &str) -> EnvFilter {
        let level = level
            .parse::<tracing::Level>()
            .unwrap_or(tracing::Level::INFO);
        // Target directives match prefixes, including jlivertool_core, _ui and _plugin.
        EnvFilter::new(format!("error,jlivertool={level}"))
    }

    fn apply(&self, level: &str) {
        if let Some(handle) = &self.0 {
            if let Err(e) = handle.reload(Self::app_filter(level)) {
                error!("Failed to update log level: {e}");
            }
        }
    }
}

/// Initialize logging with both console and file output
fn init_logging(logs_dir: &Path) -> Result<(WorkerGuard, LogFilter)> {
    std::fs::create_dir_all(logs_dir)?;

    // Retention runs separately: prefix-based file limits can delete backups.
    let file_appender = tracing_appender::rolling::daily(logs_dir, app_log::LOG_FILENAME);
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    // Set up the subscriber with both console and file output
    let (layer, log_filter) = LogFilter::layer(std::env::var("RUST_LOG").ok().as_deref());

    tracing_subscriber::registry()
        .with(layer)
        .with(fmt::layer().with_writer(std::io::stdout))
        .with(fmt::layer().with_writer(non_blocking).with_ansi(false))
        .init();

    Ok((guard, log_filter))
}

/// Event sender wrapper that sets a flag when events are sent
/// Also broadcasts events to plugins if a plugin event sender is set
#[derive(Clone)]
struct EventSender {
    tx: mpsc::Sender<Event>,
    has_events: Arc<AtomicBool>,
    plugin_tx: Option<tokio::sync::broadcast::Sender<jlivertool_plugin::PluginEvent>>,
}

impl EventSender {
    fn new(tx: mpsc::Sender<Event>, has_events: Arc<AtomicBool>) -> Self {
        Self {
            tx,
            has_events,
            plugin_tx: None,
        }
    }

    fn with_plugin_sender(
        mut self,
        plugin_tx: tokio::sync::broadcast::Sender<jlivertool_plugin::PluginEvent>,
    ) -> Self {
        self.plugin_tx = Some(plugin_tx);
        self
    }

    fn send(&self, event: Event) -> Result<(), mpsc::SendError<Event>> {
        // Broadcast to plugins if sender is available
        if let Some(ref plugin_tx) = self.plugin_tx {
            if let Some(plugin_event) = jlivertool_plugin::PluginEvent::from_core_event(&event) {
                let _ = plugin_tx.send(plugin_event);
            }
        }

        #[cfg(test)]
        live_stress::record_enqueue();
        let result = self.tx.send(event);
        if result.is_ok() {
            self.has_events.store(true, Ordering::Relaxed);
        }
        result
    }
}

const MOCK_MESSAGES_FLAG: &str = "--mock-messages";

/// Tiny dependency-free PRNG used only by the opt-in message generator.
struct MockRng(u64);

impl MockRng {
    fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next() as usize) % len
    }
}

fn mock_sender(rng: &mut MockRng, sequence: u64) -> Sender {
    const NAMES: &[&str] = &[
        "测试用户",
        "一只路过的小猫咪",
        "JLiverTool 测试员",
        "用户名特别长用于测试换行",
        "Alice_2026",
    ];
    const MEDALS: &[&str] = &["测试", "轴伊", "开发", "长勋章名称"];

    Sender {
        uid: 10_000 + sequence,
        uname: NAMES[rng.index(NAMES.len())].to_string(),
        face: String::new(),
        medal_info: MedalInfo {
            medal_level: (rng.index(40) + 1) as u8,
            medal_name: MEDALS[rng.index(MEDALS.len())].to_string(),
            medal_color: 0x6154c1,
            medal_color_border: 0x6154c1,
            medal_color_start: 0x6154c1,
            medal_color_end: 0x6154c1,
            is_lighted: true,
            ..Default::default()
        },
    }
}

fn mock_event(rng: &mut MockRng, sequence: u64) -> RoomEvent {
    const DANMU_CONTENTS: &[&str] = &[
        "测试弹幕",
        "这是一条用于检查窗口宽度变化后换行是否正确的长弹幕消息",
        "短消息",
        "中英文 mixed content with BV1xx411c7mD and some more text",
        "今天天气不错，直播也很精彩！",
    ];
    const GIFT_NAMES: &[&str] = &[
        "辣条",
        "小花花",
        "一个名字特别特别长用于测试礼物消息换行的礼物",
        "梦幻城堡",
        "Super Gift 2026 Limited Edition",
    ];
    const SC_CONTENTS: &[&str] = &[
        "测试醒目留言",
        "这是一条比较长的醒目留言，用于验证多行内容在不同窗口宽度下的渲染效果。",
        "感谢开发这个工具！",
        "SC mixed with English words and BV1xx411c7mD",
    ];

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let sender = mock_sender(rng, sequence);

    match rng.index(3) {
        0 => RoomEvent::NewDanmu(DanmuMessage {
            sender,
            content: DANMU_CONTENTS[rng.index(DANMU_CONTENTS.len())].to_string(),
            is_generated: false,
            is_special: rng.index(5) == 0,
            is_mirror: false,
            emoji_content: None,
            side_index: -1,
            reply_uname: None,
        }),
        1 => {
            let paid = rng.index(4) != 0;
            RoomEvent::NewGift(GiftMessage {
                id: format!("mock-gift-{sequence}"),
                room: 0,
                gift_info: jlivertool_core::messages::GiftInfo {
                    id: sequence,
                    name: GIFT_NAMES[rng.index(GIFT_NAMES.len())].to_string(),
                    price: if paid { [1000, 5000, 30_000][rng.index(3)] } else { 0 },
                    coin_type: if paid { "gold" } else { "silver" }.to_string(),
                    img_basic: String::new(),
                    img_dynamic: String::new(),
                    gif: String::new(),
                    webp: String::new(),
                },
                sender,
                action: ["投喂", "赠送", "送出"][rng.index(3)].to_string(),
                num: [1, 2, 5, 10, 99][rng.index(5)],
                timestamp: now,
                archived: false,
            })
        }
        _ => RoomEvent::NewSuperChat(SuperChatMessage {
            id: format!("mock-sc-{sequence}"),
            room: 0,
            sender,
            message: SC_CONTENTS[rng.index(SC_CONTENTS.len())].to_string(),
            price: [30, 50, 100, 500][rng.index(4)],
            timestamp: now,
            start_time: now,
            end_time: now + 60,
            background_color: "#EDF5FF".to_string(),
            background_bottom_color: "#2A60B2".to_string(),
            archived: false,
        }),
    }
}

fn main() -> Result<()> {
    use jlivertool_core::update::install::{self, APPLY_UPDATE_FLAG, UPDATE_RESULT_FLAG};
    let arguments: Vec<_> = std::env::args_os().collect();
    if arguments.get(1).is_some_and(|arg| arg == APPLY_UPDATE_FLAG) {
        let manifest = arguments
            .get(2)
            .ok_or_else(|| anyhow::anyhow!("Missing update manifest"))?;
        return install::apply_update(std::path::Path::new(manifest));
    }
    let mock_messages_enabled = std::env::args().any(|arg| arg == MOCK_MESSAGES_FLAG);
    // Get data directory and initialize logging
    let data_dir = get_data_dir();
    std::fs::create_dir_all(&data_dir)?;

    // Initialize logging with file output
    // Keep the guard alive for the duration of the program
    let logs_dir = data_dir.join("logs");
    let (_log_guard, log_filter) = init_logging(&logs_dir)?;
    let config = ConfigStore::new().inspect_err(|e| {
        error!("Failed to load config: {e:#}");
        let _ = Notification::new()
            .summary("JLiverTool 无法安全加载配置")
            .body(&format!("原文件未被覆盖。请检查配置目录和应用版本。{e}"))
            .show();
    })?;
    if let Some(backup) = config.recovery_backup() {
        let _ = Notification::new()
            .summary("JLiverTool 配置异常")
            .body(&format!(
                "无法读取的设置已恢复默认值。原文件已备份至 {}，可能含有登录信息，请勿分享。",
                backup.display()
            ))
            .show();
    }
    log_filter.apply(&config.get_config().log_level);
    let config = Arc::new(RwLock::new(config));

    info!("========================================");
    info!("JLiverTool v{}", env!("CARGO_PKG_VERSION"));
    info!("OS: {} ({})", std::env::consts::OS, std::env::consts::ARCH);
    info!("Data directory: {:?}", data_dir);
    info!("========================================");

    // Create channels for communication
    let (event_tx, event_rx) = mpsc::channel::<Event>();
    let (command_tx, command_rx) = mpsc::channel::<UiCommand>();

    // Create flag for pending events (shared between sender and UI)
    let has_events = Arc::new(AtomicBool::new(false));
    let update = arguments
        .iter()
        .position(|arg| arg == UPDATE_RESULT_FLAG)
        .and_then(|index| arguments.get(index + 1))
        .map(PathBuf::from)
        .and_then(|path| match install::read_outcome(&path) {
            Ok(outcome) => Some((path, outcome)),
            Err(error) => {
                warn!("Failed to read update outcome: {error:#}");
                None
            }
        });
    let update_failed = update
        .as_ref()
        .is_some_and(|(_, outcome)| outcome.error.is_some());
    if let Some((_, outcome)) = &update {
        if let Some(error) = &outcome.error {
            let _ = event_tx.send(Event::UpdateInstallFailed {
                version: outcome.version.clone(),
                release_url: outcome.release_url.clone(),
                error: error.clone(),
            });
            has_events.store(true, Ordering::Relaxed);
        }
    }

    let api = BiliApi::new()?;

    // Initialize plugin manager (note: plugins are loaded but webview windows
    // need to be created separately due to thread safety constraints)
    let plugin_manager = Arc::new(parking_lot::Mutex::new(PluginManager::new()));
    let plugins_dir = config.read().data_dir().join("plugins");

    match plugin_manager.lock().scan_plugins_dir(&plugins_dir) {
        Ok(loaded) => {
            if !loaded.is_empty() {
                info!("Loaded {} plugins: {:?}", loaded.len(), loaded);
            }
        }
        Err(e) => {
            warn!("Failed to scan plugins directory: {}", e);
        }
    }
    // Convert plugins to UI-compatible format
    let ui_plugins: Vec<PluginInfo> = plugin_manager
        .lock()
        .get_plugins_with_paths()
        .into_iter()
        .map(|(meta, path)| PluginInfo {
            id: meta.id,
            name: meta.name,
            author: meta.author,
            desc: meta.desc,
            version: meta.version,
            enabled: true, // All loaded plugins are enabled by default
            path,
        })
        .collect();

    // Start WebSocket server for plugin communication (always start, even if no plugins yet)
    // Get configured ports from config
    let (configured_ws_port, configured_http_port) = {
        let cfg = config.read().get_config();
        (cfg.plugin_ws_port, cfg.plugin_http_port)
    };

    let (ws_port, http_port, plugin_event_tx) = {
        let plugin_manager_clone = plugin_manager.clone();
        let plugins_dir_clone = plugins_dir.clone();
        let (port_tx, port_rx) = std::sync::mpsc::channel::<
            Option<(
                u16,
                u16,
                tokio::sync::broadcast::Sender<jlivertool_plugin::PluginEvent>,
            )>,
        >();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to create tokio runtime for plugin WS server");

            runtime.block_on(async move {
                // Start the WebSocket server on configured port
                let ws_result = {
                    let mut pm = plugin_manager_clone.lock();
                    pm.start_ws_server_on_port(configured_ws_port).await
                };

                let ws_port = match ws_result {
                    Ok(port) => {
                        info!("Plugin WebSocket server started on port {}", port);
                        port
                    }
                    Err(e) => {
                        error!("Failed to start plugin WebSocket server: {}", e);
                        let _ = port_tx.send(None);
                        return;
                    }
                };

                // Start the HTTP server on configured port
                let http_result = {
                    let mut pm = plugin_manager_clone.lock();
                    pm.start_http_server_on_port(plugins_dir_clone, configured_http_port)
                        .await
                };

                let http_port = match http_result {
                    Ok(port) => {
                        info!("Plugin HTTP server started on port {}", port);
                        port
                    }
                    Err(e) => {
                        error!("Failed to start plugin HTTP server: {}", e);
                        let _ = port_tx.send(None);
                        return;
                    }
                };

                // Get the event sender
                let event_sender = {
                    let pm = plugin_manager_clone.lock();
                    pm.get_event_sender()
                };

                if let Some(sender) = event_sender {
                    let _ = port_tx.send(Some((ws_port, http_port, sender)));
                } else {
                    let _ = port_tx.send(None);
                }

                // Keep the runtime alive to maintain the servers
                loop {
                    tokio::time::sleep(tokio::time::Duration::from_secs(3600)).await;
                }
            });
        });
        // Wait for the ports and event sender to be available
        match port_rx.recv().unwrap_or(None) {
            Some((ws_port, http_port, sender)) => (Some(ws_port), Some(http_port), Some(sender)),
            None => (None, None, None),
        }
    };

    // Create event sender with optional plugin broadcasting
    let event_sender = {
        let sender = EventSender::new(event_tx.clone(), has_events.clone());
        if let Some(plugin_tx) = plugin_event_tx {
            sender.with_plugin_sender(plugin_tx)
        } else {
            sender
        }
    };

    if mock_messages_enabled {
        info!(
            "Mock message generator enabled via {}; emitting one random danmu/gift/SC per second",
            MOCK_MESSAGES_FLAG
        );
    }

    // Initialize database
    let db_path = config.read().data_dir().join("jlivertool.db");
    let database = Arc::new(Database::new(&db_path)?);
    info!("Database initialized at {:?}", db_path);

    // Initialize TTS manager
    let tts_manager = Arc::new(TtsManager::new());
    {
        let config_read = config.read();
        let cfg = config_read.get_config();
        let profile = cfg.tts_provider.profile_key().and_then(|k| config_read.get(k));
        tts_manager.set_source(cfg.tts_provider, profile.unwrap_or_default());
        tts_manager.set_enabled(TtsEnabled {
            danmu: cfg.tts_enabled,
            gift: cfg.tts_gift_enabled,
            superchat: cfg.tts_sc_enabled,
        });
        tts_manager.set_volume(cfg.tts_volume);
    }
    info!("TTS manager initialized");

    // Start command handler in separate thread
    let event_sender_clone = event_sender.clone();
    let config_clone = config.clone();
    let tts_clone = tts_manager.clone();
    let plugin_manager_clone = plugin_manager.clone();
    let db_clone_for_commands = database.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create tokio runtime");

        runtime.block_on(async move {
            tokio::spawn(app_log::maintain(logs_dir));
            handle_commands(
                command_rx,
                event_sender_clone,
                config_clone,
                api,
                tts_clone,
                plugin_manager_clone,
                db_clone_for_commands,
                mock_messages_enabled,
                log_filter,
            )
            .await;
        });
    });

    // Send initial config to UI
    {
        let config_read = config.read();
        let cfg = config_read.get_config();

        // Set initial theme
        jlivertool_ui::set_theme(&cfg.theme);

        let _ = event_sender.send(Event::ConfigLoaded {
            always_on_top: cfg.always_on_top,
            guard_effect: cfg.guard_effect,
            level_effect: cfg.level_effect,
            opacity: cfg.opacity,
            lite_mode: cfg.lite_mode,
            medal_display: cfg.medal_display,
            interact_display: cfg.interact_display,
            gift_display: cfg.gift_display,
            theme: cfg.theme.clone(),
            font_size: cfg.font_size,
            tts_enabled: cfg.tts_enabled,
            tts_gift_enabled: cfg.tts_gift_enabled,
            tts_sc_enabled: cfg.tts_sc_enabled,
            tts_volume: cfg.tts_volume,
            max_danmu_count: cfg.max_danmu_count,
            log_level: cfg.log_level.clone(),
            auto_update_check: cfg.auto_update_check,
        });

        // Auto-check for updates on startup if enabled
        if cfg.auto_update_check && !update_failed {
            let event_tx = event_sender.clone();
            let current_version = env!("CARGO_PKG_VERSION").to_string();
            std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("Failed to create tokio runtime");

                runtime.block_on(async move {
                    match jlivertool_core::check_for_update(&current_version).await {
                        Ok(update_info) => {
                            let _ = event_tx.send(Event::UpdateCheckResult {
                                has_update: update_info.has_update,
                                current_version: update_info.current_version,
                                latest_version: update_info.latest_version,
                                release_url: update_info.release_url,
                                error: None,
                            });
                        }
                        Err(e) => {
                            tracing::warn!("Auto update check failed: {}", e);
                        }
                    }
                });
            });
        }
    }

    // Run UI on main thread with tray support
    // Tray icon is now initialized inside the GPUI event loop to avoid conflicts
    run_app_with_tray(
        event_rx,
        command_tx,
        Some(database),
        Some(config),
        has_events,
        ui_plugins,
        ws_port,
        http_port,
        move || {
            if let Some((path, outcome)) = update {
                if let Err(error) = install::acknowledge_startup(&path) {
                    warn!("Failed to acknowledge application startup: {error:#}");
                } else if outcome.error.is_none() {
                    info!("Update installed successfully: v{}", outcome.version);
                }
            }
        },
    );

    Ok(())
}

/// One watch value binds the incarnation, HTTP credentials and socket identity.
/// Saved credentials are private to verification until it succeeds.
#[derive(Clone)]
struct Login {
    id: u64,
    api: BiliApi,
    pending_save: Option<AccountSave>,
}

#[derive(Clone)]
enum AccountSave {
    Login(Cookies),
    Clear,
}

impl AccountSave {
    fn cookies(&self) -> Option<Cookies> {
        match self {
            Self::Login(cookies) => Some(cookies.clone()),
            Self::Clear => None,
        }
    }
}

impl Login {
    fn guest(api: BiliApi) -> Self {
        Self { id: 0, api, pending_save: None }
    }

    // Called under the watch writer so startup, QR confirmation and logout
    // commit in the same order to the client, config and UI. No network I/O.
    fn replace(
        &mut self,
        account: Option<qr_login::Account>,
        config: &RwLock<ConfigStore>,
        events: &EventSender,
    ) {
        let (cookies, user_info) = account.map(qr_login::Account::into_parts).unzip();
        let save = cookies.map_or(AccountSave::Clear, AccountSave::Login);
        self.id += 1;
        self.api.set_cookies(save.cookies());
        if matches!(save, AccountSave::Clear) {
            config.write().forget_cookies();
        }
        self.pending_save = Some(save);
        let _ = events.send(Event::LoginStatusChanged {
            login: self.id,
            logged_in: self.api.live_identity().is_some(),
            user_info,
        });
        self.persist(config, events, false);
    }

    fn persist(&mut self, config: &RwLock<ConfigStore>, events: &EventSender, retry: bool) {
        let Some(save) = &self.pending_save else { return };
        if let Err(e) = config.write().set_cookies(save.cookies()) {
            warn!("Failed to persist account change: {e}");
        } else {
            self.pending_save = None;
        }
        if retry || self.pending_save.is_some() {
            let _ = events.send(Event::LoginPersistence {
                login: self.id,
                saved: self.pending_save.is_none(),
            });
        }
    }
}

fn retry_login_persistence(
    login: &watch::Sender<Login>,
    id: u64,
    config: &RwLock<ConfigStore>,
    events: &EventSender,
) {
    // Serialize with account changes but don't reconnect the socket or
    // repeat remote logout. A later transition supersedes this write.
    login.send_if_modified(|current| {
        if current.id == id {
            current.persist(config, events, true);
        }
        false
    });
}

fn finish_initial_login(
    login: &watch::Sender<Login>,
    config: &RwLock<ConfigStore>,
    events: &EventSender,
    cookies: Cookies,
    result: Result<NavData>,
) {
    login.send_if_modified(|current| {
        if current.id != 0 {
            return false; // A newer login or logout won while nav was in flight.
        }
        let account = match result {
            Ok(nav) => qr_login::Account::verified(cookies, nav),
            Err(e) => {
                // Remain anonymous, but keep saved cookies for a future retry.
                warn!("Failed to verify login: {e}");
                return false;
            }
        };
        current.replace(account, config, events);
        true
    });
}

fn update_advanced_settings(
    config: &ConfigStore,
    max_danmu: usize,
    log_level: &str,
    log_filter: &LogFilter,
) {
    if let Err(e) = config.set_many(&[
        ("max_danmu_count", max_danmu.into()),
        ("log_level", log_level.into()),
    ]) {
        error!("Failed to save advanced settings: {e}");
        return;
    }
    log_filter.apply(log_level);
}

/// Finish the local transition in command order. The remote task only owns
/// the old session, so it can't clear or publish over a subsequent login.
fn logout<F>(
    config: &RwLock<ConfigStore>,
    login: &watch::Sender<Login>,
    events: &EventSender,
    revoke: impl FnOnce(BiliApi) -> F + Send + 'static,
) -> tokio::task::JoinHandle<()>
where
    F: std::future::Future<Output = Result<()>> + Send,
{
    let mut previous = None;
    login.send_modify(|current| {
        previous = Some(current.api.clone());
        current.replace(None, config, events);
    });
    let previous = previous.expect("send_modify runs synchronously");
    info!("Logged out locally");

    tokio::spawn(async move {
        if let Err(e) = revoke(previous).await {
            warn!("Logout API failed: {}", e);
        }
    })
}

/// Handle UI commands
async fn handle_commands(
    command_rx: mpsc::Receiver<UiCommand>,
    event_tx: EventSender,
    config: Arc<RwLock<ConfigStore>>,
    api: BiliApi,
    tts_manager: Arc<TtsManager>,
    plugin_manager: Arc<parking_lot::Mutex<PluginManager>>,
    database: Arc<Database>,
    mock_messages_enabled: bool,
    log_filter: LogFilter,
) {
    let (switch_tx, switch_rx) = watch::channel((0, 0));
    let (room_tx, room_rx) = tokio_mpsc::unbounded_channel();
    let (login, login_rx) = watch::channel(Login::guest(api.clone()));
    let session = RoomSession::new(
        event_tx.clone(),
        config.clone(),
        login_rx,
        database,
        tts_manager.clone(),
    );
    tokio::spawn(session.run(switch_rx, room_rx, mock_messages_enabled));
    if let Some(mut cookies) = config.read().get_cookies() {
        let login = login.clone();
        let mut startup = login.subscribe();
        let config = config.clone();
        let events = event_tx.clone();
        tokio::spawn(async move {
            cookies.ensure_buvid3();
            let api = api.with_cookies(cookies.clone());
            tokio::select! {
                biased;
                _ = startup.changed() => (),
                result = api.nav() => finish_initial_login(&login, &config, &events, cookies, result),
            }
        });
    }
    let mut qr_login = qr_login::QrLogin::default();
    let mut gift_query_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut gift_types_task: Option<tokio::task::JoinHandle<()>> = None;
    let update_running = Arc::new(AtomicBool::new(false));
    let (obs_tx, obs_rx) = tokio_mpsc::unbounded_channel();
    let obs_events = event_tx.clone();
    tokio::spawn(jlivertool_core::obs::run(
        config.read().clone(),
        obs_rx,
        move |state| { let _ = obs_events.send(Event::ObsState(state)); },
    ));
    while let Ok(command) = command_rx.recv() {
        match command {
            UiCommand::Obs(command) => {
                let _ = obs_tx.send(command);
            }
            UiCommand::FetchOnlineGiftTypes {
                request_id,
                account_uid,
            } => {
                if let Some(task) = gift_types_task.take() {
                    task.abort();
                }
                let api = login.borrow().api.clone();
                let event_tx = event_tx.clone();
                gift_types_task = Some(tokio::spawn(async move {
                    let result = async {
                        let nav = tokio::time::timeout(Duration::from_secs(30), api.nav())
                            .await
                            .map_err(|_| anyhow::anyhow!("验证登录状态超时，请稍后重试"))??;
                        if !nav.is_login || nav.mid != Some(account_uid) {
                            anyhow::bail!("登录状态已失效或账号已变更，请重新登录后查询");
                        }
                        api.get_gift_types().await
                    }
                    .await
                    .map_err(|error: anyhow::Error| error.to_string());
                    let _ = event_tx.send(Event::OnlineGiftTypesFetched {
                        request_id,
                        account_uid,
                        result,
                    });
                }));
            }
            UiCommand::QueryOnlineGifts {
                request_id,
                account_uid,
                begin,
                end,
                filter,
            } => {
                if let Some(task) = gift_query_task.take() {
                    task.abort();
                }
                let api = login.borrow().api.clone();
                let event_tx = event_tx.clone();
                gift_query_task = Some(tokio::spawn(async move {
                    let result = async {
                        let nav = tokio::time::timeout(Duration::from_secs(30), api.nav())
                            .await
                            .map_err(|_| anyhow::anyhow!("验证登录状态超时，请稍后重试"))??;
                        if !nav.is_login || nav.mid != Some(account_uid) {
                            anyhow::bail!("登录状态已失效或账号已变更，请重新登录后查询");
                        }
                        api.get_received_gifts(&begin, &end, &filter).await
                    }
                    .await
                    .map_err(|error: anyhow::Error| error.to_string());
                    let _ = event_tx.send(Event::OnlineGiftsFetched {
                        request_id,
                        account_uid,
                        result,
                    });
                }));
            }
            UiCommand::RequestQrLogin { request_id } => {
                qr_login.start(request_id, login.borrow().api.clone(), event_tx.clone(), None);
            }
            UiCommand::RetryQrVerification { previous_id, request_id } => {
                if let Some(cookies) = qr_login.take_retry(previous_id).await {
                    let api = login.borrow().api.clone();
                    qr_login.start(request_id, api, event_tx.clone(), Some(cookies));
                }
            }
            UiCommand::CancelQrLogin { request_id } => {
                qr_login.cancel(request_id);
            }
            UiCommand::ConfirmQrLogin { request_id } => {
                let Some(account) = qr_login.confirm(request_id).await else {
                    continue;
                };
                login.send_modify(|current| {
                    current.replace(Some(account), &config, &event_tx);
                });
            }
            UiCommand::RequestLogout => {
                qr_login.abort();
                if let Some(task) = gift_types_task.take() {
                    task.abort();
                }
                if let Some(task) = gift_query_task.take() {
                    task.abort();
                }
                logout(&config, &login, &event_tx, |previous| async move {
                    previous.logout().await
                });
            }
            UiCommand::RetryLoginPersistence { login: id } => {
                retry_login_persistence(&login, id, &config, &event_tx);
            }
            UiCommand::ChangeRoom { request_id, room_id } => {
                if switch_tx.send((request_id, room_id)).is_err() {
                    let _ = event_tx.send(Event::RoomSwitchFinished { request_id, success: false });
                }
            }
            UiCommand::Room { session, command } => {
                if let Err(error) = room_tx.send((session, command)) {
                    use jlivertool_ui::app::RoomCommand;
                    let (_, command) = error.0;
                    let failure = match command {
                        RoomCommand::Authenticated { login, action } => RoomEvent::ActionFinished {
                            login,
                            operation: action.operation(),
                            success: false,
                        },
                        RoomCommand::FetchAudienceList { request_id } => {
                            RoomEvent::AudienceListFailed { request_id }
                        }
                        RoomCommand::FetchGuardList { request_id, page } => {
                            RoomEvent::GuardListFailed { request_id, page }
                        }
                        RoomCommand::ClearHistory(scope) => RoomEvent::DataClearFailed(scope),
                    };
                    let _ = event_tx.send(failure.in_session(session));
                }
            }
            UiCommand::UpdateWindowSettings {
                lite_mode,
                medal_display,
                interact_display,
                gift_display,
                guard_effect,
                level_effect,
            } => {
                info!(
                    "Updating window settings: lite_mode={lite_mode}, medal_display={medal_display}, interact_display={interact_display}, gift_display={gift_display}, guard_effect={guard_effect}, level_effect={level_effect}"
                );

                if let Err(e) = config.write().set_many(&[
                    ("lite_mode", lite_mode.into()),
                    ("medal_display", medal_display.into()),
                    ("interact_display", interact_display.into()),
                    ("gift_display", gift_display.into()),
                    ("guard_effect", guard_effect.into()),
                    ("level_effect", level_effect.into()),
                ]) {
                    error!("Failed to save window settings: {e}");
                }
            }
            UiCommand::UpdateOpacity(opacity) => {
                info!("Updating opacity to {}", opacity);

                let config_write = config.write();
                if let Err(e) = config_write.set("opacity", opacity) {
                    error!("Failed to save opacity: {}", e);
                }
            }
            UiCommand::UpdateTheme(theme) => {
                info!("Updating theme to {}", theme);

                let config_write = config.write();
                if let Err(e) = config_write.set("theme", &theme) {
                    error!("Failed to save theme: {}", e);
                } else {
                    jlivertool_ui::set_theme(&theme);
                }
            }
            UiCommand::UpdateFontSize(font_size) => {
                info!("Updating font size to {}", font_size);

                let config_write = config.write();
                if let Err(e) = config_write.set("font_size", font_size) {
                    error!("Failed to save font_size: {}", e);
                }
            }
            UiCommand::UpdateAlwaysOnTop(always_on_top) => {
                info!("Updating always on top to {}", always_on_top);

                let config_write = config.write();
                if let Err(e) = config_write.set("always_on_top", always_on_top) {
                    error!("Failed to save always_on_top: {}", e);
                }
            }
            UiCommand::FetchUserInfo { uid, request_id } => {
                let api_read = login.borrow().api.clone();
                let event_tx = event_tx.clone();

                tokio::spawn(async move {
                    let result = api_read.get_user_info(uid).await.map_err(|e| {
                        error!("Failed to fetch user info for {}: {}", uid, e);
                    });
                    let _ = event_tx.send(Event::UserInfoFetched { uid, request_id, result });
                });
            }
            UiCommand::SaveWindowBounds {
                window_type,
                x,
                y,
                width,
                height,
            } => {
                let window_config = jlivertool_core::config::WindowConfig {
                    x,
                    y,
                    width,
                    height,
                };
                if let Err(e) = config.write().set_window_config(window_type, window_config) {
                    error!("Failed to save window bounds: {}", e);
                }
            }
            UiCommand::SaveDashboardLayout(layout) => {
                if let Err(e) = config.write().set_dashboard_layout(layout) {
                    error!("Failed to save dashboard layout: {}", e);
                }
            }
            UiCommand::UpdateTtsEnabled {
                danmu,
                gift,
                superchat,
            } => {
                info!(
                    "Updating TTS enabled: danmu={}, gift={}, superchat={}",
                    danmu, gift, superchat
                );
                if let Err(e) = config.write().set_many(&[
                    ("tts_enabled", danmu.into()),
                    ("tts_gift_enabled", gift.into()),
                    ("tts_sc_enabled", superchat.into()),
                ]) {
                    error!("Failed to save TTS switches: {e}");
                    continue;
                }
                tts_manager.set_enabled(TtsEnabled {
                    danmu,
                    gift,
                    superchat,
                });
            }
            UiCommand::UpdateTtsVolume(volume) => {
                info!("Updating TTS volume to {}", volume);
                if let Err(e) = config.write().set("tts_volume", volume) {
                    error!("Failed to save tts_volume: {}", e);
                } else {
                    tts_manager.set_volume(volume);
                }
            }
            UiCommand::UpdateTtsProvider(provider) => {
                let store = config.read();
                if let Err(e) = store.set("tts_provider", provider) {
                    error!("Failed to save tts_provider: {}", e);
                    continue;
                }
                let profile = provider.profile_key().and_then(|k| store.get(k));
                tts_manager.set_source(provider, profile.unwrap_or_default());
            }
            UiCommand::UpdateTtsProfile(provider, profile) => {
                let Some(key) = provider.profile_key() else { continue };
                let store = config.read();
                if let Err(e) = store.set(key, &profile) {
                    error!("Failed to save TTS profile: {e}");
                    continue;
                }
                if store.get("tts_provider") == Some(provider) {
                    tts_manager.set_source(provider, profile);
                }
            }
            UiCommand::FetchTtsModels { provider, mut reply } => {
                let profile: Option<jlivertool_core::config::TtsProfile> =
                    provider.profile_key().and_then(|k| config.read().get(k));
                if let Some(profile) = profile {
                    tokio::spawn(async move {
                        tokio::select! {
                            _ = reply.closed() => {}
                            result = jlivertool_core::tts::list_models(provider, &profile.api_key) => {
                                let _ = reply.send(result.map_err(|e| format!("{e:#}")));
                            }
                        }
                    });
                }
            }
            UiCommand::TestTts => {
                info!("Testing TTS");
                tts_manager.test();
            }
            UiCommand::RefreshPlugins => {
                info!("Refreshing plugins list");
                let plugins_dir = config.read().data_dir().join("plugins");
                info!("Plugins directory: {:?}", plugins_dir);

                // Rescan plugins directory
                let pm = plugin_manager.lock();
                // Clear existing plugins and rescan
                pm.clear_plugins();
                match pm.scan_plugins_dir(&plugins_dir) {
                    Ok(loaded) => {
                        info!("Refreshed plugins: {:?}", loaded);
                    }
                    Err(e) => {
                        warn!("Failed to scan plugins directory: {}", e);
                    }
                }

                // Send updated plugin list to UI
                let plugin_events: Vec<jlivertool_core::events::PluginInfoEvent> = pm
                    .get_plugins_with_paths()
                    .into_iter()
                    .map(|(meta, path)| jlivertool_core::events::PluginInfoEvent {
                        id: meta.id,
                        name: meta.name,
                        author: meta.author,
                        desc: meta.desc,
                        version: meta.version,
                        path,
                    })
                    .collect();
                info!("Sending {} plugins to UI", plugin_events.len());

                let _ = event_tx.send(Event::PluginsRefreshed {
                    plugins: plugin_events,
                });
            }
            UiCommand::ImportPlugin(github_url) => {
                info!("Importing plugin from GitHub: {}", github_url);
                let plugins_dir = config.read().data_dir().join("plugins");
                let pm = plugin_manager.clone();
                let event_tx = event_tx.clone();
                let download = pm.lock().download_plugin_from_github(github_url, plugins_dir);

                tokio::spawn(async move {
                    match download.await {
                        Ok(staged) => {
                            let mut pm = pm.lock();
                            match pm.install_plugin(staged) {
                                Ok(plugin_id) => {
                                    info!("Successfully imported plugin: {}", plugin_id);
                                    let _ = event_tx.send(Event::PluginImportResult {
                                        success: true,
                                        message: format!("插件 {} 导入成功", plugin_id),
                                    });

                                    // Refresh plugins list
                                    let plugin_events: Vec<
                                        jlivertool_core::events::PluginInfoEvent,
                                    > = pm
                                        .get_plugins_with_paths()
                                        .into_iter()
                                        .map(|(meta, path)| {
                                            jlivertool_core::events::PluginInfoEvent {
                                                id: meta.id,
                                                name: meta.name,
                                                author: meta.author,
                                                desc: meta.desc,
                                                version: meta.version,
                                                path,
                                            }
                                        })
                                        .collect();
                                    let _ = event_tx.send(Event::PluginsRefreshed {
                                        plugins: plugin_events,
                                    });
                                }
                                Err(e) => {
                                    error!("Failed to load plugin: {}", e);
                                    let _ = event_tx.send(Event::PluginImportResult {
                                        success: false,
                                        message: format!("加载插件失败: {}", e),
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            error!("Failed to download plugin: {}", e);
                            let _ = event_tx.send(Event::PluginImportResult {
                                success: false,
                                message: format!("下载失败: {}", e),
                            });
                        }
                    }
                });
            }
            UiCommand::RemovePlugin {
                plugin_id,
                plugin_path,
            } => {
                info!("Removing plugin: {} at {:?}", plugin_id, plugin_path);
                let pm = plugin_manager.lock();

                match pm.remove_plugin(&plugin_id, &plugin_path) {
                    Ok(()) => {
                        info!("Successfully removed plugin: {}", plugin_id);

                        // Send updated plugin list to UI
                        let plugin_events: Vec<jlivertool_core::events::PluginInfoEvent> = pm
                            .get_plugins_with_paths()
                            .into_iter()
                            .map(|(meta, path)| jlivertool_core::events::PluginInfoEvent {
                                id: meta.id,
                                name: meta.name,
                                author: meta.author,
                                desc: meta.desc,
                                version: meta.version,
                                path,
                            })
                            .collect();
                        let _ = event_tx.send(Event::PluginsRefreshed {
                            plugins: plugin_events,
                        });
                    }
                    Err(e) => {
                        error!("Failed to remove plugin: {}", e);
                    }
                }
            }
            UiCommand::UpdateAdvancedSettings {
                max_danmu,
                log_level,
            } => {
                info!(
                    "Updating advanced settings: max_danmu={}, log_level={}",
                    max_danmu, log_level
                );
                update_advanced_settings(&config.write(), max_danmu, &log_level, &log_filter);
            }
            UiCommand::OpenDataFolder => {
                info!("Opening data folder");
                let data_dir = config.read().data_dir();
                // Open the folder using the system's default file manager
                #[cfg(target_os = "macos")]
                {
                    let _ = std::process::Command::new("open").arg(&data_dir).spawn();
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("explorer")
                        .arg(&data_dir)
                        .spawn();
                }
                #[cfg(target_os = "linux")]
                {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(&data_dir)
                        .spawn();
                }
            }
            UiCommand::CheckForUpdate => {
                if update_running.load(Ordering::Acquire) { continue; }
                info!("Checking for updates...");
                let event_tx = event_tx.clone();
                let current_version = env!("CARGO_PKG_VERSION").to_string();
                tokio::spawn(async move {
                    match jlivertool_core::check_for_update(&current_version).await {
                        Ok(update_info) => {
                            let _ = event_tx.send(Event::UpdateCheckResult {
                                has_update: update_info.has_update,
                                current_version: update_info.current_version,
                                latest_version: update_info.latest_version,
                                release_url: update_info.release_url,
                                error: None,
                            });
                        }
                        Err(e) => {
                            let _ = event_tx.send(Event::UpdateCheckResult {
                                has_update: false,
                                current_version,
                                latest_version: String::new(),
                                release_url: String::new(),
                                error: Some(e.to_string()),
                            });
                        }
                    }
                });
            }
            UiCommand::DownloadAndInstallUpdate { version } => {
                if update_running.swap(true, Ordering::AcqRel) { continue; }
                let running = update_running.clone();
                let event_tx = event_tx.clone();
                tokio::spawn(async move {
                    let result = async {
                        let prepared = jlivertool_core::update::install::prepare_update(&version, |progress| {
                            let _ = event_tx.send(Event::UpdateInstallProgress(progress));
                        }).await?;
                        tokio::task::spawn_blocking(move || prepared.launch()).await??;
                        Ok::<(), anyhow::Error>(())
                    }.await;
                    match result {
                        Ok(()) => { let _ = event_tx.send(Event::UpdateReadyToRestart); }
                        Err(error) => {
                            error!("Update failed: {error:#}");
                            running.store(false, Ordering::Release);
                            let _ = event_tx.send(Event::UpdateInstallFailed {
                                version, release_url: String::new(), error: format!("{error:#}"),
                            });
                        }
                    }
                });
            }
            UiCommand::UpdateAutoUpdateCheck(enabled) => {
                info!("Updating auto update check setting: {}", enabled);
                if let Err(e) = config.write().set("auto_update_check", enabled) {
                    error!("Failed to save auto_update_check: {}", e);
                }
            }
            UiCommand::UpdatePluginPorts { ws_port, http_port } => {
                info!("Updating plugin ports: WS={}, HTTP={}", ws_port, http_port);
                if let Err(e) = config.write().set_many(&[
                    ("plugin_ws_port", ws_port.into()),
                    ("plugin_http_port", http_port.into()),
                ]) {
                    error!("Failed to save plugin ports: {e}");
                }
            }
        }
    }
}

/// Handle incoming WebSocket message
fn handle_message(
    cmd: &str,
    body: &serde_json::Value,
    room_id: u64,
    login: u64,
    session: &RoomSession,
    database: &Arc<Database>,
    tts_manager: &Arc<TtsManager>,
) {
    let base_cmd = cmd.split(':').next().unwrap_or(cmd);

    match base_cmd {
        "DANMU_MSG" => {
            if let Some(mut danmu) = DanmuMessage::from_raw(body, None) {
                danmu.is_mirror = false;
                // Store in database (only non-generated messages)
                if !danmu.is_generated {
                    #[cfg(test)]
                    let started = std::time::Instant::now();
                    if let Err(e) = database.insert_danmu(room_id, &danmu) {
                        warn!("Failed to store danmu: {}", e);
                    }
                    #[cfg(test)]
                    live_stress::record_write(started);
                }
                // TTS for danmu
                tts_manager.speak(TtsMessage::danmu(&danmu.sender.uname, &danmu.content));
                session.publish(RoomEvent::NewDanmu(danmu));
            }
        }
        "DANMU_MSG_MIRROR" => {
            if let Some(mut danmu) = DanmuMessage::from_raw(body, None) {
                danmu.is_mirror = true;
                // Store in database (only non-generated messages)
                if !danmu.is_generated {
                    if let Err(e) = database.insert_danmu(room_id, &danmu) {
                        warn!("Failed to store danmu: {}", e);
                    }
                }
                // TTS for danmu
                tts_manager.speak(TtsMessage::danmu(&danmu.sender.uname, &danmu.content));
                session.publish(RoomEvent::NewDanmu(danmu));
            }
        }
        "SEND_GIFT" => {
            if let Some(gift) = GiftMessage::from_raw(body, room_id) {
                emit_gift(gift, session, database, tts_manager);
            }
        }
        "SEND_GIFT_V2" => {
            for gift in GiftMessage::from_raw_v2(body, room_id) {
                emit_gift(gift, session, database, tts_manager);
            }
        }
        "USER_TOAST_MSG" => {
            if let Some(guard) = GuardMessage::from_raw(body, room_id) {
                match database.insert_guard(&guard) {
                    Ok(false) => return,
                    Ok(true) => {}
                    Err(e) => warn!("Failed to store guard: {}", e),
                }
                info!(
                    "New guard: {} x{} (¥{:.2})",
                    jlivertool_core::types::guard_level_name(guard.guard_level),
                    guard.num,
                    guard.price as f64 / 1000.0
                );
                session.publish(RoomEvent::NewGuard(guard));
            }
        }
        "SUPER_CHAT_MESSAGE" => {
            if let Some(sc) = SuperChatMessage::from_raw(body, room_id) {
                #[cfg(test)]
                let started = std::time::Instant::now();
                match database.insert_superchat(&sc) {
                    Ok(false) => return,
                    Ok(true) => {}
                    Err(e) => warn!("Failed to store superchat: {}", e),
                }
                #[cfg(test)]
                live_stress::record_write(started);
                info!("New superchat: ¥{}", sc.price);
                // TTS for superchat
                tts_manager.speak(TtsMessage::superchat(
                    &sc.sender.uname,
                    sc.price,
                    &sc.message,
                ));
                session.publish(RoomEvent::NewSuperChat(sc));
            }
        }
        "INTERACT_WORD" => {
            if let Some(interact) = InteractMessage::from_raw(body) {
                session.publish(RoomEvent::NewInteract(interact));
            }
        }
        "ENTRY_EFFECT" => {
            if let Some(entry) = EntryEffectMessage::from_raw(body) {
                session.publish(RoomEvent::NewEntryEffect(entry));
            }
        }
        "ROOM_CHANGE" => {
            if let Some(room_change) = RoomChangeMessage::from_raw(body) {
                info!(
                    "Room changed: title={}, area={}/{}",
                    room_change.title, room_change.parent_area_name, room_change.area_name
                );
                session.publish_room_change(login, RoomEvent::RoomChange(room_change));
            }
        }
        "ONLINE_RANK_COUNT" | "ONLINE_RANK_V2" => {
            if let Some(rank) = OnlineRankCountMessage::from_raw(body) {
                session.publish(RoomEvent::UpdateOnline { count: rank.count });
            }
        }
        "LIVE" => {
            session.publish_room_change(login, RoomEvent::LiveStart);
        }
        "PREPARING" => {
            session.publish_room_change(login, RoomEvent::LiveEnd);
        }
        "WARNING" => {
            if let Some(warning) = WarningMessage::from_raw(body) {
                warn!("Received warning: {}", warning.msg);
                // Show system notification
                if let Err(e) = Notification::new()
                    .summary("直播警告")
                    .body(&warning.msg)
                    .show()
                {
                    error!("Failed to show warning notification: {}", e);
                }
                session.publish(RoomEvent::Warning(warning));
            }
        }
        "CUT_OFF" => {
            if let Some(cutoff) = CutOffMessage::from_raw(body) {
                info!("Received cutoff: {}", cutoff.msg);
                // Show system notification
                if let Err(e) = Notification::new()
                    .summary("直播切断")
                    .body(&cutoff.msg)
                    .show()
                {
                    error!("Failed to show cutoff notification: {}", e);
                }
                session.publish(RoomEvent::CutOff(cutoff));
            }
        }
        // Gift-related cmds we currently ignore — log to detect protocol shifts.
        "COMBO_SEND" | "POPULARITY_RED_POCKET_NEW" | "POPULARITY_RED_POCKET_WINNER_LIST" => {
            tracing::debug!("Unhandled gift-related WS cmd={base_cmd}");
        }
        _ => {
            if base_cmd.contains("GIFT") || base_cmd.contains("COMBO") {
                tracing::debug!("Unhandled gift-like WS cmd={base_cmd}");
            }
        }
    }
}

fn emit_gift(
    gift: GiftMessage,
    session: &RoomSession,
    database: &Arc<Database>,
    tts_manager: &Arc<TtsManager>,
) {
    #[cfg(test)]
    let started = std::time::Instant::now();
    match database.insert_gift(&gift) {
        Ok(false) => return,
        Ok(true) => {}
        Err(e) => warn!("Failed to store gift: {}", e),
    }
    #[cfg(test)]
    live_stress::record_write(started);
    info!(
        "New gift: id={} x{} ({}, price={})",
        gift.gift_info.id, gift.num, gift.gift_info.coin_type, gift.gift_info.price
    );
    tts_manager.speak(TtsMessage::gift(
        &gift.sender.uname,
        &gift.gift_info.name,
        gift.num,
    ));
    session.publish(RoomEvent::NewGift(gift));
}

#[cfg(test)]
mod logging_tests {
    use super::*;

    fn capture(rust_log: Option<&str>, run: impl FnOnce(&LogFilter)) -> String {
        let output = tempfile::NamedTempFile::new().unwrap();
        let (layer, filter) = LogFilter::layer(rust_log);
        let subscriber = tracing_subscriber::registry().with(layer).with(
            fmt::layer()
                .without_time()
                .with_ansi(false)
                .with_target(false)
                .with_level(false)
                .with_writer(output.reopen().unwrap()),
        );
        tracing::subscriber::with_default(subscriber, || run(&filter));
        std::fs::read_to_string(output.path()).unwrap()
    }

    fn emit_events() {
        tracing::debug!(target: "jlivertool_core::api", "core");
        info!(target: "jlivertool_ui", "ui");
        warn!(target: "jlivertool_plugin", "plugin");
        error!("app");
        warn!(target: "dependency", "external");
    }

    #[test]
    fn gift_parse_log_keeps_field_diagnostics_without_payloads() {
        let body = serde_json::json!({"data": {
            "uid": 42, "uname": "private-account", "giftId": "private-payload"
        }});
        let output = capture(None, |filter| {
            filter.apply("info");
            assert!(GiftMessage::from_raw(&body, 1).is_none());
            assert!(GiftMessage::from_raw_v2(&body, 1).is_empty());
        });
        assert!(output.contains("giftId"));
        assert!(output.contains("SEND_GIFT_V2"));
        assert!(output.contains("pb"));
        assert!(!output.contains("private-"));
    }

    #[test]
    fn saved_level_and_live_settings_filter_the_same_callsites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        ConfigStore::with_path(path.clone())
            .unwrap()
            .set("log_level", "error")
            .unwrap();

        let output = capture(None, |filter| {
            warn!(target: "jlivertool_core::config", "startup");
            let config = ConfigStore::with_path(path.clone()).unwrap();
            filter.apply(&config.get_config().log_level);
            emit_events();
            update_advanced_settings(&config, 500, "debug", filter);
            emit_events();
        });
        assert_eq!(output, "startup\napp\ncore\nui\nplugin\napp\n");
        let saved = ConfigStore::with_path(path).unwrap().get_config();
        assert_eq!(saved.log_level, "debug");
        assert_eq!(saved.max_danmu_count, 500);
    }

    #[test]
    fn invalid_setting_falls_back_to_info_and_can_be_changed_to_warn() {
        let output = capture(Some(""), |filter| {
            filter.apply("debug,dependency=trace");
            emit_events();
            filter.apply("warn");
            emit_events();
        });
        assert_eq!(output, "ui\nplugin\napp\nplugin\napp\n");
    }

    #[test]
    fn rust_log_overrides_startup_and_live_levels() {
        let output = capture(Some("warn,jlivertool_core=debug"), |filter| {
            filter.apply("error");
            emit_events();
            filter.apply("debug");
            emit_events();
        });
        assert_eq!(output, "core\nplugin\napp\nexternal\n".repeat(2));
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;

    fn cookies(uid: u64, session: &str) -> Cookies {
        Cookies {
            dede_user_id: uid.to_string(),
            sessdata: session.into(),
            bili_jct: "csrf".into(),
            buvid3: format!("device-{uid}"),
            ..Cookies::default()
        }
    }

    fn nav(logged_in: bool) -> Result<NavData> {
        Ok(serde_json::from_value(serde_json::json!({"isLogin": logged_in, "mid": 1}))?)
    }

    #[test]
    fn unsaved_login_can_retry_without_replacing_the_session() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let parent = dir.path().join("missing");
        let path = parent.join("config.json");
        let config = RwLock::new(ConfigStore::with_path(path.clone())?);
        let (tx, rx) = mpsc::channel();
        let events = EventSender::new(tx, Arc::default());
        let (login, mut changes) = watch::channel(Login::guest(BiliApi::default()));
        login.send_modify(|current| {
            current.replace(Some(verified(2)), &config, &events);
        });
        assert_eq!(changes.borrow_and_update().api.live_identity(), Some((2, "device-2")));
        assert!(matches!(rx.try_recv()?, Event::LoginStatusChanged {
            login: 1, logged_in: true, ..
        }));
        assert!(matches!(rx.try_recv()?, Event::LoginPersistence { login: 1, saved: false }));
        assert!(config.read().get_cookies().is_none());
        std::fs::create_dir(parent)?;
        config.read().set("theme", "light")?;
        assert!(ConfigStore::with_path(path.clone())?.get_cookies().is_none());
        retry_login_persistence(&login, 1, &config, &events);
        assert!(matches!(rx.try_recv()?, Event::LoginPersistence { login: 1, saved: true }));
        assert!(!changes.has_changed()?);
        let saved = ConfigStore::with_path(path)?.get_config();
        assert_eq!(saved.theme, "light");
        assert_eq!(saved.cookies.unwrap().sessdata, "new");
        Ok(())
    }

    #[tokio::test]
    async fn failed_logout_forgets_credentials_and_retries_only_the_current_clear() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let parent = dir.path().join("config");
        let offline = dir.path().join("offline");
        std::fs::create_dir(&parent)?;
        let path = parent.join("config.json");
        let store = ConfigStore::with_path(path.clone())?;
        let config = RwLock::new(store.clone());
        let (tx, rx) = mpsc::channel();
        let events = EventSender::new(tx, Arc::default());
        let (login, mut changes) = watch::channel(Login::guest(BiliApi::default()));
        finish_initial_login(&login, &config, &events, cookies(1, "old"), nav(true));
        assert!(matches!(rx.try_recv()?, Event::LoginStatusChanged { login: 1, .. }));
        std::fs::rename(&parent, &offline)?;
        logout(&config, &login, &events, |old| async move {
            assert_eq!(old.live_identity(), Some((1, "device-1")));
            Ok(())
        }).await?;
        assert!(changes.borrow_and_update().api.live_identity().is_none());
        assert!(!store.get_config().login);
        assert!(store.get_cookies().is_none());
        assert!(matches!(rx.try_recv()?, Event::LoginStatusChanged {
            login: 2, logged_in: false, ..
        }));
        assert!(matches!(rx.try_recv()?, Event::LoginPersistence { login: 2, saved: false }));
        retry_login_persistence(&login, 2, &config, &events);
        assert!(matches!(rx.try_recv()?, Event::LoginPersistence { login: 2, saved: false }));
        std::fs::rename(&offline, &parent)?;
        assert!(ConfigStore::with_path(path.clone())?.get_cookies().is_some());
        retry_login_persistence(&login, 1, &config, &events);
        assert!(rx.try_recv().is_err());
        retry_login_persistence(&login, 2, &config, &events);
        assert!(matches!(rx.try_recv()?, Event::LoginPersistence { login: 2, saved: true }));
        assert!(ConfigStore::with_path(path.clone())?.get_cookies().is_none());
        assert!(!changes.has_changed()?);

        // An unrelated writer may recover before the user presses retry.
        store.set_cookies(Some(cookies(1, "old")))?;
        std::fs::rename(&parent, &offline)?;
        login.send_modify(|current| current.replace(None, &config, &events));
        std::fs::rename(&offline, &parent)?;
        store.set_always_on_top(true)?;
        let saved = ConfigStore::with_path(path)?.get_config();
        assert!(saved.always_on_top);
        assert!(!saved.login && saved.cookies.is_none());
        Ok(())
    }

    fn verified(uid: u64) -> qr_login::Account {
        let nav = NavData { is_login: true, mid: Some(uid), ..Default::default() };
        qr_login::Account::verified(cookies(uid, "new"), nav).unwrap()
    }

    #[test]
    fn startup_rejects_a_saved_session_for_a_different_identity() {
        let dir = tempfile::tempdir().unwrap();
        let config = RwLock::new(ConfigStore::with_path(dir.path().join("config.json")).unwrap());
        let saved = cookies(2, "saved");
        config.write().set_cookies(Some(saved.clone())).unwrap();
        let (tx, rx) = mpsc::channel();
        let events = EventSender::new(tx, Arc::default());
        let (login, _) = watch::channel(Login::guest(BiliApi::default()));
        finish_initial_login(&login, &config, &events, saved, nav(true));
        assert!(login.borrow().api.live_identity().is_none());
        assert!(config.read().get_cookies().is_none());
        assert!(matches!(rx.try_recv(), Ok(Event::LoginStatusChanged {
            login: 1, logged_in: false, user_info: None
        })));
    }

    #[test]
    fn startup_verification_cannot_replace_or_clear_a_later_login_or_logout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let config = RwLock::new(ConfigStore::with_path(path.clone()).unwrap());
        let (tx, rx) = mpsc::channel();
        let events = EventSender::new(tx, Arc::default());
        let (login, _) = watch::channel(Login::guest(BiliApi::default()));
        let saved = cookies(1, "saved");
        config.write().set_cookies(Some(saved.clone())).unwrap();
        let finish = |result| finish_initial_login(&login, &config, &events, saved.clone(), result);
        finish(Err(anyhow::anyhow!("offline")));
        assert!(login.borrow().api.live_identity().is_none());
        assert_eq!(config.read().get_cookies().unwrap().sessdata, "saved");
        assert!(rx.try_recv().is_err());

        login.send_modify(|current| {
            current.replace(Some(verified(2)), &config, &events);
        });
        finish(nav(true));
        finish(nav(false));
        assert_eq!(login.borrow().api.live_identity(), Some((2, "device-2")));
        assert_eq!(ConfigStore::with_path(path.clone()).unwrap().get_cookies().unwrap().sessdata, "new");
        assert!(matches!(rx.try_recv(), Ok(Event::LoginStatusChanged { login: 1, logged_in: true, .. })));
        login.send_modify(|current| { current.replace(None, &config, &events); });
        finish(nav(true));
        assert!(login.borrow().api.live_identity().is_none());
        assert!(ConfigStore::with_path(path).unwrap().get_cookies().is_none());
        assert!(matches!(rx.try_recv(), Ok(Event::LoginStatusChanged { login: 2, logged_in: false, .. })));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn slow_remote_logout_does_not_delay_local_logout_or_revert_new_login() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let config = RwLock::new(ConfigStore::with_path(path.clone()).unwrap());
        let old = cookies(1, "old");
        config.write().set_cookies(Some(old.clone())).unwrap();
        let (login, _) = watch::channel(Login::guest(BiliApi::default()));
        let (tx, rx) = mpsc::channel();
        let events = EventSender::new(tx, Arc::default());
        finish_initial_login(&login, &config, &events, old, nav(true));
        assert!(matches!(rx.try_recv(), Ok(Event::LoginStatusChanged { login: 1, logged_in: true, .. })));
        let (started, running) = tokio::sync::oneshot::channel();
        let (release, pending) = tokio::sync::oneshot::channel();
        let remote = logout(&config, &login, &events, |_| async move {
            started.send(()).unwrap();
            pending.await.unwrap();
            anyhow::bail!("remote logout timed out")
        });

        running.await.unwrap();
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::LoginStatusChanged {
                login: 2,
                logged_in: false,
                user_info: None
            })
        ));
        assert!(ConfigStore::with_path(path.clone())
            .unwrap()
            .get_cookies()
            .is_none());
        assert!(!remote.is_finished());

        login.send_modify(|current| {
            current.replace(Some(verified(1)), &config, &events);
        });
        assert!(matches!(rx.try_recv(), Ok(Event::LoginStatusChanged { login: 3, logged_in: true, .. })));
        release.send(()).unwrap();
        remote.await.unwrap();
        let saved = ConfigStore::with_path(path).unwrap().get_cookies().unwrap();
        assert_eq!(saved.sessdata, "new");
        assert!(rx.try_recv().is_err());
    }
}
