//! DashScope SSE returns independently base64-encoded audio fragments.
//! Qwen-TTS streams mono signed 16-bit LE PCM at 24 kHz; SpeechSynthesizer
//! must explicitly request the same format and sample rate.

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::Response;
use rodio::buffer::SamplesBuffer;
use serde::Deserialize;

pub(super) const SAMPLE_RATE: u32 = 24_000;

#[derive(Deserialize)]
struct Event {
    code: Option<String>,
    request_id: Option<String>,
    output: Option<Output>,
}

#[derive(Deserialize)]
struct Output {
    finish_reason: Option<String>,
    audio: Option<Audio>,
}

#[derive(Deserialize)]
struct Audio {
    data: Option<String>,
}

// Provider messages may quote input text or a signed URL. Report identifiers
// only, so a user can share the diagnostic.
fn identifier(s: Option<&str>) -> &str {
    s.filter(|s| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    })
    .unwrap_or("unknown")
}

impl Event {
    fn check_error(&self) -> Result<()> {
        if self.code.as_deref().is_some_and(|s| !s.is_empty()) {
            bail!(
                "阿里云合成失败：{}（request_id={}）",
                identifier(self.code.as_deref()),
                identifier(self.request_id.as_deref())
            );
        }
        Ok(())
    }
}

pub(super) async fn read(response: Response) -> Result<SamplesBuffer<i16>> {
    let status = response.status();
    let body = super::cloud::bounded_body(response)
        .await
        .context("读取阿里云音频响应失败")?;
    // Errors can be a regular JSON object rather than an SSE error event.
    if let Ok(event) = serde_json::from_slice::<Event>(&body) {
        event.check_error()?;
        bail!(
            "阿里云未返回音频事件流（HTTP {status}，request_id={}）",
            identifier(event.request_id.as_deref())
        );
    }
    ensure!(status.is_success(), "阿里云合成失败（HTTP {status}）");
    decode(std::str::from_utf8(&body).context("阿里云音频响应不是 UTF-8 事件流")?)
}

fn decode(stream: &str) -> Result<SamplesBuffer<i16>> {
    let mut data = String::new();
    let mut pcm = Vec::new();
    let mut finished = false;
    // Parse complete SSE records, not transport chunks. A record can span
    // several data lines; comments, id, retry and event fields aren't JSON.
    for line in stream.lines().chain(std::iter::once("")) {
        if let Some(value) = line.strip_prefix("data:") {
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
            data.push('\n');
        } else if line.is_empty() && !data.is_empty() {
            if data.trim_end() == "[DONE]" {
                finished = true;
                break;
            }
            let event: Event = serde_json::from_str(&data).context("阿里云返回了无效的音频事件")?;
            data.clear();
            event.check_error()?;
            let output = event.output.context("阿里云音频事件缺少 output")?;
            if let Some(encoded) = output.audio.and_then(|a| a.data) {
                STANDARD
                    .decode_vec(encoded, &mut pcm)
                    .context("阿里云音频片段不是有效的 Base64")?;
            }
            finished |= output.finish_reason.as_deref() == Some("stop");
        }
    }
    ensure!(finished, "阿里云音频流未正常结束");
    ensure!(!pcm.is_empty(), "阿里云合成结束，但未收到音频样本");
    ensure!(
        pcm.len() % 2 == 0,
        "阿里云 PCM 音频不完整（{} 字节）",
        pcm.len()
    );
    let samples: Vec<_> = pcm
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    Ok(SamplesBuffer::new(1, SAMPLE_RATE, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    #[test]
    fn joins_pcm_fragments_even_across_a_sample_boundary() {
        let stream = ":heartbeat\r\n\r\nevent:result\r\ndata:{\"output\":{\"audio\":{\"data\":\"AQD+\"}}}\r\n\r\n\
            data: {\"output\":{\"audio\":{\"data\":\"/w==\"}}}\n\n\
            data: {\"output\":{\"audio\":{\"url\":\"unused\"},\"finish_reason\":\"stop\"}}\n\n";
        let source = decode(stream).unwrap();
        assert_eq!((source.channels(), source.sample_rate()), (1, 24_000));
        assert_eq!(source.collect::<Vec<_>>(), [1, -2]);
    }

    #[test]
    fn refuses_empty_or_partial_audio_and_reports_safe_provider_errors() {
        for stream in [
            "data:{\"output\":{\"finish_reason\":\"stop\"}}\n\n",
            "data:{\"output\":{\"audio\":{\"data\":\"AQI=\"}}}\n\n",
            "data:{\"output\":{\"audio\":{\"data\":\"/w==\"},\"finish_reason\":\"stop\"}}\n\n",
            "data:{\"output\":{\"audio\":{\"data\":\"?\"},\"finish_reason\":\"stop\"}}\n\n",
        ] {
            assert!(decode(stream).is_err());
        }
        let error = decode("event:error\ndata:{\"code\":\"InvalidParameter\",\"request_id\":\"abc-1\",\"message\":\"private\"}\n\n").unwrap_err().to_string();
        assert!(
            error.contains("InvalidParameter")
                && error.contains("abc-1")
                && !error.contains("private")
        );
    }
}
