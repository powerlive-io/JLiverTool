//! Bilibili WebSocket client for danmaku
//!
//! Protocol:
//! - Packet format: [packetLen(4)][headerLen(2)][ver(2)][op(4)][seq(4)][body]
//! - Header is always 16 bytes
//! - Ver 0: Normal JSON
//! - Ver 2: Deflate compressed
//! - Ver 3: Brotli compressed

use crate::bilibili::api::DanmuHost;
use anyhow::{anyhow, bail, Context, Result};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use std::cell::RefCell;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Notify};
use tokio::time::{interval, timeout, Duration, MissedTickBehavior};
use tokio_tungstenite::{
    connect_async, tungstenite::protocol::Message, MaybeTlsStream, WebSocketStream,
};
use tracing::{debug, info, warn};

// Thread-local buffer pool for decompression to reduce allocations
thread_local! {
    static DECOMPRESS_BUFFER: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(64 * 1024));
}

/// WebSocket connection info
#[derive(Debug, Clone)]
pub struct WsInfo {
    pub server: String,
    pub room_id: u64,
    pub uid: u64,
    pub token: String,
    /// Client buvid3 used in auth packet (`buvid` field).
    pub buvid: String,
}

/// WebSocket message operation codes
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageOp {
    KeepAlive = 2,
    KeepAliveReply = 3,
    SendMsg = 4,
    SendMsgReply = 5,
    Auth = 7,
    AuthReply = 8,
}

impl TryFrom<u32> for MessageOp {
    type Error = anyhow::Error;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            2 => Ok(Self::KeepAlive),
            3 => Ok(Self::KeepAliveReply),
            4 => Ok(Self::SendMsg),
            5 => Ok(Self::SendMsgReply),
            7 => Ok(Self::Auth),
            8 => Ok(Self::AuthReply),
            _ => Err(anyhow!("Unknown message op: {}", value)),
        }
    }
}

/// WebSocket body version
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsBodyVer {
    Normal = 0,
    Heartbeat = 1,
    Deflate = 2,
    Brotli = 3,
}

impl TryFrom<u16> for WsBodyVer {
    type Error = anyhow::Error;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Normal),
            1 => Ok(Self::Heartbeat),
            2 => Ok(Self::Deflate),
            3 => Ok(Self::Brotli),
            _ => Err(anyhow!("Unknown body version: {}", value)),
        }
    }
}

/// Parsed WebSocket packet result
#[derive(Debug)]
pub struct PackResult {
    pub packet_len: u32,
    pub header_len: u16,
    pub ver: WsBodyVer,
    pub op: MessageOp,
    pub seq: u32,
    pub body: Vec<Value>,
}

/// WebSocket message builder
pub struct BiliWsMessage {
    buffer: Vec<u8>,
}

impl BiliWsMessage {
    /// Create a new message with operation and body
    pub fn new(op: MessageOp, body: &str) -> Self {
        let body_bytes = body.as_bytes();
        let packet_len = 16 + body_bytes.len();

        let mut buffer = vec![0u8; packet_len];

        // Write header
        Self::write_u32_be(&mut buffer, 0, packet_len as u32); // packet_len
        Self::write_u16_be(&mut buffer, 4, 16); // header_len
        Self::write_u16_be(&mut buffer, 6, 1); // ver
        Self::write_u32_be(&mut buffer, 8, op as u32); // op
        Self::write_u32_be(&mut buffer, 12, 1); // seq

        // Write body
        buffer[16..].copy_from_slice(body_bytes);

        Self { buffer }
    }

    /// Create from raw buffer
    pub fn from_buffer(buffer: Vec<u8>) -> Self {
        Self { buffer }
    }

    /// Get buffer as bytes
    pub fn into_bytes(self) -> Vec<u8> {
        self.buffer
    }

    /// Parse one packet. The socket uses `packets` for batched binary messages.
    pub fn parse(&self) -> Result<PackResult> {
        let mut packets = Self::packets(&self.buffer);
        let packet = packets.next().context("Empty WebSocket message")??;
        if packet.len() != self.buffer.len() {
            bail!("Expected a single WebSocket packet");
        }
        Self::decode(packet)
    }

