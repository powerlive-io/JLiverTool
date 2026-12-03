use super::*;
use crate::app::UiCommand;
use gpui::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    select::{Select, SelectEvent, SelectState},
    IndexPath,
};
use jlivertool_core::obs::{ObsCommand, ObsConnection, ObsState};
use std::sync::mpsc::Sender;

#[derive(Default)]
pub(super) struct ObsSettings {
    connection: ObsConnection,
    state: ObsState,
    commands: Option<Sender<UiCommand>>,
    select: Option<(WindowId, Entity<SelectState<Vec<String>>>, Subscription)>,
    form_error: Option<&'static str>,
}

impl SettingView {
    pub(crate) fn set_obs_commands(&mut self, commands: Sender<UiCommand>) {
        self.obs.commands = Some(commands);
    }

    pub(crate) fn load_obs_connection(&mut self, connection: ObsConnection) {
        self.obs.connection = connection;
    }

    pub(crate) fn set_obs_state(&mut self, state: ObsState, cx: &mut Context<Self>) {
        // A mute event must not close the source picker while the user is choosing.
        let same_choices = matches!((&self.obs.state, &state),
            (ObsState::Connected(a), ObsState::Connected(b))
                if a.session == b.session && a.selected == b.selected && a.inputs.keys().eq(b.inputs.keys()));
        if !same_choices {
            self.obs.select = None;
        }
        if matches!(state, ObsState::Connected(_)) {
            self.obs.form_error = None;
        }
        self.obs.state = state;
        cx.notify();
    }

    pub(crate) fn obs_microphone(&self) -> Option<(u64, &str, bool)> {
        let ObsState::Connected(mixer) = &self.obs.state else {
            return None;
        };
        let (name, muted) = mixer.microphone()?;
        Some((mixer.session, name, muted))
    }

    fn send_obs(&mut self, cmd: ObsCommand, cx: &mut Context<Self>) {
        self.obs.form_error = if self
            .obs
            .commands
            .as_ref()
            .is_some_and(|tx| tx.send(UiCommand::Obs(cmd)).is_ok())
        {
            None
        } else {
            Some("无法连接后台，请重新打开 JLiverTool")
        };
        cx.notify();
    }

    pub(super) fn render_obs_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let connection = &self.obs.connection;
        let online = matches!(self.obs.state, ObsState::Connected(_));
        // An automatic reconnect can succeed while a draft address is being edited.
        // Never label a live mixer with unsubmitted connection details.
        let key = if online {
            "obs-active-endpoint"
        } else {
            "obs-connection-fields"
        };
        let fields = window.use_keyed_state(key, cx, |window, cx| {
            (
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("IP 或主机名")
                        .default_value(connection.host.clone())
                }),
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("4455")
                        .default_value(connection.port.to_string())
                }),
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(true)
                        .placeholder("OBS WebSocket 服务器密码")
                        .default_value(connection.password.clone())
                }),
            )
        });
        let (host, port, password) = fields.read(cx);
        let connecting = matches!(self.obs.state, ObsState::Connecting);
        let status = match &self.obs.state {
            ObsState::Disconnected => "未连接".to_owned(),
            ObsState::Connecting => "正在连接 OBS…".to_owned(),
            ObsState::Unavailable(message) => message.clone(),
            ObsState::Connected(_) => "已连接 OBS".to_owned(),
        };
        let hint = |text: String| {
            div()
                .text_xs()
                .text_color(Colors::text_secondary())
                .child(text)
        };
        let mut actions = h_flex().gap_2().items_center();
        if !online && !connecting {
            let fields = fields.clone();
            actions = actions.child(
                Button::new("obs-connect")
                    .debug_selector(|| "obs-connect".into())
                    .primary()
                    .label("连接 OBS")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let (host, port, password) = fields.read(cx);
                        match ObsConnection::from_fields(
                            host.read(cx).value().as_ref(),
                            port.read(cx).value().as_ref(),
                            password.read(cx).value().to_string(),
                        ) {
                            Ok(addr) => {
                                this.obs.connection = addr.clone();
                                this.send_obs(ObsCommand::Connect(addr), cx);
                            }
                            Err(error) => {
                                this.obs.form_error = Some(error);
                                cx.notify();
                            }
                        }
                    })),
            );
        }
        if !matches!(self.obs.state, ObsState::Disconnected) {
            actions = actions.child(
                Button::new("obs-disconnect")
                    .label(if online {
                        "断开连接"
                    } else {
                        "取消连接"
                    })
                    .on_click(
                        cx.listener(|this, _, _, cx| this.send_obs(ObsCommand::Disconnect, cx)),
                    ),
            );
        }
        let status = if let Some(error) = self.obs.form_error {
            div().text_xs().text_color(Colors::error()).child(error)
        } else {
            hint(status)
        };
        let form = v_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .child(self.render_section_title(IconName::Cable, "连接 OBS Studio"))
            .child(hint(
                "在 OBS「工具 → WebSocket 服务器设置」启用服务器，点「显示连接信息」复制服务器密码。".into(),
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child("服务器地址")
                            .child(Input::new(host).disabled(online)),
                    )
                    .child(
                        v_flex()
                            .w(px(82.))
                            .gap_1()
                            .child("端口")
                            .child(Input::new(port).disabled(online)),
                    ),
            )
            .child("服务器密码")
            .child(div().debug_selector(|| "obs-password".into()).child(Input::new(password).disabled(online)))
            .child(actions)
            .child(status);

        let mut page = v_flex()
            .w_full()
            .p_6()
            .gap_4()
            .child(self.render_section_card(form));
        if let ObsState::Connected(mixer) = &self.obs.state {
            let window_id = window.window_handle().window_id();
            if self
                .obs
                .select
                .as_ref()
                .is_none_or(|(id, _, _)| *id != window_id)
            {
                let items: Vec<_> = mixer.inputs.keys().cloned().collect();
                let index = items
                    .iter()
                    .position(|s| Some(s) == mixer.selected.as_ref())
                    .map(IndexPath::new);
                let select = cx.new(|cx| SelectState::new(items, index, window, cx));
                let session = mixer.session;
                let sub = cx.subscribe_in(
                    &select,
                    window,
                    move |this, _, event: &SelectEvent<Vec<String>>, _, cx| {
                        let SelectEvent::Confirm(input) = event;
                        this.send_obs(
                            ObsCommand::Select {
                                session,
                                input: input.clone(),
                            },
                            cx,
                        );
                    },
                );
                self.obs.select = Some((window_id, select, sub));
            }
            let message = if mixer.inputs.is_empty() {
                "未找到音频源。请在 OBS 添加「音频输入采集」，列表会自动更新。".to_owned()
            } else if let Some(missing) = mixer
                .selected
                .as_ref()
                .filter(|s| !mixer.inputs.contains_key(*s))
            {
                format!("找不到上次选择的「{missing}」，请重新选择。")
            } else {
                "选择后，可点击主窗口底栏最右侧的麦克风静音或取消静音。".to_owned()
            };
            page = page.child(
                self.render_section_card(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(self.render_section_title(IconName::Mic, "麦克风源"))
                        .child(
                            div().debug_selector(|| "obs-source".into()).child(
                                Select::new(&self.obs.select.as_ref().unwrap().1)
                                    .accessibility_label("OBS 麦克风源")
                                    .placeholder("选择 OBS 音频源")
                                    .cleanable(true)
                                    .disabled(mixer.inputs.is_empty()),
                            ),
                        )
                        .child(hint(message)),
                ),
            );
        }
        page
    }
}
