use super::SettingView;
use crate::theme::{self, Colors, ThemeColors, THEMES};
use gpui::component::{h_flex, v_flex};
use gpui::prelude::FluentBuilder;
use gpui::*;

impl SettingView {
    pub(super) fn render_theme_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = theme::theme_preset(&self.settings.read().theme).id;
        h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .tab_group()
            .children(THEMES.iter().enumerate().map(|(index, preset)| {
                let palette = (preset.colors)();
                let (r, g, b) = palette.gift_bg;
                let is_selected = selected == preset.id;
                v_flex()
                    .id(("theme", index))
                    .debug_selector(move || format!("theme-{}", preset.id))
                    .role(Role::RadioButton)
                    .aria_label(preset.label)
                    .aria_toggled(is_selected.into())
                    .tab_index(index as isize)
                    .w(px(122.))
                    .p(px(8.))
                    .gap(px(5.))
                    .rounded(px(10.))
                    .border_2()
                    .border_color(if is_selected {
                        Colors::accent()
                    } else {
                        palette.border.opacity(0.45)
                    })
                    .bg(theme::rgb_to_hsla(r, g, b))
                    .cursor_pointer()
                    .when(!is_selected, |card| {
                        card.hover(|s| s.border_color(Colors::accent()))
                    })
                    .focus_visible(|s| s.border_color(Colors::text_primary()))
                    .child(preview_window(&palette))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .text_size(px(12.))
                            .text_color(palette.font_color)
                            .child(preset.label)
                            .when(is_selected, |row| row.child("✓")),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.write().theme = preset.id.into();
                        theme::set_theme(preset.id);
                        theme::update_gpui_component_theme(cx);
                        if let Some(callback) = &this.on_theme_change {
                            callback(preset.id.into(), window, cx);
                        }
                        cx.notify();
                    }))
            }))
    }
}

fn stroke(width: f32, color: Hsla) -> Div {
    div().w(px(width)).h(px(3.)).rounded_full().bg(color)
}

fn preview_window(palette: &ThemeColors) -> impl IntoElement {
    let (r, g, b) = palette.main_bg;
    let message = palette.font_color.opacity(0.58);
    v_flex()
        .w_full()
        .overflow_hidden()
        .rounded(px(5.))
        .border_1()
        .border_color(palette.border)
        .bg(theme::rgb_to_hsla(r, g, b))
        .child(
            h_flex()
                .w_full()
                .h(px(11.))
                .px(px(5.))
                .gap(px(3.))
                .bg(palette.titlebar_bg)
                .child(div().size(px(4.)).rounded_full().bg(palette.live_color))
                .child(stroke(18., palette.titlebar_text.opacity(0.7))),
        )
        .child(
            v_flex()
                .w_full()
                .p(px(6.))
                .gap(px(4.))
                .children([(18., 35.), (23., 46.), (15., 26.)].map(|(name, body)| {
                    h_flex()
                        .gap(px(3.))
                        .child(stroke(name, palette.uname_color))
                        .child(stroke(body, message))
                }))
                .child(
                    h_flex()
                        .w_full()
                        .h(px(9.))
                        .px(px(2.))
                        .justify_end()
                        .rounded_full()
                        .border_1()
                        .border_color(palette.border)
                        .child(div().size(px(4.)).rounded_full().bg(palette.uname_color)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::SettingView;
    use crate::views::setting_view::SettingsTab;
    use gpui::{px, size, AppContext, Modifiers, TestAppContext};
    use std::sync::mpsc;

    #[gpui::test]
    fn preview_cards_wrap_and_apply_their_theme(cx: &mut TestAppContext) {
        cx.update(gpui::component::init);
        let (tx, rx) = mpsc::channel();
        let view = cx.new(|cx| {
            let mut view = SettingView::new(cx);
            view.active_tab = SettingsTab::Appearance as usize;
            view.on_theme_change(move |id, _, _| tx.send(id).unwrap());
            view
        });
        let (_, window) =
            cx.add_window_view(|window, cx| gpui::component::Root::new(view.clone(), window, cx));
        window.simulate_resize(size(px(700.), px(1100.)));
        window.run_until_parked();
        let first = window.debug_bounds("theme-light").unwrap();
        let last = window.debug_bounds("theme-night-pine").unwrap();
        assert!(last.top() >= first.bottom());
        for selector in [
            "theme-sea-salt",
            "theme-sakura",
            "theme-night-pine",
            "theme-dark",
        ] {
            let id = selector.strip_prefix("theme-").unwrap();
            let card = window.debug_bounds(selector).unwrap();
            assert!(card.left() >= first.left() && card.right() <= px(700.));
            window.simulate_click(card.center(), Modifiers::default());
            window.run_until_parked();
            assert_eq!(rx.try_recv().unwrap(), id);
            view.read_with(window, |view, _| assert_eq!(view.settings.read().theme, id));
        }
    }
}
