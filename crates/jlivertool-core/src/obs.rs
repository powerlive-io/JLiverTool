//! Desktop OBS microphone control. OBS, not the saved config, owns the mute state.

use crate::config::ConfigStore;
use anyhow::{bail, Context, Result};
use futures::{stream, StreamExt, TryStreamExt};
use obws::{
    client::{ConnectConfig, HandshakeError},
    events::Event,
    requests::EventSubscription,
    responses::{StatusCode, WebSocketCloseCode},
    Client,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, future::Future, net::Ipv6Addr, time::Duration};
use tokio::{sync::mpsc::UnboundedReceiver, time};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsConnection {
    pub host: String,
    pub port: u16,
    pub password: String,
}

impl Default for ObsConnection {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 4455,
            password: String::new(),
        }
    }
}

impl fmt::Debug for ObsConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObsConnection")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl ObsConnection {
    pub fn from_fields(host: &str, port: &str, password: String) -> Result<Self, &'static str> {
        let host = host.trim();
        let host = if let Ok(ip) = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host)
            .parse::<Ipv6Addr>()
        {
            format!("[{ip}]")
        } else if !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        {
            host.to_ascii_lowercase()
        } else {
            return Err("请填写 OBS 所在电脑的 IP 或主机名，不含协议、端口或路径");
        };
        let port = port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("端口须在 1–65535 之间")?;
        Ok(Self {
            host,
            port,
            password,
        })
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsConfig {
    pub enabled: bool,
    pub connection: ObsConnection,
    pub microphone: Option<String>,
}

#[derive(Debug)]
pub enum ObsCommand {
    Connect(ObsConnection),
    Disconnect,
    Select {
        session: u64,
        input: Option<String>,
    },
    SetMuted {
        session: u64,
        input: String,
        muted: bool,
    },
}

#[derive(Clone, Debug, Default)]
pub enum ObsState {
    #[default]
    Disconnected,
    Connecting,
    Unavailable(String),
    Connected(Mixer),
}

#[derive(Clone, Debug)]
pub struct Mixer {
    pub session: u64,
    pub inputs: BTreeMap<String, bool>,
    pub selected: Option<String>,
}

impl Mixer {
    pub fn microphone(&self) -> Option<(&str, bool)> {
        let name = self.selected.as_deref()?;
        Some((name, *self.inputs.get(name)?))
    }
}

const TIMEOUT: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(5);

/// Failures that require user intervention. Use the protocol code, not the
/// server-controlled close reason, in both the UI and shareable app logs.
fn handshake_rejection(error: &anyhow::Error) -> Option<String> {
    const VERSION_HINT: &str =
        "OBS 协议版本不兼容，请使用 OBS Studio 28 或更高版本的 WebSocket 服务";
    Some(match error.downcast_ref::<obws::Error>()? {
        obws::Error::Handshake(HandshakeError::ConnectionClosed(Some(close))) => {
            let code = u16::from(close.code);
            let hint = if code == WebSocketCloseCode::AuthenticationFailed as u16 {
                "密码认证失败，请从 OBS「显示连接信息」复制服务器密码后重新连接"
            } else if code == WebSocketCloseCode::UnsupportedRpcVersion as u16 {
                VERSION_HINT
            } else {
                "OBS 拒绝握手，请确认端口对应 obs-websocket 5.x 服务"
            };
            format!("{hint}（OBS {code}）")
        }
        obws::Error::NoPassword => "OBS 需要认证，请填写服务器密码后重新连接".into(),
        obws::Error::ObsStudioVersion(..)
        | obws::Error::ObsWebsocketVersion(..)
        | obws::Error::RpcVersion { .. } => VERSION_HINT.into(),
        obws::Error::Handshake(_) => {
            "未完成 OBS WebSocket 握手，请检查服务器和端口后重新连接".into()
        }
        _ => return None,
    })
}

async fn bounded<T>(request: impl Future<Output = obws::Result<T>>) -> Result<T> {
    Ok(time::timeout(TIMEOUT, request)
        .await
        .context("OBS 响应超时")??)
}

/// GetInputList includes video-only inputs, and audio input kinds differ between
/// platforms and plugins. Probe the mute capability instead of guessing by kind.
async fn audio_inputs(client: &Client) -> obws::Result<BTreeMap<String, bool>> {
    let inputs = client.inputs().list(None).await?;
    stream::iter(inputs)
        .map(|input| audio_input(client, input.name))
        .buffer_unordered(8)
        .try_filter_map(futures::future::ok)
        .try_collect()
        .await
}

async fn audio_input(client: &Client, name: String) -> obws::Result<Option<(String, bool)>> {
    match client.inputs().muted(&name).await {
        Ok(muted) => Ok(Some((name, muted))),
        // Non-audio input, or it disappeared between listing and probing.
        Err(obws::Error::Api {
            code: StatusCode::InvalidResourceState | StatusCode::ResourceNotFound,
            ..
        }) => Ok(None),
        Err(error) => Err(error),
    }
}

// Never queue a click for a microphone that is currently offline.
async fn next_connection(commands: &mut UnboundedReceiver<ObsCommand>) -> Option<ObsCommand> {
    while let Some(cmd) = commands.recv().await {
        if matches!(cmd, ObsCommand::Connect(_) | ObsCommand::Disconnect) {
            return Some(cmd);
        }
    }
    None
}

