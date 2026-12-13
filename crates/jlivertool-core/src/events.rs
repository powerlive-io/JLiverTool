//! Event system for JLiverTool
//!
//! Provides a type-safe event bus for communication between components.

use crate::bilibili::api::{GuardListItem, OnlineGoldRankItem, UserInfoData};
use crate::messages::{
    CutOffMessage, DanmuMessage, EntryEffectMessage, GiftMessage, GuardMessage, InteractMessage,
    RoomChangeMessage, SuperChatMessage, WarningMessage,
};
use crate::types::{DetailInfo, RoomId};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Only identifiers cross the result queue, never drafts or raw API errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomOperation {
    SendDanmu { request_id: u64 },
    UpdateRoomTitle,
    StartLive,
    StopLive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearScope {
    AllHistory,
    RoomGifts,
    RoomSuperChats,
}

/// A room payload cannot enter the UI queue without its session number.
#[derive(Debug, Clone)]
pub enum RoomEvent {
    /// Room info updated
    UpdateRoom {
        room_id: RoomId,
        title: String,
        live_status: u8,
        area_id: u64,
        /// Inclusive SQLite boundary; newer rows arrive via NewDanmu.
        danmu_high_water: i64,
    },

    /// Same-room readback, not a new session or a history replay boundary.
    RoomMetadata {
        login: u64,
        room_id: RoomId,
        title: String,
        live_status: u8,
        area_id: u64,
    },

    /// Online count updated
    UpdateOnline { count: u64 },

    /// New danmaku message
    NewDanmu(DanmuMessage),

    /// New gift message
    NewGift(GiftMessage),

    /// New guard purchase
    NewGuard(GuardMessage),

    /// New superchat
    NewSuperChat(SuperChatMessage),

    /// User interaction (enter/follow)
    NewInteract(InteractMessage),

    /// Entry effect (guard entry)
    NewEntryEffect(EntryEffectMessage),

    /// Room change (title/area change)
    RoomChange(RoomChangeMessage),

    /// User popup including this room's chat history
    DetailUpdate(DetailInfo),
    LiveStart,
    LiveEnd,
    ConnectionStatus { connected: bool },
    RtmpInfo { login: u64, addr: String, code: String },
    FaceAuthRequired { login: u64, qr_url: String },
    ActionFinished { login: u64, operation: RoomOperation, success: bool },
    AudienceListFetched {
        request_id: u64,
        list: Vec<OnlineGoldRankItem>,
    },
    AudienceListFailed { request_id: u64 },
    GuardListFetched {
        request_id: u64,
        list: Vec<GuardListItem>,
        total: u32,
        page: u32,
        total_pages: u32,
    },
    GuardListFailed { request_id: u64, page: u32 },
    DataCleared(ClearScope),
    DataClearFailed(ClearScope),
    Warning(WarningMessage),
    CutOff(CutOffMessage),
}

impl RoomEvent {
    pub fn in_session(self, session: u64) -> Event {
        Event::Room { session, event: self }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Room { session: u64, event: RoomEvent },
    /// Switch validation can fail before the first room snapshot arrives.
    RoomSwitchFinished { request_id: u64, success: bool },

    /// Config value changed
    ConfigChanged { key: String, value: serde_json::Value },

    /// Initial config loaded
    ConfigLoaded {
        always_on_top: bool,
        guard_effect: bool,
        level_effect: bool,
        opacity: f32,
        lite_mode: bool,
        medal_display: bool,
        interact_display: bool,
        gift_display: bool,
        theme: String,
        font_size: f32,
        tts_enabled: bool,
        tts_gift_enabled: bool,
        tts_sc_enabled: bool,
        tts_volume: f32,
        max_danmu_count: usize,
        log_level: String,
        auto_update_check: bool,
    },

    ObsState(crate::obs::ObsState),

    /// Login status changed
    LoginStatusChanged {
        /// Process-local incarnation, not the account UID. Zero is startup.
        login: u64,
        logged_in: bool,
        user_info: Option<UserInfoData>,
    },
    /// Local persistence failure or retry result, not a session change.
    LoginPersistence { login: u64, saved: bool },

    OnlineGiftTypesFetched {
        request_id: u64,
        account_uid: u64,
        result: Result<Vec<crate::bilibili::api::GiftStreamCategory>, String>,
    },

    OnlineGiftsFetched {
        request_id: u64,
        account_uid: u64,
        result: Result<Vec<crate::bilibili::api::GiftStreamRecord>, String>,
    },

    /// Request to start QR login
    RequestQrLogin,

    /// QR code generated for login
    QrCodeGenerated { request_id: u64, url: String },

    /// QR code login status updated
    QrLoginStatus {
        request_id: u64,
        status: crate::bilibili::api::QrCodeStatus,
    },

    /// Request to logout
    RequestLogout,

    /// One popup lookup attempt. Keep raw API errors out of the UI.
    UserInfoFetched {
        uid: u64,
        request_id: u64,
        result: Result<UserInfoData, ()>,
    },

    /// Plugins list refreshed
    PluginsRefreshed {
        plugins: Vec<PluginInfoEvent>,
    },

    /// Plugin import result
    PluginImportResult {
        success: bool,
        message: String,
    },

    /// Update check result
    UpdateCheckResult {
        has_update: bool,
        current_version: String,
        latest_version: String,
        release_url: String,
        error: Option<String>,
    },
    UpdateInstallProgress(crate::update::install::InstallProgress),
    UpdateInstallFailed {
        version: String,
        release_url: String,
        error: String,
    },
    /// The helper is running and waiting for this application's exit.
    UpdateReadyToRestart,
}

/// Plugin info for events (simplified version)
#[derive(Debug, Clone)]
pub struct PluginInfoEvent {
    pub id: String,
    pub name: String,
    pub author: String,
    pub desc: String,
    pub version: String,
    pub path: std::path::PathBuf,
}

/// Event handler callback type
pub type EventHandler = Box<dyn Fn(&Event) + Send + Sync>;

/// Event bus for distributing events to subscribers
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<EventBusInner>,
}

struct EventBusInner {
    sender: broadcast::Sender<Event>,
    handlers: RwLock<HashMap<String, Vec<EventHandler>>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    /// Create a new event bus
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(1000);

        Self {
            inner: Arc::new(EventBusInner {
                sender,
                handlers: RwLock::new(HashMap::new()),
            }),
        }
    }

    /// Subscribe to all events
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.sender.subscribe()
    }

    /// Emit an event
    pub fn emit(&self, event: Event) {
        // Send to broadcast subscribers
        let _ = self.inner.sender.send(event.clone());

        // Call registered handlers
        let event_type = Self::event_type_name(&event);
        let handlers = self.inner.handlers.read();

        // Call type-specific handlers
        if let Some(type_handlers) = handlers.get(event_type) {
            for handler in type_handlers {
                handler(&event);
            }
        }

        // Call wildcard handlers
        if let Some(all_handlers) = handlers.get("*") {
            for handler in all_handlers {
                handler(&event);
            }
        }
    }

    /// Register a handler for a specific event type
    pub fn on<F>(&self, event_type: &str, handler: F)
    where
        F: Fn(&Event) + Send + Sync + 'static,
    {
        let mut handlers = self.inner.handlers.write();
        handlers
            .entry(event_type.to_string())
            .or_default()
            .push(Box::new(handler));
    }

    /// Register a handler for all events
    pub fn on_all<F>(&self, handler: F)
    where
        F: Fn(&Event) + Send + Sync + 'static,
    {
        self.on("*", handler);
    }

    /// Get the type name for an event
    fn event_type_name(event: &Event) -> &'static str {
        match event {
            Event::Room { event, .. } => match event {
                RoomEvent::UpdateRoom { .. } => "update_room",
                RoomEvent::RoomMetadata { .. } => "room_metadata",
                RoomEvent::UpdateOnline { .. } => "update_online",
                RoomEvent::NewDanmu(_) => "new_danmu",
                RoomEvent::NewGift(_) => "new_gift",
                RoomEvent::NewGuard(_) => "new_guard",
                RoomEvent::NewSuperChat(_) => "new_superchat",
                RoomEvent::NewInteract(_) => "new_interact",
                RoomEvent::NewEntryEffect(_) => "new_entry_effect",
                RoomEvent::RoomChange(_) => "room_change",
                RoomEvent::DetailUpdate(_) => "detail_update",
                RoomEvent::LiveStart => "live_start",
                RoomEvent::LiveEnd => "live_end",
                RoomEvent::ConnectionStatus { .. } => "connection_status",
                RoomEvent::RtmpInfo { .. } => "rtmp_info",
                RoomEvent::FaceAuthRequired { .. } => "face_auth_required",
                RoomEvent::ActionFinished { .. } => "room_action_finished",
                RoomEvent::AudienceListFetched { .. } => "audience_list_fetched",
                RoomEvent::AudienceListFailed { .. } => "audience_list_failed",
                RoomEvent::GuardListFetched { .. } => "guard_list_fetched",
                RoomEvent::GuardListFailed { .. } => "guard_list_failed",
                RoomEvent::DataCleared(_) => "data_cleared",
                RoomEvent::DataClearFailed(_) => "data_clear_failed",
                RoomEvent::Warning(_) => "warning",
                RoomEvent::CutOff(_) => "cut_off",
            },
            Event::RoomSwitchFinished { .. } => "room_switch_finished",
            Event::ConfigChanged { .. } => "config_changed",
            Event::ConfigLoaded { .. } => "config_loaded",
            Event::ObsState(_) => "obs_state",
            Event::LoginStatusChanged { .. } => "login_status_changed",
            Event::LoginPersistence { .. } => "login_persistence",
            Event::OnlineGiftsFetched { .. } => "online_gifts_fetched",
            Event::OnlineGiftTypesFetched { .. } => "online_gift_types_fetched",
            Event::RequestQrLogin => "request_qr_login",
            Event::QrCodeGenerated { .. } => "qr_code_generated",
            Event::QrLoginStatus { .. } => "qr_login_status",
            Event::RequestLogout => "request_logout",
            Event::UserInfoFetched { .. } => "user_info_fetched",
            Event::PluginsRefreshed { .. } => "plugins_refreshed",
            Event::PluginImportResult { .. } => "plugin_import_result",
            Event::UpdateCheckResult { .. } => "update_check_result",
            Event::UpdateInstallProgress(_) => "update_install_progress",
            Event::UpdateInstallFailed { .. } => "update_install_failed",
            Event::UpdateReadyToRestart => "update_ready_to_restart",
        }
    }
}

