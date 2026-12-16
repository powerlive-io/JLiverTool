//! The regular window, dashboard and mobile viewer share these panel renderers.
mod content_rendering;
mod danmu_list_item;
mod emoji_image;
mod feed;
mod gift_card;
mod panel;
mod superchat_card;
mod username;
pub(super) use superchat_card::superchat_card;
pub(super) use gift_card::GiftRecord;
pub use content_rendering::{render_content_with_links, DisplayMessage};
pub(crate) use feed::DanmuFeed;
pub(crate) use panel::{PanelSnapshot, RecordEdit, RecordUpdate, ViewerUpdate};
use content_rendering::DanmuRowOptions;
use danmu_list_item::DanmuListItemView;
#[cfg(target_family = "wasm")]
type UserPopupTarget = ();
#[cfg(target_family = "wasm")]
mod web;

#[cfg(not(target_family = "wasm"))]
mod event_processing;
#[cfg(not(target_family = "wasm"))]
mod mobile_window;
#[cfg(not(target_family = "wasm"))]
mod mute_indicator;
#[cfg(not(target_family = "wasm"))]
mod render;
#[cfg(test)]
mod tests;
#[cfg(not(target_family = "wasm"))]
mod user_info_card;
#[cfg(not(target_family = "wasm"))]
type UserPopupTarget = Option<WeakEntity<MainView>>;
#[cfg(not(target_family = "wasm"))]
use user_info_card::{SelectedUser, UserInfoCard};

#[cfg(not(target_family = "wasm"))]
use crate::{
    app::{ActionScope, RoomAction, RoomCommand, UiCommand}, components::update_dialog::UpdateDialog, tray::{TrayManager, TrayState},
    views::{setting_view::SettingsData, AudienceView, DashboardView, DashboardViews, GiftView,
        SettingView, StatisticsView, SuperChatView},
};
#[cfg(not(target_family = "wasm"))]
use gpui::*;
#[cfg(not(target_family = "wasm"))]
use jlivertool_core::{database::Database, events::{ClearScope, Event, RoomOperation}, types::RoomId};
#[cfg(not(target_family = "wasm"))]
use std::{
    cell::{Cell, RefCell}, path::PathBuf, rc::Rc,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc}, time::Duration,
};

/// Per-test GPUI timestamps, in FIFO order. No sampling or extra event fields.
#[cfg(feature = "live-test")]
#[derive(Default)]
pub struct LiveTimings {
    pub dequeued: std::cell::RefCell<Vec<std::time::Instant>>,
    pub visible: std::cell::RefCell<Vec<std::time::Instant>>,
}

#[cfg(feature = "live-test")]
impl gpui::Global for LiveTimings {}

/// Available commands for the command autocomplete
#[cfg(not(target_family = "wasm"))]
pub const AVAILABLE_COMMANDS: &[(&str, &str)] = &[
    ("/title", "修改直播间标题"),
    ("/bye", "关闭直播"),
    ("/debug", "sc/gift/guard/danmu [条数] [内容]"),
];

#[cfg(not(target_family = "wasm"))]
fn command_matches(prefix: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    AVAILABLE_COMMANDS.iter().copied().filter(move |(name, _)| name.starts_with(prefix))
}

#[cfg(not(target_family = "wasm"))]
fn complete_command(name: &str) -> String {
    match name {
        "/title" | "/debug" => format!("{name} "),
        _ => name.to_owned(),
    }
}

/// An optional integer token after the type counts independent previews, not
/// the quantity or price of an individual event.
#[cfg(not(target_family = "wasm"))]
fn debug_batch(args: &str) -> Option<(usize, &str)> {
    let args = args.trim();
    let (first, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let digits = first.strip_prefix(['+', '-']).unwrap_or(first);
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        let count = first.parse::<usize>().ok()?;
        (1..=200).contains(&count).then_some((count, rest.trim_start()))
    } else {
        Some((1, args))
    }
}

/// One outstanding send. The composer remains editable independently.
#[cfg(not(target_family = "wasm"))]
struct DanmuDraft {
    request_id: u64,
    text: String,
    failed: bool,
}

