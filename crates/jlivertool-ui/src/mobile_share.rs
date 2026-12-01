//! A read-only LAN listener, entirely separate from plugin IPC. Possession of
//! the unguessable URL grants access for the lifetime of this session only.
use crate::views::main_view::{DisplayMessage, PanelSnapshot, ViewerUpdate};
use anyhow::{anyhow, Result};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, Response, StatusCode},
    routing::get,
    Router,
};
use parking_lot::RwLock;
use std::{
    future::IntoFuture,
    io,
    net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket},
    sync::Arc,
};
use tokio::sync::oneshot;

const MOBILE_SHARE_PORT: u16 = 8082;

#[derive(Clone)]
struct ViewerState {
    revision: u64,
    feed: Arc<PanelSnapshot>,
    room_title: String,
    connected: bool,
    gifts: (u64, Arc<Vec<DisplayMessage>>),
    sc: (u64, Arc<Vec<DisplayMessage>>),
}

type Latest = Arc<RwLock<ViewerState>>;

pub(crate) struct MobileShare {
    pub url: String,
    latest: Latest,
    // Drop closes the channel, which stops the dedicated runtime and listener.
    _shutdown: oneshot::Sender<()>,
}

impl MobileShare {
    #[cfg(not(mobile_assets))]
    pub fn start(_: PanelSnapshot) -> Result<Self> {
        anyhow::bail!(
            "此开发构建未包含手机面板，请先运行 bash scripts/build-mobile-panel.sh 并重新编译。"
        );
    }

    #[cfg(mobile_assets)]
    pub fn start(initial: PanelSnapshot) -> Result<Self> {
        Self::listen(lan_address()?, initial)
    }

    pub(crate) fn listen(ip: Ipv4Addr, initial: PanelSnapshot) -> Result<Self> {
        let listener = bind_listener(ip, MOBILE_SHARE_PORT)?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let prefix = format!("/{}", uuid::Uuid::new_v4().simple());
        let url = format!("http://{address}{prefix}/");
        let latest = Arc::new(RwLock::new(ViewerState {
            revision: 1,
            feed: Arc::new(initial),
            room_title: String::new(),
            connected: false,
            gifts: (1, Default::default()),
            sc: (1, Default::default()),
        }));
        let routes = Router::new()
            .route(
                &format!("{prefix}/"),
                get(|| async { response("text/html; charset=utf-8", include_str!("mobile.html")) }),
            )
            .route(&format!("{prefix}/state"), get(state))
            .route(&format!("{prefix}/assets/{{*path}}"), get(asset))
            .with_state(latest.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let (tx, rx) = oneshot::channel();
        std::thread::Builder::new().name("mobile-panel".into()).spawn(move || {
            runtime.block_on(async move {
                tokio::select! {
                    _ = rx => {},
                    result = axum::serve(listener, routes).into_future() => {
                        if let Err(err) = result { tracing::warn!(%err, "Mobile listener stopped"); }
                    }
                }
            });
        })?;
        Ok(Self {
            url,
            latest,
            _shutdown: tx,
        })
    }

    pub fn publish(&self, snapshot: PanelSnapshot) {
        let mut latest = self.latest.write();
        latest.revision += 1;
        latest.feed = Arc::new(snapshot);
    }

    pub fn set_room(&self, title: &str, connected: bool) {
        let mut latest = self.latest.write();
        if latest.room_title != title || latest.connected != connected {
            latest.revision += 1;
            latest.room_title = title.to_owned();
            latest.connected = connected;
        }
    }

    pub fn set_gifts(&self, records: Vec<DisplayMessage>) {
        let mut latest = self.latest.write();
        latest.revision += 1;
        latest.gifts = (latest.revision, Arc::new(records));
    }

    pub fn set_sc(&self, records: Vec<DisplayMessage>) {
        let mut latest = self.latest.write();
        latest.revision += 1;
        latest.sc = (latest.revision, Arc::new(records));
    }
}

fn bind_listener(ip: Ipv4Addr, preferred_port: u16) -> io::Result<TcpListener> {
    match TcpListener::bind((ip, preferred_port)) {
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => TcpListener::bind((ip, 0)),
        result => result,
    }
}

fn lan_address() -> Result<Ipv4Addr> {
    let ips: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() => Some(ip),
            _ => None,
        })
        .collect();
    // connect() on UDP only consults the routing table; no packet is sent.
    let preferred = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| {
            s.connect(("192.0.2.1", 9))?;
            s.local_addr()
        })
        .ok()
        .map(|a| a.ip());
    ips.iter()
        .copied()
        .find(|ip| Some(IpAddr::V4(*ip)) == preferred)
        .or_else(|| ips.first().copied())
        .ok_or_else(|| anyhow!("未找到局域网 IPv4 地址。请将电脑和手机连接到同一 Wi-Fi 后重试。"))
}

