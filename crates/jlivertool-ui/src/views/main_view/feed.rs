use super::{DanmuListItemView, DanmuRowOptions, DisplayMessage, SelectedUserState};
use gpui::base::{animation::ease_out_cubic, motion::MotionReveal};
use gpui::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui::*;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
use web_time::{Duration, Instant};

const MAX_DANMU_COUNT: usize = 200;
const TAIL_SLIDE: Duration = Duration::from_millis(160);
// A burst should catch up immediately rather than animate a screenful of rows.
const MAX_SLIDING_MESSAGES: usize = 8;

/// The regular window and the dashboard mount the same feed (never both at once).
/// History retains filtered gifts; the scroller only indexes visible messages.
pub(crate) struct DanmuFeed {
    history: VecDeque<(usize, Arc<DisplayMessage>)>,
    visible: VecDeque<(usize, Arc<DisplayMessage>)>,
    next_id: usize,
    epoch: u64,
    scroll: Entity<MessageScrollerState>,
    sliding: BTreeMap<usize, Instant>,
    options: DanmuRowOptions,
    opacity: f32,
    selected_user: SelectedUserState,
}

impl DanmuFeed {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn new(selected_user: SelectedUserState, cx: &mut Context<Self>) -> Self {
        Self::with_options(selected_user, Default::default(), cx)
    }

