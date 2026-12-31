# AI 額度監控

**在工作列隨時看到 Claude、Codex、Gemini 還剩多少額度。**

常駐在 Windows 工作列或 Mac 選單列的小視窗，點一下圖示，就知道每 5 小時與每週的額度剩多少、什麼時候重置、照目前的速度會不會提早用完。

## 作品畫面

除了「只連接 Claude」與「選擇要連接的工具」是實際使用時的截圖，其他畫面的額度數字都是示範用的假資料。

### 系統畫面

在 Windows 上執行的樣子。點工作列右下角的圖示，小視窗就會在旁邊打開；再點一次圖示，或點其他地方，就會收起。

<img src="docs/superpowers/images/system.png" width="545" alt="Windows 桌面右下角：工作列上方打開的小視窗，顯示 Claude 每 5 小時剩 62%、每週剩 59%">

不打開視窗，看圖示也知道剩多少。左條是每 5 小時，右條是每週。Windows 預設會把圖示收在「^」裡，可以拖到工作列上：

| 圖示 | 意思 |
|:---:|---|
| <img src="docs/superpowers/images/icon-green.png" width="40" alt="兩條都是綠色的圖示"> | 兩種額度都還剩一半以上 |
| <img src="docs/superpowers/images/icon-orange.png" width="40" alt="左條橘色、右條綠色的圖示"> | 5 小時的額度剩不到一半 |
| <img src="docs/superpowers/images/icon-red.png" width="40" alt="左條紅色、右條綠色的圖示"> | 5 小時的額度剩不到 20% |
| <img src="docs/superpowers/images/icon-hollow.png" width="40" alt="兩條都只有外框的圖示"> | 還沒有數字，或數字已經過時 |

### 工具畫面

**主畫面**：只顯示已經連接的工具。

<table>
  <tr><th>只連接 Claude</th><th>三個工具都連接</th></tr>
  <tr>
    <td valign="top"><img src="docs/superpowers/images/ui.png" width="320" alt="主畫面：只有 Claude，每 5 小時剩 63%，每週剩 92%，並顯示重置時間"></td>
    <td valign="top"><img src="docs/superpowers/images/three-tools.png" width="320" alt="主畫面：Claude、Codex、Gemini 三個工具的額度，Claude 每 5 小時剩 16%，提醒約 23:08 就會用完"></td>
  </tr>
</table>

**連接與設定**：連接時逐一驗證，沒過的會說明原因。

<table>
  <tr><th>選擇要連接的工具</th><th>驗證結果</th><th>設定</th></tr>
  <tr>
    <td valign="top"><img src="docs/superpowers/images/connect.png" width="250" alt="連接畫面：勾選 Claude、Codex、Gemini，並選擇裝在 Windows 或 WSL"></td>
    <td valign="top"><img src="docs/superpowers/images/connect-result.png" width="250" alt="驗證結果：Claude 已連接，Codex 與 Gemini 連接失敗，並說明找不到工具"></td>
    <td valign="top"><img src="docs/superpowers/images/settings.png" width="250" alt="設定畫面：開機時自動啟動、兩種通知、監控的工具"></td>
  </tr>
</table>

### 運作概念

```mermaid
flowchart TB
  subgraph source["① 資料從哪裡來"]
    claude["Claude Code<br/>每次回應後交出額度"]
    codex["Codex CLI<br/>codex app-server"]
    agy["Antigravity CLI<br/>agy usage --json"]
  end
  subgraph process["② 本機處理"]
    bridge["橋接腳本<br/>存成檔案，每 2 秒檢查一次"]
    query["主動查詢<br/>每 5 分鐘，以及打開視窗時"]
    merge["整理成同一種格式<br/>剩下多少、什麼時候重置"]
    judge["判斷顏色<br/>推算會不會提早用完"]
  end
  subgraph show["③ 顯示在哪裡"]
    direction TB
    window["小視窗"]
    icon["工作列或選單列圖示"]
    notice["系統通知"]
  end
  claude -->|status line| bridge
  codex -->|額度| query
  agy -->|額度| query
  bridge --> merge
  query --> merge
  merge --> judge
  judge --> show
```

