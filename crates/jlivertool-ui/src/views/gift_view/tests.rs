use super::{DisplayMessage, GiftEntry, GiftView};
use gpui::{
    point, px, size, AppContext, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
};
use gpui::component::Root;
use jlivertool_core::database::Database;
use jlivertool_core::messages::{GiftMessage, GuardMessage};
use serde_json::json;
use std::{sync::Arc, time::Duration};

fn sample_records(cx: &mut TestAppContext) -> Entity<GiftView> {
    cx.update(gpui::component::init);
    let view = cx.new(GiftView::new);
    view.update(cx, |view, cx| {
        let mut gift = GiftMessage::from_raw(
            &json!({"data": {"uid": 1, "uname": "观众", "giftName": "花", "giftId": 1, "price": 500, "num": 2}}),
            1,
        )
        .unwrap();
        gift.id = "flower".into();
        gift.timestamp = 1;
        view.add_gift(gift, cx);
        view.add_guard(
            GuardMessage {
                id: "captain".into(),
                room: 1,
                sender: Default::default(),
                num: 1,
                unit: "月".into(),
                guard_level: 3,
                price: 138_000,
                timestamp: 2,
                archived: false,
            },
            cx,
        );
    });
    view
}

fn open<'a>(view: &Entity<GiftView>, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    let (_, window) = cx.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
    window.simulate_resize(size(px(400.0), px(300.0)));
    window.run_until_parked();
    window
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not visible"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn amount_filters_stay_live_when_collapsed_and_survive_a_new_host_window(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let window = open(&view, cx);
    assert!(window.debug_bounds("gift-min").is_none());
    click(window, "gift-filters");
    click(window, "gift-min");
    window.simulate_input("0.8");
    click(window, "gift-max");
    window.simulate_input("2");
    click(window, "gift-filters");
    assert!(window.debug_bounds("gift-min").is_none());
    assert!(
        window.debug_bounds("gift-archive-flower").is_some(),
        "range uses the total for both gifts"
    );
    assert!(window.debug_bounds("gift-archive-captain").is_none());

    window.update(|window, _| window.remove_window());
    let window = open(&view, cx);
    click(window, "gift-filters");
    click(window, "gift-max");
    window.simulate_keystrokes("backspace");
    assert!(
        window.debug_bounds("gift-archive-captain").is_some(),
        "an empty maximum removes the upper bound"
    );
    view.read_with(window, |view, _| assert_eq!(view.min_value, 0.8));
}

#[gpui::test]
fn record_actions_stay_beside_the_sender_in_a_narrow_panel(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let window = open(&view, cx);
    for width in [400., 300.] {
        window.simulate_resize(size(px(width), px(300.)));
        window.run_until_parked();
        let sender = window.debug_bounds("gift-user-0").unwrap();
        let archive = window.debug_bounds("gift-archive-flower").unwrap();
        let delete = window.debug_bounds("gift-delete-flower").unwrap();
        assert!(archive.left() >= sender.right());
        assert!(archive.top() <= sender.center().y && sender.center().y <= archive.bottom());
        assert_eq!(archive.top(), delete.top());
        assert!(delete.left() >= archive.right() && delete.right() <= px(width));
    }
}

#[gpui::test]
fn archive_and_restore_are_single_click_actions(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let window = open(&view, cx);
    click(window, "gift-archive-captain");
    assert!(window.debug_bounds("gift-delete-captain").is_none());
    view.update(window, |view, cx| {
        view.show_archived = true;
        view.invalidate_cache();
        cx.notify();
    });
    window.run_until_parked();
    click(window, "gift-restore-captain");
    assert!(window.debug_bounds("gift-archive-captain").is_some());
    assert!(window.debug_bounds("gift-archive-flower").is_some());
}

#[gpui::test]
fn filtered_frames_share_rows_and_keep_their_archive_state(cx: &mut TestAppContext) {
    use std::rc::Rc;

    let view = sample_records(cx);
    view.update(cx, |view, cx| {
        let before = view.filtered_gift_list();
        assert!(Rc::ptr_eq(&before, &view.filtered_gift_list()));
        view.toggle_archived("captain", cx);
        let after = view.filtered_gift_list();
        assert_eq!(after.len(), 1);
        assert!(Rc::ptr_eq(&before[0], &after[0]));
        assert_eq!(before[1].id(), "captain");
        assert!(!before[1].archived());
    });
}

