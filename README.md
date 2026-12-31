# AI 額度監控

常駐在工作列的小視窗，顯示 Claude Pro、Codex 與 Gemini（AGY）每 5 小時與每週的額度剩下多少、何時重置，以及照目前速度會不會提早用完。只顯示連接成功的工具。

- **Windows**：圖示在右下角的系統匣。
- **Mac**：圖示在上方的選單列。**Mac 版未實機測試**，只確認過自動測試與打包成功。

## 安裝

安裝檔在 GitHub 的 **Actions** 分頁：打開最近一次有 `build` 的執行紀錄，從頁面下方的 Artifacts 下載。

| 系統 | 檔案 |
|---|---|
| Windows | `…-setup.exe` |
| Mac（Apple Silicon） | `…_aarch64.dmg` |
| Mac（Intel） | `…_x64.dmg` |

安裝檔沒有簽章，所以第一次開啟時系統會警告：

- **Windows**：在「Windows 已保護您的電腦」畫面按「其他資訊」，再按「仍要執行」。
- **Mac**：先開啟一次，再到「系統設定 → 隱私權與安全性」按「強制打開」。

## 第一次使用

1. 打開程式，勾選要連接的工具，選擇它們裝在哪裡，按「連接」。
2. 程式會逐一驗證：那個位置要真的能執行該工具才算成功。找不到、但在另一邊（Windows 或 WSL）有裝時，會告訴你該選哪一個。全部成功就直接顯示數字；有驗證沒過的，會顯示「連接失敗」和原因。
3. 有失敗時，修正後按「再試一次」，或按「完成」先用已經連接的。小視窗只會顯示連接成功的工具；一個都沒有時，只會看到「沒有已連接的工具」。
4. Claude 要在 Claude Code 送出一則訊息後才會出現數字，其他工具馬上就有。
5. Windows 可能把圖示收在「^」裡。想一直看到它，把圖示從「^」拖到工作列上。

之後要增減工具，在右上角的設定裡勾選或取消。全部取消後，會直接回到連接畫面。工具如果是在本程式執行期間才裝在 Windows 上，要先結束本程式再重新打開，才找得到它。

## 怎麼看

- 數字和長條都是**剩下**的比例。剩超過 50% 是綠色，20–50% 是橘色，不到 20% 是紅色，灰色代表數字已經過時。
- 圖示的左條是 5 小時，右條是每週，顯示第一個已連接的工具（順序是 Claude、Codex、Gemini）。空心代表沒有可用的最新數字。
- 左鍵開關小視窗，右鍵有「開啟」與「結束」。點視窗外面或按 Esc 會收起視窗。

## 數字從哪裡來

| 工具 | 來源 | 更新時機 |
|---|---|---|
| Claude | Claude Code 交給 status line 的資料 | Claude Code 每次回應 |
| Codex | `codex app-server` 的 `account/rateLimits/read` | 每 5 分鐘，以及打開小視窗時 |
| Gemini（AGY） | `agy usage --json` | 每 5 分鐘，以及打開小視窗時 |

- **Claude**：連接時，本程式在 Claude Code 的設定加上一個小腳本，把這份資料寫到本程式的資料夾；如果你原本就有 status line，腳本會照常執行它。只用網頁版 claude.ai 時不會更新，超過 30 分鐘就會標示為過時。專案如果有自己的 `statusLine` 設定，在那個專案裡就收不到資料。
- **Codex 與 Gemini**：要先安裝並登入各自的命令列工具。查詢額度不會呼叫模型，也不會更動它們的設定。需要重新登入時會停止自動查詢；登入後，在設定裡取消勾選那個工具，再重新勾選並連接。
- 工具裝在 WSL、而 WSL 沒有在執行時，不會為了定時查詢把它叫醒；打開小視窗時才會查詢，這時會啟動 WSL。
- AGY 沒有公開說明輸出格式，本程式依實際輸出解析。格式改變時會顯示錯誤，不會顯示猜測的數字。
- 本程式不讀取帳號憑證，自己也不連線到網路；Codex 與 Gemini 的命令列工具會向各自的伺服器查詢。電腦裡只長期保存額度的百分比、時間、方案名稱與對話代號。
- Claude Code 交給 status line 的完整資料（包含專案路徑）會暫時放在本程式資料夾的 `inbox/claude.json`，讀取後立刻刪除。本程式沒有在執行時，最後一份會留到下次打開；資料不會離開這台電腦。

## 取消連接與移除

在設定取消勾選「Claude」，會還原你原本的 status line。如果它所在的 WSL 已經刪掉，可以選擇「只從本程式移除 Claude」。**移除程式之前請先取消連接 Claude**，否則 Claude Code 的設定裡會留下那個腳本。

每次修改前，原本的設定都會備份在 `~/.claude/settings.json.backup-日期時間`。

## 開發

```
crates/core    解析、合併、狀態判斷、文字、圖示（純函式）
crates/host    收件檔、保存狀態、連接 Claude Code、查詢 Codex 與 AGY
src-tauri      系統匣、小視窗、通知、自動啟動
ui             畫面
bridge         status line 腳本
```

```sh
cargo test -p quota-core -p quota-host   # 核心測試
sh tests/bridge.test.sh                  # 橋接腳本（WSL、Mac）
npm ci && npm run tauri dev              # 執行（需要 Windows 或 Mac）
```

在 Windows 上另外有兩組測試：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\bridge.test.ps1
cargo test -p quota-host -- --ignored    # 會呼叫真正的 WSL，只使用暫存資料夾
```

- 需要真正 Codex CLI 的測試平常會略過，要用的環境變數寫在 `crates/host/src/query.rs`。
- 設定環境變數 `AI_QUOTA_MONITOR_DATA` 可以改用別的資料夾，不影響平常使用的資料。

推送 `v*` 或 `build-*` 標籤時，GitHub Actions 會打包安裝檔。設計規格在 `docs/superpowers/specs/`。
