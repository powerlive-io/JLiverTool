//! Settings view

mod about;
mod account;
mod advanced;
mod appearance;
mod live_controls;
mod obs;
mod plugins;
mod room;
mod theme_picker;
mod tts;
mod tts_source;
mod window;
use crate::app::{ActionScope, UiCommand};
use crate::components::{draggable_area, render_window_controls, QrCodeView};
use crate::theme::Colors;
use gpui::assets::IconName;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui::component::{h_flex, v_flex, Icon};
use jlivertool_core::bilibili::api::{QrCodeStatus, UserInfoData};
use jlivertool_core::config::default_max_danmu_count;
use jlivertool_core::events::RoomOperation;
use parking_lot::RwLock;
use std::sync::{mpsc, Arc};

/// Type alias for simple callbacks (no parameters)
type SimpleCallback = Arc<dyn Fn(&mut Window, &mut App) + Send + Sync>;
/// Room selection takes a room ID; authenticated actions capture both sessions.
type RoomCallback = Arc<dyn Fn(u64, u64) -> bool + Send + Sync>;
type StartLiveCallback = Arc<dyn Fn(ActionScope, u64, &mut Window, &mut App) -> bool + Send + Sync>;
type StopLiveCallback = Arc<dyn Fn(ActionScope, &mut Window, &mut App) -> bool + Send + Sync>;
/// Type alias for opacity/font size callbacks (f32 parameter)
type FloatCallback = Arc<dyn Fn(f32, &mut Window, &mut App) + Send + Sync>;
/// Type alias for window display settings changes
type WindowSettingsCallback = Arc<dyn Fn(&SettingsData, &mut Window, &mut App) + Send + Sync>;
/// Type alias for theme callback (String parameter)
type ThemeCallback = Arc<dyn Fn(String, &mut Window, &mut App) + Send + Sync>;
/// Type alias for TTS enabled callback (3 bool parameters: danmu, gift, superchat)
type TtsEnabledCallback = Arc<dyn Fn(bool, bool, bool, &mut Window, &mut App) + Send + Sync>;
/// Type alias for plugin open callback (plugin_id, plugin_name, plugin_path)
type PluginOpenCallback = Arc<dyn Fn(String, String, std::path::PathBuf, &mut Window, &mut App) + Send + Sync>;
/// Type alias for plugin import callback (github_url parameter)
type PluginImportCallback = Arc<dyn Fn(String, &mut Window, &mut App) + Send + Sync>;
/// Type alias for plugin remove callback (plugin_id, plugin_path)
type PluginRemoveCallback = Arc<dyn Fn(String, std::path::PathBuf, &mut Window, &mut App) + Send + Sync>;
/// Type alias for advanced settings callback (max_danmu, log_level)
type AdvancedSettingsCallback = Arc<dyn Fn(usize, String, &mut Window, &mut App) + Send + Sync>;
/// Type alias for open data folder callback
type OpenDataFolderCallback = Arc<dyn Fn(&mut Window, &mut App) + Send + Sync>;
type RoomTitleCallback = Arc<dyn Fn(ActionScope, String, &mut Window, &mut App) -> bool + Send + Sync>;
/// Type alias for update check callback
type UpdateCheckCallback = Arc<dyn Fn(&mut Window, &mut App) + Send + Sync>;
/// Type alias for auto update setting change callback (enabled)
type AutoUpdateCallback = Arc<dyn Fn(bool, &mut Window, &mut App) + Send + Sync>;

/// Type alias for plugin port change callback (ws_port, http_port)
type PluginPortCallback = Arc<dyn Fn(u16, u16, &mut Window, &mut App) + Send + Sync>;

/// Plugin info for display in settings
#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub author: String,
    pub desc: String,
    pub version: String,
    pub enabled: bool,
    pub path: std::path::PathBuf,
}

