use super::*;
use crate::app::UiCommand;
use gpui::component::{
    button::Button,
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    IndexPath,
};
use jlivertool_core::config::{TtsProfile, TtsProvider};
use jlivertool_core::tts::CatalogModel;
use std::sync::mpsc::Sender;

#[derive(Default)]
pub(super) struct TtsSource {
    provider: TtsProvider,
    aliyun: TtsProfile,
    openrouter: TtsProfile,
    volcengine: TtsProfile,
    commands: Option<Sender<UiCommand>>,
    input: Option<(WindowId, Entity<InputState>, Subscription)>,
    select: Option<(Entity<SelectState<Vec<String>>>, Subscription)>,
    voice_select: Option<(Entity<SelectState<Vec<String>>>, Subscription)>,
    models: Vec<CatalogModel>,
    request: Option<Task<()>>,
    dirty: bool,
    status: String,
}

impl TtsSource {
    fn profile(&self) -> Option<&TtsProfile> {
        match self.provider {
            TtsProvider::System => None,
            TtsProvider::Aliyun => Some(&self.aliyun),
            TtsProvider::OpenRouter => Some(&self.openrouter),
            TtsProvider::Volcengine => Some(&self.volcengine),
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.profile()
            .is_none_or(|p| !self.dirty && !p.api_key.is_empty() && p.model.is_some())
    }

    fn save(&mut self, profile: TtsProfile) {
        match self.provider {
            TtsProvider::System => return,
            TtsProvider::Aliyun => self.aliyun = profile.clone(),
            TtsProvider::OpenRouter => self.openrouter = profile.clone(),
            TtsProvider::Volcengine => self.volcengine = profile.clone(),
        }
        if let Some(tx) = &self.commands {
            let _ = tx.send(UiCommand::UpdateTtsProfile(self.provider, profile));
        }
    }

    fn clear_catalog(&mut self) {
        // Dropping the GPUI task closes the reply channel and cancels the HTTP request.
        self.request = None;
        self.models.clear();
        self.select = None;
        self.voice_select = None;
        self.status.clear();
    }
}

impl SettingView {
    pub(crate) fn set_tts_source(
        &mut self,
        provider: TtsProvider,
        aliyun: TtsProfile,
        openrouter: TtsProfile,
        volcengine: TtsProfile,
        commands: Sender<UiCommand>,
        cx: &mut Context<Self>,
    ) {
        self.tts_source = TtsSource {
            provider,
            aliyun,
            openrouter,
            volcengine,
            commands: Some(commands),
            ..Default::default()
        };
        cx.notify();
    }

