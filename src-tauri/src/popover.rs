//! 小視窗的顯示、收起與位置。

use crate::tray;
use quota_core::placement::{popover_origin, Rect};
use quota_core::toggle::Toggle;
use quota_host::state::Store;
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Manager, Monitor, PhysicalPosition, WebviewWindow, Window, WindowEvent};

const WIDTH: f64 = 340.0;
const HEIGHT: f64 = 440.0;
const GAP: f64 = 8.0;

#[derive(Default)]
pub struct Popover(Mutex<Toggle>);

fn toggle(app: &AppHandle) -> MutexGuard<'_, Toggle> {
    app.state::<Popover>()
        .inner()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

fn is_visible(app: &AppHandle) -> bool {
    window(app).is_some_and(|w| w.is_visible().unwrap_or(false))
}

pub fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
    let TrayIconEvent::Click {
        rect,
        button: MouseButton::Left,
        button_state,
        ..
    } = event
    else {
        return;
    };
    let visible = is_visible(app);
    if button_state == MouseButtonState::Down {
        toggle(app).pressed(visible, millis());
        return;
    }
    let open = toggle(app).released(visible, millis());
    if open {
        show(app, Some(rect));
    } else {
        hide(app);
    }
}

fn is_connected(app: &AppHandle) -> bool {
    app.state::<Store>().read(|s| s.connection.is_some())
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    match event {
        // 還沒連接時保持開著：第一次打開程式，焦點常會被其他視窗搶走，收起來就看不到連接畫面。
        WindowEvent::Focused(false) if is_connected(window.app_handle()) => {
            hide(window.app_handle());
        }
        // Alt+F4 只收起視窗，程式繼續執行。
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(window.app_handle());
        }
        _ => {}
    }
}

pub fn hide(app: &AppHandle) {
    if !is_visible(app) {
        return;
    }
    toggle(app).hidden(millis());
    if let Some(window) = window(app) {
        let _ = window.hide();
    }
}

/// 在圖示旁邊顯示。`icon` 是圖示的位置，從選單打開時沒有，就直接向系統詢問。
pub fn show(app: &AppHandle, icon: Option<tauri::Rect>) {
    let Some(window) = window(app) else { return };
    let icon = icon.or_else(|| app.tray_by_id(tray::ID)?.rect().ok()?);
    if let Some(origin) = origin(app, icon) {
        let (left, top) = hidden_border(&window).unwrap_or_default();
        let _ = window.set_position(PhysicalPosition::new(origin.x - left, origin.y - top));
    }
    let _ = window.show();
    let _ = window.set_focus();
}

/// Windows 為了畫陰影，會在視窗四周加上看不見的邊框。定位時要扣掉左邊與上面的寬度。
fn hidden_border(window: &WebviewWindow) -> Option<(i32, i32)> {
    let (outer, inner) = (window.outer_position().ok()?, window.inner_position().ok()?);
    Some((inner.x - outer.x, inner.y - outer.y))
}

/// 不知道圖示在哪裡時，放在系統匣所在的角落：Windows 是右下角，Mac 是右上角。
fn origin(app: &AppHandle, icon: Option<tauri::Rect>) -> Option<PhysicalPosition<i32>> {
    let icon = icon.map(|icon| {
        let position = icon.position.to_physical::<i32>(1.0);
        let size = icon.size.to_physical::<i32>(1.0);
        Rect {
            x: position.x,
            y: position.y,
            w: size.width,
            h: size.height,
        }
    });
    let under_icon = icon.and_then(|icon| {
        let monitors = app.available_monitors().ok()?;
        monitors
            .into_iter()
            .find(|m| contains(m, icon.x + icon.w / 2, icon.y + icon.h / 2))
    });
    let monitor = under_icon.or_else(|| app.primary_monitor().ok().flatten())?;
    let scale = monitor.scale_factor();
    let px = |points: f64| (points * scale).round() as i32;
    let area = monitor.work_area();
    let work = Rect {
        x: area.position.x,
        y: area.position.y,
        w: area.size.width as i32,
        h: area.size.height as i32,
    };
    let corner = Rect {
        x: work.x + work.w,
        y: if cfg!(target_os = "macos") {
            work.y - 1
        } else {
            work.y + work.h
        },
        w: 0,
        h: 0,
    };
    let icon = icon.unwrap_or(corner);
    let (x, y) = popover_origin(icon, (px(WIDTH), px(HEIGHT)), work, px(GAP));
    Some(PhysicalPosition::new(x, y))
}

fn contains(monitor: &Monitor, x: i32, y: i32) -> bool {
    let (p, s) = (monitor.position(), monitor.size());
    (p.x..p.x + s.width as i32).contains(&x) && (p.y..p.y + s.height as i32).contains(&y)
}
