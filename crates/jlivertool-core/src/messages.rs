//! Message types for danmaku, gifts, superchat, etc.

use crate::protobuf::{decode_message, PbMessage};
use crate::types::{EmojiContent, MedalInfo, MergeUserInfo, Sender};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::LazyLock;
use tracing::warn;

/// Dynamic emoji map: maps emoji text to WebP URL for animated emojis
static DYNAMIC_EMOJI_MAP: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    // 轴伊Joi收藏集动态表情包
    map.insert("[轴伊Joi收藏集动态表情包_跑了]", "https://i0.hdslb.com/bfs/garb/3c6551d38c726273798e1cc1e488a3d0633bad5e.webp");
    map.insert("[轴伊Joi收藏集动态表情包_鞠躬]", "https://i0.hdslb.com/bfs/garb/13fc84be85e70ccd8b12acc8e96e49203e96b1a9.webp");
    map.insert("[轴伊Joi收藏集动态表情包_摇你]", "https://i0.hdslb.com/bfs/garb/ec27426348fafa3286412d04e8ea851a7a84ce6e.webp");
    map.insert("[轴伊Joi收藏集动态表情包_愤怒]", "https://i0.hdslb.com/bfs/garb/5fbc1bda6a6d73b83e51cba2119ea65d0dc74689.webp");
    map.insert("[轴伊Joi收藏集动态表情包_猴]", "https://i0.hdslb.com/bfs/garb/4c7be23a801094ea00452a2da5ce3184336df331.webp");
    map.insert("[轴伊Joi收藏集动态表情包_NO]", "https://i0.hdslb.com/bfs/garb/5d124a80db426608c48c76b27d790c711d39b7b7.webp");
    map.insert("[轴伊Joi收藏集动态表情包_贴贴]", "https://i0.hdslb.com/bfs/garb/b02b9ebd543b2ee63573daffa191e8a76b7bb384.webp");
    map.insert("[轴伊Joi收藏集动态表情包_kksk]", "https://i0.hdslb.com/bfs/garb/518c5b00cdb1329ae8e26d50c52369394d7a2394.webp");
    map.insert("[轴伊Joi收藏集动态表情包_这辈子完了]", "https://i0.hdslb.com/bfs/garb/85464aa487412c66ab24543a86218fa82fff7f23.webp");
    map.insert("[轴伊Joi收藏集动态表情包_呆]", "https://i0.hdslb.com/bfs/garb/09a0bd1deaa02a4255dc886642123dfe2606ddb8.webp");
    map.insert("[轴伊Joi收藏集动态表情包_唔唔]", "https://i0.hdslb.com/bfs/garb/c82df0783d3cba6af8cebaa43c1f36b1ef3cc0f4.webp");
    map.insert("[轴伊Joi收藏集动态表情包_啊这]", "https://i0.hdslb.com/bfs/garb/03e899fb3c823cf337b50100718247f25955ee4b.webp");
    map.insert("[轴伊Joi收藏集动态表情包_失落]", "https://i0.hdslb.com/bfs/garb/dc085a527f49bedf897d08de2bb07fa7c779641b.webp");
    map.insert("[轴伊Joi收藏集动态表情包_神气]", "https://i0.hdslb.com/bfs/garb/8ed028a87af6c2ef79cdd654f3076d7f7f836514.webp");
    map.insert("[轴伊Joi收藏集动态表情包_怎么这样]", "https://i0.hdslb.com/bfs/garb/7e239e9ee33a8e168df4bba58cd9a18c40d9af45.webp");
    map.insert("[轴伊Joi收藏集动态表情包_尼嘻嘻]", "https://i0.hdslb.com/bfs/garb/278ebc1d82a220a127aa60a10b461dbbc71040c6.webp");
    map.insert("[轴伊Joi收藏集动态表情包_惊]", "https://i0.hdslb.com/bfs/garb/82f222eebba1160d81244d578dda1c4724276056.webp");
    map.insert("[轴伊Joi收藏集动态表情包_害怕]", "https://i0.hdslb.com/bfs/garb/4c00a15ab814a8855e3b7106cdc43c1f0a8fa640.webp");
    map.insert("[轴伊Joi收藏集动态表情包_睡觉]", "https://i0.hdslb.com/bfs/garb/dbec05c6adfd3c56c4fa484b00e4095b4d17cec7.webp");
    map.insert("[轴伊Joi收藏集动态表情包_爆]", "https://i0.hdslb.com/bfs/garb/b7e50a289001583cd06eb1149304149ba5ccc78b.webp");
    map
});

/// Optional source fields, absent on older messages and local previews.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DanmuMetadata {
    pub sent_at_ms: Option<i64>,
    pub mode: Option<u32>,
    pub font_size: Option<u32>,
    pub color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_uid: Option<u64>,
}

/// Danmaku message
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanmuMessage {
    pub sender: Sender,
    pub content: String,
    #[serde(default)]
    pub metadata: DanmuMetadata,
    #[serde(default)]
    pub is_generated: bool,
    #[serde(default)]
    pub is_special: bool,
    #[serde(default)]
    pub is_mirror: bool,
    pub emoji_content: Option<EmojiContent>,
    #[serde(default = "default_side_index")]
    pub side_index: i32,
    pub reply_uname: Option<String>,
}

