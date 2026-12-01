//! TTS Manager - orchestrates TTS functionality

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::thread;
use tokio::sync::Notify;
use tracing::error;

use super::queue::TtsQueue;
use crate::config::{TtsProfile, TtsProvider};

/// TTS message type with priority
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtsMessageType {
    /// Explicit preview, not a live danmu to be replaced.
    Preview,
    /// Danmu message (lowest priority)
    Danmu,
    /// Gift message (medium priority)
    Gift,
    /// SuperChat message (highest priority)
    SuperChat,
}

impl TtsMessageType {
    /// Get the priority value (higher = more important)
    pub fn priority(&self) -> u8 {
        match self {
            TtsMessageType::Danmu | TtsMessageType::Preview => 1,
            TtsMessageType::Gift => 2,
            TtsMessageType::SuperChat => 3,
        }
    }
}

/// TTS message to be spoken
#[derive(Debug, Clone)]
pub struct TtsMessage {
    pub message_type: TtsMessageType,
    pub text: String,
}

impl TtsMessage {
    /// Create a new TTS message
    pub fn new(message_type: TtsMessageType, text: String) -> Self {
        Self { message_type, text }
    }

    /// Create a danmu TTS message
    pub fn danmu(username: &str, content: &str) -> Self {
        Self::new(
            TtsMessageType::Danmu,
            format!("{} 说: {}", username, content),
        )
    }

    /// Create a gift TTS message
    pub fn gift(username: &str, gift_name: &str, count: u32) -> Self {
        let text = if count > 1 {
            format!("感谢 {} 赠送的 {} 个 {}", username, count, gift_name)
        } else {
            format!("感谢 {} 赠送的 {}", username, gift_name)
        };
        Self::new(TtsMessageType::Gift, text)
    }

    /// Create a superchat TTS message
    pub fn superchat(username: &str, price: u64, content: &str) -> Self {
        Self::new(
            TtsMessageType::SuperChat,
            format!("{} 发送了 {} 元醒目留言: {}", username, price, content),
        )
    }

    /// Get the priority of this message
    pub fn priority(&self) -> u8 {
        self.message_type.priority()
    }
}

/// TTS enabled flags
#[derive(Debug, Clone, Default)]
pub struct TtsEnabled {
    pub danmu: bool,
    pub gift: bool,
    pub superchat: bool,
}

/// Internal command for the TTS worker thread
enum TtsCommand {
    Speak(TtsMessage),
    SetSource(TtsProvider, TtsProfile),
    Stop,
    Shutdown,
}

/// Coalesce messages at ingress, even while a native synthesizer is blocking
/// the worker thread. Control commands take effect before the next utterance.
#[derive(Default)]
struct Inbox {
    pending: Mutex<(VecDeque<TtsCommand>, TtsQueue)>,
    ready: Notify,
}

impl Inbox {
    fn send(&self, command: TtsCommand) {
        let mut pending = self.pending.lock();
        let (control, queue) = &mut *pending;
        match command {
            TtsCommand::Speak(message) => queue.push(message),
            command => {
                queue.clear();
                control.push_back(command);
            }
        }
        self.ready.notify_one();
    }

    fn next(&self, idle: bool) -> Option<TtsCommand> {
        let mut pending = self.pending.lock();
        let (control, queue) = &mut *pending;
        control.pop_front().or_else(|| {
            if idle {
                queue.pop().map(TtsCommand::Speak)
            } else {
                None
            }
        })
    }
}

/// TTS Manager - main interface for TTS functionality
pub struct TtsManager {
    inbox: Arc<Inbox>,
    enabled: Arc<Mutex<TtsEnabled>>,
    volume: Arc<Mutex<f32>>,
}

impl TtsManager {
    /// Create a new TTS manager
    pub fn new() -> Self {
        let inbox = Arc::new(Inbox::default());
        let enabled = Arc::new(Mutex::new(TtsEnabled::default()));
        let volume = Arc::new(Mutex::new(1.0f32));

        // Spawn worker thread
        let volume_clone = volume.clone();
        let worker_inbox = inbox.clone();
        thread::spawn(move || {
            Self::worker_thread(worker_inbox, volume_clone);
        });

        Self {
            inbox,
            enabled,
            volume,
        }
    }

