//! 給畫面呼叫的指令。錯誤以可以直接顯示的文字回傳。

use crate::{notifications, popover, worker};
use quota_core::usage::Snapshot;
use quota_core::view::{panel, PanelView};
use quota_host::connect::{self, Disconnected, Place};
use quota_host::state::Store;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

#[tauri::command]
pub fn get_panel(store: State<Store>) -> PanelView {
    store.read(|s| panel(&s.snapshot, worker::now(), &chrono::Local))
}

#[tauri::command]
pub fn hide_popover(app: AppHandle) {
    popover::hide(&app);
}

#[derive(Serialize)]
pub struct Setup {
    connected: bool,
    windows: bool,
    /// 第一個是預設的發行版。
    distros: Vec<String>,
}

#[tauri::command]
pub async fn get_setup(app: AppHandle) -> Setup {
    let connected = app.state::<Store>().read(|s| s.connection.is_some());
    // 已經連接就不必詢問 WSL，畫面可以馬上出現。
    let distros = if connected {
        Vec::new()
    } else {
        blocking(connect::list_distros).await
    };
    Setup {
        connected,
        windows: cfg!(windows),
        distros,
    }
}

#[tauri::command]
pub async fn connect(app: AppHandle, place: Place) -> Result<(), String> {
    let inbox = app.state::<Store>().inbox();
    let target = place.clone();
    blocking(move || connect::connect(&target, &inbox, &stamp()))
        .await
        .map_err(|e| e.to_string())?;
    app.state::<Store>().update(|s| s.connection = Some(place));
    // 自動啟動預設是開的，但要連接成功後才啟用。失敗時可以在設定裡再試一次。
    let _ = app.autolaunch().enable();
    Ok(())
}

#[tauri::command]
pub async fn disconnect(app: AppHandle) -> Result<Disconnected, String> {
    let Some(place) = app.state::<Store>().read(|s| s.connection.clone()) else {
        return Ok(Disconnected::Restored);
    };
    let result = blocking(move || connect::disconnect(&place, &stamp())).await;
    let result = result.map_err(|e| e.to_string())?;
    app.state::<Store>().update(|s| {
        s.connection = None;
        s.snapshot = Snapshot::default();
    });
    Ok(result)
}

#[derive(Serialize)]
pub struct Settings {
    autostart: bool,
    running_out: bool,
    restored: bool,
    connected: bool,
    notifications_blocked: bool,
}

#[tauri::command]
pub fn get_settings(app: AppHandle, store: State<Store>) -> Settings {
    store.read(|s| Settings {
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        running_out: s.prefs.running_out,
        restored: s.prefs.restored,
        connected: s.connection.is_some(),
        notifications_blocked: notifications::blocked(&app),
    })
}

#[tauri::command]
pub fn set_pref(store: State<Store>, name: &str, value: bool) -> Result<(), String> {
    store.update(|s| {
        match name {
            "running_out" => s.prefs.running_out = value,
            "restored" => s.prefs.restored = value,
            _ => return Err(format!("沒有這個設定：{name}")),
        }
        Ok(())
    })
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, value: bool) -> Result<(), String> {
    let autostart = app.autolaunch();
    let result = if value {
        autostart.enable()
    } else {
        autostart.disable()
    };
    result.map_err(|e| format!("無法變更開機自動啟動：{e}"))
}

/// 備份檔名用的時間。
fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// 呼叫 `wsl.exe` 可能要等幾秒，不能占住畫面。
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .expect("背景工作異常中止")
}