fn default_side_index() -> i32 {
    -1
}

// The header normally uses milliseconds, while info[9].ts uses seconds.
// Reject placeholders and other units rather than indexing rows at the epoch.
fn send_time_ms(value: &Value) -> Option<i64> {
    match value.as_i64()? {
        seconds @ 1_000_000_000..=9_999_999_999 => Some(seconds * 1000),
        millis @ 1_000_000_000_000..=9_999_999_999_999 => Some(millis),
        _ => None,
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DanmuReply {
    show_reply: bool,
    reply_uname: Option<String>,
    // An absent or non-numeric ID must not discard the display name.
    reply_mid: Value,
}

impl DanmuReply {
    fn parse(extra: &Value) -> Self {
        // Some versions expose the fields directly; others encode them in
        // `extra`. Deserialize only the reply, not the rest of the wire data.
        let reply = match (&extra["show_reply"], &extra["extra"]) {
            (Value::Null, Value::String(json)) => serde_json::from_str(json),
            (Value::Null, nested @ Value::Object(_)) => Self::deserialize(nested),
            (Value::Null, _) => return Self::default(),
            _ => Self::deserialize(extra),
        }
        .unwrap_or_default();
        if reply.show_reply {
            reply
        } else {
            Self::default()
        }
    }
}

impl DanmuMessage {
    /// Parse a danmaku message from raw WebSocket body
    pub fn from_raw(body: &Value, user_info: Option<&MergeUserInfo>) -> Option<Self> {
        let info = body.get("info")?.as_array()?;
        let header = info.first()?;
        let extra = &header[15];
        let reply = DanmuReply::parse(extra);
        let number = |i: usize| header[i].as_u64().and_then(|v| u32::try_from(v).ok());
        let metadata = DanmuMetadata {
            sent_at_ms: send_time_ms(&header[4])
                .or_else(|| send_time_ms(&body["send_time"]))
                .or_else(|| send_time_ms(&info.get(9)?["ts"])),
            mode: number(1),
            font_size: number(2),
            color: number(3),
            reply_uid: reply.reply_mid.as_u64().filter(|&uid| uid != 0),
        };

        // Get side index from merge user info
        let side_index = user_info.map(|u| u.index as i32).unwrap_or(-1);

        // Basic sender info: info[2] = [uid, uname, ...]
        let mut sender = Sender {
            face: extra["user"]["base"]["face"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            ..Default::default()
        };
        if let Some(user_info_arr) = info.get(2).and_then(|v| v.as_array()) {
            sender.uid = user_info_arr.first()?.as_u64()?;
            sender.uname = user_info_arr.get(1)?.as_str()?.to_string();
        }

        // info[3] may be empty or omit trailing fields on older packets.
        if let Some(medal) = info.get(3) {
            sender.medal_info = MedalInfo {
                medal_level: medal[0].as_u64().unwrap_or_default() as u8,
                medal_name: medal[1].as_str().unwrap_or_default().to_owned(),
                anchor_uname: medal[2].as_str().unwrap_or_default().to_owned(),
                anchor_roomid: medal[3].as_u64().unwrap_or_default(),
                medal_color: medal_color(&medal[4]),
                medal_color_border: medal_color(&medal[7]),
                medal_color_start: medal_color(&medal[8]),
                medal_color_end: medal_color(&medal[9]),
                guard_level: medal[10].as_u64().unwrap_or_default() as u8,
                is_lighted: medal[11] == 1 || medal[11] == true,
                anchor_uid: medal[12].as_u64().unwrap_or_default(),
            };
        }

        // Content: info[1]
        let content = info
            .get(1)?
            .as_str()?
            .trim()
            .replace(['\r', '\n'], "")
            .to_string();

        // Emoji content: info[0][12] == 1 means emoji, info[0][13] is content
        let emoji_content = if header[12].as_i64() == Some(1) {
            match &header[13] {
                Value::String(json) => serde_json::from_str(json),
                value => EmojiContent::deserialize(value),
            }
            .ok()
            .map(|mut emoji| {
                let emoji_key = emoji.emoticon_unique.trim_start_matches("upower_");
                if let Some(webp_url) = DYNAMIC_EMOJI_MAP.get(emoji_key) {
                    emoji.url = webp_url.to_string();
                }
                emoji
            })
        } else {
            None
        };

        // Generated message: info[0][9] > 0
        let is_generated = header[9].as_i64().is_some_and(|v| v > 0);

        // Special user: info[2][2] > 0
        let is_special = info
            .get(2)
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.get(2))
            .and_then(|v| v.as_i64())
            .map(|v| v > 0)
            .unwrap_or(false);

        Some(Self {
            sender,
            content,
            metadata,
            is_generated,
            is_special,
            is_mirror: false,
            emoji_content,
            side_index,
            reply_uname: reply.reply_uname.filter(|s| !s.is_empty()),
        })
    }
}

// SC can send "#RRGGBB" where other message types send an integer.
fn medal_color(value: &Value) -> u32 {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| u32::from_str_radix(value.as_str()?.strip_prefix('#')?, 16).ok())
        .unwrap_or_default()
}

/// SEND_GIFT and SUPER_CHAT_MESSAGE use the same medal object. Decode fields
/// independently: a missing or malformed optional color shouldn't hide the badge.
fn message_medal(medal: &Value) -> MedalInfo {
    MedalInfo {
        anchor_uid: medal["target_id"].as_u64().unwrap_or_default(),
        anchor_roomid: medal["anchor_roomid"].as_u64().unwrap_or_default(),
        anchor_uname: medal["anchor_uname"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        guard_level: medal["guard_level"].as_u64().unwrap_or_default() as u8,
        medal_color: medal_color(&medal["medal_color"]),
        medal_color_border: medal_color(&medal["medal_color_border"]),
        medal_color_start: medal_color(&medal["medal_color_start"]),
        medal_color_end: medal_color(&medal["medal_color_end"]),
        medal_level: medal["medal_level"].as_u64().unwrap_or_default() as u8,
        medal_name: medal["medal_name"].as_str().unwrap_or_default().to_owned(),
        is_lighted: medal["is_lighted"] == 1 || medal["is_lighted"] == true,
    }
}

/// Gift information
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GiftInfo {
    pub id: u64,
    pub name: String,
    pub price: u64,
    pub coin_type: String,
    pub img_basic: String,
    pub img_dynamic: String,
    pub gif: String,
    pub webp: String,
}

/// Gift message
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GiftMessage {
    pub id: String,
    pub room: u64,
    pub gift_info: GiftInfo,
    pub sender: Sender,
    pub action: String,
    pub num: u32,
    pub timestamp: i64,
    #[serde(default)]
    pub archived: bool,
}

// These IDs also reach the UI and plugins. Only persist/expose the digest, never
// the transaction ID. Versioned tuples give unambiguous, stable field boundaries.
fn replay_id(key: impl Serialize) -> Option<String> {
    let bytes = serde_json::to_vec(&key).ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}

fn random_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Common wire fields of SEND_GIFT and a single SEND_GIFT_V2 gift_list item.
/// Apply display defaults only after deciding whether the event is identifiable.
struct GiftItem<'a> {
    tid: Option<&'a str>,
    price: Option<u64>,
    discount_price: Option<u64>,
    total_coin: Option<u64>,
    coin_type: Option<&'a str>,
    action: Option<&'a str>,
    num: Option<u64>,
    timestamp: Option<i64>,
}

impl GiftItem<'_> {
    fn replay_id(&self, room: u64, uid: u64, gift_id: u64) -> Option<String> {
        let tid = self.tid?;
        if room == 0
            || uid == 0
            || gift_id == 0
            || !tid.bytes().all(|b| b.is_ascii_digit())
            || tid.bytes().all(|b| b == b'0')
        {
            return None;
        }
        replay_id((
            "gift-v1",
            room,
            uid,
            tid,
            gift_id,
            self.price?,
            self.discount_price,
            self.total_coin,
            self.coin_type.filter(|s| !s.trim().is_empty())?,
            self.action,
            self.num.filter(|n| (1..=u32::MAX as u64).contains(n))?,
            self.timestamp.filter(|t| *t > 0)?,
        ))
    }

    fn into_message(self, room: u64, sender: Sender, gift_id: u64, name: &str) -> GiftMessage {
        GiftMessage {
            id: self
                .replay_id(room, sender.uid, gift_id)
                .unwrap_or_else(random_id),
            room,
            gift_info: GiftInfo {
                id: gift_id,
                name: name.to_string(),
                price: self.price.unwrap_or(0),
                coin_type: self.coin_type.unwrap_or("gold").to_string(),
                img_basic: String::new(),
                img_dynamic: String::new(),
                gif: String::new(),
                webp: String::new(),
            },
            sender,
            action: self.action.unwrap_or("投喂").to_string(),
            num: self.num.unwrap_or(1) as u32,
            timestamp: self
                .timestamp
                .unwrap_or_else(|| chrono::Utc::now().timestamp()),
            archived: false,
        }
    }
}