    fn refresh_tts_models(&mut self, cx: &mut Context<Self>) {
        let source = &mut self.tts_source;
        let Some(mut profile) = source.profile().cloned() else {
            return;
        };
        source.clear_catalog();
        if let Some((_, input, _)) = &source.input {
            let key = input.read(cx).value().trim().to_owned();
            if key != profile.api_key {
                profile.api_key = key;
                profile.model = None;
                source.save(profile.clone());
            }
        }
        source.dirty = false;
        if profile.api_key.is_empty() {
            source.status = "输入 API Key 后获取模型".into();
            cx.notify();
            return;
        }
        let (reply, rx) = tokio::sync::oneshot::channel();
        if !source.commands.as_ref().is_some_and(|tx| {
            tx.send(UiCommand::FetchTtsModels {
                provider: source.provider,
                reply,
            })
            .is_ok()
        }) {
            source.status = "无法连接后台，请重试".into();
            cx.notify();
            return;
        }
        source.status = "正在获取模型…".into();
        source.request = Some(cx.spawn(async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err("获取模型中断，请重试".into()));
            let _ = this.update(cx, |this, cx| {
                let source = &mut this.tts_source;
                match result {
                    Ok(models) => {
                        // Revalidate the saved model (including voice/format metadata).
                        let selected = profile.model.as_ref().and_then(|saved| {
                            models
                                .iter()
                                .find(|m| m.default.id == saved.id)
                                .map(|m| m.selection(saved.voice.as_ref()))
                        });
                        if selected != profile.model {
                            profile.model = selected;
                            source.save(profile);
                        }
                        source.status = if models.is_empty() {
                            "没有可用的 TTS 模型".into()
                        } else {
                            String::new()
                        };
                        source.models = models;
                    }
                    Err(error) => source.status = error,
                }
                source.select = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_tts_source(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let provider = self.tts_source.provider;
        let choices = [
            (TtsProvider::System, "系统", "icons/speaker.svg"),
            (TtsProvider::Aliyun, "阿里云", "icons/aliyun.svg"),
            (TtsProvider::Volcengine, "火山引擎", "icons/volcengine.svg"),
            (
                TtsProvider::OpenRouter,
                "OpenRouter",
                "icons/openrouter.svg",
            ),
        ];
        let mut form = v_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .text_color(Colors::text_primary())
            .child("TTS 声源")
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(choices.into_iter().map(|(p, name, icon)| {
                        let selected = p == provider;
                        h_flex()
                            .id(name)
                            .debug_selector(move || name.into())
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded(px(6.))
                            .border_1()
                            .cursor_pointer()
                            .border_color(if selected {
                                Colors::accent()
                            } else {
                                Colors::bg_hover()
                            })
                            .when(selected, |s| s.bg(Colors::accent().opacity(0.1)))
                            .when(!selected, |s| s.hover(|s| s.bg(Colors::bg_hover())))
                            .child(svg().path(icon).size_4().text_color(Colors::text_primary()))
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let source = &mut this.tts_source;
                                if source.provider == p {
                                    return;
                                }
                                source.clear_catalog();
                                source.input = None;
                                source.dirty = false;
                                source.provider = p;
                                if let Some(tx) = &source.commands {
                                    let _ = tx.send(UiCommand::UpdateTtsProvider(p));
                                }
                                cx.notify();
                            }))
                    })),
            );
        let Some(profile) = self.tts_source.profile() else {
            return form;
        };
        let window_id = window.window_handle().window_id();
        if self
            .tts_source
            .input
            .as_ref()
            .is_none_or(|(id, _, _)| *id != window_id)
        {
            let key = profile.api_key.clone();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value(key)
                    .placeholder(if provider == TtsProvider::Aliyun {
                        "百炼 API Key（北京地域）"
                    } else if provider == TtsProvider::Volcengine {
                        "豆包语音控制台 API Key"
                    } else {
                        "OpenRouter API Key"
                    })
            });
            let sub =
                cx.subscribe_in(
                    &input,
                    window,
                    |this, input, event: &InputEvent, _, cx| match event {
                        InputEvent::Change => {
                            let source = &mut this.tts_source;
                            source.dirty = source
                                .profile()
                                .is_some_and(|p| p.api_key != input.read(cx).value().trim());
                            source.clear_catalog();
                            source.status = "点击「获取模型」保存 Key 并更新列表".into();
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => this.refresh_tts_models(cx),
                        _ => {}
                    },
                );
            self.tts_source.input = Some((window_id, input, sub));
            self.refresh_tts_models(cx);
        }
        let source = &mut self.tts_source;
        let selected = source
            .profile()
            .and_then(|p| p.model.as_ref())
            .map(|m| m.id.clone());
        if source.select.is_none() {
            let items: Vec<_> = source.models.iter().map(|m| m.default.id.clone()).collect();
            let index = items
                .iter()
                .position(|id| Some(id) == selected.as_ref())
                .map(IndexPath::new);
            let select = cx.new(|cx| SelectState::new(items, index, window, cx));
            let sub = cx.subscribe_in(
                &select,
                window,
                |this, _, event: &SelectEvent<Vec<String>>, _, cx| {
                    let source = &mut this.tts_source;
                    if let SelectEvent::Confirm(Some(id)) = event {
                        if let (Some(model), Some(mut profile)) = (
                            source.models.iter().find(|m| &m.default.id == id),
                            source.profile().cloned(),
                        ) {
                            if profile.model.as_ref().is_some_and(|m| &m.id == id) {
                                return;
                            }
                            profile.model = Some(model.default.clone());
                            source.voice_select = None;
                            source.save(profile);
                            cx.notify();
                        }
                    }
                },
            );
            source.select = Some((select, sub));
        }
        if source.voice_select.is_none() {
            if let Some(model) = selected
                .as_ref()
                .and_then(|id| source.models.iter().find(|m| &m.default.id == id))
            {
                let voice = source
                    .profile()
                    .and_then(|p| p.model.as_ref()?.voice.as_ref());
                let index = model
                    .voices
                    .iter()
                    .position(|v| Some(v) == voice)
                    .map(IndexPath::new);
                let select = cx.new(|cx| SelectState::new(model.voices.clone(), index, window, cx));
                let sub = cx.subscribe_in(
                    &select,
                    window,
                    |this, _, event: &SelectEvent<Vec<String>>, _, cx| {
                        let source = &mut this.tts_source;
                        let SelectEvent::Confirm(Some(voice)) = event else {
                            return;
                        };
                        if let Some(mut profile) = source.profile().cloned() {
                            if let Some(model) = &mut profile.model {
                                model.voice = Some(voice.clone());
                                source.save(profile);
                                cx.notify();
                            }
                        }
                    },
                );
                source.voice_select = Some((select, sub));
            }
        }
        let input = &source.input.as_ref().unwrap().1;
        let select = &source.select.as_ref().unwrap().0;
        form = form
            .child(
                div()
                    .text_xs()
                    .text_color(Colors::text_secondary())
                    .child("播报文本将发送给所选服务商，可能产生费用。"),
            )
            .child("API Key")
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "tts-api-key".into())
                            .flex_1()
                            .child(Input::new(input)),
                    )
                    .child(
                        div().debug_selector(|| "tts-refresh-models".into()).child(
                            Button::new("tts-refresh-models")
                                .label("获取模型")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.refresh_tts_models(cx)),
                                ),
                        ),
                    ),
            )
            .child("语音模型")
            .child(
                div().debug_selector(|| "tts-model".into()).child(
                    Select::new(select)
                        .accessibility_label("语音模型")
                        .placeholder(
                            if source.dirty { None } else { selected }
                                .unwrap_or_else(|| "选择 TTS 模型".into()),
                        )
                        .disabled(source.models.is_empty()),
                ),
            );
        if let Some((select, _)) = &source.voice_select {
            let has_voices = source
                .profile()
                .and_then(|p| p.model.as_ref()?.voice.as_ref())
                .is_some();
            form = form.child("音色").child(
                div().debug_selector(|| "tts-voice".into()).child(
                    Select::new(select)
                        .accessibility_label("音色")
                        .disabled(!has_voices)
                        .placeholder("使用模型默认音色"),
                ),
            );
        }
        if !source.status.is_empty() {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(Colors::text_secondary())
                    .child(source.status.clone()),
            );
        }
        form
    }
}

