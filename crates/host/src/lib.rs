//! 會碰到檔案與系統指令的部分。不依賴 Tauri。

pub mod connect;
pub mod inbox;
#[cfg_attr(not(windows), allow(dead_code))] // 只有 wsl.exe 需要
mod process;
pub mod query;
pub mod state;
