//! One owner for room selection, connection lifetime and room-scoped events.

use super::{handle_message, mock_event, EventSender, Login, MockRng};
use anyhow::{bail, Context, Result};
use jlivertool_core::{
    bilibili::api::{GuardListData, StartLiveResponse},
    bilibili::ws::{select_best_danmu_host, BiliWebSocket, WsEvent, WsInfo},
    database::Database,
    events::{ClearScope, Event, RoomEvent},
    tts::TtsManager,
    types::{default_room_id, Cookies, RoomId},
    BiliApi, ConfigStore,
};
use jlivertool_ui::app::{RoomAction, RoomCommand};
use parking_lot::RwLock;
use std::{collections::HashMap, future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch},
    task::{Id, JoinSet},
    time::{sleep, timeout},
};
use tracing::{info, warn};

const INITIAL_DELAY: Duration = Duration::from_millis(200);
const MAX_DELAY: Duration = Duration::from_secs(3);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct AudienceQueries {
    tasks: JoinSet<Result<RoomEvent>>,
    // Keep the request identity outside the task so even a JoinError ends loading.
    failures: HashMap<Id, RoomEvent>,
}

impl AudienceQueries {
    fn spawn(
        &mut self,
        failure: RoomEvent,
        query: impl Future<Output = Result<RoomEvent>> + Send + 'static,
    ) {
        let task = self.tasks.spawn(query);
        self.failures.insert(task.id(), failure);
    }

    async fn next(&mut self) -> Option<RoomEvent> {
        let (id, result) = match self.tasks.join_next_with_id().await? {
            Ok(completed) => completed,
            Err(error) => (error.id(), Err(error.into())),
        };
        let failure = self.failures.remove(&id).expect("registered audience task");
        Some(result.unwrap_or_else(|error| {
            warn!("Audience query failed: {error}");
            failure
        }))
    }
}

fn guard_page(request_id: u64, page: u32, data: GuardListData) -> Result<RoomEvent> {
    // `now` is the current page (zero when omitted); `page` counts all pages.
    if page == 0 || (data.info.now != 0 && data.info.now != page) {
        bail!("Requested guard page {page}, received {}", data.info.now);
    }
    let list = if page == 1 {
        let mut list = data.top3;
        list.extend(data.list);
        list
    } else {
        data.list
    };
    Ok(RoomEvent::GuardListFetched {
        request_id,
        list,
        total: data.info.num,
        page,
        total_pages: data.info.page,
    })
}

#[derive(Default)]
struct Snapshot {
    title: String,
    live_status: u8,
    area_id: u64,
    area_name: String,
    parent_area_name: String,
}