- **Claude 是被動接收**：Claude Code 每次回應後，會把額度交給 status line，本程式從那裡取得。
- **Codex 與 Gemini 是主動查詢**：本程式定時執行它們的命令列工具，只查額度，不呼叫模型。
- **本程式不直接連線到網路**，整理與判斷都在你的電腦上完成。詳細說明在[資料與權限](#資料與權限)。

## 解決什麼問題

**適合誰**：用訂閱方案使用 Claude Code、Codex CLI 或 Antigravity CLI（Gemini），常常不確定還能用多久的人。

沒有這個工具時：

- 要看額度，得在每個工具裡各自輸入指令，看完就消失，下次又要再查。
- 每家都同時有「5 小時」和「每週」兩種上限，重置時間各不相同，很難記。
- 常常是做到一半被擋下來，才發現額度用完了。

## 功能特色

| 功能 | 比原本的做法好在哪裡 |
|---|---|
| 三家的額度放在同一個視窗 | 不用分別打開三個工具查詢 |
| 圖示直接顯示剩下多少 | 不打開視窗也看得到：左條是 5 小時，右條是每週，越高代表剩越多 |
| 預估會不會提早用完 | 工具本身只給百分比與重置時間，這裡會依目前速度推算，例如「約 14:57 就會用完」 |
| 快用完、恢復時通知 | 不必一直盯著看，兩種通知可以分別關掉 |
| 支援裝在 WSL 裡的工具 | Windows 圖示可以直接顯示 WSL 裡的額度 |
| 保留你原本的 status line | 取消連接後會還原 |
| 查詢不消耗額度 | 只查帳號的額度，不會呼叫模型 |

數字與長條都是**剩下**的比例：超過 50% 綠色，20–50% 橘色，不到 20% 紅色，灰色代表數字已經過時。

## 使用方式

### 需求

- **作業系統**：Windows 10 或 11（64 位元），或 macOS（Apple Silicon 或 Intel）。
- **至少安裝並登入其中一個工具**，在 Windows 上可以裝在 Windows 或 WSL：

| 工具 | 條件 |
|---|---|
| Claude Code | 用 Claude 訂閱方案登入。方案名稱目前固定顯示 Pro |
| Codex CLI | 用 ChatGPT 帳號登入，不支援 API key |
| Antigravity CLI | 能執行 `agy usage --json` 的版本，並用 Google 帳號登入。依官方文件，用 Gemini API key 登入時不能查詢額度 |

**測試範圍**：

- **Windows＋WSL 的 Claude Code**：實際使用過。
- **Codex**：用真的 Codex CLI 測過連線與「沒登入」，還沒用已登入的帳號測過。
- **Gemini（AGY）**：只用公開的輸出範例測過，沒有真的執行過。
- **Mac 版**：只通過自動測試與打包，沒有在真的 Mac 上執行過。

### 安裝

點連結下載最新版，下載完成後打開檔案，照畫面安裝：

| 系統 | 下載 |
|---|---|
| Windows | [**下載安裝檔（.exe）**](https://github.com/jason-www-code/ai-quota-monitor/releases/latest/download/AI-Quota-Monitor-Windows.exe) |
| Mac（Apple Silicon，M 系列晶片） | [**下載安裝檔（.dmg）**](https://github.com/jason-www-code/ai-quota-monitor/releases/latest/download/AI-Quota-Monitor-Mac-Apple-Silicon.dmg) |
| Mac（Intel） | [**下載安裝檔（.dmg）**](https://github.com/jason-www-code/ai-quota-monitor/releases/latest/download/AI-Quota-Monitor-Mac-Intel.dmg) |

Mac 打開檔案後，把程式拖到「應用程式」資料夾。所有版本都在 [Releases](https://github.com/jason-www-code/ai-quota-monitor/releases)。

安裝檔沒有簽章，第一次開啟時系統會警告：

- **Windows**：按「其他資訊」，再按「仍要執行」。
- **Mac**：先開啟一次，再到「系統設定 → 隱私權與安全性」按「強制打開」。

也可以自己從原始碼打包，需要 Node.js 24、Rust，以及 Visual Studio C++ Build Tools（Windows）或 Xcode Command Line Tools（Mac）：

```sh
npm ci
npm run tauri build    # 安裝檔在 target/release/bundle/
```

### 第一次使用

1. 打開程式，勾選要連接的工具，選擇它們裝在 Windows 還是 WSL（Mac 沒有這個選項），按「連接」。
2. 程式會逐一驗證。沒過的會顯示「連接失敗」與原因；如果工具其實裝在另一邊，會告訴你該選哪一個。修正後按「再試一次」，或按「完成」先用已經連接的。
3. **Claude 要在 Claude Code 送出一則訊息後才會出現數字**，其他工具馬上就有。
4. Windows 可能把圖示收在「^」裡，把它拖到工作列上就能一直看到。

左鍵點圖示可以開關小視窗，右鍵有「開啟」與「結束」。

### 數字多久更新一次

- **Claude**：Claude Code 每次回應後幾秒內。只用網頁版 claude.ai 時不會更新；超過 30 分鐘沒有新資料會變成灰色。專案如果有自己的 `statusLine` 設定，在那個專案裡收不到資料。
- **Codex、Gemini**：每 5 分鐘一次，打開小視窗時也會更新。連續失敗時間隔會拉長，最長 1 小時。工具在 WSL 而 WSL 沒有在執行時，不會為了定時更新把它叫醒。

### 取消連接與移除

在右上角的設定取消勾選工具就會取消連接。**移除程式之前，請先取消連接 Claude**，否則 Claude Code 的設定裡會留下本程式的腳本。如果 Claude 所在的 WSL 已經刪掉，可以選「只從本程式移除 Claude」。

- **Codex 或 Gemini 要重新登入時**：登入後在設定取消勾選，再重新勾選並連接。
- **工具是在本程式執行期間才裝到 Windows 的**：先結束本程式再重新打開，才找得到它。

## 技術選型

| 項目 | 選擇 | 為什麼 |
|---|---|---|
| 桌面框架 | Tauri v2 | 同一份程式碼支援 Windows 與 Mac。使用系統內建的瀏覽器元件，不像 Electron 要包進整個瀏覽器，安裝檔約 2 MB，適合一直開著的小工具 |
| 核心 | Rust | Tauri 的語言。判斷邏輯和系統操作分開，大部分測試不用打開視窗就能跑 |
| 畫面 | TypeScript＋Vite，沒有用前端框架 | 只有三個畫面，不需要框架 |
| 接收 Claude 額度 | POSIX sh 與 PowerShell 腳本 | Claude Code 的 status line 本來就是執行指令，不必多裝東西 |
| 測試與打包 | GitHub Actions | 沒有 Mac 也能在三個系統上測試，並打包 Mac 版 |

```
crates/core    解析、狀態判斷、文字、圖示（純函式）
crates/host    檔案、執行外部工具、保存狀態
src-tauri      系統匣、小視窗、通知、自動啟動
ui             畫面
bridge         status line 腳本
```

```sh
cargo test -p quota-core -p quota-host   # 核心測試
sh tests/bridge.test.sh                  # 腳本測試（Linux、WSL、Mac）
npm run tauri dev                        # 開發時執行（Windows 或 Mac）
```

更多開發說明在 [`CLAUDE.md`](CLAUDE.md)，設計規格在 [`docs/superpowers/specs/`](docs/superpowers/specs/)。

## 開發過程

**使用的 AI Agent**：[Claude Code](https://claude.com/claude-code)（模型是 Claude Opus），搭配 superpowers 外掛的工作流程。程式碼由 AI 撰寫；要做什麼、選哪個方案、實際操作與驗收由人負責。

### 步驟

1. **先設計，不寫程式**：請 AI 整理三家官方的額度計算方式，畫出畫面設計稿，看過再討論。
2. **做決定**：AI 提出幾種做法與優缺點，由人選擇，再寫成規格與計畫。
3. **先寫測試再寫程式**：每個功能先有會失敗的測試，再讓它通過。
4. **請另一個 AI 審查**：讓沒有參與開發的 AI 從頭檢查全部程式碼。
5. **實際使用，用截圖回報**：把看到的問題截圖給 AI，請它先重現再修。

### 遇到的問題與解法

| 問題 | 怎麼解決 |
|---|---|
| 沒有找到讓外部程式查詢 Claude 額度的官方方法 | 改成接收 Claude Code 交給 status line 的資料，並保留使用者原本的 status line |
| 沒有 Mac 可以測試 | 用 GitHub Actions 的 Mac 執行測試與打包，並在文件寫明沒有實機測過 |
| AGY 沒有公開說明輸出格式 | 請 AI 比對多個公開專案貼出的實際輸出。格式不符就顯示錯誤，不猜數字 |
| 一般測試全過，在真的 WSL 卻失敗 | 用真的 WSL 測試才發現，使用者的 shell 啟動檔會干擾工具執行。改成只向 shell 取得環境變數 |
| 顯示「連接成功」卻沒有數字 | 使用者截圖回報。AI 用假的使用者資料夾重現，發現只檢查了設定檔，改成要真的能執行工具才算成功 |
| 審查 AI 找到 14 個問題 | 例如定時查詢會一直叫醒 WSL、連續寫檔失敗可能弄丟原本的設定。全部修正，能自動測試的都補了測試 |

### 給想自己做的人

- 先要設計稿和規格，確認方向再開始寫，改起來便宜很多。
- 回報問題時附上截圖和操作步驟，並請 AI 先找出原因再修。
- 問清楚哪些測過、哪些沒有。測試通過不代表在你的電腦上能用。

## 資料與權限

**摘要**：本程式不讀取帳號密碼或登入憑證，本身不連線到網路，也沒有蒐集使用紀錄的功能。它會修改 Claude Code 的設定，並執行你已經安裝的命令列工具。

### 登入資訊

**無**。本程式不會要求登入，也不讀取 Claude、Codex、Antigravity 的憑證檔。Codex CLI 與 Antigravity CLI 被執行時，會使用它們自己保存的登入狀態。

### 會連到哪些網址、送出什麼

| 誰 | 連到哪裡 | 送出什麼 |
|---|---|---|
| 本程式 | 無 | 無 |
| Codex CLI（連接 Codex 後，由本程式執行） | OpenAI：`https://chatgpt.com/backend-api/`（查詢額度）、`https://auth.openai.com/oauth/token`（更新登入狀態） | Codex CLI 用你的登入狀態查詢額度。本程式只交給它自己的名稱與版本號 |
| Antigravity CLI（連接 Gemini 後，由本程式執行） | Google 的伺服器。沒有找到官方公開的網址清單，所以無法列出 | 本程式只執行查詢額度的指令，沒有交給它其他資料。它實際送出什麼還沒有確認過，因為沒有用真的 Antigravity CLI 測試 |
| Windows 安裝檔 | Microsoft：`https://go.microsoft.com/fwlink/p/?LinkId=2124703`，**只在電腦沒有 WebView2 時** | 下載 WebView2 安裝程式 |

Codex 的網址是它原始碼裡的預設值，你改過 Codex 的設定就會不同。這兩個工具如果還有其他連線（例如檢查更新），由它們自己決定。登入 token 由各工具自己保管與送出，本程式不會讀取或轉送。

小視窗用系統的瀏覽器元件（Windows 是 WebView2，Mac 是 WebKit）顯示，內容全部來自本機，並禁止載入外部網站。元件本身的更新與診斷由 Microsoft 或 Apple 管理，不在本程式的控制範圍。

### 會讀寫哪些檔案

`~` 是 Claude Code 所在位置的家目錄；裝在 WSL 時是 WSL 裡的家目錄。

| 位置 | 用途 |
|---|---|
| `~/.claude/settings.json` | **讀取並修改**。只有你按下「連接」時，才把 `statusLine` 這一項換成本程式的腳本，其他設定不變；取消連接時還原 |
| `~/.claude/settings.json.backup-日期時間` | 每次修改前的**完整備份**，不會自動刪除。如果你在設定檔裡寫了 API key 之類的內容，備份裡也會有。在 WSL 與 Mac 上，備份只有你自己的帳號能讀；0.2.2 與更早的版本沒有這個限制，舊的備份請自行刪除，或執行 `chmod 600 ~/.claude/settings.json.backup-*` |
| `~/.claude/ai-quota-monitor/` | 橋接腳本，以及你原本 status line 指令的副本。如果指令裡直接寫了 token，副本裡也會有。取消連接時刪除 |
| Windows：`%LOCALAPPDATA%\ai-quota-monitor\`<br>Mac：`~/Library/Application Support/ai-quota-monitor/` | 本程式的資料，內容見下方 |
| Windows：`%LOCALAPPDATA%\dev.aiquotamonitor.tray\`<br>Mac：由系統決定 | 系統瀏覽器元件（WebView2 或 WebKit）自己的暫存資料 |
| Mac：`/tmp/dev_aiquotamonitor_tray_si.sock` | 避免重複開啟程式，結束時刪除 |

本程式的資料夾裡有：

- `state.json`：額度百分比、重置時間、讀取時間、方案名稱、對話代號、工具裝在哪裡、通知設定。
- `inbox/claude.json`：Claude Code 交給 status line 的完整資料，**包含專案路徑、對話紀錄檔的路徑、對話名稱、模型與費用等**，但沒有對話內容。本程式執行時幾秒內就會讀取並刪除，只留下額度與對話代號；沒有在執行時，最後一份會留到下次打開。

這些資料都只留在你的電腦。移除程式後，本程式的資料夾、設定備份與瀏覽器元件的暫存資料可能會留下，可以自行刪除。

### 會執行哪些程式

- `claude --version`：連接時確認 Claude Code 真的能執行。
- `codex app-server`、`agy usage --json`：查詢額度。
- `wsl.exe`：工具裝在 WSL 時使用，也用來列出 WSL 發行版。
- 你的登入 shell（WSL 與 Mac）：取得環境變數，才找得到工具。這會執行 `.bashrc` 之類的啟動檔；取得的環境變數只交給上面的工具，不會保存。
- 你原本的 status line 指令：由橋接腳本照常執行。

除了你原本的 status line，執行的指令都是固定的。WSL 發行版名稱與檔案路徑用獨立的參數傳遞，環境變數只當成資料，都不會當成指令執行。本程式不會叫 AI 執行工作，也沒有使用 `--dangerously-skip-permissions` 這類跳過權限確認的參數。

Claude Code 裝在 Windows 時，橋接腳本是用 `powershell -ExecutionPolicy Bypass` 執行的。這只對本程式自己的腳本有效，不會改變系統的 PowerShell 設定。

### 系統權限

- **不需要系統管理員權限**，只安裝給目前的使用者。
- **開機自動啟動**：第一次連接成功時會自動開啟，可以在設定關掉。Windows 寫在目前使用者的登錄檔 `Run`，Mac 寫在 `~/Library/LaunchAgents`。
- **通知**：額度快用完或恢復時發出，可以在設定關掉。
- **Windows 登錄檔**：讀取工作列的深淺色與通知是否開啟。
- 不使用相機、麥克風、位置、剪貼簿或螢幕錄製。