fn save_records(view: &GiftView, db: &Database) {
    for entry in &view.gift_list {
        match entry.as_ref() {
            GiftEntry::Gift(gift) => db.insert_gift(gift).unwrap(),
            GiftEntry::Guard(guard) => db.insert_guard(guard).unwrap(),
        };
    }
}

fn history_pair() -> (GiftMessage, GuardMessage) {
    let body = json!({"data": {
        "uid": 1, "uname": "观众", "giftName": "花", "giftId": 1,
        "username": "观众", "guard_level": 3
    }});
    (
        GiftMessage::from_raw(&body, 1).unwrap(),
        GuardMessage::from_raw(&body, 1).unwrap(),
    )
}

fn assert_visible_ids(view: &mut GiftView, expected: &[&str]) {
    let rows = view.filtered_gift_list();
    assert_eq!(
        rows.iter().map(|row| row.id()).collect::<Vec<_>>(),
        expected
    );
    let mobile = view.mobile_records();
    let ids: Vec<_> = mobile
        .iter()
        .map(|row| match row {
            DisplayMessage::Gift(gift) => gift.id.as_str(),
            DisplayMessage::Guard(guard) => guard.id.as_str(),
            _ => panic!("unexpected non-gift record"),
        })
        .collect();
    assert_eq!(ids, expected);
}

#[gpui::test]
fn late_and_tied_gifts_and_guards_match_mobile_and_reload(cx: &mut TestAppContext) {
    let db = Arc::new(Database::in_memory().unwrap());
    let (mut gift, mut guard) = history_pair();
    cx.new(GiftView::new).update(cx, |view, cx| {
        view.load_from_database(&db, 1, cx);
        for (id, timestamp) in [("9", 2), ("1", 1)] {
            guard.id = id.into();
            guard.timestamp = timestamp;
            view.add_guard(guard.clone(), cx);
        }
        assert_visible_ids(view, &["1", "9"]);
        for (id, timestamp) in [("3", 3), ("10", 2), ("4", 4)] {
            gift.id = id.into();
            gift.timestamp = timestamp;
            gift.archived = id == "4";
            view.add_gift(gift.clone(), cx);
        }
        save_records(view, &db);
        db.set_gift_archived("4", true).unwrap();
        assert_visible_ids(view, &["1", "10", "9", "3"]);
        view.show_archived = true;
        view.invalidate_cache();
        assert_visible_ids(view, &["4", "1", "10", "9", "3"]);

        view.toggle_archived("9", cx);
        view.toggle_archived("10", cx);
        assert_visible_ids(view, &["10", "9", "4", "1", "3"]);
        view.load_from_database(&db, 1, cx);
        assert_visible_ids(view, &["10", "9", "4", "1", "3"]);
        view.toggle_archived("10", cx);
        view.toggle_archived("9", cx);
        assert_visible_ids(view, &["4", "1", "10", "9", "3"]);
    });
}

#[gpui::test]
fn restores_all_400_gifts_without_guards_in_the_room(cx: &mut TestAppContext) {
    let db = Arc::new(Database::in_memory().unwrap());
    let (mut gift, mut guard) = history_pair();
    for n in 1..=400 {
        gift.id = format!("gift-{n}");
        gift.timestamp = n;
        db.insert_gift(&gift).unwrap();
    }
    gift.room = 2;
    gift.id = "other".into();
    gift.timestamp = 401;
    guard.room = 2;
    guard.timestamp = 402;
    db.insert_gift(&gift).unwrap();
    db.insert_guard(&guard).unwrap();

    cx.new(GiftView::new).update(cx, |view, cx| {
        view.load_from_database(&db, 1, cx);
        assert!(view.gift_list.iter().map(|e| e.timestamp()).eq(1..=400));
    });
}

