//! macOS native TTS using AVSpeechSynthesizer

use objc::rc::{autoreleasepool, StrongPtr};
use objc::runtime::{Class, Object, BOOL, YES};
use objc::{msg_send, sel, sel_impl};
use std::ffi::c_void;
use tracing::{debug, error};

// Looking classes up by name does not tell the linker to load the framework.
#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

/// macOS system TTS using AVSpeechSynthesizer
pub struct SystemTts {
    synthesizer: StrongPtr,
}

impl SystemTts {
    /// Create a new SystemTts instance
    pub fn new() -> Option<Self> {
        autoreleasepool(|| unsafe {
            let cls = Class::get("AVSpeechSynthesizer")?;
            let synthesizer: *mut Object = msg_send![cls, alloc];
            let synthesizer: *mut Object = msg_send![synthesizer, init];

            if synthesizer.is_null() {
                error!("Failed to create AVSpeechSynthesizer");
                return None;
            }

            debug!("AVSpeechSynthesizer created successfully");

            Some(Self {
                synthesizer: StrongPtr::new(synthesizer),
            })
        })
    }

    /// Start speaking without blocking the worker.
    pub fn speak(&self, text: &str, volume: f32) {
        // The long-lived Rust worker has no AppKit run loop to drain temporary
        // objects. The synthesizer retains each utterance once it is queued.
        autoreleasepool(|| unsafe {
            let Some(utterance) = make_utterance(text) else {
                error!("Failed to create AVSpeechUtterance");
                return;
            };
            let _: () = msg_send![*utterance, setVolume: volume];
            let _: () = msg_send![*utterance, setRate: 0.5f32];
            let _: () = msg_send![*self.synthesizer, speakUtterance: *utterance];
        });
    }

    /// Stop current speech
    pub fn stop(&self) {
        autoreleasepool(|| unsafe {
            // AVSpeechBoundaryImmediate = 0
            let _: BOOL = msg_send![*self.synthesizer, stopSpeakingAtBoundary: 0u64];
        });
    }

    /// Check if currently speaking
    pub fn is_speaking(&self) -> bool {
        let speaking: BOOL =
            autoreleasepool(|| unsafe { msg_send![*self.synthesizer, isSpeaking] });
        speaking == YES
    }
}

fn make_utterance(text: &str) -> Option<StrongPtr> {
    unsafe {
        let strings = Class::get("NSString")?;
        let utterances = Class::get("AVSpeechUtterance")?;
        let string: *mut Object = msg_send![strings, alloc];
        let string: *mut Object = msg_send![string,
            initWithBytes: text.as_ptr() as *const c_void
            length: text.len()
            encoding: 4u64 // NSUTF8StringEncoding
        ];
        if string.is_null() {
            return None;
        }
        let string = StrongPtr::new(string);
        let utterance: *mut Object = msg_send![utterances, alloc];
        let utterance: *mut Object = msg_send![utterance, initWithString: *string];
        if utterance.is_null() {
            return None;
        }
        let utterance = StrongPtr::new(utterance);
        if let Some(voices) = Class::get("AVSpeechSynthesisVoice") {
            let lang: *mut Object = msg_send![strings, stringWithUTF8String: c"zh-CN".as_ptr()];
            let voice: *mut Object = msg_send![voices, voiceWithLanguage: lang];
            if !voice.is_null() {
                let _: () = msg_send![*utterance, setVoice: voice];
            }
        }
        Some(utterance)
    }
}

impl Drop for SystemTts {
    fn drop(&mut self) {
        self.stop();
    }
}

#[test]
fn speech_classes_are_available_without_starting_the_ui() {
    for class in [
        "AVSpeechSynthesizer",
        "AVSpeechUtterance",
        "AVSpeechSynthesisVoice",
    ] {
        assert!(Class::get(class).is_some(), "{class} was not loaded");
    }
    let utterance = autoreleasepool(|| make_utterance("弹幕🎙")).unwrap();
    autoreleasepool(|| unsafe {
        let text: *mut Object = msg_send![*utterance, speechString];
        let length: usize = msg_send![text, length];
        assert_eq!(length, "弹幕🎙".encode_utf16().count());
    });
}
