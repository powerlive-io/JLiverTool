use super::*;
use gpui::component::switch::Switch;

impl SettingView {
    pub fn set_room(&mut self, session: u64, room_id: u64, owner_uid: u64, cx: &mut Context<Self>) {
        if self.scope.session != session {
            self.action_error = None;
            self.clear_status = ClearStatus::Idle;
            self.hide_face_auth_dialog(cx);
            self.clear_rtmp_info(cx);
        }
        self.scope.session = session;
        self.room_id = Some(room_id);
        self.room_owner_uid = Some(owner_uid);
        cx.notify();
    }

    /// Set room title
    pub fn set_room_title(&mut self, title: String, cx: &mut Context<Self>) {
        self.room_title = title;
        cx.notify();
    }

    /// Set area ID for starting live
    pub fn set_area_id(&mut self, area_id: u64, cx: &mut Context<Self>) {
        self.area_id = area_id;
        cx.notify();
    }

    /// Get area ID for starting live
    pub fn get_area_id(&self) -> u64 {
        self.area_id
    }

    /// Set room title change callback
    pub fn on_room_title_change<F>(&mut self, callback: F)
    where
        F: Fn(ActionScope, String, &mut Window, &mut App) -> bool + Send + Sync + 'static,
    {
        self.on_room_title_change = Some(Arc::new(callback));
    }

    /// Check if the logged-in user owns the current room
    pub(super) fn is_room_owner(&self) -> bool {
        let account = &self.account;
        if !account.logged_in {
            return false;
        }
        if let (Some(user_info), Some(owner_uid)) = (&account.user_info, self.room_owner_uid) {
            return user_info.mid == owner_uid;
        }
        false
    }

    /// Set change room callback
    pub fn on_change_room<F>(&mut self, callback: F)
    where
        F: Fn(u64, u64) -> bool + Send + Sync + 'static,
    {
        self.on_change_room = Some(Arc::new(callback));
    }

    fn request_room(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        let input = &mut self.room_input;
        input.error = match text.parse::<u64>() {
            Ok(id) if id != 0 && text.bytes().all(|b| b.is_ascii_digit()) => {
                // Only an enqueued request supersedes the backend's current lookup.
                let next = input.sequence + 1;
                if self.on_change_room.as_ref().is_some_and(|send| send(next, id)) {
                    input.sequence = next;
                    input.pending = Some(id);
                    None
                } else {
                    Some("无法提交切换请求，请重启应用后重试".into())
                }
            }
            _ => Some("房间号无效，请输入大于 0 的数字 ID".into()),
        };
        cx.notify();
    }

    pub(crate) fn finish_room_switch(&mut self, request_id: u64, success: bool, cx: &mut Context<Self>) {
        if request_id != self.room_input.sequence {
            return;
        }
        let Some(id) = self.room_input.pending.take() else { return };
        self.room_input.error = (!success).then(|| {
            format!("切换到房间 {id} 失败，仍在原房间。请检查房间号和网络后重试")
        });
        cx.notify();
    }

    pub(crate) fn finish_action(&mut self, operation: RoomOperation, success: bool, cx: &mut Context<Self>) {
        if !success {
            self.action_error = Some(operation);
        } else if self.action_error == Some(operation) {
            self.action_error = None;
        }
        cx.notify();
    }

