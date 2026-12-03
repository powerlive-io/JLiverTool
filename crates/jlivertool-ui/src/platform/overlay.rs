//! A passive desktop overlay, independent of the main window's pin and click-through settings.
use gpui::{App, Window, WindowKind};

pub(crate) fn window_kind(_cx: &App) -> WindowKind {
    #[cfg(target_os = "linux")]
    if _cx.compositor_name() == "Wayland" {
        use gpui::layer_shell::{KeyboardInteractivity, LayerShellOptions};
        return WindowKind::LayerShell(LayerShellOptions {
            namespace: "jlivertool-mute-indicator".into(),
            keyboard_interactivity: KeyboardInteractivity::None,
            exclusive_zone: Some(gpui::px(-1.)), // Center on the whole output, ignoring panels.
            ..Default::default()
        });
    }
    WindowKind::PopUp
}

#[cfg(target_os = "macos")]
pub(crate) fn configure(window: &Window) -> anyhow::Result<()> {
    use cocoa::appkit::NSWindowStyleMask;
    use objc::{
        msg_send,
        runtime::{Object, NO, YES},
        sel, sel_impl,
    };
    use raw_window_handle::RawWindowHandle;

    let Some(handle) = super::native_window_handle(window)? else {
        return Ok(());
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        anyhow::bail!("not an AppKit window handle");
    };
    // GPUI creates a nonactivating NSPanel for PopUp, but with a titled
    // window mask. Keep its popup level and all-Spaces behavior, not its chrome.
    unsafe {
        let view = handle.ns_view.as_ptr() as *mut Object;
        let panel: *mut Object = msg_send![view, window];
        anyhow::ensure!(!panel.is_null(), "missing native overlay panel");
        let style: cocoa::foundation::NSUInteger = msg_send![panel, styleMask];
        let chrome = NSWindowStyleMask::NSTitledWindowMask
            | NSWindowStyleMask::NSFullSizeContentViewWindowMask;
        let _: () = msg_send![panel, setStyleMask: style & !chrome.bits()];
        let _: () = msg_send![panel, setHasShadow: NO];
        let _: () = msg_send![panel, setHidesOnDeactivate: NO];
        let _: () = msg_send![panel, setCanHide: NO];
        let _: () = msg_send![panel, setIgnoresMouseEvents: YES];
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn configure(window: &Window) -> anyhow::Result<()> {
    use raw_window_handle::RawWindowHandle;
    use x11rb::{
        connection::Connection,
        protocol::{randr, shape, xproto},
    };

    let Some(handle) = super::native_window_handle(window)? else {
        return Ok(());
    };
    match handle.as_raw() {
        RawWindowHandle::Wayland(_) => window.set_input_region(Some(&[])),
        RawWindowHandle::Xcb(handle) => {
            let (conn, screen) = x11rb::connect(None)?;
            let xid = handle.window.get();
            shape::rectangles(
                &conn,
                shape::SO::SET,
                shape::SK::INPUT,
                xproto::ClipOrdering::UNSORTED,
                xid,
                0,
                0,
                &[],
            )?
            .check()?;

            // GPUI's X11 display is the entire X screen, which can span monitors.
            // Use native monitor coordinates rather than centering between two outputs.
            let root = conn.setup().roots[screen].root;
            if let Some(monitors) = randr::get_monitors(&conn, root, true)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                if let Some(m) = monitors
                    .monitors
                    .iter()
                    .find(|m| m.primary)
                    .or(monitors.monitors.first())
                {
                    let geo = xproto::get_geometry(&conn, xid)?.reply()?;
                    let pos = xproto::ConfigureWindowAux::new()
                        .x(i32::from(m.x) + (i32::from(m.width) - i32::from(geo.width)) / 2)
                        .y(i32::from(m.y) + (i32::from(m.height) - i32::from(geo.height)) / 2);
                    xproto::configure_window(&conn, xid, &pos)?.check()?;
                }
            }
        }
        _ => anyhow::bail!("unsupported Linux window handle"),
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub(crate) fn configure(window: &Window) -> anyhow::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };
    super::windows_impl::update_extended_style(window, |style| {
        style | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE
    })
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) fn configure(_: &Window) -> anyhow::Result<()> {
    anyhow::bail!("desktop overlays are not supported on this platform")
}
