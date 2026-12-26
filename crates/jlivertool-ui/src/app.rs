//! Application entry point

use crate::http::ImageHttpClient;
use crate::theme::update_gpui_component_theme;
use crate::tray::{TrayCommand, TrayManager};
use crate::views::MainView;
use gpui::*;
use gpui::component::init;
use gpui::component::Root;
use jlivertool_core::config::{ConfigStore, TtsProfile, TtsProvider, WindowConfig};
use jlivertool_core::tts::CatalogModel;
use jlivertool_core::database::Database;
use jlivertool_core::events::{ClearScope, Event, RoomOperation};
use jlivertool_core::types::WindowType;
use parking_lot::RwLock;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::Arc;

/// Captured at the UI action, before either command queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActionScope {
    pub session: u64,
    pub login: u64,
}

#[derive(Debug)]
pub enum RoomAction {
    SendDanmu { request_id: u64, message: String },
    UpdateRoomTitle(String),
    StartLive { area_v2: u64 },
    StopLive,
}

impl RoomAction {
    pub fn operation(&self) -> RoomOperation {
        match self {
            Self::SendDanmu { request_id, .. } => RoomOperation::SendDanmu { request_id: *request_id },
            Self::UpdateRoomTitle(_) => RoomOperation::UpdateRoomTitle,
            Self::StartLive { .. } => RoomOperation::StartLive,
            Self::StopLive => RoomOperation::StopLive,
        }
    }

    pub fn in_scope(self, scope: ActionScope) -> UiCommand {
        RoomCommand::Authenticated { login: scope.login, action: self }.in_session(scope.session)
    }
}

/// Public queries and local history only depend on the room session.
#[derive(Debug)]
pub enum RoomCommand {
    Authenticated { login: u64, action: RoomAction },
    FetchAudienceList { request_id: u64 },
    FetchGuardList { request_id: u64, page: u32 },
    ClearHistory(ClearScope),
}

impl RoomCommand {
    pub fn in_session(self, session: u64) -> UiCommand {
        UiCommand::Room { session, command: self }
    }
}

