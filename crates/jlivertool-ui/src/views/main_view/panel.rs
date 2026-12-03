use super::{DanmuRowOptions, DisplayMessage};
use std::sync::Arc;

/// One ordered edit: evict a prefix, then splice the remaining list at `at`.
/// In particular, appending to a full 500-row window sends just one new row.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct RecordEdit {
    pub trim: usize,
    pub at: usize,
    pub remove: usize,
    pub insert: Vec<Arc<DisplayMessage>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecordUpdate {
    Reset(Arc<Vec<Arc<DisplayMessage>>>),
    Edits(Vec<Arc<RecordEdit>>),
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ViewerUpdate {
    #[serde(flatten)]
    pub feed: PanelSnapshot,
    pub room_title: String,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gifts: Option<RecordUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sc: Option<RecordUpdate>,
}

pub(super) fn room_status_row(
    title: &str,
    connected: bool,
    control: Option<gpui::AnyElement>,
) -> gpui::Div {
    use crate::theme::Colors;
    use gpui::{component::h_flex, *};
    h_flex()
        .w_full()
        .h(px(32.))
        .flex_shrink_0()
        .px(px(12.))
        .gap_2()
        .items_center()
        .child(
            div()
                .id("room-connection")
                .debug_selector(|| "room-connection".into())
                .role(Role::Status)
                .size(px(6.))
                .flex_shrink_0()
                .rounded_full()
                .aria_label(if connected {
                    "已连接直播间"
                } else {
                    "未连接直播间"
                })
                .bg(if connected {
                    Colors::success()
                } else {
                    Colors::error()
                }),
        )
        .child(
            div()
                .debug_selector(|| "room-title".into())
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(Colors::text_secondary())
                .truncate()
                .child(if title.is_empty() { "未连接房间" } else { title }.to_owned()),
        )
        .children(control)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PanelSnapshot {
    pub(super) epoch: u64,
    pub(super) first: Option<usize>,
    pub(super) options: DanmuRowOptions,
    pub(super) opacity: f32,
    pub(super) theme: String,
    pub(super) rows: Vec<(usize, std::sync::Arc<DisplayMessage>)>,
}

impl PanelSnapshot {
    /// Between refilters the desktop only appends or removes a prefix. Never
    /// resend the entire backlog on a busy room's ordinary updates.
    pub(crate) fn after(&mut self, epoch: u64, last: usize) {
        if self.epoch == epoch {
            self.rows
                .drain(..self.rows.partition_point(|(id, _)| *id <= last));
        }
    }

    pub(crate) fn cursor(&self, revision: u64) -> String {
        format!(
            "{revision}:{}:{}",
            self.epoch,
            self.rows
                .last()
                .map_or(String::new(), |(id, _)| id.to_string())
        )
    }
}
