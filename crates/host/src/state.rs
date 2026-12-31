//! 保存讀數、通知紀錄與偏好，讓程式重新開啟後能接續。

use crate::connect::Place;
use crate::inbox;
use chrono::TimeZone;
use quota_core::notify::{due_notices, Notice, NotifyState, Prefs};
use quota_core::usage::{parse_statusline, Snapshot};
use quota_core::view::{panel, PanelView};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::{fs, io};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub snapshot: Snapshot,
    pub notify: NotifyState,
    pub prefs: Prefs,
    /// Claude Code 的位置。`None` 表示還沒連接。
    pub connection: Option<Place>,
}

/// 程式執行期間的狀態，每次改變都會寫回檔案。
pub struct Store {
    dir: PathBuf,
    state: Mutex<AppState>,
}

pub struct Tick {
    pub view: PanelView,
    pub notices: Vec<Notice>,
}

impl Store {
    /// `dir` 是本程式的資料夾，不存在就建立。收件檔的資料夾也要先建好，橋接腳本不會建立它。
    pub fn open(dir: &Path) -> Store {
        let store = Store {
            dir: dir.into(),
            state: Mutex::new(load(&dir.join("state.json"))),
        };
        if let Some(inbox_dir) = store.inbox().parent() {
            if let Err(e) = fs::create_dir_all(inbox_dir) {
                eprintln!("無法建立 {}：{e}", inbox_dir.display());
            }
        }
        store
    }

    pub fn inbox(&self) -> PathBuf {
        self.dir.join("inbox").join("claude.json")
    }

    pub fn read<T>(&self, f: impl FnOnce(&AppState) -> T) -> T {
        f(&self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn update<T>(&self, f: impl FnOnce(&mut AppState) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let before = state.clone();
        let result = f(&mut state);
        if *state != before {
            // 存不了檔案時，這次執行仍可正常使用。
            if let Err(e) = save(&self.dir.join("state.json"), &state) {
                eprintln!("無法保存狀態：{e}");
            }
        }
        result
    }

    /// 收取新資料，算出現在要顯示的內容與要發的通知。
    pub fn tick<Tz: TimeZone>(&self, now: i64, tz: &Tz) -> Tick {
        let arrived = inbox::take(&self.inbox())
            .and_then(|(text, seen_at)| parse_statusline(&text, seen_at.min(now)).ok());
        inbox::sweep(&self.inbox(), now);
        self.update(|s| {
            if let Some(new) = arrived {
                s.snapshot.absorb(new);
            }
            let notices = due_notices(&s.snapshot, &mut s.notify, s.prefs, now);
            Tick {
                view: panel(&s.snapshot, now, tz),
                notices,
            }
        })
    }
}

/// 檔案不存在或損毀時使用預設值。
pub fn load(path: &Path) -> AppState {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// 先寫暫存檔再改名，中途斷電也不會留下寫一半的檔案。
pub fn save(path: &Path, state: &AppState) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("tmp");
    fs::write(&part, serde_json::to_vec_pretty(state)?)?;
    fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use quota_core::usage::Reading;

    fn sample() -> AppState {
        let mut s = AppState::default();
        s.snapshot.five_hour = Some(Reading {
            used: 38.5,
            resets_at: 200,
            seen_at: 100,
            session_id: "a".into(),
        });
        s.prefs.restored = false;
        s.connection = Some(Place::Wsl {
            distro: "Ubuntu".into(),
        });
        s
    }

    #[test]
    fn survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("還沒建立的資料夾").join("state.json");
        save(&path, &sample()).unwrap();
        save(&path, &sample()).unwrap(); // 覆蓋既有檔案也要成功
        assert_eq!(load(&path), sample());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn missing_or_damaged_file_uses_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(load(&path), AppState::default());
        for damaged in ["", "{", "[]", "{\"snapshot\": 3}"] {
            fs::write(&path, damaged).unwrap();
            assert_eq!(load(&path), AppState::default(), "{damaged}");
        }
    }

    const PRO: &str = include_str!("../../core/tests/fixtures/statusline-pro.json");
    const NOW: i64 = 1_798_712_010; // 範例裡的 5 小時額度在 1_798_716_600 重置

    fn deliver(store: &Store, text: &str, modified: i64) {
        let path = store.inbox();
        fs::write(&path, text).unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified as u64);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    #[test]
    fn tick_shows_new_numbers_and_remembers_them() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("ai-quota-monitor");
        let store = Store::open(&data);
        assert_eq!(store.inbox(), data.join("inbox").join("claude.json"));
        assert_eq!(store.tick(NOW, &Utc).view.five_hour.num, "–");

        deliver(&store, PRO, NOW - 5);
        let view = store.tick(NOW, &Utc).view;
        assert_eq!(
            (view.five_hour.num.as_str(), view.seven_day.num.as_str()),
            ("18%", "1%")
        );
        assert!(!store.inbox().exists());

        let reopened = Store::open(&data);
        assert_eq!(reopened.tick(NOW, &Utc).view, view);
        // status line 的 JSON 也有專案路徑，不能保存下來。
        let saved = fs::read_to_string(data.join("state.json")).unwrap();
        assert!(!saved.contains("/home/user"), "{saved}");
    }

    #[test]
    fn broken_inbox_keeps_the_last_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        deliver(&store, PRO, NOW);
        let before = store.tick(NOW, &Utc).view;
        deliver(&store, "{ 寫到一半", NOW);
        assert_eq!(store.tick(NOW, &Utc).view, before);
        assert!(!store.inbox().exists());
    }

    #[test]
    fn abandoned_partial_files_are_cleaned_up() {
        // Claude Code 會中途取消還沒跑完的 status line，留下含有專案路徑的暫存檔。
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        let part = |name: &str, modified: i64| {
            let path = store.inbox().with_file_name(name);
            fs::write(&path, PRO).unwrap();
            let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified as u64);
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(when)
                .unwrap();
        };
        part("claude.json.tmp.111", NOW - 61);
        part("claude.reading", NOW - 61);
        part("claude.json.tmp.222", NOW - 5); // 可能正在寫入，不能刪
        store.tick(NOW, &Utc);
        let left: Vec<_> = fs::read_dir(store.inbox().parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, ["claude.json.tmp.222"]);
    }

    #[test]
    fn file_time_in_the_future_counts_as_now() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        deliver(&store, PRO, NOW + 3_600);
        store.tick(NOW, &Utc);
        assert_eq!(
            store.read(|s| s.snapshot.five_hour.as_ref().unwrap().seen_at),
            NOW
        );
    }

    #[test]
    fn tick_reports_notices_once_even_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        let fast = r#"{"session_id":"a","rate_limits":{"five_hour":{"used_percentage":84,"resets_at":1798718490}}}"#;
        deliver(&store, fast, NOW); // 已過 192 分鐘
        assert_eq!(store.tick(NOW, &Utc).notices.len(), 1);
        assert_eq!(store.tick(NOW + 2, &Utc).notices, []);
        assert_eq!(Store::open(dir.path()).tick(NOW + 4, &Utc).notices, []);
    }

    #[test]
    fn older_file_without_new_fields_keeps_what_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, r#"{"prefs":{"running_out":false}}"#).unwrap();
        let s = load(&path);
        assert!(!s.prefs.running_out);
        assert!(s.prefs.restored);
    }
}
