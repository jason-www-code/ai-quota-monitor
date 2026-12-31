// 正式版不要跳出主控台視窗。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod popover;
mod tray;
mod worker;

use quota_host::state::Store;
use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![commands::get_panel, commands::hide_popover])
        .on_window_event(popover::on_window_event)
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let data = app.path().local_data_dir()?.join("ai-quota-monitor");
            app.manage(Store::open(&data));
            app.manage(popover::Popover::default());
            tray::create(app.handle())?;
            worker::start(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("無法啟動 AI 額度監控");
}