    /// Both the wire and decompressed payloads use the same framing. Stop
    /// only when the boundary of the next packet cannot be determined.
    fn packets(mut bytes: &[u8]) -> impl Iterator<Item = Result<&[u8]>> {
        std::iter::from_fn(move || {
            if bytes.is_empty() {
                return None;
            }
            let remaining = std::mem::take(&mut bytes);
            if remaining.len() < 16 {
                return Some(Err(anyhow!("Truncated WebSocket header")));
            }
            let len = Self::read_u32_be(remaining, 0) as usize;
            if !(16..=remaining.len()).contains(&len) {
                return Some(Err(anyhow!("Invalid WebSocket packet length: {len}")));
            }
            let (packet, rest) = remaining.split_at(len);
            bytes = rest;
            let header = Self::read_u16_be(packet, 4);
            if header != 16 {
                return Some(Err(anyhow!("Invalid WebSocket header length: {header}")));
            }
            Some(Ok(packet))
        })
    }

    fn decode(packet: &[u8]) -> Result<PackResult> {
        let ver = WsBodyVer::try_from(Self::read_u16_be(packet, 6))?;
        let op = MessageOp::try_from(Self::read_u32_be(packet, 8))?;
        let seq = Self::read_u32_be(packet, 12);
        let data = &packet[16..];
        let mut body = Vec::new();

        match op {
            MessageOp::AuthReply => {
                body.push(serde_json::from_slice(data).context("Invalid WebSocket auth reply")?);
            }
            MessageOp::KeepAliveReply => {
                debug!("Received keepalive reply");
                if data.len() >= 4 {
                    let count = Self::read_u32_be(data, 0);
                    body.push(serde_json::json!({ "count": count }));
                }
            }
            MessageOp::SendMsgReply => {
                debug!("Received msg: length={}, ver={:?}", data.len(), ver);
                match ver {
                    WsBodyVer::Normal => {
                        if let Ok(json) = serde_json::from_slice(data) {
                            body.push(json);
                        }
                    }
                    WsBodyVer::Deflate => {
                        body = Self::decompress(flate2::read::ZlibDecoder::new(data))?;
                    }
                    WsBodyVer::Brotli => {
                        body = Self::decompress(brotli::Decompressor::new(data, 4096))?;
                    }
                    _ => {
                        warn!("Unknown message body version: {:?}", ver);
                    }
                }
            }
            _ => {
                warn!("Unknown message op: {:?}", op);
            }
        }

        Ok(PackResult {
            packet_len: packet.len() as u32,
            header_len: 16,
            ver,
            op,
            seq,
            body,
        })
    }

    fn decompress(decoder: impl Read) -> Result<Vec<Value>> {
        // Match tungstenite's default maximum message size after expansion.
        const MAX_BYTES: u64 = 64 * 1024 * 1024;
        DECOMPRESS_BUFFER.with(|buf| {
            let mut buffer = buf.borrow_mut();
            buffer.clear();
            if decoder.take(MAX_BYTES + 1).read_to_end(&mut buffer)? > MAX_BYTES as usize {
                bail!("Decompressed WebSocket message too large");
            }
            let mut bodies = Vec::new();
            for packet in Self::packets(&buffer) {
                match packet {
                    Ok(packet) => {
                        if let Ok(json) = serde_json::from_slice(&packet[16..]) {
                            bodies.push(json);
                        }
                    }
                    Err(err) if bodies.is_empty() => return Err(err),
                    Err(err) => warn!("Malformed packet after live messages: {err}"),
                }
            }
            Ok(bodies)
        })
    }

    fn read_u32_be(buf: &[u8], offset: usize) -> u32 {
        u32::from_be_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ])
    }

    fn read_u16_be(buf: &[u8], offset: usize) -> u16 {
        u16::from_be_bytes([buf[offset], buf[offset + 1]])
    }

    fn write_u32_be(buf: &mut [u8], offset: usize, value: u32) {
        let bytes = value.to_be_bytes();
        buf[offset..offset + 4].copy_from_slice(&bytes);
    }

    fn write_u16_be(buf: &mut [u8], offset: usize, value: u16) {
        let bytes = value.to_be_bytes();
        buf[offset..offset + 2].copy_from_slice(&bytes);
    }
}

