use criterion::{criterion_group, criterion_main, Criterion};
use gpui::{component::Root, px, size, AppContext, TestAppContext};
use jlivertool_core::messages::GiftMessage;
use jlivertool_ui::views::GiftView;
use serde_json::json;

fn gift_panel(c: &mut Criterion) {
    let mut cx = TestAppContext::single();
    cx.update(gpui::component::init);
    let view = cx.new(GiftView::new);
    let gift = GiftMessage::from_raw(
        &json!({"data":{"uid":7, "uname":"观众", "giftId":1, "giftName":"花", "price":500, "num":2}}),
        42,
    )
    .unwrap();
    let mut next_id = 0;
    let mut next_gift = || {
        let mut gift = gift.clone();
        gift.id = next_id.to_string();
        next_id += 1;
        gift
    };
    view.update(&mut cx, |v, cx| {
        for _ in 0..500 {
            v.add_gift(next_gift(), cx);
        }
    });
    let (_, window) = cx.add_window_view(|w, cx| Root::new(view.clone(), w, cx));
    window.simulate_resize(size(px(400.), px(300.)));
    window.run_until_parked();

    // Exercise the actual virtual list, including layout and row actions,
    // with GPUI's headless platform (not a GPU/presentation benchmark).
    let mut g = c.benchmark_group("gift_panel");
    g.bench_function("redraw_500", |b| {
        b.iter(|| {
            view.update(window, |_, cx| cx.notify());
            window.run_until_parked();
        })
    });
    g.bench_function("append_and_redraw_500", |b| {
        b.iter(|| {
            view.update(window, |v, cx| v.add_gift(next_gift(), cx));
            window.run_until_parked();
        })
    });
    g.finish();
    cx.quit();
}

criterion_group!(benches, gift_panel);
criterion_main!(benches);