    /// Worker thread that processes TTS commands
    fn worker_thread(inbox: Arc<Inbox>, volume: Arc<Mutex<f32>>) {
        #[cfg(target_os = "macos")]
        let synthesizer = super::system_macos::SystemTts::new();

        #[cfg(target_os = "windows")]
        let synthesizer = super::system_windows::SystemTts::new();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create TTS runtime");

        runtime.block_on(async {
            let mut source = TtsProvider::System;
            let mut profile = Arc::new(TtsProfile::default());
            let mut client = None;
            let mut playback: Option<futures::future::LocalBoxFuture<'_, anyhow::Result<()>>> =
                None;
            loop {
                match inbox.next(playback.is_none()) {
                    Some(TtsCommand::SetSource(provider, settings)) => {
                        source = provider;
                        profile = Arc::new(settings);
                        playback = None;
                    }
                    Some(TtsCommand::Stop) => {
                        playback = None;
                        #[cfg(any(target_os = "macos", target_os = "windows"))]
                        if let Some(ref synth) = synthesizer {
                            synth.stop();
                        }
                    }
                    Some(TtsCommand::Shutdown) => break,
                    None => {
                        if let Some(active) = playback.as_mut() {
                            tokio::select! {
                                _ = inbox.ready.notified() => {}
                                result = active => {
                                    if let Err(err) = result {
                                        error!("TTS synthesis failed: {err:#}");
                                    }
                                    playback = None;
                                }
                            }
                        } else {
                            inbox.ready.notified().await;
                        }
                    }
                    Some(TtsCommand::Speak(message)) => {
                        let current_volume = *volume.lock();
                        if source != TtsProvider::System {
                            if profile.api_key.is_empty() || profile.model.is_none() {
                                continue;
                            }
                            if client.is_none() {
                                match super::cloud::client() {
                                    Ok(c) => client = Some(c),
                                    Err(err) => {
                                        error!("TTS client: {err}");
                                        continue;
                                    }
                                }
                            }
                            let client = client.as_ref().unwrap().clone();
                            let profile = profile.clone();
                            playback = Some(Box::pin(async move {
                                super::cloud::speak(
                                    &client,
                                    source,
                                    &profile,
                                    &message.text,
                                    current_volume,
                                )
                                .await
                            }));
                            continue;
                        }

                        #[cfg(any(target_os = "macos", target_os = "windows"))]
                        if let Some(ref synth) = synthesizer {
                            synth.speak(&message.text, current_volume);
                        }

                        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                        tracing::info!("TTS (not implemented): {}", message.text);
                    }
                }
            }
        });
    }

    /// Queue a message for TTS
    pub fn speak(&self, message: TtsMessage) {
        // Check if this message type is enabled
        let enabled = self.enabled.lock();
        let should_speak = match message.message_type {
            TtsMessageType::Preview => true,
            TtsMessageType::Danmu => enabled.danmu,
            TtsMessageType::Gift => enabled.gift,
            TtsMessageType::SuperChat => enabled.superchat,
        };
        drop(enabled);

        if should_speak {
            self.inbox.send(TtsCommand::Speak(message));
        }
    }

    /// Set which message types are enabled for TTS
    pub fn set_enabled(&self, enabled: TtsEnabled) {
        *self.enabled.lock() = enabled;
    }

    /// Set the TTS volume (0.0 - 1.0)
    pub fn set_volume(&self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        *self.volume.lock() = volume;
    }

    pub fn set_source(&self, provider: TtsProvider, profile: TtsProfile) {
        self.inbox.send(TtsCommand::SetSource(provider, profile));
    }

    /// Stop current speech and clear the queue
    pub fn stop(&self) {
        self.inbox.send(TtsCommand::Stop);
    }

    /// Speak a test message
    pub fn test(&self) {
        self.inbox.send(TtsCommand::Speak(TtsMessage::new(
            TtsMessageType::Preview,
            "这是一条测试语音".to_string(),
        )));
    }
}

impl Default for TtsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TtsManager {
    fn drop(&mut self) {
        self.inbox.send(TtsCommand::Shutdown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_danmu_survives_active_playback() {
        let inbox = Inbox::default();
        let take = || match inbox.next(true).unwrap() {
            TtsCommand::Speak(message) => message.text,
            _ => panic!("expected speech"),
        };
        let send =
            |kind, text: &str| inbox.send(TtsCommand::Speak(TtsMessage::new(kind, text.into())));
        send(TtsMessageType::Danmu, "already playing");
        assert_eq!(take(), "already playing");
        send(TtsMessageType::Gift, "gift 1");
        for n in 0..1000 {
            send(TtsMessageType::Danmu, &n.to_string());
            assert!(inbox.next(false).is_none());
        }
        send(TtsMessageType::Preview, "preview");
        send(TtsMessageType::Gift, "gift 2");
        send(TtsMessageType::SuperChat, "SC");
        send(TtsMessageType::Danmu, "latest");
        for expected in ["SC", "gift 1", "gift 2", "preview", "latest"] {
            assert_eq!(take(), expected);
        }
        assert!(inbox.next(true).is_none());
    }
}