/// Main window view state
#[cfg(not(target_family = "wasm"))]
pub struct MainView {
    event_rx: mpsc::Receiver<Event>,
    command_tx: mpsc::Sender<UiCommand>,
    room_session: u64,
    room: Option<RoomId>,
    room_title: String,
    live_status: u8,
    area_id: u64,
    online_count: u64,
    connected: bool,
    // Settings view entity
    setting_view: Entity<SettingView>,
    // Gift view entity
    gift_view: Entity<GiftView>,
    // SuperChat view entity
    superchat_view: Entity<SuperChatView>,
    // Statistics view entity
    statistics_view: Entity<StatisticsView>,
    // Audience view entity
    audience_view: Entity<AudienceView>,
    // Shared by the regular and dashboard layouts
    feed: Entity<DanmuFeed>,
    mobile_share: Option<(crate::mobile_share::MobileShare, [Subscription; 3])>,
    mobile_window: Option<AnyWindowHandle>,
    // Database reference for statistics
    database: Option<Arc<Database>>,
    // Config store reference for window bounds
    config: Option<Arc<parking_lot::RwLock<jlivertool_core::config::ConfigStore>>>,
    // Window opacity
    opacity: f32,
    row_options: DanmuRowOptions,
    // Window display settings
    interact_display: bool,
    guard_effect: bool,
    level_effect: bool,
    // Always on top
    always_on_top: bool,
    // Flag to apply always_on_top on next render
    pending_always_on_top: Option<bool>,
    // Click-through mode
    click_through: bool,
    // Pending click-through change from tray (Arc for thread-safe sharing)
    pending_click_through: Arc<AtomicBool>,
    // Window handles for single-instance windows
    settings_window: Option<AnyWindowHandle>,
    mute_indicator: Option<WindowHandle<mute_indicator::MuteIndicator>>,
    gift_window: Option<AnyWindowHandle>,
    superchat_window: Option<AnyWindowHandle>,
    statistics_window: Option<AnyWindowHandle>,
    audience_window: Option<AnyWindowHandle>,
    dashboard_view: Option<Entity<DashboardView>>,
    // Input state for danmu input (lazily initialized)
    input_state: Option<Entity<gpui::component::input::InputState>>,
    // Subscription for input events (must be kept alive)
    _input_subscription: Option<Subscription>,
    pending_input_clear: Option<String>,
    next_send: u64,
    danmu_draft: Option<DanmuDraft>,
    composer_error: Option<&'static str>,
    // Selected user for info card popup
    selected_user: Option<SelectedUser>,
    last_user_request: u64,
    // Last saved window bounds (to avoid saving on every frame)
    last_saved_bounds: Option<(i32, i32, u32, u32)>,
    regular_window_size: Option<(u32, u32)>,
    dashboard_window_size: Option<(u32, u32)>,
    // WebSocket port for plugin communication
    ws_port: Option<u16>,
    // HTTP port for serving plugin files
    http_port: Option<u16>,
    // Command autocomplete state
    show_command_popup: Rc<Cell<bool>>,
    selected_command_index: Rc<Cell<usize>>,
    // Pending command to insert (set by subscription, applied in render)
    pending_command_insert: Rc<RefCell<Option<String>>>,
    // Update dialog state
    update_dialog: Entity<UpdateDialog>,
    // Tray manager for system tray integration
    tray_manager: Option<Arc<parking_lot::Mutex<TrayManager>>>,
    // Login status for tray
    logged_in: bool,
    login: u64,
    // Logged-in user's UID (to check if user owns the room)
    logged_in_uid: Option<u64>,
    // Pending tray command to open settings (Arc for thread-safe sharing)
    pending_open_settings: Arc<AtomicBool>,
}

