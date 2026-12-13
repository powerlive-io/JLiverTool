use super::{DisplayMessage, MainView};
use crate::app::{RoomAction, RoomCommand, UiCommand};
use gpui::component::Root;
use gpui::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext};
use jlivertool_core::events::{ClearScope, Event, RoomEvent, RoomOperation};
use jlivertool_core::messages::{DanmuMessage, GiftMessage};
use serde_json::json;
use std::sync::mpsc;

fn gift(name: &str) -> Event {
    let body = json!({"data": {"uid": 1, "uname": "观众", "giftId": 1, "giftName": name}});
    RoomEvent::NewGift(GiftMessage::from_raw(&body, 1).unwrap()).in_session(0)
}

fn visible_messages(main: &Entity<MainView>, cx: &TestAppContext) -> Vec<String> {
    cx.read(|cx| {
        main.read(cx)
            .feed
            .read(cx)
            .visible_messages()
            .map(|row| match row {
                DisplayMessage::Gift(gift) => gift.gift_info.name.clone(),
                DisplayMessage::Danmu(danmu) => danmu.content.clone(),
                _ => panic!("expected a one-line gift or danmu"),
            })
            .collect()
    })
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

fn snapshot(session: u64, room: u64, live_status: u8) -> Event {
    snapshot_at(session, room, live_status, 0)
}

fn snapshot_at(session: u64, room: u64, live_status: u8, danmu_high_water: i64) -> Event {
    RoomEvent::UpdateRoom {
        room_id: jlivertool_core::types::RoomId::new(0, room, room + 100),
        title: format!("room {room}"),
        live_status,
        area_id: room,
        danmu_high_water,
    }
    .in_session(session)
}

fn audience_fetches(commands: &mpsc::Receiver<UiCommand>, expected: &[(u64, u32)]) -> Vec<u64> {
    let (pages, ids): (Vec<_>, Vec<_>) = commands.try_iter().filter_map(|cmd| {
        let UiCommand::Room { session, command } = cmd else { return None };
        match command {
            RoomCommand::FetchAudienceList { request_id } => Some(((session, 0), request_id)),
            RoomCommand::FetchGuardList { request_id, page } => Some(((session, page), request_id)),
            _ => None,
        }
    }).unzip();
    assert_eq!(pages, expected);
    ids
}

fn guards(session: u64, request_id: u64, page: u32) -> Event {
    RoomEvent::GuardListFetched {
        request_id,
        list: vec![serde_json::from_value(json!({"uid": page})).unwrap()],
        total: 80,
        page,
        total_pages: 3,
    }.in_session(session)
}

#[gpui::test]
fn room_switch_resets_the_open_audience_window_and_rejects_late_events(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 1)).unwrap();
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    click(window, "main-menu");
    window.simulate_keystrokes("down enter");
    let handle = main.read_with(window, |m, _| m.audience_window.unwrap());
    let first = audience_fetches(&commands, &[(1, 0), (1, 1)]);
    let mut audience = VisualTestContext::from_window(handle, window);
    click(&mut audience, "tab-guards");
    events.send(guards(1, first[1], 1)).unwrap();
    main.update(window, |m, cx| m.process_events(cx));
    audience.run_until_parked();
    click(&mut audience, "load-more-btn");
    let more = audience_fetches(&commands, &[(1, 2)]);

    let message = |session| {
        RoomEvent::NewDanmu(
            DanmuMessage::from_raw(&json!({"info": [[], "旧弹幕", [1, "观众"]]}), None).unwrap(),
        ).in_session(session)
    };
    events.send(message(1)).unwrap();
    events.send(RoomEvent::ConnectionStatus { connected: true }.in_session(1)).unwrap();
    events.send(RoomEvent::UpdateOnline { count: 42 }.in_session(1)).unwrap();
    events.send(snapshot(2, 222, 0)).unwrap();
    events.send(snapshot(1, 111, 1)).unwrap();
    events.send(RoomEvent::LiveStart.in_session(1)).unwrap();
    events.send(guards(1, more[0], 2)).unwrap();
    events.send(message(1)).unwrap();
    main.update(window, |m, cx| m.process_events(cx));
    let second = audience_fetches(&commands, &[(2, 0), (2, 1)]);
    events.send(guards(1, second[1], 1)).unwrap();
    main.update(window, |m, cx| m.process_events(cx));
    audience.run_until_parked();
    assert!(audience.debug_bounds("load-more-btn").is_none());
    events.send(guards(2, second[1], 1)).unwrap();
    main.update(window, |m, cx| m.process_events(cx));
    audience.run_until_parked();
    click(&mut audience, "load-more-btn");
    audience_fetches(&commands, &[(2, 2)]);
    assert!(visible_messages(&main, window).is_empty());
    main.read_with(window, |m, _| {
        assert_eq!(m.room_title, "room 222");
        assert_eq!((m.live_status, m.connected, m.online_count), (0, false, 0));
        assert_eq!(m.audience_window, Some(handle));
    });

    events.send(snapshot(3, 111, 1)).unwrap();
    events.send(RoomEvent::LiveEnd.in_session(1)).unwrap();
    events.send(RoomEvent::ConnectionStatus { connected: true }.in_session(1)).unwrap();
    events.send(RoomEvent::UpdateOnline { count: 42 }.in_session(2)).unwrap();
    main.update(window, |m, cx| m.process_events(cx));
    let third = audience_fetches(&commands, &[(3, 0), (3, 1)]);
    main.update(window, |m, cx| {
        assert_eq!((m.live_status, m.connected, m.online_count), (1, false, 0));
        m.audience_view.update(cx, super::AudienceView::fetch_data);
    });
    let refresh = audience_fetches(&commands, &[(3, 0), (3, 1)]);
    assert_ne!(third, refresh);
}

#[gpui::test]
fn audience_tabs_retry_independently_and_ignore_stale_or_wrong_pages(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 1)).unwrap();
    main.update(cx, |m, cx| m.process_events(cx));
    let view = main.read_with(cx, |m, _| m.audience_view.clone());
    view.update(cx, super::AudienceView::fetch_data);
    let (_, window) = cx.add_window_view(|w, cx| Root::new(view, w, cx));
    let flush = |window: &mut VisualTestContext| {
        main.update(window, |m, cx| m.process_events(cx));
        window.run_until_parked();
    };
    let send = |event: RoomEvent| events.send(event.in_session(1)).unwrap();
    let first = audience_fetches(&commands, &[(1, 0), (1, 1)]);
    send(RoomEvent::AudienceListFailed { request_id: first[0] });
    events.send(guards(1, first[1], 1)).unwrap();
    flush(window);
    click(window, "retry-list-btn");
    let rank = audience_fetches(&commands, &[(1, 0)])[0];
    assert_ne!(rank, first[0]);
    click(window, "tab-guards");
    click(window, "load-more-btn");
    let more = audience_fetches(&commands, &[(1, 2)])[0];

    send(RoomEvent::AudienceListFetched { request_id: rank, list: vec![] });
    send(RoomEvent::GuardListFailed { request_id: more, page: 1 });
    flush(window);
    assert!(window.debug_bounds("load-more-btn").is_none());
    assert!(window.debug_bounds("retry-list-btn").is_none());
    send(RoomEvent::GuardListFailed { request_id: more, page: 2 });
    flush(window);
    click(window, "retry-list-btn");
    let retry = audience_fetches(&commands, &[(1, 2)])[0];
    assert_ne!(retry, more);

    events.send(guards(1, more, 2)).unwrap();
    events.send(guards(1, retry, 3)).unwrap();
    flush(window);
    assert!(window.debug_bounds("load-more-btn").is_none());
    events.send(guards(1, retry, 2)).unwrap();
    flush(window);
    click(window, "load-more-btn");
    audience_fetches(&commands, &[(1, 3)]);
}

