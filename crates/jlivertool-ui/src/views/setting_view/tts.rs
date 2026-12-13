use super::*;
use gpui::component::{
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
};

impl SettingView {
    /// Set callback for TTS enabled changes
    pub fn on_tts_enabled_change<F>(&mut self, callback: F)
    where
        F: Fn(bool, bool, bool, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_tts_enabled_change = Some(Arc::new(callback));
    }

    /// Set callback for TTS volume changes
    pub fn on_tts_volume_change<F>(&mut self, callback: F)
    where
        F: Fn(f32, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_tts_volume_change = Some(Arc::new(callback));
    }

    /// Set callback for TTS test
    pub fn on_tts_test<F>(&mut self, callback: F)
    where
        F: Fn(&mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_tts_test = Some(Arc::new(callback));
    }

    /// Notify TTS enabled change
    fn notify_tts_enabled_change(&self, window: &mut Window, cx: &mut App) {
        if let Some(ref callback) = self.on_tts_enabled_change {
            let settings = self.settings.read();
            callback(
                settings.tts_enabled,
                settings.gift_tts,
                settings.sc_tts,
                window,
                cx,
            );
        }
    }

    pub(super) fn render_tts_tab(&mut self, cx: &mut Context<Self>, window: &mut Window) -> impl IntoElement {
        let settings = self.settings.clone();
        let tts_enabled = settings.read().tts_enabled;
        let gift_tts = settings.read().gift_tts;
        let sc_tts = settings.read().sc_tts;
        let current_volume = settings.read().tts_volume;
        let entity = cx.entity().clone();
        let entity2 = cx.entity().clone();
        let entity3 = cx.entity().clone();

        let source_controls = self.render_tts_source(window, cx);
        let can_test = self.tts_source.ready();

        // Clone callbacks for use in closures
        let on_tts_test = self.on_tts_test.clone();

        // Create volume slider state
        struct VolumeSliderWrapper {
            slider: Entity<SliderState>,
            subscribed: bool,
        }

        let initial_volume = current_volume;
        let volume_slider_state = window.use_keyed_state(
            SharedString::from("tts-volume-slider-state"),
            cx,
            move |_window, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(0.0)
                        .max(1.0)
                        .step(0.01)
                        .default_value(initial_volume)
                });
                VolumeSliderWrapper {
                    slider,
                    subscribed: false,
                }
            },
        );

        let slider_state = volume_slider_state.read(cx).slider.clone();
        let is_subscribed = volume_slider_state.read(cx).subscribed;

        // Sync slider value with current volume
        slider_state.update(cx, |state, cx| {
            let slider_value = state.value().start();
            if (slider_value - current_volume).abs() > 0.001 {
                state.set_value(current_volume, window, cx);
            }
        });

        // Subscribe to slider change events only once
        if !is_subscribed {
            let settings_for_slider = self.settings.clone();
            let on_tts_volume_change = self.on_tts_volume_change.clone();

            cx.subscribe_in(
                &slider_state,
                window,
                move |_view, _, event: &SliderEvent, window, cx| {
                    let SliderEvent::Change(value) = event else { return; };
                    let volume = value.start();
                    settings_for_slider.write().tts_volume = volume;
                    if let Some(ref callback) = on_tts_volume_change {
                        callback(volume, window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();

            volume_slider_state.write(
                cx,
                VolumeSliderWrapper {
                    slider: slider_state.clone(),
                    subscribed: true,
                },
            );
        }

        let volume_percent = format!("{}%", (current_volume * 100.0).round() as i32);

        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Volume2, "TTS 配置"))
                        .child(
                            v_flex()
                                .w_full()
                                .py_2()
                                .gap_3()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap_2()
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
                                                                .child("TTS 音量"),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(Colors::text_muted())
                                                                .child("调整语音播报音量"),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_secondary())
                                                        .child(volume_percent),
                                                ),
                                        )
                                        .child(
                                            div().w_full().child(Slider::new(&slider_state)),
                                        ),
                                )
                                .child(source_controls)
                                .child(
                                    div()
                                        .id("tts-test-btn")
                                        .w_full()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .bg(Colors::accent())
                                        .hover(|s| s.opacity(0.8))
                                        .text_size(px(13.0))
                                        .text_color(Colors::button_text())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child("测试 TTS")
                                        .when(!can_test, |btn| btn.opacity(0.5).cursor_default())
                                        .when(can_test, |btn| btn.on_click(move |_event, window, cx| {
                                            tracing::info!("TTS test clicked");
                                            if let Some(ref callback) = on_tts_test {
                                                callback(window, cx);
                                            }
                                        })),
                                ),
                        ),
                ),
            )
            .child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .child(self.render_section_title(IconName::Speech, "语音合成"))
                        .child(self.render_setting_row(
                            IconName::MessageSquare,
                            "弹幕语音",
                            "朗读弹幕内容",
                            Switch::new("tts_enabled").checked(tts_enabled).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, _window, cx| {
                                    settings.write().tts_enabled = *checked;
                                    entity.update(cx, |this, cx| {
                                        this.notify_tts_enabled_change(_window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::Gift,
                            "礼物语音",
                            "朗读礼物通知",
                            Switch::new("gift_tts").checked(gift_tts).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, _window, cx| {
                                    settings.write().gift_tts = *checked;
                                    entity2.update(cx, |this, cx| {
                                        this.notify_tts_enabled_change(_window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        ))
                        .child(self.render_setting_row(
                            IconName::MessageSquareQuote,
                            "醒目留言语音",
                            "朗读醒目留言内容",
                            Switch::new("sc_tts").checked(sc_tts).on_click({
                                let settings = settings.clone();
                                move |checked: &bool, _window, cx| {
                                    settings.write().sc_tts = *checked;
                                    entity3.update(cx, |this, cx| {
                                        this.notify_tts_enabled_change(_window, cx);
                                        cx.notify();
                                    });
                                }
                            }),
                        )),
                ),
            )
    }
}