impl From<jlivertool_core::events::PluginInfoEvent> for PluginInfo {
    fn from(plugin: jlivertool_core::events::PluginInfoEvent) -> Self {
        Self {
            id: plugin.id,
            name: plugin.name,
            author: plugin.author,
            desc: plugin.desc,
            version: plugin.version,
            enabled: true,
            path: plugin.path,
        }
    }
}

/// Settings view state
pub struct SettingView {
    // Settings data
    settings: Arc<RwLock<SettingsData>>,
    // Room ID display
    room_id: Option<u64>,
    scope: ActionScope,
    is_live: bool,
    // Room owner UID (to check if user owns the room)
    room_owner_uid: Option<u64>,
    // Room title (for room owners to edit)
    room_title: String,
    // Room area ID (for starting live)
    area_id: u64,
    // Face auth dialog state
    show_face_auth_dialog: bool,
    // Face auth QR code view
    face_auth_qr_view: Entity<QrCodeView>,
    // Room editing state
    room_input: RoomInputState,
    action_error: Option<RoomOperation>,
    // Account info
    account: AccountState,
    login_commands: Option<mpsc::Sender<UiCommand>>,
    // QR code view
    qr_code_view: Entity<QrCodeView>,
    // Callbacks
    on_change_room: Option<RoomCallback>,
    on_opacity_change: Option<FloatCallback>,
    on_open_gift_window: Option<SimpleCallback>,
    on_open_superchat_window: Option<SimpleCallback>,
    on_open_statistics_window: Option<SimpleCallback>,
    on_start_live: Option<StartLiveCallback>,
    on_stop_live: Option<StopLiveCallback>,
    on_window_settings_change: Option<WindowSettingsCallback>,
    on_theme_change: Option<ThemeCallback>,
    on_font_size_change: Option<FloatCallback>,
    rtmp_info: Option<RtmpInfo>,
    // Merge settings
    merge_settings: Arc<RwLock<MergeSettings>>,
    // Active tab
    active_tab: SettingsTab,
    // TTS callbacks
    on_tts_enabled_change: Option<TtsEnabledCallback>,
    on_tts_volume_change: Option<FloatCallback>,
    on_tts_test: Option<SimpleCallback>,
    tts_source: tts_source::TtsSource,
    obs: obs::ObsSettings,
    // Plugin management
    plugins: Arc<RwLock<Vec<PluginInfo>>>,
    on_plugin_open: Option<PluginOpenCallback>,
    on_open_plugins_folder: Option<SimpleCallback>,
    on_refresh_plugins: Option<SimpleCallback>,
    on_plugin_import: Option<PluginImportCallback>,
    on_plugin_remove: Option<PluginRemoveCallback>,
    plugin_import_status: Arc<RwLock<Option<String>>>,
    // Plugin server ports (display only, requires restart to change)
    plugin_ws_port: Arc<RwLock<String>>,
    plugin_http_port: Arc<RwLock<String>>,
    on_plugin_port_change: Option<PluginPortCallback>,
    // Advanced settings
    max_danmu_count: Arc<RwLock<usize>>,
    log_level: Arc<RwLock<String>>,
    on_advanced_settings_change: Option<AdvancedSettingsCallback>,
    on_clear_data: Option<Arc<dyn Fn(u64) -> bool + Send + Sync>>,
    on_open_data_folder: Option<OpenDataFolderCallback>,
    on_room_title_change: Option<RoomTitleCallback>,
    clear_status: ClearStatus,
    // Update check
    update_dialog: Option<Entity<crate::components::update_dialog::UpdateDialog>>,
    auto_update_check: Arc<RwLock<bool>>,
    update_status: Arc<RwLock<UpdateStatus>>,
    on_check_update: Option<UpdateCheckCallback>,
    on_auto_update_change: Option<AutoUpdateCallback>,
    feedback_dialog: Option<Entity<crate::components::feedback_dialog::FeedbackDialog>>,
    feedback_data_directory: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy, PartialEq)]
