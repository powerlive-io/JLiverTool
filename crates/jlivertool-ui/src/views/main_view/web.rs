use super::{panel::room_status_row, DanmuFeed, ViewerUpdate};
use crate::theme::{self, Colors};
use gpui::component::{
    tab::{Tab, TabBar},
    v_flex,
};
use gpui::*;
use std::{borrow::Cow, cell::RefCell, rc::Rc, sync::Arc};
use wasm_bindgen::prelude::*;

struct PhonePanel {
    panels: [Entity<DanmuFeed>; 3],
    selected: usize,
    room_title: String,
    connected: bool,
    theme: String,
    opacity: f32,
}

impl PhonePanel {
    fn apply(&mut self, update: ViewerUpdate, cx: &mut Context<Self>) {
        let snapshot = update.feed;
        self.room_title = update.room_title;
        self.connected = update.connected;
        if self.theme != snapshot.theme {
            theme::set_theme(&snapshot.theme);
            theme::update_gpui_component_theme(cx);
            self.theme.clone_from(&snapshot.theme);
        }
        self.opacity = snapshot.opacity;
        for (panel, records) in self.panels[1..].iter().zip([update.gifts, update.sc]) {
            panel.update(cx, |f, cx| {
                f.mirror_records(records, snapshot.options, snapshot.opacity, cx)
            });
        }
        self.panels[0].update(cx, |f, cx| f.mirror(snapshot, self.selected == 0, cx));
        cx.notify();
    }
}

impl Render for PhonePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = &self.panels[self.selected];
        let content = if current.read(cx).is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .text_color(Colors::text_muted())
                .child(["暂无弹幕", "暂无礼物记录", "暂无醒目留言"][self.selected])
                .into_any_element()
        } else {
            current.clone().into_any_element()
        };
        let surface = Colors::bg_secondary_with_opacity(self.opacity);
        v_flex()
            .size_full()
            .bg(Colors::bg_primary_with_opacity(self.opacity))
            .child(
                div().flex_shrink_0().w_full().bg(surface).child(
                    TabBar::new("phone-panels")
                        .underline()
                        .w_full()
                        .last_empty_space(div())
                        .children(
                            ["弹幕", "礼物", "SC"]
                                .map(|label| Tab::new().label(label).flex_1().min_h(px(44.))),
                        )
                        .selected_index(self.selected)
                        .on_click(cx.listener(|this, index, _, cx| {
                            this.selected = *index;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(content),
            )
            .child(room_status_row(&self.room_title, self.connected, None).bg(surface))
    }
}

thread_local! {
    static PANEL: RefCell<Option<Entity<PhonePanel>>> = const { RefCell::new(None) };
    static READY: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

#[wasm_bindgen]
pub fn start() {
    platform::web_init();
    let app = Application::with_platform(Rc::new(
        web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            web::WebBackendPreference::Auto,
            web::CanvasFontFallback::EmojiAndCjk,
        ),
    ));
    let http = web::FetchHttpClient::new(app.foreground_executor().to_send());
    app.with_http_client(Arc::new(http)).run(|cx| {
        // GPUI web ships no system font. Shape Latin with its expected
        // IBM Plex family and use the phone's canvas for Chinese/emoji.
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../fonts/IBMPlexSans-Regular.ttf").as_slice(),
            )])
            .expect("bundled panel font");
        gpui::init(cx);
        // Wait for the first desktop snapshot before creating the feed.
        READY.with(|app| *app.borrow_mut() = Some(cx.to_async()));
    });
}

#[wasm_bindgen]
pub fn update_panel(json: &str, reduce_motion: bool) -> Result<bool, JsValue> {
    let Some(app) = READY.with(|app| app.borrow().clone()) else {
        return Ok(false);
    };
    let update: ViewerUpdate = serde_json::from_str(json).map_err(|e| e.to_string())?;
    app.update(|cx| {
        cx.set_reduce_motion(reduce_motion);
        PANEL.with_borrow_mut(|panel| {
            if let Some(panel) = panel {
                panel.update(cx, |v, cx| v.apply(update, cx));
            } else {
                let panels = std::array::from_fn(|_| {
                    cx.new(|cx| DanmuFeed::with_options((), update.feed.options, cx))
                });
                let (_, view) = gpui::open_window(Default::default(), cx, |_, cx| {
                    cx.new(|cx| {
                        let mut view = PhonePanel {
                            panels,
                            selected: 0,
                            room_title: String::new(),
                            connected: false,
                            theme: String::new(),
                            opacity: 1.,
                        };
                        view.apply(update, cx);
                        view
                    })
                })
                .map_err(|e| e.to_string())?;
                *panel = Some(view);
            }
            Ok(true)
        })
    })
}