    pub(super) fn with_options(
        selected_user: SelectedUserState,
        options: DanmuRowOptions,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            history: VecDeque::new(),
            visible: VecDeque::new(),
            next_id: 0,
            epoch: 0,
            scroll: cx.new(|cx| MessageScrollerState::new(0, cx)),
            sliding: BTreeMap::new(),
            options,
            opacity: 1.,
            selected_user,
        }
    }

    fn shows(&self, message: &DisplayMessage) -> bool {
        self.options.gift_display || !matches!(message, DisplayMessage::Gift(_))
    }

    pub(super) fn push(&mut self, message: DisplayMessage, cx: &mut Context<Self>) {
        let entry = (self.next_id, Arc::new(message));
        self.next_id += 1;
        let show = self.shows(&entry.1);
        let scroll = self.scroll.read(cx);
        let following = scroll.is_following_tail();
        if show {
            let top = scroll.logical_scroll_top();
            // Before the first layout (including restored history) the tail
            // anchor is past the last item. A feed that still fits needn't move.
            if following
                && !cx.reduce_motion()
                && top.item_ix < self.visible.len()
                && (top.item_ix > 0 || top.offset_in_item > px(0.))
            {
                self.sliding.insert(entry.0, cx.background_executor().now());
                if self.sliding.len() > MAX_SLIDING_MESSAGES {
                    self.sliding.pop_first();
                }
            }
            self.visible.push_back(entry.clone());
        }
        self.history.push_back(entry);
        let mut removed = 0;
        if following {
            while self.history.len() > MAX_DANMU_COUNT {
                let (id, _) = self.history.pop_front().unwrap();
                if self.visible.front().is_some_and(|entry| entry.0 == id) {
                    self.visible.pop_front();
                    removed += 1;
                }
            }
        }
        self.scroll.update(cx, |s, cx| {
            if removed > 0 {
                s.splice(0..removed, 0, cx);
            }
            if show {
                s.append(1, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.sliding.clear();
        self.history.clear();
        self.visible.clear();
        self.scroll.update(cx, |s, cx| s.reset(0, cx));
        cx.notify();
    }

    pub(super) fn follow_tail(&mut self, cx: &mut Context<Self>) {
        self.sliding.clear();
        self.scroll.update(cx, |s, cx| s.scroll_to_end(cx));
    }

    pub(super) fn is_reading_history(&self, cx: &App) -> bool {
        self.scroll.read(cx).is_scrolled_up()
    }

    pub(super) fn retain(
        &mut self,
        keep: impl Fn(&DisplayMessage) -> bool,
        cx: &mut Context<Self>,
    ) {
        self.history.retain(|(_, msg)| keep(msg));
        self.refilter(cx);
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.sliding.clear();
        let state = self.scroll.read(cx);
        let offset = state.logical_scroll_top();
        let anchor = (!state.is_following_tail())
            .then(|| self.visible.get(offset.item_ix).map(|entry| entry.0))
            .flatten();
        self.visible = self
            .history
            .iter()
            .filter(|(_, m)| self.shows(m))
            .cloned()
            .collect();
        self.scroll.update(cx, |s, cx| {
            s.reset(self.visible.len(), cx);
            if let Some(id) = anchor.filter(|_| !self.visible.is_empty()) {
                let ix = self
                    .visible
                    .partition_point(|entry| entry.0 < id)
                    .min(self.visible.len() - 1);
                s.scroll_to_offset(
                    ListOffset {
                        item_ix: ix,
                        offset_in_item: if self.visible[ix].0 == id {
                            offset.offset_in_item
                        } else {
                            px(0.)
                        },
                    },
                    cx,
                );
            }
        });
        cx.notify();
    }

    pub(super) fn set_style(
        &mut self,
        options: DanmuRowOptions,
        opacity: f32,
        cx: &mut Context<Self>,
    ) {
        let previous = self.options;
        self.options = options;
        self.opacity = opacity;
        if previous.gift_display != options.gift_display {
            self.refilter(cx);
        } else if previous != options {
            self.scroll.update(cx, |s, cx| s.remeasure(cx));
        }
        cx.notify();
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn snapshot(&self, theme: String) -> super::PanelSnapshot {
        super::PanelSnapshot {
            epoch: self.epoch,
            first: self.visible.front().map(|(id, _)| *id),
            options: self.options,
            opacity: self.opacity,
            theme,
            rows: self.visible.iter().cloned().collect(),
        }
    }

    #[cfg(any(test, target_family = "wasm"))]
    pub(super) fn mirror(&mut self, snapshot: super::PanelSnapshot, cx: &mut Context<Self>) {
        let remeasure = self.options != snapshot.options;
        self.options = snapshot.options;
        self.opacity = snapshot.opacity;
        if self.epoch == snapshot.epoch {
            let removed = self
                .visible
                .partition_point(|(id, _)| snapshot.first.is_none_or(|first| *id < first));
            self.visible.drain(..removed);
            let added = snapshot.rows.len();
            self.visible.extend(snapshot.rows);
            self.scroll.update(cx, |s, cx| {
                if removed > 0 {
                    s.splice(0..removed, 0, cx);
                }
                if added > 0 {
                    s.append(added, cx);
                }
                if remeasure {
                    s.remeasure(cx);
                }
            });
        } else {
            // A reset carries every visible row. Re-anchor by row ID just
            // as a desktop filter change would, not by the old list index.
            self.history = snapshot.rows.into();
            self.refilter(cx);
            self.history.clear();
            self.epoch = snapshot.epoch;
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn visible_messages(&self) -> impl Iterator<Item = &DisplayMessage> {
        self.visible.iter().map(|(_, msg)| msg.as_ref())
    }

    #[cfg(any(test, target_family = "wasm"))]
    pub(super) fn mirror_records(
        &mut self,
        records: Option<Arc<Vec<DisplayMessage>>>,
        options: DanmuRowOptions,
        opacity: f32,
        cx: &mut Context<Self>,
    ) {
        // The gift-display switch belongs to the mixed chat feed, not the records panel.
        let options = DanmuRowOptions {
            gift_display: true,
            ..options
        };
        let restyle = options != self.options || opacity != self.opacity;
        self.options = options;
        self.opacity = opacity;
        if let Some(records) = records {
            fn record_id(msg: &DisplayMessage) -> &str {
                match msg {
                    DisplayMessage::Gift(g) => &g.id,
                    DisplayMessage::Guard(g) => &g.id,
                    DisplayMessage::SuperChat(sc) => &sc.id,
                    _ => unreachable!("record panels only contain gifts, guards, and SC"),
                }
            }
            let old = self.visible.len();
            let common = self
                .visible
                .iter()
                .zip(records.iter())
                .take_while(|((_, a), b)| record_id(a) == record_id(b))
                .count();
            self.visible = Arc::unwrap_or_clone(records)
                .into_iter()
                .enumerate()
                .map(|(i, msg)| (i, Arc::new(msg)))
                .collect();
            self.scroll.update(cx, |s, cx| {
                s.splice(common..old, self.visible.len() - common, cx);
                if restyle {
                    s.remeasure(cx);
                }
            });
            cx.notify();
        } else if restyle {
            self.scroll.update(cx, |s, cx| s.remeasure(cx));
            cx.notify();
        }
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }
}

impl Render for DanmuFeed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        if cx.reduce_motion() || !self.scroll.read(cx).is_following_tail() {
            self.sliding.clear();
        }
        self.sliding.retain(|_, start| now - *start < TAIL_SLIDE);
        if !self.sliding.is_empty() {
            window.request_animation_frame();
        }
        let feed = cx.entity();
        let scroll = self.scroll.clone();
        container_query(move |viewport, _, _| {
            let compact = div().p_0().style().clone();
            MessageScroller::new("danmu-feed", scroll, move |ix, window, cx| {
                let feed = feed.read(cx);
                let (id, message) = feed.visible[ix].clone();
                let start = feed.sliding.get(&id).copied();
                let row = DanmuListItemView::new(
                    &message,
                    id,
                    feed.options,
                    feed.opacity,
                    feed.selected_user.clone(),
                )
                .render_element(viewport.width, window, cx)
                .debug_selector(|| format!("feed-message-{id}"))
                .into_any_element();
                // Let the existing tail anchor scroll by the revealed height.
                // Never drive the scroll offset or compete with user input.
                if let Some(start) = start {
                    let progress = (now - start).as_secs_f32() / TAIL_SLIDE.as_secs_f32();
                    MotionReveal::new(("danmu-slide", id), ease_out_cubic(progress), row)
                        .into_any_element()
                } else {
                    row
                }
            })
            .with_list_style(compact.clone())
            .with_row_style(compact)
            .jump_button(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui::base::Root;
    use jlivertool_core::messages::{DanmuMessage, GiftMessage};
    use serde_json::json;

    fn danmu(text: &str) -> DisplayMessage {
        let mut message =
            DanmuMessage::from_raw(&json!({"info":[[],text,[8,"小满"]]}), None).unwrap();
        message.sender.medal_info.is_lighted = true;
        message.sender.medal_info.medal_name = "粉丝".into();
        DisplayMessage::Danmu(message)
    }

    #[gpui::test]
    fn record_tabs_keep_independent_history_when_chat_hides_gifts(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let options = DanmuRowOptions {
            gift_display: false,
            ..Default::default()
        };
        let gifts = cx.new(|cx| DanmuFeed::with_options(Default::default(), options, cx));
        let sc = cx.new(|cx| DanmuFeed::with_options(Default::default(), options, cx));
        let record = |kind| super::super::MainView::debug_message(kind, "测试内容").unwrap();
        gifts.update(cx, |view, cx| {
            view.mirror_records(
                Some(Arc::new(vec![record("gift"), record("guard")])),
                options,
                1.,
                cx,
            )
        });
        sc.update(cx, |view, cx| {
            view.mirror_records(Some(Arc::new(vec![record("sc")])), options, 1., cx)
        });
        gifts.update(cx, |view, cx| {
            view.mirror_records(None, options, 0.5, cx);
            assert_eq!(view.visible_messages().count(), 2);
            assert!(view.options.gift_display);
            view.mirror_records(Some(Default::default()), options, 0.5, cx);
            assert_eq!(view.scroll.read(cx).item_count(), 0);
        });
        sc.read_with(cx, |view, _| {
            assert!(matches!(
                view.visible_messages().next(),
                Some(DisplayMessage::SuperChat(_))
            ))
        });
    }

    #[gpui::test]
    fn phone_applies_append_style_reset_and_clear_from_the_same_feed(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let desktop = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        let phone = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        for (index, text) in ["first", "second", "third"].into_iter().enumerate() {
            let snapshot = desktop.update(cx, |f, cx| {
                f.push(danmu(text), cx);
                let mut snapshot = f.snapshot("dark".into());
                if index > 0 {
                    snapshot.after(0, index - 1);
                }
                snapshot
            });
            phone.update(cx, |f, cx| f.mirror(snapshot, cx));
        }
        let reset = desktop.update(cx, |f, cx| {
            let options = DanmuRowOptions {
                font_size: 27.,
                ..f.options
            };
            f.set_style(options, 0.6, cx);
            f.retain(
                |m| matches!(m, DisplayMessage::Danmu(d) if d.content != "second"),
                cx,
            );
            f.snapshot("light".into())
        });
        phone.update(cx, |f, cx| {
            assert_eq!(f.visible.len(), 3);
            f.mirror(reset, cx);
            assert_eq!(
                f.visible.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                [0, 2]
            );
            assert_eq!((f.options.font_size, f.opacity), (27., 0.6));
        });
        let empty = desktop.update(cx, |f, cx| {
            f.clear(cx);
            f.snapshot("light".into())
        });
        phone.update(cx, |f, cx| {
            f.mirror(empty, cx);
            assert!(f.visible.is_empty());
            assert_eq!(f.scroll.read(cx).item_count(), 0);
        });
    }

    #[gpui::test]
    fn wrapped_message_reflows_without_changing_item_count(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            let DisplayMessage::Danmu(mut msg) = danmu("") else {
                unreachable!()
            };
            // The wire parser strips newlines; set the display text directly so
            // the BV link starts at a known point on the last line at any width.
            msg.content = "测试原生换行，中英文 mixed ".repeat(6) + "\nBV1xx411c7mD";
            f.push(DisplayMessage::Danmu(msg), cx);
        });
        let win = cx.open_window(size(px(500.), px(600.)), |window, cx| {
            Root::new(feed.clone(), window, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        let height = v.debug_bounds("feed-message-0").unwrap().size.height;
        v.simulate_resize(size(px(190.), px(600.)));
        v.run_until_parked();
        assert!(v.debug_bounds("feed-message-0").unwrap().size.height > height);
        assert_eq!(cx.read(|cx| feed.read(cx).scroll.read(cx).item_count()), 1);
        let text = v.debug_bounds("danmu-continuation-0").unwrap();
        let first = v.debug_bounds("message-text-0").unwrap();
        let row = v.debug_bounds("feed-message-0").unwrap();
        assert_eq!(
            text.left() - row.left(),
            row.right() - text.right(),
            "continuations use the full padded width"
        );
        assert!(first.left() >= v.debug_bounds("user-0").unwrap().right());
        assert!(first.left() > text.left() && first.bottom() <= text.top());
        v.simulate_click(
            point(text.left() + px(3.), text.bottom() - px(8.)),
            Modifiers::default(),
        );
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD")
        );
    }

    #[gpui::test]
    fn a_bv_link_that_straddles_the_prefix_line_moves_intact(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            f.push(danmu("看 BV1xx411c7mD 就知道了"), cx);
        });
        let win = cx.open_window(size(px(150.), px(200.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        let next = v.debug_bounds("danmu-continuation-0").unwrap();
        v.simulate_click(
            point(next.left() + px(4.), next.top() + px(10.)),
            Modifiers::default(),
        );
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD")
        );
    }

    #[gpui::test]
    fn emoji_wraps_as_one_image_and_an_empty_url_keeps_the_text(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            for url in ["https://example.invalid/test.gif", ""] {
                let DisplayMessage::Danmu(mut m) = danmu("表情备用文本") else {
                    unreachable!()
                };
                m.emoji_content = Some(jlivertool_core::types::EmojiContent {
                    url: url.into(),
                    width: 32,
                    height: 32,
                    is_dynamic: 1,
                    bulge_display: 0,
                    in_player_area: 0,
                    emoticon_unique: "sample".into(),
                });
                f.push(DisplayMessage::Danmu(m), cx);
            }
        });
        let win = cx.open_window(size(px(320.), px(220.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        let wide = v.debug_bounds("feed-emoji-0").unwrap();
        assert!(v.debug_bounds("feed-emoji-1").is_none());
        assert!(v.debug_bounds("message-text-1").is_some());
        // Leave room for the prefix but not the image.
        v.simulate_resize(size(wide.right() - px(4.), px(220.)));
        v.run_until_parked();
        let narrow = v.debug_bounds("feed-emoji-0").unwrap();
        assert_eq!(wide.size, narrow.size);
        assert!(narrow.top() >= v.debug_bounds("user-0").unwrap().bottom());
    }

    #[gpui::test]
    fn live_tail_moves_between_frames_and_reduced_motion_snaps(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            for _ in 0..40 {
                f.push(danmu("hello"), cx);
            }
        });
        let win = cx.open_window(size(px(320.), px(220.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        let old_top = v.debug_bounds("feed-message-39").unwrap().top();
        feed.update(cx, |f, cx| f.push(danmu("new"), cx));
        v.run_until_parked();
        assert_eq!(v.debug_bounds("feed-message-39").unwrap().top(), old_top);

        let frame = |v: &mut VisualTestContext, elapsed| {
            v.dispatcher.advance_clock(elapsed);
            v.update(|window, cx| window.simulate_next_frame(cx));
            v.run_until_parked();
        };
        frame(&mut v, TAIL_SLIDE / 3);
        let midway = v.debug_bounds("feed-message-39").unwrap().top();
        frame(&mut v, TAIL_SLIDE);
        let end = v.debug_bounds("feed-message-39").unwrap().top();
        assert!(
            old_top > midway && midway > end,
            "{old_top:?}, {midway:?}, {end:?}"
        );
        assert!(cx.read(|cx| feed.read(cx).sliding.is_empty()));

        cx.update(|cx| cx.set_reduce_motion(true));
        feed.update(cx, |f, cx| f.push(danmu("instant"), cx));
        v.run_until_parked();
        assert!(cx.read(|cx| feed.read(cx).sliding.is_empty()));
        assert_eq!(v.debug_bounds("feed-message-41").unwrap().top(), old_top);

        // Hand control back to the reader even in the middle of a wrapped row's slide.
        cx.update(|cx| cx.set_reduce_motion(false));
        feed.update(cx, |f, cx| f.push(danmu(&"较长的弹幕".repeat(30)), cx));
        v.run_until_parked();
        frame(&mut v, TAIL_SLIDE / 3);
        assert!(cx.read(|cx| !feed.read(cx).sliding.is_empty()));
        v.simulate_event(ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(110.))),
            ..Default::default()
        });
        frame(&mut v, TAIL_SLIDE / 3);
        let anchor = cx.read(|cx| {
            let feed = feed.read(cx);
            assert!(feed.sliding.is_empty());
            assert!(!feed.scroll.read(cx).is_following_tail());
            feed.scroll.read(cx).logical_scroll_top()
        });
        feed.update(cx, |f, cx| f.push(danmu("another"), cx));
        frame(&mut v, TAIL_SLIDE);
        assert_eq!(
            cx.read(|cx| feed.read(cx).scroll.read(cx).logical_scroll_top()),
            anchor
        );
    }

    #[gpui::test]
    fn reading_history_survives_new_messages_filters_and_front_eviction(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        let gift = GiftMessage::from_raw(
            &json!({"data":{"uid":1,"uname":"小满","giftId":1,"giftName":"花"}}),
            1,
        )
        .unwrap();
        feed.update(cx, |f, cx| {
            for _ in 0..MAX_DANMU_COUNT / 2 {
                f.push(DisplayMessage::Gift(gift.clone()), cx);
                f.push(danmu("hello"), cx);
            }
        });
        let win = cx.open_window(size(px(320.), px(220.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        for _ in 0..5 {
            v.simulate_event(ScrollEvent {
                position: point(px(100.), px(100.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(110.))),
                ..Default::default()
            });
            v.run_until_parked();
        }
        let anchor = |cx: &TestAppContext, phase: &str| {
            cx.read(|cx| {
                let f = feed.read(cx);
                let s = f.scroll.read(cx);
                assert!(!s.is_following_tail(), "unexpected tail following {phase}");
                f.visible[s.logical_scroll_top().item_ix].0
            })
        };
        let before = anchor(cx, "after scrolling");
        v.simulate_resize(size(px(240.), px(220.)));
        v.run_until_parked();
        assert_eq!(anchor(cx, "after resize"), before);
        feed.update(cx, |f, cx| f.push(danmu("new"), cx));
        v.run_until_parked();
        assert_eq!(anchor(cx, "after append"), before);
        assert!(cx.read(|cx| feed.read(cx).sliding.is_empty()));
        feed.update(cx, |f, cx| {
            f.set_style(
                DanmuRowOptions {
                    gift_display: false,
                    ..f.options
                },
                1.,
                cx,
            )
        });
        v.run_until_parked();
        assert_eq!(
            anchor(cx, "after hiding gifts"),
            if before % 2 == 0 { before + 1 } else { before },
            "when a gift disappears anchor the next danmu"
        );
        feed.update(cx, |f, cx| {
            f.follow_tail(cx);
            f.push(DisplayMessage::Gift(gift), cx);
            assert_eq!(f.history.len(), MAX_DANMU_COUNT);
            assert_eq!(f.scroll.read(cx).item_count(), f.visible.len());
            f.set_style(
                DanmuRowOptions {
                    gift_display: true,
                    ..f.options
                },
                1.,
                cx,
            );
            assert_eq!(f.scroll.read(cx).item_count(), MAX_DANMU_COUNT);
        });
    }
}