impl GiftMessage {
    pub fn total_coins(&self) -> u128 {
        u128::from(self.gift_info.price) * u128::from(self.num)
    }

    /// Only gold gifts contribute to paid totals, matching the history queries.
    pub fn paid_milli_yuan(&self) -> Option<u128> {
        (self.gift_info.coin_type == "gold").then(|| self.total_coins())
    }

    /// Parse a gift message from raw WebSocket body
    pub fn from_raw(body: &Value, room_id: u64) -> Option<Self> {
        let Some(data) = body.get("data") else {
            warn!("SEND_GIFT parse failed: missing `data` field");
            return None;
        };

        let Some(uid) = data.get("uid").and_then(|v| v.as_u64()) else {
            warn!("SEND_GIFT parse failed: invalid/missing `uid`");
            return None;
        };
        let Some(uname) = data.get("uname").and_then(|v| v.as_str()) else {
            warn!("SEND_GIFT parse failed: invalid/missing `uname`");
            return None;
        };

        let sender = Sender {
            uid,
            uname: uname.to_string(),
            face: data
                .get("face")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            medal_info: message_medal(&data["medal_info"]),
        };

        let Some(gift_id) = data.get("giftId").and_then(|v| v.as_u64()) else {
            warn!("SEND_GIFT parse failed: invalid/missing `giftId`");
            return None;
        };

        let Some(gift_name) = data.get("giftName").and_then(|v| v.as_str()) else {
            warn!("SEND_GIFT parse failed: invalid/missing `giftName`");
            return None;
        };

        let item = GiftItem {
            tid: data.get("tid").and_then(Value::as_str),
            price: data.get("price").and_then(Value::as_u64),
            discount_price: data.get("discount_price").and_then(Value::as_u64),
            total_coin: data.get("total_coin").and_then(Value::as_u64),
            coin_type: data.get("coin_type").and_then(Value::as_str),
            action: data.get("action").and_then(Value::as_str),
            num: data.get("num").and_then(Value::as_u64),
            timestamp: data.get("timestamp").and_then(Value::as_i64),
        };
        Some(item.into_message(room_id, sender, gift_id, gift_name))
    }

