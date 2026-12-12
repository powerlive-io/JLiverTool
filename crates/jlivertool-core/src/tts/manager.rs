//! TTS Manager - orchestrates TTS functionality

use parking_lot::Mutex;
use std::sync::Arc;
use std::thread;
use tokio::sync::{oneshot, Notify};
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

impl TtsEnabled {
    fn allows(&self, kind: &TtsMessageType) -> bool {
        match kind {
            TtsMessageType::Preview => true,
            TtsMessageType::Danmu => self.danmu,
            TtsMessageType::Gift => self.gift,
            TtsMessageType::SuperChat => self.superchat,
        }
    }
}

struct Speech {
    text: String,
    provider: TtsProvider,
    profile: Arc<TtsProfile>,
    volume: f32,
}

/// Admission, dequeue and invalidation share a lock. Dropping the sender
/// cancels only the utterance that was active at the time of the change.
#[derive(Default)]
struct State {
    enabled: TtsEnabled,
    queue: TtsQueue,
    active: Option<(TtsMessageType, oneshot::Sender<()>)>,
    provider: TtsProvider,
    profile: Arc<TtsProfile>,
    volume: f32,
    shutdown: bool,
}

impl State {
    fn retain(&mut self, keep: impl Fn(&TtsMessageType) -> bool) {
        self.queue.retain(&keep);
        if self.active.as_ref().is_some_and(|(kind, _)| !keep(kind)) {
            self.active = None;
        }
    }

    fn stop(&mut self) {
        self.queue.clear();
        self.active = None;
    }

    fn next(&mut self) -> Option<(Speech, oneshot::Receiver<()>)> {
        let message = self.queue.pop()?;
        let (cancel, cancelled) = oneshot::channel();
        self.active = Some((message.message_type, cancel));
        let speech = Speech {
            text: message.text,
            provider: self.provider,
            profile: self.profile.clone(),
            volume: self.volume,
        };
        Some((speech, cancelled))
    }
}

#[derive(Default)]
struct Inbox {
    state: Mutex<State>,
    ready: Notify,
}

impl Inbox {
    async fn run(
        &self,
        mut play: impl AsyncFnMut(Speech) -> anyhow::Result<()>,
        stop_native: impl Fn(),
    ) {
        loop {
            let next = {
                let mut state = self.state.lock();
                if state.shutdown {
                    return;
                }
                state.next()
            };
            let Some((speech, cancelled)) = next else {
                self.ready.notified().await;
                continue;
            };
            let native = speech.provider == TtsProvider::System;
            // Dropping cloud::speak cancels the request or drops its rodio
            // sink and stream. Native engines additionally need a stop call.
            tokio::select! {
                biased;
                _ = cancelled => {
                    if native {
                        stop_native();
                    }
                }
                result = play(speech) => {
                    if let Err(err) = result {
                        error!("TTS synthesis failed: {err:#}");
                    }
                }
            }
            self.state.lock().active = None;
        }
    }
}

/// TTS Manager - main interface for TTS functionality
pub struct TtsManager {
    inbox: Arc<Inbox>,
}

impl TtsManager {
    /// Create a new TTS manager
    pub fn new() -> Self {
        let inbox = Arc::new(Inbox::default());
        inbox.state.lock().volume = 1.0;
        let worker_inbox = inbox.clone();
        thread::spawn(move || Self::worker_thread(worker_inbox));
        Self { inbox }
    }

