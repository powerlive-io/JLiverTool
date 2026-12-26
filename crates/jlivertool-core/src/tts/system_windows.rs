//! Windows native TTS using SAPI (Speech API)

use tracing::{debug, error, warn};
use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::S_FALSE;
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// Windows system TTS using SAPI
pub struct SystemTts {
    // Fields drop in declaration order: release the interface before COM.
    voice: ISpVoice,
    _apartment: Option<ComApartment>,
}

struct ComApartment;

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

impl SystemTts {
    /// Create a new SystemTts instance
    pub fn new() -> Option<Self> {
        unsafe {
            // Initialize COM for this thread
            let com_result = CoInitializeEx(None, COINIT_MULTITHREADED);
            // Both S_OK and S_FALSE must be balanced, including on early return.
            let apartment = if com_result.is_ok() {
                Some(ComApartment)
            } else {
                // COM might already be initialized, which is fine
                debug!("COM initialization returned: {:?}", com_result);
                None
            };

            // Create SpVoice instance
            let voice: ISpVoice = match CoCreateInstance(&SpVoice, None, CLSCTX_ALL) {
                Ok(v) => v,
                Err(e) => {
                    error!("Failed to create SpVoice: {:?}", e);
                    return None;
                }
            };

            debug!("SpVoice created successfully");

            Some(Self {
                voice,
                _apartment: apartment,
            })
        }
    }

    /// Start speaking without blocking the worker.
    pub fn speak(&self, text: &str, volume: f32) {
        unsafe {
            // Set volume (SAPI uses 0-100 scale)
            let sapi_volume = (volume * 100.0).clamp(0.0, 100.0) as u16;
            if let Err(e) = self.voice.SetVolume(sapi_volume) {
                warn!("Failed to set volume: {:?}", e);
            }

            // Convert text to BSTR
            let bstr = BSTR::from(text);

            if let Err(e) = self.voice.Speak(&bstr, SPF_ASYNC.0 as u32, None) {
                error!("Failed to speak: {:?}", e);
            }
        }
    }

    /// Stop current speech
    pub fn stop(&self) {
        unsafe {
            // Purge all queued speech by speaking empty string with purge flag
            let empty = BSTR::new();
            let _ = self
                .voice
                .Speak(&empty, (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
        }
    }

    /// Check if currently speaking
    pub fn is_speaking(&self) -> bool {
        // The projected WaitUntilDone maps both S_OK and S_FALSE to Ok(()).
        // Keep the raw HRESULT: S_FALSE means the zero-timeout poll timed out.
        let status = unsafe { (self.voice.vtable().WaitUntilDone)(self.voice.as_raw(), 0) };
        if status.is_err() {
            warn!("WaitUntilDone failed: {:?}", status);
            self.stop();
        }
        status == S_FALSE
    }
}

impl Drop for SystemTts {
    fn drop(&mut self) {
        self.stop();
    }
}
