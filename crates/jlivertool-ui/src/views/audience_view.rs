//! Audience window view

use crate::app::{RoomCommand, UiCommand};
use crate::theme::Colors;
use crate::views::window_wrapper::WindowFrameContent;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui::component::h_flex;
use gpui::component::scroll::Scrollbar;
use gpui::component::v_flex;
use jlivertool_core::bilibili::api::{GuardListItem, OnlineGoldRankItem};
use std::collections::HashSet;

/// Guard icon URLs from Bilibili CDN
const GUARD_ICON_1: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard1.png@44w_44h.webp";
const GUARD_ICON_2: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard2.png@44w_44h.webp";
const GUARD_ICON_3: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard3.png@44w_44h.webp";

/// Get guard icon URL by level
fn guard_icon_url(level: u8) -> Option<&'static str> {
    match level {
        1 => Some(GUARD_ICON_1),
        2 => Some(GUARD_ICON_2),
        3 => Some(GUARD_ICON_3),
        _ => None,
    }
}

/// Get guard level name
fn guard_level_name(level: u8) -> &'static str {
    match level {
        1 => "总督",
        2 => "提督",
        3 => "舰长",
        _ => "",
    }
}

/// Tab selection
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudienceTab {
    Audience,
    Guards,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoadState {
    Idle,
    More { page: u32 },
    Loading { request_id: u64, page: u32 },
    Failed { page: u32 },
}

impl LoadState {
    fn finish(&mut self, request_id: u64, page: u32, success: bool) -> bool {
        if *self != (Self::Loading { request_id, page }) {
            return false;
        }
        *self = if success {
            Self::Idle
        } else {
            Self::Failed { page }
        };
        true
    }
}

pub struct AudienceView {
    current_tab: AudienceTab,
    next_request_id: u64,
    audience_state: LoadState,
    audience_list: Vec<OnlineGoldRankItem>,
    guard_state: LoadState,
    guard_list: Vec<GuardListItem>,
    guard_total: u32,
    scroll_handle_audience: UniformListScrollHandle,
    scroll_handle_guards: UniformListScrollHandle,
    opacity: f32,
    commands: std::sync::mpsc::Sender<UiCommand>,
    session: u64,
}

impl AudienceView {
    pub fn new(commands: std::sync::mpsc::Sender<UiCommand>) -> Self {
        Self {
            current_tab: AudienceTab::Audience,
            next_request_id: 1,
            audience_state: LoadState::Idle,
            audience_list: Vec::new(),
            guard_state: LoadState::Idle,
            guard_list: Vec::new(),
            guard_total: 0,
            scroll_handle_audience: UniformListScrollHandle::new(),
            scroll_handle_guards: UniformListScrollHandle::new(),
            opacity: 1.0,
            commands,
            session: 0,
        }
    }

    pub fn set_opacity(&mut self, opacity: f32, cx: &mut Context<Self>) {
        self.opacity = opacity;
        cx.notify();
    }

    pub fn set_audience_list(
        &mut self,
        request_id: u64,
        list: Option<Vec<OnlineGoldRankItem>>,
        cx: &mut Context<Self>,
    ) {
        if !self.audience_state.finish(request_id, 1, list.is_some()) {
            return;
        }
        if let Some(list) = list {
            self.audience_list = list;
        }
        cx.notify();
    }

    pub fn set_guard_list(
        &mut self,
        request_id: u64,
        page: u32,
        result: Option<(Vec<GuardListItem>, u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        if !self.guard_state.finish(request_id, page, result.is_some()) {
            return;
        }
        if let Some((list, total, total_pages)) = result {
            if page == 1 {
                self.guard_list.clear();
            }
            // Ranks can shift between requests, and top3 can overlap the first page.
            let mut seen: HashSet<_> = self.guard_list.iter().map(|item| item.uid).collect();
            let before = self.guard_list.len();
            self.guard_list
                .extend(list.into_iter().filter(|item| seen.insert(item.uid)));
            self.guard_total = total;
            let count = self.guard_list.len();
            // An overlapping page can contain only known UIDs. Prefer the
            // server's page count; use progress as a fallback when omitted.
            let has_more = if total_pages > 0 {
                page < total_pages
            } else {
                count > before && count < total as usize
            };
            if has_more {
                self.guard_state = LoadState::More { page: page + 1 };
            }
        }
        cx.notify();
    }

    pub fn set_session(&mut self, session: u64, cx: &mut Context<Self>) {
        self.session = session;
        self.audience_state = LoadState::Idle;
        self.audience_list.clear();
        self.guard_state = LoadState::Idle;
        self.guard_list.clear();
        self.guard_total = 0;
        self.scroll_handle_audience = UniformListScrollHandle::new();
        self.scroll_handle_guards = UniformListScrollHandle::new();
        cx.notify();
    }

    pub fn fetch_data(&mut self, cx: &mut Context<Self>) {
        self.fetch(AudienceTab::Audience, 1);
        self.fetch(AudienceTab::Guards, 1);
        cx.notify();
    }

    fn fetch(&mut self, tab: AudienceTab, page: u32) {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        let (state, command) = match tab {
            AudienceTab::Audience => (
                &mut self.audience_state,
                RoomCommand::FetchAudienceList { request_id },
            ),
            AudienceTab::Guards => (
                &mut self.guard_state,
                RoomCommand::FetchGuardList { request_id, page },
            ),
        };
        *state = if self.commands.send(command.in_session(self.session)).is_ok() {
            LoadState::Loading { request_id, page }
        } else {
            LoadState::Failed { page }
        };
    }

    fn render_toolbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opacity = self.opacity;
        let current_tab = self.current_tab;

        v_flex()
            .w_full()
            .bg(Colors::bg_secondary_with_opacity(opacity))
            // Tab bar
            .child(
                h_flex()
                    .w_full()
                    .h(px(36.0))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .id("tab-audience")
                            .px_4()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(current_tab == AudienceTab::Audience, |el| {
                                el.bg(Colors::accent()).text_color(Colors::button_text())
                            })
                            .when(current_tab != AudienceTab::Audience, |el| {
                                el.bg(Colors::bg_hover())
                                    .text_color(Colors::text_secondary())
                                    .hover(|s| s.bg(Colors::bg_secondary()))
                            })
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.current_tab = AudienceTab::Audience;
                                cx.notify();
                            }))
                            .child("高能榜"),
                    )
                    .child(
                        div()
                            .id("tab-guards")
                            .debug_selector(|| "tab-guards".into())
                            .px_4()
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(current_tab == AudienceTab::Guards, |el| {
                                el.bg(Colors::accent()).text_color(Colors::button_text())
                            })
                            .when(current_tab != AudienceTab::Guards, |el| {
                                el.bg(Colors::bg_hover())
                                    .text_color(Colors::text_secondary())
                                    .hover(|s| s.bg(Colors::bg_secondary()))
                            })
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.current_tab = AudienceTab::Guards;
                                cx.notify();
                            }))
                            .child(format!("舰长 ({})", self.guard_total)),
                    ),
            )
    }

    fn render_audience_list(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let audience_list = self.audience_list.clone();
        let item_count = audience_list.len();
        let scroll_handle = self.scroll_handle_audience.clone();

        h_flex()
            .id("audience-container")
            .flex_1()
            .w_full()
            .overflow_hidden()
            .child(
                uniform_list("audience-list", item_count, {
                    let audience_list = audience_list.clone();
                    move |range, _window, cx| {
                        range
                            .map(|ix| {
                                let item = audience_list[ix].clone();
                                cx.new(|_| AudienceItemView::new(item, ix))
                            })
                            .collect()
                    }
                })
                .flex_1()
                .h_full()
                .track_scroll(&scroll_handle),
            )
            .child(Scrollbar::vertical(&scroll_handle))
    }

    fn render_guard_list(&self) -> impl IntoElement {
        let guard_list = self.guard_list.clone();
        let item_count = guard_list.len();
        let scroll_handle = self.scroll_handle_guards.clone();

        v_flex()
            .id("guard-container")
            .flex_1()
            .w_full()
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        uniform_list("guard-list", item_count, {
                            let guard_list = guard_list.clone();
                            move |range, _window, cx| {
                                range
                                    .map(|ix| {
                                        let item = guard_list[ix].clone();
                                        cx.new(|_| GuardItemView::new(item, ix))
                                    })
                                    .collect()
                            }
                        })
                        .flex_1()
                        .h_full()
                        .track_scroll(&scroll_handle),
                    )
                    .child(Scrollbar::vertical(&scroll_handle)),
            )
    }

    fn active_state(&self) -> LoadState {
        match self.current_tab {
            AudienceTab::Audience => self.audience_state,
            AudienceTab::Guards => self.guard_state,
        }
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.current_tab;
        let state = self.active_state();
        let footer = h_flex()
            .w_full()
            .h(px(36.0))
            .items_center()
            .justify_center()
            .text_size(px(12.0));
        let (id, label, page) = match state {
            LoadState::Loading { .. } => {
                return Some(
                    footer
                        .text_color(Colors::text_muted())
                        .child("加载中...")
                        .into_any_element(),
                );
            }
            LoadState::Failed { page } => ("retry-list-btn", "加载失败，点击重试", page),
            LoadState::More { page } => ("load-more-btn", "加载更多", page),
            LoadState::Idle => return None,
        };
        Some(
            footer
                .id(id)
                .debug_selector(move || id.into())
                .cursor_pointer()
                .bg(Colors::bg_hover())
                .hover(|s| s.bg(Colors::bg_secondary()))
                .text_color(Colors::accent())
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    if this.current_tab == tab && this.active_state() == state {
                        this.fetch(tab, page);
                        cx.notify();
                    }
                }))
                .child(label)
                .into_any_element(),
        )
    }
}