enum ClearStatus {
    Idle,
    Confirm,
    Pending,
    Done,
    Failed,
}

/// Update check status
#[derive(Clone, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable {
        version: String,
        url: String,
    },
    Error(String),
}

/// Tab definition
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Basic,
    Window,
    Appearance,
    Tts,
    Obs,
    Plugin,
    Advanced,
    About,
}

impl SettingsTab {
    fn icon(self) -> IconName {
        match self {
            Self::Basic => IconName::Settings,
            Self::Window => IconName::PanelTop,
            Self::Appearance => IconName::Palette,
            Self::Tts => IconName::AudioLines,
            Self::Obs => IconName::Mic,
            Self::Plugin => IconName::Blocks,
            Self::Advanced => IconName::SlidersHorizontal,
            Self::About => IconName::Info,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Basic => "基础设置",
            Self::Window => "窗口设置",
            Self::Appearance => "外观设置",
            Self::Tts => "TTS 设置",
            Self::Obs => "OBS 设置",
            Self::Plugin => "插件管理",
            Self::Advanced => "高级设置",
            Self::About => "关于",
        }
    }

    fn all() -> Vec<Self> {
        vec![
            Self::Basic,
            Self::Window,
            Self::Appearance,
            Self::Tts,
            Self::Obs,
            Self::Plugin,
            Self::Advanced,
            Self::About,
        ]
    }
}

#[derive(Clone, Default)]
pub struct RtmpInfo {
    pub addr: String,
    pub code: String,
}

/// Merge settings for danmu aggregation
#[derive(Clone, Default)]
pub struct MergeSettings {
    pub enabled: bool,
    pub rooms: Vec<u64>,
}

/// Room input state
#[derive(Default)]
struct RoomInputState {
    sequence: u64,
    pending: Option<u64>,
    error: Option<String>,
}

/// Account state
#[derive(Clone, Default)]
pub struct AccountState {
    pub logged_in: bool,
    pub user_info: Option<UserInfoData>,
    pub qr_request_id: Option<u64>,
    pub qr_status: Option<QrCodeStatus>,
    persistence_failed: bool,
    // A completed verification can be retried, but must not accept more events.
    qr_retry_id: Option<u64>,
}

/// Configuration values for loading/setting config
#[derive(Debug, Clone)]
pub struct ConfigValues {
    pub always_on_top: bool,
    pub guard_effect: bool,
    pub level_effect: bool,
    pub opacity: f32,
    pub lite_mode: bool,
    pub medal_display: bool,
    pub interact_display: bool,
    pub gift_display: bool,
    pub theme: String,
    pub font_size: f32,
    pub tts_enabled: bool,
    pub tts_gift_enabled: bool,
    pub tts_sc_enabled: bool,
    pub tts_volume: f32,
}

/// Settings data that can be shared
#[derive(Clone)]
pub struct SettingsData {
    // Window display settings
    pub lite_mode: bool,
    pub medal_display: bool,
    pub interact_display: bool,
    pub gift_display: bool,
    pub guard_effect: bool,
    pub level_effect: bool,
    // General settings
    pub always_on_top: bool,
    pub opacity: f32,
    // Appearance settings
    pub theme: String,
    pub font_size: f32,
    // TTS settings
    pub tts_enabled: bool,
    pub gift_tts: bool,
    pub sc_tts: bool,
    pub tts_volume: f32,
}

impl Default for SettingsData {
    fn default() -> Self {
        Self {
            lite_mode: false,
            medal_display: true,
            interact_display: false,
            gift_display: true,
            guard_effect: true,
            level_effect: false,
            always_on_top: false,
            opacity: 1.0,
            theme: "dark".to_string(),
            font_size: 14.0,
            tts_enabled: false,
            gift_tts: false,
            sc_tts: false,
            tts_volume: 1.0,
        }
    }
}

