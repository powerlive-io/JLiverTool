//! Offline desktop pipeline measurement. See crates/README.md for invocation and scope.

use super::{handle_message, EventSender, Login, RoomSession};
use gpui::{AppContext, TestAppContext};
use jlivertool_core::{
    bilibili::ws::{BiliWsMessage, MessageOp, WsBodyVer},
    events::RoomEvent,
    tts::TtsManager,
    types::RoomId,
    ConfigStore, Database,
};
use jlivertool_ui::views::{main_view::LiveTimings, MainView};
use parking_lot::RwLock;
use serde_json::json;
use std::{
    cell::RefCell,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const ROOM: u64 = 42;
const POLL: Duration = Duration::from_millis(200);

struct Backend {
    writes: Vec<Duration>,
    enqueued: Vec<Instant>,
}

// Only the single replay producer collects samples. In particular the initial
// room snapshot and unrelated tests on other threads aren't in the series.
thread_local! {
    static BACKEND: RefCell<Option<Backend>> = const { RefCell::new(None) };
}

pub(super) fn record_write(started: Instant) {
    let elapsed = started.elapsed();
    BACKEND.with_borrow_mut(|samples| {
        if let Some(samples) = samples {
            samples.writes.push(elapsed);
        }
    });
}

pub(super) fn record_enqueue() {
    BACKEND.with_borrow_mut(|samples| {
        if let Some(samples) = samples {
            samples.enqueued.push(Instant::now());
        }
    });
}

fn packet(i: usize) -> BiliWsMessage {
    let uid = i % 251 + 1;
    let name = format!("观众{uid}");
    let body = match i % 100 {
        99 => json!({"cmd":"SUPER_CHAT_MESSAGE", "data":{
            "uid":uid, "user_info":{"uname":name}, "id":i + 1, "price":30,
            "message":format!("加油！#{i}"), "start_time":1700000000, "end_time":1700000060
        }}),
        n if n % 10 == 9 => json!({"cmd":"SEND_GIFT", "data":{
            "uid":uid, "uname":name, "giftId":1, "giftName":"小花", "num":i / 10 % 5 + 1,
            "coin_type":"gold", "price":100, "timestamp":1700000000,
            "tid":format!("{i:019}")
        }}),
        _ => json!({"cmd":"DANMU_MSG", "info":[
            [], format!("这段太精彩了！#{i}"), [uid,name,0], [12,"粉丝","主播",ROOM,0,0,0,0,0,0,0,1]
        ]}),
    };
    // The outgoing packet builder defaults to version 1. A server JSON
    // SendMsgReply uses version 0; retain the real header and body parser.
    let mut bytes = BiliWsMessage::new(MessageOp::SendMsgReply, &body.to_string()).into_bytes();
    bytes[6..8].copy_from_slice(&(WsBodyVer::Normal as u16).to_be_bytes());
    BiliWsMessage::from_buffer(bytes)
}

fn parameter(name: &str, default: usize) -> usize {
    std::env::var(name).map_or(default, |s| {
        s.parse().unwrap_or_else(|_| panic!("invalid {name}: {s}"))
    })
}

fn replay(
    count: usize,
    burst: usize,
    interval: Duration,
    session: &RoomSession,
    db: &Arc<Database>,
    tts: &Arc<TtsManager>,
) -> (Vec<Instant>, Backend) {
    BACKEND.set(Some(Backend {
        writes: Vec::with_capacity(count),
        enqueued: Vec::with_capacity(count),
    }));
    let mut arrivals = Vec::with_capacity(count.div_ceil(burst));
    let mut next = Instant::now();
    for start in (0..count).step_by(burst) {
        let packets: Vec<_> = (start..start.saturating_add(burst).min(count))
            .map(packet)
            .collect();
        thread::sleep(next.saturating_duration_since(Instant::now()));
        let arrived = Instant::now();
        arrivals.push(arrived);
        next = arrived + interval;
        for packet in packets {
            let parsed = packet.parse().unwrap();
            let [body] = parsed.body.as_slice() else {
                panic!("expected one server message");
            };
            let cmd = body["cmd"].as_str().unwrap();
            handle_message(cmd, body, ROOM, 0, session, db, tts);
        }
    }
    (arrivals, BACKEND.take().unwrap())
}

fn report(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
    eprintln!(
        "{label}: n={} mean={:.3}ms p95={:.3}ms p99={:.3}ms",
        samples.len(),
        samples.iter().sum::<Duration>().as_secs_f64() * 1000. / samples.len() as f64,
        percentile(95).as_secs_f64() * 1000.,
        percentile(99).as_secs_f64() * 1000.,
    );
}

#[test]
#[ignore = "manual offline measurement; see crates/README.md"]
fn offline_pipeline() {
    let count = parameter("JLIVE_COUNT", 5000);
    let burst = parameter("JLIVE_BURST", 100);
    let interval = Duration::from_millis(parameter("JLIVE_INTERVAL_MS", 100) as u64);
    assert!(count > 0 && burst > 0);
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::new(&dir.path().join("history.sqlite")).unwrap());
    let config = ConfigStore::with_path(dir.path().join("config.json")).unwrap();
    let room_id = RoomId::new(0, ROOM, 123);
    config.set_room(room_id.clone()).unwrap();
    let tts = Arc::new(TtsManager::new()); // All speech disabled by default.
    let (events, rx) = mpsc::channel();
    let pending = Arc::default();
    let session = RoomSession::new(
        EventSender::new(events, Arc::clone(&pending)),
        Arc::new(RwLock::new(config)),
        watch::channel(Login::guest(Default::default())).1,
        db.clone(),
        tts.clone(),
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui::init);
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, mpsc::channel().0, pending, cx);
        main.set_database(db.clone());
        main
    });
    session.publish(RoomEvent::UpdateRoom {
        room_id,
        title: "离线测试".into(),
        live_status: 1,
        area_id: 1,
        danmu_high_water: 0,
    });
    cx.run_until_parked();
    let tick = || {
        cx.dispatcher.advance_clock(POLL);
        cx.run_until_parked();
    };
    tick();
    cx.update(|cx| cx.set_global(LiveTimings::default()));

    let (arrivals, backend) = thread::scope(|scope| {
        let producer = scope.spawn(|| replay(count, burst, interval, &session, &db, &tts));
        // The test dispatcher has a virtual clock. Pace it with wall time so
        // the real MainView timer drains concurrently with the SQLite writer.
        loop {
            thread::sleep(POLL);
            let finished = producer.is_finished();
            tick();
            if finished {
                break;
            }
        }
        producer.join().unwrap()
    });
    let ui = cx.update(|cx| cx.remove_global::<LiveTimings>());
    let dequeued = ui.dequeued.into_inner();
    let visible = ui.visible.into_inner();
    drop(main);
    cx.quit();

    let rows = db.get_time_based_stats(ROOM, 0).unwrap();
    assert_eq!(rows.danmu_count, (count - count / 10) as u64);
    assert_eq!(rows.gift_count, (count / 10 - count / 100) as u64);
    assert_eq!(rows.superchat_count, (count / 100) as u64);
    assert_eq!(backend.writes.len(), count);
    assert_eq!(backend.enqueued.len(), count);
    assert_eq!(dequeued.len(), count);
    assert_eq!(visible.len(), count);

    // One packet -> one row -> one FIFO event -> one visible append, even
    // when a single drain evicts more than an entire window of history.
    let mut received = 0;
    let mut peak = 0;
    let mut latency = Vec::with_capacity(count);
    for (i, &sent) in backend.enqueued.iter().enumerate() {
        assert!(sent <= dequeued[i] && dequeued[i] <= visible[i]);
        while received < i && dequeued[received] <= sent {
            received += 1;
        }
        peak = peak.max(i + 1 - received);
        latency.push(visible[i] - arrivals[i / burst]);
    }
    let elapsed = visible[count - 1] - arrivals[0];
    eprintln!(
        "count={count} burst={burst} interval={interval:?} danmu={} gifts={} sc={} \
         elapsed={elapsed:?} throughput={:.1} msg/s ui_queue_peak={peak} ui_queue_final={}",
        rows.danmu_count,
        rows.gift_count,
        rows.superchat_count,
        count as f64 / elapsed.as_secs_f64(),
        backend.enqueued.len() - dequeued.len(),
    );
    eprintln!("sqlite_total={:?}", backend.writes.iter().sum::<Duration>());
    report("sqlite_write", backend.writes);
    report(
        "ui_queue_wait",
        dequeued
            .iter()
            .zip(backend.enqueued)
            .map(|(&end, start)| end - start)
            .collect(),
    );
    report("burst_to_visible", latency);
}
