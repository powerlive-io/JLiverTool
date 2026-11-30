//! Shared local gift/guard receipt. Only the records window supplies management actions.
use super::{content_rendering::guard_icon_url, username::username_label};
use crate::theme::Colors;
use gpui::{
    component::{h_flex, v_flex},
    prelude::FluentBuilder,
    *,
};
use jlivertool_core::{
    messages::{GiftMessage, GuardMessage},
    types::{guard_level_name, MedalInfo},
};

#[derive(Clone, Copy)]
pub(in crate::views) enum GiftRecord<'a> {
    Gift(&'a GiftMessage),
    Guard(&'a GuardMessage),
}

impl GiftRecord<'_> {
    /// Bilibili prices are in thousandths of a yuan. A gift price is per
    /// item; the guard event already carries the amount for the purchase.
    pub(in crate::views) fn total_milli_yuan(self) -> u128 {
        match self {
            Self::Gift(g) if g.gift_info.coin_type == "silver" => 0,
            Self::Gift(g) => u128::from(g.gift_info.price) * u128::from(g.num),
            Self::Guard(g) => u128::from(g.price),
        }
    }

    fn price_label(self) -> String {
        if matches!(self, Self::Gift(g) if g.gift_info.coin_type == "silver") {
            return "免费".into();
        }
        let total = self.total_milli_yuan();
        let price = format!("¥{}.{:03}", total / 1000, total % 1000);
        price.trim_end_matches('0').trim_end_matches('.').to_owned()
    }

    pub(in crate::views) fn card(
        self,
        index: usize,
        font_size: f32,
        show_medal: bool,
        opacity: f32,
        actions: Option<AnyElement>,
    ) -> Div {
        let (sender, timestamp, action, name, count, accent, archived) = match self {
            Self::Gift(g) => (
                &g.sender,
                g.timestamp,
                g.action.as_str(),
                g.gift_info.name.as_str(),
                format!("×{}", g.num),
                if Colors::bg_primary().l > 0.5 {
                    rgb(0xa25300).into()
                } else {
                    rgb(0xffac47).into()
                },
                g.archived,
            ),
            Self::Guard(g) => (
                &g.sender,
                g.timestamp,
                "开通了",
                guard_level_name(g.guard_level),
                format!("{}{}", g.num, g.unit),
                Colors::guard_color(g.guard_level),
                g.archived,
            ),
        };
        let time = chrono::DateTime::from_timestamp(timestamp, 0).map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%m/%d %H:%M")
                .to_string()
        });
        let base = Colors::bg_secondary();
        let (background, border, primary, secondary, accent) = if archived {
            let neutral = base.grayscale();
            // Use opaque ink, not a disabled opacity on the entire card:
            // amounts must remain legible and record actions are still available.
            let ink: Hsla = if neutral.l > 0.5 {
                rgb(0x555555)
            } else {
                rgb(0xbcbcbc)
            }
            .into();
            (
                neutral.blend(ink.opacity(0.05)),
                neutral.blend(ink.opacity(0.25)),
                ink,
                ink,
                ink,
            )
        } else {
            let tint = Colors::accent();
            (
                base.blend(tint.opacity(0.14)),
                base.blend(tint.opacity(0.4)),
                Colors::text_primary(),
                Colors::text_secondary(),
                accent,
            )
        };
        let guard_icon = match self {
            Self::Guard(g) => guard_icon_url(g.guard_level),
            Self::Gift(_) => None,
        };
        // The records window uses uniform_list. Keep its rows equal in
        // height, but let long gift names wrap naturally in the live feed.
        let fixed = actions.is_some();
        let identity = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .items_center()
            .overflow_hidden()
            .when(
                show_medal && !sender.medal_info.medal_name.is_empty(),
                |r| r.child(styled_medal_badge(&sender.medal_info, font_size, archived)),
            )
            .child(
                username_label(("gift-user", index), &sender.uname, None, font_size * 0.93)
                    .min_w_0()
                    .truncate()
                    .text_color(primary),
            )
            .children(time.map(|time| {
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(font_size * 0.8))
                    .text_color(secondary)
                    .child(time)
            }));
        let card = v_flex()
            .w_full()
            .px(px(8.))
            .py(px(4.))
            .gap(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(border.opacity(opacity))
            .bg(background.opacity(opacity))
            .text_size(px(font_size))
            .line_height(px(font_size + 3.))
            .when(fixed, |c| c.h(px(52.)).justify_center())
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6.))
                    .items_center()
                    .child(identity)
                    .children(actions),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(secondary)
                                    .child(action.to_owned()),
                            )
                            .when_some(guard_icon, |el, url| {
                                el.child(
                                    img(url)
                                        .grayscale(archived)
                                        .flex_shrink_0()
                                        .size(px(font_size))
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .when(fixed, |el| el.truncate())
                                    .text_color(accent)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.to_owned()),
                            )
                            .child(div().flex_shrink_0().text_color(accent).child(count)),
                    )
                    .when(fixed && archived, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(secondary)
                                .child("已归档"),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(primary)
                            .child(self.price_label()),
                    ),
            );
        div().w_full().px(px(6.)).py(px(3.)).child(card)
    }
}