#[gpui::test]
fn restores_latest_500_across_tables_before_grouping_archived_rows(cx: &mut TestAppContext) {
    let db = Arc::new(Database::in_memory().unwrap());
    let (mut gift, mut guard) = history_pair();
    for n in 1..=600 {
        if n % 3 == 0 {
            guard.id = format!("guard-{n}");
            guard.timestamp = n;
            db.insert_guard(&guard).unwrap();
        } else {
            gift.id = format!("gift-{n}");
            gift.timestamp = n;
            db.insert_gift(&gift).unwrap();
        }
    }
    db.set_gift_archived("gift-599", true).unwrap();
    db.set_guard_archived("guard-600", true).unwrap();

    cx.new(GiftView::new).update(cx, |view, cx| {
        view.load_from_database(&db, 1, cx);
        let expected = [599, 600].into_iter().chain(101..599);
        assert!(view.gift_list.iter().map(|e| e.timestamp()).eq(expected));
        assert_eq!(view.visible_entries().count(), 498);

        gift.id = "gift-601".into();
        gift.timestamp = 601;
        view.add_gift(gift.clone(), cx);
        guard.id = "guard-602".into();
        guard.timestamp = 602;
        view.add_guard(guard, cx);
        gift.id = "delayed".into();
        gift.timestamp = 100;
        view.add_gift(gift, cx);
        let expected = [599, 600].into_iter().chain(103..599).chain([601, 602]);
        assert!(view.gift_list.iter().map(|e| e.timestamp()).eq(expected));
        assert_eq!(view.mobile_records().len(), 498);
    });
}

#[gpui::test]
fn timestamp_ties_use_ids_at_both_query_and_combined_limits(cx: &mut TestAppContext) {
    let db = Arc::new(Database::in_memory().unwrap());
    let (mut gift, mut guard) = history_pair();
    gift.timestamp = 1;
    guard.timestamp = 1;
    for n in 0..=500 {
        gift.id = format!("{n:03}-gift");
        guard.id = format!("{n:03}-guard");
        db.insert_gift(&gift).unwrap();
        db.insert_guard(&guard).unwrap();
    }

    cx.new(GiftView::new).update(cx, |view, cx| {
        view.load_from_database(&db, 1, cx);
        let expected = (251..=500).flat_map(|n| [format!("{n}-gift"), format!("{n}-guard")]);
        assert!(view.gift_list.iter().map(|e| e.id()).eq(expected));
    });
}

#[gpui::test]
fn missing_rows_leave_gift_filters_and_mobile_records_intact(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let db = Arc::new(Database::in_memory().unwrap());
    view.update(cx, |view, cx| {
        save_records(view, &db);
        view.load_from_database(&db, 1, cx);
        view.toggle_archived("captain", cx);
        assert!(db.get_recent_guards(1, 1).unwrap()[0].archived);
        db.clear_room_gifts(1).unwrap();

        view.show_archived = true;
        let before = view.filtered_gift_list();
        let mobile = view.mobile_records();
        for (id, action) in [("flower", "归档"), ("captain", "恢复")] {
            view.toggle_archived(id, cx);
            assert_eq!(view.failed_action, Some(action));
            view.delete_entry(id, cx);
            assert_eq!(view.failed_action, Some("删除"));
            assert!(std::rc::Rc::ptr_eq(&before, &view.filtered_gift_list()));
            assert!(view.mobile_records() == mobile);
        }
        save_records(view, &db);
        view.toggle_archived("flower", cx);
        assert!(view.failed_action.is_none());
        assert!(db.get_recent_gifts(1, 1).unwrap()[0].archived);
    });
}

#[cfg(unix)]
#[gpui::test]
fn failed_gift_delete_and_clear_show_an_error_without_removing_rows(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let file = tempfile::NamedTempFile::new().unwrap();
    let db = Database::new(file.path()).unwrap();
    let uri = format!("file:{}?mode=ro", file.path().display());
    view.update(cx, |view, cx| {
        save_records(view, &db);
        let read_only = Arc::new(Database::new(uri.as_ref()).unwrap());
        view.load_from_database(&read_only, 1, cx);
    });
    let window = open(&view, cx);
    click(window, "gift-delete-flower");
    click(window, "gift-confirm-delete-flower");
    assert!(window.debug_bounds("history-error").is_some());
    assert!(window.debug_bounds("gift-delete-flower").is_some());
    click(window, "gift-more");
    window.simulate_keystrokes("up enter");
    window.simulate_prompt_answer("清空");
    window.run_until_parked();
    view.read_with(window, |view, _| {
        assert_eq!(view.failed_action, Some("清空"));
        assert_eq!(view.mobile_records().len(), 2);
    });

    // A pending prompt must not clear a different room.
    click(window, "gift-more");
    window.simulate_keystrokes("up enter");
    let mut other = db.get_recent_gifts(1, 1).unwrap().remove(0);
    other.id = "other".into();
    other.room = 2;
    db.insert_gift(&other).unwrap();
    view.update(window, |view, cx| view.load_from_database(&Arc::new(db), 2, cx));
    window.simulate_prompt_answer("清空");
    window.run_until_parked();
    view.read_with(window, |view, _| {
        assert!(view.failed_action.is_none());
        assert_eq!(view.mobile_records().len(), 1);
    });
}

