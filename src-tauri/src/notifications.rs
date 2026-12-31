//! 系統通知。

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub fn send(app: &AppHandle, text: &str) {
    if let Err(e) = app
        .notification()
        .builder()
        .title("Claude 額度")
        .body(text)
        .show()
    {
        eprintln!("無法發出通知：{e}");
    }
}

/// 使用者是否在 Windows 的設定裡關掉了通知（全部，或只有本程式）。
#[cfg(windows)]
pub fn blocked(app: &AppHandle) -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    const BASE: &str = r"Software\Microsoft\Windows\CurrentVersion";
    let is_off = |path: String, name: &str| {
        let value = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(path)
            .and_then(|key| key.get_value::<u32, _>(name));
        matches!(value, Ok(0))
    };
    let id = &app.config().identifier;
    is_off(format!(r"{BASE}\PushNotifications"), "ToastEnabled")
        || is_off(format!(r"{BASE}\Notifications\Settings\{id}"), "Enabled")
}

/// Mac 沒有不需授權就能查詢的方法。
#[cfg(not(windows))]
pub fn blocked(_: &AppHandle) -> bool {
    false
}
