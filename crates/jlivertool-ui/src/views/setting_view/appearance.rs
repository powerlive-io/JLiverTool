use super::*;
use gpui::component::slider::{Slider, SliderEvent, SliderState};

impl SettingView {
    /// Set opacity change callback
    pub fn on_opacity_change<F>(&mut self, callback: F)
    where
        F: Fn(f32, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_opacity_change = Some(Arc::new(callback));
    }

    /// Set callback for theme changes
    pub fn on_theme_change<F>(&mut self, callback: F)
    where
        F: Fn(String, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_theme_change = Some(Arc::new(callback));
    }

    /// Set callback for font size changes
    pub fn on_font_size_change<F>(&mut self, callback: F)
    where
        F: Fn(f32, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.on_font_size_change = Some(Arc::new(callback));
    }

    /// Set opacity
    pub fn set_opacity(&mut self, opacity: f32, cx: &mut Context<Self>) {
        self.settings.write().opacity = opacity;
        cx.notify();
    }

    /// Get opacity
    pub fn get_opacity(&self) -> f32 {
        self.settings.read().opacity
    }

    pub(super) fn render_appearance_tab(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .w_full()
            .p_6()
            .gap_4()
            .child(self.render_danmu_style_section(window, cx))
            .child(self.render_window_appearance_section(window, cx))
    }

    fn render_danmu_style_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let settings = self.settings.clone();
        let current_font_size = settings.read().font_size;

        // Create font size slider state
        struct FontSizeSliderWrapper {
            slider: Entity<SliderState>,
            subscribed: bool,
        }

        let initial_font_size = current_font_size;
        let font_size_slider_state = window.use_keyed_state(
            SharedString::from("font-size-slider-state"),
            cx,
            move |_window, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(8.0)
                        .max(64.0)
                        .step(1.0)
                        .default_value(initial_font_size)
                });
                FontSizeSliderWrapper {
                    slider,
                    subscribed: false,
                }
            },
        );

        let slider_state = font_size_slider_state.read(cx).slider.clone();
        let is_subscribed = font_size_slider_state.read(cx).subscribed;

        // Sync slider value with current font size
        slider_state.update(cx, |state, cx| {
            let slider_value = state.value().start();
            if (slider_value - current_font_size).abs() > 0.1 {
                state.set_value(current_font_size, window, cx);
            }
        });

        // Subscribe to slider change events only once
        if !is_subscribed {
            let settings_for_slider = self.settings.clone();
            let on_font_size_change = self.on_font_size_change.clone();

            cx.subscribe_in(
                &slider_state,
                window,
                move |_view, _, event: &SliderEvent, window, cx| {
                    let SliderEvent::Change(value) = event else { return; };
                    let font_size = value.start();
                    settings_for_slider.write().font_size = font_size;
                    if let Some(ref callback) = on_font_size_change {
                        callback(font_size, window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();

            font_size_slider_state.write(
                cx,
                FontSizeSliderWrapper {
                    slider: slider_state.clone(),
                    subscribed: true,
                },
            );
        }

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::Type, "弹幕设置"))
                .child(
                    v_flex()
                        .w_full()
                        .py_2()
                        .gap_4()
                        // Font size setting
                        .child(
                            v_flex()
                                .w_full()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .justify_between()
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .text_color(Colors::text_primary())
                                                        .child("字体大小"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(Colors::text_muted())
                                                        .child("调整弹幕字体大小 (8px - 64px)"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(Colors::text_secondary())
                                                .child(format!("{}px", current_font_size as i32)),
                                        ),
                                )
                                .child(div().w_full().child(Slider::new(&slider_state))),
                        ),
                ),
        )
    }

    fn render_window_appearance_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current_opacity = self.settings.read().opacity;

        // Create opacity slider state
        struct OpacitySliderWrapper {
            slider: Entity<SliderState>,
            subscribed: bool,
        }

        let initial_opacity = current_opacity;
        let opacity_slider_state = window.use_keyed_state(
            SharedString::from("appearance-opacity-slider-state"),
            cx,
            move |_window, cx| {
                let slider = cx.new(|_| {
                    SliderState::new()
                        .min(0.0)
                        .max(1.0)
                        .step(0.01)
                        .default_value(initial_opacity)
                });
                OpacitySliderWrapper {
                    slider,
                    subscribed: false,
                }
            },
        );

        let slider_state = opacity_slider_state.read(cx).slider.clone();
        let is_subscribed = opacity_slider_state.read(cx).subscribed;

        // Sync slider value with current opacity
        slider_state.update(cx, |state, cx| {
            let slider_value = state.value().start();
            if (slider_value - current_opacity).abs() > 0.001 {
                state.set_value(current_opacity, window, cx);
            }
        });

        // Subscribe to slider change events only once
        if !is_subscribed {
            let settings_for_slider = self.settings.clone();
            let on_opacity_change = self.on_opacity_change.clone();

            cx.subscribe_in(
                &slider_state,
                window,
                move |_view, _, event: &SliderEvent, window, cx| {
                    let SliderEvent::Change(value) = event else { return; };
                    let opacity = value.start();
                    settings_for_slider.write().opacity = opacity;
                    if let Some(ref callback) = on_opacity_change {
                        callback(opacity, window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();

            opacity_slider_state.write(
                cx,
                OpacitySliderWrapper {
                    slider: slider_state.clone(),
                    subscribed: true,
                },
            );
        }

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::Palette, "窗口设置"))
                // Theme selection
                .child(
                    v_flex()
                        .w_full()
                        .py_2()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(Colors::text_primary())
                                .child("主题"),
                        )
                        .child(self.render_theme_picker(cx)),
                )
                // Opacity slider
                .child(
                    v_flex()
                        .w_full()
                        .py_2()
                        .gap_2()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(Colors::text_primary())
                                                .child("透明度"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(Colors::text_muted())
                                                .child("除设置窗口外，其他窗口的透明度"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(Colors::text_secondary())
                                        .child(format!("{:.2}", current_opacity)),
                                ),
                        )
                        .child(div().w_full().child(Slider::new(&slider_state))),
                ),
        )
    }
}