#[gpui::test]
fn clear_history_resets_all_panels_only_after_commit(cx: &mut TestAppContext) {
    use jlivertool_core::database::Database;
    use std::sync::Arc;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let db = Arc::new(Database::in_memory().unwrap());
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.set_database(db.clone());
        main
    });
    let send = |event: RoomEvent| events.send(event.in_session(1)).unwrap();
    events.send(snapshot(1, 111, 1)).unwrap();
    let DisplayMessage::Gift(mut gift) = MainView::debug_message("gift", "old").unwrap() else {
        unreachable!()
    };
    let DisplayMessage::SuperChat(sc) = MainView::debug_message("sc", "old").unwrap() else {
        unreachable!()
    };
    send(RoomEvent::NewGift(gift.clone()));
    send(RoomEvent::NewSuperChat(sc));
    main.update(cx, |m, cx| m.process_events(cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    click(window, "高级设置");
    click(window, "clear-data-btn");
    click(window, "confirm-clear-data-btn");
    assert!(commands.try_iter().any(|cmd| matches!(
        cmd,
        UiCommand::Room { session: 1, command: RoomCommand::ClearHistory(ClearScope::AllHistory) }
    )));
    send(RoomEvent::DataClearFailed(ClearScope::AllHistory));
    main.update(window, |m, cx| m.process_events(cx));
    let counts = |m: &MainView, cx: &gpui::App| {
        (
            m.feed.read(cx).visible_messages().count(),
            m.gift_view.read(cx).mobile_records().len(),
            m.superchat_view.read(cx).mobile_records().len(),
        )
    };
    assert_eq!(main.read_with(window, counts), (2, 1, 1));

    // A new write can already be on disk when the UI drains the clear event.
    send(RoomEvent::DataCleared(ClearScope::AllHistory));
    gift.room = 111;
    gift.id = "after".into();
    db.insert_gift(&gift).unwrap();
    send(RoomEvent::NewGift(gift));
    main.update(window, |m, cx| m.process_events(cx));
    assert_eq!(main.read_with(window, counts), (1, 1, 0));
    assert_eq!(db.get_recent_gifts(111, 10).unwrap()[0].id, "after");
}

#[gpui::test]
fn panel_clears_are_ordered_with_queued_live_events(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let db = std::sync::Arc::new(jlivertool_core::Database::in_memory().unwrap());
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.set_database(db.clone());
        main
    });
    events.send(snapshot(1, 111, 1)).unwrap();
    main.update(cx, |m, cx| m.process_events(cx));
    let send = |event: RoomEvent| events.send(event.in_session(1)).unwrap();
    let DisplayMessage::Gift(mut gift) = MainView::debug_message("gift", "old").unwrap() else {
        unreachable!()
    };
    let DisplayMessage::SuperChat(mut sc) = MainView::debug_message("sc", "old").unwrap() else {
        unreachable!()
    };
    gift.room = 111;
    sc.room = 111;
    db.insert_gift(&gift).unwrap();
    db.insert_superchat(&sc).unwrap();
    send(RoomEvent::NewGift(gift.clone()));
    send(RoomEvent::NewSuperChat(sc));
    let request = |scope, cx: &mut TestAppContext| {
        main.update(cx, |m, cx| match scope {
            ClearScope::RoomGifts => m.gift_view.update(cx, |v, cx| v.clear_all(cx)),
            ClearScope::RoomSuperChats => m.superchat_view.update(cx, |v, cx| v.clear_all(cx)),
            _ => unreachable!(),
        });
        assert!(commands.try_iter().any(|cmd| matches!(cmd,
            UiCommand::Room { session: 1, command: RoomCommand::ClearHistory(s) } if scope == s
        )));
    };
    request(ClearScope::RoomGifts, cx);
    assert_eq!(db.get_recent_gifts(111, 10).unwrap().len(), 1);
    db.clear_room_gifts(111).unwrap();
    send(RoomEvent::DataCleared(ClearScope::RoomGifts));
    gift.id = "after".into();
    db.insert_gift(&gift).unwrap();
    send(RoomEvent::NewGift(gift));
    request(ClearScope::RoomSuperChats, cx);
    send(RoomEvent::DataClearFailed(ClearScope::RoomSuperChats));
    main.update(cx, |m, cx| {
        m.process_events(cx);
        assert!(matches!(m.gift_view.read(cx).mobile_records().as_slice(),
            [DisplayMessage::Gift(g)] if g.id == "after"));
        assert_eq!(m.superchat_view.read(cx).mobile_records().len(), 1);
    });
    request(ClearScope::RoomSuperChats, cx);
    db.clear_superchats(111).unwrap();
    send(RoomEvent::DataCleared(ClearScope::RoomSuperChats));
    main.update(cx, |m, cx| {
        m.process_events(cx);
        assert!(m.superchat_view.read(cx).mobile_records().is_empty());
        assert_eq!(m.gift_view.read(cx).mobile_records().len(), 1);
        assert_eq!(m.feed.read(cx).visible_messages().count(), 3);
    });
    assert_eq!(db.get_recent_gifts(111, 10).unwrap()[0].id, "after");
}

#[gpui::test]
fn reconnect_reapplies_live_status_without_clearing_the_feed(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, _) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 0)).unwrap();
    let msg = DanmuMessage::from_raw(&json!({"info": [[], "保留", [1, "观众"]]}), None).unwrap();
    events.send(RoomEvent::NewDanmu(msg).in_session(1)).unwrap();
    for status in [1, 0] {
        events.send(snapshot(1, 111, status)).unwrap();
        main.update(cx, |m, cx| {
            m.process_events(cx);
            assert_eq!(m.live_status, status);
        });
        assert_eq!(visible_messages(&main, cx), ["保留"]);
    }
}

#[gpui::test]
fn live_actions_and_partial_room_changes_converge_without_replaying_history(cx: &mut TestAppContext) {
    use jlivertool_core::messages::RoomChangeMessage;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, _) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 0)).unwrap();
    events.send(Event::LoginStatusChanged { login: 2, logged_in: true, user_info: None }).unwrap();
    let send = |event: RoomEvent| events.send(event.in_session(1)).unwrap();
    let action = |operation, success| send(RoomEvent::ActionFinished { login: 2, operation, success });
    let change = |data| send(RoomEvent::RoomChange(
        RoomChangeMessage::from_raw(&json!({"data": data})).unwrap(),
    ));
    let metadata = |login| RoomEvent::RoomMetadata {
        room_id: jlivertool_core::types::RoomId::new(0, 111, 211),
        login, title: "权威标题".into(), area_id: 56, live_status: 1,
    };
    let check = |cx: &mut TestAppContext, title: &str, area, live| {
        main.update(cx, |m, cx| {
            m.process_events(cx);
            assert_eq!((m.room_title.as_str(), m.area_id, m.live_status), (title, area, live));
            assert_eq!(m.setting_view.read(cx).room_metadata(), (title, area, live == 1));
        });
        assert_eq!(visible_messages(&main, cx), ["保留"]);
    };
    send(RoomEvent::NewDanmu(
        DanmuMessage::from_raw(&json!({"info": [[], "保留", [1, "观众"]]}), None).unwrap(),
    ));
    change(json!({"area_id": 42}));
    action(RoomOperation::StartLive, false);
    send(metadata(1));
    events.send(metadata(2).in_session(0)).unwrap();
    check(cx, "room 111", 42, 0);
    change(json!({"title": "新标题"}));
    action(RoomOperation::StartLive, true); // no RTMP and no LIVE yet
    check(cx, "新标题", 42, 1);
    send(RoomEvent::LiveStart);
    send(metadata(2));
    send(metadata(2));
    send(RoomEvent::RtmpInfo { login: 2, addr: "server".into(), code: "key".into() });
    action(RoomOperation::StopLive, false);
    check(cx, "权威标题", 56, 1);
    action(RoomOperation::StopLive, true);
    check(cx, "权威标题", 56, 0);
    assert!(!main.read_with(cx, |m, cx| m.setting_view.read(cx).live_credentials_visible().0));
    send(RoomEvent::LiveEnd);
    send(RoomEvent::ActionFinished { login: 1, operation: RoomOperation::StartLive, success: true });
    check(cx, "权威标题", 56, 0);
}