/// UI command that can be sent from UI to backend
#[derive(Debug)]
pub enum UiCommand {
    /// Request QR code login
    RequestQrLogin { request_id: u64 },
    /// Recheck the private credentials of a completed scan under a fresh ID.
    RetryQrVerification { previous_id: u64, request_id: u64 },
    CancelQrLogin { request_id: u64 },
    /// Accept a successful scan only if the UI still owns this request.
    ConfirmQrLogin { request_id: u64 },
    /// Request logout
    RequestLogout,
    /// Retry only the current session's local save or removal.
    RetryLoginPersistence { login: u64 },
    /// Load the authenticated creator center's category and gift catalog.
    FetchOnlineGiftTypes {
        request_id: u64,
        account_uid: u64,
    },
    /// Query received gifts for the authenticated account (never the watched room).
    QueryOnlineGifts {
        request_id: u64,
        account_uid: u64,
        begin: String,
        end: String,
        filter: jlivertool_core::bilibili::api::GiftStreamFilter,
    },
    /// Change room
    ChangeRoom { request_id: u64, room_id: u64 },
    Room { session: u64, command: RoomCommand },
    /// Update window display settings
    UpdateWindowSettings {
        lite_mode: bool,
        medal_display: bool,
        interact_display: bool,
        gift_display: bool,
        guard_effect: bool,
        level_effect: bool,
    },
    /// Update opacity setting
    UpdateOpacity(f32),
    /// Update theme setting
    UpdateTheme(String),
    /// Update font size setting
    UpdateFontSize(f32),
    /// Update always on top setting
    UpdateAlwaysOnTop(bool),
    /// Fetch user info by UID
    FetchUserInfo { uid: u64, request_id: u64 },
    /// Save window bounds
    SaveWindowBounds {
        window_type: WindowType,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// Save dashboard dock layout
    SaveDashboardLayout(serde_json::Value),
    /// Update TTS enabled settings
    UpdateTtsEnabled {
        danmu: bool,
        gift: bool,
        superchat: bool,
    },
    /// Update TTS volume
    UpdateTtsVolume(f32),
    /// Update TTS provider
    UpdateTtsProvider(TtsProvider),
    UpdateTtsProfile(TtsProvider, TtsProfile),
    FetchTtsModels {
        provider: TtsProvider,
        reply: tokio::sync::oneshot::Sender<Result<Vec<CatalogModel>, String>>,
    },
    /// Test TTS
    TestTts,
    /// Desktop-only control of the user's selected OBS input.
    Obs(jlivertool_core::obs::ObsCommand),
    /// Refresh plugins list
    RefreshPlugins,
    /// Import plugin from GitHub URL
    ImportPlugin(String),
    /// Open the currently loaded entry for the selected plugin
    OpenPlugin {
        plugin_id: String,
        plugin_path: std::path::PathBuf,
    },
    /// Remove a plugin by ID and path
    RemovePlugin {
        plugin_id: String,
        plugin_path: std::path::PathBuf,
    },
    /// Update advanced settings (max danmu count, log level)
    UpdateAdvancedSettings { max_danmu: usize, log_level: String },
    /// Open data folder
    OpenDataFolder,
    /// Check for updates
    CheckForUpdate,
    /// Download, verify and install the release confirmed by the user.
    DownloadAndInstallUpdate { version: String },
    /// Update auto-update check setting
    UpdateAutoUpdateCheck(bool),
    /// Update plugin server ports
    UpdatePluginPorts { ws_port: u16, http_port: u16 },
}

/// Wrapper for event receiver with a flag to indicate pending events
pub struct EventReceiver {
    pub rx: mpsc::Receiver<Event>,
    pub has_events: Arc<AtomicBool>,
}

impl EventReceiver {
    pub fn new(rx: mpsc::Receiver<Event>, has_events: Arc<AtomicBool>) -> Self {
        Self { rx, has_events }
    }
}

/// Run the GPUI application
pub fn run_app(
    event_rx: mpsc::Receiver<Event>,
    command_tx: mpsc::Sender<UiCommand>,
    database: Option<Arc<Database>>,
    config: Option<Arc<RwLock<ConfigStore>>>,
    has_events: Arc<AtomicBool>,
) {
    run_app_with_plugins(
        event_rx,
        command_tx,
        database,
        config,
        has_events,
        Vec::new(),
        None,
    );
}

/// Run the GPUI application with plugin info
pub fn run_app_with_plugins(
    event_rx: mpsc::Receiver<Event>,
    command_tx: mpsc::Sender<UiCommand>,
    database: Option<Arc<Database>>,
    config: Option<Arc<RwLock<ConfigStore>>>,
    has_events: Arc<AtomicBool>,
    plugins: Vec<crate::views::setting_view::PluginInfo>,
    ws_port: Option<u16>,
) {
    // Get saved window bounds for main window
    let main_window_config = config
        .as_ref()
        .map(|c| c.read().get_window_config(WindowType::Main))
        .unwrap_or_default();

    gpui::application().with_assets(crate::assets::UiAssets).run(move |cx| {
        // Initialize gpui-component
        init(cx);
        gpui::component::set_locale("zh-CN");

        // Configure gpui-component theme colors based on current theme
        update_gpui_component_theme(cx);

        // Setup HTTP client for loading remote images
        match ImageHttpClient::new() {
            Ok(http_client) => cx.set_http_client(http_client),
            Err(error) => tracing::error!("failed to create image HTTP client: {error:#}"),
        }

        // Create main window bounds - use saved or default
        let bounds = if main_window_config.width > 0 && main_window_config.height > 0 {
            Bounds::new(
                point(
                    px(main_window_config.x as f32),
                    px(main_window_config.y as f32),
                ),
                size(
                    px(main_window_config.width as f32),
                    px(main_window_config.height as f32),
                ),
            )
        } else {
            Bounds::centered(None, size(px(450.0), px(800.0)), cx)
        };

        cx.open_window(
            main_window_options(bounds),
            |window, cx| {
                // Create MainView
                let main_view = cx.new(|cx| {
                    let mut view = MainView::new(event_rx, command_tx, has_events, cx);
                    if let Some(db) = database {
                        view.set_database(db);
                    }
                    if let Some(cfg) = config {
                        view.set_config(cfg, cx);
                    }
                    // Set plugins if any
                    if !plugins.is_empty() {
                        view.set_plugins(plugins, cx);
                    }
                    // Set WebSocket port for plugin communication
                    if let Some(port) = ws_port {
                        view.set_ws_port(port, cx);
                    }
                    view
                });
                // Wrap with Root to support gpui-component Input
                cx.new(|cx| Root::new(main_view, window, cx))
            },
        )
        .unwrap();
    });
}

/// Run the GPUI application with plugin info and tray support
pub fn run_app_with_tray(
    event_rx: mpsc::Receiver<Event>,
    command_tx: mpsc::Sender<UiCommand>,
    database: Option<Arc<Database>>,
    config: Option<Arc<RwLock<ConfigStore>>>,
    has_events: Arc<AtomicBool>,
    plugins: Vec<crate::views::setting_view::PluginInfo>,
    ws_port: Option<u16>,
    http_port: Option<u16>,
    on_main_window_ready: impl FnOnce() + 'static,
) {
    // Get saved window bounds for main window
    let main_window_config = config
        .as_ref()
        .map(|c| c.read().get_window_config(WindowType::Main))
        .unwrap_or_default();

    let app = gpui::application().with_assets(crate::assets::UiAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(MacMainWindow::reopen);
    app.run(move |cx| {
        // Initialize gpui-component
        init(cx);
        gpui::component::set_locale("zh-CN");

        // Configure gpui-component theme colors based on current theme
        update_gpui_component_theme(cx);

        // Setup HTTP client for loading remote images
        match ImageHttpClient::new() {
            Ok(http_client) => cx.set_http_client(http_client),
            Err(error) => tracing::error!("failed to create image HTTP client: {error:#}"),
        }

        // Initialize tray icon AFTER GPUI has initialized (inside the event loop)
        // On Linux, GTK must be initialized before using tray-icon (which uses libappindicator)
        #[cfg(target_os = "linux")]
        {
            let _ = gtk::init();
        }

        let (tray_manager, tray_command_rx) = match TrayManager::new() {
            Ok((manager, rx)) => {
                tracing::info!("Tray icon initialized successfully");
                (Some(Arc::new(parking_lot::Mutex::new(manager))), Some(rx))
            }
            Err(e) => {
                tracing::warn!("Failed to initialize tray icon: {}", e);
                (None, None)
            }
        };

        // Clone tray_manager for use in the spawn task later
        let tray_manager_for_events = tray_manager.clone();

        // Create shared flag for opening settings from tray
        let pending_open_settings = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pending_open_settings_for_spawn = pending_open_settings.clone();

        // Create shared flag for click-through toggle from tray
        let pending_click_through = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pending_click_through_for_spawn = pending_click_through.clone();

        // Create main window bounds - use saved or default
        let bounds = if main_window_config.width > 0 && main_window_config.height > 0 {
            Bounds::new(
                point(
                    px(main_window_config.x as f32),
                    px(main_window_config.y as f32),
                ),
                size(
                    px(main_window_config.width as f32),
                    px(main_window_config.height as f32),
                ),
            )
        } else {
            Bounds::centered(None, size(px(450.0), px(800.0)), cx)
        };

        let window_handle = cx
            .open_window(
                main_window_options(bounds),
                |window, cx| {
                    #[cfg(target_os = "macos")]
                    MacMainWindow::install(window, cx, tray_manager.clone());

                    // Create MainView
                    let main_view = cx.new(|cx| {
                        let mut view = MainView::new(event_rx, command_tx.clone(), has_events, cx);
                        if let Some(db) = database {
                            view.set_database(db);
                        }
                        if let Some(cfg) = config {
                            view.set_config(cfg, cx);
                        }
                        // Set plugins if any
                        if !plugins.is_empty() {
                            view.set_plugins(plugins, cx);
                        }
                        // Set WebSocket port for plugin communication
                        if let Some(port) = ws_port {
                            view.set_ws_port(port, cx);
                        }
                        // Set HTTP port for plugin serving
                        if let Some(port) = http_port {
                            view.set_http_port(port, cx);
                        }
                        // Set tray manager
                        if let Some(ref tray) = tray_manager {
                            view.set_tray_manager(tray.clone());
                        }
                        // Set shared pending_open_settings flag
                        view.set_pending_open_settings_flag(pending_open_settings.clone());
                        // Set shared pending_click_through flag
                        view.set_pending_click_through_flag(pending_click_through.clone());
                        view
                    });

                    // Wrap with Root to support gpui-component Input
                    cx.new(|cx| Root::new(main_view, window, cx))
                },
            )
            .unwrap();

        on_main_window_ready();

        // Convert to AnyWindowHandle for use in async context
        let window_handle: AnyWindowHandle = window_handle.into();

        // Handle tray commands in a background task
        if let (Some(tray_rx), Some(tray_mgr)) = (tray_command_rx, tray_manager_for_events) {
            let command_tx_clone = command_tx.clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                use std::sync::atomic::Ordering;
                use std::time::Duration;
                // Read the native state after GPUI has finished opening the window.
                let _ = cx.update_window(window_handle, |_, window, _| {
                    sync_tray_window_visibility(window, &tray_mgr);
                });
                loop {
                    // Process tray menu events (this polls MenuEvent::receiver())
                    tray_mgr.lock().process_events();

                    // Check for tray commands
                    if let Ok(cmd) = tray_rx.try_recv() {
                        match cmd {
                            TrayCommand::ToggleWindow => {
                                if let Err(err) = cx.update_window(window_handle, |_, window, _| {
                                    let visible = crate::platform::is_window_visible(window);
                                    set_main_window_visible(window, !visible, Some(&tray_mgr));
                                }) {
                                    tracing::warn!(%err, "Could not toggle main window");
                                }
                            }
                            TrayCommand::OpenSettings => {
                                // Set the flag and show the window - MainView will open settings on next render
                                // The flag is checked in render(), but cx.spawn defers the actual
                                // window opening to after render completes (avoiding segfault)
                                pending_open_settings_for_spawn.store(true, Ordering::Relaxed);
                                let _ = cx.update(|cx| {
                                    if let Err(err) = cx.update_window(window_handle, |_, window, _| {
                                        set_main_window_visible(window, true, Some(&tray_mgr));
                                    }) {
                                        tracing::warn!(%err, "Could not show main window for settings");
                                    }
                                    // Trigger a refresh to process the flag - safe because cx.spawn
                                    // defers the actual window opening to after render
                                    cx.refresh_windows();
                                });
                            }
                            TrayCommand::StartLive(scope, area_v2) => {
                                let _ = command_tx_clone
                                    .send(RoomAction::StartLive { area_v2 }.in_scope(scope));
                            }
                            TrayCommand::StopLive(scope) => {
                                let _ = command_tx_clone.send(RoomAction::StopLive.in_scope(scope));
                            }
                            TrayCommand::ToggleClickThrough => {
                                let click_through = tray_mgr.lock().toggle_click_through();
                                pending_click_through_for_spawn.store(true, std::sync::atomic::Ordering::Relaxed);
                                let _ = cx.update(|cx| {
                                    let _ = cx.update_window(window_handle, |_, window, _cx| {
                                        crate::platform::set_window_click_through(window, click_through);
                                    });
                                    cx.refresh_windows();
                                });
                            }
                            TrayCommand::Quit => {
                                let _ = cx.update(|cx| {
                                    cx.quit();
                                });
                                break;
                            }
                        }
                    }
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                }
            })
            .detach();
        }
    });
}

