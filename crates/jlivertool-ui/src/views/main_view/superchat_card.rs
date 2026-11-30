//! Bilibili supplies the header and message colors for each Super Chat tier.
use super::{content_rendering::linked_text, username::username_label};
use crate::theme::Colors;
use gpui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    v_flex, Sizable,
};
use gpui::*;
use jlivertool_core::messages::SuperChatMessage;

const CARD_RADIUS: f32 = 6.;
const BORDER_WIDTH: f32 = 1.;

fn surface(value: &str, fallback: u32) -> Rgba {
    Rgba::try_from(value)
        .unwrap_or_else(|_| rgb(fallback))
        .alpha(1.)
}

/// Pick the more legible of dark text and white on the server-supplied surface.
fn ink(background: Rgba) -> Hsla {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(background.r)
        + 0.7152 * linear(background.g)
        + 0.0722 * linear(background.b);
    if (luminance + 0.05) / (linear(0.2) + 0.05) > 1.05 / (luminance + 0.05) {
        rgb(0x333333).into()
    } else {
        white()
    }
}

pub(in crate::views) fn superchat_card(
    sc: &SuperChatMessage,
    index: usize,
    font_size: f32,
    lite: bool,
    opacity: f32,
    cx: &App,
    extend_menu: impl Fn(PopupMenu) -> PopupMenu + 'static,
) -> Div {
    let header = surface(&sc.background_color, 0xedf5ff);
    let body = surface(&sc.background_bottom_color, 0x2a60b2);
    let backdrop = Rgba::from(Colors::bg_primary());
    let header_fill = header.alpha(opacity);
    let body_fill = body.alpha(opacity);
    let primary = ink(backdrop.blend(header_fill));
    let body_ink = ink(backdrop.blend(body_fill));
    let inset_x = px(if lite { 6. } else { 8. });
    let inset_y = px(if lite { 3. } else { 5. });
    let side = px(font_size * if lite { 1.6 } else { 2. });
    let sent_at = chrono::DateTime::from_timestamp(sc.timestamp, 0).map(|dt| {
        dt.with_timezone(&chrono::Local)
            .format("%m/%d %H:%M")
            .to_string()
    });
    let initial = sc.sender.uname.chars().next().unwrap_or('U').to_string();
    let placeholder = move || {
        div()
            .size(side)
            .rounded_full()
            .bg(body)
            .text_color(ink(body))
            .flex()
            .items_center()
            .justify_center()
            .child(initial.clone())
            .into_any_element()
    };
    let avatar = if sc.sender.face.trim().is_empty() {
        placeholder()
    } else {
        img(sc.sender.face.clone())
            .size(side)
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .with_loading(placeholder.clone())
            .with_fallback(placeholder)
            .into_any_element()
    };
    let message = sc.message.clone();
    // The SC header has its own palette, independent of the application theme.
    // Keep the dots legible even while the dropdown holds its trigger selected.
    let dots = primary.opacity(0.78);
    let more = Button::new(("sc-more", index))
        .debug_selector(|| format!("sc-more-{index}"))
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(dots)
                .hover(primary.opacity(0.08))
                .active(primary.opacity(0.14)),
        )
        .small()
        .compact()
        .child(
            v_flex()
                .gap(px(2.))
                .children((0..3).map(|_| div().size(px(3.)).rounded_full().bg(dots))),
        )
        .accessibility_label("留言操作")
        .tooltip("留言操作")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let message = message.clone();
            extend_menu(
                menu.item(PopupMenuItem::new("复制留言").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(message.clone()));
                })),
            )
        });
    // GPUI's overflow mask is rectangular. Round the header's own fill
    // against the inner edge of the card border.
    let inner_radius = px(CARD_RADIUS - BORDER_WIDTH);
    let header_row = if sc.message.is_empty() {
        h_flex().rounded(inner_radius)
    } else {
        h_flex().rounded_t(inner_radius)
    }
    .w_full()
    .bg(header_fill)
    .px(inset_x)
    .py(inset_y)
    .gap(px(6.))
    .items_center()
    .child(div().size(side).flex_shrink_0().child(avatar))
    .child(
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                h_flex()
                    .line_height(px(font_size * 1.05))
                    .gap(px(6.))
                    .items_center()
                    .overflow_hidden()
                    .child(
                        username_label(("user", index), &sc.sender.uname, None, font_size * 0.85)
                            .min_w_0()
                            .text_color(primary.opacity(0.8))
                            .truncate(),
                    )
                    .children(sent_at.map(|time| {
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_size(px(font_size * 0.75))
                            .text_color(primary.opacity(0.7))
                            .child(time)
                    })),
            )
            .child(
                div()
                    .text_size(px(font_size * 0.95))
                    .line_height(px(font_size * 1.15))
                    .text_color(primary)
                    .child(format!("{}电池", u128::from(sc.price) * 10)),
            ),
    )
    .child(div().flex_shrink_0().self_start().child(more));
    let mut card = v_flex()
        .w_full()
        .rounded(px(CARD_RADIUS))
        .overflow_hidden()
        .border(px(BORDER_WIDTH))
        .border_color(body_fill)
        .child(header_row);
    if !sc.message.is_empty() {
        card = card.child(
            linked_text(
                &sc.message,
                font_size,
                body_ink,
                index,
                HighlightStyle {
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .w_full()
            .bg(body_fill)
            .rounded_b(inner_radius)
            .px(inset_x)
            .py(inset_y)
            .line_height(px(font_size * 1.3)),
        );
    }
    // The virtual list measures this wrapper, including the space between cards.
    div().w_full().px(px(6.)).py(px(3.)).child(card)
}

#[cfg(test)]
mod tests {
    use super::{ink, surface};
    use gpui::{rgb, white, Hsla};

    #[test]
    fn uses_tier_colors_and_handles_missing_or_invalid_values() {
        assert_eq!(surface("#FFCBFF", 0xedf5ff), rgb(0xffcbff));
        assert_eq!(surface("", 0xedf5ff), rgb(0xedf5ff));
        assert_eq!(surface("invalid", 0x2a60b2), rgb(0x2a60b2));
        assert_eq!(ink(rgb(0x2a60b2)), white());
        assert_eq!(ink(rgb(0xedf5ff)), Hsla::from(rgb(0x333333)));
    }
}
