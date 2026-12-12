//! One owner for room selection, connection lifetime and room-scoped events.

use super::{handle_message, mock_event, EventSender, MockRng};
use anyhow::{bail, Context, Result};
use jlivertool_core::{
    bilibili::ws::{select_best_danmu_host, BiliWebSocket, WsEvent, WsInfo},
    database::Database,
    events::RoomEvent,
    tts::TtsManager,
    types::{default_room_id, Cookies, RoomId},
    BiliApi, ConfigStore,
};
use jlivertool_ui::app::RoomCommand;
use parking_lot::RwLock;
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch},
    task::JoinSet,
    time::{sleep, timeout},
};
use tracing::{info, warn};

const INITIAL_DELAY: Duration = Duration::from_millis(200);
const MAX_DELAY: Duration = Duration::from_secs(3);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Snapshot {
    title: String,
    live_status: u8,
    area_id: u64,
}

impl Snapshot {
    async fn load(api: &BiliApi, room: &RoomId) -> Option<Self> {
        match timeout(LOOKUP_TIMEOUT, api.get_room_info(room.real_id())).await {
            Ok(Ok(info)) => Some(Self {
                title: info.title,
                live_status: info.live_status,
                area_id: info.area_id,
            }),
            error => {
                warn!("Failed to get room info: {error:?}");
                None
            }
        }
    }
}

pub(super) struct RoomSession {
    id: u64,
    room: RoomId,
    events: EventSender,
    config: Arc<RwLock<ConfigStore>>,
    api: Arc<RwLock<BiliApi>>,
    database: Arc<Database>,
    tts: Arc<TtsManager>,
}

impl RoomSession {
    pub fn new(
        events: EventSender,
        config: Arc<RwLock<ConfigStore>>,
        api: Arc<RwLock<BiliApi>>,
        database: Arc<Database>,
        tts: Arc<TtsManager>,
    ) -> Self {
        let room = config.read().get_room().unwrap_or_else(default_room_id);
        Self {
            id: 1,
            room,
            events,
            config,
            api,
            database,
            tts,
        }
    }

    pub fn publish(&self, event: RoomEvent) {
        let _ = self.events.send(event.in_session(self.id));
    }

    fn publish_snapshot(&self, snapshot: Snapshot) {
        self.publish(RoomEvent::UpdateRoom {
            room_id: self.room.clone(),
            title: snapshot.title,
            live_status: snapshot.live_status,
            area_id: snapshot.area_id,
        });
    }

    pub async fn run(
        mut self,
        mut switches: watch::Receiver<u64>,
        mut commands: UnboundedReceiver<(u64, RoomCommand)>,
        mock: bool,
    ) {
        let mut initial = None;
        loop {
            let next = until_switch(
                &mut switches,
                |id| self.resolve(id),
                self.serve(initial, &mut commands, mock),
            )
            .await;
            let Some((room, snapshot)) = next else { return };
            self.id += 1;
            self.room = room;
            if let Err(e) = self.config.write().set_room(self.room.clone()) {
                warn!("Failed to persist room: {e}");
            }
            info!(
                session = self.id,
                room = self.room.real_id(),
                "Switched room"
            );
            initial = Some(snapshot);
        }
    }

    async fn resolve(&self, id: u64) -> Result<(RoomId, Snapshot)> {
        let api = self.api.read().clone();
        let init = timeout(LOOKUP_TIMEOUT, api.room_init(id)).await??;
        let room = RoomId::new(init.short_id, init.room_id, init.uid);
        let snapshot = Snapshot::load(&api, &room).await.unwrap_or(Snapshot {
            live_status: init.live_status,
            ..Default::default()
        });
        Ok((room, snapshot))
    }

    async fn serve(
        &self,
        initial: Option<Snapshot>,
        commands: &mut UnboundedReceiver<(u64, RoomCommand)>,
        mock: bool,
    ) {
        let initial = match initial {
            Some(snapshot) => snapshot,
            None => {
                let api = self.api.read().clone();
                Snapshot::load(&api, &self.room).await.unwrap_or_default()
            }
        };
        self.publish_snapshot(initial);
        tokio::select! {
            _ = self.reconnect() => (),
            _ = self.commands(commands) => (),
            _ = self.mock_messages(), if mock => (),
        }
    }

    async fn reconnect(&self) {
        let mut delay = INITIAL_DELAY;
        loop {
            let api = self.api.read().clone();
            if let Err(e) = self.connect(&api, &mut delay).await {
                warn!(room = self.room.real_id(), "Danmu connection failed: {e}");
            }
            self.publish(RoomEvent::ConnectionStatus { connected: false });
            sleep(delay).await;
            delay = (delay * 2).min(MAX_DELAY);
            let api = self.api.read().clone();
            // A failed lookup must not overwrite confirmed state with defaults.
            if let Some(snapshot) = Snapshot::load(&api, &self.room).await {
                self.publish_snapshot(snapshot);
            }
        }
    }