impl Snapshot {
    async fn load(api: &BiliApi, room: &RoomId) -> Option<Self> {
        match timeout(LOOKUP_TIMEOUT, api.get_room_info(room.real_id())).await {
            Ok(Ok(info)) if info.room_id == room.real_id() => Some(Self {
                title: info.title,
                live_status: info.live_status,
                area_id: info.area_id,
                area_name: info.area_name,
                parent_area_name: info.parent_area_name,
            }),
            Ok(Ok(_)) => {
                warn!("Ignoring room info for a different room");
                None
            }
            error => {
                warn!("Failed to get room info: {error:?}");
                None
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum ExpectedArea {
    Id(u64),
    Names { area: String, parent: String },
}

/// Expected fields from recent writes and socket announcements. A title/area
/// packet must not cancel a pending live check, or vice versa.
#[derive(Clone, Default, PartialEq, Eq)]
struct Refresh {
    live: Option<bool>,
    title: Option<String>,
    area: Option<ExpectedArea>,
}

/// Only actual transitions can supersede an in-flight write. In particular,
/// the socket echo of a successful HTTP write is not a second transition.
#[derive(Clone, Copy, Default)]
struct Revisions {
    live: u64,
    title: u64,
}

#[derive(Default)]
struct ConfirmedRoom {
    fields: Refresh,
    revisions: Revisions,
    // A read timeout ends this attempt, not the write. Only a matching
    // snapshot or a newer conflicting event can confirm or supersede it.
    unconfirmed_writes: Refresh,
    recovering: bool,
}

impl ConfirmedRoom {
    fn update(&mut self, change: impl FnOnce(&mut Refresh)) {
        let before = self.fields.clone();
        change(&mut self.fields);
        if self.fields.live != before.live {
            self.revisions.live += 1;
            self.unconfirmed_writes.live = None;
        }
        if self.fields.title != before.title {
            self.revisions.title += 1;
            self.unconfirmed_writes.title = None;
        }
    }

    fn observe(&mut self, snapshot: &Snapshot) {
        self.update(|fields| {
            fields.live = Some(snapshot.live_status == 1);
            fields.title = (!snapshot.title.is_empty()).then(|| snapshot.title.clone());
            fields.area = (snapshot.area_id != 0).then_some(ExpectedArea::Id(snapshot.area_id));
        });
    }
}

impl Refresh {
    fn matches(&self, snapshot: &Snapshot) -> bool {
        self.live.is_none_or(|live| (snapshot.live_status == 1) == live)
            && self.title.as_ref().is_none_or(|title| snapshot.title == *title)
            && match &self.area {
                Some(ExpectedArea::Id(id)) => snapshot.area_id == *id,
                Some(ExpectedArea::Names { area, parent }) => {
                    (area.is_empty() || snapshot.area_name == *area)
                        && (parent.is_empty() || snapshot.parent_area_name == *parent)
                }
                None => true,
            }
    }
}

pub(super) struct RoomSession {
    id: u64,
    room: RoomId,
    events: EventSender,
    config: Arc<RwLock<ConfigStore>>,
    login: watch::Receiver<Login>,
    refresh: watch::Sender<Option<Refresh>>,
    confirmed: RwLock<ConfirmedRoom>,
    database: Arc<Database>,
    tts: Arc<TtsManager>,
}

impl RoomSession {
    pub fn new(
        events: EventSender,
        config: Arc<RwLock<ConfigStore>>,
        login: watch::Receiver<Login>,
        database: Arc<Database>,
        tts: Arc<TtsManager>,
    ) -> Self {
        let room = config.read().get_room().unwrap_or_else(default_room_id);
        Self {
            id: 1,
            room,
            events,
            config,
            login,
            refresh: watch::Sender::new(None),
            confirmed: RwLock::default(),
            database,
            tts,
        }
    }

    pub fn publish(&self, event: RoomEvent) {
        let _ = self.events.send(event.in_session(self.id));
    }

    fn revisions(&self) -> Revisions {
        self.confirmed.read().revisions
    }

    // A reconnect starts an unconstrained read to recover changes missed while
    // offline. Only fields announced since that boundary should constrain it.
    fn record_change(
        &self,
        confirmed: &mut ConfirmedRoom,
        needs_read: bool,
        apply: impl Fn(&mut Refresh),
    ) {
        confirmed.update(&apply);
        self.refresh.send_if_modified(|pending| {
            if let Some(request) = pending {
                let before = request.clone();
                apply(request);
                *request != before
            } else if needs_read {
                let mut request = if confirmed.recovering {
                    confirmed.unconfirmed_writes.clone()
                } else {
                    confirmed.fields.clone()
                };
                apply(&mut request);
                *pending = Some(request);
                true
            } else {
                false
            }
        });
    }

    pub fn publish_room_change(&self, login: u64, event: RoomEvent) {
        let current = self.login.borrow();
        if current.id != login {
            return;
        }
        let mut confirmed = self.confirmed.write();
        // An explicit ID needs no read of its own, but still constrains
        // outstanding reads and future unrelated actions.
        let complete = matches!(&event, RoomEvent::RoomChange(c) if c.area_id.is_some());
        self.record_change(&mut confirmed, !complete, |fields| {
            match &event {
                RoomEvent::LiveStart | RoomEvent::LiveEnd => {
                    fields.live = Some(matches!(event, RoomEvent::LiveStart));
                }
                RoomEvent::RoomChange(change) => {
                    // A title-only packet leaves the last area expectation intact.
                    // For name-only changes, the old ID is not a reliable target.
                    if let Some(id) = change.area_id {
                        fields.area = Some(ExpectedArea::Id(id));
                    } else if !change.area_name.is_empty() || !change.parent_area_name.is_empty() {
                        fields.area = Some(ExpectedArea::Names {
                            area: change.area_name.clone(),
                            parent: change.parent_area_name.clone(),
                        });
                    }
                    if !change.title.is_empty() {
                        fields.title = Some(change.title.clone());
                    }
                }
                _ => {}
            }
        });
        drop(confirmed);
        self.publish(event);
    }

    // Polled alongside the socket and commands in serve. A new request
    // cancels the read, and a room switch drops the whole loop.
    async fn refresh_metadata(&self, login: &Login) {
        let mut requests = self.refresh.subscribe();
        loop {
            let request = match requests.wait_for(Option::is_some).await {
                Ok(request) => request.clone().expect("pending refresh"),
                Err(_) => return,
            };
            let snapshot = tokio::select! {
                biased;
                _ = requests.changed() => continue,
                snapshot = readback(request, || Snapshot::load(&login.api, &self.room)) => snapshot,
            };
            let current = self.login.borrow();
            if current.id != login.id {
                continue; // follow_login drops this loop on the next poll.
            }
            self.finish_readback(snapshot.as_ref());
            if let Some(snapshot) = snapshot {
                self.publish(RoomEvent::RoomMetadata {
                    login: login.id,
                    room_id: self.room.clone(),
                    title: snapshot.title,
                    live_status: snapshot.live_status,
                    area_id: snapshot.area_id,
                });
            }
        }
    }

    fn finish_readback(&self, snapshot: Option<&Snapshot>) {
        if let Some(snapshot) = snapshot {
            let mut confirmed = self.confirmed.write();
            confirmed.unconfirmed_writes = Refresh::default();
            confirmed.observe(snapshot);
        }
        self.refresh.send_replace(None);
    }

    fn publish_snapshot(&self, snapshot: Snapshot) {
        let mut confirmed = ConfirmedRoom::default();
        confirmed.observe(&snapshot);
        *self.confirmed.write() = confirmed;
        // Capture before publishing: live inserts can outrun the UI event queue.
        let danmu_high_water = self.database.danmu_high_water_mark().unwrap_or_else(|e| {
            warn!("Skipping danmu history: {e}");
            0
        });
        self.publish(RoomEvent::UpdateRoom {
            room_id: self.room.clone(),
            title: snapshot.title,
            live_status: snapshot.live_status,
            area_id: snapshot.area_id,
            danmu_high_water,
        });
    }

    pub async fn run(
        mut self,
        mut switches: watch::Receiver<(u64, u64)>,
        mut commands: UnboundedReceiver<(u64, RoomCommand)>,
        mock: bool,
    ) {
        let mut initial = None;
        loop {
            let next = until_switch(
                &mut switches,
                |(request_id, id)| self.resolve(request_id, id),
                self.serve(initial, &mut commands, mock),
            )
            .await;
            let Some((room, login, snapshot)) = next else { return };
            if room.real_id() != self.room.real_id() {
                self.tts.room_changed();
            }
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
            initial = Some((login, snapshot));
        }
    }

    async fn resolve(&self, request_id: u64, id: u64) -> Result<(RoomId, u64, Snapshot)> {
        let result = follow_login(self.login.clone(), |login| self.lookup(login, id))
            .await
            .context("Login channel closed")?;
        let _ = self.events.send(Event::RoomSwitchFinished { request_id, success: result.is_ok() });
        result
    }

    async fn lookup(&self, login: Login, id: u64) -> Result<(RoomId, u64, Snapshot)> {
        anyhow::ensure!(id != 0, "Invalid room ID");
        let init = timeout(LOOKUP_TIMEOUT, login.api.room_init(id)).await??;
        anyhow::ensure!(init.room_id != 0, "Invalid resolved room ID");
        let room = RoomId::new(init.short_id, init.room_id, init.uid);
        let snapshot = Snapshot::load(&login.api, &room).await.unwrap_or(Snapshot {
            live_status: init.live_status,
            ..Default::default()
        });
        Ok((room, login.id, snapshot))
    }

    async fn serve(
        &self,
        mut initial: Option<(u64, Snapshot)>,
        commands: &mut UnboundedReceiver<(u64, RoomCommand)>,
        mock: bool,
    ) {
        let initial_login = loop {
            let (id, snapshot) = if let Some(initial) = initial.take() {
                initial
            } else {
                let Some(initial) = follow_login(self.login.clone(), |login| async move {
                    (login.id, Snapshot::load(&login.api, &self.room).await.unwrap_or_default())
                }).await else { return };
                initial
            };
            let current = self.login.borrow();
            if current.id == id {
                self.publish_snapshot(snapshot);
                break id;
            }
        };
        self.refresh.send_replace(None);
        tokio::select! {
            _ = follow_login(self.login.clone(), |login| async move {
                if login.id != initial_login {
                    self.begin_recovery();
                }
                tokio::select! {
                    _ = self.reconnect(&login) => (),
                    _ = self.refresh_metadata(&login) => (),
                }
            }) => (),
            _ = self.commands(commands) => (),
            _ = self.mock_messages(), if mock => (),
        }
    }

    fn begin_recovery(&self) {
        self.confirmed.write().recovering = true;
        self.recover_metadata();
    }

    fn authenticated(&self) {
        let recovering = std::mem::take(&mut self.confirmed.write().recovering);
        if recovering {
            self.recover_metadata();
        }
    }

    fn recover_metadata(&self) {
        // Forget socket-only constraints across gaps. Do not restart the
        // bounded retry loop on every handshake if the target is unchanged.
        let request = self.confirmed.read().unconfirmed_writes.clone();
        self.refresh.send_if_modified(|pending| {
            if pending.as_ref() == Some(&request) {
                return false;
            }
            *pending = Some(request);
            true
        });
    }

    async fn reconnect(&self, login: &Login) {
        let mut delay = INITIAL_DELAY;
        self.publish(RoomEvent::ConnectionStatus { connected: false });
        loop {
            if let Err(e) = self.connect(login, &mut delay).await {
                warn!(room = self.room.real_id(), "Danmu connection failed: {e}");
            }
            if !self.confirmed.read().recovering {
                self.begin_recovery();
            }
            self.publish(RoomEvent::ConnectionStatus { connected: false });
            sleep(delay).await;
            delay = (delay * 2).min(MAX_DELAY);
        }
    }

    async fn connect(&self, login: &Login, delay: &mut Duration) -> Result<()> {
        let room_id = self.room.real_id();
        let danmu = timeout(LOOKUP_TIMEOUT, login.api.get_danmu_info(room_id)).await??;
        let host = select_best_danmu_host(&danmu.host_list)
            .await
            .context("No WebSocket host available")?;
        let (uid, buvid) = match login.api.live_identity() {
            Some((uid, buvid)) => (uid, buvid.to_owned()),
            None => (0, Cookies::generate_buvid3()),
        };
        let (ws, mut rx) = BiliWebSocket::new(WsInfo {
            server: format!("wss://{}:{}/sub", host.host, host.wss_port),
            room_id,
            uid,
            token: danmu.token,
            buvid,
        });

        // The driver owns the only sender. Drain queued packets before retrying,
        // but never leave a detached socket running when this future is dropped.
        let driver = async move { ws.connect().await };
        let receive = async {
            while let Some(event) = rx.recv().await {
                match event {
                    WsEvent::Authenticated => {
                        *delay = INITIAL_DELAY;
                        self.authenticated();
                        self.publish(RoomEvent::ConnectionStatus { connected: true });
                    }
                    WsEvent::HeartbeatReply(count) if count > 1 => {
                        self.publish(RoomEvent::UpdateOnline {
                            count: count.into(),
                        });
                    }
                    WsEvent::Message(body) => {
                        if let Some(cmd) = body.get("cmd").and_then(|v| v.as_str()) {
                            handle_message(cmd, &body, room_id, login.id, self, &self.database, &self.tts);
                        }
                    }
                    // The driver returns the same error to the reconnect loop.
                    WsEvent::Connected
                    | WsEvent::Disconnected
                    | WsEvent::Error(_)
                    | WsEvent::HeartbeatReply(_) => {}
                }
            }
        };
        let (result, ()) = tokio::join!(driver, receive);
        result
    }

    async fn commands(&self, commands: &mut UnboundedReceiver<(u64, RoomCommand)>) {
        let mut queries = AudienceQueries::default();
        let room = self.room.real_id();
        let owner = self.room.owner_uid();
        loop {
            let (session, command) = tokio::select! {
                cmd = commands.recv() => match cmd { Some(cmd) => cmd, None => return },
                Some(event) = queries.next() => {
                    self.publish(event);
                    continue;
                }
            };
            if session != self.id {
                continue; // Queued before the UI observed the switch.
            }
            match command {
                RoomCommand::FetchAudienceList { request_id } => {
                    let api = self.login.borrow().api.clone();
                    queries.spawn(RoomEvent::AudienceListFailed { request_id }, async move {
                        let data = api.get_online_gold_rank(room, owner, 1, 50).await?;
                        Ok(RoomEvent::AudienceListFetched {
                            request_id,
                            list: data.item,
                        })
                    });
                }
                RoomCommand::FetchGuardList { request_id, page } => {
                    let api = self.login.borrow().api.clone();
                    queries.spawn(
                        RoomEvent::GuardListFailed { request_id, page },
                        async move {
                            let data = api.get_guard_list(room, owner, page).await?;
                            guard_page(request_id, page, data)
                        },
                    );
                }
                // Serialize the deletion and its UI event with live writes. A session
                // change still invalidates an outstanding destructive confirmation.
                RoomCommand::ClearHistory(scope) => {
                    let result = match scope {
                        ClearScope::AllHistory => self.database.clear_all_history(),
                        ClearScope::RoomGifts => self.database.clear_room_gifts(room),
                        ClearScope::RoomSuperChats => self.database.clear_superchats(room),
                    };
                    match result {
                        Ok(()) => self.publish(RoomEvent::DataCleared(scope)),
                        Err(e) => {
                            warn!("Failed to clear {scope:?}: {e}");
                            self.publish(RoomEvent::DataClearFailed(scope));
                        }
                    }
                }
                // Keep writes ordered, but never retry one with replacement credentials.
                RoomCommand::Authenticated { login, action } => {
                    run_action(self.login.clone(), login, |api| self.dispatch(api, login, action)).await;
                }
            }
        }
    }

    async fn dispatch(&self, api: BiliApi, login: u64, action: RoomAction) {
        let room = self.room.real_id();
        let revisions = self.revisions();
        let result = match &action {
            RoomAction::SendDanmu { message, .. } => {
                api.send_danmu(room, message, 1, 16777215, 25).await.map(|_| None)
            }
            RoomAction::UpdateRoomTitle(title) => {
                api.update_room_title(room, title).await.map(|_| None)
            }
            RoomAction::StopLive => api.stop_live(room).await.map(|_| None),
            RoomAction::StartLive { area_v2 } => api.start_live(room, *area_v2).await.map(Some),
        };
        self.finish_action(login, action, result, revisions);
    }

    fn finish_action(
        &self,
        login: u64,
        action: RoomAction,
        result: Result<Option<StartLiveResponse>>,
        dispatched: Revisions,
    ) {
        // Serialize publication with a simultaneous login transition.
        let current = self.login.borrow();
        if current.id != login {
            return;
        }
        let operation = action.operation();
        let mut confirmed = self.confirmed.write();
        let superseded = match &action {
            RoomAction::StartLive { .. } | RoomAction::StopLive => {
                confirmed.revisions.live != dispatched.live
                    && confirmed.fields.live != Some(matches!(action, RoomAction::StartLive { .. }))
            }
            RoomAction::UpdateRoomTitle(title) => {
                confirmed.revisions.title != dispatched.title
                    && confirmed.fields.title.as_ref() != Some(title)
            }
            RoomAction::SendDanmu { .. } => false,
        };
        let result = result.and_then(|response| match response {
            Some(response) => self.handle_start_response(login, response, superseded),
            None => Ok(()),
        });
        if let Err(e) = &result {
            warn!("Room action {operation:?} failed: {e}");
        } else if superseded {
            return;
        } else if !matches!(action, RoomAction::SendDanmu { .. }) {
            let apply = |fields: &mut Refresh| match &action {
                RoomAction::UpdateRoomTitle(title) => fields.title = Some(title.clone()),
                RoomAction::StartLive { .. } => fields.live = Some(true),
                RoomAction::StopLive => fields.live = Some(false),
                RoomAction::SendDanmu { .. } => unreachable!(),
            };
            self.record_change(&mut confirmed, true, apply);
            apply(&mut confirmed.unconfirmed_writes);
        }
        drop(confirmed);
        self.publish(RoomEvent::ActionFinished { login, operation, success: result.is_ok() });
    }

    fn handle_start_response(&self, login: u64, response: StartLiveResponse, superseded: bool) -> Result<()> {
        if let Some(data) = response.data.as_ref().filter(|d| d.need_face_auth) {
            if !data.qr.is_empty() {
                self.publish(RoomEvent::FaceAuthRequired { login, qr_url: data.qr.clone() });
            }
            bail!("Face authentication required");
        }
        if response.code != 0 {
            bail!("{} (code: {})", response.message, response.code);
        }
        if let Some(rtmp) = response.data.filter(|_| !superseded).and_then(|d| d.rtmp) {
            self.publish(RoomEvent::RtmpInfo {
                login,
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

/// Room info can lag a successful write or websocket event. Allow it to
/// settle before correcting the UI; failed reads never clear confirmed data.
async fn readback<F: Future<Output = Option<Snapshot>>>(
    request: Refresh,
    mut load: impl FnMut() -> F,
) -> Option<Snapshot> {
    for delay in [INITIAL_DELAY, Duration::from_secs(1), MAX_DELAY] {
        sleep(delay).await;
        if let Some(snapshot) = load().await {
            // Never publish an inconsistent snapshot over a newer socket event.
            if request.matches(&snapshot) {
                return Some(snapshot);
            }
        }
    }
    None
}

/// Subscribe before starting token lookup. A change drops the entire old
/// attempt (including probes, an established driver or backoff), not the room.
async fn follow_login<T, F: Future<Output = T>>(
    mut login: watch::Receiver<Login>,
    connect: impl Fn(Login) -> F,
) -> Option<T> {
    loop {
        let current = login.borrow_and_update().clone();
        tokio::select! {
            biased;
            changed = login.changed() => if changed.is_err() { return None },
            result = connect(current) => return Some(result),
        }
    }
}

async fn run_action<F: Future<Output = ()>>(
    mut login: watch::Receiver<Login>,
    expected: u64,
    dispatch: impl FnOnce(BiliApi) -> F,
) {
    let api = {
        let current = login.borrow_and_update();
        if current.id != expected || current.api.live_identity().is_none() {
            return;
        }
        current.api.clone()
    };
    tokio::select! {
        biased;
        _ = login.changed() => (),
        _ = dispatch(api) => (),
    }
}

/// Keep the current session alive until a valid replacement is ready. A new
/// request supersedes an unfinished validation, even if both are ready together.
async fn until_switch<R: Copy + std::fmt::Debug, T, F: Future<Output = Result<T>>>(
    switches: &mut watch::Receiver<R>,
    resolve: impl Fn(R) -> F,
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
                        warn!("Failed to resolve room {id:?}: {e}");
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
    use jlivertool_core::events::RoomOperation;
    use serde_json::json;
    use std::future::pending;
    use tokio::sync::{mpsc, oneshot};

    fn login(id: u64, uid: Option<u64>) -> Login {
        let mut api = BiliApi::default();
        api.set_cookies(uid.map(|uid| Cookies {
            dede_user_id: uid.to_string(),
            buvid3: format!("device-{id}"),
            ..Cookies::default()
        }));
        Login { id, ..Login::guest(api) }
    }

    #[tokio::test]
    async fn panel_clears_ignore_previous_sessions_and_report_the_committed_scope() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        let (tx, mut commands) = mpsc::unbounded_channel();
        tx.send((0, RoomCommand::ClearHistory(ClearScope::AllHistory))).unwrap();
        for scope in [ClearScope::RoomGifts, ClearScope::RoomSuperChats] {
            tx.send((1, RoomCommand::ClearHistory(scope))).unwrap();
        }
        drop(tx);
        session.commands(&mut commands).await;
        for scope in [ClearScope::RoomGifts, ClearScope::RoomSuperChats] {
            assert!(matches!(events.try_recv(), Ok(Event::Room {
                session: 1, event: RoomEvent::DataCleared(s),
            }) if s == scope));
        }
        assert!(events.try_recv().is_err());
    }

    fn test_session(dir: &tempfile::TempDir) -> (
        RoomSession, watch::Sender<Login>, std::sync::mpsc::Receiver<Event>,
    ) {
        let config = ConfigStore::with_path(dir.path().join("config.json")).unwrap();
        let (tx, events) = std::sync::mpsc::channel();
        let (login, rx) = watch::channel(login(4, Some(10)));
        let session = RoomSession::new(
            EventSender::new(tx, Arc::default()),
            Arc::new(RwLock::new(config)),
            rx,
            Arc::new(Database::in_memory().unwrap()),
            Arc::new(TtsManager::new()),
        );
        (session, login, events)
    }

    #[tokio::test]
    async fn saved_danmus_match_live_events_except_for_generated_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        let mut body = json!({"info": [
            [0, 4, 25, 123456, 1700000000123_i64, 0, 0, "", 0, 0, 0, "", 1,
             {"bulge_display": 0, "emoticon_unique": "official_1", "height": 60,
              "in_player_area": 1, "is_dynamic": 1, "url": "https://example.org/emoji", "width": 90},
             {}, {"user": {"base": {"face": "https://example.org/face"}},
                  "extra": r#"{"show_reply":true,"reply_mid":12,"reply_uname":"小林"}"#}],
            "[表情]", [42, "小满", 1], [19, "粉丝", "主播", 123, 11, "", 0, 22, 33, 44, 3, 1, 99]
        ]});
        let deliver = |cmd: &str, body: &serde_json::Value| {
            handle_message(cmd, body, 123, 4, &session, &session.database, &session.tts);
            let Event::Room {
                event: RoomEvent::NewDanmu(msg),
                ..
            } = events.try_recv().unwrap()
            else {
                panic!("expected live danmu");
            };
            msg
        };
        let mirror = deliver("DANMU_MSG_MIRROR:1", &body);
        assert!(mirror.is_mirror && mirror.is_special);
        assert_eq!(mirror.sender.face, "https://example.org/face");
        assert!(mirror.sender.medal_info.is_lighted);
        assert_eq!(mirror.sender.medal_info.anchor_uid, 99);
        assert_eq!(mirror.emoji_content.as_ref().unwrap().width, 90);
        assert_eq!(mirror.reply_uname.as_deref(), Some("小林"));
        assert_eq!(mirror.metadata.reply_uid, Some(12));
        assert_eq!(mirror.metadata.sent_at_ms, Some(1_700_000_000_123));
        assert_eq!(mirror.metadata.mode, Some(4));
        assert_eq!(mirror.metadata.font_size, Some(25));
        assert_eq!(mirror.metadata.color, Some(123456));

        body["info"][3][11] = 0.into();
        let regular = deliver("DANMU_MSG", &body);
        assert!(!regular.is_mirror && !regular.sender.medal_info.is_lighted);
        body["info"][0][9] = 1.into();
        assert!(deliver("DANMU_MSG", &body).is_generated);
        assert_eq!(
            session.database.get_recent_danmus(123, 10).unwrap(),
            [mirror, regular]
        );
    }

    #[tokio::test]
    async fn identifiable_gift_and_guard_replays_do_not_reenter_the_event_queue() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        let deliver_twice = |cmd, data| {
            let body = json!({"data": data});
            for _ in 0..2 {
                handle_message(cmd, &body, 123, 4, &session, &session.database, &session.tts);
            }
        };
        let mut gift = json!({
            "uid": 42, "uname": "viewer", "giftId": 1, "giftName": "flower",
            "num": 1, "price": 100, "coin_type": "gold", "timestamp": 1234,
            "tid": "1234567890123456789"
        });
        deliver_twice("SEND_GIFT", gift.clone());
        deliver_twice("USER_TOAST_MSG", json!({
            "uid": 42, "username": "viewer", "guard_level": 3, "num": 1,
            "price": 198000, "unit": "月", "op_type": 1, "start_time": 1234,
            "payflow_id": "1234567890123456789"
        }));
        assert!(matches!(events.try_recv(), Ok(Event::Room { event: RoomEvent::NewGift(_), .. })));
        assert!(matches!(events.try_recv(), Ok(Event::Room { event: RoomEvent::NewGuard(_), .. })));
        assert!(events.try_recv().is_err());
        gift["tid"] = serde_json::Value::Null;
        deliver_twice("SEND_GIFT", gift);
        assert_eq!(events.try_iter().count(), 2);
        assert_eq!(session.database.get_recent_gifts(123, 10).unwrap().len(), 3);
        assert_eq!(session.database.get_recent_guards(123, 10).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn room_change_requests_missing_metadata_but_rejects_old_connections() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        let mut requests = session.refresh.subscribe();
        let packet = |login, data| handle_message(
            "ROOM_CHANGE", &json!({"data": data}), session.room.real_id(), login,
            &session, &session.database, &session.tts,
        );
        packet(4, json!({"area_id": 123}));
        assert!(!requests.has_changed().unwrap());
        packet(4, json!({"area_name": "音乐"}));
        assert!(requests.borrow_and_update().is_some());
        packet(3, json!({"title": "stale"}));
        assert!(!requests.has_changed().unwrap());
        assert!(matches!(events.try_recv(), Ok(Event::Room {
            session: 1, event: RoomEvent::RoomChange(change),
        }) if change.area_id == Some(123) && change.title.is_empty()));
        assert!(matches!(events.try_recv(), Ok(Event::Room { event: RoomEvent::RoomChange(_), .. })));
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn reconnect_read_constrains_only_new_announcements() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        session.publish_snapshot(Snapshot {
            live_status: 1, title: "old".into(), area_id: 111, ..Default::default()
        });
        session.publish_room_change(4, RoomEvent::LiveStart);
        let mut pending = session.refresh.subscribe();
        assert_eq!(pending.borrow().as_ref().unwrap().live, Some(true));
        session.begin_recovery();
        assert!(pending.has_changed().unwrap());
        assert!(pending.borrow_and_update().as_ref().unwrap().matches(&Snapshot::default()));
        session.authenticated();
        // Even a duplicate relative to the old connection is fresh evidence.
        session.publish_room_change(4, RoomEvent::LiveStart);
        let mut updated = Snapshot {
            live_status: 1, title: "new".into(), area_id: 222, ..Default::default()
        };
        let request = session.refresh.borrow().clone().unwrap();
        assert!(request.matches(&updated));
        updated.live_status = 0;
        assert!(!request.matches(&updated));
    }

    #[tokio::test]
    async fn reauthentication_preserves_writes_made_after_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        session.publish_room_change(4, RoomEvent::LiveEnd);
        session.begin_recovery();
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(None), session.revisions());
        session.finish_action(4, RoomAction::UpdateRoomTitle("new".into()), Ok(None), session.revisions());
        session.authenticated();
        let request = session.refresh.borrow().clone().unwrap();
        let mut snapshot = Snapshot { title: "new".into(), ..Default::default() };
        assert!(!request.matches(&snapshot));
        snapshot.live_status = 1;
        assert!(request.matches(&snapshot));
        snapshot.title = "old".into();
        assert!(!request.matches(&snapshot));

        session.begin_recovery();
        session.finish_action(4, RoomAction::StopLive, Ok(None), session.revisions());
        session.authenticated();
        assert_eq!(session.refresh.borrow().as_ref().unwrap().live, Some(false));
    }

    #[tokio::test]
    async fn writes_survive_first_handshake_failure_and_rapid_disconnect_until_readback() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        session.publish_snapshot(Snapshot { area_id: 42, ..Default::default() });
        session.finish_action(4, RoomAction::StartLive { area_v2: 42 }, Ok(None), session.revisions());
        session.finish_action(4, RoomAction::UpdateRoomTitle("new".into()), Ok(None), session.revisions());
        session.begin_recovery(); // first handshake failed
        let mut pending = session.refresh.subscribe();
        let mut snapshot = Snapshot { title: "new".into(), ..Default::default() };
        assert!(!pending.borrow().as_ref().unwrap().matches(&snapshot));
        session.authenticated();
        session.begin_recovery(); // disconnected before the first read matched
        session.authenticated();
        assert!(!pending.has_changed().unwrap(), "retries must not restart the same read");
        snapshot.live_status = 1;
        assert!(pending.borrow().as_ref().unwrap().matches(&snapshot));
        snapshot.title = "old".into();
        assert!(!pending.borrow().as_ref().unwrap().matches(&snapshot));
        snapshot.title = "new".into();
        session.finish_readback(Some(&snapshot));
        session.begin_recovery();
        assert!(pending.borrow_and_update().as_ref().unwrap().matches(&Snapshot::default()));

        session.finish_action(4, RoomAction::StopLive, Ok(None), session.revisions());
        session.finish_readback(None); // exhausted before authentication
        assert!(pending.borrow().is_none());
        session.authenticated();
        assert!(!pending.borrow().as_ref().unwrap().matches(&snapshot));
        session.finish_readback(None); // still stale after authentication
        session.begin_recovery();
        assert!(!pending.borrow().as_ref().unwrap().matches(&snapshot));
        session.finish_readback(Some(&Snapshot::default()));
        session.authenticated();
        assert!(pending.borrow().as_ref().unwrap().matches(&snapshot));
    }

    #[tokio::test]
    async fn socket_reversal_releases_only_the_conflicting_write() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(None), session.revisions());
        session.finish_action(4, RoomAction::UpdateRoomTitle("new".into()), Ok(None), session.revisions());
        session.publish_room_change(4, RoomEvent::LiveStart);
        assert_eq!(session.confirmed.read().unconfirmed_writes.live, Some(true));
        session.publish_room_change(4, RoomEvent::LiveEnd);
        session.begin_recovery();
        let request = session.refresh.borrow().clone().unwrap();
        assert_eq!(request.live, None);
        assert_eq!(request.title.as_deref(), Some("new"));
    }

    #[tokio::test]
    async fn area_announcement_constrains_later_unrelated_reads() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        let change = |data| handle_message(
            "ROOM_CHANGE", &json!({"data": data}), session.room.real_id(), 4,
            &session, &session.database, &session.tts,
        );
        change(json!({"area_id": 222}));
        assert!(session.refresh.borrow().is_none());
        change(json!({"title": "new"}));
        let mut stale = Snapshot { title: "new".into(), area_id: 111, ..Default::default() };
        assert!(!session.refresh.borrow().as_ref().unwrap().matches(&stale));
        session.refresh.send_replace(None);
        session.finish_action(4, RoomAction::StartLive { area_v2: 222 }, Ok(None), session.revisions());
        stale.live_status = 1;
        assert!(!session.refresh.borrow().as_ref().unwrap().matches(&stale));
        stale.area_id = 222;
        assert!(session.refresh.borrow().as_ref().unwrap().matches(&stale));
    }

    #[tokio::test]
    async fn late_echo_of_previous_action_does_not_cancel_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(None), session.revisions());
        events.try_recv().unwrap();
        let stop = session.revisions();
        session.publish_room_change(4, RoomEvent::LiveStart);
        events.try_recv().unwrap();
        session.finish_action(4, RoomAction::StopLive, Ok(None), stop);
        assert!(matches!(events.try_recv(), Ok(Event::Room {
            event: RoomEvent::ActionFinished { operation: RoomOperation::StopLive, success: true, .. }, ..
        })));
        assert_eq!(session.refresh.borrow().as_ref().unwrap().live, Some(false));

        let start = session.revisions();
        session.publish_room_change(4, RoomEvent::LiveEnd);
        events.try_recv().unwrap();
        let response = StartLiveResponse {
            code: 0, message: String::new(),
            data: serde_json::from_value(json!({"rtmp":{"addr":"new","code":"key"}})).unwrap(),
        };
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(Some(response)), start);
        assert!(matches!(events.try_recv(), Ok(Event::Room {
            event: RoomEvent::RtmpInfo { addr, .. }, ..
        }) if addr == "new"));
        assert!(matches!(events.try_recv(), Ok(Event::Room {
            event: RoomEvent::ActionFinished { operation: RoomOperation::StartLive, success: true, .. }, ..
        })));
        assert_eq!(session.refresh.borrow().as_ref().unwrap().live, Some(true));
    }

