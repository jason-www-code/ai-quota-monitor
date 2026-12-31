//! 背景執行緒：收取新資料、向 Codex 與 AGY 查詢、更新圖示與畫面。

use crate::{notifications, tray};
use quota_core::poll::Why;
use quota_core::tool::Tool;
use quota_host::state::Store;
use quota_host::{connect, query};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// 只是檢查一個檔案在不在，成本很低；同時也讓倒數時間保持最新。
const EVERY: Duration = Duration::from_secs(2);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn start(app: AppHandle) {
    // 查詢可能要等好幾秒，各用一個執行緒，才不會互相拖慢。
    for tool in [Tool::Codex, Tool::Agy] {
        let app = app.clone();
        std::thread::spawn(move || loop {
            let store = app.state::<Store>();
            if let Some((place, why)) = store.poll_due(tool, now()) {
                // 沒有人在等的時候，不要把已經關掉的 WSL 又叫醒。
                if why == Why::Schedule && connect::is_asleep(&place) {
                    store.skip(tool, now());
                } else {
                    let result = query::read(tool, &place);
                    store.record(tool, &place, result, now());
                }
            }
            std::thread::sleep(EVERY);
        });
    }
    std::thread::spawn(move || {
        let mut shown = None;
        loop {
            let store = app.state::<Store>();
            let tick = store.tick(now(), &chrono::Local);
            for text in tick.notices {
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