    async fn connect(&self, api: &BiliApi, delay: &mut Duration) -> Result<()> {
        let room_id = self.room.real_id();
        let danmu = timeout(LOOKUP_TIMEOUT, api.get_danmu_info(room_id)).await??;
        let host = select_best_danmu_host(&danmu.host_list)
            .await
            .context("No WebSocket host available")?;
        let cookies = self.config.read().get_cookies();
        let (ws, mut rx) = BiliWebSocket::new(WsInfo {
            server: format!("wss://{}:{}/sub", host.host, host.wss_port),
            room_id,
            uid: cookies.as_ref().and_then(Cookies::user_id).unwrap_or(0),
            token: danmu.token,
            buvid: cookies
                .map(|c| c.buvid3)
                .filter(|b| !b.is_empty())
                .unwrap_or_else(Cookies::generate_buvid3),
        });

        // The driver owns the only sender. Drain queued packets before retrying,
        // but never leave a detached socket running when this future is dropped.
        let driver = async move { ws.connect().await };
        let receive = async {
            while let Some(event) = rx.recv().await {
                match event {
                    WsEvent::Authenticated => {
                        *delay = INITIAL_DELAY;
                        self.publish(RoomEvent::ConnectionStatus { connected: true });
                    }
                    WsEvent::HeartbeatReply(count) if count > 1 => {
                        self.publish(RoomEvent::UpdateOnline {
                            count: count.into(),
                        });
                    }
                    WsEvent::Message(body) => {
                        if let Some(cmd) = body.get("cmd").and_then(|v| v.as_str()) {
                            handle_message(cmd, &body, room_id, self, &self.database, &self.tts);
                        }
                    }
                    // The driver returns the same error to the reconnect loop.
                    WsEvent::Connected
                    | WsEvent::Error(_)
                    | WsEvent::Disconnected
                    | WsEvent::HeartbeatReply(_) => {}
                }
            }
        };
        let (result, ()) = tokio::join!(driver, receive);
        result
    }

    async fn commands(&self, commands: &mut UnboundedReceiver<(u64, RoomCommand)>) {
        let mut queries = JoinSet::new();
        let room = self.room.real_id();
        let owner = self.room.owner_uid();
        loop {
            let (session, command) = tokio::select! {
                cmd = commands.recv() => match cmd { Some(cmd) => cmd, None => return },
                Some(result) = queries.join_next(), if !queries.is_empty() => {
                    match result {
                        Ok(Ok(event)) => self.publish(event),
                        Ok(Err(e)) => warn!("Audience query failed: {e}"),
                        Err(e) => warn!("Audience task failed: {e}"),
                    }
                    continue;
                }
            };
            if session != self.id {
                continue; // Queued before the UI observed the switch.
            }
            let api = self.api.read().clone();
            match command {
                RoomCommand::FetchAudienceList => {
                    queries.spawn(async move {
                        let data = api.get_online_gold_rank(room, owner, 1, 50).await?;
                        Ok::<_, anyhow::Error>(RoomEvent::AudienceListFetched { list: data.item })
                    });
                }
                RoomCommand::FetchGuardList { page } => {
                    queries.spawn(async move {
                        let data = api.get_guard_list(room, owner, page).await?;
                        let mut list = data.top3;
                        list.extend(data.list);
                        Ok(RoomEvent::GuardListFetched {
                            list,
                            total: data.info.num,
                            page,
                        })
                    });
                }
                // Serialize the deletion and its UI event with live writes. A session
                // change still invalidates an outstanding destructive confirmation.
                RoomCommand::ClearAllData => match self.database.clear_all_history() {
                    Ok(()) => self.publish(RoomEvent::DataCleared),
                    Err(e) => {
                        warn!("Failed to clear local history: {e}");
                        self.publish(RoomEvent::DataClearFailed);
                    }
                },
                // Keep user actions ordered. Switching rooms can still interrupt
                // the request and prevents an old RTMP response from escaping.
                RoomCommand::SendDanmu(message) => {
                    if let Err(e) = api.send_danmu(room, &message, 1, 16777215, 25).await {
                        warn!("Failed to send danmu: {e}");
                    }
                }
                RoomCommand::UpdateRoomTitle(title) => {
                    if let Err(e) = api.update_room_title(room, &title).await {
                        warn!("Failed to update room title: {e}");
                    }
                }
                RoomCommand::StopLive => {
                    if let Err(e) = api.stop_live(room).await {
                        warn!("Failed to stop live: {e}");
                    }
                }
                RoomCommand::StartLive { area_v2 } => {
                    if let Err(e) = self.start_live(&api, area_v2).await {
                        warn!("Failed to start live: {e}");
                    }
                }
            }
        }
    }