async fn serve(
    config: &mut ObsConfig,
    store: &ConfigStore,
    session: u64,
    commands: &mut UnboundedReceiver<ObsCommand>,
    publish: &impl Fn(ObsState),
) -> Result<Option<ObsCommand>> {
    let addr = &config.connection;
    let client = tokio::select! {
        cmd = next_connection(commands) => return Ok(cmd),
        result = bounded(Client::connect_with_config(ConnectConfig {
            host: &addr.host, port: addr.port,
            password: (!addr.password.is_empty()).then_some(&addr.password),
            event_subscriptions: Some(EventSubscription::INPUTS | EventSubscription::CONFIG | EventSubscription::GENERAL),
            broadcast_capacity: None,
        })) => result.context("无法连接 OBS，请确认 WebSocket 服务器已启用，地址和端口正确")?,
    };
    // Subscribe before taking the snapshot, so an OBS-side mute while loading is not lost.
    let events = client.events()?;
    futures::pin_mut!(events);
    let mut mixer = Mixer {
        session,
        selected: config.microphone.clone(),
        inputs: bounded(audio_inputs(&client))
            .await
            .context("无法读取 OBS 音频源")?,
    };
    tracing::info!(audio_inputs = mixer.inputs.len(), "OBS WebSocket connected");
    publish(ObsState::Connected(mixer.clone()));
    let mut changing_collection = false;
    loop {
        tokio::select! {
            biased;
            event = events.next() => match event {
                None | Some(Event::ServerStopping | Event::ServerStopped | Event::ExitStarted) => bail!("与 OBS 的连接已断开"),
                Some(Event::CurrentSceneCollectionChanging { .. }) => {
                    changing_collection = true;
                    mixer.inputs.clear();
                }
                Some(Event::CurrentSceneCollectionChanged { .. }) => {
                    mixer.inputs = bounded(audio_inputs(&client)).await.context("无法刷新 OBS 音频源")?;
                    changing_collection = false;
                }
                // OBS forbids requests while replacing a collection. Its intermediate
                // removals must not erase a saved microphone selection either.
                _ if changing_collection => continue,
                Some(Event::InputMuteStateChanged { name, muted }) => {
                    let Some(value) = mixer.inputs.get_mut(&name) else { continue };
                    if *value == muted { continue; }
                    *value = muted;
                    if mixer.selected.as_ref() != Some(&name) { continue; }
                }
                Some(Event::InputNameChanged { old_name, new_name }) => {
                    if let Some(value) = mixer.inputs.remove(&old_name) {
                        mixer.inputs.insert(new_name.clone(), value);
                    } else if !mixer.inputs.contains_key(&new_name) {
                        // A rename between GetInputList and GetInputMute can leave
                        // neither name in the snapshot. Recheck audio capability.
                        mixer.inputs.extend(bounded(audio_input(&client, new_name.clone()))
                            .await.context("无法读取 OBS 音频源")?);
                    }
                    if mixer.selected.as_ref() == Some(&old_name) {
                        mixer.selected = Some(new_name);
                    }
                }
                Some(Event::InputRemoved { name }) => {
                    mixer.inputs.remove(&name);
                    if mixer.selected.as_ref() == Some(&name) { mixer.selected = None; }
                }
                Some(Event::InputCreated { name, .. }) => {
                    mixer.inputs.extend(bounded(audio_input(&client, name)).await.context("无法读取 OBS 音频源")?);
                }
                _ => continue,
            },
            cmd = commands.recv() => match cmd {
                Some(ObsCommand::Select { session: id, input }) => {
                    if id != session || input.as_ref().is_some_and(|s| !mixer.inputs.contains_key(s)) { continue; }
                    mixer.selected = input;
                }
                Some(ObsCommand::SetMuted { session: id, input, muted }) => {
                    if id != session || mixer.microphone().is_none_or(|(name, _)| name != input) { continue; }
                    // Set the state the user requested, not a blind toggle of a potentially
                    // changed state. Never replay this write on reconnect.
                    bounded(client.inputs().set_muted(&input, muted)).await.context("OBS 未确认麦克风静音操作")?;
                    mixer.inputs.insert(input, muted);
                }
                control => return Ok(control),
            }
        }
        if mixer.selected != config.microphone {
            config.microphone.clone_from(&mixer.selected);
            store.set_obs(config).context("无法保存 OBS 麦克风源")?;
        }
        publish(ObsState::Connected(mixer.clone()));
    }
}

pub async fn run(
    store: ConfigStore,
    mut commands: UnboundedReceiver<ObsCommand>,
    publish: impl Fn(ObsState),
) {
    let mut config = store.get_config().obs;
    let mut session = 0;
    loop {
        let control = if !config.enabled {
            publish(ObsState::Disconnected);
            next_connection(&mut commands).await
        } else {
            session += 1;
            publish(ObsState::Connecting);
            match serve(&mut config, &store, session, &mut commands, &publish).await {
                Ok(command) => command,
                Err(error) => {
                    // Don't repeatedly submit a rejected password or an incompatible handshake.
                    if let Some(message) = handshake_rejection(&error) {
                        tracing::warn!(reason = %message, "OBS WebSocket connection rejected");
                        publish(ObsState::Unavailable(message));
                        next_connection(&mut commands).await
                    } else {
                        tracing::debug!(reason = %error, "OBS WebSocket unavailable; retrying");
                        publish(ObsState::Unavailable(format!("{error}，5 秒后重试")));
                        tokio::select! {
                            cmd = next_connection(&mut commands) => cmd,
                            _ = time::sleep(RETRY) => continue,
                        }
                    }
                }
            }
        };
        match control {
            Some(ObsCommand::Connect(addr)) => {
                if (addr.host.as_str(), addr.port)
                    != (config.connection.host.as_str(), config.connection.port)
                {
                    config.microphone = None;
                }
                config.connection = addr;
                config.enabled = true;
            }
            Some(ObsCommand::Disconnect) => config.enabled = false,
            None => return,
            _ => unreachable!("only connection commands leave a session"),
        }
        if let Err(error) = store.set_obs(&config) {
            tracing::warn!("Could not save OBS connection settings: {error}");
        }
    }
}
