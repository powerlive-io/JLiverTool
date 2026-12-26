//! SQLite database for storing danmus, gifts, guards, and superchats

use crate::messages::{DanmuMessage, DanmuMetadata, GiftMessage, GuardMessage, SuperChatMessage};
use crate::types::{EmojiContent, MedalInfo, Sender};
use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::{params, Connection, Row};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// Only the non-column fields. In particular, don't duplicate the text, face
/// URL and username on every row or persist the original WebSocket envelope.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct DanmuDetails {
    metadata: DanmuMetadata,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_mirror: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_generated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    emoji_content: Option<EmojiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    side_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_uname: Option<String>,
}

fn medal_json(medal: &MedalInfo) -> serde_json::Result<Option<String>> {
    (medal != &MedalInfo::default())
        .then(|| serde_json::to_string(medal))
        .transpose()
}

/// Old rows have NULL extensions. A damaged extension should likewise affect
/// only that field of one row, not prevent the room's history from loading.
fn read_json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    Ok(row
        .get_ref(column)?
        .as_bytes()
        .ok()
        .and_then(|bytes| serde_json::from_slice(bytes).ok()))
}

fn read_sender(row: &Row<'_>) -> rusqlite::Result<Sender> {
    let medal_info = if let Some(medal) = read_json(row, "medal_json")? {
        medal
    } else {
        let mut medal = MedalInfo {
            medal_level: row.get::<_, Option<u8>>("medal_level")?.unwrap_or_default(),
            medal_name: row
                .get::<_, Option<String>>("medal_name")?
                .unwrap_or_default(),
            ..Default::default()
        };
        // Only danmus had these columns. Old rows cannot distinguish a dark
        // badge from a lit one; show a recorded badge unless explicitly unlit.
        if row.as_ref().column_index("medal_anchor_roomid").is_ok() {
            medal.anchor_uname = row
                .get::<_, Option<String>>("medal_anchor_uname")?
                .unwrap_or_default();
            medal.anchor_roomid = row
                .get::<_, Option<i64>>("medal_anchor_roomid")?
                .unwrap_or_default() as u64;
            medal.guard_level = row
                .get::<_, Option<u8>>("medal_guard_level")?
                .unwrap_or_default();
            medal.is_lighted = medal.medal_level > 0 && !medal.medal_name.is_empty();
        }
        medal
    };
    Ok(Sender {
        uid: row.get::<_, i64>("sender_uid")? as u64,
        uname: row.get("sender_uname")?,
        face: row
            .get::<_, Option<String>>("sender_face")?
            .unwrap_or_default(),
        medal_info,
    })
}