#[gpui::test]
fn open_title_editor_tracks_changes_until_edited(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 0)).unwrap();
    events.send(Event::LoginStatusChanged {
        login: 1, logged_in: true,
        user_info: Some(serde_json::from_value(json!({
            "mid": 211, "name": "owner", "face": "", "sign": "", "level": 1
        })).unwrap()),
    }).unwrap();
    main.update(cx, |m, cx| m.process_events(cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    let submit_after_refresh = |window: &mut VisualTestContext, title: &str| {
        events.send(RoomEvent::RoomMetadata {
            room_id: jlivertool_core::types::RoomId::new(0, 111, 211),
            login: 1, title: title.into(), area_id: 42, live_status: 0,
        }.in_session(1)).unwrap();
        main.update(window, |m, cx| m.process_events(cx));
        window.run_until_parked();
        click(window, "update-title-btn");
        let UiCommand::Room { session: 1, command: RoomCommand::Authenticated {
            login: 1, action: RoomAction::UpdateRoomTitle(sent),
        }} = commands.try_recv().unwrap() else { panic!("expected title update") };
        sent
    };
    assert_eq!(submit_after_refresh(window, "remote"), "remote");
    click(window, "room-title");
    window.simulate_input("draft");
    assert!(submit_after_refresh(window, "new remote").contains("draft"));
    click(window, "start-live-btn");
    assert!(matches!(commands.try_recv(), Ok(UiCommand::Room {
        session: 1, command: RoomCommand::Authenticated {
            login: 1, action: RoomAction::StartLive { area_v2: 42 },
        },
    })));
}

#[gpui::test]
fn live_credentials_require_both_sessions_without_resetting_the_feed(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let status = |login, logged_in| {
        events.send(Event::LoginStatusChanged { login, logged_in, user_info: None }).unwrap();
    };
    let credentials = |session, login| {
        events.send(RoomEvent::RtmpInfo {
            login, addr: "server".into(), code: "key".into(),
        }.in_session(session)).unwrap();
        events.send(RoomEvent::FaceAuthRequired {
            login, qr_url: "qr".into(),
        }.in_session(session)).unwrap();
    };
    let check = |cx: &mut TestAppContext, expected| {
        main.update(cx, |m, cx| {
            m.process_events(cx);
            assert_eq!(m.setting_view.read(cx).live_credentials_visible(), (expected, expected));
        });
        assert_eq!(visible_messages(&main, cx), ["保留"]);
    };
    events.send(snapshot(1, 111, 1)).unwrap();
    let msg = DanmuMessage::from_raw(&json!({"info": [[], "保留", [1, "观众"]]}), None).unwrap();
    events.send(RoomEvent::NewDanmu(msg).in_session(1)).unwrap();
    credentials(1, 0);
    check(cx, false);
    main.update(cx, |m, cx| m.submit_input("/bye", cx));
    assert!(commands.try_recv().is_err());
    status(1, true);
    credentials(1, 1);
    check(cx, true);
    main.update(cx, |m, cx| m.submit_input("/bye", cx));
    status(2, true);
    check(cx, false);
    status(3, true);
    status(1, true);
    credentials(1, 1);
    credentials(0, 3);
    check(cx, false);
    credentials(1, 3);
    check(cx, true);
    status(4, false);
    credentials(1, 3);
    credentials(1, 4);
    check(cx, false);
    assert!(matches!(commands.try_recv(), Ok(UiCommand::Room {
        session: 1, command: RoomCommand::Authenticated { login: 1, action: RoomAction::StopLive }
    })));
}

#[gpui::test]
fn account_save_retry_tracks_login_and_logout_without_repeating_auth(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    let deliver = |event, window: &mut VisualTestContext| {
        events.send(event).unwrap();
        main.update(window, |view, cx| view.process_events(cx));
        window.run_until_parked();
    };
    let retry = "retry-login-persistence";
    for (login, logged_in) in [(1, true), (2, false)] {
        deliver(Event::LoginStatusChanged { login, logged_in, user_info: None }, window);
        assert!(window.debug_bounds(retry).is_none());
        deliver(Event::LoginPersistence { login, saved: false }, window);
        deliver(Event::LoginPersistence { login: login - 1, saved: true }, window);
        click(window, retry);
        assert!(matches!(
            commands.try_recv(),
            Ok(UiCommand::RetryLoginPersistence { login: id }) if id == login
        ));
        assert!(commands.try_recv().is_err());
        assert_eq!(window.debug_bounds("logout-link").is_some(), logged_in);
    }
    deliver(Event::LoginPersistence { login: 2, saved: true }, window);
    deliver(Event::LoginPersistence { login: 1, saved: false }, window);
    assert!(window.debug_bounds(retry).is_none());
    assert!(window.debug_bounds("qr-login-btn").is_some());
}

#[gpui::test]
fn cancelled_qr_login_cannot_replace_or_complete_a_new_request(cx: &mut TestAppContext) {
    use jlivertool_core::bilibili::api::QrCodeStatus;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    let deliver = |event, window: &mut VisualTestContext| {
        events.send(event).unwrap();
        main.update(window, |view, cx| view.process_events(cx));
        window.run_until_parked();
    };
    let start = |window: &mut VisualTestContext| {
        click(window, "qr-login-btn");
        let UiCommand::RequestQrLogin { request_id } = commands.try_recv().unwrap() else {
            panic!("expected QR login");
        };
        request_id
    };
    let generated = |request_id| Event::QrCodeGenerated {
        request_id,
        url: format!("https://example.com/{request_id}"),
    };
    let status = |request_id, status| Event::QrLoginStatus { request_id, status };

    let first = start(window);
    click(window, "cancel-qr-btn");
    assert!(matches!(
        commands.try_recv(),
        Ok(UiCommand::CancelQrLogin { request_id }) if request_id == first
    ));
    deliver(generated(first), window);
    let second = start(window);
    assert_ne!(first, second);
    deliver(generated(second), window);
    deliver(status(second, QrCodeStatus::NeedConfirm), window);
    click(window, "cancel-qr-btn");
    assert!(matches!(
        commands.try_recv(),
        Ok(UiCommand::CancelQrLogin { request_id }) if request_id == second
    ));

    let current = start(window);
    deliver(generated(current), window);
    deliver(status(second, QrCodeStatus::Expired), window);
    deliver(status(second, QrCodeStatus::Success), window);
    assert!(window.debug_bounds("cancel-qr-btn").is_some());
    assert!(commands.try_recv().is_err());
    assert!(!main.read_with(window, |view, _| view.logged_in));

    // Startup verification can finish while the new account is being looked up.
    let saved_session = |login| Event::LoginStatusChanged {
        login,
        logged_in: true,
        user_info: None,
    };
    deliver(saved_session(1), window);
    assert!(window.debug_bounds("cancel-qr-btn").is_some());
    assert!(window.debug_bounds("logout-link").is_none());
    assert!(commands.try_recv().is_err());
    click(window, "cancel-qr-btn");
    assert!(matches!(
        commands.try_recv(),
        Ok(UiCommand::CancelQrLogin { request_id }) if request_id == current
    ));
    assert!(window.debug_bounds("logout-link").is_some());

    // With the same event order, continuing instead must accept the new scan.
    deliver(
        Event::LoginStatusChanged {
            login: 2,
            logged_in: false,
            user_info: None,
        },
        window,
    );
    let current = start(window);
    deliver(generated(current), window);
    deliver(status(current, QrCodeStatus::NeedConfirm), window);
    deliver(saved_session(3), window);
    deliver(status(current, QrCodeStatus::Success), window);
    assert!(matches!(
        commands.try_recv(),
        Ok(UiCommand::ConfirmQrLogin { request_id }) if request_id == current
    ));
    assert!(window.debug_bounds("cancel-qr-btn").is_none());
    deliver(
        Event::LoginStatusChanged {
            login: 4,
            logged_in: true,
            user_info: None,
        },
        window,
    );
    assert!(window.debug_bounds("logout-link").is_some());
}

#[gpui::test]
fn qr_verification_retry_ignores_stale_results_and_preserves_restored_login(cx: &mut TestAppContext) {
    use jlivertool_core::bilibili::api::QrCodeStatus;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    let deliver = |event, window: &mut VisualTestContext| {
        events.send(event).unwrap();
        main.update(window, |view, cx| view.process_events(cx));
        window.run_until_parked();
    };
    let status = |request_id, status| Event::QrLoginStatus { request_id, status };

    click(window, "qr-login-btn");
    let UiCommand::RequestQrLogin { request_id: scan } = commands.try_recv().unwrap() else {
        panic!("expected QR login");
    };
    deliver(status(scan, QrCodeStatus::Verifying), window);
    assert!(window.debug_bounds("refresh-qr-btn").is_none());
    deliver(status(scan, QrCodeStatus::VerificationUnavailable), window);
    deliver(status(scan, QrCodeStatus::Success), window);
    deliver(Event::LoginStatusChanged { login: 1, logged_in: true, user_info: None }, window);
    assert!(commands.try_recv().is_err());

    click(window, "refresh-qr-btn");
    let UiCommand::RetryQrVerification { previous_id, request_id: retry } = commands.try_recv().unwrap() else {
        panic!("expected verification without a second scan");
    };
    assert_eq!(previous_id, scan);
    assert_ne!(retry, scan);
    deliver(status(scan, QrCodeStatus::Success), window);
    assert!(window.debug_bounds("refresh-qr-btn").is_none());
    deliver(status(retry, QrCodeStatus::Rejected), window);
    deliver(status(retry, QrCodeStatus::Success), window);
    assert!(commands.try_recv().is_err());

    click(window, "refresh-qr-btn");
    let UiCommand::RequestQrLogin { request_id } = commands.try_recv().unwrap() else {
        panic!("rejected sessions require a fresh scan");
    };
    deliver(status(request_id, QrCodeStatus::VerificationUnavailable), window);
    click(window, "cancel-qr-btn");
    assert!(matches!(commands.try_recv(), Ok(UiCommand::CancelQrLogin { request_id: id }) if id == request_id));
    assert!(window.debug_bounds("logout-link").is_some());
    assert!(main.read_with(window, |view, _| view.logged_in && view.login == 1));
    assert!(commands.try_recv().is_err());
}

#[gpui::test]
fn obs_settings_pick_the_source_for_the_footer_toggle(cx: &mut TestAppContext) {
    use gpui::{px, size};
    use jlivertool_core::obs::{Mixer, ObsCommand, ObsConnection, ObsState};
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    main.update(cx, |view, _| view.room_title = "窄窗口中的长房间标题".repeat(12));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    assert!(window.debug_bounds("obs-microphone").is_none());
    click(window, "main-menu");
    window.simulate_keystrokes("down down down down enter");
    let handle = main.read_with(window, |m, _| m.settings_window.unwrap());
    let mut settings = VisualTestContext::from_window(handle, window);
    click(&mut settings, "OBS 设置");
    assert!(settings.debug_bounds("obs-source").is_none());
    click(&mut settings, "obs-connect");
    let next_command = || commands.try_iter().find_map(|c| match c { UiCommand::Obs(c) => Some(c), _ => None });
    assert!(matches!(next_command(), Some(ObsCommand::Connect(addr)) if addr == ObsConnection::default()));

    let mut mixer = Mixer { session: 17, inputs: [("USB Mic".into(), false)].into(), selected: None };
    let update = |state, window: &mut VisualTestContext| {
        events.send(Event::ObsState(state)).unwrap();
        main.update(window, |_, cx| cx.notify());
        window.run_until_parked();
    };
    update(ObsState::Unavailable("OBS 4009".into()), window);
    assert!(window.debug_bounds("obs-microphone").is_none());
    click(&mut settings, "obs-password");
    const PASTED: &str = "Fixture+With/Case=";
    settings.update(|w, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(PASTED.into()));
        w.dispatch_action(Box::new(gpui::component::input::Paste), cx);
    });
    settings.run_until_parked();
    click(&mut settings, "obs-connect");
    assert!(matches!(next_command(), Some(ObsCommand::Connect(addr)) if addr.password == PASTED));

    update(ObsState::Connected(mixer.clone()), window);
    assert!(window.debug_bounds("obs-microphone").is_none());
    click(&mut settings, "obs-source");
    settings.simulate_keystrokes("down enter");
    settings.run_until_parked();
    assert!(matches!(next_command(), Some(ObsCommand::Select { session:17, input:Some(name) }) if name == "USB Mic"));

    mixer.selected = Some("USB Mic".into());
    for (width, muted) in [(350., false), (500., true)] {
        window.simulate_resize(size(px(width), px(360.)));
        mixer.inputs.insert("USB Mic".into(), muted);
        update(ObsState::Connected(mixer.clone()), window);
        let mic = window.debug_bounds("obs-microphone").unwrap();
        let dot = window.debug_bounds("room-connection").unwrap();
        let title = window.debug_bounds("room-title").unwrap();
        assert!(dot.right() < title.left() && title.right() < mic.left());
        assert_eq!(dot.left(), window.debug_bounds("danmu-composer").unwrap().left());
        assert_eq!(mic.right(), window.debug_bounds("send-btn").unwrap().right());
        assert_eq!(mic.center().y, dot.center().y);
        click(window, "obs-microphone");
        assert!(matches!(next_command(), Some(ObsCommand::SetMuted { session:17, input, muted: target }) if input == "USB Mic" && target != muted));
        // A click is a request, not confirmation that the mixer has changed.
        assert_eq!(main.read_with(window, |m, _| m.mute_indicator.is_some()), muted);
    }
    update(ObsState::Disconnected, window);
    assert!(window.debug_bounds("obs-microphone").is_none());
    assert_eq!(window.debug_bounds("room-title").unwrap().right(), window.debug_bounds("send-btn").unwrap().right());
    assert!(settings.debug_bounds("obs-source").is_none());
}