    /// Worker thread that processes TTS commands
    fn worker_thread(inbox: Arc<Inbox>) {
        #[cfg(target_os = "macos")]
        let synthesizer = super::system_macos::SystemTts::new();

        #[cfg(target_os = "windows")]
        let synthesizer = super::system_windows::SystemTts::new();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create TTS runtime");

        let mut client = None;
        runtime.block_on(inbox.run(
            async |speech| {
                if speech.provider != TtsProvider::System {
                    if speech.profile.api_key.is_empty() || speech.profile.model.is_none() {
                        return Ok(());
                    }
                    if client.is_none() {
                        client = Some(super::cloud::client()?);
                    }
                    return super::cloud::speak(
                        client.as_ref().unwrap(),
                        speech.provider,
                        &speech.profile,
                        &speech.text,
                        speech.volume,
                    )
                    .await;
                }

                #[cfg(any(target_os = "macos", target_os = "windows"))]
                if let Some(ref synth) = synthesizer {
                    synth.speak(&speech.text, speech.volume);
                    while synth.is_speaking() {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                tracing::debug!("System TTS is unavailable on this platform");
                Ok(())
            },
            || {
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                if let Some(ref synth) = synthesizer {
                    synth.stop();
                }
            },
        ));
    }

    /// Queue a message for TTS
    pub fn speak(&self, message: TtsMessage) {
        let mut state = self.inbox.state.lock();
        if state.enabled.allows(&message.message_type) {
            state.queue.push(message);
            self.inbox.ready.notify_one();
        }
    }

    /// Discard speech from the previous room, but not explicit previews.
    pub fn room_changed(&self) {
        self.inbox
            .state
            .lock()
            .retain(|kind| *kind == TtsMessageType::Preview);
    }

    /// Set which message types are enabled for TTS
    pub fn set_enabled(&self, enabled: TtsEnabled) {
        let mut state = self.inbox.state.lock();
        state.retain(|kind| enabled.allows(kind));
        state.enabled = enabled;
    }

    /// Set the TTS volume (0.0 - 1.0)
    pub fn set_volume(&self, volume: f32) {
        self.inbox.state.lock().volume = volume.clamp(0.0, 1.0);
    }

    pub fn set_source(&self, provider: TtsProvider, profile: TtsProfile) {
        let mut state = self.inbox.state.lock();
        state.stop();
        state.provider = provider;
        state.profile = Arc::new(profile);
    }

    /// Stop current speech and clear the queue
    pub fn stop(&self) {
        self.inbox.state.lock().stop();
    }

    /// Speak a test message
    pub fn test(&self) {
        self.speak(TtsMessage::new(
            TtsMessageType::Preview,
            "这是一条测试语音".to_string(),
        ));
    }
}

impl Default for TtsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TtsManager {
    fn drop(&mut self) {
        let mut state = self.inbox.state.lock();
        state.stop();
        state.shutdown = true;
        self.inbox.ready.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use tokio_test::{assert_pending, assert_ready, task};

    const ALL: TtsEnabled = TtsEnabled {
        danmu: true,
        gift: true,
        superchat: true,
    };

    fn manager() -> TtsManager {
        let tts = TtsManager {
            inbox: Arc::default(),
        };
        tts.set_enabled(ALL);
        tts
    }

    // Drive the real worker one poll at a time. Each utterance stays active
    // until the test sends completion or the worker drops the receiver.
    #[derive(Default)]
    struct Player {
        started: RefCell<Option<(Speech, oneshot::Sender<()>)>>,
        native_stops: Cell<usize>,
    }

    impl Player {
        async fn run(&self, inbox: Arc<Inbox>) {
            inbox
                .run(
                    async |speech| {
                        let (done, wait) = oneshot::channel();
                        assert!(self.started.replace(Some((speech, done))).is_none());
                        wait.await?;
                        Ok(())
                    },
                    || self.native_stops.set(self.native_stops.get() + 1),
                )
                .await;
        }

        fn playing(&self, expected: &str) -> oneshot::Sender<()> {
            let (speech, done) = self.started.take().expect("expected speech");
            assert_eq!(speech.text, expected);
            done
        }
    }

    #[test]
    fn only_the_latest_danmu_survives_active_playback() {
        let tts = manager();
        let player = Player::default();
        let mut worker = task::spawn(player.run(tts.inbox.clone()));
        let send = |kind, text: &str| tts.speak(TtsMessage::new(kind, text.into()));
        send(TtsMessageType::Danmu, "already playing");
        assert_pending!(worker.poll());
        let active = player.playing("already playing");
        send(TtsMessageType::Gift, "gift 1");
        for n in 0..1000 {
            send(TtsMessageType::Danmu, &n.to_string());
        }
        send(TtsMessageType::Preview, "preview");
        send(TtsMessageType::Gift, "gift 2");
        send(TtsMessageType::SuperChat, "SC");
        send(TtsMessageType::Danmu, "latest");
        active.send(()).unwrap();
        for expected in ["SC", "gift 1", "gift 2", "preview", "latest"] {
            assert_pending!(worker.poll());
            player.playing(expected).send(()).unwrap();
        }
        assert_pending!(worker.poll());
        assert!(player.started.borrow().is_none());
    }

    #[test]
    fn room_change_stops_auto_and_preserves_previews_and_new_messages() {
        let tts = manager();
        let player = Player::default();
        let mut worker = task::spawn(player.run(tts.inbox.clone()));
        tts.speak(TtsMessage::danmu("old", "active"));
        assert_pending!(worker.poll());
        let old = player.playing("old 说: active");
        tts.speak(TtsMessage::gift("old", "gift", 1));
        tts.speak(TtsMessage::superchat("old", 10, "SC"));
        tts.test();
        tts.room_changed();
        tts.speak(TtsMessage::danmu("new", "first"));
        assert_pending!(worker.poll());
        assert!(old.is_closed());
        assert_eq!(player.native_stops.get(), 1);
        let preview = player.playing("这是一条测试语音");
        preview.send(()).unwrap();
        assert_pending!(worker.poll());
        player.playing("new 说: first").send(()).unwrap();

        tts.test();
        assert_pending!(worker.poll());
        let preview = player.playing("这是一条测试语音");
        tts.room_changed();
        tts.set_enabled(TtsEnabled::default());
        assert_pending!(worker.poll());
        assert!(!preview.is_closed());
        assert_eq!(player.native_stops.get(), 1);
    }

    #[test]
    fn disabling_filters_pending_and_cancels_only_matching_active_speech() {
        let tts = manager();
        let player = Player::default();
        let mut worker = task::spawn(player.run(tts.inbox.clone()));
        tts.speak(TtsMessage::new(TtsMessageType::Gift, "active".into()));
        assert_pending!(worker.poll());
        let active = player.playing("active");
        tts.speak(TtsMessage::gift("old", "gift", 1));
        tts.speak(TtsMessage::danmu("old", "danmu"));
        tts.speak(TtsMessage::new(TtsMessageType::SuperChat, "kept".into()));
        tts.test();
        tts.set_enabled(TtsEnabled {
            danmu: false,
            ..ALL
        });
        assert_pending!(worker.poll());
        assert!(!active.is_closed());
        tts.set_enabled(TtsEnabled { gift: false, ..ALL });
        tts.speak(TtsMessage::gift("ignored", "gift", 1));
        tts.set_enabled(ALL);
        assert_pending!(worker.poll());
        assert!(active.is_closed());
        assert_eq!(player.native_stops.get(), 1);
        player.playing("kept").send(()).unwrap();
        assert_pending!(worker.poll());
        player.playing("这是一条测试语音").send(()).unwrap();
        assert_pending!(worker.poll());
        assert!(player.started.borrow().is_none());
    }

    #[test]
    fn source_change_interrupts_native_and_drops_cloud_playback() {
        let tts = manager();
        let player = Player::default();
        let mut worker = task::spawn(player.run(tts.inbox.clone()));
        tts.test();
        assert_pending!(worker.poll());
        let native = player.playing("这是一条测试语音");
        tts.speak(TtsMessage::gift("stale", "gift", 1));
        tts.set_source(TtsProvider::Aliyun, TtsProfile::default());
        tts.test();
        assert_pending!(worker.poll());
        assert!(native.is_closed());
        assert_eq!(player.native_stops.get(), 1);
        let (speech, cloud) = player.started.take().unwrap();
        assert_eq!(speech.provider, TtsProvider::Aliyun);
        assert_eq!(speech.text, "这是一条测试语音");
        tts.set_source(TtsProvider::System, TtsProfile::default());
        assert_pending!(worker.poll());
        assert!(cloud.is_closed());
        assert_eq!(player.native_stops.get(), 1);
        tts.test();
        assert_pending!(worker.poll());
        let last = player.playing("这是一条测试语音");
        drop(tts);
        assert_ready!(worker.poll());
        assert!(last.is_closed());
        assert_eq!(player.native_stops.get(), 2);
    }
}
