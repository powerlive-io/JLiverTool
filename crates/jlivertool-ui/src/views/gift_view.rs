//! Gift window view

mod layout;
#[cfg(test)]
mod tests;

use crate::app::UiCommand;
use crate::views::main_view::{DisplayMessage, GiftRecord};
use crate::views::online_gift_view::OnlineGiftView;
use crate::views::window_wrapper::WindowFrameContent;
use gpui::*;
use jlivertool_core::database::Database;
use jlivertool_core::events::ClearScope;
use jlivertool_core::messages::{GiftMessage, GuardMessage};
use layout::AmountInputs;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

const MAX_GIFT_COUNT: usize = 500;

#[derive(Debug, Clone)]
pub enum GiftEntry {
    Gift(GiftMessage),
    Guard(GuardMessage),
}

impl GiftEntry {
    fn history_key(&self) -> (i64, &str) {
        (self.timestamp(), self.id())
    }

    fn display_key(&self) -> (bool, (i64, &str)) {
        (!self.archived(), self.history_key())
    }

    fn timestamp(&self) -> i64 {
        match self {
            GiftEntry::Gift(g) => g.timestamp,
            GiftEntry::Guard(g) => g.timestamp,
        }
    }

    fn id(&self) -> &str {
        match self {
            GiftEntry::Gift(g) => &g.id,
            GiftEntry::Guard(g) => &g.id,
        }
    }

    fn sender_name(&self) -> &str {
        match self {
            GiftEntry::Gift(g) => &g.sender.uname,
            GiftEntry::Guard(g) => &g.sender.uname,
        }
    }

    fn archived(&self) -> bool {
        match self {
            GiftEntry::Gift(g) => g.archived,
            GiftEntry::Guard(g) => g.archived,
        }
    }

    fn set_archived(&mut self, archived: bool) {
        match self {
            GiftEntry::Gift(g) => g.archived = archived,
            GiftEntry::Guard(g) => g.archived = archived,
        }
    }

    fn record(&self) -> GiftRecord<'_> {
        match self {
            Self::Gift(g) => GiftRecord::Gift(g),
            Self::Guard(g) => GiftRecord::Guard(g),
        }
    }

    fn value_cny(&self) -> f64 {
        self.record().total_milli_yuan() as f64 / 1000.0
    }
}

// A virtual list keeps its snapshot until the frame finishes. Unchanged
// records can be shared even when a filter or a new gift changes the list.
type GiftRows = Rc<[Rc<GiftEntry>]>;

pub struct GiftView {
    online_query: Option<Entity<OnlineGiftView>>,
    online_window: Option<AnyWindowHandle>,
    online_always_on_top: bool,
    online_account: Option<(u64, String)>,
    gift_list: VecDeque<Rc<GiftEntry>>,
    only_guards: bool,   // Whether to show only guard entries
    show_archived: bool, // Whether to show archived entries
    min_value: f64,      // Minimum value filter in CNY
    max_value: f64,      // Maximum value filter in CNY (0 = no limit)
    filters_expanded: bool,
    amount_inputs: Option<AmountInputs>,
    scroll_handle: UniformListScrollHandle,
    opacity: f32,
    database: Option<Arc<Database>>,
    room_id: Option<u64>,
    pub(crate) clear: Option<super::PanelClear>,
    failed_action: Option<&'static str>,
    filtered_cache: Option<GiftRows>,
}

