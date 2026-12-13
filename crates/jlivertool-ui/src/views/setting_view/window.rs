use super::*;
use gpui::component::switch::Switch;

impl SettingView {
    pub fn on_open_gift_window<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_open_gift_window = Some(Arc::new(callback));
    }

    pub fn on_open_superchat_window<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_open_superchat_window = Some(Arc::new(callback));
    }

    pub fn on_open_statistics_window<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_open_statistics_window = Some(Arc::new(callback));
    }

    /// Set callback for window settings changes
    pub fn on_window_settings_change<F>(&mut self, callback: F)
    where
        F: Fn(&SettingsData, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_window_settings_change = Some(Arc::new(callback));
    }

    /// Notify window settings change
    fn notify_window_settings_change(&self, window: &mut Window, cx: &mut App) {
        if let Some(ref callback) = self.on_window_settings_change {
            callback(&self.settings.read(), window, cx);
        }
    }

    pub(super) fn render_window_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings.clone();
        let lite_mode = settings.read().lite_mode;
        let medal_display = settings.read().medal_display;
        let interact_display = settings.read().interact_display;
        let gift_display = settings.read().gift_display;
        let guard_effect = settings.read().guard_effect;
        let level_effect = settings.read().level_effect;

        let entity = cx.entity().clone();
        let entity2 = cx.entity().clone();
        let entity3 = cx.entity().clone();
        let entity4 = cx.entity().clone();
        let entity5 = cx.entity().clone();

        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::PanelTop, "弹幕窗口设置"))
                        .child(self.render_setting_row(
                            IconName::Minimize2,
                            "精简模式",
                            "简化弹幕窗口显示",
                            Switch::new("lite_mode").checked(lite_mode).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, window, cx| {
                                    settings.write().lite_mode = *checked;
                                    entity.update(cx, |view, cx| {
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::Medal,
                            "勋章显示",
                            "显示用户的粉丝勋章",
                            Switch::new("medal_display").checked(medal_display).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, window, cx| {
                                    settings.write().medal_display = *checked;
                                    entity2.update(cx, |view, cx| {
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::UserRoundPlus,
                            "交互信息",
                            "显示普通用户进入和关注通知",
                            Switch::new("interact_display").checked(interact_display).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, window, cx| {
                                    settings.write().interact_display = *checked;
                                    entity3.update(cx, |view, cx| {
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::Gift,
                            "礼物显示",
                            "关闭后弹幕窗口不再显示礼物",
                            div().debug_selector(|| "gift-display-switch".into()).child(
                                Switch::new("gift_display")
                                    .accessibility_label("礼物显示")
                                    .checked(gift_display)
                                    .on_click(cx.listener(|view, checked: &bool, window, cx| {
                                        view.settings.write().gift_display = *checked;
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    })),
                            ),
                        )),
                ),
            )
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Sparkles, "入场特效"))
                        .child(self.render_setting_row(
                            IconName::Ship,
                            "舰长特效",
                            "显示大航海入场特效",
                            Switch::new("guard_effect").checked(guard_effect).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, window, cx| {
                                    settings.write().guard_effect = *checked;
                                    entity4.update(cx, |view, cx| {
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::Star,
                            "荣耀等级特效",
                            "显示荣耀等级入场特效",
                            Switch::new("level_effect").checked(level_effect).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, window, cx| {
                                    settings.write().level_effect = *checked;
                                    entity5.update(cx, |view, cx| {
                                        view.notify_window_settings_change(window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        )),
                ),
            )
    }
}
