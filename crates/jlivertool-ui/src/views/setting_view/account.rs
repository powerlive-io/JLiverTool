use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

impl SettingView {
    pub(crate) fn set_login_commands(&mut self, commands: mpsc::Sender<UiCommand>) {
        self.login_commands = Some(commands);
    }

    /// Update login status
    pub fn set_login_status(
        &mut self,
        login: u64,
        logged_in: bool,
        user_info: Option<UserInfoData>,
        cx: &mut Context<Self>,
    ) {
        self.scope.login = login;
        self.action_error = None;
        self.hide_face_auth_dialog(cx);
        self.clear_rtmp_info(cx);
        self.account.logged_in = logged_in;
        self.account.user_info = user_info;
        self.account.persistence_failed = false;
        // Startup verification can restore a session during a scan. Keep it as
        // the fallback on cancel, without cancelling the user's newer request.
        if logged_in && self.account.qr_status == Some(QrCodeStatus::Success) {
            self.account.qr_status = None;
        }
        cx.notify();
    }

    pub(crate) fn set_login_persistence(&mut self, saved: bool, cx: &mut Context<Self>) {
        self.account.persistence_failed = !saved;
        cx.notify();
    }

    fn send_login_command(&self, command: UiCommand) -> bool {
        self.login_commands
            .as_ref()
            .is_some_and(|tx| tx.send(command).is_ok())
    }

    fn start_qr_login(&mut self, cx: &mut Context<Self>) {
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
        if self.account.qr_request_id.is_some()
            || (self.account.logged_in && self.account.qr_status.is_none())
            || self.account.qr_status == Some(QrCodeStatus::Success)
        {
            return;
        }
        let request_id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        let command = if let Some(previous_id) = self.account.qr_retry_id.take() {
            self.account.qr_status = Some(QrCodeStatus::Verifying);
            UiCommand::RetryQrVerification { previous_id, request_id }
        } else {
            self.account.qr_status = None;
            UiCommand::RequestQrLogin { request_id }
        };
        if self.send_login_command(command) {
            self.account.qr_request_id = Some(request_id);
        } else {
            self.account.qr_status = Some(QrCodeStatus::Error);
        }
        cx.notify();
    }

    fn clear_qr_login(&mut self, cx: &mut Context<Self>) {
        let request_id = self.account.qr_request_id.take().or(self.account.qr_retry_id.take());
        if let Some(request_id) = request_id {
            self.send_login_command(UiCommand::CancelQrLogin { request_id });
        }
        self.account.qr_status = None;
        self.qr_code_view.update(cx, QrCodeView::clear);
    }

    pub(crate) fn set_qr_code(&mut self, request_id: u64, url: String, cx: &mut Context<Self>) {
        if self.account.qr_request_id != Some(request_id) {
            return;
        }
        self.qr_code_view
            .update(cx, |view, cx| view.set_data(url, cx));
        self.account.qr_status = Some(QrCodeStatus::NeedScan);
        cx.notify();
    }

    pub(crate) fn set_qr_status(
        &mut self,
        request_id: u64,
        status: QrCodeStatus,
        cx: &mut Context<Self>,
    ) {
        if self.account.qr_request_id != Some(request_id) {
            return;
        }
        if !matches!(status, QrCodeStatus::NeedScan | QrCodeStatus::NeedConfirm) {
            self.qr_code_view.update(cx, QrCodeView::clear);
            if status != QrCodeStatus::Verifying {
                self.account.qr_request_id = None;
                self.account.qr_retry_id =
                    (status == QrCodeStatus::VerificationUnavailable).then_some(request_id);
            }
        }
        self.account.qr_status = Some(status);
        if status == QrCodeStatus::Success
            && !self.send_login_command(UiCommand::ConfirmQrLogin { request_id })
        {
            self.account.qr_status = Some(QrCodeStatus::Error);
        }
        cx.notify();
    }

