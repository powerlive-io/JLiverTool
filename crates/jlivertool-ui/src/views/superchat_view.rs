//! Superchat window view

use crate::theme::Colors;
use crate::views::main_view::{superchat_card, DisplayMessage};
use crate::views::window_wrapper::WindowFrameContent;
use gpui::component::h_flex;
use gpui::component::input::{InputEvent, InputState};
use gpui::component::menu::PopupMenuItem;
use gpui::component::v_flex;
use gpui::prelude::FluentBuilder;
use gpui::*;
use jlivertool_core::database::Database;
use jlivertool_core::events::ClearScope;
use jlivertool_core::messages::SuperChatMessage;
use std::collections::VecDeque;
use std::sync::Arc;

const MAX_SC_COUNT: usize = 500;

fn history_key(sc: &SuperChatMessage) -> (i64, &str) {
    (sc.timestamp, &sc.id)
}

pub struct SuperChatView {
    sc_list: VecDeque<SuperChatMessage>,
    scroll_handle: ScrollHandle,
    opacity: f32,
    database: Option<Arc<Database>>,
    clear: Option<super::PanelClear>,
    failed_action: Option<&'static str>,
    show_clear_confirm: bool,
    show_archived: bool,
    search_query: String,
    search_input: Option<(WindowId, Entity<InputState>, Subscription)>,
}

