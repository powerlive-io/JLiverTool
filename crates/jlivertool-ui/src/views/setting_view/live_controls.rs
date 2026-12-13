use super::*;

impl SettingView {
    /// Show face auth dialog with QR code
    pub fn show_face_auth_dialog(&mut self, qr_url: String, cx: &mut Context<Self>) {
        self.show_face_auth_dialog = true;
        // Set the QR code data
        self.face_auth_qr_view.update(cx, |view, cx| {
            view.set_data(qr_url, cx);
        });
        cx.notify();
    }

    /// Hide face auth dialog
    pub fn hide_face_auth_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_face_auth_dialog = false;
        self.face_auth_qr_view.update(cx, QrCodeView::clear);
        cx.notify();
    }

    pub fn on_start_live<F>(&mut self, callback: F)
    where
        F: Fn(ActionScope, u64, &mut Window, &mut App) -> bool + Send + Sync + 'static,
    {
        self.on_start_live = Some(Arc::new(callback));
    }

    pub fn on_stop_live<F>(&mut self, callback: F)
    where
        F: Fn(ActionScope, &mut Window, &mut App) -> bool + Send + Sync + 'static,
    {
        self.on_stop_live = Some(Arc::new(callback));
    }

    pub fn set_rtmp_info(&mut self, addr: String, code: String, cx: &mut Context<Self>) {
        self.rtmp_info = Some(RtmpInfo { addr, code });
        cx.notify();
    }

    pub fn set_live_status(&mut self, status: u8, cx: &mut Context<Self>) {
        self.is_live = status == 1;
        if !self.is_live {
            self.clear_rtmp_info(cx);
        }
        cx.notify();
    }

    pub(super) fn clear_rtmp_info(&mut self, cx: &mut Context<Self>) {
        self.rtmp_info = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn live_credentials_visible(&self) -> (bool, bool) {
        (self.rtmp_info.is_some(), self.show_face_auth_dialog)
    }

    pub(super) fn render_live_controls_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on_start_live = self.on_start_live.clone();
        let on_stop_live = self.on_stop_live.clone();
        let rtmp_info = self.rtmp_info.as_ref();
        let scope = self.scope;
        let is_live = self.is_live;

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::SquarePlay, "直播控制"))
                .child(
                    v_flex()
                        .w_full()
                        .gap_4()
                        // Status indicator
                        .child(
                            h_flex()
                                .w_full()
                                .px_4()
                                .py_3()
                                .rounded(px(8.0))
                                .bg(if is_live {
                                    Colors::success().opacity(0.1)
                                } else {
                                    Colors::bg_hover()
                                })
                                .border_1()
                                .border_color(if is_live {
                                    Colors::success().opacity(0.3)
                                } else {
                                    Colors::bg_hover()
                                })
                                .items_center()
                                .gap_3()
                                .child(
                                    // Status dot with pulse effect
                                    div()
                                        .size(px(10.0))
                                        .rounded_full()
                                        .bg(if is_live {
                                            Colors::success()
                                        } else {
                                            Colors::text_muted()
                                        }),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(Colors::text_primary())
                                                .child(if is_live { "直播中" } else { "未开播" }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(Colors::text_muted())
                                                .child(if rtmp_info.is_some() {
                                                    "推流信息已就绪"
                                                } else if is_live {
                                                    "当前直播间正在直播"
                                                } else {
                                                    "点击下方按钮开始直播"
                                                }),
                                        ),
                                ),
                        )
                        // Control buttons
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                // Start button - outlined style when not live, solid when can start
                                .child(
                                    div()
                                        .id("start-live-btn")
                                        .debug_selector(|| "start-live-btn".into())
                                        .flex_1()
                                        .px_4()
                                        .py(px(10.0))
                                        .rounded(px(8.0))
                                        .cursor_pointer()
                                        .border_1()
                                        .when(!is_live, |this| {
                                            this.bg(Colors::accent())
                                                .border_color(Colors::accent())
                                                .hover(|s| s.opacity(0.9))
                                        })
                                        .when(is_live, |this| {
                                            this.bg(gpui::transparent_black())
                                                .border_color(Colors::text_muted().opacity(0.3))
                                                .hover(|s| s.bg(Colors::bg_hover()))
                                        })
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_live {
                                            Colors::text_muted()
                                        } else {
                                            Colors::text_primary()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        // Play icon (circle outline)
                                        .child(
                                            div()
                                                .size(px(16.0))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(if is_live {
                                                    Colors::text_muted()
                                                } else {
                                                    Colors::text_primary()
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    // Inner triangle approximation using a small rotated square
                                                    div()
                                                        .ml(px(1.0))
                                                        .w(px(5.0))
                                                        .h(px(6.0))
                                                        .bg(if is_live {
                                                            Colors::text_muted()
                                                        } else {
                                                            Colors::text_primary()
                                                        }),
                                                ),
                                        )
                                        .child("开始直播")
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            if scope == view.scope && !on_start_live.as_ref().is_some_and(|cb| cb(scope, view.area_id, window, cx)) {
                                                view.finish_action(RoomOperation::StartLive, false, cx);
                                            }
                                        })),
                                )
                                // Stop button - outlined style when live, disabled when not
                                .child(
                                    div()
                                        .id("stop-live-btn")
                                        .flex_1()
                                        .px_4()
                                        .py(px(10.0))
                                        .rounded(px(8.0))
                                        .cursor_pointer()
                                        .border_1()
                                        .when(is_live, |this| {
                                            this.bg(gpui::transparent_black())
                                                .border_color(Colors::error().opacity(0.5))
                                                .text_color(Colors::error())
                                                .hover(|s| s.bg(Colors::error().opacity(0.1)))
                                        })
                                        .when(!is_live, |this| {
                                            this.bg(gpui::transparent_black())
                                                .border_color(Colors::text_muted().opacity(0.3))
                                                .text_color(Colors::text_muted())
                                                .hover(|s| s.bg(Colors::bg_hover()))
                                        })
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        // Stop icon (square)
                                        .child(
                                            div()
                                                .size(px(10.0))
                                                .rounded(px(2.0))
                                                .bg(if is_live {
                                                    Colors::error()
                                                } else {
                                                    Colors::text_muted()
                                                }),
                                        )
                                        .child("停止直播")
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            if scope == view.scope && !on_stop_live.as_ref().is_some_and(|cb| cb(scope, window, cx)) {
                                                view.finish_action(RoomOperation::StopLive, false, cx);
                                            }
                                        })),
                                ),
                        )
                        // RTMP info section - only shown when live
                        .when(rtmp_info.is_some(), |this| {
                            let info = rtmp_info.unwrap();
                            this.child(
                                v_flex()
                                    .w_full()
                                    .mt_1()
                                    .p_4()
                                    .rounded(px(8.0))
                                    .bg(Colors::bg_hover().opacity(0.5))
                                    .gap_4()
                                    // Header
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                // Broadcast icon
                                                div()
                                                    .size(px(16.0))
                                                    .rounded_full()
                                                    .bg(Colors::accent().opacity(0.2))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(
                                                        div()
                                                            .size(px(6.0))
                                                            .rounded_full()
                                                            .bg(Colors::accent()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(Colors::text_primary())
                                                    .child("推流信息"),
                                            ),
                                    )
                                    // Server address
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(Colors::text_muted())
                                                    .child("服务器地址 (RTMP URL)"),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .px_3()
                                                            .py_2()
                                                            .rounded(px(6.0))
                                                            .bg(Colors::bg_primary())
                                                            .border_1()
                                                            .border_color(Colors::bg_hover())
                                                            .text_size(px(11.0))
                                                            .text_color(Colors::text_secondary())
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .child(info.addr.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("copy-rtmp-addr-btn")
                                                            .px_3()
                                                            .py_2()
                                                            .rounded(px(6.0))
                                                            .cursor_pointer()
                                                            .bg(gpui::transparent_black())
                                                            .border_1()
                                                            .border_color(Colors::accent().opacity(0.5))
                                                            .text_color(Colors::accent())
                                                            .hover(|s| s.bg(Colors::accent().opacity(0.1)))
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child("复制")
                                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                                if let Some(info) = view.rtmp_info.as_ref().filter(|_| view.scope == scope) {
                                                                    cx.write_to_clipboard(ClipboardItem::new_string(info.addr.clone()));
                                                                }
                                                            })),
                                                    ),
                                            ),
                                    )
                                    // Stream key
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(Colors::text_muted())
                                                    .child("推流密钥 (Stream Key)"),
                                            )
                                            .child(
                                                h_flex()
                                                    .w_full()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .px_3()
                                                            .py_2()
                                                            .rounded(px(6.0))
                                                            .bg(Colors::bg_primary())
                                                            .border_1()
                                                            .border_color(Colors::bg_hover())
                                                            .text_size(px(11.0))
                                                            .text_color(Colors::text_secondary())
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .child(info.code.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("copy-rtmp-code-btn")
                                                            .px_3()
                                                            .py_2()
                                                            .rounded(px(6.0))
                                                            .cursor_pointer()
                                                            .bg(gpui::transparent_black())
                                                            .border_1()
                                                            .border_color(Colors::accent().opacity(0.5))
                                                            .text_color(Colors::accent())
                                                            .hover(|s| s.bg(Colors::accent().opacity(0.1)))
                                                            .text_size(px(11.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child("复制")
                                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                                if let Some(info) = view.rtmp_info.as_ref().filter(|_| view.scope == scope) {
                                                                    cx.write_to_clipboard(ClipboardItem::new_string(info.code.clone()));
                                                                }
                                                            })),
                                                    ),
                                            ),
                                    ),
                            )
                        }),
                ),
        )
    }
}