/// Database store for JLiverTool
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Create a new database connection
    pub fn new(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_tables()?;
        Ok(db)
    }

    /// Create an in-memory database (for testing)
    #[allow(dead_code)]
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_tables()?;
        Ok(db)
    }

    /// Initialize database tables
    fn init_tables(&self) -> Result<()> {
        let conn = self.conn.lock();

        // Danmu messages table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS danmus (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                room_id INTEGER NOT NULL,
                sender_uid INTEGER NOT NULL,
                sender_uname TEXT NOT NULL,
                sender_face TEXT,
                medal_level INTEGER,
                medal_name TEXT,
                medal_anchor_uname TEXT,
                medal_anchor_roomid INTEGER,
                medal_guard_level INTEGER,
                content TEXT NOT NULL,
                is_special INTEGER DEFAULT 0,
                timestamp INTEGER NOT NULL,
                created_at INTEGER DEFAULT (strftime('%s', 'now'))
            )",
            [],
        )?;

        // Gift messages table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS gifts (
                id TEXT PRIMARY KEY,
                room_id INTEGER NOT NULL,
                sender_uid INTEGER NOT NULL,
                sender_uname TEXT NOT NULL,
                sender_face TEXT,
                medal_level INTEGER,
                medal_name TEXT,
                gift_id INTEGER NOT NULL,
                gift_name TEXT NOT NULL,
                gift_price INTEGER NOT NULL,
                coin_type TEXT NOT NULL,
                action TEXT NOT NULL,
                num INTEGER NOT NULL,
                timestamp INTEGER NOT NULL,
                archived INTEGER DEFAULT 0,
                created_at INTEGER DEFAULT (strftime('%s', 'now'))
            )",
            [],
        )?;

        // Add archived column if it doesn't exist (migration for existing databases)
        let _ = conn.execute("ALTER TABLE gifts ADD COLUMN archived INTEGER DEFAULT 0", []);

        // Guard messages table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS guards (
                id TEXT PRIMARY KEY,
                room_id INTEGER NOT NULL,
                sender_uid INTEGER NOT NULL,
                sender_uname TEXT NOT NULL,
                sender_face TEXT,
                num INTEGER NOT NULL,
                unit TEXT NOT NULL,
                guard_level INTEGER NOT NULL,
                price INTEGER NOT NULL,
                timestamp INTEGER NOT NULL,
                archived INTEGER DEFAULT 0,
                created_at INTEGER DEFAULT (strftime('%s', 'now'))
            )",
            [],
        )?;

        // Add archived column if it doesn't exist (migration for existing databases)
        let _ = conn.execute("ALTER TABLE guards ADD COLUMN archived INTEGER DEFAULT 0", []);

        // SuperChat messages table
        conn.execute(
            "CREATE TABLE IF NOT EXISTS superchats (
                id TEXT PRIMARY KEY,
                room_id INTEGER NOT NULL,
                sender_uid INTEGER NOT NULL,
                sender_uname TEXT NOT NULL,
                sender_face TEXT,
                medal_level INTEGER,
                medal_name TEXT,
                message TEXT NOT NULL,
                price INTEGER NOT NULL,
                start_time INTEGER NOT NULL,
                end_time INTEGER NOT NULL,
                background_color TEXT,
                background_bottom_color TEXT,
                timestamp INTEGER NOT NULL,
                archived INTEGER DEFAULT 0,
                created_at INTEGER DEFAULT (strftime('%s', 'now'))
            )",
            [],
        )?;

        // Add archived column if it doesn't exist (migration for existing databases)
        let _ = conn.execute("ALTER TABLE superchats ADD COLUMN archived INTEGER DEFAULT 0", []);

        // Additive, nullable extensions: no rewrite of existing history. Check
        // each column so interrupted upgrades can resume without hiding errors.
        for (table, column) in [
            ("danmus", "medal_json"),
            ("danmus", "details_json"),
            ("gifts", "medal_json"),
            ("superchats", "medal_json"),
        ] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
                [table, column],
                |row| row.get(0),
            )?;
            if !exists {
                conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"), [])?;
            }
        }

        // Create indexes for common queries
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_danmus_room_timestamp ON danmus(room_id, timestamp DESC)",
            [],
        )?;
        // The user card asks for the newest 50 rows of one speaker, not the room.
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_danmus_room_sender_timestamp
             ON danmus(room_id, sender_uid, timestamp DESC)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_gifts_room_timestamp ON gifts(room_id, timestamp DESC)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_guards_room_timestamp ON guards(room_id, timestamp DESC)",
            [],
        )?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_superchats_room_timestamp ON superchats(room_id, timestamp DESC)",
            [],
        )?;

        Ok(())
    }

    const INSERT_DANMU: &'static str = "INSERT INTO danmus (
        room_id, sender_uid, sender_uname, sender_face,
        medal_level, medal_name, medal_anchor_uname, medal_anchor_roomid, medal_guard_level,
        content, is_special, timestamp, medal_json, details_json
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, COALESCE(?12, unixepoch()), ?13, ?14)";

    pub fn insert_danmu(&self, room_id: u64, danmu: &DanmuMessage) -> Result<()> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(Self::INSERT_DANMU)?;
        Self::insert_danmu_row(&mut stmt, room_id, danmu)
    }

    fn insert_danmu_row(
        stmt: &mut rusqlite::Statement<'_>,
        room_id: u64,
        danmu: &DanmuMessage,
    ) -> Result<()> {
        let medal = &danmu.sender.medal_info;
        let details = DanmuDetails {
            metadata: danmu.metadata,
            is_mirror: danmu.is_mirror,
            is_generated: danmu.is_generated,
            emoji_content: danmu.emoji_content.clone(),
            side_index: (danmu.side_index != -1).then_some(danmu.side_index),
            reply_uname: danmu.reply_uname.clone(),
        };
        stmt.execute(params![
            room_id as i64,
            danmu.sender.uid as i64,
            danmu.sender.uname,
            danmu.sender.face,
            medal.medal_level,
            medal.medal_name,
            medal.anchor_uname,
            medal.anchor_roomid as i64,
            medal.guard_level,
            danmu.content,
            danmu.is_special,
            danmu.metadata.sent_at_ms.map(|ms| ms / 1000),
            medal_json(medal)?,
            serde_json::to_string(&details)?,
        ])?;
        Ok(())
    }

    /// Insert multiple danmu messages in a single transaction (batch insert)
    pub fn insert_danmus_batch(&self, room_id: u64, danmus: &[DanmuMessage]) -> Result<()> {
        if danmus.is_empty() {
            return Ok(());
        }

        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare_cached(Self::INSERT_DANMU)?;
            for danmu in danmus {
                Self::insert_danmu_row(&mut stmt, room_id, danmu)?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    const INSERT_GIFT: &'static str = "INSERT INTO gifts (
        id, room_id, sender_uid, sender_uname, sender_face, medal_level, medal_name,
        gift_id, gift_name, gift_price, coin_type, action, num, timestamp, medal_json
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
    ON CONFLICT(id) DO NOTHING";

    /// Returns false for a replay, leaving the original row and local archive state intact.
    pub fn insert_gift(&self, gift: &GiftMessage) -> Result<bool> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(Self::INSERT_GIFT)?;
        Self::insert_gift_row(&mut stmt, gift)
    }

    fn insert_gift_row(stmt: &mut rusqlite::Statement<'_>, gift: &GiftMessage) -> Result<bool> {
        let inserted = stmt.execute(params![
            gift.id,
            gift.room as i64,
            gift.sender.uid as i64,
            gift.sender.uname,
            gift.sender.face,
            gift.sender.medal_info.medal_level as i64,
            gift.sender.medal_info.medal_name,
            gift.gift_info.id as i64,
            gift.gift_info.name,
            gift.gift_info.price as i64,
            gift.gift_info.coin_type,
            gift.action,
            gift.num as i64,
            gift.timestamp,
            medal_json(&gift.sender.medal_info)?,
        ])?;
        Ok(inserted == 1)
    }

    /// Insert multiple gift messages in a single transaction (batch insert)
    pub fn insert_gifts_batch(&self, gifts: &[GiftMessage]) -> Result<()> {
        if gifts.is_empty() {
            return Ok(());
        }

        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare_cached(Self::INSERT_GIFT)?;
            for gift in gifts {
                Self::insert_gift_row(&mut stmt, gift)?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    /// Returns false for a replay, leaving the original row and local archive state intact.
    pub fn insert_guard(&self, guard: &GuardMessage) -> Result<bool> {
        let conn = self.conn.lock();
        let inserted = conn.execute(
            "INSERT INTO guards (
                id, room_id, sender_uid, sender_uname, sender_face,
                num, unit, guard_level, price, timestamp
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO NOTHING",
            params![
                guard.id,
                guard.room as i64,
                guard.sender.uid as i64,
                guard.sender.uname,
                guard.sender.face,
                guard.num as i64,
                guard.unit,
                guard.guard_level as i64,
                guard.price as i64,
                guard.timestamp,
            ],
        )?;
        Ok(inserted == 1)
    }

    /// Returns false for a replay, leaving the original row and local archive state intact.
    pub fn insert_superchat(&self, sc: &SuperChatMessage) -> Result<bool> {
        let conn = self.conn.lock();
        let inserted = conn.execute(
            "INSERT INTO superchats (
                id, room_id, sender_uid, sender_uname, sender_face,
                medal_level, medal_name,
                message, price, start_time, end_time,
                background_color, background_bottom_color, timestamp, medal_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(id) DO NOTHING",
            params![
                sc.id,
                sc.room as i64,
                sc.sender.uid as i64,
                sc.sender.uname,
                sc.sender.face,
                sc.sender.medal_info.medal_level as i64,
                sc.sender.medal_info.medal_name,
                sc.message,
                sc.price as i64,
                sc.start_time,
                sc.end_time,
                sc.background_color,
                sc.background_bottom_color,
                sc.timestamp,
                medal_json(&sc.sender.medal_info)?,
            ],
        )?;
        Ok(inserted == 1)
    }

    /// Get recent gifts for a room
    pub fn get_recent_gifts(&self, room_id: u64, limit: usize) -> Result<Vec<GiftMessage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, room_id, sender_uid, sender_uname, sender_face,
                    medal_level, medal_name,
                    gift_id, gift_name, gift_price, coin_type, action, num, timestamp,
                    COALESCE(archived, 0) as archived, medal_json
             FROM gifts
             WHERE room_id = ?1
             ORDER BY timestamp DESC, id DESC
             LIMIT ?2",
        )?;

        let gifts = stmt
            .query_map(params![room_id as i64, limit as i64], |row| {
                Ok(GiftMessage {
                    id: row.get(0)?,
                    room: row.get::<_, i64>(1)? as u64,
                    sender: read_sender(row)?,
                    gift_info: crate::messages::GiftInfo {
                        id: row.get::<_, i64>(7)? as u64,
                        name: row.get(8)?,
                        price: row.get::<_, i64>(9)? as u64,
                        coin_type: row.get(10)?,
                        img_basic: String::new(),
                        img_dynamic: String::new(),
                        gif: String::new(),
                        webp: String::new(),
                    },
                    action: row.get(11)?,
                    num: row.get::<_, i64>(12)? as u32,
                    timestamp: row.get(13)?,
                    archived: row.get::<_, i64>(14)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // Reverse to get chronological order
        Ok(gifts.into_iter().rev().collect())
    }

    /// Get recent guards for a room
    pub fn get_recent_guards(&self, room_id: u64, limit: usize) -> Result<Vec<GuardMessage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, room_id, sender_uid, sender_uname, sender_face,
                    num, unit, guard_level, price, timestamp,
                    COALESCE(archived, 0) as archived
             FROM guards
             WHERE room_id = ?1
             ORDER BY timestamp DESC, id DESC
             LIMIT ?2",
        )?;

        let guards = stmt
            .query_map(params![room_id as i64, limit as i64], |row| {
                Ok(GuardMessage {
                    id: row.get(0)?,
                    room: row.get::<_, i64>(1)? as u64,
                    sender: Sender {
                        uid: row.get::<_, i64>(2)? as u64,
                        uname: row.get(3)?,
                        face: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        medal_info: MedalInfo::default(),
                    },
                    num: row.get::<_, i64>(5)? as u32,
                    unit: row.get(6)?,
                    guard_level: row.get::<_, i64>(7)? as u8,
                    price: row.get::<_, i64>(8)? as u64,
                    timestamp: row.get(9)?,
                    archived: row.get::<_, i64>(10)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(guards.into_iter().rev().collect())
    }

    /// Get recent superchats for a room
    pub fn get_recent_superchats(&self, room_id: u64, limit: usize) -> Result<Vec<SuperChatMessage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, room_id, sender_uid, sender_uname, sender_face,
                    medal_level, medal_name,
                    message, price, start_time, end_time,
                    background_color, background_bottom_color, timestamp,
                    COALESCE(archived, 0) as archived, medal_json
             FROM superchats
             WHERE room_id = ?1
             ORDER BY timestamp DESC, id DESC
             LIMIT ?2",
        )?;

        let scs = stmt
            .query_map(params![room_id as i64, limit as i64], |row| {
                Ok(SuperChatMessage {
                    id: row.get(0)?,
                    room: row.get::<_, i64>(1)? as u64,
                    sender: read_sender(row)?,
                    message: row.get(7)?,
                    price: row.get::<_, i64>(8)? as u64,
                    start_time: row.get(9)?,
                    end_time: row.get(10)?,
                    background_color: row
                        .get::<_, Option<String>>(11)?
                        .unwrap_or_else(|| SuperChatMessage::DEFAULT_BACKGROUND.into()),
                    background_bottom_color: row
                        .get::<_, Option<String>>(12)?
                        .unwrap_or_else(|| SuperChatMessage::DEFAULT_BOTTOM.into()),
                    timestamp: row.get(13)?,
                    archived: row.get::<_, i64>(14)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(scs.into_iter().rev().collect())
    }

    /// Get recent danmus for a room
    pub fn get_recent_danmus(&self, room_id: u64, limit: usize) -> Result<Vec<DanmuMessage>> {
        self.get_recent_danmus_since(room_id, i64::MIN, limit)
    }

    /// Get all danmus from the last N minutes.
    pub fn get_danmus_since(&self, room_id: u64, minutes: i64) -> Result<Vec<DanmuMessage>> {
        let since = chrono::Utc::now().timestamp() - minutes * 60;
        self.get_recent_danmus_since(room_id, since, usize::MAX)
    }

    /// Return at most `limit` messages at or after `since`, oldest first.
    pub fn get_recent_danmus_since(
        &self,
        room_id: u64,
        since: i64,
        limit: usize,
    ) -> Result<Vec<DanmuMessage>> {
        self.get_danmu_history(room_id, since, limit, i64::MAX)
    }

    /// IDs are AUTOINCREMENT across all rooms, even when history is cleared.
    pub fn danmu_high_water_mark(&self) -> Result<i64> {
        let conn = self.conn.lock();
        Ok(conn.query_row("SELECT COALESCE(MAX(id), 0) FROM danmus", [], |row| {
            row.get(0)
        })?)
    }

    /// Restore the newest `limit` rows through `max_id` inclusive, oldest first.
    pub fn get_danmu_history(
        &self,
        room_id: u64,
        since: i64,
        limit: usize,
        max_id: i64,
    ) -> Result<Vec<DanmuMessage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT sender_uid, sender_uname, sender_face,
                    medal_level, medal_name, medal_anchor_uname, medal_anchor_roomid, medal_guard_level,
                    content, is_special, medal_json, details_json
             FROM danmus
             WHERE room_id = ?1 AND timestamp >= ?2 AND id <= ?3
             ORDER BY timestamp DESC, id DESC
             LIMIT ?4",
        )?;

        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut danmus = stmt
            .query_map(params![room_id as i64, since, max_id, limit], |row| {
                let details: DanmuDetails = read_json(row, "details_json")?.unwrap_or_default();
                Ok(DanmuMessage {
                    sender: read_sender(row)?,
                    content: row.get("content")?,
                    is_special: row
                        .get::<_, Option<bool>>("is_special")?
                        .unwrap_or_default(),
                    metadata: details.metadata,
                    is_mirror: details.is_mirror,
                    is_generated: details.is_generated,
                    emoji_content: details.emoji_content,
                    side_index: details.side_index.unwrap_or(-1),
                    reply_uname: details.reply_uname,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        danmus.reverse();
        Ok(danmus)
    }

    /// Newest first, breaking ties by insertion order as in room history.
    pub fn get_danmus_by_user(
        &self,
        room_id: u64,
        uid: u64,
        limit: usize,
    ) -> Result<Vec<(String, i64)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT content, timestamp
             FROM danmus
             WHERE room_id = ?1 AND sender_uid = ?2
             ORDER BY timestamp DESC, id DESC
             LIMIT ?3",
        )?;

        let danmus = stmt
            .query_map(params![room_id as i64, uid as i64, limit as i64], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(danmus)
    }

    /// Settings clears the entire local history, including archived records.
    pub fn clear_all_history(&self) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM danmus;
             DELETE FROM gifts;
             DELETE FROM guards;
             DELETE FROM superchats;",
        )?;
        tx.commit()?;
        Ok(())
    }

    // A single-record action must match its primary key. Unlike a panel clear,
    // a successful statement affecting no rows means the view is out of sync.
    fn change_record(&self, sql: &str, params: impl rusqlite::Params) -> Result<()> {
        let changed = self.conn.lock().execute(sql, params)?;
        anyhow::ensure!(changed == 1, "History record not found");
        Ok(())
    }

    /// Update archived status for a gift
    pub fn set_gift_archived(&self, id: &str, archived: bool) -> Result<()> {
        self.change_record(
            "UPDATE gifts SET archived = ?1 WHERE id = ?2",
            params![archived as i64, id],
        )
    }

    /// Update archived status for a guard
    pub fn set_guard_archived(&self, id: &str, archived: bool) -> Result<()> {
        self.change_record(
            "UPDATE guards SET archived = ?1 WHERE id = ?2",
            params![archived as i64, id],
        )
    }

    /// Update archived status for a superchat
    pub fn set_superchat_archived(&self, id: &str, archived: bool) -> Result<()> {
        self.change_record(
            "UPDATE superchats SET archived = ?1 WHERE id = ?2",
            params![archived as i64, id],
        )
    }

    /// Delete a gift by ID
    pub fn delete_gift(&self, id: &str) -> Result<()> {
        self.change_record("DELETE FROM gifts WHERE id = ?1", params![id])
    }

    /// Delete a guard by ID
    pub fn delete_guard(&self, id: &str) -> Result<()> {
        self.change_record("DELETE FROM guards WHERE id = ?1", params![id])
    }

    /// Delete a superchat by ID
    pub fn delete_superchat(&self, id: &str) -> Result<()> {
        self.change_record("DELETE FROM superchats WHERE id = ?1", params![id])
    }

    /// The gift panel only clears the current room's gifts and guards.
    pub fn clear_room_gifts(&self, room_id: u64) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM gifts WHERE room_id = ?1", params![room_id as i64])?;
        tx.execute("DELETE FROM guards WHERE room_id = ?1", params![room_id as i64])?;
        tx.commit()?;
        Ok(())
    }

    /// Clear all superchats for a room
    pub fn clear_superchats(&self, room_id: u64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM superchats WHERE room_id = ?1", params![room_id as i64])?;
        Ok(())
    }

    /// Get gift statistics for a room
    pub fn get_gift_stats(&self, room_id: u64) -> Result<GiftStats> {
        let conn = self.conn.lock();

        // Total paid gifts value
        let total_paid: i64 = conn.query_row(
            "SELECT COALESCE(SUM(gift_price * num), 0) FROM gifts WHERE room_id = ?1 AND coin_type = 'gold'",
            params![room_id as i64],
            |row| row.get(0),
        )?;

        // Total guard value
        let total_guard: i64 = conn.query_row(
            "SELECT COALESCE(SUM(price), 0) FROM guards WHERE room_id = ?1",
            params![room_id as i64],
            |row| row.get(0),
        )?;

        // Total superchat value
        let total_sc: i64 = conn.query_row(
            "SELECT COALESCE(SUM(price), 0) FROM superchats WHERE room_id = ?1",
            params![room_id as i64],
            |row| row.get(0),
        )?;

        Ok(GiftStats {
            total_paid_gifts: total_paid as u64,
            total_guards: total_guard as u64,
            total_superchats: total_sc as u64,
        })
    }
}

/// Gift statistics
#[derive(Debug, Clone, Default)]
pub struct GiftStats {
    /// Paid gift total in thousandths of a yuan.
    pub total_paid_gifts: u64,
    /// Guard purchase total in thousandths of a yuan.
    pub total_guards: u64,
    /// SuperChat total in whole yuan.
    pub total_superchats: u64,
}

impl GiftStats {
    /// Get total value in CNY.
    pub fn total_value_cny(&self) -> f64 {
        (self.total_paid_gifts as f64 + self.total_guards as f64) / 1000.0
            + self.total_superchats as f64
    }
}

/// Time-based statistics
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimeBasedStats {
    pub danmu_count: u64,
    /// Number of paid gift and guard events, not the number of items.
    pub gift_count: u64,
    pub gift_value: u64, // in 1/1000 yuan
    pub superchat_count: u64,
    pub superchat_value: u64, // in yuan (no division needed)
}

impl TimeBasedStats {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            danmu_count: row.get(0)?,
            gift_count: row.get(1)?,
            gift_value: row.get(2)?,
            superchat_count: row.get(3)?,
            superchat_value: row.get(4)?,
        })
    }

    /// Get gift value in CNY
    pub fn gift_value_cny(&self) -> f64 {
        self.gift_value as f64 / 1000.0
    }

    /// Get superchat value in CNY (already in yuan)
    pub fn superchat_value_cny(&self) -> f64 {
        self.superchat_value as f64
    }
}

/// A single point in time-series data
#[derive(Debug, Clone, Default)]
pub struct TimeSeriesPoint {
    pub timestamp: i64,
    pub danmu_count: u64,
    pub gift_value: u64,      // in 1/1000 yuan
    pub superchat_value: u64, // in yuan (no division needed)
}

impl TimeSeriesPoint {
    /// Get gift value in CNY
    pub fn gift_value_cny(&self) -> f64 {
        self.gift_value as f64 / 1000.0
    }

    /// Get superchat value in CNY (already in yuan)
    pub fn superchat_value_cny(&self) -> f64 {
        self.superchat_value as f64
    }
}

// NULL marks a different event type, so COUNT(column) includes zero-value events.
// Both summary and chart use the same room, time, payment and quantity rules.
const STATS_SELECT: &str = "
    WITH events(timestamp, danmu, gift, sc) AS (
        SELECT timestamp, 1, NULL, NULL FROM danmus
        WHERE room_id = ?1 AND timestamp BETWEEN ?2 AND ?3
        UNION ALL
        SELECT timestamp, NULL, gift_price * num, NULL FROM gifts
        WHERE room_id = ?1 AND timestamp BETWEEN ?2 AND ?3 AND coin_type = 'gold'
        UNION ALL
        SELECT timestamp, NULL, price, NULL FROM guards
        WHERE room_id = ?1 AND timestamp BETWEEN ?2 AND ?3
        UNION ALL
        SELECT timestamp, NULL, NULL, price FROM superchats
        WHERE room_id = ?1 AND timestamp BETWEEN ?2 AND ?3
    )
    SELECT COUNT(danmu), COUNT(gift), COALESCE(SUM(gift), 0),
           COUNT(sc), COALESCE(SUM(sc), 0)";

impl Database {
    /// Statistics from `since_timestamp` through the current Unix second, inclusive.
    pub fn get_time_based_stats(
        &self,
        room_id: u64,
        since_timestamp: i64,
    ) -> Result<TimeBasedStats> {
        self.get_time_based_stats_range(room_id, since_timestamp, chrono::Utc::now().timestamp())
    }

    /// Chart from `since_timestamp` through the current Unix second, inclusive.
    pub fn get_time_series_stats(
        &self,
        room_id: u64,
        since_timestamp: i64,
        bucket_seconds: i64,
    ) -> Result<Vec<TimeSeriesPoint>> {
        self.get_time_series_stats_range(
            room_id,
            since_timestamp,
            chrono::Utc::now().timestamp(),
            bucket_seconds,
        )
    }

    /// Statistics for the inclusive Unix-second range `[start_timestamp, end_timestamp]`.
    pub fn get_time_based_stats_range(
        &self,
        room_id: u64,
        start_timestamp: i64,
        end_timestamp: i64,
    ) -> Result<TimeBasedStats> {
        Ok(self.conn.lock().query_row(
            &format!("{STATS_SELECT} FROM events"),
            params![room_id as i64, start_timestamp, end_timestamp],
            TimeBasedStats::from_row,
        )?)
    }

    /// Chart for an inclusive range. Use [`Self::get_stats_snapshot`] when also displaying totals.
    pub fn get_time_series_stats_range(
        &self,
        room_id: u64,
        start_timestamp: i64,
        end_timestamp: i64,
        bucket_seconds: i64,
    ) -> Result<Vec<TimeSeriesPoint>> {
        let (_, points) =
            self.get_stats_snapshot(room_id, start_timestamp, end_timestamp, bucket_seconds)?;
        Ok(points)
    }

    /// Read totals and chart together in one SQLite statement. Both endpoints are
    /// inclusive. Buckets start at `start_timestamp` and include empty buckets and
    /// the final partial bucket, even when only the end second falls in it.
    pub fn get_stats_snapshot(
        &self,
        room_id: u64,
        start_timestamp: i64,
        end_timestamp: i64,
        bucket_seconds: i64,
    ) -> Result<(TimeBasedStats, Vec<TimeSeriesPoint>)> {
        anyhow::ensure!(bucket_seconds > 0, "bucket size must be positive");
        let mut totals = TimeBasedStats::default();
        let mut points = Vec::new();
        if end_timestamp < start_timestamp {
            return Ok((totals, points));
        }

        let span = end_timestamp
            .checked_sub(start_timestamp)
            .ok_or_else(|| anyhow::anyhow!("statistics range too large"))?;
        let last_bucket = span / bucket_seconds;
        points.try_reserve_exact(usize::try_from(last_bucket as u64 + 1)?)?;
        for i in 0..=last_bucket {
            points.push(TimeSeriesPoint {
                timestamp: start_timestamp + i * bucket_seconds,
                ..Default::default()
            });
        }

        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "{STATS_SELECT}, (timestamp - ?2) / ?4 AS bucket FROM events GROUP BY bucket"
        ))?;
        let mut rows = stmt.query(params![
            room_id as i64,
            start_timestamp,
            end_timestamp,
            bucket_seconds
        ])?;
        while let Some(row) = rows.next()? {
            let stats = TimeBasedStats::from_row(row)?;
            let point = &mut points[row.get::<_, usize>(5)?];
            point.danmu_count = stats.danmu_count;
            point.gift_value = stats.gift_value;
            point.superchat_value = stats.superchat_value;

            totals.danmu_count += stats.danmu_count;
            totals.gift_count += stats.gift_count;
            totals.gift_value = totals
                .gift_value
                .checked_add(stats.gift_value)
                .ok_or_else(|| anyhow::anyhow!("gift total overflow"))?;
            totals.superchat_count += stats.superchat_count;
            totals.superchat_value = totals
                .superchat_value
                .checked_add(stats.superchat_value)
                .ok_or_else(|| anyhow::anyhow!("superchat total overflow"))?;
        }
        Ok((totals, points))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_database_creation() {
        let db = Database::in_memory().unwrap();
        assert!(db.get_recent_gifts(12345, 10).unwrap().is_empty());
    }

    #[test]
    fn individual_actions_require_a_matching_row() -> Result<()> {
        let db = Database::in_memory()?;
        assert!(db.set_gift_archived("missing", true).is_err());
        assert!(db.set_guard_archived("missing", true).is_err());
        assert!(db.set_superchat_archived("missing", false).is_err());
        assert!(db.delete_gift("missing").is_err());
        assert!(db.delete_guard("missing").is_err());
        assert!(db.delete_superchat("missing").is_err());
        Ok(())
    }

    #[test]
    fn gift_and_guard_replays_preserve_archives_and_totals_after_reopening() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.db");
        let db = Database::new(&path)?;
        let mut gift = serde_json::json!({"data": {
            "uid": 42, "uname": "original", "tid": "123456789", "giftId": 10,
            "giftName": "花", "num": 2, "price": 100, "coin_type": "gold", "timestamp": 123
        }});
        let mut toast = serde_json::json!({"data": {
            "uid": 42, "username": "original", "payflow_id": "123456789", "guard_level": 3,
            "unit": "月", "op_type": 1, "num": 1, "price": 138000, "start_time": 123
        }});
        let first_gift = GiftMessage::from_raw(&gift, 7).unwrap();
        let first_guard = GuardMessage::from_raw(&toast, 7).unwrap();
        assert!(db.insert_gift(&first_gift)?);
        assert!(db.insert_guard(&first_guard)?);
        db.set_gift_archived(&first_gift.id, true)?;
        db.set_guard_archived(&first_guard.id, true)?;
        drop(db);

        let db = Database::new(&path)?;
        gift["data"]["uname"] = "replay".into();
        toast["data"]["username"] = "replay".into();
        let replay = GiftMessage::from_raw(&gift, 7).unwrap();
        assert!(!db.insert_gift(&replay)?);
        assert!(!db.insert_guard(&GuardMessage::from_raw(&toast, 7).unwrap())?);
        db.insert_gifts_batch(&[replay])?;
        let gifts = db.get_recent_gifts(7, 10)?;
        let guards = db.get_recent_guards(7, 10)?;
        assert_eq!(gifts.len(), 1);
        assert_eq!(guards.len(), 1);
        assert_eq!(gifts[0].sender.uname, "original");
        assert_eq!(guards[0].sender.uname, "original");
        assert!(gifts[0].archived && guards[0].archived);
        let stats = db.get_gift_stats(7)?;
        assert_eq!(stats.total_paid_gifts, 200);
        assert_eq!(stats.total_guards, 138000);

        // A related bonus toast and unidentified deliveries must still be admitted.
        toast["data"]["unit"] = "天".into();
        toast["data"]["price"] = 0.into();
        assert!(db.insert_guard(&GuardMessage::from_raw(&toast, 7).unwrap())?);
        gift["data"]["tid"] = serde_json::Value::Null;
        toast["data"]["payflow_id"] = serde_json::Value::Null;
        for _ in 0..2 {
            assert!(db.insert_gift(&GiftMessage::from_raw(&gift, 7).unwrap())?);
            assert!(db.insert_guard(&GuardMessage::from_raw(&toast, 7).unwrap())?);
        }
        assert_eq!(db.get_recent_gifts(7, 10)?.len(), 3);
        assert_eq!(db.get_recent_guards(7, 10)?.len(), 4);
        Ok(())
    }

    #[test]
    fn superchat_replay_preserves_original_and_local_archive() -> Result<()> {
        let db = Database::in_memory()?;
        let mut sc = SuperChatMessage::from_raw(
            &serde_json::json!({"data": {
                "id": 1, "uid": 42, "user_info": {"uname": "小满"},
                "message": "original", "price": 30, "start_time": 1, "end_time": 60
            }}),
            7,
        )
        .unwrap();
        assert!(db.insert_superchat(&sc)?);
        assert!(!db.insert_superchat(&sc)?);
        db.set_superchat_archived(&sc.id, true)?;
        sc.message = "replay".into();
        assert!(!db.insert_superchat(&sc)?);
        let history = db.get_recent_superchats(7, 10)?;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].message, "original");
        assert!(history[0].archived);

        sc.id = "2".into();
        assert!(db.insert_superchat(&sc)?);
        Ok(())
    }

    #[test]
    fn history_clear_is_atomic_and_panel_actions_remain_room_scoped() -> Result<()> {
        let db = Database::in_memory()?;
        db.conn.lock().execute_batch(
            "INSERT INTO danmus (room_id,sender_uid,sender_uname,content,timestamp)
                 VALUES (1,1,'a','hello',1),(2,2,'b','world',2);
             INSERT INTO gifts (id,room_id,sender_uid,sender_uname,gift_id,gift_name,gift_price,coin_type,action,num,timestamp,archived)
                 SELECT id,room_id,sender_uid,sender_uname,1,'flower',100,'gold','send',1,timestamp,1 FROM danmus;
             INSERT INTO guards (id,room_id,sender_uid,sender_uname,num,unit,guard_level,price,timestamp)
                 SELECT id,room_id,sender_uid,sender_uname,1,'month',3,100,timestamp FROM danmus;
             INSERT INTO superchats (id,room_id,sender_uid,sender_uname,message,price,start_time,end_time,timestamp)
                 SELECT id,room_id,sender_uid,sender_uname,content,30,1,2,timestamp FROM danmus;
             CREATE TRIGGER fail_clear BEFORE DELETE ON superchats
                 BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )?;
        let counts = |room: u64| {
            db.conn.lock().query_row(
                "SELECT (SELECT count(*) FROM danmus WHERE room_id=?1),
                        (SELECT count(*) FROM gifts WHERE room_id=?1),
                        (SELECT count(*) FROM guards WHERE room_id=?1),
                        (SELECT count(*) FROM superchats WHERE room_id=?1)",
                [room],
                |r| Ok([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
            )
        };
        assert!(db.clear_all_history().is_err());
        assert_eq!(counts(1)?, [1; 4]);
        assert_eq!(counts(2)?, [1; 4]);
        assert!(db.clear_superchats(1).is_err());
        db.conn.lock().execute_batch(
            "DROP TRIGGER fail_clear;
             CREATE TRIGGER fail_guard_clear BEFORE DELETE ON guards
                 BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )?;
        assert!(db.clear_room_gifts(1).is_err());
        assert_eq!(counts(1)?, [1; 4], "gift deletion must roll back too");
        db.conn.lock().execute_batch("DROP TRIGGER fail_guard_clear")?;
        db.clear_room_gifts(1)?;
        assert_eq!(counts(1)?, [1, 0, 0, 1]);
        db.clear_superchats(1)?;
        assert_eq!(counts(1)?, [1, 0, 0, 0]);
        assert_eq!(counts(2)?, [1; 4]);
        db.clear_all_history()?;
        assert_eq!(counts(1)?, [0; 4]);
        assert_eq!(counts(2)?, [0; 4]);
        Ok(())
    }

    #[test]
    fn snapshot_buckets_match_paid_room_totals_and_cny_units() -> Result<()> {
        let db = Database::in_memory()?;
        db.conn.lock().execute_batch(
            "INSERT INTO danmus (room_id, sender_uid, sender_uname, content, timestamp) VALUES
                 (1,1,'a','before',102), (1,1,'a','start',103), (1,1,'a','last',112),
                 (1,1,'a','next',113), (1,1,'a','end',137), (1,1,'a','after',138),
                 (2,1,'a','other room',112);
             INSERT INTO gifts (id, room_id, sender_uid, sender_uname, gift_id, gift_name,
                                gift_price, coin_type, action, num, timestamp) VALUES
                 ('a',1,1,'a',1,'gift',125,'gold','sent',3,112),
                 ('b',1,1,'a',1,'gift',500,'gold','sent',1,113),
                 ('c',1,1,'a',1,'gift',100,'gold','sent',1,137),
                 ('d',1,1,'a',1,'gift',5000,'silver','sent',2,123),
                 ('e',2,1,'a',1,'gift',5000,'gold','sent',2,123);
             INSERT INTO guards (id, room_id, sender_uid, sender_uname, num, unit, guard_level,
                                 price, timestamp) VALUES ('g',1,1,'a',3,'month',3,198125,113);
             INSERT INTO superchats (id, room_id, sender_uid, sender_uname, message, price,
                                     start_time, end_time, timestamp) VALUES
                 ('s1',1,1,'a','sc',30,113,173,113), ('s2',1,1,'a','sc',50,137,197,137);",
        )?;

        let points = db.get_time_series_stats_range(1, 103, 137, 10)?;
        assert_eq!(
            points
                .iter()
                .map(|p| (p.timestamp, p.danmu_count, p.gift_value, p.superchat_value))
                .collect::<Vec<_>>(),
            [
                (103, 2, 375, 0),
                (113, 1, 198625, 30),
                (123, 0, 0, 0),
                (133, 1, 100, 50)
            ]
        );
        assert_eq!(points[1].gift_value_cny(), 198.625);
        assert_eq!(points[1].superchat_value_cny(), 30.0);

        let totals = db.get_time_based_stats_range(1, 103, 137)?;
        assert_eq!(
            totals,
            TimeBasedStats {
                danmu_count: 4,
                gift_count: 4,
                gift_value: 199100,
                superchat_count: 2,
                superchat_value: 80,
            }
        );
        let gifts = db.get_gift_stats(1)?;
        assert_eq!(gifts.total_paid_gifts, 975);
        assert_eq!(gifts.total_guards, 198125);
        assert_eq!(gifts.total_superchats, 80);
        assert_eq!(gifts.total_value_cny(), 279.1);
        assert_eq!(
            gifts.total_value_cny(),
            totals.gift_value_cny() + totals.superchat_value_cny()
        );

        for width in [1, 7, 10, 17, 35, 60] {
            let (stats, series) = db.get_stats_snapshot(1, 103, 137, width)?;
            assert_eq!(stats, totals);
            assert_eq!(
                series.iter().map(|p| p.danmu_count).sum::<u64>(),
                stats.danmu_count
            );
            assert_eq!(
                series.iter().map(|p| p.gift_value).sum::<u64>(),
                stats.gift_value
            );
            assert_eq!(
                series.iter().map(|p| p.superchat_value).sum::<u64>(),
                stats.superchat_value
            );
        }
        Ok(())
    }

    #[test]
    fn inclusive_endpoint_can_be_a_bucket_on_its_own() -> Result<()> {
        let db = Database::in_memory()?;
        db.conn.lock().execute_batch(
            "INSERT INTO danmus (room_id, sender_uid, sender_uname, content, timestamp) VALUES
                 (1,1,'a','before',119), (1,1,'a','end',120), (1,1,'a','after',121);",
        )?;
        for start in [100, 110, 120] {
            let (stats, points) = db.get_stats_snapshot(1, start, 120, 10)?;
            assert_eq!(stats, db.get_time_based_stats_range(1, start, 120)?);
            assert_eq!(points.len(), ((120 - start) / 10 + 1) as usize);
            let last = points.last().unwrap();
            assert_eq!((last.timestamp, last.danmu_count), (120, 1));
        }
        let (empty, points) = db.get_stats_snapshot(1, i64::MAX, i64::MAX, 10)?;
        assert_eq!(empty, TimeBasedStats::default());
        assert_eq!(points[0].timestamp, i64::MAX);
        assert!(db.get_time_series_stats_range(1, 120, 119, 10)?.is_empty());
        assert!(db.get_time_series_stats_range(1, 100, 120, 0).is_err());
        assert!(db.get_time_series_stats_range(1, 100, 120, -1).is_err());
        Ok(())
    }

    #[test]
    fn invalid_amounts_do_not_silently_drop_buckets() -> Result<()> {
        let db = Database::in_memory()?;
        db.conn.lock().execute_batch(
            "INSERT INTO guards (id, room_id, sender_uid, sender_uname, num, unit,
                                 guard_level, price, timestamp) VALUES
                 ('a',1,1,'a',1,'month',3,198000,10),
                 ('b',1,1,'a',1,'month',3,1.5,20);",
        )?;
        assert!(db.get_time_based_stats_range(1, 10, 20).is_err());
        assert!(db.get_stats_snapshot(1, 10, 20, 10).is_err());
        Ok(())
    }

    #[test]
    fn preset_includes_recent_events_but_not_future_rows() -> Result<()> {
        let db = Database::in_memory()?;
        let now = chrono::Utc::now().timestamp();
        let start = now - 299;
        db.conn.lock().execute(
            "INSERT INTO danmus (room_id, sender_uid, sender_uname, content, timestamp) VALUES
                 (1,1,'a','old',?1-1), (1,1,'a','start',?1), (1,1,'a','now',?2),
                 (1,1,'a','future',?2+3600)",
            params![start, now],
        )?;
        let (stats, points) = db.get_stats_snapshot(1, start, now, 10)?;
        assert_eq!(stats.danmu_count, 2);
        assert_eq!(points.len(), 30);
        assert_eq!(points[0].danmu_count, 1);
        assert_eq!(points[29].danmu_count, 1);
        assert_eq!(db.get_time_based_stats(1, start)?, stats);
        let series = db.get_time_series_stats(1, start, 10)?;
        assert_eq!(series.iter().map(|p| p.danmu_count).sum::<u64>(), 2);
        Ok(())
    }

    #[test]
    fn batch_restores_each_danmu_and_indexes_by_send_time_after_reopening() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.sqlite");
        let db = Database::new(&path)?;
        let mut body = serde_json::json!({"info": [
            [0, 5, 18, 0, 1700000001123_i64, 0, 0, "", 0, 0, 0, "", 0, {}, {},
             {"show_reply": true, "reply_uname": "小林"}],
            "later", [7, "小满"], [10, "粉丝", "主播", 123, 11, "", 0, 22, 33, 44, 1, 1, 9]
        ]});
        let mut later = DanmuMessage::from_raw(&body, None).unwrap();
        later.is_mirror = true;
        later.side_index = 0;
        assert_eq!(later.reply_uname.as_deref(), Some("小林"));
        assert_eq!(later.metadata.color, Some(0));
        body["info"][0][4] = 1_700_000_000.into();
        body["info"][0][15] = serde_json::json!({"extra": "malformed"});
        body["info"][1] = "earlier".into();
        body["info"][3][11] = 0.into();
        let earlier = DanmuMessage::from_raw(&body, None).unwrap();
        assert_eq!(earlier.metadata.sent_at_ms, Some(1_700_000_000_000));
        assert!(earlier.reply_uname.is_none());
        db.insert_danmus_batch(1, &[later.clone(), earlier.clone()])?;
        drop(db);

        let db = Database::new(&path)?;
        let boundary = db.danmu_high_water_mark()?;
        assert_eq!(
            db.get_danmu_history(1, 1_700_000_001, 10, boundary)?,
            [later.clone()]
        );
        assert_eq!(db.get_recent_danmus(1, 10)?, [earlier, later]);
        assert_eq!(
            db.get_danmus_by_user(1, 7, 10)?,
            [
                ("later".into(), 1_700_000_001),
                ("earlier".into(), 1_700_000_000)
            ]
        );
        assert_eq!(
            db.get_time_based_stats_range(1, 1_700_000_000, 1_700_000_000)?
                .danmu_count,
            1
        );
        Ok(())
    }

    #[test]
    fn old_and_damaged_history_falls_back_per_row_without_losing_new_messages() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.sqlite");
        {
            let db = Database::new(&path)?;
            db.conn.lock().execute_batch(
                "ALTER TABLE danmus DROP COLUMN medal_json;
                 ALTER TABLE danmus DROP COLUMN details_json;
                 ALTER TABLE gifts DROP COLUMN medal_json;
                 ALTER TABLE superchats DROP COLUMN medal_json;
                 INSERT INTO danmus (room_id, sender_uid, sender_uname, content, timestamp)
                     VALUES (1, 7, '小满', 'no badge', 1), (1, 7, '小满', 'legacy', 2),
                            (1, 7, '小满', 'damaged', 3);
                 UPDATE danmus SET medal_level=10, medal_name='粉丝', medal_anchor_uname='主播',
                     medal_anchor_roomid=123, medal_guard_level=2 WHERE timestamp > 1;",
            )?;
        }
        let db = Database::new(&path)?;
        db.conn.lock().execute_batch(
            "UPDATE danmus SET medal_json='bad', details_json='{' WHERE timestamp=3;",
        )?;
        let mut new = DanmuMessage::from_raw(
            &serde_json::json!({"info": [[0, 1, 25, 123, 0], "new", [7, "小满"]]}),
            None,
        )
        .unwrap();
        new.is_mirror = true;
        db.insert_danmu(1, &new)?;
        drop(db);

        let db = Database::new(&path)?;
        let rows = db.get_recent_danmus(1, 10)?;
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].sender.medal_info, MedalInfo::default());
        assert_eq!(rows[1].content, "legacy");
        assert_eq!(rows[2].content, "damaged");
        for row in &rows[1..3] {
            let medal = &row.sender.medal_info;
            assert_eq!(medal.medal_name, "粉丝");
            assert_eq!(medal.anchor_uname, "主播");
            assert_eq!((medal.anchor_roomid, medal.guard_level), (123, 2));
            assert!(medal.is_lighted);
            assert_eq!(row.side_index, -1);
            assert!(!row.is_mirror);
        }
        assert_eq!(rows[3], new);
        assert!(new.metadata.sent_at_ms.is_none());
        assert!(db.conn.lock().query_row(
            "SELECT timestamp = created_at FROM danmus WHERE content='new'",
            [],
            |row| row.get::<_, bool>(0),
        )?);
        Ok(())
    }

    #[test]
    fn nullable_record_fields_do_not_prevent_panel_restore() -> Result<()> {
        let db = Database::in_memory()?;
        db.conn.lock().execute_batch(
            "INSERT INTO guards (id, room_id, sender_uid, sender_uname, num, unit,
                                 guard_level, price, timestamp)
             VALUES ('a', 1, 7, 'viewer', 1, '月', 3, 1000, 10);
             INSERT INTO superchats (id, room_id, sender_uid, sender_uname, message,
                                     price, start_time, end_time, timestamp)
             VALUES ('b', 1, 7, 'viewer', 'hi', 30, 10, 70, 10);",
        )?;
        assert!(db.get_recent_guards(1, 10)?[0].sender.face.is_empty());
        let scs = db.get_recent_superchats(1, 10)?;
        assert_eq!(scs[0].background_color, "#EDF5FF");
        assert_eq!(scs[0].background_bottom_color, "#2A60B2");
        Ok(())
    }

    #[test]
    fn gifts_and_superchats_restore_the_same_sender_medal() -> Result<()> {
        let db = Database::in_memory()?;
        let mut body = serde_json::json!({"data": {
            "id": 1, "uid": 7, "uname": "小满", "face": "face",
            "user_info": {"uname": "小满", "face": "face"},
            "giftId": 1, "giftName": "小花", "price": 30, "message": "hi",
            "start_time": 1, "end_time": 60,
            "medal_info": {
                "medal_name": "粉丝", "medal_level": 23, "guard_level": 3,
                "target_id": 9, "anchor_roomid": 123, "anchor_uname": "主播",
                "medal_color": 11, "medal_color_border": 22, "medal_color_start": 33,
                "medal_color_end": 44, "is_lighted": 1
            }
        }});
        let gift = GiftMessage::from_raw(&body, 1).unwrap();
        body["data"]["medal_info"]["medal_color"] = "#00000b".into();
        let sc = SuperChatMessage::from_raw(&body, 1).unwrap();
        assert!(sc.sender.medal_info.is_lighted);
        assert_eq!(sc.sender.medal_info.medal_color, 11);
        assert_eq!(sc.sender.medal_info.medal_color_end, 44);
        assert_eq!(sc.sender.medal_info.anchor_uid, 9);
        assert_eq!(gift.sender, sc.sender);
        db.insert_gifts_batch(std::slice::from_ref(&gift))?;
        db.insert_superchat(&sc)?;
        assert_eq!(db.get_recent_gifts(1, 1)?[0].sender, gift.sender);
        assert_eq!(db.get_recent_superchats(1, 1)?[0].sender, sc.sender);
        Ok(())
    }

    #[test]
    fn restore_keeps_the_latest_rows_inside_the_room_and_time_window() -> Result<()> {
        let db = Database::in_memory()?;
        let empty = db.danmu_high_water_mark()?;
        db.conn.lock().execute_batch(
            "WITH seed(room, label, ts) AS (VALUES
                 (1,'expired',9), (1,'cutoff',10), (1,'a',11),
                 (1,'b',11), (1,'c',11), (2,'other room',12))
             INSERT INTO danmus (room_id, sender_uid, sender_uname, sender_face,
                 medal_level, medal_name, medal_anchor_uname, medal_anchor_roomid,
                 medal_guard_level, content, timestamp)
             SELECT room, 7, 'viewer', '', 0, '', '', 0, 0, label, ts FROM seed;",
        )?;
        let contents = |limit| -> Result<Vec<_>> {
            Ok(db.get_recent_danmus_since(1, 10, limit)?
                .into_iter()
                .map(|row| row.content)
                .collect())
        };
        assert_eq!(contents(10)?, ["cutoff", "a", "b", "c"]);
        assert_eq!(contents(2)?, ["b", "c"]);
        assert_eq!(
            db.get_danmus_by_user(1, 7, 2)?,
            [("c".into(), 11), ("b".into(), 11)]
        );
        assert!(contents(0)?.is_empty());

        assert!(db.get_danmu_history(1, 10, 2, empty)?.is_empty());
        let boundary = db.danmu_high_water_mark()?;
        let live = db.get_recent_danmus(1, 1)?.pop().unwrap();
        db.insert_danmu(1, &live)?;
        let restored = db.get_danmu_history(1, 10, 2, boundary)?;
        assert_eq!(
            restored.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(),
            ["b", "c"]
        );
        assert_eq!(contents(2)?, ["c", "c"]);
        Ok(())
    }

    #[test]
    fn viewer_history_is_indexed_on_reopening_an_existing_database() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.sqlite");
        {
            let db = Database::new(&path)?;
            db.conn.lock().execute_batch(
                "DROP INDEX idx_danmus_room_sender_timestamp;
                 INSERT INTO danmus (room_id, sender_uid, sender_uname, content, timestamp) VALUES
                     (1, 7, 'A', 'first', 10), (1, 7, 'A', 'second', 20),
                     (2, 7, 'A', 'other room', 40), (1, 8, 'B', 'other user', 40),
                     (1, 7, 'A', 'last', 30);",
            )?;
        }
        let db = Database::new(&path)?;
        assert!(db.conn.lock().query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='idx_danmus_room_sender_timestamp')",
            [],
            |row| row.get::<_, bool>(0),
        )?);
        assert_eq!(
            db.get_danmus_by_user(1, 7, 2)?,
            [("last".into(), 30), ("second".into(), 20)]
        );
        assert!(db.get_danmus_by_user(1, 9, 50)?.is_empty());
        Ok(())
    }
}