    /// Parse SEND_GIFT_V2 (base64 protobuf in `data.pb`).
    ///
    /// Schema based on community reverse of `bilibili.live.gift.v1.SendGiftBroadcast`
    /// (see sjh8130/bili_danmaku `SEND_GIFT_V2.proto`).
    ///
    /// One WS packet may contain multiple gift items (`gift_list`); this returns one
    /// `GiftMessage` per item.
    pub fn from_raw_v2(body: &Value, room_id: u64) -> Vec<Self> {
        let Some(data) = body.get("data") else {
            warn!("SEND_GIFT_V2 parse failed: missing `data`");
            return Vec::new();
        };

        // Observed as `data.pb`; some docs mention `data.data.pb`.
        let pb_b64 = data
            .get("pb")
            .and_then(|v| v.as_str())
            .or_else(|| data.pointer("/data/pb").and_then(|v| v.as_str()));

        let Some(pb_b64) = pb_b64 else {
            warn!("SEND_GIFT_V2 parse failed: missing `pb`");
            return Vec::new();
        };

        let pb_bytes = match BASE64.decode(pb_b64) {
            Ok(b) => b,
            Err(e) => {
                warn!("SEND_GIFT_V2 base64 decode failed: {}", e);
                return Vec::new();
            }
        };

        let root = match decode_message(&pb_bytes) {
            Ok(m) => m,
            Err(e) => {
                warn!("SEND_GIFT_V2 protobuf decode failed: {}", e);
                return Vec::new();
            }
        };

        Self::from_pb_root(&root, room_id)
    }

    fn from_pb_root(root: &PbMessage, room_id: u64) -> Vec<Self> {
        let Some(uid) = root.get_u64(1) else {
            warn!("SEND_GIFT_V2 missing uid (field 1)");
            return Vec::new();
        };
        let Some(uname) = root.get_str(2).map(str::to_string) else {
            warn!("SEND_GIFT_V2 missing uname (field 2)");
            return Vec::new();
        };
        let face = root.get_str(3).unwrap_or("").to_string();

        let mut sender = Sender {
            uid,
            uname,
            face,
            ..Default::default()
        };

        // MedalInfo (field 8)
        if let Some(medal) = root.get_message(8) {
            sender.medal_info = MedalInfo {
                anchor_uid: medal.get_u64(1).unwrap_or(0),
                medal_level: medal.get_u64(5).unwrap_or(0) as u8,
                medal_name: medal.get_str(6).unwrap_or("").to_string(),
                anchor_uname: medal.get_str(3).unwrap_or("").to_string(),
                anchor_roomid: medal.get_u64(4).unwrap_or(0),
                medal_color: medal.get_u64(7).unwrap_or(0) as u32,
                medal_color_start: medal.get_u64(8).unwrap_or(0) as u32,
                medal_color_end: medal.get_u64(9).unwrap_or(0) as u32,
                medal_color_border: medal.get_u64(10).unwrap_or(0) as u32,
                is_lighted: medal.get_u64(11) == Some(1),
                guard_level: medal.get_u64(12).unwrap_or(0) as u8,
            };
        }

        // GiftItem list (field 10, repeated)
        let gift_items = root.get_messages(10);
        if gift_items.is_empty() {
            warn!("SEND_GIFT_V2 missing gift_list (field 10)");
            return Vec::new();
        }

        // A tid shared by siblings may identify a purchase rather than an item.
        // Keep *all* such items, even when their other fields are identical.
        let mut tid_counts = HashMap::new();
        for item in &gift_items {
            for tid in item.get_all(9).iter().filter_map(|value| value.as_str()) {
                *tid_counts.entry(tid).or_insert(0usize) += 1;
            }
        }
        gift_items
            .iter()
            .filter_map(|item| {
                let tid = item
                    .get_str(9)
                    .filter(|tid| item.get_all(9).len() == 1 && tid_counts.get(tid) == Some(&1));
                Self::from_pb_gift_item(item, room_id, &sender, tid)
            })
            .collect()
    }

