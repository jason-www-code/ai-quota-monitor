# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

常駐在系統匣（Windows）或選單列（Mac）的 Tauri v2 小視窗，顯示 Claude Code、Codex CLI、Antigravity CLI（`agy`）的額度剩下多少。介面文字、註解、文件與 commit 訊息都用繁體中文。

規格在 `docs/superpowers/specs/`。`2026-12-31-three-tools-design.md` 較新，和 `2026-12-31-quota-tray-design.md` 衝突時以它為準。規格裡標「（使用者要求）」或列在「使用者決定的」的不要自行更改，標「（我的決定）」的可以討論。

## 指令

```sh
cargo test -p quota-core -p quota-host                 # 主要測試，三個系統都能跑
cargo test -p quota-core skipping_waits                # 單一測試（名稱的一部分即可）
cargo test -p quota-host --lib connect::tests          # 單一模組
cargo clippy -p quota-core -p quota-host --all-targets -- -D warnings
cargo fmt
sh tests/bridge.test.sh                                # 橋接腳本（Linux、WSL、Mac）
npm ci
npm run build                                          # tsc 型別檢查，並產生 dist/
npm run tauri dev                                      # 執行，需要 Windows 或 Mac
```

Windows 另外有 `powershell -NoProfile -ExecutionPolicy Bypass -File tests\bridge.test.ps1`。

- `src-tauri` 在 Linux／WSL 不能直接編譯。所以 workspace 根目錄的指令要用 `-p` 指定 crate。從 Linux 檢查它，要用 `--target x86_64-pc-windows-gnullvm` 交叉編譯（需要 llvm-mingw）。
- 畫面沒有自動測試。`dist/` 會在編譯時包進執行檔，改了 `ui/` 要先 `npm run build`；直接用 `cargo build` 時還要加 `--features tauri/custom-protocol`，否則會去連 dev server。
- 標了 `#[ignore]` 的測試需要真的 WSL 或 Codex CLI，環境變數寫在 `crates/host/src/query.rs` 各測試的註解裡。改到 `shell()` 或 `wsl.exe` 的呼叫時一定要跑：使用者的啟動檔與 `wsl.exe` 的行為，一般測試測不出來。

## 架構

分三層，越下層越容易測試：

- `crates/core`（`quota-core`）：純函式，不碰檔案、時鐘與系統。時間一律由參數傳入。**額度的文字與顏色判斷都在 `view.rs`**，畫面、圖示、滑鼠提示、Mac 選單列都從同一個 `PanelView` 來；讀取失敗的說明在 `tool.rs`。
- `crates/host`（`quota-host`）：檔案與外部程式，不依賴 Tauri。`Store`（`state.rs`）是唯一的狀態，寫在 `state.json`。
- `src-tauri`：系統匣、視窗、通知、自動啟動，以及給畫面呼叫的指令（`commands.rs`）。
- `ui/`：沒有框架的 TypeScript，只負責呈現。`main.ts` 開頭的型別要和 `view.rs`、`tool.rs`、`commands.rs` 保持一致。

### 兩種資料來源

- **Claude 是被動接收**：Claude Code 每次回應會執行 status line，`bridge/bridge.sh`（或 `.ps1`）把 JSON 寫到 `inbox/claude.json`，再執行使用者原本的 status line。`worker.rs` 每 2 秒由 `Store::tick` 取走（`inbox.rs` 先改名再讀，避免刪到剛寫入的新資料）。
- **Codex 與 AGY 是主動查詢**：各有一個執行緒，由 `poll.rs` 決定時機，`query.rs` 執行 `codex app-server` 或 `agy usage --json`。兩者只查額度，不呼叫模型。格式不符就回報錯誤，不猜數字。

一個工具（`Tool`）可以有多組額度（`Pool`），AGY 有兩組。`Reading.resets_at == 0` 代表沒有重置時間，不是 1970 年。

### 不能弄壞的事

- **使用者原本的 status line**（`connect.rs`）：連接前先備份 `settings.json` 並記下原本的設定；寫入後讀回確認，失敗就還原；還原也失敗時要保留橋接資料夾，因為設定可能已經指向它。`original-status-line.json` 內容是 `null` 代表原本就沒有，檔案不存在則是記錄遺失，兩者不同。
- **寫進別人設定的內容**（`connect.rs`）：備份可能含有 API key，新建的檔案在 WSL 與 Mac 上要是 `600`；家目錄名稱放進 `statusLine.command` 一定要經過 `Bridge::command` 選擇引號。
- **連接成功的定義**：工具要在所選的位置（`Place::Host` 或 `Place::Wsl`）真的能執行。只有設定檔不算。
- **不叫醒 WSL**：定時查詢（`Why::Schedule`）遇到沒在執行的發行版要跳過，使用者打開視窗（`Why::Asked`）才查。
- **不能無限等待**：呼叫 `wsl.exe` 要經過 `process::output` 或 `query::Session`，兩者都有時間上限。
- **登入 shell 只用來取得環境變數**（`query::shell`）：使用者的啟動檔可能會讀 stdin、印出文字或關掉檔案編號，所以工具不在登入 shell 裡直接執行。讀回來的內容可能來自外部，只能當成資料，不能用 `eval`。
- **需要登入時停止查詢**：`ReadError::SignedOut` 會讓輪詢暫停，避免 AGY 一直打開瀏覽器。

### 視窗

高度由畫面決定：`main.ts` 的 `fit()` 量內容高度，交給 `popover.rs` 設定大小與位置。連接畫面會設定 `pinned`，失去焦點時不收起。

## 在開發時執行程式

- `AI_QUOTA_MONITOR_DATA` 可以換掉本程式的資料夾，但**不會隔離 `~/.claude/settings.json`**。按下「連接 Claude」就會改到真正的設定。
- 第一次連接成功會啟用開機自動啟動。測試時先在資料夾放 `{"links":{},"connected_before":true}` 的 `state.json` 就不會。
- 同一個 `identifier` 只能執行一份。要和安裝版同時執行，用 `TAURI_CONFIG` 環境變數換掉 `identifier`。

## 發布

- 推送分支只跑測試。推送 `v*` 或 `build-*` 標籤才會打包 Windows（NSIS）與 Mac（arm64、x64 的 DMG），檔案在該次執行的 Artifacts。`v*` 還會建立 GitHub Release，README 的下載連結永遠指向最新的 Release，所以 Release 的檔名不能改。私人 repository 的 macOS 分鐘數以 10 倍計算，不要隨意打標籤。
- 版本號要同時改：`package.json`、`package-lock.json`（兩處）、`src-tauri/tauri.conf.json`、三個 `Cargo.toml`，再讓 cargo 更新 `Cargo.lock`。
- Mac 版沒有實機測試過，AGY 沒有用真實帳號執行過。