#[cfg(target_os = "macos")]
struct MacMainWindow {
    handle: AnyWindowHandle,
    tray: Option<Arc<parking_lot::Mutex<TrayManager>>>,
}

#[cfg(target_os = "macos")]
impl Global for MacMainWindow {}

#[cfg(target_os = "macos")]
impl MacMainWindow {
    fn install(window: &Window, cx: &mut App, tray: Option<Arc<parking_lot::Mutex<TrayManager>>>) {
        cx.set_global(Self {
            handle: window.window_handle(),
            tray,
        });
        // macOS keeps the application running after the last window closes.
        // Keep MainView and its event receiver alive until an explicit quit.
        window.on_window_should_close(cx, |window, cx| {
            set_main_window_visible(window, false, cx.global::<Self>().tray.as_deref());
            false
        });
    }

    fn reopen(cx: &mut App) {
        let Some(main) = cx.try_global::<Self>() else {
            return;
        };
        if let Err(err) = cx.update_window(main.handle, |_, window, cx| {
            set_main_window_visible(window, true, cx.global::<Self>().tray.as_deref());
        }) {
            tracing::warn!(%err, "Could not reopen main window from Dock");
        }
    }
}

fn set_main_window_visible(
    window: &Window,
    visible: bool,
    tray: Option<&parking_lot::Mutex<TrayManager>>,
) {
    if visible {
        crate::platform::show_window(window);
    } else {
        crate::platform::hide_window(window);
    }
    if let Some(tray) = tray {
        sync_tray_window_visibility(window, tray);
    }
}

