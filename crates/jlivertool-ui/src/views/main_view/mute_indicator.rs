use super::MainView;
use crate::platform::overlay;
use anyhow::Context as _;
use gpui::{assets::IconName, component::Icon, *};

pub(super) struct MuteIndicator;

impl MuteIndicator {
    fn open(cx: &mut App) -> anyhow::Result<WindowHandle<Self>> {
        let display = cx
            .primary_display()
            .or_else(|| cx.displays().into_iter().next())
            .context("no display for OBS mute indicator")?;
        let screen = display.bounds();
        let side = (screen.size.width.min(screen.size.height) * 0.30).min(px(360.));
        let bounds = Bounds::centered_at(screen.center(), size(side, side));
        let handle = cx.open_window(
            WindowOptions {
                display_id: Some(display.id()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                kind: overlay::window_kind(cx),
                window_background: WindowBackgroundAppearance::Transparent,
                titlebar: None,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            |_, cx| cx.new(|_| Self),
        )?;
        handle.update(cx, |_, window, _| {
            // Don't leave an input-blocking window behind if native setup fails.
            overlay::configure(window).inspect_err(|_| window.remove_window())
        })??;
        Ok(handle)
    }
}

impl Render for MuteIndicator {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("obs-mute-indicator")
            .role(Role::Image)
            .aria_label("OBS 麦克风已静音")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(black().opacity(0.72))
            .child(
                Icon::new(IconName::MicOff)
                    .size(window.viewport_size().width * 0.68)
                    .text_color(white()),
            )
    }
}

impl MainView {
    pub(super) fn sync_mute_indicator(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.setting_view.read(cx).obs_microphone(),
            Some((_, _, true))
        ) {
            self.close_mute_indicator(cx);
        } else if self
            .mute_indicator
            .is_none_or(|handle| handle.read(cx).is_err())
        {
            match MuteIndicator::open(cx) {
                Ok(handle) => self.mute_indicator = Some(handle),
                Err(error) => tracing::warn!(%error, "Could not open OBS mute indicator"),
            }
        }
    }

    pub(super) fn close_mute_indicator(&mut self, cx: &mut App) {
        if let Some(handle) = self.mute_indicator.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}
