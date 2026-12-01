use super::MainView;
use crate::{theme::Colors, QrCodeView};
use gpui::component::{button::Button, v_flex};
use gpui::*;

/// The window owns the QR presentation; only the main view owns the LAN session.
pub(super) struct MobileWindow {
    qr: Result<Entity<QrCodeView>, String>,
    main: WeakEntity<MainView>,
}

impl MobileWindow {
    pub(super) fn new(
        url: anyhow::Result<String>,
        main: WeakEntity<MainView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let qr = url
            .map(|url| {
                cx.new(|cx| {
                    let mut qr = QrCodeView::new(cx);
                    qr.set_data(url, cx);
                    qr
                })
            })
            .map_err(|error| error.to_string());
        Self { qr, main }
    }
}

impl Render for MobileWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .items_center()
            .justify_center()
            .bg(Colors::bg_primary())
            .text_color(Colors::text_primary())
            .text_center();
        match &self.qr {
            Ok(qr) => {
                let main = self.main.clone();
                body.child(div().text_size(px(14.)).child("手机连接同一 Wi-Fi 后扫码"))
                    // Complete the four-module quiet zone on the white surface.
                    .child(
                        div()
                            .debug_selector(|| "mobile-share-qr".into())
                            .p(px(8.))
                            .bg(white())
                            .rounded_md()
                            .child(qr.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(Colors::text_secondary())
                            .child("关闭此窗口后，手机仍可查看弹幕。"),
                    )
                    .child(
                        Button::new("stop-mobile-share")
                            .label("停止分享")
                            .debug_selector(|| "stop-mobile-share".into())
                            .on_click(move |_, window, cx| {
                                let _ = main.update(cx, |view, _| view.mobile_share = None);
                                window.remove_window();
                            }),
                    )
            }
            Err(error) => body
                .child("无法开启手机查看")
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(Colors::text_secondary())
                        .child(error.clone()),
                )
                .child(
                    Button::new("close-mobile-window")
                        .label("关闭")
                        .on_click(|_, window, _| window.remove_window()),
                ),
        }
    }
}
