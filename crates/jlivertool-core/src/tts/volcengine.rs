//! Doubao Speech HTTP chunked synthesis. The speech API key is not an IAM
//! credential for ListSpeakers; use the provider's public voice directory
//! without sending credentials. https://www.volcengine.com/docs/6561/1257544

use super::cloud::{bounded_body, CatalogModel};
use crate::config::SpeechModel;
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{header::HeaderValue, Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const DIRECTORY: &str =
    "https://www.volcengine.com/api/doc/getDocDetail?DocumentID=1257544&LibraryID=6561";
const SPEECH: &str = "https://openspeech.bytedance.com/api/v3/tts/unidirectional";
const V1: &str = "seed-tts-1.0";
const V2: &str = "seed-tts-2.0";

pub(super) async fn list_models(client: &Client) -> Result<Vec<CatalogModel>> {
    let response = client.get(DIRECTORY).send().await?.error_for_status()?;
    let document: Value = serde_json::from_slice(&bounded_body(response).await?)?;
    catalog(
        document
            .pointer("/Result/MDContent")
            .and_then(Value::as_str)
            .context("无法读取火山引擎公开音色目录")?,
    )
}

fn catalog(markdown: &str) -> Result<Vec<CatalogModel>> {
    let mut models = BTreeMap::<&str, BTreeSet<String>>::new();
    let mut section = None;
    let mut column = None;
    for line in markdown.lines().map(str::trim) {
        if line.starts_with("## ") {
            section = if line.contains("语音合成模型2.0") {
                Some(V2)
            } else if line.contains("语音合成模型1.0") {
                Some(V1)
            } else {
                None
            };
            column = None;
        }
        let Some(resource) = section else { continue };
        let Some(row) = line.strip_prefix('|') else {
            column = None;
            continue;
        };
        let cells = || {
            row.split('|')
                .map(|cell| cell.trim().trim_matches(['*', '`']))
        };
        if let Some(index) = cells().position(|cell| cell == "voice_type") {
            column = Some(index);
            continue;
        }
        if let Some(id) = column.and_then(|index| cells().nth(index)) {
            if !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                models.entry(resource).or_default().insert(id.into());
            }
        }
    }
    ensure!(!models.is_empty(), "火山引擎目录中未找到兼容的语音合成模型");
    Ok(models
        .into_iter()
        .map(|(id, voices)| {
            let preferred = if id == V2 {
                "zh_female_vv_uranus_bigtts"
            } else {
                "zh_female_shuangkuaisisi_moon_bigtts"
            };
            let voice = voices.get(preferred).or_else(|| voices.first()).cloned();
            CatalogModel {
                default: SpeechModel {
                    id: id.into(),
                    voice,
                    format: "mp3".into(),
                },
                voices: voices.into_iter().collect(),
            }
        })
        .collect())
}

pub(super) fn speech_request(model: &SpeechModel, text: &str) -> Result<(&'static str, Value)> {
    ensure!(
        matches!(model.id.as_str(), V1 | V2),
        "不支持的火山引擎 TTS 模型"
    );
    let voice = model
        .voice
        .as_deref()
        .filter(|s| !s.is_empty())
        .context("请选择火山引擎音色")?;
    Ok((
        SPEECH,
        json!({
            "user": {"uid":"jlivertool"},
            "req_params":{"text":text,"speaker":voice,"audio_params":{"format":"mp3","sample_rate":24000}}
        }),
    ))
}

pub(super) async fn synthesize(
    request: RequestBuilder,
    key: &str,
    resource: &str,
) -> Result<Vec<u8>> {
    let mut key = HeaderValue::from_str(key).context("无效的豆包语音 API Key")?;
    key.set_sensitive(true);
    let response = request
        .header("X-Api-Key", key)
        .header("X-Api-Resource-Id", resource)
        .header("X-Api-Request-Id", uuid::Uuid::new_v4().to_string())
        .send()
        .await?;
    let status = response.status();
    ensure!(
        status.is_success(),
        "火山引擎合成失败（HTTP {status}），请检查豆包语音 Key 和模型开通状态"
    );
    decode(&bounded_body(response).await?)
}

fn decode(body: &[u8]) -> Result<Vec<u8>> {
    #[derive(Deserialize)]
    struct Frame {
        code: i32,
        data: Option<String>,
    }
    let mut audio = Vec::new();
    // Transport chunks are not message boundaries. The API returns a
    // sequence of JSON objects, each with independently base64-encoded data.
    for frame in serde_json::Deserializer::from_slice(body).into_iter::<Frame>() {
        let frame = frame.context("火山引擎返回了无效的音频数据帧")?;
        match frame.code {
            0 => {
                if let Some(data) = frame.data {
                    STANDARD
                        .decode_vec(data, &mut audio)
                        .context("火山引擎音频片段无效")?;
                }
            }
            20_000_000 => {
                ensure!(!audio.is_empty(), "火山引擎未返回音频");
                return Ok(audio);
            }
            code => bail!("火山引擎合成失败（错误码 {code}）"),
        }
    }
    bail!("火山引擎音频流未正常结束")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_only_synthesis_voices_by_resource() {
        let models = catalog("## 豆包语音合成模型2.0 音色列表\n|名称|**voice_type**|\n|Vivi|voice_b|\n|重复|voice_b|\n## 端到端模型\n|voice_type|\n|not_tts|\n## 豆包语音合成模型1.0\n|voice_type|\n|voice_a|").unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].voices, ["voice_a"]);
        assert_eq!(models[1].voices, ["voice_b"]);
        let (url, body) = speech_request(&models[1].default, "你好").unwrap();
        assert_eq!(url, SPEECH);
        assert_eq!(body["req_params"]["speaker"], "voice_b");
        assert_eq!(body["req_params"]["text"], "你好");
        assert!(catalog("new directory format").is_err());
    }

    #[test]
    fn decodes_complete_stream_only() {
        assert_eq!(
            decode(
                br#"{"code":0,"data":"/w=="}{"code":0,"data":null}
            {"code":0,"data":"AQI="}{"code":20000000}"#
            )
            .unwrap(),
            [255, 1, 2]
        );
        for bad in [
            r#"{"code":0,"data":"AQI="}"#,
            r#"{"code":20000000}"#,
            r#"{"code":55000001}"#,
            r#"{"code":0,"data":"!"}"#,
        ] {
            assert!(decode(bad.as_bytes()).is_err());
        }
    }

    #[tokio::test]
    #[ignore = "checks the public Volcengine directory; requires network, no key or synthesis"]
    async fn public_directory_has_compatible_voices() {
        let models = list_models(&super::super::cloud::client().unwrap())
            .await
            .unwrap();
        assert!(models
            .iter()
            .any(|m| m.default.id == V2
                && m.voices.iter().any(|v| v == "zh_female_vv_uranus_bigtts")));
        assert!(models.iter().any(|m| m.default.id == V1));
    }
}
