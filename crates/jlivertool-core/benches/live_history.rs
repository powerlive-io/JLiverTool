use criterion::{criterion_group, criterion_main, Criterion};
use jlivertool_core::{messages::DanmuMessage, Database};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{hint::black_box, path::Path};

const ROOM: u64 = 42;

fn history(path: &Path) -> Database {
    let db = Database::new(path).unwrap();
    // 2,000 speakers, 60 messages each. The newest 20,000 fall well
    // inside the restore window; the other 100,000 are from yesterday.
    Connection::open(path)
        .unwrap()
        .execute(
            "WITH RECURSIVE seq(i) AS (
                 VALUES(0) UNION ALL SELECT i + 1 FROM seq WHERE i < 119999
             )
             INSERT INTO danmus (room_id, sender_uid, sender_uname, sender_face,
                 medal_level, medal_name, medal_anchor_uname, medal_anchor_roomid,
                 medal_guard_level, content, is_special, timestamp)
             SELECT ?1, i % 2000, '观众' || (i % 2000), '', 12, '粉丝', '主播', ?1,
                    0, '测试弹幕 ' || i, 0,
                    ?2 + CASE WHEN i < 100000 THEN -86400 + i / 20
                              ELSE -1200 + (i - 100000) / 20 END FROM seq",
            params![ROOM, chrono::Utc::now().timestamp()],
        )
        .unwrap();
    eprintln!("Seeded history: {} bytes", path.metadata().unwrap().len());
    db
}

fn live_history(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let db = history(&dir.path().join("history.sqlite"));
    let mut g = c.benchmark_group("live_history");

    g.bench_function("restore_30min", |b| {
        b.iter(|| {
            let since = chrono::Utc::now().timestamp() - 30 * 60;
            db.get_recent_danmus_since(black_box(ROOM), since, 200)
                .unwrap()
        })
    });
    for (label, uid) in [("viewer_hit_50", 7), ("viewer_miss", 2000)] {
        g.bench_function(label, |b| {
            b.iter(|| db.get_danmus_by_user(ROOM, black_box(uid), 50).unwrap())
        });
    }

    // The live backend commits each message to a file-backed database. Keep
    // that durability cost in the control; run it after all read workloads.
    let mut msg =
        DanmuMessage::from_raw(&json!({"info":[[], "直播弹幕", [7, "观众7"]]}), None).unwrap();
    g.bench_function("insert_one", |b| {
        b.iter(|| {
            msg.sender.uid = (msg.sender.uid + 1) % 2000;
            db.insert_danmu(ROOM, black_box(&msg)).unwrap()
        })
    });
    g.finish();
}

criterion_group!(benches, live_history);
criterion_main!(benches);