#[gpui::test]
fn only_a_second_click_on_the_same_record_deletes_it(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let db = Arc::new(Database::in_memory().unwrap());
    view.update(cx, |view, cx| {
        save_records(view, &db);
        view.load_from_database(&db, 1, cx);
    });
    let window = open(&view, cx);
    click(window, "gift-delete-flower");
    click(window, "gift-delete-captain");
    let first = window.debug_bounds("gift-delete-flower").unwrap();
    click(window, "gift-delete-flower");
    assert_eq!(
        window.debug_bounds("gift-confirm-delete-flower"),
        Some(first)
    );
    assert!(window.debug_bounds("gift-delete-captain").is_some());
    assert_eq!(db.get_recent_gifts(1, 2).unwrap().len(), 1);
    assert_eq!(db.get_recent_guards(1, 2).unwrap().len(), 1);

    click(window, "gift-confirm-delete-flower");
    assert!(db.get_recent_gifts(1, 2).unwrap().is_empty());
    assert_eq!(db.get_recent_guards(1, 2).unwrap().len(), 1);
    click(window, "gift-delete-captain");
    // A fast second click is delivered with click_count 2 by the OS.
    let position = window
        .debug_bounds("gift-confirm-delete-captain")
        .unwrap()
        .center();
    window.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    window.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    assert!(db.get_recent_guards(1, 2).unwrap().is_empty());
    view.read_with(window, |view, _| assert!(view.gift_list.is_empty()));
}

#[gpui::test]
fn interrupted_delete_requires_a_new_first_click(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let window = open(&view, cx);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    click(window, "gift-delete-flower");
    click(window, "gift-filters");
    click(window, "gift-delete-flower");
    assert!(window.debug_bounds("gift-confirm-delete-flower").is_some());
    window.executor().advance_clock(Duration::from_secs(3));
    window.run_until_parked();
    click(window, "gift-delete-flower");
    let position = window
        .debug_bounds("gift-confirm-delete-flower")
        .unwrap()
        .center();
    window.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(20.0))),
        ..Default::default()
    });
    click(window, "gift-delete-flower");
    window.deactivate_window();
    assert!(window.debug_bounds("gift-delete-flower").is_some());
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    click(window, "gift-delete-flower");
    window.update(|window, _| window.remove_window());
    let window = open(&view, cx);
    click(window, "gift-delete-flower");
    assert!(window.debug_bounds("gift-confirm-delete-flower").is_some());
    view.read_with(window, |view, _| assert_eq!(view.gift_list.len(), 2));
}

#[gpui::test]
fn clearing_from_more_requires_explicit_confirmation(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let window = open(&view, cx);
    for (answer, remaining) in [("取消", 2), ("清空", 0)] {
        click(window, "gift-more");
        window.simulate_keystrokes("up enter");
        assert!(window.has_pending_prompt());
        view.read_with(window, |v, _| assert_eq!(v.gift_list.len(), 2));
        window.simulate_prompt_answer(answer);
        window.run_until_parked();
        view.read_with(window, |v, _| assert_eq!(v.gift_list.len(), remaining));
    }
}

#[gpui::test]
fn online_history_from_more_requires_a_logged_in_account(cx: &mut TestAppContext) {
    let view = sample_records(cx);
    let (tx, rx) = std::sync::mpsc::channel();
    view.update(cx, |view, cx| view.set_query_command_sender(tx, cx));
    let window = open(&view, cx);
    click(window, "gift-more");
    window.simulate_keystrokes("down enter");
    view.read_with(window, |v, _| assert!(v.online_window.is_none()));
    assert!(rx.try_recv().is_err());

    view.update(window, |view, cx| {
        view.set_online_account(Some((42, "主播".into())), cx);
    });
    click(window, "gift-more");
    window.simulate_keystrokes("down enter");
    view.read_with(window, |v, _| assert!(v.online_window.is_some()));
    assert!(matches!(
        rx.try_recv(),
        Ok(super::UiCommand::FetchOnlineGiftTypes {
            account_uid: 42,
            ..
        })
    ));
}