    fn from_pb_gift_item(
        item: &PbMessage,
        room_id: u64,
        sender: &Sender,
        tid: Option<&str>,
    ) -> Option<Self> {
        let gift_id = item.get_u64(1).or_else(|| {
            warn!("SEND_GIFT_V2 gift item missing gift_id (field 1)");
            None
        })?;
        let gift_name = item.get_str(2).or_else(|| {
            warn!("SEND_GIFT_V2 gift item missing gift_name (field 2)");
            None
        })?;

        let mut gift = GiftItem {
            tid,
            num: item.get_u64(3),
            price: item.get_u64(5),
            discount_price: item.get_u64(6),
            total_coin: item.get_u64(7),
            coin_type: item.get_str(8),
            timestamp: item.get_i64(10),
            action: item.get_str(18),
        }
        .into_message(room_id, sender.clone(), gift_id, gift_name);
        if let Some(snap) = item.get_message(35) {
            gift.gift_info.img_basic = snap.get_str(1).unwrap_or("").to_string();
            gift.gift_info.webp = snap.get_str(2).unwrap_or("").to_string();
            gift.gift_info.gif = snap.get_str(5).unwrap_or("").to_string();
        }
        Some(gift)
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;
    use serde_json::json;

    // Captured SEND_GIFT_V2 pb (Xinrea / 人气票)
    const SAMPLE_PB: &str = "CMqAHRIGWGlucmVhGkpodHRwczovL2kxLmhkc2xiLmNvbS9iZnMvZmFjZS80NDMxMmNmNWExODQwNWE5NzUyNzQyZjRlODdmYThlNmFiODE1YzAyLmpwZyIHIzAwRDFGMSgDQicIy5WyHSgqMgbovbToiq84i8L9B0CLwv0HSISh/wdQ/9GfA1gBYANSjAUIxIkCEgnkurrmsJTnpagYASABKGQwZDhkQgRnb2xkShM0Nzk3MDQ2ODc4OTcxNjYzMzYwULuu/tIGWAFiOWJhdGNoOmdpZnQ6Y29tYm9faWQ6NDc1MjEwOjYxNjM5MzcxOjMzOTg4OjE3ODQ2NDk1MzEuODExOWgKcGR4BYUBAACAP4gBAZIBBuaKleWWgsABhoSoDuoBGAoR6L205LyKSm9pX0NoYW5uZWwQy5WyHYoC6QEIy5WyHRLhAQoR6L205LyKSm9pX0NoYW5uZWwSSmh0dHBzOi8vaTAuaGRzbGIuY29tL2Jmcy9mYWNlLzZjOGIzMTMwYWE5YmVkMGU0NjI1YWEwOWEzY2U1M2Q4NWVhMTJmM2UuanBnMl8KEei9tOS8ikpvaV9DaGFubmVsEkpodHRwczovL2kwLmhkc2xiLmNvbS9iZnMvZmFjZS82YzhiMzEzMGFhOWJlZDBlNDYyNWFhMDlhM2NlNTNkODVlYTEyZjNlLmpwZzofCAcSG2JpbGliaWxpIOebtOaSremrmOiDveS4u+aSrZICAJoC5QEKSmh0dHBzOi8vczEuaGRzbGIuY29tL2Jmcy9saXZlLzcxNjRjOTU1ZWMwZWQ3NTM3NDkxZDE4OWI4MjFjYzY4ZjFiZWEyMGQucG5nEktodHRwczovL2kwLmhkc2xiLmNvbS9iZnMvbGl2ZS81YTIwMTIwOTRiYjg3NWEwNGVhN2QwMzZlZGRlM2U5YzAwMTI3ZWMyLndlYnAqSmh0dHBzOi8vaTAuaGRzbGIuY29tL2Jmcy9saXZlL2E5ZjVkMWY5MDM1ODJjZmYxOGY5NDAxNGY1MWFmYWYwMTJmMGUyZjkuZ2lmqgIAWAFqAggpeu8CCMqAHRK3AQoGWGlucmVhEkpodHRwczovL2kxLmhkc2xiLmNvbS9iZnMvZmFjZS80NDMxMmNmNWExODQwNWE5NzUyNzQyZjRlODdmYThlNmFiODE1YzAyLmpwZzJUCgZYaW5yZWESSmh0dHBzOi8vaTEuaGRzbGIuY29tL2Jmcy9mYWNlLzQ0MzEyY2Y1YTE4NDA1YTk3NTI3NDJmNGU4N2ZhOGU2YWI4MTVjMDIuanBnOgsg////////////ARquAQoG6L206IqvECoYi8L9ByCEof8HKP/RnwMwi8L9B0gBUMuVsh1YA2Dm+yNqSmh0dHBzOi8vaTAuaGRzbGIuY29tL2Jmcy9saXZlLzQ4MzYwYzhmM2I3ZGU4MDMxZTg2ZmYxZWY0YTJkZmMwZWMyYTYxYzIucG5negkjQTc3M0YxOTmCAQkjQTc3M0YxOTmKAQcjRDQ3QUZGkgEHI0ZGRkZGRpoBCSNBNzczRjFFNg==";

    #[test]
    fn parse_send_gift_v2_sample() {
        let body = json!({
            "cmd": "SEND_GIFT_V2",
            "data": { "dmscore": 1190, "pb": SAMPLE_PB }
        });
        let gifts = GiftMessage::from_raw_v2(&body, 12345);
        assert_eq!(gifts.len(), 1);
        let g = &gifts[0];
        assert_eq!(g.room, 12345);
        assert_eq!(g.sender.uid, 475210);
        assert_eq!(g.sender.uname, "Xinrea");
        assert_eq!(g.gift_info.id, 33988);
        assert_eq!(g.gift_info.name, "人气票");
        assert_eq!(g.gift_info.price, 100);
        assert_eq!(g.gift_info.coin_type, "gold");
        assert_eq!(g.num, 1);
        assert_eq!(g.action, "投喂");
        assert_eq!(g.timestamp, 1784649531);
        assert_eq!(g.sender.medal_info.medal_name, "轴芯");
        assert_eq!(g.sender.medal_info.medal_level, 42);
        assert_eq!(g.sender.medal_info.anchor_uid, 61639371);
        assert!(g.sender.medal_info.is_lighted);
        assert_eq!(g.sender.medal_info.medal_color_start, 16736523);
        assert_eq!(g.sender.medal_info.medal_color_end, 16765060);
        assert_eq!(g.sender.medal_info.medal_color_border, 6809855);
        assert!(
            !g.gift_info.img_basic.is_empty() || !g.gift_info.webp.is_empty(),
            "expected gift image urls from snapshot"
        );
        assert_eq!(GiftMessage::from_raw_v2(&body, 12345)[0].id, g.id);
        let json_gift = GiftMessage::from_raw(&gift_body(), 12345).unwrap();
        assert_eq!(json_gift.id, g.id);
        assert_eq!(
            g.id,
            "674474ec16d4924c0ec13e3eb19fae3688cdaa078d9d92c5a9bf976cb05e1fb8"
        );
        assert!(!serde_json::to_string(g)
            .unwrap()
            .contains("4797046878971663360"));
    }

    fn gift_body() -> Value {
        json!({"data": {
            "tid": "4797046878971663360", "uid": 475210, "uname": "viewer",
            "giftId": 33988, "giftName": "人气票", "price": 100, "num": 1,
            "coin_type": "gold", "action": "投喂", "timestamp": 1784649531,
            "discount_price": 100, "total_coin": 100
        }})
    }

    #[test]
    fn gift_replay_requires_the_same_item() {
        let parse = |body: &Value, room| GiftMessage::from_raw(body, room).unwrap().id;
        let body = gift_body();
        let id = parse(&body, 1);
        assert_eq!(id, parse(&body, 1));
        assert_ne!(id, parse(&body, 2));
        for (field, value) in [
            ("tid", json!("4797046878971663361")),
            ("uid", json!(42)),
            ("giftId", json!(7)),
            ("price", json!(200)),
            ("discount_price", json!(75)),
            ("total_coin", json!(50)),
            ("num", json!(2)),
            ("coin_type", json!("silver")),
            ("action", json!("赠送")),
            ("timestamp", json!(1784649532)),
        ] {
            let mut changed = body.clone();
            changed["data"][field] = value;
            assert_ne!(id, parse(&changed, 1), "{field}");
        }
    }

    #[test]
    fn v2_bypasses_shared_tids_but_still_identifies_unique_siblings() {
        // Root uid + uname, then repeated field 10. Each item has gift id,
        // name, num, price, coin type, timestamp and optionally field 9 (tid).
        let mut pb = b"\x08\x01\x12\x01A".to_vec();
        for tid in ["123", "123", "456", "000", ""] {
            let mut item = b"\x08\x01\x12\x01G\x18\x01\x28\x01\x42\x04gold\x50\x01".to_vec();
            if !tid.is_empty() {
                item.extend([0x4a, tid.len() as u8]);
                item.extend(tid.as_bytes());
            }
            pb.extend([0x52, item.len() as u8]);
            pb.extend(item);
        }
        let body = json!({"data": {"pb": BASE64.encode(pb)}});
        let first = GiftMessage::from_raw_v2(&body, 1);
        let replay = GiftMessage::from_raw_v2(&body, 1);
        assert_eq!(first.len(), 5);
        assert_ne!(first[0].id, first[1].id);
        for i in 0..5 {
            assert_eq!(first[i].id == replay[i].id, i == 2);
        }
    }

    fn guard_body() -> Value {
        json!({"data": {
            "payflow_id": "1234567890123456789012345", "uid": 123, "username": "viewer",
            "guard_level": 3, "num": 1, "unit": "月", "price": 138000, "op_type": 3,
            "start_time": 1623612866, "end_time": 1623612866
        }})
    }

    #[test]
    fn guard_replay_distinguishes_toasts_for_the_same_payment() {
        let parse = |body: &Value, room| GuardMessage::from_raw(body, room).unwrap();
        let body = guard_body();
        let guard = parse(&body, 1);
        assert_eq!(guard.id, parse(&body, 1).id);
        assert_ne!(guard.id, parse(&body, 2).id);
        assert!(!serde_json::to_string(&guard)
            .unwrap()
            .contains("1234567890123456789012345"));
        for (field, value) in [
            ("payflow_id", json!("1234567890123456789012346")),
            ("uid", json!(42)),
            ("guard_level", json!(2)),
            ("price", json!(0)),
            ("num", json!(2)),
            ("unit", json!("天")),
            ("op_type", json!(1)),
            ("start_time", json!(1623612867)),
            ("end_time", json!(1623612867)),
        ] {
            let mut changed = body.clone();
            changed["data"][field] = value;
            assert_ne!(guard.id, parse(&changed, 1).id, "{field}");
        }
    }

    #[test]
    fn missing_placeholder_or_incomplete_identity_keeps_random_ids() {
        let gift = |body: &Value| GiftMessage::from_raw(body, 1).unwrap().id;
        let guard = |body: &Value| GuardMessage::from_raw(body, 1).unwrap().id;
        for value in [
            json!(""),
            json!(" "),
            json!("000"),
            json!("-1"),
            json!("null"),
            json!(123),
        ] {
            let mut g = gift_body();
            g["data"]["tid"] = value.clone();
            let mut t = guard_body();
            t["data"]["payflow_id"] = value;
            assert_ne!(gift(&g), gift(&g));
            assert_ne!(guard(&t), guard(&t));
        }
        for field in ["tid", "timestamp", "num", "price", "coin_type"] {
            let mut body = gift_body();
            body["data"].as_object_mut().unwrap().remove(field);
            body["data"]["batch_combo_id"] = json!("combo-123");
            assert_ne!(gift(&body), gift(&body), "{field}");
        }
        for field in [
            "payflow_id",
            "start_time",
            "num",
            "price",
            "unit",
            "op_type",
        ] {
            let mut body = guard_body();
            body["data"].as_object_mut().unwrap().remove(field);
            assert_ne!(guard(&body), guard(&body), "{field}");
        }
    }
}

/// Guard (舰长/提督/总督) message
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardMessage {
    pub id: String,
    pub room: u64,
    pub sender: Sender,
    pub num: u32,
    pub unit: String,
    pub guard_level: u8,
    pub price: u64,
    pub timestamp: i64,
    #[serde(default)]
    pub archived: bool,
}

impl GuardMessage {
    // A payment can yield multiple toasts (e.g. a purchase and bonus days).
    // Compare the actual toast fields, not the local reception timestamp.
    fn replay_id(data: &Value, room: u64, uid: u64) -> Option<String> {
        let payment = data.get("payflow_id")?.as_str()?;
        if room == 0
            || uid == 0
            || !payment.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !payment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || !payment.bytes().any(|b| matches!(b, b'1'..=b'9'))
        {
            return None;
        }
        let start = data.get("start_time").and_then(Value::as_u64);
        let timestamp = data.get("timestamp").and_then(Value::as_u64);
        if start.or(timestamp)? == 0 {
            return None;
        }
        replay_id((
            "guard-v1",
            room,
            uid,
            payment,
            data.get("guard_level")?
                .as_u64()
                .filter(|n| (1..=3).contains(n))?,
            data.get("price")?.as_u64()?,
            data.get("num")?
                .as_u64()
                .filter(|n| (1..=u32::MAX as u64).contains(n))?,
            data.get("unit")?
                .as_str()
                .filter(|s| !s.trim().is_empty())?,
            data.get("op_type")?.as_u64()?,
            start,
            data.get("end_time").and_then(Value::as_u64),
            timestamp,
        ))
    }