impl Render for AudienceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opacity = self.opacity;
        let current_tab = self.current_tab;

        v_flex()
            .size_full()
            .bg(Colors::bg_primary_with_opacity(opacity))
            .text_color(Colors::text_primary())
            .child(self.render_toolbar(window, cx))
            .when(current_tab == AudienceTab::Audience, |el| {
                el.child(self.render_audience_list(window, cx))
            })
            .when(current_tab == AudienceTab::Guards, |el| {
                el.child(self.render_guard_list())
            })
            .children(self.render_footer(cx))
    }
}

impl WindowFrameContent for AudienceView {
    fn window_opacity(&self) -> f32 {
        self.opacity
    }
}

/// Audience item view (for online gold rank)
struct AudienceItemView {
    item: OnlineGoldRankItem,
    index: usize,
}

impl AudienceItemView {
    fn new(item: OnlineGoldRankItem, index: usize) -> Self {
        Self { item, index }
    }
}

impl Render for AudienceItemView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let item = &self.item;
        // Check guard_level from medal_info first, then fall back to item.guard_level
        let guard_level = item
            .medal_info
            .as_ref()
            .map(|m| m.guard_level)
            .unwrap_or(item.guard_level);
        let has_guard = (1..=3).contains(&guard_level);

        h_flex()
            .w_full()
            .h(px(48.0))
            .px_3()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(Colors::bg_hover())
            .hover(|s| s.bg(Colors::bg_hover()))
            // Rank number
            .child(
                div()
                    .w(px(24.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if self.index < 3 {
                        Colors::warning()
                    } else {
                        Colors::text_muted()
                    })
                    .child(format!("{}", item.rank)),
            )
            // Avatar
            .child(
                div()
                    .size(px(32.0))
                    .rounded_full()
                    .bg(Colors::bg_hover())
                    .overflow_hidden()
                    .flex_shrink_0()
                    .when(!item.face.is_empty(), |el| {
                        el.child(
                            img(item.face.clone())
                                .size(px(32.0))
                                .rounded_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    }),
            )
            // Name and guard badge
            .child(
                h_flex()
                    .flex_1()
                    .gap_2()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Colors::text_primary())
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(item.name.clone()),
                    )
                    .when(has_guard, |el| {
                        if let Some(icon_url) = guard_icon_url(guard_level) {
                            el.child(img(icon_url).size(px(16.0)).object_fit(ObjectFit::Contain))
                        } else {
                            el
                        }
                    }),
            )
            // Score
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(Colors::accent())
                    .child(format!("{}", item.score)),
            )
    }
}

