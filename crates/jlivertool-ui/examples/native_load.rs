//! A native window for CPU/GPU profiling. No account, live connection, tray or user data.
#[cfg(unix)]
fn main() {
    use gpui::component::Root;
    use gpui::http_client::{AsyncBody, FakeHttpClient, Response};
    use gpui::*;
    use jlivertool_core::{
        events::RoomEvent, messages::DanmuMessage, messages::SuperChatMessage, ConfigStore,
    };
    use jlivertool_ui::{assets::UiAssets, views::MainView};
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    let mode = std::env::args().nth(1).unwrap_or_else(|| "idle".into());
    assert!(
        matches!(
            mode.as_str(),
            "idle" | "chat" | "emoji" | "dashboard-chat" | "dashboard-emoji"
        ),
        "expected idle, chat, emoji, dashboard-chat or dashboard-emoji"
    );
    let dashboard = mode.starts_with("dashboard-");
    let emoji = mode.ends_with("emoji");
    let live = mode.ends_with("chat");
    let config_dir = tempfile::tempdir().unwrap();
    let config = ConfigStore::with_path(config_dir.path().join("config.json")).unwrap();

    // Distinct black/white frames, 20 hundredths of a second apiece. The real
    // asset loader decodes and paints this GIF, without reaching an HTTP server.
    const GIF: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff\
        \x21\xf9\x04\0\x14\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\
        \x21\xf9\x04\0\x14\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x4c\x01\0\x3b";
    let http = FakeHttpClient::create(|_| async {
        Ok(Response::builder().body(AsyncBody::from_bytes(GIF.into()))?)
    });
    let text = DanmuMessage::from_raw(&json!({"info":[[], "今晚的直播很好看", [7,"观众"]]}), None)
        .unwrap();
    let mut icon = text.clone();
    icon.emoji_content = Some(
        serde_json::from_value(json!({
            "bulge_display":0, "emoticon_unique":"bench", "height":1, "width":1,
            "in_player_area":0, "is_dynamic":1, "url":"https://example.invalid/fixture.gif"
        }))
        .unwrap(),
    );
    let (tx, rx) = mpsc::channel();
    if dashboard {
        for i in 0..120 {
            let sc = SuperChatMessage::from_raw(
                &json!({"data":{
                    "id":i+1, "uid":7, "user_info":{"uname":"观众"},
                    "price":30,"message":"感谢直播！", "start_time":1700000000,"end_time":1700000060
                }}),
                1,
            )
            .unwrap();
            tx.send(RoomEvent::NewSuperChat(sc).in_session(0)).unwrap();
        }
    }
    for _ in 0..200 {
        tx.send(RoomEvent::NewDanmu(text.clone()).in_session(0)).unwrap();
    }
    if emoji {
        tx.send(RoomEvent::NewDanmu(icon).in_session(0)).unwrap();
    }
    let pending = Arc::new(AtomicBool::new(true));
    let (commands, _no_backend) = mpsc::channel();
    gpui::application().with_assets(UiAssets).with_http_client(http).run(move |cx| {
        gpui::component::init(cx);
        gpui::component::set_locale("zh-CN");
        jlivertool_ui::update_gpui_component_theme(cx);
        let main = cx.new(|cx| {
            let mut view = MainView::new(rx, commands, pending.clone(), cx);
            view.set_config(Arc::new(parking_lot::RwLock::new(config)), cx);
            view
        });
        let root = main.clone();
        let window = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(450.), px(640.)), cx))),
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        }, |w, cx| cx.new(|cx| Root::new(root, w, cx))).unwrap();
        cx.activate(true);
        window.update(cx, |_, w, _| w.activate_window()).unwrap();

        cx.spawn(async move |cx: &mut AsyncApp| {
            if dashboard {
                window.update(cx, |_, w, cx| main.update(cx, |v, cx| v.toggle_dashboard_mode(w, cx))).unwrap();
            }
            if live {
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_millis(50));
                    if tx.send(RoomEvent::NewDanmu(text.clone()).in_session(0)).is_err() { break; }
                    pending.store(true, Ordering::Relaxed);
                });
            }
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let (active, visible, reduce_motion, viewport, scale, refresh) = window.update(cx, |_, w, cx| {
                (w.is_window_active(), w.is_visible(), cx.reduce_motion(), w.viewport_size(), w.scale_factor(), w.refresh_interval(cx))
            }).unwrap();
            if !visible {
                eprintln!("Profiling window is occluded or the display is asleep; no foreground sample.");
                std::process::exit(2);
            }
            if emoji {
                assert!(!reduce_motion, "enable motion to profile animated emoji");
                cx.update(|cx| {
                    let image = cx.fetch_asset::<ImgResourceLoader>(&Resource::Uri("https://example.invalid/fixture.gif".into())).unwrap().unwrap();
                    assert_eq!(image.frame_count(), 2);
                    assert_eq!(Duration::from(image.delay(0)), Duration::from_millis(200));
                });
            }
            println!("{}", json!({"mode":mode,"active":active,"visible":visible,"scale":scale,"reduce_motion":reduce_motion,
                "viewport":[f32::from(viewport.width),f32::from(viewport.height)],"refresh_ms":refresh.map(|t| t.as_secs_f64()*1000.)}));
            let _visibility = window.update(cx, |_, w, _| w.observe_window_visibility(|state, _, _| {
                if !state.is_visible() {
                    eprintln!("Window was occluded during sampling; discarding this run.");
                    std::process::exit(2);
                }
            })).unwrap();
            for _ in 0..3 {
                let start = Instant::now();
                let unix_ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
                let cpu = cpu_seconds();
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let elapsed = start.elapsed().as_secs_f64();
                let cpu = cpu_seconds() - cpu;
                assert_eq!(window.update(cx, |_, w, _| w.is_window_active()).unwrap(), active,
                    "focus changed during sampling; repeat with stable focus");
                println!("{}", json!({"mode":mode,"start_unix_ns":unix_ns,"seconds":elapsed,"cpu_seconds":cpu}));
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[cfg(unix)]
fn cpu_seconds() -> f64 {
    let mut ts = std::mem::MaybeUninit::uninit();
    // SAFETY: clock_gettime initializes `ts` on success.
    let ts = unsafe {
        assert_eq!(
            libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, ts.as_mut_ptr()),
            0
        );
        ts.assume_init()
    };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

#[cfg(not(unix))]
fn main() {
    eprintln!("This native CPU sampler requires a Unix process clock.");
}
