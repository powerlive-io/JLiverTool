//! UI Views

pub mod audience_view;
mod dashboard;
pub mod danmu_item;
pub mod gift_view;
pub mod online_gift_view;
mod picker_date;
pub mod interact_item;
pub mod main_view;
pub mod setting_view;
pub mod statistics_view;
pub mod superchat_view;
pub mod window_wrapper;

pub use audience_view::AudienceView;
pub(crate) use dashboard::{DashboardView, DashboardViews};
pub use danmu_item::DanmuItemView;
pub use gift_view::GiftView;
pub use interact_item::{EntryEffectItemView, InteractItemView};
pub use main_view::{MainView, render_content_with_links};
pub use setting_view::{ConfigValues, SettingView};
pub use statistics_view::StatisticsView;
pub use superchat_view::SuperChatView;
pub use window_wrapper::WindowBoundsTracker;
pub(crate) use window_wrapper::WindowFrame;

/// Bound when the room snapshot arrives, even on re-entry to the same room.
pub(crate) struct PanelClear {
    session: u64,
    tx: std::sync::mpsc::Sender<crate::app::UiCommand>,
    pending: bool,
}

impl PanelClear {
    fn request(&mut self, scope: jlivertool_core::events::ClearScope) -> bool {
        if !self.pending {
            let cmd = crate::app::RoomCommand::ClearHistory(scope).in_session(self.session);
            self.pending = self.tx.send(cmd).is_ok();
        }
        self.pending
    }
}

fn history_error_banner(action: &'static str) -> impl gpui::IntoElement {
    use crate::theme::Colors;
    use gpui::*;

    div()
        .debug_selector(|| "history-error".into())
        .flex_shrink_0()
        .px_3()
        .py_1()
        .bg(Colors::error().opacity(0.1))
        .text_size(px(12.0))
        .text_color(Colors::error())
        .child(format!("{action}失败：无法更新本地记录，请重试。"))
}
