//! Danmu list item view
//!
//! This module contains the unified view for rendering different types of
//! messages in the danmu list (danmu, interact, entry effect, gift, guard, superchat).

use super::content_rendering::{
    first_line, guard_icon_url, guard_level_name, render_content_with_links, DanmuRowOptions,
    DisplayMessage,
};
use super::emoji_image::emoji_image;
use super::user_info_card::{SelectedUser, SelectedUserState};
use super::username::username_label;
use crate::theme::Colors;
use gpui::component::h_flex;
use gpui::*;
use jlivertool_core::messages::{
    DanmuMessage, EntryEffectMessage, GiftMessage, GuardMessage, InteractMessage,
};

/// Unified view for rendering any display message type
pub(super) struct DanmuListItemView<'a> {
    message: &'a DisplayMessage,
    index: usize,
    font_size: f32,
    lite_mode: bool,
    medal_display: bool,
    opacity: f32,
    selected_user: SelectedUserState,
}

impl<'a> DanmuListItemView<'a> {
    pub fn new(
        message: &'a DisplayMessage,
        index: usize,
        options: DanmuRowOptions,
        opacity: f32,
        selected_user: SelectedUserState,
    ) -> Self {
        Self {
            message,
            index,
            font_size: options.font_size,
            lite_mode: options.lite_mode,
            medal_display: options.medal_display,
            opacity,
            selected_user,
        }
    }

    fn row_height(&self) -> f32 {
        if self.lite_mode {
            self.font_size + 4.0
        } else {
            self.font_size + 8.0
        }
    }

    fn username(&self, name: &str, size: f32) -> Stateful<Div> {
        username_label(("user", self.index), name, None, size)
    }