impl GiftView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            online_query: None,
            online_window: None,
            online_always_on_top: false,
            online_account: None,
            gift_list: VecDeque::with_capacity(MAX_GIFT_COUNT),
            only_guards: false,
            show_archived: false,
            min_value: 0.0,
            max_value: 0.0,
            filters_expanded: false,
            amount_inputs: None,
            scroll_handle: UniformListScrollHandle::new(),
            opacity: 1.0,
            database: None,
            room_id: None,
            clear: None,
            failed_action: None,
            filtered_cache: None,
        }
    }

    pub fn set_query_command_sender(
        &mut self,
        sender: std::sync::mpsc::Sender<UiCommand>,
        cx: &mut Context<Self>,
    ) {
        self.online_query = Some(cx.new(|_| OnlineGiftView::new(sender)));
    }

    pub fn set_online_account(&mut self, account: Option<(u64, String)>, cx: &mut Context<Self>) {
        self.online_account = account.clone();
        if let Some(query) = &self.online_query {
            query.update(cx, |view, cx| view.set_account(account, cx));
        }
        cx.notify();
    }

    pub fn set_online_query_always_on_top(&mut self, always_on_top: bool, cx: &mut Context<Self>) {
        self.online_always_on_top = always_on_top;
        if let Some(handle) = self.online_window {
            if cx
                .update_window(handle, |_, window, _| {
                    crate::platform::set_window_always_on_top(window, always_on_top);
                })
                .is_err()
            {
                self.online_window = None;
            }
        }
    }

    pub fn receive_online_gift_types(
        &mut self,
        request_id: u64,
        account_uid: u64,
        result: Result<Vec<jlivertool_core::bilibili::api::GiftStreamCategory>, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(query) = &self.online_query {
            query.update(cx, |view, cx| {
                view.receive_types(request_id, account_uid, result, cx)
            });
        }
    }

    pub fn receive_online_gifts(
        &mut self,
        request_id: u64,
        account_uid: u64,
        result: Result<Vec<jlivertool_core::bilibili::api::GiftStreamRecord>, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(query) = &self.online_query {
            query.update(cx, |view, cx| {
                view.receive(request_id, account_uid, result, cx)
            });
        }
    }

    fn open_online_query(&mut self, cx: &mut Context<Self>) {
        if self.online_account.is_none() {
            return;
        }
        let always_on_top = self.online_always_on_top;
        if let Some(handle) = self.online_window {
            if cx
                .update_window(handle, |_, window, _| {
                    crate::platform::set_window_always_on_top(window, always_on_top);
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.online_window = None;
        }
        let Some(query) = self.online_query.clone() else {
            return;
        };
        let bounds = Bounds::centered(None, size(px(900.0), px(640.0)), cx);
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("在线记录查询".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(760.0), px(480.0))),
                ..Default::default()
            },
            |window, cx| {
                if always_on_top {
                    crate::platform::set_window_always_on_top(window, true);
                }
                let frame = cx.new(|_| crate::views::WindowFrame::new(query, "在线记录查询"));
                cx.new(|cx| gpui::component::Root::new(frame, window, cx))
            },
        ) {
            Ok(handle) => self.online_window = Some(handle.into()),
            Err(error) => tracing::error!("Failed to open online gift query window: {error}"),
        }
    }

    /// Invalidate the filtered cache (call when list or filters change)
    fn invalidate_cache(&mut self) {
        self.filtered_cache = None;
    }

    pub fn add_gift(&mut self, gift: GiftMessage, cx: &mut Context<Self>) {
        self.add_entry(GiftEntry::Gift(gift), cx);
    }

    pub fn add_guard(&mut self, guard: GuardMessage, cx: &mut Context<Self>) {
        self.add_entry(GiftEntry::Guard(guard), cx);
    }

    fn add_entry(&mut self, entry: GiftEntry, cx: &mut Context<Self>) {
        if self.gift_list.iter().any(|e| e.id() == entry.id()) {
            return;
        }

        let should_auto_scroll = self.is_at_bottom();
        // Archived rows are displayed first, not necessarily the oldest.
        if self.gift_list.len() == MAX_GIFT_COUNT {
            let (index, oldest) = self
                .gift_list
                .iter()
                .enumerate()
                .min_by_key(|(_, row)| row.history_key())
                .unwrap();
            if entry.history_key() < oldest.history_key() {
                return;
            }
            self.gift_list.remove(index);
        }
        self.insert_in_display_order(Rc::new(entry));

        if should_auto_scroll {
            let last_index = self.gift_list.len().saturating_sub(1);
            self.scroll_handle
                .scroll_to_item(last_index, ScrollStrategy::Bottom);
        }

        cx.notify();
    }

    fn insert_in_display_order(&mut self, entry: Rc<GiftEntry>) {
        let key = entry.display_key();
        let index = self
            .gift_list
            .partition_point(|row| row.display_key() < key);
        self.gift_list.insert(index, entry);
        self.invalidate_cache();
    }

    /// Filter gift list based on current filters (with caching)
    fn filtered_gift_list(&mut self) -> GiftRows {
        if let Some(cached) = &self.filtered_cache {
            return Rc::clone(cached);
        }

        let rows: GiftRows = self.visible_entries().cloned().collect();
        self.filtered_cache = Some(Rc::clone(&rows));
        rows
    }

    fn visible_entries(&self) -> impl Iterator<Item = &Rc<GiftEntry>> {
        self.gift_list.iter().filter(|entry| {
            if !self.show_archived && entry.archived() {
                return false;
            }
            if self.only_guards && !matches!(entry.as_ref(), GiftEntry::Guard(_)) {
                return false;
            }
            let value = entry.value_cny();
            value >= self.min_value && (self.max_value <= 0.0 || value <= self.max_value)
        })
    }

    pub(crate) fn mobile_records(&self) -> Vec<DisplayMessage> {
        self.visible_entries()
            .map(|entry| match entry.as_ref() {
                GiftEntry::Gift(g) => DisplayMessage::Gift(g.clone()),
                GiftEntry::Guard(g) => DisplayMessage::Guard(g.clone()),
            })
            .collect()
    }

    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        if self.database.is_none() && self.clear.is_none() {
            self.reset_history(cx);
        } else if !self.clear.as_mut().is_some_and(|c| c.request(ClearScope::RoomGifts)) {
            self.clear_failed(cx);
        }
    }

    pub(crate) fn clear_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(clear) = &mut self.clear {
            clear.pending = false;
        }
        self.failed_action = Some("清空");
        cx.notify();
    }

    pub(crate) fn reset_history(&mut self, cx: &mut Context<Self>) {
        if let Some(clear) = &mut self.clear {
            clear.pending = false;
        }
        self.failed_action = None;
        self.gift_list.clear();
        self.invalidate_cache();
        cx.notify();
    }

    /// Load historical gifts and guards from database
    pub fn load_from_database(&mut self, db: &Arc<Database>, room_id: u64, cx: &mut Context<Self>) {
        self.database = Some(db.clone());
        self.room_id = Some(room_id);
        self.failed_action = None;
        self.gift_list.clear();

        // Either table can supply the entire history window.
        if let Ok(gifts) = db.get_recent_gifts(room_id, MAX_GIFT_COUNT) {
            for gift in gifts {
                self.gift_list.push_back(Rc::new(GiftEntry::Gift(gift)));
            }
        }

        if let Ok(guards) = db.get_recent_guards(room_id, MAX_GIFT_COUNT) {
            for guard in guards {
                self.gift_list.push_back(Rc::new(GiftEntry::Guard(guard)));
            }
        }

        // Match the queries' tie-breaker. Stable sorting keeps gifts first on exact ties.
        self.gift_list
            .make_contiguous()
            .sort_by(|a, b| a.history_key().cmp(&b.history_key()));
        let excess = self.gift_list.len().saturating_sub(MAX_GIFT_COUNT);
        self.gift_list.drain(..excess);

        // Archive state affects display order, not which records are restored.
        self.gift_list
            .make_contiguous()
            .sort_by(|a, b| a.display_key().cmp(&b.display_key()));

        self.invalidate_cache();

        // Scroll to bottom
        if !self.gift_list.is_empty() {
            let last_index = self.gift_list.len().saturating_sub(1);
            self.scroll_handle
                .scroll_to_item(last_index, ScrollStrategy::Bottom);
        }

        cx.notify();
    }

    pub fn set_opacity(&mut self, opacity: f32, cx: &mut Context<Self>) {
        self.opacity = opacity;
        cx.notify();
    }

    /// Toggle archived status for an entry by ID
    pub fn toggle_archived(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.gift_list.iter().position(|entry| entry.id() == id) else {
            return;
        };
        let entry = &self.gift_list[index];
        let archived = !entry.archived();
        if let Some(db) = &self.database {
            let result = match entry.as_ref() {
                GiftEntry::Gift(_) => db.set_gift_archived(id, archived),
                GiftEntry::Guard(_) => db.set_guard_archived(id, archived),
            };
            if let Err(error) = result {
                tracing::warn!("Failed to update gift archive state: {error}");
                self.failed_action = Some(if archived { "归档" } else { "恢复" });
                cx.notify();
                return;
            }
        }
        self.failed_action = None;
        let mut entry = self.gift_list.remove(index).unwrap();
        Rc::make_mut(&mut entry).set_archived(archived);
        self.insert_in_display_order(entry);
        cx.notify();
    }

    /// Delete an entry by ID
    pub fn delete_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.gift_list.iter().position(|entry| entry.id() == id) else {
            return;
        };
        if let Some(db) = &self.database {
            let result = match self.gift_list[index].as_ref() {
                GiftEntry::Gift(_) => db.delete_gift(id),
                GiftEntry::Guard(_) => db.delete_guard(id),
            };
            if let Err(error) = result {
                tracing::warn!("Failed to delete gift record: {error}");
                self.failed_action = Some("删除");
                cx.notify();
                return;
            }
        }
        self.failed_action = None;
        self.gift_list.remove(index);
        self.invalidate_cache();
        cx.notify();
    }

    fn is_at_bottom(&self) -> bool {
        if self.gift_list.len() <= 1 {
            return true;
        }

        let scroll_state = self.scroll_handle.0.borrow();
        let base_handle = &scroll_state.base_handle;
        let offset = base_handle.offset();
        let max_offset = base_handle.max_offset();
        let threshold = px(50.0);
        offset.y <= -max_offset.y + threshold
    }
}

impl WindowFrameContent for GiftView {
    fn window_opacity(&self) -> f32 {
        self.opacity
    }
}