/// Event types enum for filtering
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventType {
    UpdateRoom,
    UpdateOnline,
    NewDanmu,
    NewGift,
    NewGuard,
    NewSuperChat,
    NewInteract,
    NewEntryEffect,
    RoomChange,
    ConfigChanged,
    DetailUpdate,
    LiveStart,
    LiveEnd,
    ConnectionStatus,
    LoginStatusChanged,
    OnlineGiftsFetched,
    OnlineGiftTypesFetched,
    RequestQrLogin,
    QrCodeGenerated,
    QrLoginStatus,
    RequestLogout,
    UserInfoFetched,
    AudienceListFetched,
    AudienceListFailed,
    GuardListFetched,
    GuardListFailed,
}

impl EventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::UpdateRoom => "update_room",
            Self::UpdateOnline => "update_online",
            Self::NewDanmu => "new_danmu",
            Self::NewGift => "new_gift",
            Self::NewGuard => "new_guard",
            Self::NewSuperChat => "new_superchat",
            Self::NewInteract => "new_interact",
            Self::NewEntryEffect => "new_entry_effect",
            Self::RoomChange => "room_change",
            Self::ConfigChanged => "config_changed",
            Self::DetailUpdate => "detail_update",
            Self::LiveStart => "live_start",
            Self::LiveEnd => "live_end",
            Self::ConnectionStatus => "connection_status",
            Self::LoginStatusChanged => "login_status_changed",
            Self::OnlineGiftsFetched => "online_gifts_fetched",
            Self::OnlineGiftTypesFetched => "online_gift_types_fetched",
            Self::RequestQrLogin => "request_qr_login",
            Self::QrCodeGenerated => "qr_code_generated",
            Self::QrLoginStatus => "qr_login_status",
            Self::RequestLogout => "request_logout",
            Self::UserInfoFetched => "user_info_fetched",
            Self::AudienceListFetched => "audience_list_fetched",
            Self::AudienceListFailed => "audience_list_failed",
            Self::GuardListFetched => "guard_list_fetched",
            Self::GuardListFailed => "guard_list_failed",
        }
    }
}

/// Helper macro for matching events
#[macro_export]
macro_rules! match_event {
    ($event:expr, $($pattern:pat => $handler:expr),+ $(,)?) => {
        match $event {
            $($pattern => $handler),+
            _ => {}
        }
    };
}