fn response(kind: &'static str, body: impl Into<Body>) -> Response<Body> {
    Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header("x-content-type-options", "nosniff")
        .body(body.into())
        .unwrap()
}

async fn asset(Path(path): Path<String>) -> Result<Response<Body>, StatusCode> {
    if path == "OFL.txt" {
        return Ok(response(
            "text/plain; charset=utf-8",
            include_str!("../fonts/OFL.txt"),
        ));
    }
    #[cfg(mobile_assets)]
    {
        static ASSETS: include_dir::Dir =
            include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../target/mobile-panel");
        let kind = if path.ends_with(".js") {
            "text/javascript"
        } else if path.ends_with(".wasm") {
            "application/wasm"
        } else {
            return Err(StatusCode::NOT_FOUND);
        };
        if let Some(file) = ASSETS.get_file(path) {
            return Ok(response(kind, file.contents()));
        }
    }
    Err(StatusCode::NOT_FOUND)
}

#[derive(serde::Deserialize)]
struct Request {
    cursor: Option<String>,
}

async fn state(
    State(latest): State<Latest>,
    Query(request): Query<Request>,
) -> Result<Response<Body>, StatusCode> {
    let latest = latest.read().clone();
    let mut cursor = request.cursor.as_deref().unwrap_or_default().split(':');
    let previous = cursor
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    if previous == latest.revision {
        return Ok(Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::CACHE_CONTROL, "no-store")
            .body(Body::empty())
            .unwrap());
    }
    let next = latest.feed.cursor(latest.revision);
    let mut delta = (*latest.feed).clone();
    if let (Some(epoch), Some(last)) = (
        cursor.next().and_then(|s| s.parse().ok()),
        cursor.next().and_then(|s| s.parse().ok()),
    ) {
        delta.after(epoch, last);
    }
    let mut res = response(
        "application/json",
        serde_json::to_vec(&ViewerUpdate {
            feed: delta,
            room_title: latest.room_title,
            connected: latest.connected,
            gifts: (latest.gifts.0 > previous).then_some(latest.gifts.1),
            sc: (latest.sc.0 > previous).then_some(latest.sc.1),
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    );
    res.headers_mut()
        .insert("x-panel-cursor", next.parse().unwrap());
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn listener_uses_the_preferred_port_unless_occupied() {
        let ip = Ipv4Addr::LOCALHOST;
        let occupied = TcpListener::bind((ip, 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        let fallback = bind_listener(ip, port).unwrap();
        assert_ne!(fallback.local_addr().unwrap().port(), port);
        drop(occupied);
        let preferred = bind_listener(ip, port).unwrap();
        assert_eq!(preferred.local_addr().unwrap().port(), port);
    }

    fn snapshot(epoch: u64, ids: &[usize], theme: &str) -> PanelSnapshot {
        serde_json::from_value(json!({
            "epoch": epoch, "first": ids.first(), "theme": theme, "opacity": 0.8,
            "options": {"font_size": 16, "lite_mode": false, "medal_display": true, "gift_display": false},
            "rows": ids.iter().map(|id| json!([id, {"Danmu": {
                "sender": {"uname":"小满", "uid":1, "face":""}, "content":format!("弹幕 {id}")
            }}])).collect::<Vec<_>>()
        })).unwrap()
    }

    #[tokio::test]
    async fn room_and_record_changes_reach_idle_viewers_without_resending_history() {
        let share = MobileShare::listen(Ipv4Addr::LOCALHOST, snapshot(1, &[1], "dark")).unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("{}state", share.url);
        let get = |cursor: &str| client.get(&url).query(&[("cursor", cursor)]).send();
        let first = get("").await.unwrap();
        let cursor = first.headers()["x-panel-cursor"]
            .to_str()
            .unwrap()
            .to_owned();
        let update = first.json::<ViewerUpdate>().await.unwrap();
        assert!(update.gifts.unwrap().is_empty() && update.sc.unwrap().is_empty());
        assert!(!update.connected);
        share.set_room("新的房间标题", true);
        let gift = jlivertool_core::messages::GiftMessage::from_raw(
            &json!({"data":{"uid":1,"uname":"测试","giftId":1,"giftName":"礼物"}}),
            1,
        )
        .unwrap();
        share.set_gifts(vec![DisplayMessage::Gift(gift)]);
        let changed = get(&cursor).await.unwrap();
        let cursor = changed.headers()["x-panel-cursor"]
            .to_str()
            .unwrap()
            .to_owned();
        let update = changed.json::<ViewerUpdate>().await.unwrap();
        assert_eq!(update.room_title, "新的房间标题");
        assert!(update.connected && update.sc.is_none());
        assert!(matches!(
            &update.gifts.unwrap()[..],
            [DisplayMessage::Gift(_)]
        ));
        assert_eq!(
            serde_json::to_value(update.feed).unwrap()["rows"],
            json!([])
        );
        share.set_room("新的房间标题", true);
        assert_eq!(get(&cursor).await.unwrap().status(), 204);
        share.set_room("新的房间标题", false);
        let update = get(&cursor)
            .await
            .unwrap()
            .json::<ViewerUpdate>()
            .await
            .unwrap();
        assert!(!update.connected && update.gifts.is_none() && update.sc.is_none());
        share.set_gifts(vec![]);
        let update = get(&cursor)
            .await
            .unwrap()
            .json::<ViewerUpdate>()
            .await
            .unwrap();
        assert!(update.gifts.unwrap().is_empty());
    }

    #[tokio::test]
    async fn viewer_receives_history_deltas_and_refilters_but_no_control_routes() {
        let share = MobileShare::listen(Ipv4Addr::LOCALHOST, snapshot(1, &[3, 4], "dark")).unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let state = format!("{}state", share.url);
        let get = |cursor: &str| client.get(&state).query(&[("cursor", cursor)]).send();
        let first = get("").await.unwrap();
        let cursor = first.headers()["x-panel-cursor"]
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            first.json::<Value>().await.unwrap()["rows"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(get(&cursor).await.unwrap().status(), 204);

        share.publish(snapshot(1, &[4, 5], "light"));
        let append = get(&cursor).await.unwrap();
        let cursor = append.headers()["x-panel-cursor"]
            .to_str()
            .unwrap()
            .to_owned();
        let append = append.json::<Value>().await.unwrap();
        assert_eq!(append["theme"], "light");
        assert_eq!(append["first"], 4);
        assert_eq!(append["rows"].as_array().unwrap().len(), 1);
        assert_eq!(append["rows"][0][0], 5);

        // An older, previously hidden row must be resent when display rules change.
        share.publish(snapshot(2, &[2, 4, 5], "light"));
        let reset = get(&cursor).await.unwrap().json::<Value>().await.unwrap();
        assert_eq!(reset["rows"][0][0], 2);
        assert_eq!(client.post(&state).send().await.unwrap().status(), 405);
        let base = reqwest::Url::parse(&share.url).unwrap();
        assert_eq!(
            client
                .get(base.join("/state").unwrap())
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        #[cfg(mobile_assets)]
        {
            let wasm = client
                .get(base.join("assets/panel_bg.wasm").unwrap())
                .send()
                .await
                .unwrap();
            assert_eq!(wasm.headers()[header::CONTENT_TYPE], "application/wasm");
            assert!(wasm.bytes().await.unwrap().starts_with(b"\0asm"));
        }
        drop(share);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while client.get(&state).send().await.is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("stopping the share must revoke the URL");
    }
}
