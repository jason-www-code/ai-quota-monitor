# AI 額度監控小視窗 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 做一個 Windows 與 Mac 的系統匣小視窗，顯示 Claude Pro 每 5 小時與每週額度的用量、重置時間與計算方式。

**Architecture:** Claude Code 的 status line 執行橋接腳本，把 JSON 寫到收件檔。純 Rust 的 `quota-core` 負責解析、合併、狀態判斷、通知時機與圖示繪製；Tauri 程式負責系統匣、視窗、檔案監看與連接；畫面只顯示 core 算好的結果。

**Tech Stack:** Rust、Tauri v2、TypeScript + Vite（無前端框架）、POSIX sh、PowerShell、GitHub Actions。

**Spec:** `docs/superpowers/specs/2026-12-31-quota-tray-design.md`

## Global Constraints

- 不讀取、保存或傳送 Claude 的登入憑證；程式不連線到任何網路。
- 收件檔：Windows `%LOCALAPPDATA%\ai-quota-monitor\inbox\claude.json`；Mac `~/Library/Application Support/ai-quota-monitor/inbox/claude.json`。
- 只保存 `session_id`、兩份額度的數值和時間；讀完刪除收件檔。
- 視窗固定 340 × 440。樣式與文案依設計稿 `Panel.dc.html`，介面使用繁體中文，時間用電腦的時區。
- 門檻：過時 30 分鐘；剛開始 5%；同一輪容許誤差 5 分鐘；通知門檻已用 50%。
- 橋接腳本不依賴 `jq` 等額外工具；任何失敗都不能影響原本的 status line。
- 第一版不讀取 Codex 與 Gemini（AGY），設定裡顯示「之後支援」。
- 不簽章。README 必須註明「Mac 版未實機測試」。

## Review Focus

1. **重複連接**：已連接時再連一次，橋接腳本不能把自己當成「原本的 status line」而無限呼叫。→ Task 5
2. **資料夾名稱有空白或中文**（例如 `C:\Users\王 小明`）：收件檔仍要寫入正確位置。→ Task 1、Task 6
3. **欄位是 `null`、缺少，或百分比是整數**：略過有問題的那一份，另一份照常顯示。→ Task 2
4. **原本的 status line 失敗或不讀 stdin**：輸出與結束代碼原樣保留，收件檔照樣寫入。→ Task 1、Task 6
5. **工作列在副螢幕或螢幕側邊，座標為負**：視窗仍完整落在該螢幕內。→ Task 4

## File Structure

```
bridge/bridge.sh            WSL 與 Mac 的橋接腳本
bridge/bridge.ps1           Windows 的橋接腳本
tests/bridge.test.sh        bridge.sh 的測試
tests/bridge.test.ps1       bridge.ps1 的測試
crates/core/src/usage.rs    解析 status line JSON、合併讀數
crates/core/src/status.rs   七種狀態與預估用完時間
crates/core/src/view.rs     畫面、提示與圖示旁文字
crates/core/src/notify.rs   通知時機
crates/core/src/icon.rs     兩條直條的 RGBA 圖示
crates/core/src/placement.rs  小視窗位置
crates/core/src/claude_settings.rs  修改與還原 settings.json 內容
src-tauri/src/main.rs       啟動、單一執行個體、plugin 註冊
src-tauri/src/tray.rs       圖示、選單、點擊
src-tauri/src/popover.rs    顯示、隱藏、定位
src-tauri/src/inbox.rs      監看、讀取、刪除收件檔
src-tauri/src/state.rs      保存讀數、通知紀錄與偏好
src-tauri/src/connect.rs    安裝與移除橋接腳本
src-tauri/src/commands.rs   給畫面呼叫的指令
ui/                         index.html、main.ts、style.css、Barlow 字型
.github/workflows/ci.yml    測試與打包
README.md                   安裝、安全警告、限制
```

---

### Task 1: 橋接腳本，並驗證最大風險

**這一項沒通過就停下來，和使用者重新討論，不進行後面的工作。**

**Files:** Create `bridge/bridge.sh`、`tests/bridge.test.sh`、`.gitignore`

**Interfaces:**
- Produces: `sh bridge.sh`，設定從同一資料夾讀取：`inbox-path`（一行，收件檔完整路徑）、`original-command`（選用，原本 status line 的指令）。stdin 是 status line JSON，stdout 與結束代碼等於原本指令的結果；沒有原本指令時，無輸出、結束代碼 0。