#[gpui::test]
fn mute_indicator_follows_obs_even_with_the_main_window_hidden(cx: &mut TestAppContext) {
    use gpui::{px, WindowVisibility};
    use jlivertool_core::obs::{Mixer, ObsState};
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    use std::time::Duration;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, _) = mpsc::channel();
    let pending = Arc::new(AtomicBool::new(false));
    let main = cx.new(|cx| MainView::new(rx, tx, pending.clone(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    window.simulate_visibility_change(WindowVisibility::Hidden);

    let publish = |state| {
        events.send(Event::ObsState(state)).unwrap();
        pending.store(true, Ordering::Relaxed);
        window.dispatcher.advance_clock(Duration::from_millis(200));
        window.run_until_parked();
        main.read_with(window, |m, _| m.mute_indicator)
    };
    let connected = |selected: Option<&str>, mic_muted| {
        ObsState::Connected(Mixer {
            session: 1,
            selected: selected.map(str::to_owned),
            inputs: [("Mic".into(), mic_muted), ("Desktop".into(), false)].into(),
        })
    };
    let muted = || connected(Some("Mic"), true);
    let handle = publish(muted()).unwrap();
    let mut indicator = VisualTestContext::from_window(handle.into(), window);
    indicator.update(|w, cx| {
        assert_eq!(w.bounds().center(), cx.primary_display().unwrap().bounds().center());
        assert!(w.bounds().size.width >= px(200.));
    });
    assert_eq!(publish(muted()), Some(handle));

    for state in [
        connected(Some("Mic"), false),
        connected(Some("Desktop"), true),
        connected(None, true),
        connected(Some("Removed mic"), true),
        ObsState::Unavailable("offline".into()),
        ObsState::Connecting,
        ObsState::Disconnected,
    ] {
        let handle = publish(muted()).unwrap();
        assert!(publish(state).is_none());
        assert!(!window.windows().contains(&handle.into()));
    }

    let handle = publish(muted()).unwrap();
    drop(main);
    window.update(|w, _| w.remove_window());
    assert!(!window.windows().contains(&handle.into()));
}

#[gpui::test]
fn header_buttons_share_hover_fill_and_show_tooltips(cx: &mut TestAppContext) {
    use gpui::{component::tooltip::Tooltip, hsla, px, size};
    use std::{cell::Cell, rc::Rc, time::Duration};

    cx.update(gpui::init);
    let tips = Rc::new(Cell::new(0));
    let _observe = cx.update(|cx| {
        let tips = tips.clone();
        cx.observe_new::<Tooltip>(move |_, _, _| tips.set(tips.get() + 1))
    });
    let (_events, rx) = mpsc::channel();
    let (tx, _commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main, w, cx));
    for id in ["pin-btn", "dashboard-mode-btn", "gift-window-btn", "sc-window-btn", "main-menu"] {
        let bounds = window.debug_bounds(id).expect(id);
        assert_eq!(bounds.size, size(px(24.), px(24.)), "{id}");
        let before = tips.get();
        window.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        window.dispatcher.advance_clock(Duration::from_secs(1));
        window.run_until_parked();
        assert!(tips.get() > before, "missing tooltip for {id}");
        window.update(|w, _| {
            assert!(w.painted_quads().iter().any(|q|
                q.bounds == bounds.scale(w.scale_factor())
                    && q.background == hsla(0., 0., 1., 0.2).into()
            ), "unexpected hover fill for {id}");
        });
    }
}

#[gpui::test]
#[cfg(target_os = "macos")]
fn titlebar_buttons_are_outside_the_native_gesture_area(cx: &mut TestAppContext) {
    use gpui::{px, size, MouseButton, MouseDownEvent, MouseUpEvent};

    cx.update(gpui::init);
    let (_events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main, w, cx));
    window.simulate_resize(size(px(350.), px(300.)));
    window.run_until_parked();
    let drag = window.debug_bounds("titlebar-drag-area").unwrap();
    assert!(drag.size.width >= px(78.));
    for id in ["pin-btn", "dashboard-mode-btn", "gift-window-btn", "sc-window-btn", "main-menu"] {
        assert!(window.debug_bounds(id).expect(id).left() >= drag.right());
    }

    let position = window.debug_bounds("pin-btn").unwrap().center();
    for click_count in [1, 2] {
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..Default::default()
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..Default::default()
        });
    }
    let toggles: Vec<_> = commands.try_iter().filter_map(|cmd| match cmd {
        UiCommand::UpdateAlwaysOnTop(pinned) => Some(pinned),
        _ => None,
    }).collect();
    assert_eq!(toggles, [true, false]);
}

