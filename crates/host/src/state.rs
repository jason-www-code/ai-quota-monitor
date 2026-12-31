//! 保存讀數、通知紀錄與偏好，讓程式重新開啟後能接續。

use crate::connect::Place;
use crate::inbox;
use chrono::TimeZone;
use quota_core::notify::{due_notices, message, NotifyState, Prefs};
use quota_core::poll::{Poll, Why};
use quota_core::tool::{Account, Pool, ReadError, Tool};
use quota_core::usage::{parse_statusline, Snapshot, WindowKind};
use quota_core::view::{panel, PanelView, Source};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    /// 連接成功的工具。只有這些會顯示。
    pub links: BTreeMap<Tool, Link>,
    pub prefs: Prefs,
    /// 曾經連接成功過。
    pub connected_before: bool,
}

/// 一個已連接的工具。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// 工具裝在哪裡。
    pub place: Place,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub pools: BTreeMap<Pool, PoolState>,
    /// 最近一次讀取失敗的原因。重新開啟程式會再讀一次，所以不必保存。
    #[serde(skip)]
    pub trouble: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoolState {
    pub snapshot: Snapshot,
    pub notify: NotifyState,
}

impl Link {
    fn new(place: Place) -> Link {
        Link {
            place,
            plan: None,
            pools: BTreeMap::new(),
            trouble: None,
        }
    }

    /// 換成新讀到的額度，保留已經通知過的紀錄。
    fn accept(&mut self, account: Account) {
        self.trouble = None;
        self.plan = account.plan;
        let mut old = std::mem::take(&mut self.pools);
        for (pool, snapshot) in account.pools {
            let notify = old.remove(&pool).unwrap_or_default().notify;
            self.pools.insert(pool, PoolState { snapshot, notify });
        }
    }
}

impl AppState {
    fn view<Tz: TimeZone>(&self, now: i64, tz: &Tz) -> PanelView {
        let sources: Vec<_> = self
            .links
            .iter()
            .map(|(tool, link)| Source {
                tool: *tool,
                plan: link.plan.clone(),
                pools: link
                    .pools
                    .iter()
                    .map(|(pool, p)| (*pool, p.snapshot.clone()))
                    .collect(),
                trouble: link.trouble.clone(),
                place: link.place.name(),
            })
            .collect();
        panel(&sources, now, tz)
    }
}

/// 程式執行期間的狀態，每次改變都會寫回檔案。
pub struct Store {
    dir: PathBuf,
    state: Mutex<AppState>,
    polls: Mutex<Polls>,
}

#[derive(Default)]
struct Polls {
    each: BTreeMap<Tool, Poll>,
    /// 最近一次打開小視窗的時間。
    asked_at: i64,
}