- [ ] **Step 1: 初始化 git**，建立 `.gitignore`（`node_modules/`、`target/`、`dist/`、`.claude/settings.local.json`），提交現有文件。
- [ ] **Step 2: 寫會失敗的測試** `tests/bridge.test.sh`，每個案例使用獨立的暫存資料夾：
  - `writes_when_rate_limits_present`：收件檔內容與輸入完全相同
  - `keeps_old_file_when_rate_limits_missing`：先放 `OLD`，輸入 `{"model":{}}`，收件檔仍是 `OLD`
  - `path_with_space_and_chinese`：路徑含 `王 小明`，寫入成功
  - `passes_output_and_exit_code`：原本指令 `cat >/dev/null; printf 'hi'; exit 3` → stdout `hi`、結束代碼 `3`、收件檔已寫入
  - `original_ignores_stdin`：原本指令 `printf ok` → stdout `ok`、收件檔已寫入
  - `unwritable_inbox_is_silent`：收件檔位置不可寫 → stderr 為空、原本指令照常輸出
  - `no_original_prints_nothing`：stdout 為空、結束代碼 `0`
- [ ] **Step 3:** 執行 `sh tests/bridge.test.sh`，預期 FAIL（找不到 `bridge.sh`）。
- [ ] **Step 4: 實作 `bridge/bridge.sh`**。以 `case` 比對 `"rate_limits"`；寫到同資料夾的 `claude.json.tmp.$$` 再 `mv -f`。
- [ ] **Step 5:** 執行 `sh tests/bridge.test.sh`，預期全部 PASS。
- [ ] **Step 6: 實際驗證。** 只在這個專案的 `.claude/settings.local.json` 暫時設定 `statusLine`，指向橋接腳本，收件檔指到 Windows 的 `%LOCALAPPDATA%\ai-quota-monitor\inbox\claude.json`。不動使用者的全域設定。Claude Code 下一次回應後，確認：
  - 收件檔出現在 Windows 端，且含 `rate_limits.five_hour` 與 `rate_limits.seven_day`
  - 數字與使用者在 `/usage` 看到的相同
  - 沒有原本 status line 時，Claude Code 是否多出一行空白（請使用者看一眼）
- [ ] **Step 7:** 移除暫時設定。把去除路徑與 `session_id` 的真實範例存成 `crates/core/tests/fixtures/statusline-pro.json`，提交。

---

### Task 2: 解析與合併讀數，建立自動測試

**Files:** Create `Cargo.toml`（workspace）、`crates/core/Cargo.toml`、`crates/core/src/{lib,usage}.rs`、`.github/workflows/ci.yml`

**Interfaces:**
- Produces:
```rust
pub enum WindowKind { FiveHour, SevenDay }           // fn length_secs(self) -> i64：18_000／604_800
pub struct Reading { pub used: f64, pub resets_at: i64, pub seen_at: i64, pub session_id: String }
pub struct Snapshot { pub five_hour: Option<Reading>, pub seven_day: Option<Reading> } // serde + Default
pub fn parse_statusline(json: &str, seen_at: i64) -> Result<Snapshot, ParseError>
pub fn merge(old: Option<Reading>, new: Option<Reading>) -> Option<Reading>
impl Snapshot { pub fn absorb(&mut self, new: Snapshot) }
```

- [ ] **Step 1: 寫會失敗的測試**
  - `parses_real_pro_fixture`：兩份額度都是 `Some`
  - `integer_percentage_is_accepted`：`38` → `38.0`
  - `null_or_missing_window_is_none`：`five_hour: null` 時，`seven_day` 仍為 `Some`
  - `out_of_range_is_dropped`：`-1` 與 `101` → `None`
  - `invalid_json_is_error`
  - `later_reset_wins`、`earlier_reset_is_ignored`
  - `same_round_same_session_accepts_lower`：62 → 40，同 `session_id`，結果 40
  - `same_round_other_session_keeps_higher`：62 與 40，不同 `session_id`，結果 62，`seen_at` 不變
  - `reset_within_300s_is_same_round`：相差 300 秒視為同一輪，301 秒視為新的一輪
  - `missing_new_keeps_old`
- [ ] **Step 2:** 執行 `cargo test -p quota-core`，預期編譯失敗。WSL 沒有 Rust，先用 rustup 安裝到使用者目錄。
- [ ] **Step 3: 實作 `usage.rs`**，執行測試，預期 PASS。
- [ ] **Step 4: 建立 `ci.yml`** 的 `test` job：在 `ubuntu-latest`、`windows-latest`、`macos-latest` 執行 `cargo test -p quota-core`；在 ubuntu 與 macos 執行 `sh tests/bridge.test.sh`。
- [ ] **Step 5: 提交，建立私人 repository `ai-quota-monitor` 並推送**（使用者已同意）：`gh repo create ai-quota-monitor --private --source . --push`。預期三個系統的測試都通過。