#[cfg(not(target_family = "wasm"))]
impl MainView {
    pub fn new(
        event_rx: mpsc::Receiver<Event>,
        command_tx: mpsc::Sender<UiCommand>,
        has_events: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Self {
        let setting_view = cx.new(SettingView::new);
        let update_dialog = cx.new(|_| UpdateDialog::new(command_tx.clone()));
        setting_view.update(cx, |view, cx| view.set_update_dialog(update_dialog.clone(), cx));
        let gift_view = cx.new(GiftView::new);
        gift_view.update(cx, |view, cx| {
            view.set_query_command_sender(command_tx.clone(), cx)
        });
        let superchat_view = cx.new(SuperChatView::new);
        let statistics_view = cx.new(StatisticsView::new);
        let audience_view = cx.new(|_| AudienceView::new(command_tx.clone()));
        let popup_target = cx.weak_entity();
        let feed = cx.new(|cx| DanmuFeed::new(Some(popup_target), cx));

        // Setup callbacks for setting view
        let tx_room = command_tx.clone();
        let tx_opacity = command_tx.clone();

        // Get entity for opacity callback
        let entity = cx.entity().downgrade();
        let entity_gift = entity.clone();
        let entity_sc = entity.clone();
        let entity_stats = entity.clone();

        setting_view.update(cx, |view, _cx| {
            view.set_obs_commands(command_tx.clone());
            view.set_login_commands(command_tx.clone());

            view.on_change_room(move |request_id, room_id| {
                tx_room.send(UiCommand::ChangeRoom { request_id, room_id }).is_ok()
            });

            view.on_opacity_change({
                let entity = entity.clone();
                move |opacity, _window, cx| {
                    // Send command to persist opacity
                    let _ = tx_opacity.send(UiCommand::UpdateOpacity(opacity));
                    let _ = entity.update(cx, |view, cx| {
                        view.opacity = opacity;
                        view.gift_view
                            .update(cx, |v, cx| v.set_opacity(opacity, cx));
                        view.superchat_view
                            .update(cx, |v, cx| v.set_opacity(opacity, cx));
                        view.statistics_view
                            .update(cx, |v, cx| v.set_opacity(opacity, cx));
                        view.audience_view
                            .update(cx, |v, cx| v.set_opacity(opacity, cx));
                        view.sync_feed_style(cx);
                        cx.notify();
                    });
                }
            });

            view.on_open_gift_window(move |window, cx| {
                let _ = entity_gift.update(cx, |view, cx| {
                    view.open_gift_window(window, cx);
                });
            });

            view.on_open_superchat_window(move |window, cx| {
                let _ = entity_sc.update(cx, |view, cx| {
                    view.open_superchat_window(window, cx);
                });
            });

            view.on_open_statistics_window(move |window, cx| {
                let _ = entity_stats.update(cx, |view, cx| {
                    view.open_statistics_window(window, cx);
                });
            });

            view.on_start_live({
                let tx = command_tx.clone();
                move |scope, area_id, _window, _cx| {
                    tx.send(RoomAction::StartLive { area_v2: area_id }.in_scope(scope)).is_ok()
                }
            });

            view.on_stop_live({
                let tx = command_tx.clone();
                move |scope, _window, _cx| {
                    tx.send(RoomAction::StopLive.in_scope(scope)).is_ok()
                }
            });

            view.on_window_settings_change({
                let tx = command_tx.clone();
                let entity = entity.clone();
                move |settings, _window, cx| {
                    let &SettingsData {
                        lite_mode,
                        medal_display,
                        interact_display,
                        gift_display,
                        guard_effect,
                        level_effect,
                        ..
                    } = settings;
                    let _ = tx.send(UiCommand::UpdateWindowSettings {
                        lite_mode,
                        medal_display,
                        interact_display,
                        gift_display,
                        guard_effect,
                        level_effect,
                    });
                    // Update local settings and clean up messages if settings are disabled
                    let _ = entity.update(cx, |view, cx| {
                        let old_interact_display = view.interact_display;
                        let old_guard_effect = view.guard_effect;
                        let old_level_effect = view.level_effect;
                        view.row_options.lite_mode = lite_mode;
                        view.row_options.medal_display = medal_display;
                        view.row_options.gift_display = gift_display;
                        view.interact_display = interact_display;
                        view.guard_effect = guard_effect;
                        view.level_effect = level_effect;

                        if (old_interact_display && !interact_display)
                            || (old_guard_effect && !guard_effect)
                            || (old_level_effect && !level_effect)
                        {
                            view.feed.update(cx, |feed, cx| {
                                feed.retain(|msg| match msg {
                                    DisplayMessage::Interact(_) => interact_display,
                                    DisplayMessage::EntryEffect(entry) if (1..=3).contains(&entry.privilege_type) => guard_effect,
                                    DisplayMessage::EntryEffect(_) => level_effect,
                                    _ => true,
                                }, cx);
                            });
                        }
                        view.sync_feed_style(cx);
                        cx.notify();
                    });
                }
            });

            view.on_theme_change({
                let tx = command_tx.clone();
                let feed = feed.clone();
                move |theme, _window, cx| {
                    let _ = tx.send(UiCommand::UpdateTheme(theme));
                    feed.update(cx, |_, cx| cx.notify());
                }
            });

            view.on_font_size_change({
                let tx = command_tx.clone();
                let entity = entity.clone();
                move |font_size, _window, cx| {
                    let _ = tx.send(UiCommand::UpdateFontSize(font_size));
                    // Update local font size
                    let _ = entity.update(cx, |view, cx| {
                        view.row_options.font_size = font_size;
                        view.sync_feed_style(cx);
                        cx.notify();
                    });
                }
            });

            view.on_tts_enabled_change({
                let tx = command_tx.clone();
                move |danmu, gift, superchat, _window, _cx| {
                    let _ = tx.send(UiCommand::UpdateTtsEnabled {
                        danmu,
                        gift,
                        superchat,
                    });
                }
            });

            view.on_tts_volume_change({
                let tx = command_tx.clone();
                move |volume, _window, _cx| {
                    let _ = tx.send(UiCommand::UpdateTtsVolume(volume));
                }
            });

            view.on_tts_test({
                let tx = command_tx.clone();
                move |_window, _cx| {
                    let _ = tx.send(UiCommand::TestTts);
                }
            });

            view.on_plugin_open({
                let entity = entity.clone();
                move |plugin_id, plugin_name, plugin_path, window, cx| {
                    let _ = entity.update(cx, |view, cx| {
                        view.open_plugin_in_browser(plugin_id, plugin_name, plugin_path, window, cx);
                    });
                }
            });

            view.on_open_plugins_folder({
                let entity = entity.clone();
                move |_window, cx| {
                    let _ = entity.update(cx, |view, _cx| {
                        if let Some(ref config) = view.config {
                            let plugins_dir = config.read().data_dir().join("plugins");
                            // Create the directory if it doesn't exist
                            let _ = std::fs::create_dir_all(&plugins_dir);
                            // Open the folder
                            let _ = open::that(&plugins_dir);
                        }
                    });
                }
            });

            view.on_refresh_plugins({
                let tx = command_tx.clone();
                move |_window, _cx| {
                    let _ = tx.send(UiCommand::RefreshPlugins);
                }
            });

            view.on_plugin_import({
                let tx = command_tx.clone();
                move |url, _window, _cx| {
                    let _ = tx.send(UiCommand::ImportPlugin(url));
                }
            });

            view.on_plugin_remove({
                let tx = command_tx.clone();
                move |plugin_id, plugin_path, _window, _cx| {
                    let _ = tx.send(UiCommand::RemovePlugin { plugin_id, plugin_path });
                }
            });

            view.on_advanced_settings_change({
                let tx = command_tx.clone();
                let feed = feed.clone();
                move |max_danmu, log_level, _window, cx| {
                    feed.update(cx, |feed, cx| feed.set_limit(max_danmu, cx));
                    let _ = tx.send(UiCommand::UpdateAdvancedSettings { max_danmu, log_level });
                }
            });

            view.on_clear_data({
                let tx = command_tx.clone();
                move |session| {
                    tx.send(RoomCommand::ClearHistory(ClearScope::AllHistory).in_session(session))
                        .is_ok()
                }
            });

            view.on_open_data_folder({
                let tx = command_tx.clone();
                move |_window, _cx| {
                    let _ = tx.send(UiCommand::OpenDataFolder);
                }
            });

            view.on_room_title_change({
                let tx = command_tx.clone();
                move |scope, title, _window, _cx| {
                    tx.send(RoomAction::UpdateRoomTitle(title).in_scope(scope)).is_ok()
                }
            });

            view.on_check_update({
                let tx = command_tx.clone();
                move |_window, _cx| {
                    let _ = tx.send(UiCommand::CheckForUpdate);
                }
            });

            view.on_auto_update_change({
                let tx = command_tx.clone();
                move |enabled, _window, _cx| {
                    let _ = tx.send(UiCommand::UpdateAutoUpdateCheck(enabled));
                }
            });

            view.on_plugin_port_change({
                let tx = command_tx.clone();
                move |ws_port, http_port, _window, _cx| {
                    let _ = tx.send(UiCommand::UpdatePluginPorts { ws_port, http_port });
                }
            });
        });

        let this = Self {
            event_rx,
            command_tx,
            room_session: 0,
            room: None,
            room_title: String::new(),
            live_status: 0,
            area_id: 0,
            online_count: 0,
            connected: false,
            setting_view,
            gift_view,
            superchat_view,
            statistics_view,
            audience_view,
            feed,
            mobile_share: None,
            mobile_window: None,
            database: None,
            config: None,
            opacity: 1.0,
            row_options: DanmuRowOptions::default(),
            interact_display: false,
            guard_effect: true,
            level_effect: false,
            always_on_top: false,
            pending_always_on_top: None,
            click_through: false,
            pending_click_through: Arc::new(AtomicBool::new(false)),
            settings_window: None,
            mute_indicator: None,
            gift_window: None,
            superchat_window: None,
            statistics_window: None,
            audience_window: None,
            dashboard_view: None,
            input_state: None,
            _input_subscription: None,
            pending_input_clear: None,
            next_send: 0,
            danmu_draft: None,
            composer_error: None,
            selected_user: None,
            last_user_request: 0,
            last_saved_bounds: None,
            regular_window_size: None,
            dashboard_window_size: None,
            ws_port: None,
            http_port: None,
            show_command_popup: Rc::new(Cell::new(false)),
            selected_command_index: Rc::new(Cell::new(0)),
            pending_command_insert: Rc::new(RefCell::new(None)),
            update_dialog,
            tray_manager: None,
            logged_in: false,
            login: 0,
            logged_in_uid: None,
            pending_open_settings: Arc::new(AtomicBool::new(false)),
        };

        cx.on_release(Self::close_mute_indicator).detach();

        // Start a timer to periodically check for new events from the backend
        // Only triggers re-render when has_events flag is set
        cx.spawn(async move |view: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                // Only notify if there are pending events
                if has_events.swap(false, Ordering::Relaxed) {
                    let result = cx.update(|cx| {
                        view.update(cx, |view, cx| {
                            // Settings may be visible while the main window is hidden.
                            view.process_events(cx);
                            cx.notify();
                        })
                    });
                    if result.is_err() {
                        break; // View was dropped
                    }
                }
            }
        })
        .detach();