fn sync_tray_window_visibility(window: &Window, tray: &parking_lot::Mutex<TrayManager>) {
    // Read back the result: a native show/hide can fail or be unsupported.
    let visible = crate::platform::is_window_visible(window);
    tray.lock().update_window_visibility(visible);
}

fn main_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("JLiverTool".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        // On macOS only the status area, not the adjacent toolbar, handles titlebar gestures.
        app_owns_titlebar_drag: cfg!(target_os = "macos"),
        window_background: WindowBackgroundAppearance::Transparent,
        window_min_size: Some(size(px(350.0), px(200.0))),
        ..Default::default()
    }
}

/// Helper to create window bounds from WindowConfig or default
pub fn window_bounds_from_config(
    config: &WindowConfig,
    default_width: f32,
    default_height: f32,
    cx: &App,
) -> Bounds<Pixels> {
    if config.width > 0 && config.height > 0 {
        Bounds::new(
            point(px(config.x as f32), px(config.y as f32)),
            size(px(config.width as f32), px(config.height as f32)),
        )
    } else {
        Bounds::centered(None, size(px(default_width), px(default_height)), cx)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::MacMainWindow;
    use gpui::TestAppContext;

    #[gpui::test]
    fn native_close_keeps_the_same_main_window_for_reopen(cx: &mut TestAppContext) {
        let main = cx.add_empty_window();
        let handle = main.update(|window, cx| {
            // simulate_close returns false without a handler. Start with AppKit's
            // default so removing the interception fails this test.
            window.on_window_should_close(cx, |_, _| true);
            MacMainWindow::install(window, cx, None);
            window.window_handle()
        });
        let _secondary = main.cx.add_empty_window();
        for _ in 0..2 {
            assert!(!main.simulate_close());
            main.cx.update(|cx| {
                MacMainWindow::reopen(cx);
                assert_eq!(cx.global::<MacMainWindow>().handle, handle);
                assert_eq!(cx.windows().len(), 2);
            });
        }
    }
}
