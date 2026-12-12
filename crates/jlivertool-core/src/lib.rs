//! JLiverTool Core Library
//!
//! This crate provides the core functionality for JLiverTool, including:
//! - Bilibili API client
//! - WebSocket danmaku connection
//! - Event system
//! - Configuration storage
//! - Data models
//! - SQLite database
//! - TTS (Text-to-Speech) support

#[cfg(not(target_family = "wasm"))]
pub mod app_log;
#[cfg(not(target_family = "wasm"))]
pub mod bilibili;
#[cfg(not(target_family = "wasm"))]
pub mod config;
#[cfg(not(target_family = "wasm"))]
pub mod database;
#[cfg(not(target_family = "wasm"))]
pub mod events;
#[cfg(not(target_family = "wasm"))]
pub mod feedback;
pub mod messages;
#[cfg(not(target_family = "wasm"))]
pub mod obs;
pub mod protobuf;
#[cfg(not(target_family = "wasm"))]
pub mod tts;
pub mod types;
#[cfg(not(target_family = "wasm"))]
pub mod update;

#[cfg(not(target_family = "wasm"))]
pub use {
    bilibili::{api::BiliApi, ws::BiliWebSocket},
    config::ConfigStore,
    database::Database,
    events::{Event, EventBus},
    update::{check_for_update, UpdateInfo},
};
