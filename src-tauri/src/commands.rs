//! 給畫面呼叫的指令。錯誤以可以直接顯示的文字回傳。

use crate::{notifications, popover, worker};
use quota_core::tool::{ReadError, Tool};
use quota_core::view::PanelView;
use quota_host::connect::{self, ConnectError, Disconnected, Place};
use quota_host::query;
use quota_host::state::Store;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

#[tauri::command]
pub fn get_panel(store: State<Store>) -> PanelView {
    store.view(worker::now(), &chrono::Local)
}

#[tauri::command]
pub fn hide_popover(app: AppHandle) {
    popover::hide(&app);
}

/// 畫面的內容有 `height` 這麼高。`pinned` 表示點到外面時不要收起。
#[tauri::command]
pub fn fit(app: AppHandle, height: f64, pinned: bool) {
    popover::fit(&app, height, pinned);
}

#[derive(Serialize)]
pub struct Setup {
    connected: Vec<Tool>,
    windows: bool,
}

fn connected(app: &AppHandle) -> Vec<Tool> {
    app.state::<Store>()
        .read(|s| s.links.keys().copied().collect())
}

#[tauri::command]
pub fn get_setup(app: AppHandle) -> Setup {
    Setup {
        connected: connected(&app),
        windows: cfg!(windows),
    }
}

/// 可以選擇的 WSL 發行版，第一個是預設的。WSL 沒有回應時要等一下，所以和 `get_setup` 分開。
#[tauri::command]
pub async fn get_distros() -> Vec<String> {
    blocking(connect::list_distros).await
}

/// 連接並驗證一個工具。成功才會記下來，也才會顯示。
#[tauri::command]
pub async fn connect(app: AppHandle, tool: Tool, place: Place) -> Result<(), String> {
    let inbox = app.state::<Store>().inbox();
    let target = place.clone();
    let account = blocking(move || {
        let result = match tool {
            Tool::Claude => connect::connect(&target, &inbox, &stamp())
                .map(|()| None)
                .map_err(|e| (e == ConnectError::NotInstalled, e.to_string())),
            _ => query::read(tool, &target)
                .map(Some)
                .map_err(|e| (e == ReadError::NotInstalled, e.message(tool))),
        };
        result.map_err(|(missing, text)| match missing {
            true => query::elsewhere(tool, &target).unwrap_or_else(|| text + restart_hint(&target)),
            false => text,
        })
    })
    .await?;
    let store = app.state::<Store>();
    store.link(tool, place, account, worker::now());
    if store.first_connection() {
        // 自動啟動預設是開的，但要第一次連接成功才啟用，之後都照使用者的設定。
        let _ = app.autolaunch().enable();
    }
    Ok(())
}

/// 執行中的 Windows 程式看不到剛改過的 PATH。WSL 與 Mac 每次都經過新的登入 shell，不受影響。
fn restart_hint(place: &Place) -> &'static str {
    if cfg!(windows) && *place == Place::Host {
        "如果剛安裝好，請先結束本程式再重新打開。"
    } else {
        ""
    }
}

/// `force` 表示不管 Claude Code 的設定，只從本程式移除。它所在的 WSL 已經刪掉時，只能這樣做。
#[tauri::command]
pub async fn disconnect(app: AppHandle, tool: Tool, force: bool) -> Result<Disconnected, String> {
    let link = app
        .state::<Store>()
        .read(|s| s.links.get(&tool).map(|link| link.place.clone()));
    let result = match (tool, link) {
        (Tool::Claude, Some(place)) if !force => {
            blocking(move || connect::disconnect(&place, &stamp()))
                .await
                .map_err(|e| e.to_string())?
        }
        // 其他工具沒有改過任何設定。
        _ => Disconnected::Restored,
    };
    app.state::<Store>().unlink(tool);
    Ok(result)
}

#[derive(Serialize)]
pub struct Settings {
    autostart: bool,
    running_out: bool,
    restored: bool,
    connected: Vec<Tool>,
    notifications_blocked: bool,
}

#[tauri::command]
pub fn get_settings(app: AppHandle, store: State<Store>) -> Settings {
    let prefs = store.read(|s| s.prefs);
    Settings {
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        running_out: prefs.running_out,
        restored: prefs.restored,
        connected: connected(&app),
        notifications_blocked: notifications::blocked(&app),
    }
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
