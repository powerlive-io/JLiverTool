//! Event processing for MainView

use super::{DanmuRowOptions, DisplayMessage, MainView};
use gpui::Context;
use jlivertool_core::events::{ClearScope, Event, RoomEvent, RoomOperation};

impl MainView {
    fn sync_room_metadata(&self, cx: &mut Context<Self>) {
        self.setting_view.update(cx, |view, cx| {
            view.set_live_status(self.live_status, cx);
            view.set_room_title(self.room_title.clone(), cx);
            view.set_area_id(self.area_id, cx);
        });
        self.update_tray_state();
    }

    fn set_live(&mut self, live: bool, cx: &mut Context<Self>) {
        if self.live_status != u8::from(live) {
            self.live_status = u8::from(live);
            self.sync_room_metadata(cx);
        }
    }

    fn process_room_event(&mut self, session: u64, event: RoomEvent, cx: &mut Context<Self>) {
        // Only the first snapshot can advance the session. In particular a late
        // snapshot must not switch us back, even on an A -> B -> A round trip.
        if session < self.room_session
            || (session > self.room_session && !matches!(event, RoomEvent::UpdateRoom { .. }))
        {
            return;
        }
        match event {
            RoomEvent::UpdateRoom {
                room_id,
                title,
                live_status,
                area_id,
                danmu_high_water,
            } => {
                let real_id = room_id.real_id();
                let owner_uid = room_id.owner_uid();
                let is_new_room = self.room.as_ref().map(|r| r.real_id()) != Some(real_id);
                let new_session = session != self.room_session;
                if new_session || is_new_room {
                    let clear = || crate::views::PanelClear {
                        session,
                        tx: self.command_tx.clone(),
                        pending: false,
                    };
                    self.gift_view.update(cx, |view, _| view.clear = Some(clear()));
                    self.superchat_view.update(cx, |view, cx| view.bind_clear(clear(), cx));
                }
                if new_session {
                    self.reset_composer(cx);
                    self.room_session = session;
                    self.connected = false;
                    self.online_count = 0;
                    let visible = self.dashboard_view.is_some()
                        || self
                            .audience_window
                            .is_some_and(|w| cx.windows().contains(&w));
                    self.audience_view.update(cx, |view, cx| {
                        view.set_session(session, cx);
                        if visible {
                            view.fetch_data(cx);
                        }
                    });
                }
                if is_new_room {
                    self.feed.update(cx, |feed, cx| feed.clear(cx));
                }
                if is_new_room || new_session {
                    self.selected_user = None;
                }
                self.setting_view.update(cx, |view, cx| {
                    view.set_room(session, real_id, owner_uid, cx);
                });

                if let Some(db) = &self.database {
                    self.statistics_view.update(cx, |view, cx| {
                        view.set_database(db.clone());
                        view.set_room_id(Some(real_id), cx);
                    });

                    if is_new_room {
                        let db_clone = db.clone();
                        self.gift_view.update(cx, |view, cx| {
                            view.load_from_database(&db_clone, real_id, cx);
                        });
                        let db_clone = db.clone();
                        self.superchat_view.update(cx, |view, cx| {
                            view.load_from_database(&db_clone, real_id, cx);
                        });

                        let since = chrono::Utc::now().timestamp() - 30 * 60;
                        let limit = self.feed.read(cx).limit();
                        if let Ok(recent_danmus) =
                            db.get_danmu_history(real_id, since, limit, danmu_high_water)
                        {
                            self.feed.update(cx, |feed, cx| {
                                feed.follow_tail(cx);
                                for danmu in recent_danmus {
                                    feed.push(DisplayMessage::Danmu(danmu), cx);
                                }
                            });
                        }
                    }
                }

                self.room = Some(room_id);
                self.room_title = title;
                self.area_id = area_id;
                self.live_status = live_status;
                self.sync_room_metadata(cx);
            }
            RoomEvent::RoomMetadata { login, room_id, title, live_status, area_id } => {
                if login == self.login && self.room.as_ref().is_some_and(|r| r.real_id() == room_id.real_id())
                    && (self.room_title != title
                    || self.area_id != area_id || self.live_status != live_status)
                {
                    self.room_title = title;
                    self.area_id = area_id;
                    self.live_status = live_status;
                    self.sync_room_metadata(cx);
                }
            }
            RoomEvent::UpdateOnline { count } => {
                self.online_count = count;
            }
            RoomEvent::NewDanmu(danmu) => {
                if !danmu.is_generated {
                    self.invalidate_user_history(danmu.sender.uid);
                    self.push_display_message(DisplayMessage::Danmu(danmu), cx);
                }
            }
            RoomEvent::NewInteract(interact) => {
                if self.interact_display {
                    self.push_display_message(DisplayMessage::Interact(interact), cx);
                }
            }
            RoomEvent::NewEntryEffect(entry) => {
                let is_guard_entry = entry.privilege_type >= 1 && entry.privilege_type <= 3;
                let should_display = if is_guard_entry {
                    self.guard_effect
                } else {
                    self.level_effect
                };

                if should_display {
                    self.push_display_message(DisplayMessage::EntryEffect(entry), cx);
                }
            }
            RoomEvent::NewGift(gift) => {
                self.push_display_message(DisplayMessage::Gift(gift.clone()), cx);
                self.gift_view.update(cx, |view, cx| {
                    view.add_gift(gift, cx);
                });
            }
            RoomEvent::NewGuard(guard) => {
                self.push_display_message(DisplayMessage::Guard(guard.clone()), cx);
                self.gift_view.update(cx, |view, cx| {
                    view.add_guard(guard, cx);
                });
            }
            RoomEvent::NewSuperChat(sc) => {
                self.push_display_message(DisplayMessage::SuperChat(sc.clone()), cx);
                self.superchat_view.update(cx, |view, cx| {
                    view.add_superchat(sc, cx);
                });
            }
            RoomEvent::ConnectionStatus { connected } => {
                self.connected = connected;
                self.update_tray_state();
            }
            RoomEvent::LiveStart => self.set_live(true, cx),
            RoomEvent::LiveEnd => self.set_live(false, cx),
            RoomEvent::ActionFinished { login, operation, success } => {
                if self.logged_in && self.login == login {
                    // The socket event can arrive before, after, or instead of
                    // the HTTP result. RTMP credentials are optional.
                    match (operation, success) {
                        (RoomOperation::StartLive, true) => self.set_live(true, cx),
                        (RoomOperation::StopLive, true) => self.set_live(false, cx),
                        _ => {}
                    }
                    self.finish_action(operation, success, cx);
                }
            }
            RoomEvent::RtmpInfo { login, addr, code } => {
                if !self.logged_in || login != self.login {
                    return;
                }
                self.setting_view
                    .update(cx, |view, cx| view.set_rtmp_info(addr, code, cx));
            }
            RoomEvent::FaceAuthRequired { login, qr_url } => {
                if !self.logged_in || login != self.login {
                    return;
                }
                self.setting_view
                    .update(cx, |view, cx| view.show_face_auth_dialog(qr_url, cx));
            }
            RoomEvent::AudienceListFetched { request_id, list } => {
                self.audience_view
                    .update(cx, |view, cx| view.set_audience_list(request_id, Some(list), cx));
            }
            RoomEvent::AudienceListFailed { request_id } => {
                self.audience_view
                    .update(cx, |view, cx| view.set_audience_list(request_id, None, cx));
            }
            RoomEvent::GuardListFetched { request_id, list, total, page, total_pages } => {
                self.audience_view.update(cx, |view, cx| {
                    view.set_guard_list(request_id, page, Some((list, total, total_pages)), cx);
                });
            }
            RoomEvent::GuardListFailed { request_id, page } => {
                self.audience_view
                    .update(cx, |view, cx| view.set_guard_list(request_id, page, None, cx));
            }
            RoomEvent::DataCleared(scope) => {
                // Only reset projections. A second DELETE could erase records
                // received since the backend committed the transaction.
                if scope == ClearScope::AllHistory {
                    self.selected_user = None;
                    self.feed.update(cx, |feed, cx| feed.clear(cx));
                    self.setting_view.update(cx, |view, cx| view.finish_clear(true, cx));
                }
                if matches!(scope, ClearScope::AllHistory | ClearScope::RoomGifts) {
                    self.gift_view.update(cx, |view, cx| view.reset_history(cx));
                }
                if matches!(scope, ClearScope::AllHistory | ClearScope::RoomSuperChats) {
                    self.superchat_view.update(cx, |view, cx| view.reset_history(cx));
                }
                self.statistics_view.update(cx, |view, cx| view.reset_history(cx));
            }
            RoomEvent::DataClearFailed(scope) => match scope {
                ClearScope::AllHistory => self.setting_view.update(cx, |v, cx| v.finish_clear(false, cx)),
                ClearScope::RoomGifts => self.gift_view.update(cx, |v, cx| v.clear_failed(cx)),
                ClearScope::RoomSuperChats => self.superchat_view.update(cx, |v, cx| v.clear_failed(cx)),
            },
            RoomEvent::RoomChange(room_change) => {
                let new_title = !room_change.title.is_empty() && room_change.title != self.room_title;
                let area_id = room_change.area_id.unwrap_or(self.area_id);
                if new_title || area_id != self.area_id {
                    if new_title {
                        self.room_title = room_change.title;
                    }
                    self.area_id = area_id;
                    self.sync_room_metadata(cx);
                }
            }
            RoomEvent::DetailUpdate(_) | RoomEvent::Warning(_) | RoomEvent::CutOff(_) => {}
        }
    }