impl SuperChatView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            sc_list: VecDeque::with_capacity(MAX_SC_COUNT),
            scroll_handle: ScrollHandle::new(),
            opacity: 1.0,
            database: None,
            clear: None,
            failed_action: None,
            show_clear_confirm: false,
            show_archived: false,
            search_query: String::new(),
            search_input: None,
        }
    }

    pub fn add_superchat(&mut self, sc: SuperChatMessage, cx: &mut Context<Self>) {
        // Room history can include a live insert before its queued event arrives.
        if self.sc_list.iter().any(|record| record.id == sc.id) {
            return;
        }
        let should_auto_scroll = self.is_at_bottom();

        // Match get_recent_superchats: archive status affects display, not retention.
        if self.sc_list.len() == MAX_SC_COUNT {
            let (index, oldest) = self
                .sc_list
                .iter()
                .enumerate()
                .min_by_key(|(_, row)| history_key(row))
                .unwrap();
            if history_key(&sc) <= history_key(oldest) {
                return;
            }
            self.sc_list.remove(index);
        }
        self.insert_in_display_order(sc);

        if should_auto_scroll {
            self.scroll_handle.scroll_to_bottom();
        }

        cx.notify();
    }

    fn insert_in_display_order(&mut self, sc: SuperChatMessage) {
        let key = (!sc.archived, history_key(&sc));
        let index = self
            .sc_list
            .partition_point(|row| (!row.archived, history_key(row)) < key);
        self.sc_list.insert(index, sc);
    }

    pub(crate) fn bind_clear(&mut self, clear: super::PanelClear, cx: &mut Context<Self>) {
        self.clear = Some(clear);
        self.show_clear_confirm = false;
        cx.notify();
    }

    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        self.show_clear_confirm = false;
        if self.database.is_none() && self.clear.is_none() {
            self.reset_history(cx);
        } else if !self.clear.as_mut().is_some_and(|c| c.request(ClearScope::RoomSuperChats)) {
            self.clear_failed(cx);
        } else {
            cx.notify();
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
        self.show_clear_confirm = false;
        self.sc_list.clear();
        cx.notify();
    }

    /// Load historical superchats from database
    pub fn load_from_database(&mut self, db: &Arc<Database>, room_id: u64, cx: &mut Context<Self>) {
        self.database = Some(db.clone());
        self.failed_action = None;
        self.show_clear_confirm = false;
        self.sc_list.clear();

        if let Ok(mut superchats) = db.get_recent_superchats(room_id, MAX_SC_COUNT) {
            // SQLite already ordered each group by (timestamp, id).
            superchats.sort_by_key(|sc| !sc.archived);
            self.sc_list = superchats.into();
        }

        // Scroll to bottom
        if !self.sc_list.is_empty() {
            self.scroll_handle.scroll_to_bottom();
        }

        cx.notify();
    }

    pub fn set_opacity(&mut self, opacity: f32, cx: &mut Context<Self>) {
        self.opacity = opacity;
        cx.notify();
    }

    /// Toggle archived status for a superchat by ID
    pub fn toggle_archived(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.sc_list.iter().position(|sc| sc.id == id) else {
            return;
        };
        let archived = !self.sc_list[index].archived;
        if let Some(db) = &self.database {
            if let Err(error) = db.set_superchat_archived(id, archived) {
                tracing::warn!("Failed to update SC archive state: {error}");
                self.failed_action = Some(if archived { "归档" } else { "恢复" });
                cx.notify();
                return;
            }
        }
        self.failed_action = None;
        let mut sc = self.sc_list.remove(index).unwrap();
        sc.archived = archived;
        self.insert_in_display_order(sc);

        cx.notify();
    }

    /// Delete a superchat by ID
    pub fn delete_superchat(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.sc_list.iter().position(|sc| sc.id == id) else {
            return;
        };
        if let Some(db) = &self.database {
            if let Err(error) = db.delete_superchat(id) {
                tracing::warn!("Failed to delete SC record: {error}");
                self.failed_action = Some("删除");
                cx.notify();
                return;
            }
        }
        self.failed_action = None;
        self.sc_list.remove(index);
        cx.notify();
    }

    fn is_at_bottom(&self) -> bool {
        if self.sc_list.len() <= 1 {
            return true;
        }

        let offset = self.scroll_handle.offset();
        let max_offset = self.scroll_handle.max_offset();
        let threshold = px(50.0);
        offset.y <= -max_offset.y + threshold
    }

    /// Filter superchats based on search query and archived status
    fn filtered_sc_list(&self) -> Vec<&SuperChatMessage> {
        self.sc_list
            .iter()
            .filter(|sc| {
                // Filter out archived entries if not showing them
                if !self.show_archived && sc.archived {
                    return false;
                }
                // Filter by search query
                if !self.search_query.is_empty() {
                    let query = self.search_query.to_lowercase();
                    return sc.sender.uname.to_lowercase().contains(&query)
                        || sc.message.to_lowercase().contains(&query);
                }
                true
            })
            .collect()
    }

    pub(crate) fn mobile_records(&self) -> Vec<DisplayMessage> {
        self.filtered_sc_list()
            .into_iter()
            .cloned()
            .map(DisplayMessage::SuperChat)
            .collect()
    }

    fn render_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opacity = self.opacity;
        let window_id = window.window_handle().window_id();
        if self
            .search_input
            .as_ref()
            .is_none_or(|(id, _, _)| *id != window_id)
        {
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder("搜索用户名或内容...");
                if !self.search_query.is_empty() {
                    state.set_value(self.search_query.clone(), window, cx);
                }
                state
            });
            let subscription = cx.subscribe(&input, |view, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).text().to_string();
                    if query != view.search_query {
                        view.search_query = query;
                        cx.notify();
                    }
                }
            });
            self.search_input = Some((window_id, input, subscription));
        }
        let (_, input_state, _) = self.search_input.as_ref().unwrap();

        v_flex()
            .w_full()
            .bg(Colors::bg_secondary_with_opacity(opacity))
            // Filter controls - in content area
            .child(
                h_flex()
                    .w_full()
                    .h(px(36.0))
                    .px_3()
                    .py_1()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .child(gpui::component::input::Input::new(input_state).cleanable(true)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .pl_2()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(Colors::text_muted())
                                    .child(format!("{} 条", self.sc_list.len())),
                            )
                            // Show archived toggle
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(Colors::text_muted())
                                            .child("已归档"),
                                    )
                                    .child(
                                        gpui::component::switch::Switch::new(
                                            "show-archived-toggle",
                                        )
                                        .checked(self.show_archived)
                                        .on_click(
                                            cx.listener(|this, checked: &bool, _window, cx| {
                                                this.show_archived = *checked;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            // Clear button
                            .child(
                                div()
                                    .id("clear-btn")
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .text_color(Colors::text_muted())
                                    .hover(|s| s.bg(Colors::bg_hover_with_opacity(opacity)))
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.show_clear_confirm = true;
                                        cx.notify();
                                    }))
                                    .child("清空"),
                            ),
                    ),
            )
    }

    fn render_sc_list(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sc_list = self.filtered_sc_list();
        let scroll_handle = self.scroll_handle.clone();
        let is_filtered = !self.search_query.is_empty();
        let filtered_count = sc_list.len();

        div()
            .id("sc-container")
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll_handle)
            .child(
                v_flex()
                    .id("sc-list")
                    .w_full()
                    // Show filter result count
                    .when(is_filtered, |this| {
                        this.child(
                            div()
                                .w_full()
                                .px_2()
                                .py_1()
                                .text_size(px(11.0))
                                .text_color(Colors::text_muted())
                                .child(format!("找到 {} 条结果", filtered_count)),
                        )
                    })
                    .children(
                        sc_list
                            .into_iter()
                            .enumerate()
                            .map(|(ix, sc)| self.render_record(sc, ix, cx)),
                    ),
            )
    }

    fn render_record(
        &self,
        sc: &SuperChatMessage,
        index: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.weak_entity();
        let id = sc.id.clone();
        let archived = sc.archived;
        v_flex()
            .id(SharedString::from(format!("sc-record-{id}")))
            .w_full()
            .flex_shrink_0()
            .when(archived, |row| row.opacity(0.6))
            .when(archived, |row| {
                row.child(
                    div()
                        .px_2()
                        .pt_1()
                        .text_size(px(10.))
                        .text_color(Colors::text_muted())
                        .child("已归档"),
                )
            })
            .child(superchat_card(
                sc,
                index,
                14.,
                false,
                self.opacity,
                cx,
                move |menu| {
                    let archive_owner = owner.clone();
                    let archive_id = id.clone();
                    let delete_owner = owner.clone();
                    let delete_id = id.clone();
                    menu.separator()
                        .item(
                            PopupMenuItem::new(if archived { "恢复" } else { "归档" }).on_click(
                                move |_, _, cx| {
                                    let _ = archive_owner.update(cx, |view, cx| {
                                        view.toggle_archived(&archive_id, cx)
                                    });
                                },
                            ),
                        )
                        .item(PopupMenuItem::new("删除").on_click(move |_, _, cx| {
                            let _ = delete_owner
                                .update(cx, |view, cx| view.delete_superchat(&delete_id, cx));
                        }))
                },
            ))
    }
}