pub(super) fn medal_badge(medal: &MedalInfo, font_size: f32) -> Div {
    styled_medal_badge(medal, font_size, false)
}

fn styled_medal_badge(medal: &MedalInfo, font_size: f32, grayscale: bool) -> Div {
    let (bg, border) = Colors::medal_colors(medal.medal_level);
    let (bg, border) = if grayscale {
        (bg.grayscale(), border.grayscale())
    } else {
        (bg, border)
    };
    let height = (font_size * 1.2).clamp(14., 20.);
    let text_size = px((font_size * 0.75).clamp(8., 12.));
    h_flex()
        .flex_shrink_0()
        .h(px(height))
        .rounded_sm()
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .child(
            h_flex()
                .h_full()
                .px(px(3.))
                .gap(px(2.))
                .items_center()
                .bg(bg)
                .when_some(guard_icon_url(medal.guard_level), |el, url| {
                    el.child(
                        img(url)
                            .grayscale(grayscale)
                            .size(px(height - 2.))
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .child(
                    div()
                        .text_size(text_size)
                        .text_color(white())
                        .child(medal.medal_name.clone()),
                ),
        )
        .child(
            div()
                .h_full()
                .px(px(3.))
                .min_w(px(height))
                .flex()
                .items_center()
                .justify_center()
                .bg(white())
                .text_size(text_size)
                .text_color(bg.opacity(1.))
                .child(medal.medal_level.to_string()),
        )
}

#[cfg(test)]
mod tests {
    use super::GiftRecord;
    use jlivertool_core::messages::{GiftMessage, GuardMessage};
    use serde_json::json;

    #[test]
    fn shows_the_purchase_total_not_the_unit_price() {
        let mut gift = GiftMessage::from_raw(
            &json!({"data":{
                "uid":1, "uname":"用户A", "giftId":2, "giftName":"粉丝团灯牌",
                "num":10, "price":10, "coin_type":"gold"
            }}),
            1,
        )
        .unwrap();
        assert_eq!(GiftRecord::Gift(&gift).price_label(), "¥0.1");
        gift.gift_info.coin_type = "silver".into();
        assert_eq!(GiftRecord::Gift(&gift).total_milli_yuan(), 0);
        assert_eq!(GiftRecord::Gift(&gift).price_label(), "免费");

        let guard = GuardMessage::from_raw(
            &json!({"data":{
                "uid":1, "username":"用户A", "guard_level":3, "num":2, "unit":"月", "price":276000
            }}),
            1,
        )
        .unwrap();
        assert_eq!(GiftRecord::Guard(&guard).price_label(), "¥276");
    }
}