/// WebSocket event
#[derive(Debug, Clone)]
pub enum WsEvent {
    /// Connection ready, emitted only after successful authentication
    Connected,
    /// Authentication successful
    Authenticated,
    /// Received message
    Message(Value),
    /// Heartbeat reply with viewer count
    HeartbeatReply(u32),
    /// Connection closed
    Disconnected,
    /// Error occurred
    Error(String),
}

/// Bilibili WebSocket client
pub struct BiliWebSocket {
    ws_info: WsInfo,
    event_tx: mpsc::UnboundedSender<WsEvent>,
    connected: AtomicBool,
    disconnect: Notify,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const IDLE_TIMEOUT: Duration = Duration::from_secs(70);

// Also reset the public state when the caller aborts the connection task.
struct ConnectionGuard<'a>(&'a BiliWebSocket);

impl Drop for ConnectionGuard<'_> {
    fn drop(&mut self) {
        self.0.connected.store(false, Ordering::SeqCst);
        let _ = self.0.event_tx.send(WsEvent::Disconnected);
    }
}

impl BiliWebSocket {
    /// Create a new WebSocket client
    pub fn new(ws_info: WsInfo) -> (Self, mpsc::UnboundedReceiver<WsEvent>) {
        let (event_tx, event_rx) = mpsc::unbounded_channel();

        let client = Self {
            ws_info,
            event_tx,
            connected: AtomicBool::new(false),
            disconnect: Notify::new(),
        };

        (client, event_rx)
    }

    /// Start the WebSocket connection
    pub async fn connect(&self) -> Result<()> {
        let (result, _) = self.connect_once().await;
        result
    }

    /// Report whether this attempt authenticated, even if the session later failed.
    async fn connect_once(&self) -> (Result<()>, bool) {
        let _guard = ConnectionGuard(self);
        let result = tokio::select! {
            biased;
            _ = self.disconnect.notified() => Ok(()),
            result = self.run_session() => result,
        };
        if let Err(err) = &result {
            let _ = self.event_tx.send(WsEvent::Error(err.to_string()));
        }
        (result, self.is_connected())
    }

    async fn authenticate(&self) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
        let url = &self.ws_info.server;
        info!("Connecting to WebSocket: {}", url);

        let (mut socket, _) = connect_async(url).await?;

        // Send auth message
        let auth_info = serde_json::json!({
            "uid": self.ws_info.uid,
            "roomid": self.ws_info.room_id,
            "protover": 3,
            "buvid": self.ws_info.buvid,
            "type": 2,
            "platform": "web",
            "key": self.ws_info.token,
        });

        let auth_msg = BiliWsMessage::new(MessageOp::Auth, &auth_info.to_string());
        socket.send(Message::Binary(auth_msg.into_bytes())).await?;
        while let Some(msg) = socket.next().await {
            match msg? {
                Message::Binary(data) => {
                    let mut packets = BiliWsMessage::packets(&data);
                    for packet in packets.by_ref() {
                        let pack = BiliWsMessage::decode(packet?)?;
                        if pack.op != MessageOp::AuthReply {
                            continue;
                        }
                        let code = pack
                            .body
                            .first()
                            .and_then(|body| body["code"].as_i64())
                            .context("Missing or invalid WebSocket auth code")?;
                        if code != 0 {
                            bail!("WebSocket authentication failed (code {code})");
                        }
                        self.connected.store(true, Ordering::SeqCst);
                        let _ = self.event_tx.send(WsEvent::Connected);
                        let _ = self.event_tx.send(WsEvent::Authenticated);
                        self.dispatch(packets);
                        return Ok(socket);
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        bail!("WebSocket closed before authentication")
    }

    fn dispatch<'a>(&self, packets: impl Iterator<Item = Result<&'a [u8]>>) {
        for packet in packets {
            let pack = match packet.and_then(BiliWsMessage::decode) {
                Ok(pack) => pack,
                Err(err) => {
                    warn!("Failed to parse WebSocket message: {err}");
                    continue;
                }
            };
            match pack.op {
                MessageOp::KeepAliveReply => {
                    if let Some(count) = pack.body.first().and_then(|body| body["count"].as_u64()) {
                        let _ = self.event_tx.send(WsEvent::HeartbeatReply(count as u32));
                    }
                }
                MessageOp::SendMsgReply => {
                    for body in pack.body {
                        let _ = self.event_tx.send(WsEvent::Message(body));
                    }
                }
                _ => {}
            }
        }
    }

    async fn run_session(&self) -> Result<()> {
        let socket = timeout(CONNECT_TIMEOUT, self.authenticate())
            .await
            .context("WebSocket connection or authentication timed out")??;

        // Neither half may outlive this future. The first interval tick is immediate.
        let (mut write, mut read) = socket.split();
        let heartbeats = async {
            let mut ticks = interval(HEARTBEAT_INTERVAL);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let packet = BiliWsMessage::new(MessageOp::KeepAlive, "");
                write.send(Message::Binary(packet.into_bytes())).await?;
            }
        };
        let receive = async {
            while let Some(msg) = timeout(IDLE_TIMEOUT, read.next())
                .await
                .context("WebSocket idle timeout")?
            {
                let data = match msg? {
                    Message::Binary(data) => data,
                    Message::Close(_) => break,
                    _ => continue,
                };
                self.dispatch(BiliWsMessage::packets(&data));
            }
            Ok(())
        };
        tokio::select! {
            result = heartbeats => result,
            result = receive => result,
        }
    }

    /// Disconnect the WebSocket
    pub fn disconnect(&self) {
        self.disconnect.notify_waiters();
    }

    /// Check if connected
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}

/// Managed WebSocket connection with auto-reconnect
pub struct ManagedBiliWebSocket {
    client: BiliWebSocket,
    stop: Notify,
}

const INITIAL_RECONNECT_DELAY: Duration = Duration::from_millis(200);
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(3);

impl ManagedBiliWebSocket {
    pub fn new(ws_info: WsInfo) -> (Self, mpsc::UnboundedReceiver<WsEvent>) {
        let (client, events) = BiliWebSocket::new(ws_info);
        (
            Self {
                client,
                stop: Notify::new(),
            },
            events,
        )
    }