impl SettingView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let qr_code_view = cx.new(QrCodeView::new);
        let face_auth_qr_view = cx.new(QrCodeView::new);

        Self {
            settings: Arc::new(RwLock::new(SettingsData::default())),
            room_id: None,
            scope: ActionScope::default(),
            is_live: false,
            room_owner_uid: None,
            room_title: String::new(),
            area_id: 0,
            show_face_auth_dialog: false,
            face_auth_qr_view,
            room_input: RoomInputState::default(),
            action_error: None,
            account: AccountState::default(),
            login_commands: None,
            qr_code_view,
            on_change_room: None,
            on_opacity_change: None,
            on_open_gift_window: None,
            on_open_superchat_window: None,
            on_open_statistics_window: None,
            on_start_live: None,
            on_stop_live: None,
            on_window_settings_change: None,
            on_theme_change: None,
            on_font_size_change: None,
            rtmp_info: None,
            merge_settings: Arc::new(RwLock::new(MergeSettings::default())),
            active_tab: SettingsTab::Basic,
            on_tts_enabled_change: None,
            on_tts_volume_change: None,
            on_tts_test: None,
            tts_source: Default::default(),
            obs: Default::default(),
            plugins: Arc::new(RwLock::new(Vec::new())),
            on_plugin_open: None,
            on_open_plugins_folder: None,
            on_refresh_plugins: None,
            on_plugin_import: None,
            on_plugin_remove: None,
            plugin_import_status: Arc::new(RwLock::new(None)),
            plugin_ws_port: Arc::new(RwLock::new("8081".to_string())),
            plugin_http_port: Arc::new(RwLock::new("8080".to_string())),
            on_plugin_port_change: None,
            max_danmu_count: Arc::new(RwLock::new(default_max_danmu_count())),
            log_level: Arc::new(RwLock::new("info".to_string())),
            on_advanced_settings_change: None,
            on_clear_data: None,
            on_open_data_folder: None,
            on_room_title_change: None,
            clear_status: ClearStatus::Idle,
            update_dialog: None,
            auto_update_check: Arc::new(RwLock::new(true)),
            update_status: Arc::new(RwLock::new(UpdateStatus::default())),
            on_check_update: None,
            on_auto_update_change: None,
            feedback_dialog: None,
            feedback_data_directory: None,
        }
    }

    /// Load config values
    pub fn load_config(&mut self, config: ConfigValues, cx: &mut Context<Self>) {
        self.set_config(config, cx);
        cx.notify();
    }

    /// Set settings from config
    pub fn set_config(&mut self, config: ConfigValues, _cx: &mut Context<Self>) {
        let mut settings = self.settings.write();
        settings.always_on_top = config.always_on_top;
        settings.guard_effect = config.guard_effect;
        settings.level_effect = config.level_effect;
        settings.opacity = config.opacity;
        settings.lite_mode = config.lite_mode;
        settings.medal_display = config.medal_display;
        settings.interact_display = config.interact_display;
        settings.gift_display = config.gift_display;
        settings.theme = config.theme;
        settings.font_size = config.font_size;
        settings.tts_enabled = config.tts_enabled;
        settings.gift_tts = config.tts_gift_enabled;
        settings.sc_tts = config.tts_sc_enabled;
        settings.tts_volume = config.tts_volume;
    }

    /// Get current settings
    pub fn get_settings(&self) -> SettingsData {
        self.settings.read().clone()
    }

    fn render_section_title(&self, icon: IconName, title: &'static str) -> impl IntoElement {
        h_flex()
            .gap_2()
            .mb_2()
            .child(
                h_flex()
                    .size(px(26.0))
                    .flex_shrink_0()
                    .justify_center()
                    .rounded(px(7.0))
                    .bg(Colors::accent().opacity(0.14))
                    .child(Icon::new(icon).size(px(16.0)).text_color(Colors::accent())),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Colors::text_primary())
                    .child(title),
            )
    }

    fn render_section_card(&self, content: impl IntoElement) -> impl IntoElement {
        div()
            .w_full()
            .p_5()
            .rounded(px(8.0))
            .bg(Colors::bg_secondary())
            .border_1()
            .border_color(Colors::border().opacity(0.35))
            .child(content)
    }

    fn render_setting_row(
        &self,
        icon: IconName,
        label: &str,
        description: &str,
        control: impl IntoElement,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .py_2()
            .gap_3()
            .items_center()
            .child(Icon::new(icon).size(px(16.0)).text_color(Colors::text_secondary()))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(Colors::text_primary())
                            .child(label.to_string()),
                    )
                    .when(!description.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(Colors::text_secondary())
                                .child(description.to_string()),
                        )
                    }),
            )
            .child(control)
    }

    fn render_tab_content(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match tab {
            SettingsTab::Basic => self.render_basic_tab(window, cx).into_any_element(),
            SettingsTab::Window => self.render_window_tab(cx).into_any_element(),
            SettingsTab::Appearance => self.render_appearance_tab(window, cx).into_any_element(),
            SettingsTab::Tts => self.render_tts_tab(cx, window).into_any_element(),
            SettingsTab::Obs => self.render_obs_tab(window, cx).into_any_element(),
            SettingsTab::Plugin => self.render_plugin_tab(window, cx).into_any_element(),
            SettingsTab::Advanced => self.render_advanced_tab(cx).into_any_element(),
            SettingsTab::About => self.render_about_tab(cx).into_any_element(),
        }
    }

    fn render_basic_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_owner = self.is_room_owner();

        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            .child(self.render_account_section(cx))
            .child(self.render_room_section(window, cx))
            .when_some(self.action_error(), |this, error| {
                this.child(div().text_size(px(12.)).text_color(Colors::error()).child(error))
            })
            .when(is_owner, |this| {
                this.child(self.render_live_controls_section(cx))
            })
            .child(self.render_merge_section(window, cx))
    }
}