    /// Parse a guard message from raw WebSocket body (USER_TOAST_MSG)
    pub fn from_raw(body: &Value, room_id: u64) -> Option<Self> {
        let data = body.get("data")?;

        let sender = Sender {
            uid: data.get("uid")?.as_u64()?,
            uname: data.get("username")?.as_str()?.to_string(),
            face: data
                .get("face")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            ..Default::default()
        };

        let guard_level = data.get("guard_level")?.as_u64()? as u8;
        let num = data.get("num").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
        let unit = data
            .get("unit")
            .and_then(|v| v.as_str())
            .unwrap_or("月")
            .to_string();
        let price = data.get("price").and_then(|v| v.as_u64()).unwrap_or(0);
        let timestamp = chrono::Utc::now().timestamp();

        Some(Self {
            id: Self::replay_id(data, room_id, sender.uid).unwrap_or_else(random_id),
            room: room_id,
            sender,
            num,
            unit,
            guard_level,
            price,
            timestamp,
            archived: false,
        })
    }
}

/// SuperChat message
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuperChatMessage {
    pub id: String,
    pub room: u64,
    pub sender: Sender,
    pub message: String,
    pub price: u64,
    pub timestamp: i64,
    pub start_time: i64,
    pub end_time: i64,
    pub background_color: String,
    pub background_bottom_color: String,
    #[serde(default)]
    pub archived: bool,
}

impl SuperChatMessage {
    pub(crate) const DEFAULT_BACKGROUND: &'static str = "#EDF5FF";
    pub(crate) const DEFAULT_BOTTOM: &'static str = "#2A60B2";