/// Guard item view
struct GuardItemView {
    item: GuardListItem,
    index: usize,
}

impl GuardItemView {
    fn new(item: GuardListItem, index: usize) -> Self {
        Self { item, index }
    }
}

impl Render for GuardItemView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let item = &self.item;
        let guard_name = guard_level_name(item.guard_level);
        let index = self.index;

        // Guard level colors
        let guard_color = match item.guard_level {
            1 => hsla(45.0 / 360.0, 0.9, 0.6, 1.0),  // 总督 - Gold
            2 => hsla(280.0 / 360.0, 0.7, 0.6, 1.0), // 提督 - Purple
            3 => hsla(200.0 / 360.0, 0.8, 0.6, 1.0), // 舰长 - Blue
            _ => Colors::text_muted(),
        };

        h_flex()
            .w_full()
            .h(px(48.0))
            .px_3()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(Colors::bg_hover())
            .hover(|s| s.bg(Colors::bg_hover()))
            // Sequence number
            .child(
                div()
                    .w(px(24.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(Colors::text_muted())
                    .child(format!("{}", index + 1)),
            )
            // Guard icon
            .child({
                if let Some(icon_url) = guard_icon_url(item.guard_level) {
                    div()
                        .w(px(20.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(icon_url).size(px(18.0)).object_fit(ObjectFit::Contain))
                } else {
                    div().w(px(20.0)).flex_shrink_0()
                }
            })
            // Avatar
            .child(
                div()
                    .size(px(32.0))
                    .rounded_full()
                    .bg(Colors::bg_hover())
                    .overflow_hidden()
                    .flex_shrink_0()
                    .when(!item.face.is_empty(), |el| {
                        el.child(
                            img(item.face.clone())
                                .size(px(32.0))
                                .rounded_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    }),
            )
            // Name and medal
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(2.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Colors::text_primary())
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(item.username.clone()),
                    )
                    .when_some(item.medal_info.as_ref(), |el, medal| {
                        if !medal.medal_name.is_empty() {
                            let (medal_bg, medal_border) = Colors::medal_colors(medal.medal_level);
                            el.child(
                                h_flex().child(
                                    h_flex()
                                        .h(px(14.0))
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(medal_border)
                                        .overflow_hidden()
                                        .child(
                                            h_flex()
                                                .h_full()
                                                .px(px(3.0))
                                                .items_center()
                                                .bg(medal_bg)
                                                .child(
                                                    div()
                                                        .text_size(px(9.0))
                                                        .text_color(gpui::white())
                                                        .child(medal.medal_name.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .h_full()
                                                .px(px(3.0))
                                                .min_w(px(14.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .bg(gpui::white())
                                                .text_size(px(9.0))
                                                .text_color(medal_bg.opacity(1.0))
                                                .child(medal.medal_level.to_string()),
                                        ),
                                ),
                            )
                        } else {
                            el
                        }
                    }),
            )
            // Guard level badge
            .child(
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(guard_color.opacity(0.2))
                    .text_size(px(10.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(guard_color)
                    .child(guard_name),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{AudienceTab, AudienceView, LoadState};
    use gpui::{AppContext, TestAppContext};
    use std::sync::mpsc;

    fn pending(state: LoadState) -> u64 {
        let LoadState::Loading { request_id, .. } = state else {
            panic!("expected a pending request, got {state:?}");
        };
        request_id
    }

    #[gpui::test]
    fn audience_refresh_supersedes_both_lists_and_guard_pages_append_once(cx: &mut TestAppContext) {
        let (tx, _commands) = mpsc::channel();
        let view = cx.new(|_| AudienceView::new(tx));
        let rows = |uids: &[u64]| {
            uids.iter()
                .map(|uid| serde_json::from_value(serde_json::json!({"uid": uid})).unwrap())
                .collect()
        };
        view.update(cx, |view, cx| {
            view.fetch_data(cx);
            let old_rank = pending(view.audience_state);
            let old_guards = pending(view.guard_state);
            view.fetch_data(cx);
            let rank = pending(view.audience_state);
            let guards = pending(view.guard_state);
            view.set_audience_list(old_rank, None, cx);
            view.set_guard_list(old_guards, 1, Some((rows(&[9]), 1, 1)), cx);
            assert!(view.guard_list.is_empty());
            assert_eq!(pending(view.audience_state), rank);

            view.set_guard_list(guards, 1, Some((rows(&[1, 1, 2]), 3, 0)), cx);
            assert_eq!(view.guard_state, LoadState::More { page: 2 });
            view.fetch(AudienceTab::Guards, 2);
            view.set_guard_list(pending(view.guard_state), 2, None, cx);
            assert_eq!(view.guard_list.len(), 2);
            assert_eq!(view.guard_total, 3);
            view.fetch(AudienceTab::Guards, 2);
            let retry = pending(view.guard_state);
            view.set_guard_list(retry, 2, Some((rows(&[1, 2]), 3, 3)), cx);
            assert_eq!(view.guard_state, LoadState::More { page: 3 });
            view.fetch(AudienceTab::Guards, 3);
            view.set_guard_list(pending(view.guard_state), 3, Some((rows(&[2, 3]), 3, 3)), cx);
            view.set_guard_list(retry, 2, Some((rows(&[4]), 4, 3)), cx);
            let ids: Vec<_> = view.guard_list.iter().map(|item| item.uid).collect();
            assert_eq!(ids, [1, 2, 3]);
            assert_eq!(view.guard_state, LoadState::Idle);
            assert_eq!(view.guard_total, 3);
        });
    }
}