pub struct Tick {
    pub view: PanelView,
    /// 要發出的通知內文。
    pub notices: Vec<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    /// `dir` 是本程式的資料夾，不存在就建立。收件檔的資料夾也要先建好，橋接腳本不會建立它。
    pub fn open(dir: &Path) -> Store {
        let store = Store {
            dir: dir.into(),
            state: Mutex::new(load(&dir.join("state.json"))),
            polls: Mutex::default(),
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
        f(&lock(&self.state))
    }

    pub fn update<T>(&self, f: impl FnOnce(&mut AppState) -> T) -> T {
        let mut state = lock(&self.state);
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

    pub fn view<Tz: TimeZone>(&self, now: i64, tz: &Tz) -> PanelView {
        self.read(|s| s.view(now, tz))
    }

    /// 記下連接成功的工具。Claude 的數字之後才會送來，其他工具在連接時就已經讀到。
    pub fn link(&self, tool: Tool, place: Place, account: Option<Account>, now: i64) {
        lock(&self.polls)
            .each
            .entry(tool)
            .or_default()
            .record(now, None);
        self.update(|s| {
            let link = s.links.entry(tool).or_insert(Link::new(place.clone()));
            link.place = place;
            match account {
                Some(account) => link.accept(account),
                None => drop(link.pools.entry(Pool::Claude).or_default()),
            }
        });
    }

    /// 是不是第一次連接成功。只有第一次會回答「是」。
    pub fn first_connection(&self) -> bool {
        self.update(|s| !std::mem::replace(&mut s.connected_before, true))
    }

    /// 取消連接，並刪掉這個工具的資料。
    pub fn unlink(&self, tool: Tool) {
        self.update(|s| s.links.remove(&tool));
    }

    /// 小視窗打開了，盡快更新數字。
    pub fn ask(&self, now: i64) {
        lock(&self.polls).asked_at = now;
    }

    /// 現在該不該讀取這個工具的額度。要讀取時回傳它的位置與原因。
    pub fn poll_due(&self, tool: Tool, now: i64) -> Option<(Place, Why)> {
        let (place, reset_at) = self.read(|s| {
            let link = s.links.get(&tool)?;
            // 讀到之後才發生的重置，表示手上的數字已經不能用。
            let reset_at = link
                .pools
                .values()
                .flat_map(|p| WindowKind::ALL.map(|kind| p.snapshot.get(kind)))
                .flatten()
                .filter(|r| r.seen_at < r.resets_at && r.resets_at <= now)
                .map(|r| r.resets_at)
                .max();
            Some((link.place.clone(), reset_at))
        })?;
        let mut polls = lock(&self.polls);
        let asked_at = polls.asked_at;
        let poll = polls.each.entry(tool).or_default();
        Some((place, poll.why(now, asked_at, reset_at)?))
    }

    /// 時間到了，但這次不讀取。
    pub fn skip(&self, tool: Tool, now: i64) {
        lock(&self.polls).each.entry(tool).or_default().skip(now);
    }

    /// 記下從 `place` 讀取的結果。失敗時保留上一次的數字。
    pub fn record(&self, tool: Tool, place: &Place, result: Result<Account, ReadError>, now: i64) {
        let error = result.as_ref().err().cloned();
        let is_current = self.update(|s| {
            // 讀取期間可能已經取消連接，或改連到別的位置。
            let Some(link) = s.links.get_mut(&tool).filter(|link| link.place == *place) else {
                return false;
            };
            match result {
                Ok(account) => link.accept(account),
                Err(e) => link.trouble = Some(e.message(tool)),
            }
            true
        });
        if is_current {
            let mut polls = lock(&self.polls);
            polls
                .each
                .entry(tool)
                .or_default()
                .record(now, error.as_ref());
        }
    }

    /// 收取新資料，算出現在要顯示的內容與要發的通知。
    pub fn tick<Tz: TimeZone>(&self, now: i64, tz: &Tz) -> Tick {
        let arrived = inbox::take(&self.inbox())
            .and_then(|(text, seen_at)| parse_statusline(&text, seen_at.min(now)).ok());
        inbox::sweep(&self.inbox(), now);
        self.update(|s| {
            if let (Some(new), Some(link)) = (arrived, s.links.get_mut(&Tool::Claude)) {
                let pool = link.pools.entry(Pool::Claude).or_default();
                pool.snapshot.absorb(new);
            }
            let mut notices = Vec::new();
            for link in s.links.values_mut() {
                for (pool, p) in &mut link.pools {
                    let due = due_notices(&p.snapshot, &mut p.notify, s.prefs, now);
                    let texts = due
                        .into_iter()
                        .map(|notice| message(*pool, notice, &p.snapshot, now, tz));
                    notices.extend(texts);
                }
            }
            Tick {
                view: s.view(now, tz),
                notices,
            }
        })
    }
}

/// 檔案不存在或損毀時使用預設值。
pub fn load(path: &Path) -> AppState {
    let Ok(bytes) = fs::read(path) else {
        return AppState::default();
    };
    let mut state: AppState = serde_json::from_slice(&bytes).unwrap_or_default();
    if let Ok(old) = serde_json::from_slice::<FirstVersion>(&bytes) {
        state
            .links
            .entry(Tool::Claude)
            .or_insert_with(|| old.into());
    }
    state.connected_before |= !state.links.is_empty();
    state
}

/// 0.1.0 只有 Claude，直接放在最外層。
#[derive(Deserialize)]
struct FirstVersion {
    connection: Place,
    #[serde(default)]
    snapshot: Snapshot,
    #[serde(default)]
    notify: NotifyState,
}

impl From<FirstVersion> for Link {
    fn from(old: FirstVersion) -> Link {
        let mut link = Link::new(old.connection);
        let pool = PoolState {
            snapshot: old.snapshot,
            notify: old.notify,
        };
        link.pools.insert(Pool::Claude, pool);
        link
    }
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
        s.prefs.restored = false;
        let mut claude = Link::new(ubuntu());
        claude.pools.entry(Pool::Claude).or_default().snapshot = Snapshot {
            five_hour: reading(38.5, 200, 100),
            seven_day: None,
        };
        s.links.insert(Tool::Claude, claude);
        let mut agy = Link::new(Place::Host);
        agy.plan = Some("X".into());
        agy.pools.insert(Pool::AgyOther, PoolState::default());
        s.links.insert(Tool::Agy, agy);
        s.connected_before = true;
        s
    }

    fn ubuntu() -> Place {
        Place::Wsl {
            distro: "Ubuntu".into(),
        }
    }

    fn reading(used: f64, resets_at: i64, seen_at: i64) -> Option<Reading> {
        Some(Reading {
            used,
            resets_at,
            seen_at,
            session_id: String::new(),
        })
    }

    fn codex(used: f64, resets_at: i64, seen_at: i64) -> Account {
        let snapshot = Snapshot {
            five_hour: reading(used, resets_at, seen_at),
            seven_day: None,
        };
        Account {
            plan: Some("ChatGPT Plus".into()),
            pools: vec![(Pool::Codex, snapshot)],
        }
    }

    /// 已經連接 Claude 的程式。
    fn with_claude(dir: &Path) -> Store {
        let store = Store::open(dir);
        store.link(Tool::Claude, ubuntu(), None, NOW);
        store
    }

    fn due(store: &Store, tool: Tool, now: i64) -> Option<Place> {
        store.poll_due(tool, now).map(|(place, _)| place)
    }

    fn numbers(view: &PanelView) -> Vec<&str> {
        let limits = view.tools.iter().flat_map(|t| &t.limits);
        limits.map(|l| l.num.as_str()).collect()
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
        for damaged in ["", "{", "[]", "{\"links\": 3}"] {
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
        let store = with_claude(&data);
        assert_eq!(store.inbox(), data.join("inbox").join("claude.json"));
        assert_eq!(numbers(&store.tick(NOW, &Utc).view), ["–", "–"]);

        deliver(&store, PRO, NOW - 5);
        let view = store.tick(NOW, &Utc).view;
        assert_eq!(numbers(&view), ["剩 82%", "剩 99%"]);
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
        let store = with_claude(dir.path());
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
        let store = with_claude(dir.path());
        deliver(&store, PRO, NOW + 3_600);
        store.tick(NOW, &Utc);
        let seen_at = store.read(|s| {
            let pool = &s.links[&Tool::Claude].pools[&Pool::Claude];
            pool.snapshot.five_hour.as_ref().unwrap().seen_at
        });
        assert_eq!(seen_at, NOW);
    }

    #[test]
    fn tick_reports_notices_once_even_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = with_claude(dir.path());
        let fast = r#"{"session_id":"a","rate_limits":{"five_hour":{"used_percentage":84,"resets_at":1798718490}}}"#;
        deliver(&store, fast, NOW); // 已過 192 分鐘
        let first = store.tick(NOW, &Utc).notices;
        assert!(first[0].starts_with("Claude 每 5 小時額度約 "), "{first:?}");
        assert_eq!(first.len(), 1);
        assert!(store.tick(NOW + 2, &Utc).notices.is_empty());
        assert!(Store::open(dir.path())
            .tick(NOW + 4, &Utc)
            .notices
            .is_empty());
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

    #[test]
    fn first_version_keeps_its_connection_and_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let old = r#"{
            "snapshot": {"five_hour": {"used": 31.0, "resets_at": 1798716600, "seen_at": 1798712000, "session_id": "a"}, "seven_day": null},
            "notify": {"five_hour": {"warned": 1798716600, "spent": null}},
            "prefs": {"running_out": false, "restored": true},
            "connection": {"kind": "wsl", "distro": "Ubuntu"}
        }"#;
        fs::write(&path, old).unwrap();
        let s = load(&path);
        assert!(!s.prefs.running_out);
        let link = &s.links[&Tool::Claude];
        assert_eq!(link.place, ubuntu());
        let pool = &link.pools[&Pool::Claude];
        assert_eq!(pool.snapshot.five_hour.as_ref().unwrap().used, 31.0);
        assert_ne!(pool.notify, NotifyState::default());
        assert!(s.connected_before); // 自動啟動已經設定過，不要再改使用者的選擇

        // 還沒連接的 0.1.0 沒有東西要保留。
        fs::write(&path, r#"{"prefs":{},"connection":null}"#).unwrap();
        assert_eq!(load(&path), AppState::default());
        // 新版存過之後，不能再把舊的連接變回來。
        save(&path, &AppState::default()).unwrap();
        assert!(load(&path).links.is_empty());
    }

    #[test]
    fn only_connected_tools_are_shown() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        assert!(store.tick(NOW, &Utc).view.tools.is_empty());

        store.link(Tool::Codex, ubuntu(), Some(codex(41.0, NOW + 60, NOW)), NOW);
        // 沒有連接 Claude 時，就算收到資料也不顯示，而且一樣要刪掉。
        deliver(&store, PRO, NOW);
        let view = store.tick(NOW, &Utc).view;
        let shown: Vec<_> = view.tools.iter().map(|t| t.tool).collect();
        assert_eq!(shown, [Tool::Codex]);
        assert!(!store.inbox().exists());

        store.link(Tool::Claude, ubuntu(), None, NOW);
        let view = store.tick(NOW, &Utc).view;
        let shown: Vec<_> = view.tools.iter().map(|t| t.tool).collect();
        assert_eq!(shown, [Tool::Claude, Tool::Codex]);

        store.unlink(Tool::Codex);
        store.unlink(Tool::Claude);
        assert!(store.tick(NOW, &Utc).view.tools.is_empty());
        let saved = fs::read_to_string(dir.path().join("state.json")).unwrap();
        assert!(!saved.contains("41"), "{saved}");
    }

