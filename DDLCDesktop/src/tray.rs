//! System tray icon with a "Quit" item; clicking the icon re-shows the window.

use std::sync::Mutex;

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::event_loop::EventLoopProxy;

use crate::app::AppEvent;

/// PNG extracted from `app-icon.ico` (the ICO header itself is non-standard, so
/// decoding the ICO directly fails).
const ICON_BYTES: &[u8] = include_bytes!("../res/app-icon.png");

fn load_icon() -> anyhow::Result<Icon> {
    let image = image::load_from_memory(ICON_BYTES)?.to_rgba8();
    let (w, h) = image.dimensions();
    Ok(Icon::from_rgba(image.into_raw(), w, h)?)
}

/// Creates the tray icon. Its events are forwarded to the event loop as [`AppEvent`]s.
/// The returned handle must be kept alive for the icon to stay visible.
pub fn create(proxy: EventLoopProxy<AppEvent>) -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&quit)?;

    let quit_id = quit.id().clone();
    let menu_proxy = Mutex::new(proxy.clone());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        if event.id == quit_id
            && let Ok(proxy) = menu_proxy.lock()
        {
            let _ = proxy.send_event(AppEvent::Quit);
        }
    })));

    let icon_proxy = Mutex::new(proxy);
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let show = matches!(
            event,
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        );
        if show && let Ok(proxy) = icon_proxy.lock() {
            let _ = proxy.send_event(AppEvent::ShowWindow);
        }
    }));

    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("DDLC Desktop")
        .with_icon(load_icon()?)
        .build()?)
}