---

### Task 3: 狀態判斷與畫面文字

**Files:** Create `crates/core/src/{status,view}.rs`

**Interfaces:**
- Consumes: Task 2 的 `WindowKind`、`Reading`、`Snapshot`
- Produces:
```rust
pub enum Status { NoData, Reset, Spent, Stale, JustStarted, Fast { runs_out_at: i64 }, Fine }
pub fn status(kind: WindowKind, r: Option<&Reading>, now: i64) -> Status
pub enum Tone { Blue, Orange, Grey, Empty }
pub struct LimitView { pub name: String, pub rule: String, pub num: String, pub used_pct: Option<u8>,
                       pub time_pct: Option<u8>, pub reset: String, pub note: String, pub tone: Tone }
pub struct PanelView { pub five_hour: LimitView, pub seven_day: LimitView, pub footer: String,
                       pub tooltip: String, pub menu_title: String }   // serde Serialize
pub fn panel<Tz: chrono::TimeZone>(s: &Snapshot, now: i64, tz: &Tz) -> PanelView
```

- [ ] **Step 1: 寫狀態的測試**，每種狀態一個，另加邊界：
  - `spent_beats_stale`：已用 100% 且資料 40 分鐘前 → `Spent`
  - `reset_beats_spent`：現在等於 `resets_at` → `Reset`
  - `stale_after_30_minutes`：1800 秒不是過時，1801 秒是
  - `just_started_below_5_percent`：5 小時額度在 899 秒 → `JustStarted`，900 秒不是
  - `fast_projection`：已用 84、已過 192 分鐘 → `Fast`，用完時間是 36 或 37 分鐘後
  - `projection_uses_seen_at`：只改變 `now`，`runs_out_at` 不變
- [ ] **Step 2: 寫文字的測試**，時區 UTC+8、現在是 2026-12-31 14:20，逐字比對：
  - 正常：`16:30 重置，還有 2 小時 10 分`／`時間過了 57%，撐得到重置`
  - 每週：`1/4（一）09:00 重置，還有 3 天 18 小時`
  - 快用完：`時間才過 64%，約 14:57 就會用完`
  - 已用完：`16:08 恢復，還有 1 小時 48 分`，`menu_title` 為 `16:08 恢復`
  - 已重置：`這一輪已在 13:10 重置`／`重置前最後讀到 62%`，數字為 `–`
  - 過時：`11:05 的數字，之後可能又用了一些`
  - 沒有資料：`還沒有資料`，footer 為 `在 Claude Code 送出一則訊息就會出現數字`
  - 每週用完時，5 小時的 note 為 `每週額度已用完，要等每週重置`
  - tooltip 為 `5 小時 38%，每週 41%`；規則文字為 `從第一則訊息起算`、`所有模型合計，固定時間重置`
- [ ] **Step 3:** 執行 `cargo test -p quota-core`，預期 FAIL。
- [ ] **Step 4: 實作。** 狀態依規格 5.1 的順序判斷；`time_pct` 與預估都以 `seen_at` 計算。執行測試，預期 PASS，提交。

---

### Task 4: 通知時機、圖示與視窗位置

**Files:** Create `crates/core/src/{notify,icon,placement}.rs`

**Interfaces:**
- Consumes: Task 3 的 `status`、`Tone`
- Produces:
```rust
pub enum Notice { RunningOut { kind: WindowKind, runs_out_at: i64 }, Restored { kind: WindowKind } }
pub struct Prefs { pub running_out: bool, pub restored: bool }
pub struct NotifyState { /* 每份額度已提醒與已用完的那一輪 resets_at */ }  // serde + Default
pub fn due_notices(s: &Snapshot, st: &mut NotifyState, p: Prefs, now: i64) -> Vec<Notice>
pub enum Bar { Fill { pct: u8, tone: Tone }, Hollow }
pub enum Palette { LightTaskbar, DarkTaskbar, Template }
pub fn draw(five: Bar, week: Bar, size: u32, palette: Palette) -> Vec<u8>   // RGBA，size*size*4
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
pub fn popover_origin(tray: Rect, win: (i32, i32), work: Rect, gap: i32) -> (i32, i32)
```