impl Render for SuperChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opacity = self.opacity;
        let show_confirm = self.show_clear_confirm;

        v_flex()
            .size_full()
            .bg(Colors::bg_primary_with_opacity(opacity))
            .text_color(Colors::text_primary())
            .child(self.render_toolbar(window, cx))
            .children(self.failed_action.map(super::history_error_banner))
            .child(self.render_sc_list(window, cx))
            // Confirmation dialog overlay
            .when(show_confirm, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(hsla(0.0, 0.0, 0.0, 0.5 * opacity))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            v_flex()
                                .w(px(280.0))
                                .p_4()
                                .rounded(px(8.0))
                                .bg(Colors::bg_secondary_with_opacity(opacity))
                                .border_1()
                                .border_color(Colors::border())
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child("确认清空"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(Colors::text_secondary())
                                        .child("确定要清空当前直播间的所有本地 SC 记录吗？此操作不可撤销。"),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .justify_end()
                                        .child(
                                            div()
                                                .id("cancel-clear-btn")
                                                .px_3()
                                                .py(px(6.0))
                                                .rounded(px(4.0))
                                                .cursor_pointer()
                                                .bg(Colors::bg_hover_with_opacity(opacity))
                                                .text_size(px(12.0))
                                                .hover(|s| s.opacity(0.8))
                                                .on_click(cx.listener(
                                                    |this, _event, _window, cx| {
                                                        this.show_clear_confirm = false;
                                                        cx.notify();
                                                    },
                                                ))
                                                .child("取消"),
                                        )
                                        .child(
                                            div()
                                                .id("confirm-clear-btn")
                                                .px_3()
                                                .py(px(6.0))
                                                .rounded(px(4.0))
                                                .cursor_pointer()
                                                .bg(hsla(0.0, 0.7, 0.5, opacity))
                                                .text_size(px(12.0))
                                                .text_color(gpui::white())
                                                .hover(|s| s.opacity(0.8))
                                                .on_click(cx.listener(
                                                    |this, _event, _window, cx| {
                                                        if this.show_clear_confirm {
                                                            this.clear_all(cx);
                                                        }
                                                    },
                                                ))
                                                .child("确认"),
                                        ),
                                ),
                        ),
                )
            })
    }
}

