//! Render methods for MainView

use super::user_info_card::SelectedUser;
use super::{MainView, UserInfoCard};
use crate::app::UiCommand;
use crate::theme::Colors;
use gpui::assets::IconName;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui::component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};

fn main_titlebar_drag_area(status: impl IntoElement) -> Div {
    #[cfg(target_os = "macos")]
    {
        // TitleBar handles native dragging and the user's preferred double-click action.
        // Keep the toolbar buttons as siblings, outside this gesture target.
        div().debug_selector(|| "titlebar-drag-area".into()).flex_1().child(
            gpui::component::TitleBar::new()
                .h(px(32.0))
                .pl(px(78.0))
                .border_b_0()
                .bg(transparent_black())
                .child(status),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        crate::components::draggable_area()
            .flex_1()
            .h_full()
            .pl(px(12.0))
            .flex()
            .items_center()
            .child(status)
    }
}

fn header_button(id: &'static str, label: &'static str, cx: &App) -> Button {
    let highlight = hsla(0.0, 0.0, 1.0, 0.2);
    Button::new(id)
        .debug_selector(move || id.into())
        .custom(ButtonCustomVariant::new(cx).hover(highlight).active(highlight))
        .size(px(24.0))
        .px_0()
        .rounded(px(4.0))
        .cursor_pointer()
        .accessibility_label(label)
        .tooltip(label)
}

impl MainView {
    fn render_user_info_overlay(
        &self,
        selected: &SelectedUser,
        history: Vec<(String, i64)>,
        opacity: f32,
    ) -> impl IntoElement {
        let state_for_close = self.selected_user.clone();

        div()
            .id("user-info-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(hsla(0.0, 0.0, 0.0, 0.5 * opacity))
            .child(
                div()
                    .relative()
                    .w_full()
                    .max_w(px(300.0))
                    .child(UserInfoCard::render_element(selected, history))
                    .child(
                        div()
                            .id("close-card-btn")
                            .absolute()
                            .top(px(-8.0))
                            .right(px(-8.0))
                            .size(px(24.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(Colors::bg_secondary_with_opacity(opacity))
                            .border_2()
                            .border_color(Colors::border())
                            .hover(|style| style.bg(Colors::error()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(14.0))
                            .text_color(Colors::text_secondary())
                            .child("×")
                            .on_click(move |_, _, cx| {
                                *state_for_close.borrow_mut() = None;
                                cx.refresh_windows();
                            }),
                    ),
            )
    }

    pub(super) fn render_header(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_live = self.live_status == 1;
        let opacity = self.opacity;

        let header_bg = if is_live {
            Colors::live_with_opacity(opacity)
        } else {
            Colors::bg_secondary_with_opacity(opacity)
        };

        let header_text_color = if is_live {
            hsla(0.0, 0.0, 1.0, 1.0)
        } else {
            Colors::text_primary()
        };

        h_flex()
            .w_full()
            .h(px(32.0))
            .items_center()
            .bg(header_bg)
            .child(main_titlebar_drag_area(
                h_flex().gap_2().items_center().when(is_live, |row| {
                    row.child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(header_text_color)
                            .child("LIVE"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(header_text_color)
                            .child(self.online_count.to_string()),
                    )
                }),
            ))
            .child(
                h_flex()
                    .pr_2()
                    .gap_2()
                    .items_center()
                    .child(self.render_pin_button(is_live, cx))
                    .child(self.render_dashboard_button(is_live, cx))
                    .child(self.render_gift_button(is_live, cx))
                    .child(self.render_superchat_button(is_live, cx))
                    .child(self.render_main_menu(is_live, cx)),
            )
    }

    fn render_pin_button(&self, is_live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let is_pinned = self.always_on_top;
        let icon_color = if is_pinned {
            Colors::accent()
        } else if is_live {
            hsla(0.0, 0.0, 1.0, 0.7)
        } else {
            Colors::text_muted()
        };

        let label = if is_pinned { "取消窗口置顶" } else { "窗口置顶" };
        header_button("pin-btn", label, cx)
            .toggled(is_pinned)
            .when(is_pinned, |this| this.bg(hsla(0.0, 0.0, 1.0, 0.1)))
            .on_click(cx.listener(|this, _event, window, cx| {
                this.always_on_top = !this.always_on_top;
                let always_on_top = this.always_on_top;

                crate::platform::set_window_always_on_top(window, always_on_top);

                this.gift_view.update(cx, |view, cx| {
                    view.set_online_query_always_on_top(always_on_top, cx);
                });

                if let Some(handle) = &this.settings_window {
                    let _ = cx.update_window(*handle, |_, win, _| {
                        crate::platform::set_window_always_on_top(win, always_on_top);
                    });
                }
                if let Some(handle) = &this.gift_window {
                    let _ = cx.update_window(*handle, |_, win, _| {
                        crate::platform::set_window_always_on_top(win, always_on_top);
                    });
                }
                if let Some(handle) = &this.superchat_window {
                    let _ = cx.update_window(*handle, |_, win, _| {
                        crate::platform::set_window_always_on_top(win, always_on_top);
                    });
                }
                if let Some(handle) = &this.statistics_window {
                    let _ = cx.update_window(*handle, |_, win, _| {
                        crate::platform::set_window_always_on_top(win, always_on_top);
                    });
                }
                if let Some(handle) = &this.audience_window {
                    let _ = cx.update_window(*handle, |_, win, _| {
                        crate::platform::set_window_always_on_top(win, always_on_top);
                    });
                }
                let _ = this
                    .command_tx
                    .send(UiCommand::UpdateAlwaysOnTop(always_on_top));
                cx.notify();
            }))
            .child(
                div()
                    .size(px(14.0))
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(3.0))
                            .size(px(8.0))
                            .rounded_full()
                            .border_1()
                            .border_color(icon_color)
                            .when(is_pinned, |this| this.bg(icon_color)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(8.0))
                            .left(px(6.0))
                            .w(px(2.0))
                            .h(px(6.0))
                            .bg(icon_color),
                    ),
            )
    }

    fn render_dashboard_button(&self, is_live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dashboard = self.dashboard_view.is_some();
        let icon_color = if is_dashboard {
            Colors::accent()
        } else if is_live {
            hsla(0.0, 0.0, 1.0, 0.7)
        } else {
            Colors::text_muted()
        };

        let label = if is_dashboard { "退出仪表盘模式" } else { "进入仪表盘模式" };
        header_button("dashboard-mode-btn", label, cx)
            .toggled(is_dashboard)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_dashboard_mode(window, cx);
            }))
            .child(
                div()
                    .size(px(14.0))
                    .grid()
                    .grid_cols(2)
                    .gap(px(2.0))
                    .children((0..4).map(move |_| {
                        div()
                            .rounded(px(1.0))
                            .when(is_dashboard, |style| style.bg(icon_color))
                            .when(!is_dashboard, |style| {
                                style.border_1().border_color(icon_color)
                            })
                    })),
            )
    }

    fn render_gift_button(&self, is_live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_color = if is_live {
            hsla(0.0, 0.0, 1.0, 0.7)
        } else {
            Colors::text_muted()
        };

        header_button("gift-window-btn", "礼物窗口", cx)
            .on_click(cx.listener(|this, _event, window, cx| {
                this.open_gift_window(window, cx);
            }))
            .child(
                div()
                    .size(px(14.0))
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(9.0))
                            .border_1()
                            .border_color(icon_color)
                            .rounded_b(px(2.0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(2.0))
                            .left(px(-1.0))
                            .right(px(-1.0))
                            .h(px(3.0))
                            .border_1()
                            .border_color(icon_color)
                            .rounded_t(px(1.0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(5.0))
                            .bottom_0()
                            .left(px(6.0))
                            .w(px(2.0))
                            .bg(icon_color),
                    ),
            )
    }

    fn render_superchat_button(&self, is_live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_color = if is_live {
            hsla(0.0, 0.0, 1.0, 0.7)
        } else {
            Colors::text_muted()
        };

        header_button("sc-window-btn", "醒目留言窗口", cx)
            .on_click(cx.listener(|this, _event, window, cx| {
                this.open_superchat_window(window, cx);
            }))
            .child(
                div()
                    .size(px(14.0))
                    .border_1()
                    .border_color(icon_color)
                    .rounded(px(3.0))
                    .rounded_bl(px(0.0)),
            )
    }

    fn render_main_menu(&self, is_live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_color = if is_live {
            hsla(0.0, 0.0, 1.0, 0.7)
        } else {
            Colors::text_muted()
        };

        let view = cx.entity();
        header_button("main-menu", "主菜单", cx)
            .child(
                v_flex()
                    .gap(px(2.0))
                    .child(div().w(px(12.0)).h(px(2.0)).rounded_sm().bg(icon_color))
                    .child(div().w(px(12.0)).h(px(2.0)).rounded_sm().bg(icon_color))
                    .child(div().w(px(12.0)).h(px(2.0)).rounded_sm().bg(icon_color)),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                let dashboard = view.read(cx).dashboard_view.is_some();
                menu.item(
                    PopupMenuItem::new("观众列表")
                        .icon(IconName::Users)
                        .disabled(dashboard)
                        .on_click(window.listener_for(&view, |this, _, window, cx| {
                            this.open_audience_window(window, cx)
                        })),
                )
                .item(
                    PopupMenuItem::new("数据统计")
                        .icon(IconName::ChartColumn)
                        .disabled(dashboard)
                        .on_click(window.listener_for(&view, |this, _, window, cx| {
                            this.open_statistics_window(window, cx)
                        })),
                )
                .item(
                    PopupMenuItem::new("手机上查看")
                        .icon(IconName::Smartphone)
                        .on_click(window.listener_for(&view, |this, _, window, cx| {
                            this.open_mobile_share(window, cx)
                        })),
                )
                .item(
                    PopupMenuItem::new("设置")
                        .icon(IconName::Settings)
                        .on_click(window.listener_for(&view, |this, _, window, cx| {
                            this.open_settings_window(window, cx)
                        })),
                )
                .separator()
                .item(
                    PopupMenuItem::new("退出")
                        .icon(IconName::LogOut)
                        .on_click(|_, _, cx| cx.quit()),
                )
            })
    }

    fn microphone_button(&self, cx: &App) -> Option<AnyElement> {
        let (session, name, muted) = self.setting_view.read(cx).obs_microphone()?;
        let input = name.to_owned();
        let tx = self.command_tx.clone();
        let action = if muted { "取消静音" } else { "静音" };
        let color = if muted { Colors::error() } else { Colors::text_secondary() };
        let style = ButtonCustomVariant::new(cx)
            .color(if muted { color } else { transparent_black() })
            .foreground(color)
            .hover(Colors::bg_hover())
            .active(Colors::bg_hover());
        Some(
            Button::new("obs-microphone")
                .debug_selector(|| "obs-microphone".into())
                .custom(style)
                .size(px(24.))
                .px_0()
                .rounded(px(4.))
                .cursor_pointer()
                .icon(if muted { IconName::MicOff } else { IconName::Mic })
                .toggled(muted)
                .accessibility_label(format!("静音 OBS 麦克风：{name}"))
                .tooltip(format!("{action}：{name}"))
                .on_click(move |_, _, _| {
                    let _ = tx.send(UiCommand::Obs(jlivertool_core::obs::ObsCommand::SetMuted {
                        session,
                        input: input.clone(),
                        muted: !muted,
                    }));
                })
                .into_any_element(),
        )
    }

    pub(super) fn render_footer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use super::{command_matches, complete_command};

        let opacity = self.opacity;
        let control_height = px(32.);
        let control_radius = px(6.);
        let footer_inset = px(12.);
        let footer_bg = Colors::bg_secondary_with_opacity(opacity);

        struct CommandInputWrapper {
            input: Entity<gpui::component::input::InputState>,
        }

        let state = window.use_keyed_state(
            SharedString::from("command-input-state"),
            cx,
            |window, cx| {
                let input = cx.new(|cx| {
                    gpui::component::input::InputState::new(window, cx)
                        .placeholder("发送弹幕，或输入 / 查看命令")
                });
                CommandInputWrapper { input }
            },
        );

        let input_state = state.read(cx).input.clone();

        if self.input_state.as_ref() != Some(&input_state) {
            let show_popup = self.show_command_popup.clone();
            let selected_idx = self.selected_command_index.clone();
            let pending_cmd = self.pending_command_insert.clone();
            let subscription = cx.subscribe(
                &input_state,
                move |this, input, event: &gpui::component::input::InputEvent, cx| {
                    match event {
                        gpui::component::input::InputEvent::PressEnter { .. } => {
                            let text = input.read(cx).text().to_string();
                            // If popup is showing and user presses enter, select the command
                            if show_popup.get() {
                                let idx = selected_idx.get();
                                if let Some((cmd, _)) = command_matches(&text).nth(idx) {
                                    *pending_cmd.borrow_mut() = Some(complete_command(cmd));
                                    show_popup.set(false);
                                    selected_idx.set(0);
                                    cx.notify();
                                    return;
                                }
                            }

                            this.submit_input(&text, cx);
                        }
                        gpui::component::input::InputEvent::Change => {
                            let text = input.read(cx).text().to_string();
                            // Show popup when text starts with "/" but is not a complete command with args
                            let should_show = text.starts_with('/')
                                && command_matches(&text).any(|(name, _)| name != text);
                            show_popup.set(should_show);
                            selected_idx.set(0);
                            cx.notify();
                        }
                        gpui::component::input::InputEvent::Blur => {
                            // Hide popup when input loses focus
                            show_popup.set(false);
                            selected_idx.set(0);
                            cx.notify();
                        }
                        _ => {}
                    }
                },
            );

            self.input_state = Some(input_state.clone());
            self._input_subscription = Some(subscription);
        }

        // The editor may already contain the next message by the time we render.
        if let Some(submitted) = self.pending_input_clear.take() {
            if input_state.read(cx).text().to_string() == submitted {
                input_state.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }

        // Handle pending command insert
        if let Some(cmd) = self.pending_command_insert.borrow_mut().take() {
            input_state.update(cx, |state, cx| {
                state.set_value(&cmd, window, cx);
            });
        }

        let input_state_for_click = input_state.clone();
        let show_popup = self.show_command_popup.get();
        let selected_idx = self.selected_command_index.get();

        // Get current input text to filter commands
        let current_text = input_state.read(cx).text().to_string();
        let blocked = self.danmu_draft.as_ref().filter(|_| !current_text.trim_start().starts_with('/'));
        let filtered_commands: Vec<_> = command_matches(&current_text).collect();

        // Clone state for popup click handlers
        let input_state_for_popup = input_state.clone();
        let show_popup_state = self.show_command_popup.clone();
        let selected_idx_state = self.selected_command_index.clone();

        // Clone state for key handler
        let show_popup_for_key = self.show_command_popup.clone();
        let selected_idx_for_key = self.selected_command_index.clone();
        let pending_cmd_for_key = self.pending_command_insert.clone();
        let filtered_count = filtered_commands.len();
        let selected_completion = filtered_commands.get(selected_idx).map(|&(cmd, _)| cmd);

        // Paint one continuous backdrop. Two separate translucent fills would
        // reset alpha at the list/footer seam, especially over a bright desktop.
        let overlap = px(28.);
        let feed = self.feed.clone();
        let backdrop = canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let seam = overlap / bounds.size.height;
            let (start, end) = if feed.read(cx).is_reading_history(cx) {
                (0., seam)
            } else {
                // Keep the latest message unobscured; fade within the title row.
                (seam, (overlap + px(28.)) / bounds.size.height)
            };
            window.paint_quad(fill(bounds, linear_gradient(
                180.,
                linear_color_stop(footer_bg.opacity(0.), start),
                linear_color_stop(footer_bg, end),
            )));
        })
        .absolute().top(-overlap).bottom_0().left_0().right_0();

        v_flex()
            .relative()
            .w_full()
            .child(backdrop)
            .child(super::panel::room_status_row(
                &self.room_title,
                self.connected,
                self.microphone_button(cx),
            ))
            .when_some(self.composer_error.or(self.setting_view.read(cx).action_error()), |el, error| {
                el.child(div().px(footer_inset).text_size(px(12.)).text_color(Colors::error()).child(error))
            })
            .when_some(self.danmu_draft.as_ref().filter(|d| d.failed), |el, draft| {
                let request_id = draft.request_id;
                el.child(
                    h_flex().w_full().px(footer_inset).gap_2().text_size(px(12.))
                        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis()
                            .text_color(Colors::error()).child(format!("发送失败：{}", draft.text)))
                        .child(div().id("retry-danmu").debug_selector(|| "retry-danmu".into())
                            .cursor_pointer().text_color(Colors::accent()).child("重试")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.resolve_failed_send(request_id, true, cx);
                            })))
                        .child(div().id("discard-danmu").debug_selector(|| "discard-danmu".into())
                            .cursor_pointer().text_color(Colors::text_secondary()).child("丢弃")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.resolve_failed_send(request_id, false, cx);
                            }))),
                )
            })
            .when(!self.row_options.lite_mode, |el| el.child(
                div()
                    .relative()
                    .w_full()
                    .on_key_down(move |event, _window, cx| {
                        if !show_popup_for_key.get() || filtered_count == 0 {
                            return;
                        }

                        match event.keystroke.key.as_str() {
                            "up" => {
                                let current = selected_idx_for_key.get();
                                if current == 0 {
                                    selected_idx_for_key.set(filtered_count - 1);
                                } else {
                                    selected_idx_for_key.set(current - 1);
                                }
                                cx.stop_propagation();
                                cx.refresh_windows();
                            }
                            "down" => {
                                let current = selected_idx_for_key.get();
                                selected_idx_for_key.set((current + 1) % filtered_count);
                                cx.stop_propagation();
                                cx.refresh_windows();
                            }
                            "escape" => {
                                show_popup_for_key.set(false);
                                selected_idx_for_key.set(0);
                                cx.stop_propagation();
                                cx.refresh_windows();
                            }
                            "tab" => {
                                // Tab also selects the current command
                                if let Some(cmd) = selected_completion {
                                    *pending_cmd_for_key.borrow_mut() = Some(complete_command(cmd));
                                    show_popup_for_key.set(false);
                                    selected_idx_for_key.set(0);
                                    cx.stop_propagation();
                                    cx.refresh_windows();
                                }
                            }
                            _ => {}
                        }
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .px(footer_inset)
                            .pt(px(4.))
                            .pb(footer_inset)
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .h(control_height)
                                    .debug_selector(|| "danmu-composer".into())
                                    .child(gpui::component::input::Input::new(&input_state)
                                        .cleanable(true)
                                        .size_full()
                                        .rounded(control_radius)),
                            )
                            .child(
                                div()
                                    .id("send-btn")
                                    .debug_selector(|| "send-btn".into())
                                    .px_3()
                                    .h(control_height)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(control_radius)
                                    .bg(Colors::accent())
                                    .text_size(px(12.0))
                                    .text_color(Colors::button_text())
                                    .when_some(blocked, |el, draft| {
                                        el.opacity(0.6).child(if draft.failed { "待处理" } else { "发送中…" })
                                    })
                                    .when(blocked.is_none(), |el| {
                                        el.cursor_pointer().hover(|s| s.opacity(0.8)).child("发送")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let text = input_state_for_click.read(cx).text().to_string();
                                                this.submit_input(&text, cx);
                                            }))
                                    }),
                            ),
                    )
                    // Command autocomplete popup
                    .when(show_popup && !filtered_commands.is_empty(), |this| {
                        this.child(
                            div()
                                .absolute()
                                .bottom(relative(1.))
                                .left(footer_inset)
                                .right(footer_inset)
                                .bg(Colors::bg_secondary_with_opacity(opacity))
                                .border_1()
                                .border_color(Colors::border())
                                .rounded(px(6.0))
                                .shadow_lg()
                                .overflow_hidden()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .py_1()
                                        .children(filtered_commands.iter().enumerate().map(|(display_idx, (cmd, desc))| {
                                            let is_selected = display_idx == selected_idx;
                                            let cmd_str = cmd.to_string();
                                            let show_popup_for_item = show_popup_state.clone();
                                            let selected_idx_for_item = selected_idx_state.clone();
                                            let input_for_focus = input_state_for_popup.clone();

                                            div()
                                                .id(SharedString::from(format!("cmd-{}", display_idx)))
                                                .w_full()
                                                .px_3()
                                                .py_2()
                                                .cursor_pointer()
                                                .when(is_selected, |s| s.bg(Colors::bg_hover_with_opacity(opacity)))
                                                .hover(|s| s.bg(Colors::bg_hover_with_opacity(opacity)))
                                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                                    let new_text = complete_command(&cmd_str);
                                                    // Set the value directly since we have window access
                                                    input_for_focus.update(cx, |state, cx| {
                                                        state.set_value(&new_text, window, cx);
                                                    });
                                                    show_popup_for_item.set(false);
                                                    selected_idx_for_item.set(0);
                                                    cx.refresh_windows();
                                                })
                                                .child(
                                                    h_flex()
                                                        .gap_3()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(Colors::accent())
                                                                .child(cmd.to_string()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(12.0))
                                                                .text_color(Colors::text_muted())
                                                                .child(desc.to_string()),
                                                        ),
                                                )
                                        })),
                                ),
                        )
                    }),
            ))
    }


}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.process_events(cx);

        if let Some(always_on_top) = self.pending_always_on_top.take() {
            crate::platform::set_window_always_on_top(window, always_on_top);
        }

        // Check if tray toggled click-through mode
        if self.pending_click_through.swap(false, std::sync::atomic::Ordering::Relaxed) {
            // Read the actual state from tray manager
            let click_through = self
                .tray_manager
                .as_ref()
                .map(|t| t.lock().click_through_enabled())
                .unwrap_or(false);
            self.click_through = click_through;
            // Apply to all secondary windows
            for handle in [self.gift_window, self.superchat_window].into_iter().flatten() {
                let _ = cx.update_window(handle, |_, win, _cx| {
                    crate::platform::set_window_click_through(win, click_through);
                });
            }
        }

        // Check if tray requested to open settings
        // Use cx.spawn to defer window opening to after render completes
        // Opening a window during render causes segfault due to GPUI global state modification
        if self.pending_open_settings.swap(false, std::sync::atomic::Ordering::Relaxed) {
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                // Small delay to ensure render is complete
                cx.background_executor().timer(std::time::Duration::from_millis(1)).await;
                let _ = cx.update(|cx| {
                    let _ = this.update(cx, |view, cx| {
                        view.open_settings_window_deferred(cx);
                    });
                });
            })
            .detach();
        }

        let bounds = window.bounds();
        let current_bounds = (
            f32::from(bounds.origin.x) as i32,
            f32::from(bounds.origin.y) as i32,
            f32::from(bounds.size.width) as u32,
            f32::from(bounds.size.height) as u32,
        );
        if !window.is_maximized() {
            let window_type = if self.dashboard_view.is_some() {
                self.dashboard_window_size = Some((current_bounds.2, current_bounds.3));
                jlivertool_core::types::WindowType::Dashboard
            } else {
                self.regular_window_size = Some((current_bounds.2, current_bounds.3));
                jlivertool_core::types::WindowType::Main
            };
            if self.last_saved_bounds != Some(current_bounds) {
                self.last_saved_bounds = Some(current_bounds);
                let _ = self.command_tx.send(UiCommand::SaveWindowBounds {
                    window_type,
                    x: current_bounds.0,
                    y: current_bounds.1,
                    width: current_bounds.2,
                    height: current_bounds.3,
                });
            }
        }

        {
            let mut selected = self.selected_user.borrow_mut();
            if let Some(ref mut user) = *selected {
                if user.fetched_info.is_none() && !user.fetch_requested {
                    user.fetch_requested = true;
                    let uid = user.sender.uid;
                    let _ = self.command_tx.send(UiCommand::FetchUserInfo { uid });
                }
            }
        }

        let opacity = self.opacity;
        let selected_user = self.selected_user.borrow().clone();
        let danmu_history: Vec<(String, i64)> = if let Some(ref selected) = selected_user {
            if let (Some(db), Some(room)) = (&self.database, &self.room) {
                db.get_danmus_by_user(room.real_id(), selected.sender.uid, 50)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        if let Some(dashboard) = self.dashboard_view.clone() {
            return v_flex()
                .size_full()
                .bg(Colors::bg_primary_with_opacity(opacity))
                .text_color(Colors::text_primary())
                .child(self.render_header(window, cx))
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .overflow_hidden()
                        .child(dashboard),
                )
                .when_some(selected_user.clone(), |this, selected| {
                    this.child(self.render_user_info_overlay(
                        &selected,
                        danmu_history.clone(),
                        opacity,
                    ))
                })
                .child(self.update_dialog.clone())
                .into_any_element();
        }

        v_flex()
            .size_full()
            .bg(Colors::bg_primary_with_opacity(opacity))
            .text_color(Colors::text_primary())
            .child(self.render_header(window, cx))
            .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(self.feed.clone()))
            .child(self.render_footer(window, cx))
            .when_some(selected_user, |this, selected| {
                this.child(self.render_user_info_overlay(&selected, danmu_history, opacity))
            })
            .child(self.update_dialog.clone())
            .into_any_element()
    }
}