#[gpui::test]
fn main_menu_opens_only_the_selected_window(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (_events, rx) = mpsc::channel();
    let (tx, _commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    for (keys, expected) in [
        ("escape", (false, false, false)),
        ("down enter", (true, false, false)),
        ("down down enter", (true, true, false)),
        ("down down down down enter", (true, true, true)),
    ] {
        click(window, "main-menu");
        window.simulate_keystrokes(keys);
        main.read_with(window, |m, _| {
            assert_eq!(
                (m.audience_window.is_some(), m.statistics_window.is_some(), m.settings_window.is_some()),
                expected,
            );
        });
    }
}

#[gpui::test]
fn mobile_menu_reopens_the_live_qr_and_stops_sharing(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (_events, rx) = mpsc::channel();
    let (tx, _commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    // Exercise the real listener without requiring (or exposing) a LAN on CI.
    main.update(cx, |view, cx| {
        view.ensure_mobile_share(|initial| crate::mobile_share::MobileShare::listen(
            std::net::Ipv4Addr::LOCALHOST, initial,
        ), cx).unwrap();
    });
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    for pass in 0..2 {
        click(window, "main-menu");
        window.simulate_keystrokes("down down down enter");
        let handle = main.read_with(window, |v, _| v.mobile_window.unwrap());
        let mut qr_window = VisualTestContext::from_window(handle, window);
        qr_window.run_until_parked();
        assert!(qr_window.debug_bounds("mobile-share-qr").is_some());
        assert!(window.debug_bounds("mobile-share-qr").is_none());
        if pass == 0 {
            // The original toolbar remains interactive. Opening the menu item
            // again focuses the existing QR window instead of stacking overlays.
            click(window, "main-menu");
            window.simulate_keystrokes("down down down enter");
            assert_eq!(main.read_with(window, |v, _| v.mobile_window), Some(handle));
            qr_window.update(|w, _| w.remove_window());
            assert!(main.read_with(window, |v, _| v.mobile_share.is_some()));
        } else {
            click(&mut qr_window, "stop-mobile-share");
            assert!(main.read_with(window, |v, _| v.mobile_share.is_none()));
        }
        assert!(!window.windows().contains(&handle));
    }
}

fn popup_message(uid: u64, text: &str) -> DanmuMessage {
    DanmuMessage::from_raw(&json!({"info": [[], text, [uid, "小满"]]}), None).unwrap()
}

fn popup_request(commands: &mpsc::Receiver<UiCommand>, expected_uid: u64) -> u64 {
    let mut requests = commands.try_iter().filter_map(|cmd| match cmd {
        UiCommand::FetchUserInfo { uid, request_id } => Some((uid, request_id)),
        _ => None,
    });
    let (uid, id) = requests.next().unwrap();
    assert_eq!(uid, expected_uid);
    assert!(requests.next().is_none());
    id
}

#[gpui::test]
fn user_popup_retries_only_the_current_lookup_and_rejects_late_results(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 123, 1)).unwrap();
    events.send(RoomEvent::NewDanmu(popup_message(42, "你好")).in_session(1)).unwrap();
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    let flush = |window: &mut VisualTestContext| {
        main.update(window, |_, cx| cx.notify());
        window.run_until_parked();
    };
    let fail = |uid, request_id| Event::UserInfoFetched { uid, request_id, result: Err(()) };
    let success = |request_id| Event::UserInfoFetched {
        uid: 42,
        request_id,
        result: Ok(serde_json::from_value(json!({
            "mid": 42, "name": "小满", "face": "", "sign": "", "level": 5
        })).unwrap()),
    };
    click(window, "user-0");
    let first = popup_request(&commands, 42);
    events.send(fail(43, first)).unwrap();
    flush(window);
    assert!(window.debug_bounds("user-info-loading").is_some());
    events.send(fail(42, first)).unwrap();
    flush(window);
    assert!(window.debug_bounds("user-info-loading").is_none());
    click(window, "retry-user-info");
    let retry = popup_request(&commands, 42);
    assert_ne!(first, retry);
    events.send(success(first)).unwrap();
    events.send(fail(42, first)).unwrap();
    flush(window);
    assert!(window.debug_bounds("user-info-loading").is_some());
    assert!(window.debug_bounds("retry-user-info").is_none());

    click(window, "close-card-btn");
    events.send(fail(42, retry)).unwrap();
    flush(window);
    assert!(window.debug_bounds("close-card-btn").is_none());
    click(window, "user-0");
    let reopened = popup_request(&commands, 42);
    assert_ne!(retry, reopened);
    events.send(success(retry)).unwrap();
    events.send(fail(42, retry)).unwrap();
    flush(window);
    assert!(window.debug_bounds("user-info-loading").is_some());
    events.send(success(reopened)).unwrap();
    events.send(fail(42, reopened)).unwrap();
    flush(window);
    assert!(window.debug_bounds("close-card-btn").is_some());
    assert!(window.debug_bounds("user-info-loading").is_none());
    assert!(window.debug_bounds("retry-user-info").is_none());
}

