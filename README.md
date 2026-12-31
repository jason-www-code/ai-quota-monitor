# AI 額度監控

常駐在工作列的小視窗，顯示 Claude Pro 每 5 小時與每週的額度用了多少、何時重置，以及照目前速度會不會提早用完。

- **Windows**：圖示在右下角的系統匣。
- **Mac**：圖示在上方的選單列。**Mac 版未實機測試**，只確認過自動測試與打包成功。

第一版只支援 Claude，Codex 與 Gemini（AGY）之後才會加入。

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

1. 打開程式，選擇 Claude Code 裝在哪裡，按「連接」。
2. 在 Claude Code 送出一則訊息，幾秒內就會出現數字。
3. Windows 可能把圖示收在「^」裡。想一直看到它，把圖示從「^」拖到工作列上。

## 怎麼看

- 圖示的左條是 5 小時，右條是每週，越高代表用得越多。空心代表沒有可用的最新數字。
- 小視窗裡，橫條是已用的比例，黑色直線是這一輪的時間過了多久。橫條超過直線，代表用得比時間快。
- 左鍵開關小視窗，右鍵有「開啟」與「結束」。點視窗外面或按 Esc 會收起視窗。

## 數字從哪裡來

Claude Code 會把額度交給它的 status line。連接時，本程式在 Claude Code 的設定加上一個小腳本，把這份資料寫到本程式的資料夾；如果你原本就有 status line，腳本會照常執行它。

- 只有 Claude Code 有回應時，數字才會更新。只用網頁版 claude.ai 時不會更新，超過 30 分鐘就會標示為過時。
- 專案如果有自己的 `statusLine` 設定，在那個專案裡就收不到資料。
- 不需要登入，不讀取帳號憑證，程式也不會把資料傳到網路上。電腦裡只保存額度的百分比、時間與對話代號。

## 取消連接與移除

在設定取消勾選「Claude」，會還原你原本的 status line。**移除程式之前請先取消連接**，否則 Claude Code 的設定裡會留下那個腳本。

每次修改前，原本的設定都會備份在 `~/.claude/settings.json.backup-日期時間`。

## 開發

```
crates/core    解析、合併、狀態判斷、文字、圖示（純函式）
crates/host    收件檔、保存狀態、連接 Claude Code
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

推送 `v*` 或 `build-*` 標籤時，GitHub Actions 會打包安裝檔。設計規格在 `docs/superpowers/specs/`。