    /// Parse a superchat message from raw WebSocket body
    pub fn from_raw(body: &Value, room_id: u64) -> Option<Self> {
        let data = body.get("data")?;

        let user_info = data.get("user_info")?;
        let sender = Sender {
            uid: data.get("uid")?.as_u64()?,
            uname: user_info.get("uname")?.as_str()?.to_string(),
            face: user_info["face"].as_str().unwrap_or_default().to_owned(),
            medal_info: message_medal(&data["medal_info"]),
        };

        let message = data.get("message")?.as_str()?.to_string();
        let price = data.get("price")?.as_u64()?;
        let start_time = data.get("start_time")?.as_i64()?;
        let end_time = data.get("end_time")?.as_i64()?;

        let background_color = data
            .get("background_color")
            .and_then(|v| v.as_str())
            .unwrap_or(Self::DEFAULT_BACKGROUND)
            .to_string();
        let background_bottom_color = data
            .get("background_bottom_color")
            .and_then(|v| v.as_str())
            .unwrap_or(Self::DEFAULT_BOTTOM)
            .to_string();

        Some(Self {
            id: data.get("id")?.as_u64()?.to_string(),
            room: room_id,
            sender,
            message,
            price,
            timestamp: start_time,
            start_time,
            end_time,
            background_color,
            background_bottom_color,
            archived: false,
        })
    }
}

/// Interact (enter/follow) message
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractMessage {
    pub sender: Sender,
    pub action: i32,
}

impl InteractMessage {
    /// Parse an interact message from raw WebSocket body
    pub fn from_raw(body: &Value) -> Option<Self> {
        let data = body.get("data")?;

        let mut sender = Sender {
            uid: data.get("uid")?.as_u64()?,
            uname: data.get("uname")?.as_str()?.to_string(),
            ..Default::default()
        };

        // Parse medal info
        if let Some(medal) = data.get("fans_medal") {
            sender.medal_info = MedalInfo {
                medal_level: medal
                    .get("medal_level")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u8,
                medal_name: medal
                    .get("medal_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                anchor_roomid: medal
                    .get("anchor_roomid")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                guard_level: medal
                    .get("guard_level")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u8,
                ..Default::default()
            };
        }

        let action = data.get("msg_type")?.as_i64()? as i32;

        Some(Self { sender, action })
    }
}

/// Entry effect message (guard/level entry)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryEffectMessage {
    pub sender: Sender,
    pub privilege_type: u8,
}

impl EntryEffectMessage {
    /// Parse an entry effect message from raw WebSocket body
    pub fn from_raw(body: &Value) -> Option<Self> {
        let data = body.get("data")?;

        let mut sender = Sender {
            uid: data.get("uid")?.as_u64()?,
            ..Default::default()
        };

        // Extract uname from copy_writing (format: "<%{uname}%> ...")
        let copy_writing = data.get("copy_writing")?.as_str()?;
        if let Some(start) = copy_writing.find("<%") {
            if let Some(end) = copy_writing.find("%>") {
                sender.uname = copy_writing[start + 2..end].to_string();
            }
        }

        // Check if this is a guard entry by looking for guard titles in copy_writing
        let is_guard_entry = copy_writing.contains("舰长")
            || copy_writing.contains("提督")
            || copy_writing.contains("总督");

        // Get privilege_type from data, but set to 0 if not a guard entry
        let mut privilege_type = data.get("privilege_type").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
        if !is_guard_entry {
            privilege_type = 0;
        }

        Some(Self {
            sender,
            privilege_type,
        })
    }
}

/// Room change message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomChangeMessage {
    pub title: String,
    /// Some ROOM_CHANGE packets only carry area names.
    #[serde(default)]
    pub area_id: Option<u64>,
    pub area_name: String,
    pub parent_area_name: String,
}