    /// Start connection with auto-reconnect
    pub async fn run(&self) {
        tokio::select! {
            biased;
            _ = self.stop.notified() => {},
            _ = self.reconnect_loop() => {},
        }
    }

    async fn reconnect_loop(&self) {
        let mut reconnect_delay = INITIAL_RECONNECT_DELAY;

        loop {
            let (_, authenticated) = self.client.connect_once().await;
            if authenticated {
                reconnect_delay = INITIAL_RECONNECT_DELAY;
            }
            info!("Reconnecting in {:?}...", reconnect_delay);
            tokio::time::sleep(reconnect_delay).await;
            reconnect_delay = std::cmp::min(reconnect_delay.saturating_mul(2), MAX_RECONNECT_DELAY);
        }
    }

    pub fn stop(&self) {
        self.stop.notify_waiters();
    }
}

/// Probe TCP connect latency to a danmu host's WSS port.
async fn probe_host_latency(host: &DanmuHost, probe_timeout: Duration) -> Option<Duration> {
    let addr = format!("{}:{}", host.host, host.wss_port);
    let start = Instant::now();
    match timeout(probe_timeout, TcpStream::connect(&addr)).await {
        Ok(Ok(_stream)) => Some(start.elapsed()),
        Ok(Err(e)) => {
            debug!("Danmu host probe failed for {}: {}", addr, e);
            None
        }
        Err(_) => {
            debug!("Danmu host probe timed out for {}", addr);
            None
        }
    }
}

/// Select the lowest-latency host from `host_list` by parallel TCP probes.
///
/// Falls back to the first host if every probe fails.
pub async fn select_best_danmu_host(hosts: &[DanmuHost]) -> Option<DanmuHost> {
    if hosts.is_empty() {
        return None;
    }
    if hosts.len() == 1 {
        return Some(hosts[0].clone());
    }

    const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

    let probes = hosts.iter().map(|host| {
        let host = host.clone();
        async move {
            let latency = probe_host_latency(&host, PROBE_TIMEOUT).await;
            (host, latency)
        }
    });

    let results = futures::future::join_all(probes).await;

    let mut best: Option<(DanmuHost, Duration)> = None;
    for (host, latency) in &results {
        match latency {
            Some(latency) => {
                info!(
                    "Danmu host probe {} ({}ms)",
                    format!("{}:{}", host.host, host.wss_port),
                    latency.as_millis()
                );
                if best
                    .as_ref()
                    .map(|(_, best_latency)| *latency < *best_latency)
                    .unwrap_or(true)
                {
                    best = Some((host.clone(), *latency));
                }
            }
            None => {
                warn!(
                    "Danmu host probe unreachable: {}:{}",
                    host.host, host.wss_port
                );
            }
        }
    }

    if let Some((host, latency)) = best {
        info!(
            "Selected danmu host {}:{} ({}ms)",
            host.host,
            host.wss_port,
            latency.as_millis()
        );
        Some(host)
    } else {
        warn!(
            "All danmu host probes failed, falling back to {}",
            format!("{}:{}", hosts[0].host, hosts[0].wss_port)
        );
        Some(hosts[0].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::net::TcpListener;
    use tokio::time::{advance, pause, resume};
    use tokio_tungstenite::accept_async;

    // Keep real time running during loopback I/O so Tokio cannot auto-advance
    // to the next timeout while waiting for the OS to deliver a packet.
    async fn elapse(duration: Duration) {
        pause();
        advance(duration).await;
        resume();
    }

    struct TestConnection {
        client: Arc<BiliWebSocket>,
        events: mpsc::UnboundedReceiver<WsEvent>,
        task: tokio::task::JoinHandle<Result<()>>,
        server: WebSocketStream<TcpStream>,
    }

    impl TestConnection {
        async fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let (client, events) = BiliWebSocket::new(WsInfo {
                server: format!("ws://{}", listener.local_addr().unwrap()),
                room_id: 1,
                uid: 0,
                token: String::new(),
                buvid: String::new(),
            });
            let client = Arc::new(client);
            let ws = client.clone();
            let task = tokio::spawn(async move { ws.connect().await });
            let (stream, _) = listener.accept().await.unwrap();
            let mut server = accept_async(stream).await.unwrap();
            let auth = server.next().await.unwrap().unwrap();
            assert_eq!(
                BiliWsMessage::from_buffer(auth.into_data())
                    .parse()
                    .unwrap()
                    .op,
                MessageOp::Auth
            );
            Self {
                client,
                events,
                task,
                server,
            }
        }

        async fn reply(&mut self, body: &str) {
            let packet = BiliWsMessage::new(MessageOp::AuthReply, body);
            self.server
                .send(Message::Binary(packet.into_bytes()))
                .await
                .unwrap();
        }

        async fn next_event(&mut self) -> WsEvent {
            timeout(Duration::from_secs(2), self.events.recv())
                .await
                .expect("WebSocket event timed out")
                .expect("WebSocket event channel closed")
        }

        async fn authenticate(&mut self) {
            self.reply(r#"{"code":0}"#).await;
            assert!(matches!(self.next_event().await, WsEvent::Connected));
            assert!(matches!(self.next_event().await, WsEvent::Authenticated));
            assert!(self.client.is_connected());
            self.expect_heartbeat().await;
        }

        async fn expect_heartbeat(&mut self) {
            let msg = timeout(Duration::from_secs(2), self.server.next())
                .await
                .unwrap();
            assert_eq!(
                msg.unwrap().unwrap().into_data(),
                BiliWsMessage::new(MessageOp::KeepAlive, "").into_bytes()
            );
        }

        async fn expect_closed(&mut self) {
            assert!(matches!(self.next_event().await, WsEvent::Disconnected));
            assert!(!self.client.is_connected());
            let next = timeout(Duration::from_secs(2), self.server.next())
                .await
                .expect("Socket still open");
            assert!(
                matches!(next, None | Some(Err(_)) | Some(Ok(Message::Close(_)))),
                "{next:?}"
            );
        }
    }

    fn message(ver: WsBodyVer, data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut packet = BiliWsMessage::new(MessageOp::SendMsgReply, "").into_bytes();
        BiliWsMessage::write_u16_be(&mut packet, 6, ver as u16);
        match ver {
            WsBodyVer::Normal => packet.extend_from_slice(data),
            WsBodyVer::Deflate => {
                let mut writer = flate2::write::ZlibEncoder::new(&mut packet, Default::default());
                writer.write_all(data).unwrap();
                writer.finish().unwrap();
            }
            WsBodyVer::Brotli => {
                brotli::CompressorWriter::new(&mut packet, 4096, 1, 20)
                    .write_all(data)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        let len = packet.len() as u32;
        BiliWsMessage::write_u32_be(&mut packet, 0, len);
        packet
    }

    #[test]
    fn invalid_inner_boundaries_are_rejected_without_panicking() {
        for ver in [WsBodyVer::Deflate, WsBodyVer::Brotli] {
            let mut inner = message(WsBodyVer::Normal, b"1");
            for len in [0, 1, 15, 18, u32::MAX] {
                BiliWsMessage::write_u32_be(&mut inner, 0, len);
                assert!(BiliWsMessage::from_buffer(message(ver, &inner))
                    .parse()
                    .is_err());
            }
            BiliWsMessage::write_u32_be(&mut inner, 0, 17);
            BiliWsMessage::write_u16_be(&mut inner, 4, 0);
            assert!(BiliWsMessage::from_buffer(message(ver, &inner))
                .parse()
                .is_err());
        }
    }

    #[tokio::test]
    async fn delivers_batched_packets_in_order_and_recovers_after_bad_envelopes() {
        let mut conn = TestConnection::start().await;
        let normal = |data: &[u8]| message(WsBodyVer::Normal, data);
        let auth = BiliWsMessage::new(MessageOp::AuthReply, r#"{"code":0}"#).into_bytes();
        conn.server
            .send(Message::Binary([auth, normal(b"1")].concat()))
            .await
            .unwrap();
        assert!(matches!(conn.next_event().await, WsEvent::Connected));
        assert!(matches!(conn.next_event().await, WsEvent::Authenticated));
        conn.expect_heartbeat().await;
        let batch = [
            normal(b"2"),
            normal(b"3"),
            message(WsBodyVer::Deflate, &[0; 16]),
            message(WsBodyVer::Deflate, &[normal(b"4"), normal(b"5")].concat()),
            message(WsBodyVer::Brotli, &normal(b"6")),
            message(WsBodyVer::Brotli, &[normal(b"7"), vec![0; 8]].concat()),
        ];
        conn.server
            .send(Message::Binary(batch.concat()))
            .await
            .unwrap();
        conn.server
            .send(Message::Binary(normal(b"8")))
            .await
            .unwrap();
        for expected in 1..=8 {
            assert!(
                matches!(conn.next_event().await, WsEvent::Message(value) if value == expected)
            );
        }
        conn.client.disconnect();
        conn.expect_closed().await;
        conn.task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn invalid_auth_never_connects_or_sends_heartbeats() {
        for body in [r#"{"code":-101}"#, "{}", r#"{"code":"0"}"#, "not json"] {
            let mut conn = TestConnection::start().await;
            conn.reply(body).await;
            let event = conn.next_event().await;
            assert!(matches!(event, WsEvent::Error(_)), "{body}: {event:?}");
            conn.expect_closed().await;
            assert!(conn.task.await.unwrap().is_err());
        }
    }

    #[tokio::test]
    async fn abort_stops_heartbeats_and_closes_socket() {
        let mut conn = TestConnection::start().await;
        conn.authenticate().await;
        elapse(Duration::from_secs(31)).await;
        conn.expect_heartbeat().await;

        conn.task.abort();
        assert!((&mut conn.task).await.unwrap_err().is_cancelled());
        elapse(Duration::from_secs(31)).await;
        conn.expect_closed().await;
    }

    #[tokio::test]
    async fn missing_auth_times_out_without_publishing_connected() {
        let mut conn = TestConnection::start().await;
        assert!(!conn.client.is_connected());
        assert!(conn.events.try_recv().is_err());
        elapse(CONNECT_TIMEOUT + Duration::from_secs(1)).await;
        assert!(matches!(conn.next_event().await, WsEvent::Error(_)));
        conn.expect_closed().await;
        assert!(conn.task.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn outgoing_heartbeats_do_not_extend_idle_timeout() {
        let mut conn = TestConnection::start().await;
        conn.authenticate().await;
        for _ in 0..2 {
            elapse(HEARTBEAT_INTERVAL).await;
            conn.expect_heartbeat().await;
        }
        elapse(Duration::from_secs(11)).await;
        assert!(matches!(conn.next_event().await, WsEvent::Error(_)));
        conn.expect_closed().await;
        assert!(conn.task.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn disconnect_wakes_pending_read() {
        let mut conn = TestConnection::start().await;
        conn.authenticate().await;
        conn.client.disconnect();
        conn.expect_closed().await;
        conn.task.await.unwrap().unwrap();
    }
}