#[gpui::test]
fn user_popup_caches_sqlite_history_until_relevant_danmu_or_reopen(cx: &mut TestAppContext) {
    use jlivertool_core::database::Database;
    use std::sync::Arc;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let db = Arc::new(Database::in_memory().unwrap());
    let msg = popup_message(42, "你好");
    db.insert_danmu(123, &msg).unwrap();
    db.insert_danmu(456, &msg).unwrap();
    db.insert_danmu(123, &popup_message(43, "其他用户")).unwrap();
    events.send(snapshot(1, 123, 1)).unwrap();
    events.send(RoomEvent::NewDanmu(msg.clone()).in_session(1)).unwrap();
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.set_database(db.clone());
        main
    });
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    let flush = |window: &mut VisualTestContext| {
        main.update(window, |_, cx| cx.notify());
        window.run_until_parked();
    };
    click(window, "user-0");
    let request_id = popup_request(&commands, 42);
    assert!(window.debug_bounds("history-row-0").is_some());
    assert!(window.debug_bounds("history-row-1").is_none());

    // Silent writes distinguish a cached snapshot from a read on every frame.
    db.insert_danmu(123, &msg).unwrap();
    let mut generated = msg.clone();
    generated.is_generated = true;
    events.send(RoomEvent::NewDanmu(generated).in_session(1)).unwrap();
    events.send(RoomEvent::NewDanmu(msg.clone()).in_session(0)).unwrap();
    events.send(RoomEvent::NewDanmu(popup_message(43, "别人")).in_session(1)).unwrap();
    events.send(Event::UserInfoFetched { uid: 42, request_id, result: Err(()) }).unwrap();
    flush(window);
    assert!(window.debug_bounds("history-row-1").is_none());
    click(window, "retry-user-info");
    assert!(window.debug_bounds("history-row-1").is_none());
    let retry = popup_request(&commands, 42);
    for _ in 0..2 {
        events.send(RoomEvent::NewDanmu(msg.clone()).in_session(1)).unwrap();
    }
    flush(window);
    assert!(window.debug_bounds("history-row-1").is_some());
    assert!(window.debug_bounds("history-row-2").is_none());
    db.insert_danmu(123, &msg).unwrap();
    flush(window);
    assert!(window.debug_bounds("history-row-2").is_none());
    click(window, "close-card-btn");
    click(window, "user-0");
    assert!(window.debug_bounds("history-row-2").is_some());
    assert_ne!(popup_request(&commands, 42), retry);

    events.send(snapshot(2, 123, 1)).unwrap();
    flush(window);
    assert!(window.debug_bounds("close-card-btn").is_none());
    click(window, "user-0");
    events.send(RoomEvent::DataCleared(ClearScope::AllHistory).in_session(2)).unwrap();
    flush(window);
    assert!(window.debug_bounds("close-card-btn").is_none());
}

#[gpui::test]
fn user_popup_coalesces_reads_and_discards_in_flight_results_on_room_switch(cx: &mut TestAppContext) {
    use jlivertool_core::database::Database;
    use std::sync::Arc;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 123, 1)).unwrap();
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    let db = Arc::new(Database::in_memory().unwrap());
    let msg = popup_message(42, "旧房间");
    db.insert_danmu(123, &msg).unwrap();
    // Keep the background executor parked until the same viewer opens in the new room.
    main.update(window, |view, cx| {
        view.set_database(db.clone());
        let holders = Arc::strong_count(&db);
        view.open_user_info(msg.sender.clone(), cx);
        let old = popup_request(&commands, 42);
        for _ in 0..3 {
            events.send(RoomEvent::NewDanmu(msg.clone()).in_session(1)).unwrap();
            view.process_events(cx);
        }
        assert_eq!(Arc::strong_count(&db), holders + 1, "one pending query");
        // No second query to mask a stale publication.
        view.database = None;
        events.send(snapshot(2, 456, 1)).unwrap();
        view.process_events(cx);
        assert!(view.selected_user.is_none());
        view.open_user_info(msg.sender, cx);
        assert_ne!(popup_request(&commands, 42), old);
        events.send(Event::UserInfoFetched { uid: 42, request_id: old, result: Err(()) }).unwrap();
    });
    window.run_until_parked();
    assert!(window.debug_bounds("user-info-loading").is_some());
    assert!(window.debug_bounds("danmu-history-container").is_none());
}

#[gpui::test]
fn history_scrolls_to_the_last_record_without_scrolling_the_feed(cx: &mut TestAppContext) {
    use gpui::{point, px, size, ScrollDelta, ScrollEvent};
    use jlivertool_core::{database::Database, types::RoomId};

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, _) = mpsc::channel();
    let db = Database::in_memory().unwrap();
    for i in 0..50 {
        let msg = DanmuMessage::from_raw(
            &json!({"info":[[],format!("第 {i} 条发言"),[42,"小满"]]}),
            None,
        )
        .unwrap();
        db.insert_danmu(123, &msg).unwrap();
        events.send(RoomEvent::NewDanmu(msg).in_session(0)).unwrap();
    }
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.room = Some(RoomId::new(0, 123, 7));
        main.set_database(db.into());
        main
    });
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    window.simulate_resize(size(px(550.), px(600.)));
    window.run_until_parked();
    click(window, "user-49");
    assert!(window.debug_bounds("retry-user-info").is_some(), "command channel closed");
    let viewport = window.debug_bounds("danmu-history-container").unwrap();
    let first = window.debug_bounds("history-row-0").unwrap();
    for delta in [-5000., 5000.] {
        window.simulate_event(ScrollEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        window.run_until_parked();
        if delta < 0. {
            let last = window.debug_bounds("history-row-49").unwrap();
            assert!(
                last.top() >= viewport.top() && last.bottom() <= viewport.bottom(),
                "{last:?} outside {viewport:?}"
            );
        } else {
            assert_eq!(window.debug_bounds("history-row-0"), Some(first));
        }
        assert!(!main.read_with(window, |m, cx| m.feed.read(cx).is_reading_history(cx)));
    }
}

