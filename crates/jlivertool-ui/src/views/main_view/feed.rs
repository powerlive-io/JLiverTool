use super::{DanmuListItemView, DanmuRowOptions, DisplayMessage, UserPopupTarget};
use gpui::base::{animation::ease_out_cubic, motion::MotionReveal};
use gpui::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui::*;
#[cfg(not(target_family = "wasm"))]
use jlivertool_core::config::{default_max_danmu_count, DANMU_COUNT_OPTIONS};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
use web_time::{Duration, Instant};

const TAIL_SLIDE: Duration = Duration::from_millis(160);
// A burst should catch up immediately rather than animate a screenful of rows.
const MAX_SLIDING_MESSAGES: usize = 8;

/// The regular window and the dashboard mount the same feed (never both at once).
/// History retains filtered gifts; the scroller only indexes visible messages.
pub(crate) struct DanmuFeed {
    #[cfg(not(target_family = "wasm"))]
    limit: usize,
    history: VecDeque<(usize, Arc<DisplayMessage>)>,
    // Local-only prefix of evicted rows while the reader is away from the tail.
    reading: VecDeque<(usize, Arc<DisplayMessage>)>,
    visible: VecDeque<(usize, Arc<DisplayMessage>)>,
    next_id: usize,
    epoch: u64,
    scroll: Entity<MessageScrollerState>,
    sliding: BTreeMap<usize, Instant>,
    options: DanmuRowOptions,
    opacity: f32,
    popup_target: UserPopupTarget,
}

impl DanmuFeed {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn new(popup_target: UserPopupTarget, cx: &mut Context<Self>) -> Self {
        let feed = Self::with_options(popup_target, Default::default(), cx);
        // Returning by wheel/scrollbar must release the buffer even in a quiet room.
        cx.observe(&feed.scroll, |feed, scroll, cx| {
            if !feed.reading.is_empty() && scroll.read(cx).is_following_tail() {
                feed.trim(cx);
            }
        })
        .detach();
        feed
    }