    async fn start_live(&self, api: &BiliApi, area: u64) -> Result<()> {
        let response = api.start_live(self.room.real_id(), area).await?;
        if response.code != 0 {
            if let Some(data) = response
                .data
                .filter(|d| d.need_face_auth && !d.qr.is_empty())
            {
                self.publish(RoomEvent::FaceAuthRequired { qr_url: data.qr });
                return Ok(());
            }
            bail!("{} (code: {})", response.message, response.code);
        }
        if let Some(rtmp) = response.data.and_then(|d| d.rtmp) {
            self.publish(RoomEvent::RtmpInfo {
                addr: rtmp.addr,
                code: rtmp.code,
            });
        }
        Ok(())
    }

    async fn mock_messages(&self) {
        let mut rng = MockRng::new();
        for sequence in 1.. {
            sleep(Duration::from_secs(1)).await;
            self.publish(mock_event(&mut rng, sequence));
        }
    }
}

/// Keep the current session alive until a valid replacement is ready. A new
/// request supersedes an unfinished validation, even if both are ready together.
async fn until_switch<T, F: Future<Output = Result<T>>>(
    switches: &mut watch::Receiver<u64>,
    resolve: impl Fn(u64) -> F,
    active: impl Future<Output = ()>,
) -> Option<T> {
    let next = async {
        switches.changed().await.ok()?;
        loop {
            let id = *switches.borrow_and_update();
            tokio::select! {
                biased;
                changed = switches.changed() => changed.ok()?,
                result = resolve(id) => match result {
                    Ok(room) => return Some(room),
                    Err(e) => {
                        warn!("Failed to resolve room {id}: {e}");
                        switches.changed().await.ok()?;
                    }
                }
            }
        }
    };
    // Dropping active cancels the lookup, probe, socket and retry sleep alike.
    tokio::select! {
        biased;
        room = next => room,
        _ = active => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    use tokio::sync::{mpsc, oneshot};

    #[tokio::test]
    async fn switch_interrupts_preparation_backoff_and_receive() {
        for stage in ["preparing", "backoff", "receiving"] {
            let (tx, mut rx) = watch::channel(0);
            let (socket, mut packets) = mpsc::unbounded_channel::<()>();
            let (alive, dropped) = oneshot::channel::<()>();
            let active = async move {
                let _alive = alive;
                tx.send(2).unwrap();
                match stage {
                    "preparing" => pending().await,
                    "backoff" => sleep(MAX_DELAY).await,
                    _ => {
                        packets.recv().await;
                    }
                }
                panic!("old room resumed");
            };
            let next = until_switch(&mut rx, |id| async move { Ok(id) }, active);
            assert_eq!(
                timeout(Duration::from_secs(1), next).await.unwrap(),
                Some(2)
            );
            assert!(dropped.await.is_err());
            assert!(socket.is_closed());
        }
    }

    #[tokio::test]
    async fn invalid_and_superseded_lookups_do_not_replace_the_active_room() {
        let (tx, mut rx) = watch::channel(0);
        let (started, mut lookups) = mpsc::unbounded_channel();
        let resolve = |id| {
            started.send(id).unwrap();
            async move {
                match id {
                    2 => bail!("invalid room"),
                    3 => pending().await,
                    _ => Ok(id),
                }
            }
        };
        let active = async {
            tx.send(2).unwrap();
            assert_eq!(lookups.recv().await, Some(2));
            tx.send(3).unwrap();
            assert_eq!(lookups.recv().await, Some(3));
            tx.send(4).unwrap();
            tx.send(5).unwrap();
            pending().await
        };
        let next = until_switch(&mut rx, resolve, active);
        assert_eq!(
            timeout(Duration::from_secs(1), next).await.unwrap(),
            Some(5)
        );
    }

    #[tokio::test]
    async fn closing_control_channel_cancels_pending_validation() {
        let (tx, mut rx) = watch::channel(0);
        let (started, mut lookups) = mpsc::unbounded_channel();
        let resolve = |id| {
            started.send(id).unwrap();
            pending::<Result<u64>>()
        };
        let active = async move {
            tx.send(2).unwrap();
            assert_eq!(lookups.recv().await, Some(2));
            drop(tx);
            pending().await
        };
        let next = until_switch(&mut rx, resolve, active);
        assert_eq!(timeout(Duration::from_secs(1), next).await.unwrap(), None);
    }
}