#[gpui::test]
fn composer_keeps_equal_edge_insets_when_focused(cx: &mut TestAppContext) {
    use gpui::{px, size};
    cx.update(gpui::init);
    let (_events, rx) = mpsc::channel();
    let (tx, _commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    click(window, "danmu-composer");
    for width in [320., 480.] {
        let viewport = size(px(width), px(360.));
        window.simulate_resize(viewport);
        window.run_until_parked();
        let field = window.debug_bounds("danmu-composer").unwrap();
        let button = window.debug_bounds("send-btn").unwrap();
        assert_eq!(field.size.height, px(32.));
        assert_eq!(
            (field.top(), field.bottom()),
            (button.top(), button.bottom())
        );
        assert_eq!(field.left(), px(12.));
        assert_eq!(viewport.width - button.right(), field.left());
        assert_eq!(viewport.height - button.bottom(), field.left());
    }
}

#[gpui::test]
fn debug_count_appends_independent_local_messages(cx: &mut TestAppContext) {
    let (_events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    cx.update(gpui::init);
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    main.update(cx, |view, cx| {
        view.submit_input("/debug gift 10 粉丝团灯牌", cx);
        view.submit_input("/debug sc 2", cx);
        view.submit_input("/debug guard 2", cx);
        view.submit_input("/debug danmu 2 666", cx);
        for bad in ["0", "-1", "201", "9999999999999999999999999999"] {
            view.submit_input(&format!("/debug danmu {bad} 不应生成"), cx);
        }
        let mut messages = view.feed.read(cx).visible_messages();
        let mut ids = std::collections::HashSet::new();
        for _ in 0..10 {
            let Some(DisplayMessage::Gift(g)) = messages.next() else { panic!("missing gift") };
            assert_eq!((g.num, g.gift_info.name.as_str()), (1, "粉丝团灯牌"));
            assert!(ids.insert(&g.id));
        }
        for _ in 0..2 {
            assert!(matches!(messages.next(), Some(DisplayMessage::SuperChat(sc)) if sc.message == "测试内容" && ids.insert(&sc.id)));
        }
        for _ in 0..2 {
            assert!(matches!(messages.next(), Some(DisplayMessage::Guard(g)) if g.num == 1 && ids.insert(&g.id)));
        }
        for _ in 0..2 {
            assert!(matches!(messages.next(), Some(DisplayMessage::Danmu(d)) if d.content == "666"));
        }
        assert!(messages.next().is_none());
    });
    assert!(!commands
        .try_iter()
        .any(|c| matches!(c, UiCommand::Room { command: RoomCommand::Authenticated { .. }, .. })));
}

#[gpui::test]
fn composer_routes_enter_and_send_button_without_broadcasting_commands(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (_events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    click(window, "danmu-composer");
    window.simulate_input("/de");
    window.simulate_keystrokes("enter");
    window.simulate_input("sc 离线测试");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    main.update(window, |view, _| {
        view.room = Some(jlivertool_core::types::RoomId::new(0, 42, 7));
        view.room_session = 12;
        view.logged_in = true;
        view.login = 4;
    });
    click(window, "danmu-composer");
    window.simulate_input("/debug sc 按钮测试");
    click(window, "send-btn");
    main.read_with(window, |view, cx| {
        let sc: Vec<_> = view
            .feed
            .read(cx)
            .visible_messages()
            .map(|m| match m {
                DisplayMessage::SuperChat(sc) => sc.message.as_str(),
                _ => panic!("expected a local SC"),
            })
            .collect();
        assert_eq!(sc, ["离线测试", "按钮测试"]);
    });
    for text in [
        "/",
        "/bad",
        "  //hello",
        "/title",
        "/bye extra",
        "/debug typo",
    ] {
        main.update(window, |view, cx| view.submit_input(text, cx));
    }
    click(window, "danmu-composer");
    window.simulate_input("今天 / 明天");
    click(window, "send-btn");
    let sent: Vec<_> = commands
        .try_iter()
        .filter_map(|cmd| match cmd {
            UiCommand::Room {
                session,
                command: RoomCommand::Authenticated { login, action: RoomAction::SendDanmu { message, .. } },
            } => Some((session, login, message)),
            UiCommand::Room { command: RoomCommand::Authenticated { .. }, .. } => {
                panic!("unexpected room command")
            }
            _ => None,
        })
        .collect();
    assert_eq!(sent, [(12, 4, "今天 / 明天".into())]);
}

#[gpui::test]
fn room_entry_restores_only_rows_before_queued_live_danmus(cx: &mut TestAppContext) {
    use jlivertool_core::database::Database;
    use std::sync::Arc;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, _) = mpsc::channel();
    let db = Arc::new(Database::in_memory().unwrap());
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.set_database(db.clone());
        main
    });
    let message = |text: &str| {
        DanmuMessage::from_raw(&json!({"info": [[], text, [42, "小满"]]}), None).unwrap()
    };
    let repeated = message("同一条");
    db.insert_danmu(123, &repeated).unwrap();
    let update = |status| {
        let boundary = db.danmu_high_water_mark().unwrap();
        events.send(snapshot_at(1, 123, status, boundary)).unwrap();
    };
    let send = |msg| events.send(RoomEvent::NewDanmu(msg).in_session(1)).unwrap();
    update(0);
    send(message("仅实时"));
    // Both writes commit before GPUI drains UpdateRoom. Neither is a replay.
    for _ in 0..2 {
        db.insert_danmu(123, &repeated).unwrap();
        send(repeated.clone());
    }
    main.update(cx, |m, cx| m.process_events(cx));
    let expected = ["同一条", "仅实时", "同一条", "同一条"];
    assert_eq!(visible_messages(&main, cx), expected);

    // A same-room refresh must preserve even rows that aren't in SQLite.
    update(1);
    main.update(cx, |m, cx| m.process_events(cx));
    assert_eq!(visible_messages(&main, cx), expected);
    let phone = main.read_with(cx, |m, cx| m.feed.read(cx).snapshot("dark".into()));
    let contents = phone.rows.iter().map(|(_, row)| match row.as_ref() {
        DisplayMessage::Danmu(msg) => msg.content.as_str(),
        _ => panic!("expected a danmu"),
    });
    assert_eq!(contents.collect::<Vec<_>>(), expected);
}

#[gpui::test]
fn failed_danmu_retries_only_on_request_and_preserves_the_next_input(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(snapshot(1, 111, 1)).unwrap();
    events.send(Event::LoginStatusChanged { login: 1, logged_in: true, user_info: None }).unwrap();
    let (_, window) = cx.add_window_view(|w, cx| Root::new(main.clone(), w, cx));
    let sent = || {
        let command = commands.try_iter().find(|c| matches!(c, UiCommand::Room { .. })).unwrap();
        let UiCommand::Room { session: 1, command: RoomCommand::Authenticated {
            login: 1, action: RoomAction::SendDanmu { request_id, message },
        } } = command else { panic!("expected send, got {command:?}") };
        assert_eq!(message, "第一条");
        request_id
    };
    let result = |session, login, request_id, success| {
        events.send(RoomEvent::ActionFinished {
            login, operation: RoomOperation::SendDanmu { request_id }, success,
        }.in_session(session)).unwrap();
    };
    let drain = |window: &mut VisualTestContext| {
        main.update(window, |view, cx| {
            view.process_events(cx);
            cx.notify();
        });
        window.run_until_parked();
    };
    let editor = |window: &VisualTestContext| main.read_with(window, |m, cx| {
        m.input_state.as_ref().unwrap().read(cx).text().to_string()
    });

    click(window, "danmu-composer");
    window.simulate_input("第一条");
    click(window, "send-btn");
    let first = sent();
    click(window, "danmu-composer");
    window.simulate_input("第二条");
    click(window, "send-btn");
    assert!(commands.try_recv().is_err());
    result(0, 1, first, false);
    result(1, 0, first, false);
    result(1, 1, first + 1, false);
    drain(window);
    assert!(window.debug_bounds("retry-danmu").is_none());
    result(1, 1, first, false);
    drain(window);
    assert_eq!(editor(window), "第二条");
    assert!(commands.try_recv().is_err());
    click(window, "retry-danmu");
    let second = sent();
    assert_ne!(first, second);
    result(1, 1, first, true);
    drain(window);
    assert!(main.read_with(window, |m, _| m.danmu_draft.is_some()));
    result(1, 1, second, true);
    result(1, 1, second, false);
    drain(window);
    assert!(main.read_with(window, |m, _| m.danmu_draft.is_none()));
    assert_eq!(editor(window), "第二条");
    assert!(commands.try_recv().is_err());
}