        this
    }

    /// Get the setting view entity
    pub fn setting_view(&self) -> &Entity<SettingView> {
        &self.setting_view
    }

    /// Set the list of plugins in the settings view
    pub fn set_plugins(&mut self, plugins: Vec<crate::views::setting_view::PluginInfo>, cx: &mut Context<Self>) {
        self.setting_view.update(cx, |view, cx| {
            view.set_plugins(plugins, cx);
        });
    }

    /// Set plugin import status message
    pub fn set_plugin_import_status(&mut self, status: Option<String>, cx: &mut Context<Self>) {
        self.setting_view.update(cx, |view, cx| {
            view.set_plugin_import_status(status, cx);
        });
    }

    /// Set the WebSocket port for plugin communication
    pub fn set_ws_port(&mut self, port: u16, cx: &mut Context<Self>) {
        self.ws_port = Some(port);
        // Update setting view with the port
        if let Some(http_port) = self.http_port {
            self.setting_view.update(cx, |view, cx| {
                view.set_plugin_ports(port, http_port, cx);
            });
        }
    }

    /// Set the HTTP port for serving plugin files
    pub fn set_http_port(&mut self, port: u16, cx: &mut Context<Self>) {
        self.http_port = Some(port);
        // Update setting view with the port
        if let Some(ws_port) = self.ws_port {
            self.setting_view.update(cx, |view, cx| {
                view.set_plugin_ports(ws_port, port, cx);
            });
        }
    }

    /// Set the database reference
    pub fn set_database(&mut self, db: Arc<Database>) {
        self.database = Some(db.clone());
    }

    /// Set the config store reference
    pub fn set_config(
        &mut self,
        config: Arc<parking_lot::RwLock<jlivertool_core::config::ConfigStore>>,
        cx: &mut Context<Self>,
    ) {
        let cfg = config.read().get_config();
        // A room update can arrive before ConfigLoaded on startup.
        self.feed.update(cx, |feed, cx| feed.set_limit(cfg.max_danmu_count, cx));
        self.setting_view.update(cx, |view, cx| {
            view.load_obs_connection(cfg.obs.connection);
            view.set_tts_source(
                cfg.tts_provider,
                cfg.tts_aliyun,
                cfg.tts_openrouter,
                cfg.tts_volcengine,
                self.command_tx.clone(),
                cx,
            );
        });
        self.config = Some(config);
    }

    /// Set the tray manager reference
    pub fn set_tray_manager(&mut self, tray: Arc<parking_lot::Mutex<TrayManager>>) {
        self.tray_manager = Some(tray);
    }

    /// Set the pending_open_settings flag (shared with tray command handler)
    pub fn set_pending_open_settings_flag(&mut self, flag: Arc<AtomicBool>) {
        self.pending_open_settings = flag;
    }

    /// Set the pending_click_through flag (shared with tray command handler)
    pub fn set_pending_click_through_flag(&mut self, flag: Arc<AtomicBool>) {
        self.pending_click_through = flag;
    }

    /// Get the pending_open_settings flag for tray command handling
    pub fn pending_open_settings_flag(&self) -> Arc<AtomicBool> {
        self.pending_open_settings.clone()
    }

    fn action_scope(&self) -> ActionScope {
        ActionScope { session: self.room_session, login: self.login }
    }

    /// Update the tray state based on current view state
    fn update_tray_state(&self) {
        if let Some(ref tray) = self.tray_manager {
            // Check if logged-in user owns the current room
            let is_room_owner = match (self.logged_in_uid, self.room.as_ref()) {
                (Some(uid), Some(room)) => uid == room.owner_uid(),
                _ => false,
            };

            let state = TrayState {
                scope: self.action_scope(),
                room_id: self.room.as_ref().map(|r| r.real_id()),
                room_title: self.room_title.clone(),
                area_id: self.area_id,
                live_status: self.live_status,
                logged_in: self.logged_in,
                is_room_owner,
                connected: self.connected,
                click_through: false, // Managed by TrayManager directly
            };
            tray.lock().update_state(state);

            // Update icon based on live status
            tray.lock().update_icon(self.live_status == 1);
        }
    }

    fn push_display_message(&mut self, message: DisplayMessage, cx: &mut Context<Self>) {
        self.feed.update(cx, |feed, cx| feed.push(message, cx));
    }

    fn reset_composer(&mut self, cx: &App) {
        self.danmu_draft = None;
        self.composer_error = None;
        self.pending_input_clear = self.input_state.as_ref().map(|input| input.read(cx).text().to_string());
        self.pending_command_insert.borrow_mut().take();
        self.show_command_popup.set(false);
        self.selected_command_index.set(0);
    }

    fn send_danmu(&mut self, text: String) {
        self.next_send += 1;
        let request_id = self.next_send;
        let action = RoomAction::SendDanmu { request_id, message: text.clone() };
        let failed = self.command_tx.send(action.in_scope(self.action_scope())).is_err();
        self.danmu_draft = Some(DanmuDraft { request_id, text, failed });
    }

    fn resolve_failed_send(&mut self, request_id: u64, retry: bool, cx: &mut Context<Self>) {
        let Some(draft) = self.danmu_draft.take_if(|d| d.failed && d.request_id == request_id) else {
            return;
        };
        if retry {
            self.send_danmu(draft.text);
        }
        cx.notify();
    }

    fn finish_action(&mut self, operation: RoomOperation, success: bool, cx: &mut Context<Self>) {
        if let RoomOperation::SendDanmu { request_id } = operation {
            let Some(draft) = self.danmu_draft.as_mut() else { return };
            if draft.request_id != request_id || draft.failed {
                return;
            }
            if success {
                self.danmu_draft = None;
            } else {
                draft.failed = true;
            }
        } else {
            self.setting_view.update(cx, |view, cx| view.finish_action(operation, success, cx));
        }
    }

    /// Slash-prefixed input is reserved even when the command is unknown,
    /// incomplete, or unavailable. Leave unhandled drafts in the editor.
    fn submit_input(&mut self, input: &str, cx: &mut Context<Self>) {
        // Enter can arrive after a scope change but before the editor redraws.
        if self.pending_input_clear.as_deref() == Some(input) {
            return;
        }
        let text = input.trim();
        if text.is_empty() {
            return;
        }
        let (name, args) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let args = args.trim();
        if name == "/debug" {
            let (kind, args) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
            let Some((count, content)) = debug_batch(args) else {
                return;
            };
            for _ in 0..count {
                let Some(message) = Self::debug_message(kind, content) else {
                    return;
                };
                self.push_display_message(message, cx);
            }
        } else {
            if self.room.is_none() || !self.logged_in {
                self.composer_error = Some(if self.room.is_none() {
                    "直播间尚未就绪，请稍后重试"
                } else {
                    "请先在设置中登录后重试"
                });
                cx.notify();
                return;
            }
            let command = match name {
                "/title" if !args.is_empty() => Some(RoomAction::UpdateRoomTitle(args.to_owned())),
                "/bye" if args.is_empty() => Some(RoomAction::StopLive),
                _ if name.starts_with('/') => return,
                _ if self.danmu_draft.is_some() => return,
                _ => None,
            };
            if let Some(command) = command {
                let operation = command.operation();
                if self.command_tx.send(command.in_scope(self.action_scope())).is_err() {
                    self.finish_action(operation, false, cx);
                    cx.notify();
                    return;
                }
            } else {
                self.send_danmu(text.to_owned());
            }
        }
        self.composer_error = None;
        self.pending_input_clear = Some(input.to_owned());
        self.show_command_popup.set(false);
        self.selected_command_index.set(0);
        cx.notify();
    }

    fn debug_message(sub_cmd: &str, content: &str) -> Option<DisplayMessage> {
        use jlivertool_core::messages::{GiftInfo, GiftMessage, GuardMessage, SuperChatMessage};
        use jlivertool_core::types::{MedalInfo, Sender};
        use std::sync::atomic::AtomicU64;

        static NEXT_DEBUG_ID: AtomicU64 = AtomicU64::new(1);
        let now = chrono::Utc::now().timestamp();
        let debug_id = || format!("debug-{}", NEXT_DEBUG_ID.fetch_add(1, Ordering::Relaxed));
        let fake_sender = Sender {
            uid: 12345678,
            uname: "测试用户".to_string(),
            face: String::new(),
            medal_info: MedalInfo {
                anchor_uid: 0,
                anchor_roomid: 0,
                anchor_uname: String::new(),
                guard_level: 0,
                medal_color: 0x6154c1,
                medal_color_border: 0x6154c1,
                medal_color_start: 0x6154c1,
                medal_color_end: 0x6154c1,
                medal_level: 20,
                medal_name: "测试".to_string(),
                is_lighted: true,
            },
        };

        let content = if content.is_empty() { "测试内容" } else { content };

        Some(match sub_cmd {
            "sc" => {
                let sc = SuperChatMessage {
                    id: debug_id(),
                    room: 0,
                    sender: fake_sender,
                    message: content.to_string(),
                    price: 30,
                    timestamp: now,
                    start_time: now,
                    end_time: now + 60,
                    background_color: "#EDF5FF".to_string(),
                    background_bottom_color: "#2A60B2".to_string(),
                    archived: false,
                };
                DisplayMessage::SuperChat(sc)
            }
            "gift" => {
                let gift = GiftMessage {
                    id: debug_id(),
                    room: 0,
                    gift_info: GiftInfo {
                        id: 1,
                        name: content.to_string(),
                        price: 1000,
                        coin_type: "gold".to_string(),
                        img_basic: String::new(),
                        img_dynamic: String::new(),
                        gif: String::new(),
                        webp: String::new(),
                    },
                    sender: fake_sender,
                    action: "投喂".to_string(),
                    num: 1,
                    timestamp: now,
                    archived: false,
                };
                DisplayMessage::Gift(gift)
            }
            "guard" => {
                let guard = GuardMessage {
                    id: debug_id(),
                    room: 0,
                    sender: fake_sender,
                    num: 1,
                    unit: "月".to_string(),
                    guard_level: 3,
                    price: 198000,
                    timestamp: now,
                    archived: false,
                };
                DisplayMessage::Guard(guard)
            }
            "danmu" => {
                let danmu = jlivertool_core::messages::DanmuMessage {
                    sender: fake_sender,
                    content: content.to_string(),
                    metadata: Default::default(),
                    is_generated: false,
                    is_special: false,
                    is_mirror: false,
                    emoji_content: None,
                    side_index: -1,
                    reply_uname: None,
                };
                DisplayMessage::Danmu(danmu)
            }
            _ => return None,
        })
    }

    /// Open settings window
    fn open_settings_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        use crate::views::WindowBoundsTracker;
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        // Check if window is already open and focus it
        if let Some(handle) = &self.settings_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.settings_window = None;
        }

        // Load saved bounds or use default
        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::Setting);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(800.0), px(700.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(800.0), px(700.0)), cx)
        };

        let setting_view = self.setting_view.clone();
        if let Some(config) = &self.config {
            let directory = config.read().data_dir();
            setting_view.update(cx, |view, _| view.set_feedback_data_directory(directory));
        }
        let always_on_top = self.always_on_top;
        let command_tx = self.command_tx.clone();

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("设置".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(700.0), px(500.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                let tracker = cx.new(|_| {
                    WindowBoundsTracker::new(setting_view, WindowType::Setting, command_tx)
                });
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.settings_window = Some(handle.into());
        }
    }

    /// Open settings window (deferred version for use outside render context)
    /// This is called from cx.spawn() to avoid opening windows during render
    fn open_settings_window_deferred(&mut self, cx: &mut Context<Self>) {
        use crate::views::WindowBoundsTracker;
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        // Check if window is already open and focus it
        if let Some(handle) = &self.settings_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.settings_window = None;
        }

        // Load saved bounds or use default
        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::Setting);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(800.0), px(700.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(800.0), px(700.0)), cx)
        };

        let setting_view = self.setting_view.clone();
        if let Some(config) = &self.config {
            let directory = config.read().data_dir();
            setting_view.update(cx, |view, _| view.set_feedback_data_directory(directory));
        }
        let always_on_top = self.always_on_top;
        let command_tx = self.command_tx.clone();

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("设置".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(700.0), px(500.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                let tracker = cx.new(|_| {
                    WindowBoundsTracker::new(setting_view, WindowType::Setting, command_tx)
                });
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.settings_window = Some(handle.into());
        }
    }

    fn sync_feed_style(&mut self, cx: &mut Context<Self>) {
        self.feed.update(cx, |view, cx| {
            view.set_style(self.row_options, self.opacity, cx);
        });
    }

    fn ensure_mobile_share(
        &mut self,
        start: impl FnOnce(PanelSnapshot) -> anyhow::Result<crate::mobile_share::MobileShare>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<&str> {
        let snapshot = |view: &Self, cx: &App| {
            view.feed.read(cx).snapshot(view.setting_view.read(cx).get_settings().theme)
        };
        if self.mobile_share.is_none() {
            let share = start(snapshot(self, cx))?;
            share.set_room(&self.room_title, self.connected);
            share.set_gifts(self.gift_view.read(cx).mobile_records());
            share.set_sc(self.superchat_view.read(cx).mobile_records());
            let sub = cx.observe(&self.feed, move |this, _, cx| {
                if let Some((share, _)) = &this.mobile_share {
                    share.publish(snapshot(this, cx));
                }
            });
            let gifts = cx.observe(&self.gift_view, |this, view, cx| {
                if let Some((share, _)) = &this.mobile_share {
                    share.set_gifts(view.read(cx).mobile_records());
                }
            });
            let sc = cx.observe(&self.superchat_view, |this, view, cx| {
                if let Some((share, _)) = &this.mobile_share {
                    share.set_sc(view.read(cx).mobile_records());
                }
            });
            self.mobile_share = Some((share, [sub, gifts, sc]));
        }
        Ok(&self.mobile_share.as_ref().unwrap().0.url)
    }

    fn open_mobile_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.mobile_window {
            if cx.update_window(handle, |_, w, _| w.activate_window()).is_ok() {
                return;
            }
            self.mobile_window = None;
        }
        let already_sharing = self.mobile_share.is_some();
        let url = self.ensure_mobile_share(crate::mobile_share::MobileShare::start, cx)
            .map(str::to_owned);
        let main = cx.weak_entity();
        let display = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display, size(px(320.), px(360.)), cx);
        let pinned = self.always_on_top;
        match gpui::open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("手机上查看".into()), ..Default::default() }),
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        }, cx, |window, cx| {
            if pinned {
                crate::platform::set_window_always_on_top(window, true);
            }
            cx.new(|cx| mobile_window::MobileWindow::new(url, main, cx))
        }) {
            Ok((handle, _)) => self.mobile_window = Some(handle),
            Err(err) => {
                if !already_sharing {
                    self.mobile_share = None;
                }
                tracing::warn!(%err, "Could not open mobile sharing window");
            }
        }
    }

    fn close_dashboard_secondary_windows(&mut self, cx: &mut Context<Self>) {
        for handle in [
            self.gift_window.take(),
            self.superchat_window.take(),
            self.statistics_window.take(),
            self.audience_window.take(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = cx.update_window(handle, |_, window, _| window.remove_window());
        }
    }

    /// Toggle the main window between the regular content and dashboard.
    pub fn toggle_dashboard_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use jlivertool_core::types::WindowType;

        let bounds = window.bounds();
        let current_bounds = (
            f32::from(bounds.origin.x) as i32,
            f32::from(bounds.origin.y) as i32,
            f32::from(bounds.size.width) as u32,
            f32::from(bounds.size.height) as u32,
        );

        if self.dashboard_view.is_some() {
            if let Some(dashboard) = &self.dashboard_view {
                dashboard.read(cx).save_layout(cx);
            }
            if !window.is_maximized() {
                self.dashboard_window_size = Some((current_bounds.2, current_bounds.3));
                let _ = self.command_tx.send(UiCommand::SaveWindowBounds {
                    window_type: WindowType::Dashboard,
                    x: current_bounds.0,
                    y: current_bounds.1,
                    width: current_bounds.2,
                    height: current_bounds.3,
                });
            }

            self.dashboard_view = None;
            self.last_saved_bounds = None;

            let saved_size = self.regular_window_size.or_else(|| {
                self.config.as_ref().and_then(|config| {
                    let saved = config.read().get_window_config(WindowType::Main);
                    (saved.width > 0 && saved.height > 0).then_some((saved.width, saved.height))
                })
            });
            let (width, height) = saved_size.unwrap_or((450, 800));
            if window.is_maximized() {
                window.zoom_window();
            }
            window.resize(size(px(width as f32), px(height as f32)));
            cx.notify();
            return;
        }

        let Some(config) = self.config.as_ref().map(|config| config.read().clone()) else {
            tracing::warn!("Dashboard mode requires an initialized config store");
            return;
        };

        if !window.is_maximized() {
            self.regular_window_size = Some((current_bounds.2, current_bounds.3));
            let _ = self.command_tx.send(UiCommand::SaveWindowBounds {
                window_type: WindowType::Main,
                x: current_bounds.0,
                y: current_bounds.1,
                width: current_bounds.2,
                height: current_bounds.3,
            });
        }

        let saved_size = self.dashboard_window_size.or_else(|| {
            let saved = config.get_window_config(WindowType::Dashboard);
            (saved.width > 0 && saved.height > 0).then_some((saved.width, saved.height))
        });
        let (dashboard_width, dashboard_height) = saved_size.unwrap_or((1440, 900));

        self.close_dashboard_secondary_windows(cx);
        if let Some(db) = &self.database {
            let room_id = self.room.as_ref().map(|room| room.real_id());
            self.statistics_view.update(cx, |view, cx| {
                view.set_database(db.clone());
                view.set_room_id(room_id, cx);
            });
        }

        if self.room.is_some() {
            self.audience_view.update(cx, AudienceView::fetch_data);
        }

        let danmu_view = self.feed.clone();
        let gift_view = self.gift_view.clone();
        let superchat_view = self.superchat_view.clone();
        let statistics_view = self.statistics_view.clone();
        let audience_view = self.audience_view.clone();
        let dashboard = cx.new(|cx| {
            DashboardView::new(
                DashboardViews::new(
                    danmu_view,
                    gift_view,
                    superchat_view,
                    statistics_view,
                    audience_view,
                ),
                config,
                self.command_tx.clone(),
                window,
                cx,
            )
        });
        self.dashboard_view = Some(dashboard);
        self.last_saved_bounds = None;
        if window.is_maximized() {
            window.zoom_window();
        }
        window.resize(size(
            px(dashboard_width as f32),
            px(dashboard_height as f32),
        ));
        cx.notify();
    }

    /// Open gift window
    fn open_gift_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        use crate::views::{WindowBoundsTracker, WindowFrame};
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        if self.dashboard_view.is_some() {
            return;
        }

        if let Some(handle) = &self.gift_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.gift_window = None;
        }

        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::Gift);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(500.0), px(600.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(500.0), px(600.0)), cx)
        };

        let gift_view = self.gift_view.clone();
        let always_on_top = self.always_on_top;
        let click_through = self.click_through;
        let command_tx = self.command_tx.clone();

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("礼物记录".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(400.0), px(300.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                if click_through {
                    crate::platform::set_window_click_through(new_window, true);
                }
                let frame = cx.new(|_| WindowFrame::new(gift_view, "礼物记录"));
                let tracker =
                    cx.new(|_| WindowBoundsTracker::new(frame, WindowType::Gift, command_tx));
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.gift_window = Some(handle.into());
        }
    }

    /// Open superchat window
    fn open_superchat_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        use crate::views::{WindowBoundsTracker, WindowFrame};
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        if self.dashboard_view.is_some() {
            return;
        }

        if let Some(handle) = &self.superchat_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.superchat_window = None;
        }

        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::SuperChat);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(500.0), px(600.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(500.0), px(600.0)), cx)
        };

        let superchat_view = self.superchat_view.clone();
        let always_on_top = self.always_on_top;
        let click_through = self.click_through;
        let command_tx = self.command_tx.clone();

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("醒目留言".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(400.0), px(300.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                if click_through {
                    crate::platform::set_window_click_through(new_window, true);
                }
                let frame = cx.new(|_| WindowFrame::new(superchat_view, "醒目留言"));
                let tracker = cx.new(|_| {
                    WindowBoundsTracker::new(frame, WindowType::SuperChat, command_tx)
                });
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.superchat_window = Some(handle.into());
        }
    }

    /// Open statistics window
    fn open_statistics_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        use crate::views::{WindowBoundsTracker, WindowFrame};
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        if self.dashboard_view.is_some() {
            return;
        }

        if let Some(handle) = &self.statistics_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.statistics_window = None;
        }

        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::Detail);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(420.0), px(600.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(420.0), px(600.0)), cx)
        };

        let statistics_view = self.statistics_view.clone();
        let always_on_top = self.always_on_top;
        let command_tx = self.command_tx.clone();

        if let Some(db) = &self.database {
            self.statistics_view.update(cx, |view, cx| {
                view.set_database(db.clone());
                view.set_room_id(self.room.as_ref().map(|r| r.real_id()), cx);
            });
        }

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("数据统计".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(350.0), px(300.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                let frame = cx.new(|_| WindowFrame::new(statistics_view, "数据统计"));
                let tracker = cx.new(|_| {
                    WindowBoundsTracker::new(frame, WindowType::Detail, command_tx)
                });
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.statistics_window = Some(handle.into());
        }
    }

    /// Open audience window
    fn open_audience_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        use crate::views::{WindowBoundsTracker, WindowFrame};
        use gpui::component::Root;
        use jlivertool_core::types::WindowType;

        if self.dashboard_view.is_some() {
            return;
        }

        if let Some(handle) = &self.audience_window {
            if cx
                .update_window(*handle, |_, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.audience_window = None;
        }

        let bounds = if let Some(ref config) = self.config {
            let saved = config.read().get_window_config(WindowType::Rank);
            if saved.width > 0 && saved.height > 0 {
                Bounds::new(
                    point(px(saved.x as f32), px(saved.y as f32)),
                    size(px(saved.width as f32), px(saved.height as f32)),
                )
            } else {
                Bounds::centered(None, size(px(400.0), px(500.0)), cx)
            }
        } else {
            Bounds::centered(None, size(px(400.0), px(500.0)), cx)
        };

        let audience_view = self.audience_view.clone();
        let always_on_top = self.always_on_top;

        let command_tx_for_tracker = self.command_tx.clone();

        if let Ok(handle) = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("观众列表".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(350.0), px(300.0))),
                ..Default::default()
            },
            |new_window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(new_window, true);
                }
                let frame = cx.new(|_| WindowFrame::new(audience_view, "观众列表"));
                let tracker = cx.new(|_| {
                    WindowBoundsTracker::new(frame, WindowType::Rank, command_tx_for_tracker)
                });
                cx.new(|cx| Root::new(tracker, new_window, cx))
            },
        ) {
            self.audience_window = Some(handle.into());

            if self.room.is_some() {
                self.audience_view.update(cx, AudienceView::fetch_data);
            }
        }
    }

    /// Open plugin in the system's default browser
    fn open_plugin_in_browser(
        &self,
        _plugin_id: String,
        _plugin_name: String,
        plugin_path: PathBuf,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let http_port = match self.http_port {
            Some(port) => port,
            None => {
                tracing::error!("HTTP port not set, cannot open plugin in browser");
                return;
            }
        };

        let ws_port = match self.ws_port {
            Some(port) => port,
            None => {
                tracing::error!("WebSocket port not set, cannot open plugin in browser");
                return;
            }
        };

        // Get the folder name from the plugin path
        let folder_name = match plugin_path.file_name() {
            Some(name) => name.to_string_lossy().to_string(),
            None => {
                tracing::error!("Invalid plugin path: {:?}", plugin_path);
                return;
            }
        };

        // Build the URL for the plugin
        let url = format!(
            "http://127.0.0.1:{}/{}/index.html?ws_port={}",
            http_port, folder_name, ws_port
        );

        tracing::info!("Opening plugin in browser: {}", url);

        // Open in the system's default browser
        if let Err(e) = open::that(&url) {
            tracing::error!("Failed to open plugin in browser: {}", e);
        }
    }
}
