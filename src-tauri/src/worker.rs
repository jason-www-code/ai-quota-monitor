//! 背景執行緒：收取新資料、更新圖示與畫面。

use crate::{notifications, tray};
use quota_core::notify::message;
use quota_host::state::Store;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// 只是檢查一個檔案在不在，成本很低；同時也讓倒數時間保持最新。
const EVERY: Duration = Duration::from_secs(2);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let mut shown = None;
        loop {
            let store = app.state::<Store>();
            let tick = store.tick(now(), &chrono::Local);
            for notice in tick.notices {
                let text = store.read(|s| message(notice, &s.snapshot, now(), &chrono::Local));
                notifications::send(&app, &text);
            }
            let look = tray::Look::new(&app, tick.view);
            if shown.as_ref() != Some(&look) {
                if let Err(e) = look.apply(&app) {
                    eprintln!("無法更新圖示：{e}");
                }
                let _ = app.emit("panel-changed", &look.view);
                shown = Some(look);
            }
            std::thread::sleep(EVERY);
        }
    });
}