#[gpui::test]
fn action_feedback_and_failed_drafts_do_not_cross_sessions(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let login = |login| Event::LoginStatusChanged { login, logged_in: true, user_info: None };
    events.send(snapshot(1, 111, 1)).unwrap();
    events.send(login(1)).unwrap();
    let result = |operation, success| RoomEvent::ActionFinished { login: 1, operation, success }.in_session(1);
    main.update(cx, |view, cx| {
        for (operation, label) in [
            (RoomOperation::StartLive, "开播失败"),
            (RoomOperation::StopLive, "停播失败"),
            (RoomOperation::UpdateRoomTitle, "标题更新失败"),
        ] {
            events.send(result(operation, false)).unwrap();
            view.process_events(cx);
            assert!(view.setting_view.read(cx).action_error().unwrap().contains(label));
            events.send(result(operation, true)).unwrap();
            view.process_events(cx);
            assert!(view.setting_view.read(cx).action_error().is_none());
        }
        view.submit_input("旧账号", cx);
        let id = view.danmu_draft.as_ref().unwrap().request_id;
        commands.try_recv().unwrap();
        events.send(result(RoomOperation::SendDanmu { request_id: id }, false)).unwrap();
        view.process_events(cx);
        assert!(view.danmu_draft.as_ref().unwrap().failed);
        events.send(login(2)).unwrap();
        events.send(result(RoomOperation::StopLive, false)).unwrap();
        view.process_events(cx);
        view.resolve_failed_send(id, true, cx);
        assert!(view.setting_view.read(cx).action_error().is_none());
        assert!(view.danmu_draft.is_none() && commands.try_recv().is_err());
        view.submit_input("旧房间", cx);
        let id = view.danmu_draft.as_ref().unwrap().request_id;
        commands.try_recv().unwrap();
        events.send(snapshot(2, 222, 0)).unwrap();
        events.send(RoomEvent::ActionFinished {
            login: 2, operation: RoomOperation::SendDanmu { request_id: id }, success: false,
        }.in_session(1)).unwrap();
        view.process_events(cx);
        assert!(view.danmu_draft.is_none());
        drop(commands);
        view.submit_input("发送通道已关闭", cx);
        let draft = view.danmu_draft.as_ref().unwrap();
        assert!(draft.failed);
        view.resolve_failed_send(draft.request_id, false, cx);
        assert!(view.danmu_draft.is_none());
    });
}

#[gpui::test]
fn room_input_rejects_invalid_ids_and_ignores_superseded_results(cx: &mut TestAppContext) {
    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    let settings = main.read_with(cx, |m, _| m.setting_view.clone());
    let (_, window) = cx.add_window_view(|w, cx| Root::new(settings, w, cx));
    click(window, "confirm-room-btn");
    assert!(window.debug_bounds("room-error").is_some());
    click(window, "room-number");
    window.simulate_input("0");
    click(window, "confirm-room-btn");
    assert!(window.debug_bounds("room-error").is_some());
    assert!(commands.try_recv().is_err());
    let submit = |window: &mut VisualTestContext| {
        click(window, "confirm-room-btn");
        let UiCommand::ChangeRoom { request_id, room_id: 111 } = commands.try_recv().unwrap()
            else { panic!("expected switch") };
        assert!(window.debug_bounds("room-error").is_none());
        request_id
    };
    let finish = |window: &mut VisualTestContext, request_id, success| {
        events.send(Event::RoomSwitchFinished { request_id, success }).unwrap();
        main.update(window, |view, cx| view.process_events(cx));
        window.run_until_parked();
    };
    events.send(snapshot(1, 111, 1)).unwrap();
    main.update(window, |view, cx| view.process_events(cx));
    window.run_until_parked();
    let first = submit(window);
    let second = submit(window);
    finish(window, first, false);
    assert!(window.debug_bounds("room-error").is_none());
    finish(window, second, false);
    assert!(window.debug_bounds("room-error").is_some());
    assert_eq!(main.read_with(window, |m, _| m.room_session), 1);
    let last = submit(window);
    // A rejected input doesn't cancel the in-flight request.
    click(window, "room-number");
    window.simulate_input("x");
    click(window, "confirm-room-btn");
    assert!(window.debug_bounds("room-error").is_some());
    assert!(commands.try_recv().is_err());
    finish(window, last, true);
    finish(window, last, false);
    assert!(window.debug_bounds("room-error").is_none());
}

#[gpui::test]
fn danmu_limit_applies_to_room_history_and_live_settings(cx: &mut TestAppContext) {
    use jlivertool_core::database::Database;

    cx.update(gpui::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let db = Database::in_memory().unwrap();
    let message = |i: usize| {
        DanmuMessage::from_raw(&json!({"info":[[], i.to_string(), [42,"小满"]]}), None).unwrap()
    };
    for i in 0..505 {
        db.insert_danmu(123, &message(i)).unwrap();
    }
    events.send(Event::ConfigLoaded {
        always_on_top: false,
        guard_effect: false,
        level_effect: false,
        opacity: 1.,
        lite_mode: false,
        medal_display: true,
        interact_display: false,
        gift_display: true,
        theme: "dark".into(),
        font_size: 14.,
        tts_enabled: false,
        tts_gift_enabled: false,
        tts_sc_enabled: false,
        tts_volume: 1.,
        max_danmu_count: 500,
        log_level: "info".into(),
        auto_update_check: false,
    }).unwrap();
    let boundary = db.danmu_high_water_mark().unwrap();
    events.send(snapshot_at(1, 123, 1, boundary)).unwrap();
    let main = cx.new(|cx| {
        let mut main = MainView::new(rx, tx, Default::default(), cx);
        main.set_database(db.into());
        main
    });
    cx.add_window(|window, cx| Root::new(main.clone(), window, cx));
    let settings = cx.read(|cx| main.read(cx).setting_view().clone());
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(settings, window, cx));
    let expected = |range: std::ops::Range<usize>| range.map(|i| i.to_string()).collect::<Vec<_>>();
    assert_eq!(visible_messages(&main, cx), expected(5..505));

    click(cx, "高级设置");
    click(cx, "max-danmu-50");
    assert_eq!(visible_messages(&main, cx), expected(455..505));
    assert!(commands.try_iter().any(|cmd| matches!(
        cmd,
        UiCommand::UpdateAdvancedSettings { max_danmu: 50, .. }
    )));
    events.send(RoomEvent::NewDanmu(message(505)).in_session(1)).unwrap();
    main.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(visible_messages(&main, cx), expected(456..506));
}

#[gpui::test]
fn gift_switch_hides_and_restores_the_feed_in_arrival_order(cx: &mut TestAppContext) {
    cx.update(gpui::component::init);
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    let main = cx.new(|cx| MainView::new(rx, tx, Default::default(), cx));
    events.send(gift("鲜花")).unwrap();
    let danmu = DanmuMessage::from_raw(&json!({"info": [[], "你好", [1, "观众"]]}), None).unwrap();
    events.send(RoomEvent::NewDanmu(danmu).in_session(0)).unwrap();

    cx.add_window(|window, cx| Root::new(main.clone(), window, cx));
    let settings = cx.read(|cx| main.read(cx).setting_view().clone());
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(settings, window, cx));
    assert_eq!(visible_messages(&main, cx), ["鲜花", "你好"]);

    click(cx, "窗口设置");
    click(cx, "gift-display-switch");
    assert!(commands.try_iter().any(|cmd| matches!(
        cmd,
        UiCommand::UpdateWindowSettings {
            gift_display: false,
            ..
        }
    )));
    assert_eq!(visible_messages(&main, cx), ["你好"]);

    events.send(gift("星星")).unwrap();
    main.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(visible_messages(&main, cx), ["你好"]);

    click(cx, "gift-display-switch");
    assert_eq!(visible_messages(&main, cx), ["鲜花", "你好", "星星"]);
}