- [ ] **Step 1: 寫通知測試**：`warns_once_per_round`、`no_warning_below_50_percent`、`warns_again_next_round`、`restored_only_if_was_spent`、`five_hour_restored_suppressed_while_week_spent`、`restored_after_sleep_fires_once`（`now` 直接跳過重置時間 3 小時）、`prefs_off_returns_empty`
- [ ] **Step 2: 寫圖示測試**：緩衝區長度為 `size*size*4`；`pct` 0、50、100 的填色高度遞增；`Hollow` 的中心像素透明；`Template` 的 RGB 全為 0，只用 alpha
- [ ] **Step 3: 寫位置測試**：工作列在下、上、左、右，以及 Mac 選單列；副螢幕 `work.x = -1920`；圖示貼近螢幕角落。每個案例都要求視窗完整落在 `work` 內，且不蓋住圖示
- [ ] **Step 4:** 確認 FAIL，實作，確認 PASS，提交。

---

### Task 5: 修改與還原 Claude Code 設定

**Files:** Create `crates/core/src/claude_settings.rs`

**Interfaces:**
- Produces:
```rust
pub struct Patched { pub text: String, pub original: Option<serde_json::Value> }
pub enum PatchError { InvalidJson, AlreadyConnected, ChangedByOthers }
pub fn connect(settings: &str, bridge_cmd: &str) -> Result<Patched, PatchError>
pub fn disconnect(settings: &str, bridge_cmd: &str, original: Option<&serde_json::Value>) -> Result<String, PatchError>
```

- [ ] **Step 1: 寫會失敗的測試**
  - `empty_file_becomes_valid_settings`
  - `keeps_other_keys_and_order`
  - `keeps_padding_and_refresh_interval`：只換 `command`
  - `connect_twice_is_already_connected`
  - `invalid_json_is_refused`
  - `round_trip_restores_statusline`：有與沒有原本 status line 各一次
  - `disconnect_refuses_when_changed`：`command` 不是 `bridge_cmd` → `ChangedByOthers`
- [ ] **Step 2:** 確認 FAIL，實作（`serde_json` 開啟 `preserve_order`），確認 PASS，提交。

---

### Task 6: Windows 橋接腳本

**Files:** Create `bridge/bridge.ps1`、`tests/bridge.test.ps1`；Modify `.github/workflows/ci.yml`

**Interfaces:**
- Produces: 行為與 Task 1 相同，用 `powershell -NoProfile -ExecutionPolicy Bypass -File <路徑>` 執行。

- [ ] **Step 1:** 以 PowerShell 寫出 Task 1 的七個案例，另加 `utf8_is_preserved`：輸入含「專案」，寫入的位元組與輸入相同，沒有 BOM。
- [ ] **Step 2:** 確認 FAIL，實作（stdin 以 UTF-8 位元組讀取），用 `powershell.exe` 執行，確認 PASS。
- [ ] **Step 3:** 在 CI 的 `windows-latest` 加入這個測試，提交並推送，確認通過。

---

### Task 7: Tauri 程式：系統匣、小視窗、讀取收件檔

**Files:** Create `src-tauri/`（`tauri.conf.json`、`capabilities/default.json`、`src/{main,tray,popover,inbox,state}.rs`）、`ui/`（`index.html`、`main.ts`、`style.css`、`fonts/`）、`package.json`；Modify `ci.yml`

**Interfaces:**
- Consumes: Task 2 到 4 的全部公開函式
- Produces: Tauri 指令 `get_panel() -> PanelView`；事件 `panel-changed`（內容為 `PanelView`）；`state::AppState { snapshot, notify, prefs, connection }`，存於收件檔上一層的 `state.json`

- [ ] **Step 1: 寫 `inbox.rs` 的測試**：`take(path) -> Option<(String, i64)>` 回傳內容與修改時間並刪除檔案；檔案不存在回傳 `None`；檔案被占用時不 panic，留待下次。
- [ ] **Step 2: 實作 `inbox.rs` 與 `state.rs`**。監看資料夾，另外每 5 秒檢查一次作為備援；狀態檔損毀時改用預設值。
- [ ] **Step 3: 實作 `tray.rs` 與 `popover.rs`**：
  - 視窗設定：340 × 440、`visible: false`、`decorations: false`、`resizable: false`、`skipTaskbar: true`、`alwaysOnTop: true`
  - 左鍵放開時開關視窗，`show_menu_on_left_click(false)`；位置使用 Click 事件的 `rect`、`Monitor::work_area()` 與 `popover_origin`
  - `WindowEvent::Focused(false)` 與 Esc 收起視窗；因失去焦點而收起後 200 毫秒內的圖示點擊不重新打開
  - 右鍵選單：`開啟`、`結束`
  - Mac 用 `icon_templated` 與 `title`，並設為不顯示在 Dock；Windows 用彩色圖示與 `tooltip`，依工作列深淺色選 `Palette`
  - 每分鐘重算一次狀態，更新圖示與畫面