impl Render for SettingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // macOS: left padding for traffic light buttons (buttons are ~70px wide)
        #[cfg(target_os = "macos")]
        let left_padding = px(78.0);
        #[cfg(not(target_os = "macos"))]
        let left_padding = px(24.0);

        let active_tab = self.active_tab;
        let is_maximized = window.is_maximized();

        v_flex()
            .size_full()
            .bg(Colors::bg_primary())
            .text_color(Colors::text_primary())
            .child(
                // Header - matches other window headers style
                h_flex()
                    .w_full()
                    .h(px(32.0))
                    .items_center()
                    .bg(Colors::bg_secondary())
                    .child(
                        draggable_area()
                            .flex_1()
                            .h_full()
                            .pl(left_padding)
                            .pr_2()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(Colors::text_primary())
                                    .child("设置"),
                            ),
                    )
                    .child(render_window_controls(is_maximized)),
            )
            .child(
                // Content area with tabs
                h_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        // Tab sidebar
                        v_flex()
                            .w(px(160.0))
                            .h_full()
                            .bg(Colors::bg_secondary())
                            .border_r_1()
                            .border_color(Colors::bg_hover())
                            .p_3()
                            .gap_1()
                            .children(
                                SettingsTab::all().into_iter().enumerate().map(|(idx, tab)| {
                                    let is_active = tab == active_tab;
                                    let icon_color = if is_active {
                                        Colors::accent()
                                    } else {
                                        Colors::text_secondary()
                                    };
                                    h_flex()
                                        .id(SharedString::from(format!("tab-{}", idx)))
                                        .debug_selector(move || tab.name().into())
                                        .w_full()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .when(is_active, |this| {
                                            this.bg(Colors::accent().opacity(0.18))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Colors::text_primary())
                                        })
                                        .when(!is_active, |this| {
                                            this.text_color(Colors::text_secondary())
                                                .hover(|s| s.bg(Colors::bg_hover()))
                                        })
                                        .text_size(px(13.0))
                                        .child(Icon::new(tab.icon()).size(px(16.0)).text_color(icon_color))
                                        .child(tab.name())
                                        .on_click(cx.listener(move |this, _event, _window, cx| {
                                            this.active_tab = tab;
                                            cx.notify();
                                        }))
                                }),
                            ),
                    )
                    .child(
                        // Tab content
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_y_hidden()
                            .child(
                                div()
                                    .id("tab-content")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .child(self.render_tab_content(active_tab, window, cx)),
                            ),
                    ),
            )
            .when_some(self.update_dialog.clone(), |this, dialog| this.child(dialog))
            .when_some(self.feedback_dialog.clone(), |this, dialog| this.child(dialog))
            // Face auth dialog overlay
            .when(self.show_face_auth_dialog, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(gpui::black().opacity(0.5))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            v_flex()
                                .w(px(320.0))
                                .p_6()
                                .rounded(px(12.0))
                                .bg(Colors::bg_primary())
                                .border_1()
                                .border_color(Colors::bg_hover())
                                .gap_4()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(16.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(Colors::text_primary())
                                                .child("人脸认证"),
                                        )
                                        .child(
                                            div()
                                                .id("close-face-auth")
                                                .cursor_pointer()
                                                .p_1()
                                                .rounded(px(4.0))
                                                .hover(|s| s.bg(Colors::bg_hover()))
                                                .text_color(Colors::text_muted())
                                                .child("✕")
                                                .on_click(cx.listener(|view, _event, _window, cx| {
                                                    view.hide_face_auth_dialog(cx);
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(Colors::text_secondary())
                                        .child("请使用哔哩哔哩APP扫描下方二维码完成人脸认证"),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .justify_center()
                                        .child(self.face_auth_qr_view.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(Colors::text_muted())
                                        .text_align(gpui::TextAlign::Center)
                                        .child("认证完成后请重新点击开始直播"),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod update_tests {
    use super::{SettingView, UpdateStatus};
    use gpui::{AppContext, Modifiers, TestAppContext};
    use std::sync::mpsc;

    #[gpui::test]
    fn manual_check_remains_available_after_an_update_is_found(cx: &mut TestAppContext) {
        cx.update(gpui::component::init);
        let (tx, rx) = mpsc::channel();
        let (settings, cx) = cx.add_window_view(|_, cx| SettingView::new(cx));
        settings.update(cx, |settings, cx| {
            settings.active_tab = super::SettingsTab::About;
            settings.on_check_update(move |_, _| { tx.send(()).unwrap(); });
            settings.set_update_status(UpdateStatus::UpdateAvailable {
                version: "9.0.0".into(),
                url: "https://github.com/powerlive-io/JLiverTool/releases/tag/v9.0.0".into(),
            }, cx);
        });
        cx.run_until_parked();
        let button = cx.debug_bounds("check-update-btn").expect("manual check is rendered in Settings");
        cx.simulate_click(button.center(), Modifiers::default());
        assert!(rx.try_recv().is_ok(), "manual check invokes its callback");
        assert!(cx.opened_url().is_none(), "manual check does not open a download URL");
    }

    #[gpui::test]
    fn about_feedback_link_opens_the_modal(cx: &mut TestAppContext) {
        cx.update(gpui::component::init);
        let mut settings = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(SettingView::new);
            settings = Some(view.clone());
            gpui::component::Root::new(view, window, cx)
        });
        let settings = settings.unwrap();
        settings.update(cx, |settings, cx| {
            settings.active_tab = super::SettingsTab::About;
            cx.notify();
        });
        cx.run_until_parked();
        let feedback = cx.debug_bounds("issues-link").expect("About includes the feedback entry");
        cx.simulate_click(feedback.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.opened_url().is_none(), "feedback opens inside Settings");
        assert!(cx.debug_bounds("feedback-modal-overlay").is_some());
        cx.read(|cx| {
            let settings = settings.read(cx);
            assert!(settings.feedback_dialog.as_ref().unwrap().read(cx).visible);
        });
    }
}