    fn render_danmu_prefix(&self, danmu: &DanmuMessage) -> Div {
        let font_size = self.font_size;
        let lite_mode = self.lite_mode;
        let row_height = self.row_height();
        let sender = &danmu.sender;
        let medal = &sender.medal_info;
        let show_medal = self.medal_display && !medal.medal_name.is_empty() && medal.is_lighted;

        let mut el = h_flex()
            .w_full()
            .min_h(px(row_height))
            .flex_wrap()
            .gap_1()
            .line_height(px(row_height))
            .items_start()
            .overflow_hidden();

        // Medal badge
        if show_medal && !lite_mode {
            let (medal_bg, medal_border) = Colors::medal_colors(medal.medal_level);
            let guard_level = medal.guard_level;
            let medal_height = (font_size * 1.2).clamp(14.0, 20.0);
            let medal_font_size = (font_size * 0.75).clamp(8.0, 12.0);

            let mut medal_name_el = h_flex()
                .h_full()
                .px(px(3.0))
                .gap(px(2.0))
                .items_center()
                .bg(medal_bg);

            if let Some(icon_url) = guard_icon_url(guard_level) {
                medal_name_el = medal_name_el.child(
                    img(icon_url)
                        .size(px(medal_height - 2.0))
                        .object_fit(ObjectFit::Contain),
                );
            }

            medal_name_el = medal_name_el.child(
                div()
                    .text_size(px(medal_font_size))
                    .text_color(gpui::white())
                    .child(medal.medal_name.clone()),
            );

            el = el.child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(medal_height))
                    .mt(px((row_height - medal_height) / 2.))
                    .rounded_sm()
                    .border_1()
                    .border_color(medal_border)
                    .overflow_hidden()
                    .child(medal_name_el)
                    .child(
                        div()
                            .h_full()
                            .px(px(3.0))
                            .min_w(px(medal_height))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(gpui::white())
                            .text_size(px(medal_font_size))
                            .text_color(medal_bg.opacity(1.0))
                            .child(medal.medal_level.to_string()),
                    ),
            );
        }

        // Username
        let username_color = if danmu.is_special {
            Colors::warning()
        } else {
            Colors::accent()
        };

        let name = username_label(
            ("user", self.index),
            &sender.uname,
            (!lite_mode).then(|| format!("{}:", sender.uname)),
            font_size,
        );
        let selected_user = self.selected_user.clone();
        let sender = sender.clone();
        el = el.child(
            name.text_color(username_color)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    *selected_user.borrow_mut() = Some(SelectedUser {
                        sender: sender.clone(),
                        fetched_info: None,
                        fetch_requested: false,
                    });
                    cx.refresh_windows();
                }),
        );
        if lite_mode {
            el = el.child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_muted())
                    .child(":"),
            );
        } else if let Some(reply) = &danmu.reply_uname {
            el = el.child(
                username_label(
                    ("reply", self.index),
                    reply,
                    Some(format!("@{reply}")),
                    font_size,
                )
                .text_color(Colors::text_muted()),
            );
        }
        if danmu.is_mirror {
            el = el.child(
                div()
                    .text_size(px(self.font_size * 0.8))
                    .text_color(Colors::text_muted())
                    .child("[跨房]"),
            );
        }
        el
    }

    fn render_danmu(
        &self,
        danmu: &DanmuMessage,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let gap = window.rem_size() * 0.25; // gap_1 between the prefix and the text
        let inset = if self.lite_mode { gap } else { gap * 2. };
        let mut row = gpui::component::v_flex()
            .w_full()
            .px(inset)
            .line_height(px(self.row_height()))
            .rounded_sm()
            .hover(|s| s.bg(Colors::bg_hover_with_opacity(self.opacity)));
        let mut el = self.render_danmu_prefix(danmu);
        if let Some(emoji) = danmu
            .emoji_content
            .as_ref()
            .filter(|emoji| !emoji.url.is_empty())
        {
            return row.child(
                el.child(
                    div()
                        .debug_selector(|| format!("feed-emoji-{}", self.index))
                        .flex_shrink_0()
                        .py(px(1.))
                        .child(emoji_image(emoji.url.clone(), self.row_height() - 2.)),
                ),
            );
        }
        // Only the first line shares space with the badge and interactive names.
        // Measure their actual elements, including icons, gaps and font fallback.
        let prefix = self
            .render_danmu_prefix(danmu)
            .w_auto()
            .into_any_element()
            .layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            );
        let (head, tail) = first_line(
            &danmu.content,
            px(self.font_size),
            width - inset * 2. - prefix.width - gap,
            window,
        );
        let text = |part: &str| {
            render_content_with_links(part, self.font_size, Colors::text_primary(), self.index)
        };
        if !head.is_empty() {
            el = el.child(text(head).whitespace_nowrap());
        }
        row = row.child(el);
        if let Some(tail) = tail {
            row = row.child(
                text(tail)
                    .id(("continuation", self.index))
                    .w_full()
                    .debug_selector(|| format!("danmu-continuation-{}", self.index)),
            );
        }
        row
    }

    fn render_interact(&self, interact: &InteractMessage) -> Div {
        let font_size = self.font_size;
        let lite_mode = self.lite_mode;
        let opacity = self.opacity;
        let row_height = self.row_height();

        let action_text = if interact.action == 2 {
            "关注了直播间"
        } else {
            "进入了直播间"
        };

        let mut el = h_flex()
            .w_full()
            .min_h(px(row_height))
            .flex_wrap()
            .gap_1()
            .items_center()
            .rounded_sm()
            .hover(|s| s.bg(Colors::bg_hover_with_opacity(opacity)))
            .overflow_hidden();

        if lite_mode {
            el = el.px_1();
        } else {
            el = el.px_2();
        }

        el = el
            .child(
                self.username(&interact.sender.uname, font_size)
                    .text_color(Colors::text_muted()),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_muted())
                    .child(action_text),
            );

        el
    }

    fn render_entry_effect(&self, entry: &EntryEffectMessage) -> Div {
        let font_size = self.font_size;
        let lite_mode = self.lite_mode;
        let opacity = self.opacity;
        let row_height = self.row_height();

        let privilege_type = entry.privilege_type;
        let level_name = guard_level_name(privilege_type);
        let icon_size = (font_size * 1.2).clamp(14.0, 20.0);

        // Golden color #EDB83F
        let entry_color = hsla(42.0 / 360.0, 0.85, 0.59, 1.0);

        let mut el = h_flex()
            .w_full()
            .min_h(px(row_height))
            .flex_wrap()
            .gap_1()
            .items_center()
            .rounded_sm()
            .border_l_2()
            .border_color(entry_color)
            .hover(|s| s.bg(Colors::bg_hover_with_opacity(opacity)))
            .overflow_hidden();

        if lite_mode {
            el = el.px_1();
        } else {
            el = el.px_2();
        }

        if let Some(icon_url) = guard_icon_url(privilege_type) {
            el = el.child(
                img(icon_url)
                    .size(px(icon_size))
                    .object_fit(ObjectFit::Contain),
            );
        }

        el = el.text_size(px(font_size)).text_color(entry_color);
        if !level_name.is_empty() {
            el = el.child(level_name);
        }
        el.child(self.username(&entry.sender.uname, font_size))
            .child("进入直播间")
    }

    fn render_gift(&self, gift: &GiftMessage) -> Div {
        let font_size = self.font_size;
        let lite_mode = self.lite_mode;
        let opacity = self.opacity;
        let row_height = self.row_height();

        let is_paid = gift.gift_info.coin_type != "silver";
        let price_text = if is_paid {
            format!("¥{:.2}", gift.gift_info.price as f64 / 1000.0)
        } else {
            "免费".to_string()
        };

        // Golden color #EDB83F for paid gifts, secondary for free
        let gift_color = if is_paid {
            hsla(42.0 / 360.0, 0.85, 0.59, 1.0)
        } else {
            Colors::text_secondary()
        };

        let mut el = h_flex()
            .w_full()
            .min_h(px(row_height))
            .flex_wrap()
            .gap_1()
            .items_center()
            .rounded_sm()
            .border_l_2()
            .border_t_1()
            .border_b_1()
            .border_color(gift_color)
            .hover(|s| s.bg(Colors::bg_hover_with_opacity(opacity)))
            .overflow_hidden();

        if lite_mode {
            el = el.px_1();
        } else {
            el = el.px_2();
        }

        el = el
            .child(
                self.username(&gift.sender.uname, font_size)
                    .text_color(Colors::text_secondary()),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_secondary())
                    .child(gift.action.clone()),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gift_color)
                    .child(gift.gift_info.name.clone()),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_secondary())
                    .child(format!("x{}", gift.num)),
            );

        if !lite_mode && is_paid {
            el = el.child(
                div()
                    .text_size(px(font_size * 0.9))
                    .text_color(gift_color)
                    .child(price_text),
            );
        }

        el
    }

    fn render_guard(&self, guard: &GuardMessage) -> Div {
        let font_size = self.font_size;
        let lite_mode = self.lite_mode;
        let row_height = self.row_height();

        let guard_name = guard_level_name(guard.guard_level);
        let price_text = format!("¥{:.2}", guard.price as f64 / 1000.0);
        let icon_size = (font_size * 1.2).clamp(14.0, 20.0);

        // Golden color #EDB83F for guard messages
        let guard_color = hsla(42.0 / 360.0, 0.85, 0.59, 1.0);

        let mut el = h_flex()
            .w_full()
            .min_h(px(row_height))
            .flex_wrap()
            .gap_1()
            .items_center()
            .rounded_sm()
            .border_l_2()
            .border_color(guard_color)
            .bg(guard_color.opacity(0.1))
            .hover(|s| s.bg(guard_color.opacity(0.15)))
            .overflow_hidden();

        if lite_mode {
            el = el.px_1();
        } else {
            el = el.px_2();
        }

        if let Some(icon_url) = guard_icon_url(guard.guard_level) {
            el = el.child(
                img(icon_url)
                    .size(px(icon_size))
                    .object_fit(ObjectFit::Contain),
            );
        }

        el = el
            .child(
                self.username(&guard.sender.uname, font_size)
                    .font_weight(FontWeight::BOLD)
                    .text_color(guard_color),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_secondary())
                    .child("开通了"),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .font_weight(FontWeight::BOLD)
                    .text_color(guard_color)
                    .child(guard_name),
            )
            .child(
                div()
                    .text_size(px(font_size))
                    .text_color(Colors::text_secondary())
                    .child(format!("{}{}", guard.num, guard.unit)),
            );

        if !lite_mode {
            el = el.child(
                div()
                    .text_size(px(font_size * 0.9))
                    .font_weight(FontWeight::BOLD)
                    .text_color(guard_color)
                    .child(price_text),
            );
        }

        el
    }

    pub fn render_element(&self, width: Pixels, window: &mut Window, cx: &mut App) -> Div {
        match self.message {
            DisplayMessage::Danmu(m) => self.render_danmu(m, width, window, cx),
            DisplayMessage::Interact(m) => self.render_interact(m),
            DisplayMessage::EntryEffect(m) => self.render_entry_effect(m),
            DisplayMessage::Gift(m) => self.render_gift(m),
            DisplayMessage::Guard(m) => self.render_guard(m),
            DisplayMessage::SuperChat(m) => super::superchat_card(
                m,
                self.index,
                self.font_size,
                self.lite_mode,
                cx,
                |menu| menu,
            ),
        }
    }
}