    #[test]
    fn connecting_claude_again_keeps_its_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let store = with_claude(dir.path());
        deliver(&store, PRO, NOW);
        store.tick(NOW, &Utc);
        store.link(Tool::Claude, Place::Host, None, NOW);
        assert_eq!(numbers(&store.view(NOW, &Utc)), ["剩 82%", "剩 99%"]);
        assert_eq!(
            store.read(|s| s.links[&Tool::Claude].place.clone()),
            Place::Host
        );
    }

    #[test]
    fn polling_follows_the_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        assert_eq!(due(&store, Tool::Codex, NOW), None); // 沒有連接就不讀

        let reset = NOW + 120;
        store.link(Tool::Codex, ubuntu(), Some(codex(41.0, reset, NOW)), NOW);
        assert_eq!(due(&store, Tool::Codex, NOW + 90), None);
        store.ask(NOW + 80);
        assert_eq!(due(&store, Tool::Codex, NOW + 90), Some(ubuntu()));
        assert_eq!(due(&store, Tool::Agy, NOW + 90), None);

        store.record(
            Tool::Codex,
            &ubuntu(),
            Ok(codex(42.0, reset, NOW + 90)),
            NOW + 90,
        );
        assert_eq!(numbers(&store.view(NOW + 90, &Utc)), ["剩 58%"]);
        assert_eq!(due(&store, Tool::Codex, NOW + 140), None);
        assert_eq!(due(&store, Tool::Codex, NOW + 150), Some(ubuntu())); // 剛重置

        // 重新開啟程式時馬上讀一次。
        let reopened = Store::open(dir.path());
        assert_eq!(due(&reopened, Tool::Codex, NOW + 91), Some(ubuntu()));
    }

    #[test]
    fn failed_poll_keeps_the_last_numbers_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        let account = codex(41.0, NOW + 9_000, NOW);
        store.link(Tool::Codex, ubuntu(), Some(account.clone()), NOW);
        store.record(Tool::Codex, &ubuntu(), Err(ReadError::SignedOut), NOW + 300);
        let view = store.view(NOW + 300, &Utc);
        assert_eq!(numbers(&view), ["剩 59%"]);
        assert!(
            view.footer.contains("Codex CLI 還沒登入"),
            "{}",
            view.footer
        );
        assert_eq!(due(&store, Tool::Codex, NOW + 99_999), None);

        // 重新連接後恢復正常。
        store.link(Tool::Codex, ubuntu(), Some(account), NOW + 400);
        assert!(!store.view(NOW + 400, &Utc).footer.contains("登入"));
        assert_eq!(due(&store, Tool::Codex, NOW + 700), Some(ubuntu()));
    }

    #[test]
    fn result_for_another_connection_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        let old = || Ok(codex(41.0, NOW + 9_000, NOW));
        store.record(Tool::Codex, &ubuntu(), old(), NOW);
        assert!(store.view(NOW, &Utc).tools.is_empty());

        // 讀取期間改連到別的位置：舊的結果和錯誤都不能算在新的連接上。
        let fresh = codex(10.0, NOW + 9_000, NOW);
        store.link(Tool::Codex, Place::Host, Some(fresh), NOW);
        store.record(Tool::Codex, &ubuntu(), old(), NOW + 1);
        store.record(Tool::Codex, &ubuntu(), Err(ReadError::SignedOut), NOW + 1);
        let view = store.view(NOW + 1, &Utc);
        assert_eq!(numbers(&view), ["剩 90%"]);
        assert!(!view.footer.contains("登入"), "{}", view.footer);
        assert_eq!(due(&store, Tool::Codex, NOW + 300), Some(Place::Host));
    }

    #[test]
    fn skipped_poll_waits_until_the_user_asks() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        store.link(Tool::Codex, ubuntu(), Some(codex(1.0, 0, NOW)), NOW);
        assert_eq!(
            store.poll_due(Tool::Codex, NOW + 300),
            Some((ubuntu(), Why::Schedule))
        );
        store.skip(Tool::Codex, NOW + 300);
        assert_eq!(store.poll_due(Tool::Codex, NOW + 302), None);
        store.ask(NOW + 303);
        assert_eq!(
            store.poll_due(Tool::Codex, NOW + 304),
            Some((ubuntu(), Why::Asked))
        );
    }

    #[test]
    fn autostart_is_turned_on_only_the_first_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        assert!(store.first_connection());
        assert!(!store.first_connection());
        assert!(!Store::open(dir.path()).first_connection());
    }

    #[test]
    fn notices_survive_new_readings() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        // 已過 192 分鐘、用了 84%。
        let fast = |seen_at| codex(84.0, NOW + 6_480, seen_at);
        store.link(Tool::Codex, ubuntu(), Some(fast(NOW)), NOW);
        let notices = store.tick(NOW, &Utc).notices;
        assert!(
            notices[0].starts_with("Codex 每 5 小時額度約 "),
            "{notices:?}"
        );
        store.record(Tool::Codex, &ubuntu(), Ok(fast(NOW + 300)), NOW + 300);
        assert!(store.tick(NOW + 300, &Utc).notices.is_empty());
    }
}