    pub(crate) fn action_error(&self) -> Option<&'static str> {
        match self.action_error? {
            RoomOperation::UpdateRoomTitle => Some("标题更新失败，请检查房主权限和标题内容后重试"),
            RoomOperation::StartLive => Some("开播失败，请检查登录状态和直播分区后重试"),
            RoomOperation::StopLive => Some("停播失败，请核实直播状态和房主权限后重试"),
            RoomOperation::SendDanmu { .. } => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn room_metadata(&self) -> (&str, u64, bool) {
        (&self.room_title, self.area_id, self.is_live)
    }

    pub(super) fn render_room_section(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_room_id = self.room_id;
        let is_owner = self.is_room_owner();
        let current_title = self.room_title.clone();
        let on_room_title_change = self.on_room_title_change.clone();

        // Create InputState using keyed state - returns a wrapper struct
        struct RoomInputWrapper {
            input: Entity<gpui::component::input::InputState>,
        }

        let state =
            window.use_keyed_state(SharedString::from(format!("room-input-state-{current_room_id:?}")), cx, |window, cx| {
                let initial_value = current_room_id.map(|id| id.to_string()).unwrap_or_default();

                let input = cx.new(|cx| {
                    gpui::component::input::InputState::new(window, cx)
                        .placeholder("输入房间号...")
                        .default_value(initial_value)
                });

                RoomInputWrapper { input }
            });

        let input_state = state.read(cx).input.clone();

        // Follow remote changes only while the editor still contains the
        // previous confirmed title. Never turn a draft into another owner's.
        struct TitleInputWrapper {
            input: Entity<gpui::component::input::InputState>,
            confirmed: String,
        }

        let key = format!("room-title-input-state-{}-{}", self.scope.session, self.scope.login);
        let title_state =
            window.use_keyed_state(SharedString::from(key), cx, |window, cx| {
                let input = cx.new(|cx| {
                    gpui::component::input::InputState::new(window, cx)
                        .placeholder("输入直播间标题...")
                        .default_value(current_title.clone())
                });

                TitleInputWrapper { input, confirmed: current_title.clone() }
            });

        if title_state.read(cx).confirmed != current_title {
            title_state.update(cx, |state, cx| {
                if state.input.read(cx).text().to_string() == state.confirmed {
                    state.input.update(cx, |input, cx| input.set_value(&current_title, window, cx));
                }
                state.confirmed = current_title;
            });
        }
        let title_input_state = title_state.read(cx).input.clone();

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::RadioTower, "直播间设置"))
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(Colors::text_primary())
                            .child("房间号"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(Colors::text_muted())
                            .child("输入直播间的数字 ID"),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().debug_selector(|| "room-number".into()).child(
                                gpui::component::input::Input::new(&input_state).cleanable(true),
                            ))
                            .child(
                                div()
                                    .id("confirm-room-btn")
                                    .debug_selector(|| "confirm-room-btn".into())
                                    .px_4()
                                    .py(px(7.0))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(Colors::accent())
                                    .hover(|s| s.opacity(0.8))
                                    .text_size(px(13.0))
                                    .text_color(Colors::button_text())
                                    .child(if self.room_input.pending.is_some() { "切换中…" } else { "确认" })
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let text = input_state.read(cx).text().to_string();
                                        view.request_room(&text, cx);
                                    })),
                            ),
                    )
                    .when_some(self.room_input.error.clone(), |this, error| {
                        this.child(
                            div()
                                .debug_selector(|| "room-error".into())
                                .text_size(px(11.0))
                                .text_color(Colors::error())
                                .child(error),
                        )
                    })
                    // Room title editing for room owners - rendered outside .when() to fix input focus issues
                    .child(
                        div()
                            .mt_4()
                            .pt_4()
                            .border_t_1()
                            .border_color(Colors::bg_hover())
                            // Use visibility instead of conditional rendering to preserve input focus
                            .when(!is_owner, |this| this.hidden())
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(Colors::text_primary())
                                            .child("直播间标题"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(Colors::text_muted())
                                            .child("修改直播间标题（仅房主可用）"),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .items_center()
                                            .child(div().flex_1().debug_selector(|| "room-title".into()).child(
                                                gpui::component::input::Input::new(&title_input_state).cleanable(true),
                                            ))
                                            .child({
                                                let title_input_state = title_input_state.clone();
                                                let scope = self.scope;
                                                let callback = on_room_title_change.clone();
                                                div()
                                                    .id("update-title-btn")
                                                    .debug_selector(|| "update-title-btn".into())
                                                    .px_4()
                                                    .py(px(7.0))
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(Colors::accent())
                                                    .hover(|s| s.opacity(0.8))
                                                    .text_size(px(13.0))
                                                    .text_color(Colors::button_text())
                                                    .child("更新")
                                                    .on_click(cx.listener(move |view, _, window, cx| {
                                                        let title = title_input_state.read(cx).text().to_string();
                                                        if scope == view.scope && !callback.as_ref().is_some_and(|cb| cb(scope, title, window, cx)) {
                                                            view.finish_action(RoomOperation::UpdateRoomTitle, false, cx);
                                                        }
                                                    }))
                                            }),
                                    ),
                            ),
                    ),
            ),
        )
    }

    pub(super) fn render_merge_section(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let merge_settings = self.merge_settings.clone();
        let merge_enabled = merge_settings.read().enabled;
        let merge_rooms = merge_settings.read().rooms.clone();
        let entity = cx.entity().clone();

        // Room colors for visual distinction
        let room_colors = [
            hsla(0.6, 0.7, 0.5, 1.0),   // Blue
            hsla(0.3, 0.7, 0.5, 1.0),   // Green
            hsla(0.08, 0.7, 0.5, 1.0),  // Orange
            hsla(0.85, 0.7, 0.5, 1.0),  // Pink
            hsla(0.5, 0.7, 0.5, 1.0),   // Cyan
        ];

        // Create input state for adding rooms
        struct MergeRoomInputWrapper {
            input: Entity<gpui::component::input::InputState>,
        }

        let state = window.use_keyed_state(
            SharedString::from("merge-room-input-state"),
            cx,
            |window, cx| {
                let input = cx.new(|cx| {
                    gpui::component::input::InputState::new(window, cx)
                        .placeholder("输入房间号...")
                });
                MergeRoomInputWrapper { input }
            },
        );

        let input_state = state.read(cx).input.clone();

        self.render_section_card(
            v_flex()
                .w_full()
                .child(self.render_section_title(IconName::MessagesSquare, "弹幕聚合"))
                .child(
                    v_flex()
                        .w_full()
                        .gap_3()
                        .child(self.render_setting_row(
                            IconName::Layers,
                            "启用弹幕聚合",
                            "聚合多个直播间的弹幕到主窗口",
                            Switch::new("merge_enabled").checked(merge_enabled).on_click({
                                let merge_settings = merge_settings.clone();
                                let entity = entity.clone();
                                move |checked: &bool, _window, cx| {
                                    merge_settings.write().enabled = *checked;
                                    entity.update(cx, |_, cx| cx.notify());
                                }
                            }),
                        ))
                        .when(merge_enabled, |this| {
                            this.child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(Colors::text_muted())
                                            .child("副房间列表（最多5个）"),
                                    )
                                    // Room list
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .gap_1()
                                            .children(merge_rooms.iter().enumerate().map(|(idx, room_id)| {
                                                let color = room_colors[idx % room_colors.len()];
                                                let room_id_str = room_id.to_string();
                                                let merge_settings = merge_settings.clone();
                                                let entity = entity.clone();
                                                let room_to_remove = *room_id;

                                                h_flex()
                                                    .w_full()
                                                    .px_3()
                                                    .py_2()
                                                    .rounded(px(6.0))
                                                    .bg(Colors::bg_secondary())
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .size(px(8.0))
                                                                    .rounded_full()
                                                                    .bg(color),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(13.0))
                                                                    .text_color(Colors::text_primary())
                                                                    .child(room_id_str),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!("remove-merge-room-{}", idx)))
                                                            .px_2()
                                                            .py_1()
                                                            .rounded(px(4.0))
                                                            .cursor_pointer()
                                                            .text_size(px(11.0))
                                                            .text_color(Colors::error())
                                                            .hover(|s| s.bg(Colors::error().opacity(0.1)))
                                                            .child("移除")
                                                            .on_click(move |_event, _window, cx| {
                                                                let mut settings = merge_settings.write();
                                                                settings.rooms.retain(|&r| r != room_to_remove);
                                                                entity.update(cx, |_, cx| cx.notify());
                                                            }),
                                                    )
                                            })),
                                    )
                                    // Add room input
                                    .when(merge_rooms.len() < 5, |this| {
                                        let merge_settings = merge_settings.clone();
                                        let entity = entity.clone();
                                        let input_state_for_click = input_state.clone();

                                        this.child(
                                            h_flex()
                                                .w_full()
                                                .gap_2()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .child(gpui::component::input::Input::new(&input_state).cleanable(true)),
                                                )
                                                .child(
                                                    div()
                                                        .id("add-merge-room-btn")
                                                        .px_3()
                                                        .py(px(7.0))
                                                        .rounded(px(6.0))
                                                        .cursor_pointer()
                                                        .bg(Colors::accent())
                                                        .hover(|s| s.opacity(0.8))
                                                        .text_size(px(12.0))
                                                        .text_color(Colors::button_text())
                                                        .child("添加")
                                                        .on_click(move |_event, _window, cx| {
                                                            let text = input_state_for_click.read(cx).text().to_string();
                                                            if let Ok(room_id) = text.parse::<u64>() {
                                                                let mut settings = merge_settings.write();
                                                                if settings.rooms.len() < 5 && !settings.rooms.contains(&room_id) {
                                                                    settings.rooms.push(room_id);
                                                                }
                                                            }
                                                            entity.update(cx, |_, cx| cx.notify());
                                                        }),
                                                ),
                                        )
                                    }),
                            )
                        }),
                ),
        )
    }
}
