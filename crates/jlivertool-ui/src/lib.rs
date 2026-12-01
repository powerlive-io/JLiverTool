//! JLiverTool UI Library
//!
//! This crate provides GPUI-based UI components for JLiverTool.

pub mod theme;
#[cfg(target_family = "wasm")]
mod views {
    pub mod main_view;
}
#[cfg(not(target_family = "wasm"))]
pub mod app;
#[cfg(not(target_family = "wasm"))]
pub mod assets;
#[cfg(not(target_family = "wasm"))]
pub mod components;
#[cfg(not(target_family = "wasm"))]
pub mod http;
#[cfg(not(target_family = "wasm"))]
mod mobile_share;
#[cfg(not(target_family = "wasm"))]
pub mod platform;
#[cfg(not(target_family = "wasm"))]
pub mod tray;
#[cfg(not(target_family = "wasm"))]
pub mod views;

pub use theme::{set_theme, update_gpui_component_theme};
#[cfg(not(target_family = "wasm"))]
pub use {
    app::{
        run_app, run_app_with_plugins, run_app_with_tray, window_bounds_from_config, EventReceiver,
        UiCommand,
    },
    components::QrCodeView,
    http::ImageHttpClient,
    platform::{
        hide_window, is_window_visible, set_window_always_on_top, set_window_click_through,
        show_window,
    },
    tray::{TrayCommand, TrayManager, TrayState},
    views::setting_view::PluginInfo,
};