- [ ] **Step 4: 實作 `ui/`**：把設計稿的正常、快用完、已用完、過時畫面做成一般的 HTML 與 CSS。所有動態文字用 `textContent` 寫入；不載入任何遠端資源。
- [ ] **Step 5: 在 CI 加入 `build` job**：`tauri-apps/tauri-action`，Windows x64（NSIS、`currentUser`）、macOS arm64 與 x64（DMG，ad-hoc 簽署），`uploadWorkflowArtifacts: true`，不建立 release。
- [ ] **Step 6: 在使用者的 Windows 檢查。** 請使用者安裝，手動放入範例收件檔，確認圖示、視窗位置、收起方式與深淺色圖示。

---

### Task 8: 連接流程

**Files:** Create `src-tauri/src/{connect,commands}.rs`；Modify `ui/`、`src-tauri/src/main.rs`

**Interfaces:**
- Consumes: Task 5 的 `connect`／`disconnect`、`bridge/` 腳本（以 `include_str!` 內嵌）
- Produces:
```rust
pub enum Place { Host, Wsl { distro: String } }
pub fn list_distros() -> Vec<String>          // 第一個是預設發行版；Mac 回傳空陣列
pub fn connect(place: Place) -> Result<(), ConnectError>
pub fn disconnect() -> Result<(), ConnectError>
pub trait Files { fn read(&self, path: &str) -> io::Result<Option<String>>; fn write(&self, path: &str, text: &str) -> io::Result<()>; fn remove(&self, path: &str) -> io::Result<()>; }
```
- 橋接腳本與它的設定檔放在 `~/.claude/ai-quota-monitor/`。

- [ ] **Step 1: 以記憶體版 `Files` 寫測試**：`backs_up_before_writing`、`invalid_settings_changes_nothing`、`failure_midway_restores_backup`、`disconnect_removes_bridge`、`disconnect_keeps_settings_changed_by_others`、`wsl_list_output_utf16_is_parsed`（`wsl.exe -l -q` 的輸出是 UTF-16LE）
- [ ] **Step 2: 實作。** WSL 透過 `wsl.exe -d <distro> -- sh -c` 讀寫，內容走 stdin，不拼進指令字串；寫入時保留符號連結；不跳出主控台視窗。
- [ ] **Step 3: 實作第一次使用的畫面**：Mac 隱藏位置選項；多個發行版時顯示下拉選單；錯誤訊息顯示在按鈕上方。
- [ ] **Step 4:** 測試 PASS，提交並推送，確認打包成功。

---

### Task 9: 設定、通知與開機自動啟動

**Files:** Modify `src-tauri/src/{main,commands,state}.rs`、`ui/`

**Interfaces:**
- Consumes: Task 4 的 `due_notices`、Task 8 的 `disconnect`
- Produces: 指令 `get_settings`、`set_pref(name, value)`、`set_autostart(bool)`

- [ ] **Step 1:** 加入 plugin：single-instance（必須最先註冊）、notification、autostart。
- [ ] **Step 2: 實作設定畫面**，依設計稿。連接成功後才啟用開機自動啟動；取消勾選 Claude 時執行 `disconnect`；Codex 與 Gemini（AGY）停用並顯示「之後支援」。
- [ ] **Step 3: 通知文案**：`每 5 小時額度約 14:57 會用完，16:08 才重置`；`每 5 小時額度已恢復`。每週的把「每 5 小時」換成「每週」。通知權限被拒時，設定畫面顯示「系統已關閉通知」。
- [ ] **Step 4:** 提交並推送，確認打包成功。

---

### Task 10: 驗收與說明文件

**Files:** Create `README.md`

- [ ] **Step 1: 寫 README**：安裝步驟、未簽章警告、把圖示固定在工作列、資料來源與更新時機、如何取消連接、「Mac 版未實機測試」。
- [ ] **Step 2: 和使用者一起在 Windows 驗收規格第 8 節的第 1、2、3、5 項**，逐項記錄結果。
- [ ] **Step 3: 確認第 4、6 項**：三個系統的測試與兩個系統的打包都在 GitHub Actions 通過。
- [ ] **Step 4:** 修正發現的問題，提交並推送。
