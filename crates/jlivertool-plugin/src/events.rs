use jlivertool_core::events::{Event, RoomEvent};
use jlivertool_core::messages::{DanmuMessage, GiftMessage, GuardMessage, InteractMessage, SuperChatMessage};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SerializableDanmu {
    pub uid: u64,
    pub uname: String,
    pub msg: String,
    pub timestamp: i64,
    pub medal_name: Option<String>,
    pub medal_level: Option<u32>,
    pub medal_room_id: Option<u64>,
}

impl From<&DanmuMessage> for SerializableDanmu {
    fn from(msg: &DanmuMessage) -> Self {
        let medal_name = if msg.sender.medal_info.medal_name.is_empty() {
            None
        } else {
            Some(msg.sender.medal_info.medal_name.clone())
        };
        let medal_level = if msg.sender.medal_info.medal_level > 0 {
            Some(msg.sender.medal_info.medal_level as u32)
        } else {
            None
        };
        let medal_room_id = if msg.sender.medal_info.anchor_roomid > 0 {
            Some(msg.sender.medal_info.anchor_roomid)
        } else {
            None
        };

        Self {
            uid: msg.sender.uid,
            uname: msg.sender.uname.clone(),
            msg: msg.content.clone(),
            timestamp: chrono::Utc::now().timestamp(),
            medal_name,
            medal_level,
            medal_room_id,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SerializableGift {
    pub uid: u64,
    pub uname: String,
    pub gift_name: String,
    pub num: u32,
    /// Legacy integer price, including the old conversion for silver.
    pub price: u32,
    pub coin_type: String,
    /// Paid total for all items. Non-gold gifts contribute zero.
    pub price_milli_yuan: u128,
    pub price_cny: f64,
    pub timestamp: i64,
}

impl From<&GiftMessage> for SerializableGift {
    fn from(msg: &GiftMessage) -> Self {
        let price_milli_yuan = msg.paid_milli_yuan().unwrap_or_default();
        Self {
            uid: msg.sender.uid,
            uname: msg.sender.uname.clone(),
            gift_name: msg.gift_info.name.clone(),
            num: msg.num,
            price: (msg.total_coins() / 1000) as u32,
            coin_type: msg.gift_info.coin_type.clone(),
            price_milli_yuan,
            price_cny: price_milli_yuan as f64 / 1000.0,
            timestamp: msg.timestamp,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SerializableGuard {
    pub uid: u64,
    pub uname: String,
    pub guard_level: u32,
    pub num: u32,
    /// Legacy whole-yuan price.
    pub price: u32,
    pub coin_type: &'static str,
    /// Guard price is already the purchase total, not a monthly rate.
    pub price_milli_yuan: u64,
    pub price_cny: f64,
    pub timestamp: i64,
}

impl From<&GuardMessage> for SerializableGuard {
    fn from(msg: &GuardMessage) -> Self {
        Self {
            uid: msg.sender.uid,
            uname: msg.sender.uname.clone(),
            guard_level: msg.guard_level as u32,
            num: msg.num,
            price: (msg.price / 1000) as u32,
            coin_type: "gold",
            price_milli_yuan: msg.price,
            price_cny: msg.price as f64 / 1000.0,
            timestamp: msg.timestamp,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SerializableSuperChat {
    pub uid: u64,
    pub uname: String,
    pub message: String,
    pub price: u32,
    pub timestamp: i64,
}

impl From<&SuperChatMessage> for SerializableSuperChat {
    fn from(msg: &SuperChatMessage) -> Self {
        Self {
            uid: msg.sender.uid,
            uname: msg.sender.uname.clone(),
            message: msg.message.clone(),
            price: msg.price as u32,
            timestamp: msg.timestamp,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SerializableInteract {
    pub uid: u64,
    pub uname: String,
    pub msg_type: u32,
    pub timestamp: i64,
}

impl From<&InteractMessage> for SerializableInteract {
    fn from(msg: &InteractMessage) -> Self {
        Self {
            uid: msg.sender.uid,
            uname: msg.sender.uname.clone(),
            msg_type: msg.action as u32,
            timestamp: chrono::Utc::now().timestamp(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum PluginEvent {
    NewDanmu(SerializableDanmu),
    NewGift(SerializableGift),
    NewGuard(SerializableGuard),
    NewSuperChat(SerializableSuperChat),
    NewInteract(SerializableInteract),
    UpdateRoom {
        room_id: u64,
        title: String,
        live_status: u8,
    },
    UpdateOnline {
        count: u64,
    },
    LiveStart,
    LiveEnd,
}

impl PluginEvent {
    pub fn channel(&self) -> &'static str {
        match self {
            PluginEvent::NewDanmu(_) => "new_danmu",
            PluginEvent::NewGift(_) => "new_gift",
            PluginEvent::NewGuard(_) => "new_guard",
            PluginEvent::NewSuperChat(_) => "new_superchat",
            PluginEvent::NewInteract(_) => "new_interact",
            PluginEvent::UpdateRoom { .. } => "update_room",
            PluginEvent::UpdateOnline { .. } => "update_online",
            PluginEvent::LiveStart => "live_start",
            PluginEvent::LiveEnd => "live_end",
        }
    }

    /// Convert a core Event to a PluginEvent if applicable
    pub fn from_core_event(event: &Event) -> Option<Self> {
        let Event::Room { event, .. } = event else { return None };
        match event {
            RoomEvent::NewDanmu(msg) => Some(PluginEvent::NewDanmu(msg.into())),
            RoomEvent::NewGift(msg) => Some(PluginEvent::NewGift(msg.into())),
            RoomEvent::NewGuard(msg) => Some(PluginEvent::NewGuard(msg.into())),
            RoomEvent::NewSuperChat(msg) => Some(PluginEvent::NewSuperChat(msg.into())),
            RoomEvent::NewInteract(msg) => Some(PluginEvent::NewInteract(msg.into())),
            RoomEvent::UpdateRoom { room_id, title, live_status, .. }
            | RoomEvent::RoomMetadata { room_id, title, live_status, .. } => Some(PluginEvent::UpdateRoom {
                room_id: room_id.real_id(),
                title: title.clone(),
                live_status: *live_status,
            }),
            RoomEvent::UpdateOnline { count } => Some(PluginEvent::UpdateOnline { count: *count }),
            RoomEvent::LiveStart => Some(PluginEvent::LiveStart),
            RoomEvent::LiveEnd => Some(PluginEvent::LiveEnd),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn metadata_readbacks_keep_the_update_room_wire_contract() {
        let event = RoomEvent::RoomMetadata {
            room_id: jlivertool_core::types::RoomId::new(7, 111, 42),
            login: 3,
            title: "updated".into(),
            live_status: 1,
            area_id: 99,
        }.in_session(5);
        let update = PluginEvent::from_core_event(&event).unwrap();
        assert_eq!(update.channel(), "update_room");
        assert_eq!(serde_json::to_value(update).unwrap()["data"], json!({
            "room_id": 111, "title": "updated", "live_status": 1
        }));
    }

    #[test]
    fn gift_wire_prices_preserve_legacy_integers_and_distinguish_free_gifts() {
        let mut gift = GiftMessage::from_raw(
            &json!({"data": {
                "uid": 7, "uname": "viewer", "giftId": 1, "giftName": "gift",
                "price": 125, "num": 3, "coin_type": "gold"
            }}),
            1,
        )
        .unwrap();
        let event = serde_json::to_value(PluginEvent::NewGift((&gift).into())).unwrap();
        assert_eq!(event["type"], "NewGift");
        let data = &event["data"];
        assert_eq!(data["price"].as_u64(), Some(0));
        assert_eq!(data["coin_type"], "gold");
        assert_eq!(data["price_milli_yuan"].as_u64(), Some(375));
        assert_eq!(data["price_cny"], 0.375);

        gift.gift_info.price = 2_000_000_125;
        let event = serde_json::to_value(PluginEvent::NewGift((&gift).into())).unwrap();
        let data = &event["data"];
        assert_eq!(data["price"].as_u64(), Some(6_000_000));
        assert_eq!(data["price_milli_yuan"].as_u64(), Some(6_000_000_375));
        assert_eq!(data["price_cny"], 6_000_000.375);

        gift.gift_info.coin_type = "silver".into();
        gift.gift_info.price = 1500;
        let event = serde_json::to_value(PluginEvent::NewGift((&gift).into())).unwrap();
        let data = &event["data"];
        assert_eq!(data["price"].as_u64(), Some(4));
        assert_eq!(data["coin_type"], "silver");
        assert_eq!(data["price_milli_yuan"].as_u64(), Some(0));
        assert_eq!(data["price_cny"], 0.0);
    }

    #[test]
    fn guard_wire_price_is_the_purchase_total_even_for_multiple_months() {
        let guard = GuardMessage::from_raw(
            &json!({"data": {
                "uid": 7, "username": "viewer", "guard_level": 3, "price": 198125, "num": 3
            }}),
            1,
        )
        .unwrap();
        let event = serde_json::to_value(PluginEvent::NewGuard((&guard).into())).unwrap();
        assert_eq!(event["type"], "NewGuard");
        let data = &event["data"];
        assert_eq!(data["num"], 3);
        assert_eq!(data["price"].as_u64(), Some(198));
        assert_eq!(data["coin_type"], "gold");
        assert_eq!(data["price_milli_yuan"].as_u64(), Some(198125));
        assert_eq!(data["price_cny"], 198.125);
    }
}
