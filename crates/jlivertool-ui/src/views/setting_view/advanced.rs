use super::*;
use jlivertool_core::config::DANMU_COUNT_OPTIONS;

impl SettingView {
    /// Set advanced settings change callback
    pub fn on_advanced_settings_change<F>(&mut self, callback: F)
    where
        F: Fn(usize, String, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_advanced_settings_change = Some(Arc::new(callback));
    }

    /// Set clear data callback
    pub fn on_clear_data<F>(&mut self, callback: F)
    where
        F: Fn(u64) -> bool + Send + Sync + 'static,
    {
        self.on_clear_data = Some(Arc::new(callback));
    }

    /// Set open data folder callback
    pub fn on_open_data_folder<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_open_data_folder = Some(Arc::new(callback));
    }

    /// Set advanced settings values
    pub fn set_advanced_settings(&mut self, max_danmu: usize, log_level: String, cx: &mut Context<Self>) {
        *self.max_danmu_count.write() = max_danmu;
        *self.log_level.write() = log_level;
        cx.notify();
    }

    pub(crate) fn finish_clear(&mut self, success: bool, cx: &mut Context<Self>) {
        self.clear_status = if success { ClearStatus::Done } else { ClearStatus::Failed };
        cx.notify();
    }

    pub(super) fn render_advanced_tab(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let log_levels = vec![("info", "Info"), ("debug", "Debug"), ("warn", "Warn"), ("error", "Error")];
        let current_log_level = self.log_level.read().clone();
        let current_max_danmu = *self.max_danmu_count.read();
        let on_advanced_settings_change = self.on_advanced_settings_change.clone();
        let on_clear_data = self.on_clear_data.clone();
        let on_open_data_folder = self.on_open_data_folder.clone();
        let clear_status = self.clear_status;
        let max_danmu_count = self.max_danmu_count.clone();
        let log_level = self.log_level.clone();

        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            // Danmu limit section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::ListFilter, "弹幕数量限制"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("主窗口最大弹幕数"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("超过此数量后，旧弹幕将被移除"),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .children(DANMU_COUNT_OPTIONS.into_iter().map(|count| {
                                                    let is_selected = count == current_max_danmu;
                                                    let max_danmu_count = max_danmu_count.clone();
                                                    let log_level = log_level.clone();
                                                    let callback = on_advanced_settings_change.clone();
                                                    div()
                                                        .id(SharedString::from(format!("max-danmu-{}", count)))
                                                        .debug_selector(move || format!("max-danmu-{count}"))
                                                        .px_2()
                                                        .py_1()
                                                        .rounded(px(4.0))
                                                        .cursor_pointer()
                                                        .border_1()
                                                        .when(is_selected, |this| {
                                                            this.border_color(Colors::accent())
                                                                .bg(Colors::accent().opacity(0.1))
                                                        })
                                                        .when(!is_selected, |this| {
                                                            this.border_color(Colors::bg_hover())
                                                                .hover(|s| s.bg(Colors::bg_hover()))
                                                        })
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_primary())
                                                        .child(count.to_string())
                                                        .on_click(move |_event, window, cx| {
                                                            *max_danmu_count.write() = count;
                                                            if let Some(ref cb) = callback {
                                                                cb(count, log_level.read().clone(), window, cx);
                                                            }
                                                            cx.refresh_windows();
                                                        })
                                                })),
                                        ),
                                ),
                        ),
                ),
            )
            // Log level section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::FileText, "日志设置"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(Colors::text_primary())
                                                .child("日志等级"),
                                        )
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .children(log_levels.into_iter().map(|(id, name)| {
                                                    let is_selected = id == current_log_level;
                                                    let max_danmu_count = self.max_danmu_count.clone();
                                                    let log_level = self.log_level.clone();
                                                    let callback = self.on_advanced_settings_change.clone();
                                                    div()
                                                        .id(SharedString::from(format!("log-level-{}", id)))
                                                        .px_3()
                                                        .py_1()
                                                        .rounded(px(4.0))
                                                        .cursor_pointer()
                                                        .border_1()
                                                        .when(is_selected, |this| {
                                                            this.border_color(Colors::accent())
                                                                .bg(Colors::accent().opacity(0.1))
                                                        })
                                                        .when(!is_selected, |this| {
                                                            this.border_color(Colors::bg_hover())
                                                                .hover(|s| s.bg(Colors::bg_hover()))
                                                        })
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_primary())
                                                        .child(name)
                                                        .on_click(move |_event, window, cx| {
                                                            *log_level.write() = id.to_string();
                                                            if let Some(ref cb) = callback {
                                                                cb(*max_danmu_count.read(), id.to_string(), window, cx);
                                                            }
                                                            cx.refresh_windows();
                                                        })
                                                })),
                                        ),
                                ),
                        ),
                ),
            )
            // Data management section
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Database, "数据管理"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("打开数据目录"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("查看配置文件和数据库"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("open-data-folder-btn")
                                                .px_3()
                                                .py_2()
                                                .rounded(px(6.0))
                                                .cursor_pointer()
                                                .bg(Colors::bg_hover())
                                                .text_size(px(12.0))
                                                .text_color(Colors::text_primary())
                                                .hover(|s| s.bg(Colors::accent().opacity(0.2)))
                                                .child("打开目录")
                                                .on_click({
                                                    let callback = on_open_data_folder.clone();
                                                    move |_event, window, cx| {
                                                        if let Some(ref cb) = callback {
                                                            cb(window, cx);
                                                        }
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("清除所有房间的本地记录"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(if clear_status == ClearStatus::Failed {
                                                            Colors::error()
                                                        } else {
                                                            Colors::text_muted()
                                                        })
                                                        .child(match clear_status {
                                                            ClearStatus::Pending => "正在清除…",
                                                            ClearStatus::Done => "已清除，后续消息将继续记录",
                                                            ClearStatus::Failed => "清除失败，请重试",
                                                            _ => "含弹幕、礼物、舰长和 SC",
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("clear-data-btn")
                                                .debug_selector(|| "clear-data-btn".into())
                                                .px_3()
                                                .py_2()
                                                .rounded(px(6.0))
                                                .cursor_pointer()
                                                .bg(hsla(0.0, 0.7, 0.5, 0.2))
                                                .text_size(px(12.0))
                                                .text_color(hsla(0.0, 0.7, 0.5, 1.0))
                                                .hover(|s| s.bg(hsla(0.0, 0.7, 0.5, 0.3)))
                                                .child(if self.scope.session == 0 { "初始化中…" } else { "清除数据" })
                                                .on_click(cx.listener(|this, _event, _window, cx| {
                                                    if this.scope.session != 0 && this.clear_status != ClearStatus::Pending {
                                                        this.clear_status = ClearStatus::Confirm;
                                                        cx.notify();
                                                    }
                                                })),
                                        ),
                                ),
                        ),
                ),
            )
            // Clear data confirmation dialog
            .when(clear_status == ClearStatus::Confirm, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(hsla(0.0, 0.0, 0.0, 0.5))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            v_flex()
                                .w(px(320.0))
                                .p_4()
                                .rounded(px(8.0))
                                .bg(Colors::bg_secondary())
                                .border_1()
                                .border_color(Colors::border())
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child("确认清除数据"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(Colors::text_secondary())
                                        .child("将删除所有直播间的本地弹幕、礼物、舰长和 SC 记录，包括已归档记录。此操作不可撤销！"),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .justify_end()
                                        .child(
                                            div()
                                                .id("cancel-clear-data-btn")
                                                .px_3()
                                                .py(px(6.0))
                                                .rounded(px(4.0))
                                                .cursor_pointer()
                                                .bg(Colors::bg_hover())
                                                .text_size(px(12.0))
                                                .hover(|s| s.opacity(0.8))
                                                .on_click(cx.listener(|this, _event, _window, cx| {
                                                    this.clear_status = ClearStatus::Idle;
                                                    cx.notify();
                                                }))
                                                .child("取消"),
                                        )
                                        .child({
                                            let callback = on_clear_data.clone();
                                            let session = self.scope.session;
                                            div()
                                                .id("confirm-clear-data-btn")
                                                .debug_selector(|| "confirm-clear-data-btn".into())
                                                .px_3()
                                                .py(px(6.0))
                                                .rounded(px(4.0))
                                                .cursor_pointer()
                                                .bg(hsla(0.0, 0.7, 0.5, 1.0))
                                                .text_size(px(12.0))
                                                .text_color(gpui::white())
                                                .hover(|s| s.opacity(0.8))
                                                .on_click(cx.listener(move |this, _event, _, cx| {
                                                    if this.scope.session != session || this.clear_status != ClearStatus::Confirm {
                                                        return;
                                                    }
                                                    this.clear_status = if callback.as_ref().is_some_and(|cb| cb(session)) {
                                                        ClearStatus::Pending
                                                    } else {
                                                        ClearStatus::Failed
                                                    };
                                                    cx.notify();
                                                }))
                                                .child("确认清除")
                                        }),
                                ),
                        ),
                )
            })
    }
}
