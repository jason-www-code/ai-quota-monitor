// 正式版不要跳出主控台視窗。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod notifications;
mod popover;
mod tray;
mod worker;

use quota_host::state::Store;
use tauri::Manager;
use tauri_plugin_autostart::MacosLauncher;

/// 連接畫面大約的高度，載入完成後會換成實際的高度。
const SETUP_HEIGHT: f64 = 456.0;

/// 開機自動啟動時會帶上這個參數，這時不主動打開視窗。
const AUTOSTARTED: &str = "--autostarted";

fn main() {
    tauri::Builder::default()
        // 必須最先註冊：重複開啟程式時，只叫出已在執行的那一個。
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            popover::show(app, None)
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTARTED]),
        ))
        .invoke_handler(tauri::generate_handler![
            commands::get_panel,
            commands::hide_popover,
            commands::fit,
            commands::get_setup,
            commands::get_distros,
            commands::connect,
            commands::disconnect,
            commands::get_settings,
            commands::set_pref,
            commands::set_autostart,
        ])
        .on_window_event(popover::on_window_event)
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            // 開發時可以指定別的資料夾，不影響平常使用的資料。
            let data = match std::env::var_os("AI_QUOTA_MONITOR_DATA") {
                Some(dir) => dir.into(),
                None => app.path().local_data_dir()?.join("ai-quota-monitor"),
            };
            let store = Store::open(&data);
            let first_time = store.read(|s| s.links.is_empty());
            app.manage(store);
            app.manage(popover::Popover::default());
            tray::create(app.handle())?;
            worker::start(app.handle().clone());
            // 圖示可能被收在「隱藏的圖示」裡，還沒連接時直接打開視窗，讓人知道下一步。
            if first_time && !std::env::args().any(|arg| arg == AUTOSTARTED) {
                // 畫面載入完成之前就要固定住，否則焦點一被搶走就會收起來。
                popover::fit(app.handle(), SETUP_HEIGHT, true);
                popover::show(app.handle(), None);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("無法啟動 AI 額度監控");
}