    pub(super) fn process_events(&mut self, cx: &mut Context<Self>) {
        let mut obs_updated = false;
        while let Ok(event) = self.event_rx.try_recv() {
            #[cfg(feature = "live-test")]
            if let Some(timings) = cx.try_global::<super::LiveTimings>() {
                timings.dequeued.borrow_mut().push(std::time::Instant::now());
            }
            match event {
                Event::Room { session, event } => self.process_room_event(session, event, cx),
                Event::RoomSwitchFinished { request_id, success } => {
                    self.setting_view.update(cx, |view, cx| view.finish_room_switch(request_id, success, cx));
                }
                Event::ObsState(state) => {
                    self.setting_view
                        .update(cx, |view, cx| view.set_obs_state(state, cx));
                    obs_updated = true;
                }
                Event::LoginStatusChanged {
                    login,
                    logged_in,
                    user_info,
                } => {
                    if login <= self.login {
                        continue;
                    }
                    self.reset_composer(cx);
                    self.login = login;
                    let account = if logged_in {
                        user_info.as_ref().map(|u| (u.mid, u.name.clone()))
                    } else {
                        None
                    };
                    self.gift_view
                        .update(cx, |view, cx| view.set_online_account(account, cx));
                    self.logged_in = logged_in;
                    // Store the logged-in user's UID
                    self.logged_in_uid = if logged_in {
                        user_info.as_ref().map(|u| u.mid)
                    } else {
                        None
                    };
                    self.setting_view.update(cx, |view, cx| {
                        view.set_login_status(login, logged_in, user_info, cx);
                    });
                    self.update_tray_state();
                }
                Event::LoginPersistence { login, saved } if login == self.login => {
                    self.setting_view.update(cx, |view, cx| {
                        view.set_login_persistence(saved, cx);
                    });
                }
                Event::OnlineGiftTypesFetched {
                    request_id,
                    account_uid,
                    result,
                } => {
                    self.gift_view.update(cx, |view, cx| {
                        view.receive_online_gift_types(request_id, account_uid, result, cx)
                    });
                }
                Event::OnlineGiftsFetched {
                    request_id,
                    account_uid,
                    result,
                } => {
                    self.gift_view.update(cx, |view, cx| {
                        view.receive_online_gifts(request_id, account_uid, result, cx)
                    });
                }
                Event::QrCodeGenerated { request_id, url } => {
                    self.setting_view.update(cx, |view, cx| {
                        view.set_qr_code(request_id, url, cx);
                    });
                }
                Event::QrLoginStatus { request_id, status } => {
                    self.setting_view.update(cx, |view, cx| {
                        view.set_qr_status(request_id, status, cx);
                    });
                }
                Event::ConfigLoaded {
                    always_on_top,
                    guard_effect,
                    level_effect,
                    opacity,
                    lite_mode,
                    medal_display,
                    interact_display,
                    gift_display,
                    theme,
                    font_size,
                    tts_enabled,
                    tts_gift_enabled,
                    tts_sc_enabled,
                    tts_volume,
                    max_danmu_count,
                    log_level,
                    auto_update_check,
                } => {
                    crate::theme::set_theme(&theme);
                    crate::theme::update_gpui_component_theme(cx);

                    self.feed.update(cx, |feed, cx| feed.set_limit(max_danmu_count, cx));
                    let max_danmu_count = self.feed.read(cx).limit();
                    self.setting_view.update(cx, |view, cx| {
                        view.load_config(
                            crate::views::ConfigValues {
                                always_on_top,
                                guard_effect,
                                level_effect,
                                opacity,
                                lite_mode,
                                medal_display,
                                interact_display,
                                gift_display,
                                theme,
                                font_size,
                                tts_enabled,
                                tts_gift_enabled,
                                tts_sc_enabled,
                                tts_volume,
                            },
                            cx,
                        );
                        // Set advanced settings
                        view.set_advanced_settings(max_danmu_count, log_level, cx);
                        // Set auto update check setting
                        view.set_auto_update_check(auto_update_check, cx);
                    });
                    self.opacity = opacity;
                    self.row_options = DanmuRowOptions {
                        font_size,
                        lite_mode,
                        medal_display,
                        gift_display,
                    };
                    self.interact_display = interact_display;
                    self.guard_effect = guard_effect;
                    self.level_effect = level_effect;
                    self.always_on_top = always_on_top;
                    self.gift_view.update(cx, |v, cx| {
                        v.set_opacity(opacity, cx);
                        v.set_online_query_always_on_top(always_on_top, cx);
                    });
                    self.superchat_view
                        .update(cx, |v, cx| v.set_opacity(opacity, cx));
                    self.statistics_view
                        .update(cx, |v, cx| v.set_opacity(opacity, cx));
                    self.audience_view
                        .update(cx, |v, cx| v.set_opacity(opacity, cx));
                    self.sync_feed_style(cx);
                    if always_on_top {
                        self.pending_always_on_top = Some(always_on_top);
                    }
                }
                Event::UserInfoFetched { uid, request_id, result } => {
                    self.finish_user_info(uid, request_id, result, cx);
                }
                Event::PluginsRefreshed { plugins } => {
                    let ui_plugins: Vec<crate::views::setting_view::PluginInfo> = plugins
                        .into_iter()
                        .map(|p| crate::views::setting_view::PluginInfo {
                            id: p.id,
                            name: p.name,
                            author: p.author,
                            desc: p.desc,
                            version: p.version,
                            enabled: true,
                            path: p.path,
                        })
                        .collect();
                    self.set_plugins(ui_plugins, cx);
                }
                Event::PluginImportResult { success, message } => {
                    self.set_plugin_import_status(Some(message), cx);
                    // Clear status after 5 seconds
                    if success {
                        // Status will be cleared when user starts typing a new URL
                    }
                }
                Event::UpdateInstallProgress(progress) => {
                    self.update_dialog
                        .update(cx, |dialog, cx| dialog.progress(progress, cx));
                }
                Event::UpdateInstallFailed {
                    version,
                    release_url,
                    error,
                } => {
                    self.update_dialog.update(cx, |dialog, cx| {
                        // Preserve the release URL when a preparation error does not include one.
                        if !release_url.is_empty() {
                            dialog.show(version, release_url, cx);
                        }
                        dialog.fail(error, cx);
                    });
                }
                Event::UpdateReadyToRestart => {
                    cx.defer(|cx| cx.quit());
                }
                Event::UpdateCheckResult {
                    has_update,
                    latest_version,
                    release_url,
                    error,
                    ..
                } => {
                    use crate::views::setting_view::UpdateStatus;
                    let status = if let Some(err) = error {
                        UpdateStatus::Error(err)
                    } else if has_update {
                        self.update_dialog.update(cx, |dialog, cx| {
                            dialog.show(latest_version.clone(), release_url.clone(), cx);
                        });
                        UpdateStatus::UpdateAvailable {
                            version: latest_version,
                            url: release_url,
                        }
                    } else {
                        UpdateStatus::UpToDate
                    };
                    self.setting_view.update(cx, |view, cx| {
                        view.set_update_status(status, cx);
                    });
                }
                _ => {}
            }
        }
        self.refresh_user_history(cx);
        if obs_updated {
            // This drain also runs during render. Reconcile native windows afterwards,
            // using the last confirmed state even when several OBS events arrived together.
            let main = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = main.update(cx, Self::sync_mute_indicator);
            });
        }
        if let Some((share, _)) = &self.mobile_share {
            share.set_room(&self.room_title, self.connected);
        }
    }
}
