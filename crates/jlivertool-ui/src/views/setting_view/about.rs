use super::*;
use gpui::component::switch::Switch;

impl SettingView {
    /// Configure the source for application logs and private feedback storage.
    pub fn set_feedback_data_directory(&mut self, directory: std::path::PathBuf) {
        self.feedback_data_directory = Some(directory);
    }

    pub fn set_update_dialog(&mut self, dialog: Entity<crate::components::update_dialog::UpdateDialog>, cx: &mut Context<Self>) {
        self.update_dialog = Some(dialog);
        cx.notify();
    }

    /// Set check update callback
    pub fn on_check_update<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_check_update = Some(Arc::new(callback));
    }

    /// Set auto update setting change callback
    pub fn on_auto_update_change<F>(&mut self, callback: F)
    where
        F: Fn(bool, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_auto_update_change = Some(Arc::new(callback));
    }

    /// Set auto update check setting
    pub fn set_auto_update_check(&mut self, enabled: bool, cx: &mut Context<Self>) {
        *self.auto_update_check.write() = enabled;
        cx.notify();
    }

    /// Set update status
    pub fn set_update_status(&mut self, status: UpdateStatus, cx: &mut Context<Self>) {
        *self.update_status.write() = status;
        cx.notify();
    }

    pub(super) fn render_about_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            // App info section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Info, "关于"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_4()
                                // App logo and name
                                .child(
                                    h_flex()
                                        .w_full()
                                        .gap_4()
                                        .items_center()
                                        .child(
                                            img(crate::assets::APP_LOGO)
                                                .size(px(64.0))
                                                .flex_shrink_0()
                                                .object_fit(ObjectFit::Contain),
                                        )
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(18.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(Colors::text_primary())
                                                        .child("JLiverTool"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("Bilibili 直播弹幕工具"),
                                                ),
                                        ),
                                )
                                // Version info
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_secondary())
                                                        .child("版本"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child(env!("CARGO_PKG_VERSION")),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_secondary())
                                                        .child("框架"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("GPUI (Rust)"),
                                                ),
                                        ),
                                ),
                        ),
                ),
            )
            // Links section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Link, "链接"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_2()
                                .child(
                                    div()
                                        .id("github-link")
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .bg(Colors::bg_secondary())
                                        .hover(|s| s.bg(Colors::bg_hover()))
                                        .on_click(cx.listener(|_this, _event, _window, cx| {
                                            cx.open_url("https://github.com/powerlive-io/JLiverTool");
                                        }))
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("GitHub 仓库"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("查看源代码"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("issues-link")
                                        .debug_selector(|| "issues-link".into())
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .bg(Colors::bg_secondary())
                                        .hover(|s| s.bg(Colors::bg_hover()))
                                        .on_click(cx.listener(|this, _event, window, cx| {
                                            let directory = this.feedback_data_directory.clone();
                                            let dialog = this.feedback_dialog.get_or_insert_with(|| {
                                                cx.new(|cx| crate::components::feedback_dialog::FeedbackDialog::new(directory, cx))
                                            });
                                            dialog.update(cx, |dialog, cx| dialog.show(window, cx));
                                            cx.notify();
                                        }))
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("问题反馈"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("报告问题或建议"),
                                                ),
                                        ),
                                ),
                        ),
                ),
            )
            // Update section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::RefreshCw, "更新"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_3()
                                .child(self.render_setting_row(
                                    IconName::Bell,
                                    "自动检查更新",
                                    "启动时检查新版本",
                                    Switch::new("auto_update")
                                        .checked(*self.auto_update_check.read())
                                        .on_click({
                                            let entity = cx.entity().clone();
                                            let auto_update_check = self.auto_update_check.clone();
                                            let on_auto_update_change = self.on_auto_update_change.clone();
                                            move |checked: &bool, window, cx| {
                                                let checked = *checked;
                                                *auto_update_check.write() = checked;
                                                if let Some(ref callback) = on_auto_update_change {
                                                    callback(checked, window, cx);
                                                }
                                                entity.update(cx, |_, cx| cx.notify());
                                            }
                                        }),
                                ))
                                .child(self.render_update_button(cx)),
                        ),
                ),
            )
    }

    fn render_update_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.update_status.read().clone();
        let (button_text, button_enabled, status_text) = match &status {
            UpdateStatus::Idle => ("检查更新", true, None),
            UpdateStatus::Checking => ("检查中...", false, None),
            UpdateStatus::UpToDate => ("检查更新", true, Some("已是最新版本".to_string())),
            UpdateStatus::UpdateAvailable { version, .. } => {
                ("检查更新", true, Some(format!("发现新版本: {}", version)))
            }
            UpdateStatus::Error(msg) => ("检查更新", true, Some(format!("检查失败: {}", msg))),
        };

        let is_update_available = matches!(status, UpdateStatus::UpdateAvailable { .. });
        let installing = self.update_dialog.as_ref().is_some_and(|dialog| dialog.read(cx).busy);
        let button_enabled = button_enabled && !installing;

        v_flex()
            .w_full()
            .gap_2()
            .when_some(status_text, |this, text| {
                this.child(
                    div()
                        .w_full()
                        .text_size(px(12.0))
                        .text_color(if is_update_available {
                            Colors::accent()
                        } else {
                            Colors::text_muted()
                        })
                        .child(text),
                )
            })
            .child(
                div()
                    .id("check-update-btn")
                    .debug_selector(|| "check-update-btn".into())
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(6.0))
                    .when(button_enabled, |this| this.cursor_pointer())
                    .when(!button_enabled, |this| this.opacity(0.6))
                    .bg(if is_update_available {
                        Colors::accent()
                    } else {
                        Colors::bg_secondary()
                    })
                    .when(button_enabled, |this| this.hover(|s| s.opacity(0.8)))
                    .text_size(px(13.0))
                    .text_color(if is_update_available {
                        Colors::button_text()
                    } else {
                        Colors::text_primary()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(button_text)
                    .when(button_enabled, |this| {
                        this.on_click(cx.listener(move |this, _event, window, cx| {
                            if let Some(ref callback) = this.on_check_update {
                                *this.update_status.write() = UpdateStatus::Checking;
                                callback(window, cx);
                            }
                            cx.notify();
                        }))
                    }),
            )
    }
}