impl RoomChangeMessage {
    pub fn from_raw(body: &Value) -> Option<Self> {
        let data = body.get("data")?;

        Some(Self {
            area_id: data
                .get("area_id")
                .and_then(|id| id.as_u64().or_else(|| id.as_str()?.parse().ok())),
            title: data
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            area_name: data
                .get("area_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            parent_area_name: data
                .get("parent_area_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        })
    }
}

#[test]
fn room_change_area_is_independent_of_title() {
    use serde_json::json;
    for (data, expected) in [
        (json!({"area_id": 42}), Some(42)),
        (json!({"area_id": "42", "title": null}), Some(42)),
        (json!({"area_id": -1}), None),
        (json!({"area_name": "音乐"}), None),
    ] {
        let change = RoomChangeMessage::from_raw(&json!({"data": data})).unwrap();
        assert_eq!(change.area_id, expected);
        assert!(change.title.is_empty());
    }
}

/// Online rank count message
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlineRankCountMessage {
    pub count: u64,
}

impl OnlineRankCountMessage {
    pub fn from_raw(body: &Value) -> Option<Self> {
        let data = body.get("data")?;
        let count = data.get("count")?.as_u64()?;
        Some(Self { count })
    }
}

/// Warning message from Bilibili (live stream warning)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarningMessage {
    pub msg: String,
}

impl WarningMessage {
    pub fn from_raw(body: &Value) -> Option<Self> {
        let msg = body
            .get("msg")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        Some(Self { msg })
    }
}

/// Cut off message from Bilibili (live stream cut off)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CutOffMessage {
    pub msg: String,
}

impl CutOffMessage {
    pub fn from_raw(body: &Value) -> Option<Self> {
        let msg = body
            .get("msg")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        Some(Self { msg })
    }
}