#[cfg(test)]
mod tests {
    use super::{CatalogModel, SettingView, TtsProvider, UiCommand};
    use gpui::component::Root;
    use gpui::{px, size, AppContext, Modifiers, TestAppContext, VisualTestContext};
    use jlivertool_core::config::SpeechModel;

    fn click(window: &mut VisualTestContext, id: &'static str) {
        let bounds = window.debug_bounds(id).expect(id);
        window.simulate_click(bounds.center(), Modifiers::default());
        window.run_until_parked();
    }

    #[gpui::test]
    fn cloud_settings_follow_the_selected_provider(cx: &mut TestAppContext) {
        cx.update(gpui::component::init);
        let (tx, rx) = std::sync::mpsc::channel();
        let settings = cx.new(SettingView::new);
        settings.update(cx, |view, cx| {
            view.active_tab = super::SettingsTab::Tts;
            view.set_tts_source(
                TtsProvider::System,
                Default::default(),
                Default::default(),
                Default::default(),
                tx,
                cx,
            );
        });
        let (_, window) = cx.add_window_view(|window, cx| Root::new(settings.clone(), window, cx));
        window.simulate_resize(size(px(800.), px(700.)));
        window.run_until_parked();
        assert!(window.debug_bounds("tts-api-key").is_none());
        click(window, "OpenRouter");
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::UpdateTtsProvider(TtsProvider::OpenRouter))
        ));
        click(window, "tts-api-key");
        window.simulate_input("test-credential");
        click(window, "tts-refresh-models");
        assert!(
            matches!(rx.try_recv(), Ok(UiCommand::UpdateTtsProfile(TtsProvider::OpenRouter, p)) if p.api_key == "test-credential")
        );
        let UiCommand::FetchTtsModels { reply, .. } = rx.try_recv().unwrap() else {
            panic!("expected fetch")
        };
        let model = SpeechModel {
            id: "test/speech".into(),
            voice: Some("A".into()),
            format: "mp3".into(),
        };
        let catalog = vec![CatalogModel {
            default: model.clone(),
            voices: vec!["A".into(), "B".into()],
        }];
        reply.send(Ok(catalog.clone())).unwrap();
        window.run_until_parked();
        click(window, "tts-model");
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        assert!(
            matches!(rx.try_recv(), Ok(UiCommand::UpdateTtsProfile(TtsProvider::OpenRouter, p)) if p.model == Some(model.clone()))
        );
        click(window, "tts-voice");
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        let mut model = model;
        model.voice = Some("B".into());
        assert!(
            matches!(rx.try_recv(), Ok(UiCommand::UpdateTtsProfile(_, p)) if p.model == Some(model.clone()))
        );
        click(window, "tts-refresh-models");
        let UiCommand::FetchTtsModels { reply, .. } = rx.try_recv().unwrap() else {
            panic!("expected refresh")
        };
        reply.send(Ok(catalog)).unwrap();
        window.run_until_parked();
        assert!(
            rx.try_recv().is_err(),
            "refresh preserves the selected voice"
        );
        click(window, "tts-refresh-models");
        let UiCommand::FetchTtsModels { reply, .. } = rx.try_recv().unwrap() else {
            panic!("expected refresh")
        };
        click(window, "火山引擎");
        assert!(
            reply.is_closed(),
            "switching provider cancels the old catalog request"
        );
        settings.read_with(window, |view, cx| {
            let source = &view.tts_source;
            assert!(source.input.as_ref().unwrap().1.read(cx).value().is_empty());
            assert!(!source.ready());
            assert_eq!(source.openrouter.model.as_ref(), Some(&model));
        });
        click(window, "系统");
        assert!(window.debug_bounds("tts-model").is_none());
    }
}