    #[tokio::test]
    async fn real_reversal_after_dispatch_supersedes_an_http_success() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        session.publish_room_change(4, RoomEvent::LiveEnd);
        let before = session.revisions();
        session.publish_room_change(4, RoomEvent::LiveStart);
        session.publish_room_change(4, RoomEvent::LiveEnd);
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(None), before);
        assert_eq!(events.try_iter().count(), 3);
        assert_eq!(session.refresh.borrow().as_ref().unwrap().live, Some(false));
    }

    #[tokio::test]
    async fn newer_socket_status_supersedes_late_live_completions() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        let before = session.revisions();
        session.publish_room_change(4, RoomEvent::LiveEnd);
        events.try_recv().unwrap();
        let response = StartLiveResponse {
            code: 0, message: String::new(),
            data: serde_json::from_value(json!({"rtmp":{"addr":"old","code":"old"}})).unwrap(),
        };
        session.finish_action(4, RoomAction::StartLive { area_v2: 3 }, Ok(Some(response)), before);
        assert!(events.try_recv().is_err());
        assert_eq!(session.refresh.borrow().as_ref().unwrap().live, Some(false));

        let before = session.revisions();
        session.publish_room_change(4, RoomEvent::LiveStart);
        events.try_recv().unwrap();
        session.refresh.send_replace(None); // readback already completed
        session.finish_action(4, RoomAction::StopLive, Ok(None), before);
        assert!(events.try_recv().is_err());
        assert!(session.refresh.borrow().is_none());
    }

    #[tokio::test]
    async fn only_successful_room_writes_trigger_readback_even_without_rtmp() {
        let dir = tempfile::tempdir().unwrap();
        let (session, login_tx, events) = test_session(&dir);
        let mut requests = session.refresh.subscribe();
        let start = |id, code, data| session.finish_action(
            id, RoomAction::StartLive { area_v2: 3 }, Ok(Some(StartLiveResponse {
                code, message: String::new(), data: serde_json::from_value(data).unwrap(),
            })),
            session.revisions(),
        );
        let finished = |expected, ok| assert!(matches!(events.try_recv(), Ok(Event::Room {
            session: 1, event: RoomEvent::ActionFinished { login: 4, operation, success },
        }) if operation == expected && success == ok));
        for code in [-1, 0] {
            start(4, code, json!({"need_face_auth": true, "qr": "auth"}));
            assert!(matches!(events.try_recv(), Ok(Event::Room {
                event: RoomEvent::FaceAuthRequired { login: 4, .. }, ..
            })));
            finished(RoomOperation::StartLive, false);
            assert!(!requests.has_changed().unwrap());
        }
        start(4, 0, json!(null));
        finished(RoomOperation::StartLive, true);
        assert_eq!(requests.borrow_and_update().as_ref().unwrap().live, Some(true));
        handle_message(
            "ROOM_CHANGE", &json!({"data": {"area_id": 88}}), session.room.real_id(), 4,
            &session, &session.database, &session.tts,
        );
        assert!(matches!(events.try_recv(), Ok(Event::Room { event: RoomEvent::RoomChange(_), .. })));
        assert!(matches!(*requests.borrow_and_update(), Some(Refresh {
            live: Some(true), area: Some(ExpectedArea::Id(88)), ..
        })));
        session.finish_action(4, RoomAction::StopLive, Ok(None), session.revisions());
        finished(RoomOperation::StopLive, true);
        assert_eq!(requests.borrow_and_update().as_ref().unwrap().live, Some(false));
        session.finish_action(4, RoomAction::UpdateRoomTitle("new".into()), Ok(None), session.revisions());
        finished(RoomOperation::UpdateRoomTitle, true);
        assert_eq!(requests.borrow_and_update().as_ref().unwrap().title.as_deref(), Some("new"));
        login_tx.send(login(5, Some(10))).unwrap();
        start(4, 0, json!({"rtmp": {"addr": "old", "code": "old"}}));
        assert!(events.try_recv().is_err());
        assert!(!requests.has_changed().unwrap());
    }

    #[tokio::test]
    async fn name_only_area_change_waits_for_matching_room_info() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, _events) = test_session(&dir);
        let change = |data| handle_message(
            "ROOM_CHANGE", &json!({"data": data}), session.room.real_id(), 4,
            &session, &session.database, &session.tts,
        );
        change(json!({"area_name": "音乐", "parent_area_name": "娱乐"}));
        change(json!({"title": "new"}));
        let request = session.refresh.borrow().clone().unwrap();
        let mut answers = [(11, "旧分区"), (22, "音乐")].into_iter();
        let snapshot = readback(request, || {
            std::future::ready(answers.next().map(|(area_id, name)| Snapshot {
                area_id, area_name: name.into(), parent_area_name: "娱乐".into(),
                title: "new".into(), ..Default::default()
            }))
        }).await.unwrap();
        assert_eq!(snapshot.area_id, 22);
        change(json!({"area_id": 33}));
        change(json!({"title": "updated"}));
        assert!(matches!(session.refresh.borrow().as_ref().unwrap().area,
            Some(ExpectedArea::Id(33))));
    }

    #[tokio::test]
    async fn live_readback_waits_out_a_lagging_first_result() {
        let mut statuses = [0, 1].into_iter();
        let request = Refresh { live: Some(true), ..Default::default() };
        let snapshot = readback(request, || {
            std::future::ready(statuses.next().map(|live_status| Snapshot {
                live_status, ..Default::default()
            }))
        }).await.unwrap();
        assert_eq!(snapshot.live_status, 1);
    }

    #[tokio::test]
    async fn failed_requests_report_only_their_scope_and_operation() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _login, events) = test_session(&dir);
        // A missing cookie fails each write locally before any network request.
        for (action, expected) in [
            (
                RoomAction::SendDanmu { request_id: 5, message: "draft".into() },
                RoomOperation::SendDanmu { request_id: 5 },
            ),
            (RoomAction::UpdateRoomTitle("title".into()), RoomOperation::UpdateRoomTitle),
            (RoomAction::StartLive { area_v2: 3 }, RoomOperation::StartLive),
            (RoomAction::StopLive, RoomOperation::StopLive),
        ] {
            session.dispatch(BiliApi::default(), 4, action).await;
            assert!(matches!(events.try_recv(), Ok(Event::Room {
                session: 1, event: RoomEvent::ActionFinished { login: 4, operation, success: false },
            }) if operation == expected));
        }
        session.dispatch(BiliApi::default(), 3, RoomAction::StopLive).await;
        assert!(events.try_recv().is_err());
        assert!(session.resolve(7, 0).await.is_err());
        assert!(matches!(events.try_recv(), Ok(Event::RoomSwitchFinished { request_id: 7, success: false })));
    }

    #[tokio::test]
    async fn queued_actions_require_the_original_authenticated_incarnation() {
        let (tx, rx) = watch::channel(login(0, None));
        let mut sent = vec![];
        for (id, uid) in [(0, None), (1, Some(10)), (2, Some(20)), (3, Some(10)), (4, None)] {
            tx.send(login(id, uid)).unwrap();
            for queued in 0..=id {
                let sent = &mut sent;
                run_action(rx.clone(), queued, |api| async move {
                    let (uid, device) = api.live_identity().unwrap();
                    sent.push((queued, uid, device.to_owned()));
                })
                .await;
            }
        }
        assert_eq!(sent, [
            (1, 10, "device-1".into()),
            (2, 20, "device-2".into()),
            (3, 10, "device-3".into()),
        ]);
    }

    #[tokio::test]
    async fn login_change_cancels_a_write_instead_of_replaying_it() {
        let (tx, rx) = watch::channel(login(1, Some(10)));
        let (alive, dropped) = oneshot::channel::<()>();
        let action = run_action(rx, 1, |_| async move {
            let _alive = alive;
            tx.send(login(2, None)).unwrap();
            pending().await
        });
        timeout(Duration::from_secs(1), action).await.unwrap();
        assert!(dropped.await.is_err());
    }

    #[tokio::test]
    async fn socket_follows_changes_during_setup_receive_and_backoff() {
        let (tx, rx) = watch::channel(login(0, None));
        let (started, mut attempts) = mpsc::unbounded_channel();
        let started = &started;
        let connection = follow_login(rx, |login| async move {
            let (alive, dropped) = oneshot::channel::<()>();
            let user = login.api.live_identity().map(|(uid, device)| (uid, device.to_owned()));
            started.send((login.id, user, dropped)).unwrap();
            let _alive = alive;
            pending::<()>().await
        });
        let changes = async {
            for (id, uid) in [(0, None), (1, Some(10)), (2, None), (3, Some(10))] {
                let (actual, user, dropped) = attempts.recv().await.unwrap();
                assert_eq!(actual, id);
                assert_eq!(user, uid.map(|uid| (uid, format!("device-{id}"))));
                if id == 3 {
                    drop(tx);
                    assert!(dropped.await.is_err());
                    break;
                }
                tx.send(login(id + 1, (id != 1).then_some(10))).unwrap();
                assert!(dropped.await.is_err());
            }
        };
        timeout(Duration::from_secs(1), async {
            let (result, ()) = tokio::join!(connection, changes);
            assert_eq!(result, None);
        }).await.unwrap();
    }

    #[tokio::test]
    async fn audience_queries_report_failures_with_the_original_request_and_page() {
        let mut queries = AudienceQueries::default();
        queries.spawn(RoomEvent::AudienceListFailed { request_id: 4 }, async {
            bail!("offline")
        });
        assert!(matches!(
            queries.next().await,
            Some(RoomEvent::AudienceListFailed { request_id: 4 })
        ));

        queries.spawn(
            RoomEvent::GuardListFailed {
                request_id: 5,
                page: 2,
            },
            async {
                let data = serde_json::from_str(r#"{"info":{"now":1}}"#)?;
                guard_page(5, 2, data)
            },
        );
        assert!(matches!(
            queries.next().await,
            Some(RoomEvent::GuardListFailed {
                request_id: 5,
                page: 2
            })
        ));

        queries.spawn(RoomEvent::AudienceListFailed { request_id: 6 }, pending());
        queries.tasks.abort_all();
        assert!(matches!(
            queries.next().await,
            Some(RoomEvent::AudienceListFailed { request_id: 6 })
        ));
        assert!(queries.next().await.is_none());
    }

    #[test]
    fn audience_guard_top_three_only_precede_the_first_page() {
        for (page, expected) in [(1, vec![1, 2]), (2, vec![2])] {
            let data = serde_json::from_value(serde_json::json!({
                "top3": [{"uid": 1}],
                "list": [{"uid": 2}],
                "info": {"now": page, "page": 3, "num": 80}
            }))
            .unwrap();
            let RoomEvent::GuardListFetched {
                request_id,
                list,
                total,
                page: received,
                total_pages,
            } = guard_page(7, page, data).unwrap()
            else {
                panic!("expected guard page");
            };
            assert_eq!((request_id, total, received), (7, 80, page));
            assert_eq!(total_pages, 3);
            assert_eq!(
                list.iter().map(|item| item.uid).collect::<Vec<_>>(),
                expected
            );
        }
    }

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