    pub(super) fn render_account_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let account = &self.account;
        let show_qr = account.qr_request_id.is_some() || account.qr_status.is_some();

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::CircleUser, "账号设置"))
                .when(account.persistence_failed, |section| {
                    let login = self.scope.login;
                    let (message, retry) = if account.logged_in {
                        ("已登录，但未能保存登录信息。重启后可能恢复旧账号或需要重新登录。", "重试保存")
                    } else {
                        ("已在本机退出，但未能清除磁盘上的登录信息。重启后可能自动登录。", "重试清除")
                    };
                    section.child(
                        h_flex()
                            .gap_2()
                            .text_size(px(12.0))
                            .child(div().flex_1().text_color(Colors::warning()).child(message))
                            .child(
                                div()
                                    .id("retry-login-persistence")
                                    .debug_selector(|| "retry-login-persistence".into())
                                    .cursor_pointer()
                                    .text_color(Colors::accent())
                                    .child(retry)
                                    .on_click(cx.listener(move |view, _, _, _| {
                                        view.send_login_command(UiCommand::RetryLoginPersistence { login });
                                    })),
                            ),
                    )
                })
                .child(if account.logged_in && !show_qr {
                // Logged in state
                let user_info = account.user_info.clone();

                h_flex()
                    .w_full()
                    .py_3()
                    .gap_4()
                    .items_center()
                    // User avatar
                    .child({
                        let avatar_url = user_info.as_ref().and_then(|u| {
                            if u.face.is_empty() {
                                None
                            } else {
                                Some(u.face.clone())
                            }
                        });

                        if let Some(url) = avatar_url {
                            img(url)
                                .size(px(56.0))
                                .rounded_full()
                                .object_fit(gpui::ObjectFit::Cover)
                                .into_any_element()
                        } else {
                            // Fallback to initial letter
                            div()
                                .size(px(56.0))
                                .rounded_full()
                                .bg(Colors::accent())
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(24.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(Colors::text_primary())
                                .child(
                                    user_info
                                        .as_ref()
                                        .map(|u| u.name.chars().next().unwrap_or('?').to_string())
                                        .unwrap_or_else(|| "?".to_string()),
                                )
                                .into_any_element()
                        }
                    })
                    // User info
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Colors::text_primary())
                                    .child(
                                        user_info
                                            .as_ref()
                                            .map(|u| u.name.clone())
                                            .unwrap_or_else(|| "用户".to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(Colors::text_muted())
                                    .child(format!(
                                        "UID: {}",
                                        user_info.as_ref().map(|u| u.mid).unwrap_or(0)
                                    )),
                            )
                            .child(
                                div()
                                    .id("logout-link")
                                    .debug_selector(|| "logout-link".into())
                                    .text_size(px(12.0))
                                    .text_color(Colors::accent())
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(Colors::error()))
                                    .child("注销登录")
                                    .on_click(cx.listener(|view, _, _, _| {
                                        view.send_login_command(UiCommand::RequestLogout);
                                    })),
                            ),
                    )
                    .into_any_element()
            } else if show_qr {
                // QR code scanning state
                let request_id = account.qr_request_id.or(account.qr_retry_id);
                let status_text = match account.qr_status {
                    Some(QrCodeStatus::NeedScan) => "请使用 bilibili App 扫描二维码",
                    Some(QrCodeStatus::NeedConfirm) => "已扫码，请在手机上确认登录",
                    Some(QrCodeStatus::Verifying) => "正在验证登录状态...",
                    Some(QrCodeStatus::Rejected) => "登录已失效或账号不匹配，请重新扫码",
                    Some(QrCodeStatus::VerificationUnavailable) => "暂时无法验证登录状态，请检查网络后重试",
                    Some(QrCodeStatus::Success) => "登录成功！",
                    Some(QrCodeStatus::Expired) => "二维码已过期，请重新获取",
                    Some(QrCodeStatus::Error) => "登录出错，请重试",
                    None => "正在生成二维码...",
                };

                let can_retry = matches!(account.qr_status, Some(
                    QrCodeStatus::Expired | QrCodeStatus::Error | QrCodeStatus::Rejected
                    | QrCodeStatus::VerificationUnavailable
                ));
                let status_color = match account.qr_status {
                    Some(QrCodeStatus::NeedConfirm) => Colors::warning(),
                    Some(QrCodeStatus::Success) => Colors::success(),
                    _ if can_retry => Colors::error(),
                    _ => Colors::text_secondary(),
                };

                v_flex()
                    .w_full()
                    .gap_4()
                    .items_center()
                    // QR code display
                    .when(
                        matches!(account.qr_status, Some(QrCodeStatus::NeedScan | QrCodeStatus::NeedConfirm)),
                        |this| this.child(self.qr_code_view.clone()),
                    )
                    // Status text
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(status_color)
                            .child(status_text),
                    )
                    // Action buttons
                    .when(account.qr_status != Some(QrCodeStatus::Success), |this| {
                        this.child(h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("cancel-qr-btn")
                                    .debug_selector(|| "cancel-qr-btn".into())
                                    .px_4()
                                    .py_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(Colors::bg_hover())
                                    .hover(|s| s.bg(Colors::bg_secondary()))
                                    .text_size(px(12.0))
                                    .text_color(Colors::text_secondary())
                                    .child("取消")
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if view.account.qr_request_id.or(view.account.qr_retry_id) == request_id
                                            && view.account.qr_status != Some(QrCodeStatus::Success)
                                        {
                                            view.clear_qr_login(cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .when(
                                can_retry,
                                |this| {
                                    this.child(
                                        div()
                                            .id("refresh-qr-btn")
                                            .debug_selector(|| "refresh-qr-btn".into())
                                            .px_4()
                                            .py_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(Colors::accent())
                                            .hover(|s| s.opacity(0.8))
                                            .text_size(px(12.0))
                                            .text_color(Colors::button_text())
                                            .child(if account.qr_retry_id.is_some() { "重新验证" } else { "重新获取" })
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if view.account.qr_retry_id == request_id {
                                                    view.start_qr_login(cx);
                                                }
                                            })),
                                    )
                                },
                            ))
                    })
                    .into_any_element()
            } else {
                // Not logged in state - show login prompt
                v_flex()
                    .w_full()
                    .py_4()
                    .gap_3()
                    .items_center()
                    // Icon placeholder
                    .child(
                        div()
                            .size(px(64.0))
                            .rounded_full()
                            .bg(Colors::bg_hover())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(28.0))
                            .text_color(Colors::text_muted())
                            .child("👤"),
                    )
                    // Description
                    .child(
                        v_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(Colors::text_primary())
                                    .child("登录 bilibili 账号"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(Colors::text_muted())
                                    .child("登录后可发送弹幕、查看更多信息"),
                            ),
                    )
                    // Login button
                    .child(
                        div()
                            .id("qr-login-btn")
                            .debug_selector(|| "qr-login-btn".into())
                            .mt_2()
                            .px_6()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(Colors::accent())
                            .hover(|s| s.opacity(0.8))
                            .text_size(px(13.0))
                            .text_color(Colors::button_text())
                            .child("扫码登录")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.start_qr_login(cx);
                            })),
                    )
                    .into_any_element()
            }),
        )
    }
}
