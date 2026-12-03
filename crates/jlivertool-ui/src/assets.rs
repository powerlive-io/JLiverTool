//! Embedded icons used by the component library, available in packaged builds.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct UiAssets;

pub(crate) const APP_LOGO: &str = "icons/icon.png";

gpui::assets::icon_assets!(AppIcons, [
    Users, ChartColumn, Smartphone, Settings, LogOut,
    PanelTop, Palette, AudioLines, Blocks, SlidersHorizontal, Info,
    RadioTower, SquarePlay, MessagesSquare, Sparkles, Type, Volume2,
    Speech, Download, Package, BookOpen, Cable, ListFilter, FileText,
    Database, Link, RefreshCw, Layers, Minimize2, Medal, UserRoundPlus,
    Gift, Ship, Star, MessageSquare, MessageSquareQuote, Bell, Mic, MicOff,
]);

const ICONS: &[(&str, &[u8])] = &[
    (APP_LOGO, include_bytes!("../../../icons/icon.png")),
    ("icons/speaker.svg", include_bytes!("../assets/icons/speaker.svg")),
    ("icons/aliyun.svg", include_bytes!("../assets/icons/aliyun.svg")),
    ("icons/volcengine.svg", include_bytes!("../assets/icons/volcengine.svg")),
    ("icons/openrouter.svg", include_bytes!("../assets/icons/openrouter.svg")),
    (
        "icons/calendar.svg",
        include_bytes!("../assets/icons/calendar.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/arrow-left.svg",
        include_bytes!("../assets/icons/arrow-left.svg"),
    ),
    (
        "icons/arrow-right.svg",
        include_bytes!("../assets/icons/arrow-right.svg"),
    ),
    (
        "icons/search.svg",
        include_bytes!("../assets/icons/search.svg"),
    ),
    (
        "icons/circle-user.svg",
        include_bytes!("../assets/icons/circle-user.svg"),
    ),
    (
        "icons/loader.svg",
        include_bytes!("../assets/icons/loader.svg"),
    ),
    (
        "icons/inbox.svg",
        include_bytes!("../assets/icons/inbox.svg"),
    ),
    (
        "icons/check.svg",
        include_bytes!("../assets/icons/check.svg"),
    ),
    (
        "icons/close.svg",
        include_bytes!("../assets/icons/close.svg"),
    ),
    (
        "icons/triangle-alert.svg",
        include_bytes!("../assets/icons/triangle-alert.svg"),
    ),
];

impl AssetSource for UiAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(icon) = AppIcons.load(path)? {
            return Ok(Some(icon));
        }
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut icons = AppIcons.list(path)?;
        icons.extend(
            ICONS
                .iter()
                .filter(|(name, _)| name.starts_with(path))
                .map(|(name, _)| SharedString::from(*name)),
        );
        Ok(icons)
    }
}
