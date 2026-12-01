use super::{dashscope_audio, volcengine};
use crate::config::{SpeechModel, TtsProfile, TtsProvider};
use anyhow::{anyhow, bail, ensure, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Cursor, time::Duration};

const ALIYUN_MODELS: &str = "https://dashscope.aliyuncs.com/api/v1/models";
const ALIYUN_SYNTHESIZER: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/audio/tts/SpeechSynthesizer";
const ALIYUN_SPEECH: &str =
    "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
const OPENROUTER_SPEECH: &str = "https://openrouter.ai/api/v1/audio/speech";

pub(super) fn client() -> Result<Client> {
    // TTS APIs have fixed HTTPS endpoints. In particular, X-Api-Key isn't
    // one of the standard credentials reqwest strips on cross-host redirects.
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(45))
        .build()?)
}

pub(super) async fn bounded_body(mut response: reqwest::Response) -> Result<Vec<u8>> {
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= MAX_BYTES - body.len(), "响应过大");
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Deserialize)]
struct Catalog {
    data: Vec<Value>,
}

// A TTS capability alone doesn't guarantee compatibility: some models require
// WebSocket streaming or a previously cloned voice. Pick a documented HTTP
// protocol and stock voice; never offer a preset absent from the live catalog.
fn aliyun_preset(id: &str) -> Option<(&'static str, &'static [&'static str])> {
    // Stock voices from the CosyVoice, Qwen-Audio-TTS and Qwen-TTS voice
    // lists. DashScope's model catalog does not include a voice list.
    match id {
        "cosyvoice-v2" => Some((
            ALIYUN_SYNTHESIZER,
            &["longxiaochun_v2", "longxiaoxia_v2", "longanli", "longanwen"],
        )),
        "cosyvoice-v3-plus" | "cosyvoice-v3-flash" => Some((
            ALIYUN_SYNTHESIZER,
            &[
                "longanyang",
                "longanhuan_v3",
                "longxiaochun_v3",
                "longjielidou_v3",
            ],
        )),
        "qwen-audio-3.1-tts-plus" | "qwen-audio-3.1-tts-flash" => Some((
            ALIYUN_SYNTHESIZER,
            &[
                "longanhuan_v3.1",
                "longanlingxin_v3.1",
                "xunanchuan_v3.1",
                "yuxiaoyun_v3.1",
            ],
        )),
        "qwen-audio-3.0-tts-plus" | "qwen-audio-3.0-tts-flash" => Some((
            ALIYUN_SYNTHESIZER,
            &[
                "longanhuan_v3.6",
                "longanlingxin",
                "longanlufeng",
                "longanfengyue",
            ],
        )),
        _ => ["qwen-tts", "qwen3-tts-flash"]
            .iter()
            .any(|base| {
                id == *base
                    || id
                        .strip_prefix(base)
                        .and_then(|s| s.strip_prefix('-'))
                        .is_some_and(|s| {
                            s == "latest"
                                || chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
                        })
            })
            .then_some((ALIYUN_SPEECH, &["Cherry", "Serena", "Ethan", "Chelsie"])),
    }
}

/// Provider metadata, kept out of the persisted playback configuration.
#[derive(Debug, Clone)]
pub struct CatalogModel {
    pub default: SpeechModel,
    pub voices: Vec<String>,
}

impl CatalogModel {
    pub fn selection(&self, preferred: Option<&String>) -> SpeechModel {
        let mut selected = self.default.clone();
        if let Some(voice) = preferred.filter(|v| self.voices.contains(v)) {
            selected.voice = Some(voice.clone());
        }
        selected
    }
}

fn openrouter_model(item: &Value) -> Option<CatalogModel> {
    let id = item["id"].as_str()?;
    let speech = item["output_modalities"]
        .as_array()?
        .iter()
        .find(|m| m["type"] == "speech")?;
    let params = &speech["supported_parameters"];
    let formats = params["response_format"]["values"].as_array()?;
    let format = ["mp3", "wav"]
        .into_iter()
        .find(|f| formats.iter().any(|v| v == f))?;
    let voices: Vec<String> = params["voice"]["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect();
    let voice = voices
        .iter()
        .find(|v| v.starts_with("zh-CN"))
        .or_else(|| voices.first())
        .cloned();
    Some(CatalogModel {
        default: SpeechModel {
            id: id.into(),
            voice,
            format: format.into(),
        },
        voices,
    })
}

#[derive(Deserialize)]
struct AliyunPage {
    total: usize,
    models: Vec<AliyunModel>,
}

#[derive(Deserialize)]
struct AliyunModel {
    model: String,
    capabilities: Vec<String>,
}

async fn catalog_request<T: serde::de::DeserializeOwned>(
    request: reqwest::RequestBuilder,
) -> Result<T> {
    let response = request.send().await.context("无法连接模型服务")?;
    let status = response.status();
    ensure!(
        status.is_success(),
        "模型请求失败（HTTP {status}），请检查 Key 后重试"
    );
    response.json().await.context("无法读取服务商模型列表")
}

pub async fn list_models(provider: TtsProvider, api_key: &str) -> Result<Vec<CatalogModel>> {
    ensure!(!api_key.is_empty(), "请先输入 API Key");
    let client = client()?;
    let mut models = match provider {
        TtsProvider::Aliyun => {
            #[derive(Deserialize)]
            struct Response {
                output: AliyunPage,
            }
            let mut models = Vec::new();
            let mut received = 0;
            for page in 1.. {
                let response: Response = catalog_request(
                    client
                        .get(ALIYUN_MODELS)
                        .bearer_auth(api_key)
                        .query(&[("capabilities", "TTS")])
                        .query(&[("page_no", page), ("page_size", 100)]),
                )
                .await?;
                let page = response.output;
                if page.models.is_empty() {
                    break;
                }
                received += page.models.len();
                models.extend(page.models.into_iter().filter_map(|m| {
                    let (_, voices) = aliyun_preset(&m.model)?;
                    m.capabilities
                        .iter()
                        .any(|c| c == "TTS")
                        .then(|| CatalogModel {
                            default: SpeechModel {
                                id: m.model,
                                voice: Some(voices[0].into()),
                                format: "pcm".into(),
                            },
                            voices: voices.iter().map(|v| (*v).to_owned()).collect(),
                        })
                }));
                if received >= page.total {
                    break;
                }
            }
            models
        }
        TtsProvider::OpenRouter => {
            let catalog: Catalog = catalog_request(
                client
                    .get(format!("{OPENROUTER_SPEECH}/models"))
                    .bearer_auth(api_key),
            )
            .await?;
            catalog.data.iter().filter_map(openrouter_model).collect()
        }
        TtsProvider::Volcengine => volcengine::list_models(&client).await?,
        TtsProvider::System => bail!("系统声源无需获取模型"),
    };
    models.sort_by(|a, b| a.default.id.cmp(&b.default.id));
    models.dedup_by(|a, b| a.default.id == b.default.id);
    Ok(models)
}

fn speech_request(
    provider: TtsProvider,
    model: &SpeechModel,
    text: &str,
) -> Result<(&'static str, Value)> {
    Ok(match provider {
        TtsProvider::Aliyun => {
            let (url, voices) = aliyun_preset(&model.id).context("不支持的阿里云模型")?;
            let voice = model.voice.as_deref().unwrap_or(voices[0]);
            let mut input = json!({"text": text, "voice": voice});
            if url == ALIYUN_SYNTHESIZER {
                input["format"] = json!("pcm");
                input["sample_rate"] = json!(dashscope_audio::SAMPLE_RATE);
            }
            (url, json!({"model":model.id,"input":input}))
        }
        TtsProvider::OpenRouter => {
            let mut body =
                json!({"model": model.id, "input": text, "response_format": model.format});
            if let Some(voice) = &model.voice {
                body["voice"] = json!(voice);
            }
            (OPENROUTER_SPEECH, body)
        }
        TtsProvider::Volcengine => volcengine::speech_request(model, text)?,
        TtsProvider::System => bail!("系统声源不使用云端合成"),
    })
}

pub(super) async fn speak(
    client: &Client,
    provider: TtsProvider,
    profile: &TtsProfile,
    text: &str,
    volume: f32,
) -> Result<()> {
    let model = profile.model.as_ref().context("请先选择 TTS 模型")?;
    ensure!(!profile.api_key.is_empty(), "请先设置 API Key");
    let (url, body) = speech_request(provider, model, text)?;
    let request = client.post(url).json(&body);
    let source: Box<dyn rodio::Source<Item = i16> + Send> = if provider == TtsProvider::Aliyun {
        let response = request
            .bearer_auth(&profile.api_key)
            .header("X-DashScope-SSE", "enable")
            .send()
            .await?;
        Box::new(
            dashscope_audio::read(response)
                .await
                .with_context(|| format!("阿里云 TTS（{}）", model.id))?,
        )
    } else {
        let audio = if provider == TtsProvider::Volcengine {
            volcengine::synthesize(request, &profile.api_key, &model.id).await?
        } else {
            bounded_body(
                request
                    .bearer_auth(&profile.api_key)
                    .send()
                    .await?
                    .error_for_status()?,
            )
            .await?
        };
        Box::new(
            rodio::Decoder::new(Cursor::new(audio))
                .with_context(|| format!("无法解码 {provider:?} 合成音频"))?,
        )
    };
    let (_stream, handle) = rodio::OutputStream::try_default().context("无法打开音频设备")?;
    let sink = rodio::Sink::try_new(&handle).map_err(|e| anyhow!("无法启动播放：{e}"))?;
    sink.set_volume(volume);
    sink.append(source);
    // Yield to the worker so changing providers or stopping drops the sink.
    while !sink.empty() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliyun_only_offers_models_usable_with_preset_voices_over_http() {
        for (id, expected) in [
            ("qwen3-tts-flash-2025-11-27", true),
            ("qwen-tts", true),
            ("qwen3-tts-flash-realtime", false),
            ("qwen3-tts-vc-flash", false),
            ("qwen-omni-turbo", false),
            ("qwen3-asr-flash", false),
            ("cosyvoice-v3-plus", true),
            ("cosyvoice-v3.5-plus", false),
        ] {
            assert_eq!(aliyun_preset(id).is_some(), expected, "{id}");
        }
    }

    #[test]
    fn openrouter_requires_speech_and_a_decodable_format() {
        let mut item = json!({"id":"test/model", "output_modalities":[{"type":"speech",
            "supported_parameters":{"response_format":{"values":["pcm","wav"]},"voice":{"values":["Puck","Kore"]}}}]});
        let catalog = openrouter_model(&item).unwrap();
        assert_eq!(catalog.voices, ["Puck", "Kore"]);
        let model = catalog.selection(Some(&"Kore".into()));
        assert_eq!(model.format, "wav");
        assert_eq!(model.voice.as_deref(), Some("Kore"));
        let (url, body) = speech_request(TtsProvider::OpenRouter, &model, "你好").unwrap();
        assert_eq!(url, OPENROUTER_SPEECH);
        assert_eq!(
            body,
            json!({"model":"test/model","input":"你好","voice":"Kore","response_format":"wav"})
        );
        item["output_modalities"][0]["type"] = json!("audio");
        assert!(openrouter_model(&item).is_none());
    }

    #[test]
    fn aliyun_routes_each_family_to_its_http_protocol() {
        for (id, endpoint, voice) in [
            ("cosyvoice-v3-flash", ALIYUN_SYNTHESIZER, "longanyang"),
            ("qwen3-tts-flash", ALIYUN_SPEECH, "Cherry"),
        ] {
            let model = SpeechModel {
                id: id.into(),
                voice: None,
                format: "wav".into(),
            };
            let (url, body) = speech_request(TtsProvider::Aliyun, &model, "测试").unwrap();
            assert_eq!(url, endpoint);
            assert_eq!(body["model"], id);
            assert_eq!(body["input"]["text"], "测试");
            assert_eq!(body["input"]["voice"], voice);
            if endpoint == ALIYUN_SYNTHESIZER {
                assert_eq!(body["input"]["format"], "pcm");
                assert_eq!(body["input"]["sample_rate"], 24_000);
            } else {
                assert!(body["input"].get("format").is_none());
            }
            let alternative = aliyun_preset(id).unwrap().1[1];
            let selected = SpeechModel {
                voice: Some(alternative.into()),
                ..model
            };
            let (_, body) = speech_request(TtsProvider::Aliyun, &selected, "测试").unwrap();
            assert_eq!(body["input"]["voice"], alternative);
        }
    }
}
