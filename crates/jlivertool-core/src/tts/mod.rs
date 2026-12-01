//! TTS (Text-to-Speech) module for JLiverTool
//!
//! Provides native and cloud text-to-speech for live messages.

mod cloud;
mod dashscope_audio;
mod manager;
mod queue;
mod volcengine;

#[cfg(target_os = "macos")]
mod system_macos;

#[cfg(target_os = "windows")]
mod system_windows;

pub use manager::{TtsEnabled, TtsManager, TtsMessage, TtsMessageType};
pub use cloud::{list_models, CatalogModel};
pub use queue::TtsQueue;
