//! Content rendering utilities
//!
//! This module contains utilities for rendering content with special formatting:
//! - BV video link detection and rendering
//! - Guard icon URLs and level names
//! - DisplayMessage enum for unified message handling

use crate::theme::Colors;
use gpui::*;
use jlivertool_core::messages::{
    DanmuMessage, EntryEffectMessage, GiftMessage, GuardMessage, InteractMessage, SuperChatMessage,
};
use regex::Regex;
use std::sync::LazyLock;

/// Static regex for matching BV video IDs (compiled once)
static BV_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(BV[0-9a-zA-Z]+)").unwrap());

/// Split only where the prefix stops sharing the line. The rest remains one
/// native paragraph, including any further soft or explicit line breaks.
pub(super) fn first_line<'a>(
    content: &'a str,
    font_size: Pixels,
    available: Pixels,
    window: &Window,
) -> (&'a str, Option<&'a str>) {
    let (line, next) = content
        .split_once('\n')
        .map_or((content, None), |(line, next)| (line, Some(next)));
    if line.is_empty() {
        return (line, next);
    }
    if available <= px(0.) {
        return ("", Some(content));
    }
    let run = window.text_style().to_run(line.len());
    let shaped = window.text_system().shape_text(
        line.to_owned().into(),
        font_size,
        &[run],
        Some(available),
        Some(2),
    );
    let Some(layout) = shaped.as_ref().ok().and_then(|lines| lines.first()) else {
        return ("", Some(content));
    };
    if layout.unwrapped_layout.width.ceil() <= available {
        return (line, next);
    }
    let Some(boundary) = layout.wrap_boundaries().first() else {
        return ("", Some(content)); // even the first glyph doesn't fit
    };
    let mut ix = layout.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;
    if layout.unwrapped_layout.x_for_index(ix).ceil() > available {
        ix = 0;
    }
    // Keep a BV link and its click target together across the first-line split.
    if let Some(link) = BV_REGEX
        .find_iter(line)
        .find(|m| m.start() < ix && ix < m.end())
    {
        ix = link.start();
    }
    (&content[..ix], Some(&content[ix..]))
}

/// Keep the paragraph in a single text layout so GPUI wraps Chinese text and
/// hit-tests BV links against the same shaped glyphs (ranges are byte offsets).
pub fn render_content_with_links(
    content: &str,
    font_size: f32,
    text_color: Hsla,
    item_index: usize,
) -> Stateful<Div> {
    linked_text(
        content,
        font_size,
        text_color,
        item_index,
        HighlightStyle {
            color: Some(Colors::accent()),
            ..Default::default()
        },
    )
}

pub(super) fn linked_text(
    content: &str,
    font_size: f32,
    text_color: Hsla,
    item_index: usize,
    link_style: HighlightStyle,
) -> Stateful<Div> {
    let el = div()
        .debug_selector(|| format!("message-text-{item_index}"))
        .id(("content", item_index))
        .text_size(px(font_size))
        .text_color(text_color);
    let ranges: Vec<_> = BV_REGEX.find_iter(content).map(|m| m.range()).collect();
    if ranges.is_empty() {
        return el.child(content.to_owned());
    }
    let text = StyledText::new(content.to_owned())
        .with_highlights(ranges.iter().cloned().map(|range| (range, link_style)));
    let urls: Vec<_> = ranges
        .iter()
        .map(|r| format!("https://www.bilibili.com/video/{}", &content[r.clone()]))
        .collect();
    el.child(
        InteractiveText::new(("bv-links", item_index), text)
            .on_click(ranges, move |ix, _, cx| cx.open_url(&urls[ix])),
    )
}

/// Unified display message type for the danmu list
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DisplayMessage {
    Danmu(DanmuMessage),
    Interact(InteractMessage),
    EntryEffect(EntryEffectMessage),
    Gift(GiftMessage),
    Guard(GuardMessage),
    SuperChat(SuperChatMessage),
}

/// Settings that affect which rows a danmu message occupies in either feed.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DanmuRowOptions {
    pub font_size: f32,
    pub lite_mode: bool,
    pub medal_display: bool,
    pub gift_display: bool,
}

#[cfg(not(target_family = "wasm"))]
impl Default for DanmuRowOptions {
    fn default() -> Self {
        let config = jlivertool_core::config::Config::default();
        Self {
            font_size: config.font_size,
            lite_mode: config.lite_mode,
            medal_display: config.medal_display,
            gift_display: config.gift_display,
        }
    }
}

/// Guard icon URLs from Bilibili CDN
const GUARD_ICON_1: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard1.png@44w_44h.webp";
const GUARD_ICON_2: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard2.png@44w_44h.webp";
const GUARD_ICON_3: &str = "https://i0.hdslb.com/bfs/activity-plat/static/20211222/627754775478985e330c25a90ec7baf0/icon-guard3.png@44w_44h.webp";

/// Get guard icon URL by level
pub fn guard_icon_url(level: u8) -> Option<&'static str> {
    match level {
        1 => Some(GUARD_ICON_1),
        2 => Some(GUARD_ICON_2),
        3 => Some(GUARD_ICON_3),
        _ => None,
    }
}

/// Get guard level name
pub fn guard_level_name(level: u8) -> &'static str {
    match level {
        1 => "总督",
        2 => "提督",
        3 => "舰长",
        _ => "",
    }
}