impl WindowFrameContent for SuperChatView {
    fn window_opacity(&self) -> f32 {
        self.opacity
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplayMessage, SuperChatView};
    use gpui::{component::Root, AppContext, Modifiers, TestAppContext};
    use jlivertool_core::{database::Database, messages::SuperChatMessage};
    use serde_json::json;
    use std::sync::Arc;

    fn sample_sc() -> SuperChatMessage {
        sc_at(1, 1)
    }

    fn sc_at(id: u64, timestamp: i64) -> SuperChatMessage {
        SuperChatMessage::from_raw(
            &json!({"data": {
                "id": id, "uid": 42, "user_info": {"uname": "小满"},
                "message": "留言", "price": 30, "start_time": timestamp, "end_time": timestamp + 59
            }}),
            7,
        )
        .unwrap()
    }

    fn mobile_ids(view: &SuperChatView) -> Vec<String> {
        view.mobile_records()
            .into_iter()
            .map(|record| match record {
                DisplayMessage::SuperChat(sc) => sc.id,
                _ => panic!("unexpected non-SC record"),
            })
            .collect()
    }

    #[gpui::test]
    fn search_edits_and_clear_notify_mobile_observers_across_windows(cx: &mut TestAppContext) {
        use std::{cell::RefCell, rc::Rc};

        cx.update(gpui::init);
        let view = cx.new(SuperChatView::new);
        view.update(cx, |view, cx| {
            let mut first = sample_sc();
            first.sender.uname = "Alice".into();
            view.add_superchat(first, cx);
            let mut second = sc_at(2, 2);
            second.message = "Alan".into();
            view.add_superchat(second, cx);
            view.add_superchat(sc_at(3, 3), cx);
        });
        let observed = Rc::new(RefCell::new(Vec::new()));
        let _subscription = cx.update(|cx| {
            let observed = observed.clone();
            cx.observe(&view, move |view, cx| {
                observed.replace(mobile_ids(view.read(cx)));
            })
        });
        let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
        window.update(|window, cx| {
            let input = view.read(cx).search_input.as_ref().unwrap().1.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        window.run_until_parked();
        window.simulate_input("al");
        window.run_until_parked();
        assert_eq!(observed.take(), ["1", "2"]);
        window.simulate_input("a");
        window.run_until_parked();
        assert_eq!(observed.take(), ["2"]);

        window.update(|window, _| window.remove_window());
        let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
        window.update(|window, cx| {
            let input = view.read(cx).search_input.as_ref().unwrap().1.clone();
            assert_eq!(input.read(cx).value(), "ala");
            input.update(cx, |input, cx| input.clean(window, cx));
        });
        window.run_until_parked();
        assert_eq!(observed.take(), ["1", "2", "3"]);
    }

    #[gpui::test]
    fn latest_500_keep_recent_archives_and_match_reload_at_the_cutoff(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let db = Arc::new(Database::in_memory().unwrap());
        for n in 1..=500 {
            db.insert_superchat(&sc_at(1000 + n, n as i64)).unwrap();
        }
        db.set_superchat_archived("1500", true).unwrap();
        cx.new(SuperChatView::new).update(cx, |view, cx| {
            view.load_from_database(&db, 7, cx);
            let newest = sc_at(1501, 501);
            db.insert_superchat(&newest).unwrap();
            view.add_superchat(newest, cx);
            assert_eq!(view.sc_list.len(), 500);
            assert_eq!(view.sc_list[0].id, "1500");
            assert!(view.sc_list[0].archived);
            assert_eq!(view.sc_list[1].id, "1002");

            // An older arrival and a lower text ID tied at the cutoff both lose.
            for delayed in [sc_at(1502, 1), sc_at(10, 2)] {
                db.insert_superchat(&delayed).unwrap();
                view.add_superchat(delayed, cx);
                assert_eq!(view.sc_list.len(), 500);
                assert_eq!(view.sc_list[1].id, "1002");
            }

            // SQLite IDs are TEXT: "9" beats "1002" at the same timestamp.
            let winner = sc_at(9, 2);
            db.insert_superchat(&winner).unwrap();
            view.add_superchat(winner, cx);
            let expected: Vec<_> = [9]
                .into_iter()
                .chain(1003..1500)
                .chain([1501])
                .map(|id| id.to_string())
                .collect();
            assert_eq!(mobile_ids(view), expected);
            let live = view.sc_list.clone();
            view.load_from_database(&db, 7, cx);
            assert_eq!(view.sc_list, live);
            assert_eq!(mobile_ids(view), expected);
        });
    }

    #[gpui::test]
    fn delayed_and_tied_superchats_stay_sorted_across_archive_toggles(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let db = Arc::new(Database::in_memory().unwrap());
        cx.new(SuperChatView::new).update(cx, |view, cx| {
            view.load_from_database(&db, 7, cx);
            for sc in [sc_at(9, 2), sc_at(3, 3), sc_at(10, 2), sc_at(1, 1)] {
                db.insert_superchat(&sc).unwrap();
                view.add_superchat(sc, cx);
            }
            assert_eq!(mobile_ids(view), ["1", "10", "9", "3"]);
            view.toggle_archived("9", cx);
            view.toggle_archived("10", cx);
            assert_eq!(mobile_ids(view), ["1", "3"]);
            view.show_archived = true;
            assert_eq!(mobile_ids(view), ["10", "9", "1", "3"]);
            view.load_from_database(&db, 7, cx);
            assert_eq!(mobile_ids(view), ["10", "9", "1", "3"]);
            view.toggle_archived("10", cx);
            assert_eq!(mobile_ids(view), ["9", "1", "10", "3"]);
            view.toggle_archived("9", cx);
            assert_eq!(mobile_ids(view), ["1", "10", "9", "3"]);
        });
    }

    #[gpui::test]
    fn missing_superchat_and_stale_actions_leave_history_intact(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let db = Arc::new(Database::in_memory().unwrap());
        let sc = sample_sc();
        let view = cx.new(SuperChatView::new);
        view.update(cx, |v, cx| {
            v.add_superchat(sc.clone(), cx);
            v.toggle_archived(&sc.id, cx);
            assert!(v.mobile_records().is_empty());
            v.delete_superchat(&sc.id, cx);
            assert!(v.sc_list.is_empty());

            db.insert_superchat(&sc).unwrap();
            db.set_superchat_archived(&sc.id, true).unwrap();
            v.load_from_database(&db, 7, cx);
            db.delete_superchat(&sc.id).unwrap();
            v.toggle_archived(&sc.id, cx);
            assert_eq!(v.failed_action, Some("恢复"));
            v.delete_superchat(&sc.id, cx);
            assert_eq!(v.failed_action, Some("删除"));
            assert!(v.sc_list[0].archived);
            assert!(v.mobile_records().is_empty());

            db.insert_superchat(&sc).unwrap();
            v.load_from_database(&db, 8, cx);
            v.delete_superchat(&sc.id, cx);
            assert!(v.failed_action.is_none());
            assert_eq!(db.get_recent_superchats(7, 1).unwrap().len(), 1);
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn read_only_superchat_history_preserves_visible_records_on_failure(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let file = tempfile::NamedTempFile::new().unwrap();
        let db = Database::new(file.path()).unwrap();
        let sc = sample_sc();
        db.insert_superchat(&sc).unwrap();
        let uri = format!("file:{}?mode=ro", file.path().display());
        let read_only = Arc::new(Database::new(uri.as_ref()).unwrap());
        let view = cx.new(SuperChatView::new);
        view.update(cx, |v, cx| {
            v.load_from_database(&read_only, 7, cx);
            let before = v.mobile_records();
            v.toggle_archived(&sc.id, cx);
            assert_eq!(v.failed_action, Some("归档"));
            v.delete_superchat(&sc.id, cx);
            assert_eq!(v.failed_action, Some("删除"));
            v.show_clear_confirm = true;
            v.clear_all(cx);
            assert!(!v.show_clear_confirm);
            assert_eq!(v.failed_action, Some("清空"));
            assert!(v.mobile_records() == before);
        });
        let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
        assert!(window.debug_bounds("history-error").is_some());
        assert!(window.debug_bounds("sc-more-0").is_some());
    }

    #[gpui::test]
    fn queued_superchat_keeps_the_archived_history_card(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let db = Arc::new(Database::in_memory().unwrap());
        let sc = sample_sc();
        assert!(db.insert_superchat(&sc).unwrap());
        db.set_superchat_archived(&sc.id, true).unwrap();
        let view = cx.new(SuperChatView::new);
        view.update(cx, |v, cx| {
            v.load_from_database(&db, 7, cx);
            v.add_superchat(sc, cx);
            assert_eq!(v.sc_list.len(), 1);
            assert!(v.sc_list[0].archived);
            assert!(v.mobile_records().is_empty());
        });
    }

    #[gpui::test]
    fn record_card_repaints_both_tier_surfaces_when_opacity_changes(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let view = cx.new(SuperChatView::new);
        let sc = SuperChatMessage::from_raw(
            &json!({"data":{
                "id":1, "uid":42, "user_info":{"uname":"小满"}, "message":"留言",
                "price":30, "start_time":1, "end_time":60,
                "background_color":"#EDF5FF", "background_bottom_color":"#2A60B2"
            }}),
            7,
        )
        .unwrap();
        view.update(cx, |v, cx| v.add_superchat(sc, cx));
        let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
        for opacity in [0.4, 1.] {
            view.update(window, |v, cx| v.set_opacity(opacity, cx));
            window.run_until_parked();
            window.update(|w, _| {
                let quads = w.painted_quads();
                for tier in [0xedf5ff, 0x2a60b2] {
                    let color = gpui::rgb(tier).alpha(opacity).into();
                    // Exclude the small avatar placeholder, which stays opaque.
                    assert!(quads.iter().any(|q| q.background == color
                        && q.bounds.size.width > gpui::px(100.).scale(w.scale_factor())));
                }
            });
        }
    }

    #[gpui::test]
    fn record_menu_manages_the_selected_sc_after_filtering_and_sorting(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let db = Arc::new(Database::in_memory().unwrap());
        for id in [1, 2] {
            let sc = SuperChatMessage::from_raw(
                &json!({"data":{
                    "id":id, "uid":42, "user_info":{"uname":"小满"}, "message":format!("留言 {id}"),
                    "price":30, "start_time":id, "end_time":60
                }}),
                7,
            )
            .unwrap();
            db.insert_superchat(&sc).unwrap();
        }
        let view = cx.new(SuperChatView::new);
        view.update(cx, |v, cx| v.load_from_database(&db, 7, cx));
        let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
        let manage = |selector, keys, window: &mut gpui::VisualTestContext| {
            let target = window.debug_bounds(selector).unwrap();
            window.simulate_click(target.center(), Modifiers::default());
            window.simulate_keystrokes(keys);
            window.run_until_parked();
        };

        manage("sc-more-1", "down down enter", window); // Archive the second card.
        assert!(db
            .get_recent_superchats(7, 2)
            .unwrap()
            .iter()
            .any(|sc| sc.id == "2" && sc.archived));
        assert!(window.debug_bounds("sc-more-1").is_none());
        view.update(window, |v, cx| {
            v.show_archived = true;
            cx.notify();
        });
        window.run_until_parked();
        manage("sc-more-0", "down down enter", window); // Archived cards sort first.
        assert!(db
            .get_recent_superchats(7, 2)
            .unwrap()
            .iter()
            .all(|sc| !sc.archived));
        manage("sc-more-1", "up enter", window); // Delete by id, not display index.
        let remaining = db.get_recent_superchats(7, 2).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "1");
    }
}
