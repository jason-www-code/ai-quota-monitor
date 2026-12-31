//! 給畫面呼叫的指令。

use crate::{popover, worker};
use quota_core::view::{panel, PanelView};
use quota_host::state::Store;
use tauri::{AppHandle, State};

#[tauri::command]
pub fn get_panel(store: State<Store>) -> PanelView {
    store.read(|s| panel(&s.snapshot, worker::now(), &chrono::Local))
}

#[tauri::command]
pub fn hide_popover(app: AppHandle) {
    popover::hide(&app);
}