    pub(super) fn with_options(
        popup_target: UserPopupTarget,
        options: DanmuRowOptions,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            #[cfg(not(target_family = "wasm"))]
            limit: default_max_danmu_count(),
            history: VecDeque::new(),
            reading: VecDeque::new(),
            visible: VecDeque::new(),
            next_id: 0,
            epoch: 0,
            scroll: cx.new(|cx| MessageScrollerState::new(0, cx)),
            sliding: BTreeMap::new(),
            options,
            opacity: 1.,
            popup_target,
        }
    }

    fn shows(&self, message: &DisplayMessage) -> bool {
        self.options.gift_display || !matches!(message, DisplayMessage::Gift(_))
    }

    /// Decide against the *old* viewport, before appending or evicting rows.
    /// Only the tail anchor moves the list; these rows gradually gain height.
    fn reveal_tail(&mut self, ids: impl DoubleEndedIterator<Item = usize>, cx: &App) {
        let scroll = self.scroll.read(cx);
        let top = scroll.logical_scroll_top();
        if cx.reduce_motion()
            || !scroll.is_following_tail()
            || top.item_ix >= self.visible.len()
            || (top.item_ix == 0 && top.offset_in_item <= px(0.))
        {
            return;
        }
        let now = cx.background_executor().now();
        self.sliding
            .extend(ids.rev().take(MAX_SLIDING_MESSAGES).map(|id| (id, now)));
        while self.sliding.len() > MAX_SLIDING_MESSAGES {
            self.sliding.pop_first();
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl DanmuFeed {
    pub(super) fn limit(&self) -> usize {
        self.limit
    }

    pub(super) fn set_limit(&mut self, limit: usize, cx: &mut Context<Self>) {
        let limit = if DANMU_COUNT_OPTIONS.contains(&limit) {
            limit
        } else {
            default_max_danmu_count()
        };
        if self.limit != limit {
            self.limit = limit;
            if self.history.len() < limit && !self.reading.is_empty() {
                self.refill_history();
                // Phone deltas cannot prepend older IDs. Send a full snapshot.
                self.epoch += 1;
            }
            self.trim(cx);
            cx.notify();
        }
    }

    fn refill_history(&mut self) {
        // Only the boundary moves; the desktop's visible rows stay in order.
        while self.history.len() < self.limit {
            let Some(row) = self.reading.pop_back() else {
                break;
            };
            self.history.push_front(row);
        }
    }

    fn trim(&mut self, cx: &mut Context<Self>) {
        // Keep at most one extra window for reading. Splicing just the expired
        // visible prefix preserves the scroller's anchor until that row expires.
        let reading_limit = if self.scroll.read(cx).is_following_tail() {
            0
        } else {
            self.limit
        };
        while self.history.len() > self.limit {
            self.reading.push_back(self.history.pop_front().unwrap());
        }
        let mut removed = 0;
        while self.reading.len() > reading_limit {
            let (id, _) = self.reading.pop_front().unwrap();
            if self.visible.front().is_some_and(|entry| entry.0 == id) {
                self.visible.pop_front();
                removed += 1;
            }
        }
        if removed > 0 {
            self.scroll.update(cx, |s, cx| s.splice(0..removed, 0, cx));
            cx.notify();
        }
    }

    pub(super) fn push(&mut self, message: DisplayMessage, cx: &mut Context<Self>) {
        let entry = (self.next_id, Arc::new(message));
        self.next_id += 1;
        let show = self.shows(&entry.1);
        if show {
            self.reveal_tail(std::iter::once(entry.0), cx);
            self.visible.push_back(entry.clone());
            #[cfg(feature = "live-test")]
            if let Some(timings) = cx.try_global::<super::LiveTimings>() {
                timings.visible.borrow_mut().push(Instant::now());
            }
        }
        self.history.push_back(entry);
        self.trim(cx);
        if show {
            self.scroll.update(cx, |s, cx| s.append(1, cx));
        }
        cx.notify();
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.sliding.clear();
        self.history.clear();
        self.reading.clear();
        self.visible.clear();
        self.scroll.update(cx, |s, cx| s.reset(0, cx));
        cx.notify();
    }

    pub(super) fn follow_tail(&mut self, cx: &mut Context<Self>) {
        self.sliding.clear();
        self.scroll.update(cx, |s, cx| s.scroll_to_end(cx));
        self.trim(cx);
    }

    pub(super) fn is_reading_history(&self, cx: &App) -> bool {
        self.scroll.read(cx).is_scrolled_up()
    }

    pub(super) fn retain(
        &mut self,
        keep: impl Fn(&DisplayMessage) -> bool,
        cx: &mut Context<Self>,
    ) {
        self.reading.retain(|(_, msg)| keep(msg));
        self.history.retain(|(_, msg)| keep(msg));
        self.refill_history();
        self.refilter(cx);
    }
}

impl DanmuFeed {
    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.sliding.clear();
        let state = self.scroll.read(cx);
        let offset = state.logical_scroll_top();
        let anchor = (!state.is_following_tail())
            .then(|| self.visible.get(offset.item_ix).map(|entry| entry.0))
            .flatten();
        self.visible = self
            .reading
            .iter()
            .chain(&self.history)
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
        // The desktop reading position must not change the phone's live window.
        let start = self.reading.back().map_or(0, |(last, _)| {
            self.visible.partition_point(|(id, _)| id <= last)
        });
        super::PanelSnapshot {
            epoch: self.epoch,
            first: self.visible.get(start).map(|(id, _)| *id),
            options: self.options,
            opacity: self.opacity,
            theme,
            rows: self.visible.range(start..).cloned().collect(),
        }
    }

    #[cfg(any(test, target_family = "wasm"))]
    pub(super) fn mirror(
        &mut self,
        snapshot: super::PanelSnapshot,
        active: bool,
        cx: &mut Context<Self>,
    ) {
        let remeasure = self.options != snapshot.options;
        self.options = snapshot.options;
        self.opacity = snapshot.opacity;
        if self.epoch == snapshot.epoch {
            let removed = self
                .visible
                .partition_point(|(id, _)| snapshot.first.is_none_or(|first| *id < first));
            let added = snapshot.rows.len();
            if active && added > 0 && removed < self.visible.len() {
                self.reveal_tail(snapshot.rows.iter().map(|(id, _)| *id), cx);
            }
            self.visible.drain(..removed);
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
        records: Option<super::RecordUpdate>,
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
            self.scroll.update(cx, |s, cx| {
                let mut new_row = |msg| {
                    let id = self.next_id;
                    self.next_id += 1;
                    (id, msg)
                };
                match records {
                    super::RecordUpdate::Reset(rows) => {
                        self.visible = Arc::unwrap_or_clone(rows)
                            .into_iter()
                            .map(new_row)
                            .collect();
                        s.reset(self.visible.len(), cx);
                    }
                    super::RecordUpdate::Edits(edits) => {
                        for edit in edits {
                            let super::RecordEdit {
                                trim,
                                at,
                                remove,
                                insert,
                            } = Arc::unwrap_or_clone(edit);
                            if trim > 0 {
                                self.visible.drain(..trim);
                                s.splice(0..trim, 0, cx);
                            }
                            if remove != 0 || !insert.is_empty() {
                                self.visible.drain(at..at + remove);
                                let mut tail = self.visible.split_off(at);
                                let count = insert.len();
                                self.visible.extend(insert.into_iter().map(&mut new_row));
                                self.visible.append(&mut tail);
                                s.splice(at..at + remove, count, cx);
                            }
                        }
                    }
                }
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
                    feed.popup_target.clone(),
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
        use super::super::{RecordEdit, RecordUpdate};
        let record =
            |kind| Arc::new(super::super::MainView::debug_message(kind, "测试内容").unwrap());
        gifts.update(cx, |view, cx| {
            view.mirror_records(
                Some(RecordUpdate::Reset(Arc::new(vec![
                    record("gift"),
                    record("guard"),
                ]))),
                options,
                1.,
                cx,
            )
        });
        sc.update(cx, |view, cx| {
            view.mirror_records(
                Some(RecordUpdate::Reset(Arc::new(vec![record("sc")]))),
                options,
                1.,
                cx,
            )
        });
        gifts.update(cx, |view, cx| {
            view.mirror_records(None, options, 0.5, cx);
            assert_eq!(view.visible_messages().count(), 2);
            assert!(view.options.gift_display);
            let survivor = view.visible[1].0;
            view.mirror_records(
                Some(RecordUpdate::Edits(vec![
                    Arc::new(RecordEdit {
                        trim: 1,
                        at: 1,
                        remove: 0,
                        insert: vec![record("gift")],
                    }),
                    Arc::new(RecordEdit {
                        trim: 0,
                        at: 1,
                        remove: 1,
                        insert: vec![record("guard")],
                    }),
                ])),
                options,
                0.5,
                cx,
            );
            assert_eq!(view.visible[0].0, survivor);
            assert!(view
                .visible_messages()
                .all(|msg| matches!(msg, DisplayMessage::Guard(_))));
            view.mirror_records(
                Some(RecordUpdate::Edits(vec![Arc::new(RecordEdit {
                    trim: 2,
                    at: 0,
                    remove: 0,
                    insert: vec![],
                })])),
                options,
                0.5,
                cx,
            );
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
            phone.update(cx, |f, cx| f.mirror(snapshot, true, cx));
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
            f.mirror(reset, true, cx);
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
            f.mirror(empty, true, cx);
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
    fn mirrored_tail_reveals_batched_live_rows_but_not_history(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        let sync = |epoch, first, ids: std::ops::Range<usize>, active, cx: &mut TestAppContext| {
            feed.update(cx, |f, cx| {
                f.mirror(
                    super::super::PanelSnapshot {
                        epoch,
                        first: Some(first),
                        options: f.options,
                        opacity: 1.,
                        theme: "dark".into(),
                        rows: ids.map(|id| (id, Arc::new(danmu("hello")))).collect(),
                    },
                    active,
                    cx,
                )
            });
        };
        sync(0, 0, 0..40, true, cx);
        let win = cx.open_window(size(px(320.), px(220.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        assert!(feed.read_with(cx, |f, _| f.sliding.is_empty()));
        let top = |v: &mut VisualTestContext| v.debug_bounds("feed-message-39").unwrap().top();
        let before = top(&mut v);
        sync(0, 2, 40..42, true, cx); // Also evict two rows at the front.
        v.run_until_parked();
        assert_eq!(top(&mut v), before);
        let frame = |v: &mut VisualTestContext, elapsed| {
            v.dispatcher.advance_clock(elapsed);
            v.update(|w, cx| w.simulate_next_frame(cx));
            v.run_until_parked();
        };
        frame(&mut v, TAIL_SLIDE / 3);
        let midway = top(&mut v);
        frame(&mut v, TAIL_SLIDE);
        assert!(before > midway && midway > top(&mut v));

        sync(0, 2, 42..60, true, cx);
        assert_eq!(
            feed.read_with(cx, |f, _| f.sliding.keys().copied().collect::<Vec<_>>()),
            (52..60).collect::<Vec<_>>()
        );
        sync(1, 2, 2..60, true, cx); // A refilter/reset isn't a live arrival.
        v.run_until_parked();
        sync(1, 2, 60..61, false, cx);
        assert!(feed.read_with(cx, |f, _| f.sliding.is_empty()));
        cx.update(|cx| cx.set_reduce_motion(true));
        sync(1, 2, 61..62, true, cx);
        assert!(feed.read_with(cx, |f, _| f.sliding.is_empty()));
        cx.update(|cx| cx.set_reduce_motion(false));
        v.simulate_event(ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(110.))),
            ..Default::default()
        });
        v.run_until_parked();
        let anchor = feed.read_with(cx, |f, cx| f.scroll.read(cx).logical_scroll_top());
        sync(1, 2, 62..64, true, cx);
        v.run_until_parked();
        feed.read_with(cx, |f, cx| {
            assert!(f.sliding.is_empty());
            assert_eq!(f.scroll.read(cx).logical_scroll_top(), anchor);
        });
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
    fn buffered_rows_refill_live_history_after_filtering_and_raising_the_limit(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            f.set_limit(50, cx);
            for _ in 0..50 {
                f.push(danmu("old"), cx);
            }
            f.scroll.update(cx, |s, cx| s.scroll_to_item(10, cx));
            f.push(danmu("remove"), cx);
            for _ in 0..49 {
                f.push(danmu("new"), cx);
            }
            f.retain(
                |m| !matches!(m, DisplayMessage::Danmu(d) if d.content == "remove"),
                cx,
            );
            let before = f.snapshot("dark".into());
            assert_eq!(before.first, Some(49));
            assert_eq!(before.rows.len(), 50);

            f.set_limit(200, cx);
            let mut update = f.snapshot("dark".into());
            update.after(before.epoch, before.rows.last().unwrap().0);
            assert_eq!(update.first, Some(0));
            assert_eq!(
                update.rows.len(),
                99,
                "send the restored prefix to existing viewers"
            );
            f.follow_tail(cx);
            assert_eq!(f.scroll.read(cx).item_count(), 99);
            assert_eq!(f.history.front().unwrap().0, 0);
            assert_eq!(f.history.back().unwrap().0, 99);
        });
    }

    #[gpui::test]
    fn reading_buffer_expires_old_rows_and_releases_on_scroll_to_bottom(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let feed = cx.new(|cx| DanmuFeed::new(Default::default(), cx));
        feed.update(cx, |f, cx| {
            f.set_limit(50, cx);
            for _ in 0..50 {
                f.push(danmu("old"), cx);
            }
        });
        let win = cx.open_window(size(px(320.), px(220.)), |w, cx| {
            Root::new(feed.clone(), w, cx)
        });
        let mut v = VisualTestContext::from_window(win.into(), cx);
        v.run_until_parked();
        let scroll = |v: &mut VisualTestContext, delta| {
            v.simulate_event(ScrollEvent {
                position: point(px(100.), px(100.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            });
            v.run_until_parked();
        };
        scroll(&mut v, 500.);
        feed.update(cx, |f, cx| {
            assert!(f.is_reading_history(cx));
            for _ in 0..500 {
                f.push(danmu("new"), cx);
            }
            assert_eq!((f.reading.len(), f.history.len()), (50, 50));
            assert_eq!(f.visible.front().unwrap().0, 450);
            assert_eq!(f.scroll.read(cx).item_count(), 100);
            assert_eq!(f.scroll.read(cx).logical_scroll_top().item_ix, 0);
            let snapshot = f.snapshot("dark".into());
            assert_eq!(snapshot.first, Some(500));
            assert_eq!(snapshot.rows.len(), 50);
        });
        v.run_until_parked();
        scroll(&mut v, -10000.);
        feed.read_with(cx, |f, cx| {
            assert!(f.scroll.read(cx).is_following_tail());
            assert!(f.reading.is_empty());
            assert_eq!(f.visible.front().unwrap().0, 500);
            assert_eq!(f.scroll.read(cx).item_count(), 50);
        });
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
            for _ in 0..f.limit() / 2 {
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
        let filtered = anchor(cx, "before eviction");
        feed.update(cx, |f, cx| {
            for _ in 0..=f.limit() {
                f.push(danmu("new"), cx);
            }
            assert_eq!(f.reading.len(), f.limit());
            assert_eq!(f.scroll.read(cx).item_count(), f.visible.len());
        });
        v.run_until_parked();
        assert_eq!(anchor(cx, "after eviction"), filtered);
        feed.update(cx, |f, cx| {
            f.follow_tail(cx);
            assert!(f.reading.is_empty());
            f.push(DisplayMessage::Gift(gift), cx);
            assert_eq!(f.history.len(), f.limit());
            assert_eq!(f.scroll.read(cx).item_count(), f.visible.len());
            f.set_style(
                DanmuRowOptions {
                    gift_display: true,
                    ..f.options
                },
                1.,
                cx,
            );
            assert_eq!(f.scroll.read(cx).item_count(), f.limit());
        });
    }
}
