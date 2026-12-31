//! 把橋接腳本裝進 Claude Code，以及還原。

use quota_core::claude_settings::{self, PatchError};
use quota_core::tool::{ReadError, Tool};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io, io::Write};

/// 路徑都相對於 Claude Code 所在位置的家目錄。
const SETTINGS: &str = ".claude/settings.json";
const DIR: &str = ".claude/ai-quota-monitor";
const ORIGINAL: &str = "original-status-line.json";

/// Claude Code 裝在哪裡。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Place {
    /// 這台電腦（Windows 或 Mac）。
    Host,
    Wsl {
        distro: String,
    },
}

impl Place {
    /// 顯示給人看的名稱。Mac 只有一個位置，不必說明，所以是 `None`。
    pub fn name(&self) -> Option<String> {
        match self {
            Place::Host => cfg!(windows).then(|| "Windows".into()),
            Place::Wsl { distro } => Some(format!("WSL（{distro}）")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    NotInstalled,
    InvalidSettings,
    InboxNotWritable,
    /// 家目錄的名稱有特殊符號，寫進指令會被當成指令的一部分。
    UnsafeHome,
    Failed(String),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ConnectError::NotInstalled => {
                return f.write_str(&ReadError::NotInstalled.message(Tool::Claude))
            }
            ConnectError::InvalidSettings => {
                "Claude Code 的設定檔（~/.claude/settings.json）格式有誤，請先修正。設定沒有任何改變。"
            }
            ConnectError::InboxNotWritable => {
                "WSL 無法寫入 Windows 的資料夾，請確認 WSL 裡可以使用 /mnt/c。設定沒有任何改變。"
            }
            ConnectError::UnsafeHome => {
                "你的使用者資料夾名稱有特殊符號，無法安全地寫進 Claude Code 的設定。設定沒有任何改變。"
            }
            ConnectError::Failed(why) => why,
        })
    }
}

impl std::error::Error for ConnectError {}

impl From<io::Error> for ConnectError {
    fn from(e: io::Error) -> Self {
        ConnectError::Failed(format!("無法存取 Claude Code 的設定：{e}"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disconnected {
    Restored,
    /// status line 在連接後被別人改過，所以沒有動它。
    ChangedByOthers,
    /// 已經移除本程式的 status line，但找不到原本是什麼的記錄。
    NoRecord,
}

/// Claude Code 那一端的檔案。Windows 程式要經由 `wsl.exe` 才能正確讀寫 WSL 裡的檔案。
pub trait Files {
    fn read(&self, path: &str) -> io::Result<Option<String>>;
    fn write(&self, path: &str, text: &str) -> io::Result<()>;
    /// 刪除檔案，資料夾空了就一起刪除。檔案原本就不存在也算成功。
    fn remove(&self, path: &str) -> io::Result<()>;
}

#[derive(Debug, Clone)]
enum Bridge {
    Sh,
    PowerShell { home: String },
}

impl Bridge {
    fn file(&self) -> &'static str {
        match self {
            Bridge::Sh => "bridge.sh",
            Bridge::PowerShell { .. } => "bridge.ps1",
        }
    }

    fn script(&self) -> &'static str {
        match self {
            Bridge::Sh => include_str!("../../../bridge/bridge.sh"),
            Bridge::PowerShell { .. } => include_str!("../../../bridge/bridge.ps1"),
        }
    }

    /// 寫進 `statusLine.command` 的指令。
    fn command(&self) -> Result<String, ConnectError> {
        let home = match self {
            Bridge::Sh => return Ok(format!("sh \"$HOME/{DIR}/bridge.sh\"")),
            // Claude Code 可能用 Git Bash 或 PowerShell 執行，斜線在兩邊都不會被當成跳脫字元。
            Bridge::PowerShell { home } => home.replace('\\', "/"),
        };
        // 選一種在兩邊都會照原樣處理資料夾名稱的引號。PowerShell 把彎引號也當成引號。
        let quote = if !home.contains(['$', '`', '"', '“', '”', '„']) {
            '"'
        } else if !home.contains(['\'', '‘', '’', '‚', '‛']) {
            '\''
        } else {
            return Err(ConnectError::UnsafeHome);
        };
        Ok(format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -File {quote}{home}/{DIR}/bridge.ps1{quote}"
        ))
    }
}

/// 讓 Claude Code 把用量寫到 `inbox`。`stamp` 是備份檔名用的時間。
pub fn connect(place: &Place, inbox: &Path, stamp: &str) -> Result<(), ConnectError> {
    let installed = || crate::query::has_claude(place);
    match place {
        Place::Host => {
            let (files, bridge) = host()?;
            let inbox = || Ok(inbox.to_string_lossy().into_owned());
            connect_to(&files, installed, bridge, inbox, stamp)
        }
        #[cfg(windows)]
        Place::Wsl { distro } => {
            let files = WslFiles {
                distro: distro.clone(),
                home: None,
            };
            let inbox = || files.inbox_path(inbox);
            connect_to(&files, installed, Bridge::Sh, inbox, stamp)
        }
        #[cfg(not(windows))]
        Place::Wsl { .. } => Err(no_wsl()),
    }
}

pub fn disconnect(place: &Place, stamp: &str) -> Result<Disconnected, ConnectError> {
    match place {
        Place::Host => {
            let (files, bridge) = host()?;
            uninstall(&files, bridge, stamp)
        }
        #[cfg(windows)]
        Place::Wsl { distro } => uninstall(
            &WslFiles {
                distro: distro.clone(),
                home: None,
            },
            Bridge::Sh,
            stamp,
        ),
        #[cfg(not(windows))]
        Place::Wsl { .. } => Err(no_wsl()),
    }
}

#[cfg(not(windows))]
fn no_wsl() -> ConnectError {
    ConnectError::Failed("只有 Windows 才有 WSL。".into())
}

fn host() -> Result<(HostFiles, Bridge), ConnectError> {
    let home = std::env::home_dir()
        .ok_or_else(|| ConnectError::Failed("找不到你的使用者資料夾。".into()))?;
    let bridge = if cfg!(windows) {
        Bridge::PowerShell {
            home: home.to_string_lossy().into_owned(),
        }
    } else {
        Bridge::Sh
    };
    Ok((HostFiles { home }, bridge))
}

/// 要能真的執行 Claude Code 才連接。只有設定檔不算：它可能裝在別的地方，連接後永遠不會有數字。
fn connect_to(
    files: &dyn Files,
    installed: impl FnOnce() -> bool,
    bridge: Bridge,
    inbox: impl FnOnce() -> Result<String, ConnectError>,
    stamp: &str,
) -> Result<(), ConnectError> {
    if !installed() {
        return Err(ConnectError::NotInstalled);
    }
    install(files, bridge, &inbox()?, stamp)
}

fn install(
    files: &dyn Files,
    bridge: Bridge,
    inbox: &str,
    stamp: &str,
) -> Result<(), ConnectError> {
    let before = files.read(SETTINGS)?;
    let text = before.as_deref().unwrap_or_default();
    let patched = match claude_settings::connect(text, &bridge.command()?) {
        Ok(patched) => patched,
        // 已經連接過：只更新腳本，不能動到先前記下的原本 status line。
        Err(PatchError::AlreadyConnected) => return Ok(write_script(files, &bridge, inbox)?),
        Err(_) => return Err(ConnectError::InvalidSettings),
    };
    if let Some(before) = &before {
        files.write(&backup_path(stamp), before)?;
    }
    let prepared = write_script(files, &bridge, inbox)
        .and_then(|()| write_original(files, patched.original.as_ref()));
    if let Err(e) = prepared {
        remove_bridge(files, &bridge);
        return Err(e.into());
    }
    replace_settings(files, &patched.text, before.as_deref(), stamp).map_err(|failure| {
        // 沒有恢復成功時，設定可能已經指向橋接腳本；刪掉它會連原本的 status line 一起弄丟。
        if failure.restored {
            remove_bridge(files, &bridge);
        }
        failure.error
    })
}

fn uninstall(files: &dyn Files, bridge: Bridge, stamp: &str) -> Result<Disconnected, ConnectError> {
    let before = files.read(SETTINGS)?;
    let record = files.read(&in_dir(ORIGINAL))?;
    // 記錄的內容是 null，表示原本就沒有 status line。
    let original: Option<Value> = serde_json::from_str(record.as_deref().unwrap_or("null"))
        .map_err(|_| {
            ConnectError::Failed(format!(
                "原本的 status line 記錄已損壞，無法自動還原。請用 ~/{SETTINGS}.backup- 開頭的備份手動還原。"
            ))
        })?;
    let text = before.as_deref().unwrap_or_default();
    // 舊版可能在現在不接受的資料夾連接過，仍然要能用腳本的路徑認出來並還原。
    let command = bridge.command().unwrap_or_else(|_| in_dir(bridge.file()));
    let result = match claude_settings::disconnect(text, &command, original.as_ref()) {
        Ok(after) => {
            files.write(&backup_path(stamp), text)?;
            replace_settings(files, &after, before.as_deref(), stamp).map_err(|f| f.error)?;
            match record {
                Some(_) => Disconnected::Restored,
                None => Disconnected::NoRecord,
            }
        }
        Err(PatchError::ChangedByOthers) => Disconnected::ChangedByOthers,
        Err(_) => return Err(ConnectError::InvalidSettings),
    };
    remove_bridge(files, &bridge);
    Ok(result)
}

fn in_dir(name: &str) -> String {
    format!("{DIR}/{name}")
}

fn backup_path(stamp: &str) -> String {
    format!("{SETTINGS}.backup-{stamp}")
}

fn write_script(files: &dyn Files, bridge: &Bridge, inbox: &str) -> io::Result<()> {
    files.write(&in_dir(bridge.file()), bridge.script())?;
    files.write(&in_dir("inbox-path"), &format!("{inbox}\n"))
}

fn write_original(files: &dyn Files, original: Option<&Value>) -> io::Result<()> {
    // 先清掉以前留下的，避免執行到不相干的指令。
    files.remove(&in_dir("original-command"))?;
    // 原本沒有 status line 也要寫明，取消連接時才分得出是沒有還是記錄不見了。
    let original = original.unwrap_or(&Value::Null);
    files.write(&in_dir(ORIGINAL), &original.to_string())?;
    match original["command"].as_str() {
        Some(command) => files.write(&in_dir("original-command"), command),
        None => Ok(()),
    }
}

struct NotReplaced {
    /// 設定檔確定已經恢復成原本的內容。
    restored: bool,
    error: ConnectError,
}

/// 寫入新設定並讀回來確認。有任何問題就恢復成 `before`。
fn replace_settings(
    files: &dyn Files,
    after: &str,
    before: Option<&str>,
    stamp: &str,
) -> Result<(), NotReplaced> {
    let why = match files
        .write(SETTINGS, after)
        .and_then(|()| files.read(SETTINGS))
    {
        Ok(Some(written)) if written == after => return Ok(()),
        Ok(_) => "寫入後的內容不一致".into(),
        Err(e) => e.to_string(),
    };
    let restored = match before {
        Some(before) => files.write(SETTINGS, before),
        None => files.remove(SETTINGS),
    };
    let restored = restored.is_ok();
    Err(NotReplaced {
        restored,
        error: ConnectError::Failed(if restored {
            format!("無法寫入 Claude Code 的設定（{why}），已恢復成原本的內容。")
        } else {
            format!(
                "無法寫入 Claude Code 的設定（{why}），也無法自動恢復。原本的內容備份在 ~/{}。",
                backup_path(stamp)
            )
        }),
    })
}

fn remove_bridge(files: &dyn Files, bridge: &Bridge) {
    for name in ["original-command", ORIGINAL, "inbox-path", bridge.file()] {
        let _ = files.remove(&in_dir(name)); // 留下沒有用到的檔案不影響使用
    }
}

struct HostFiles {
    home: PathBuf,
}

impl Files for HostFiles {
    fn read(&self, path: &str) -> io::Result<Option<String>> {
        match fs::read_to_string(self.home.join(path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map(Some),
        }
    }

    fn write(&self, path: &str, text: &str) -> io::Result<()> {
        let path = self.home.join(path);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // 直接寫入原檔，會保留符號連結與權限。新建的檔案只有自己能讀：備份裡可能有 API key。
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(text.as_bytes())
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        let path = self.home.join(path);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir(dir); // 只有空的資料夾才會成功
        }
        Ok(())
    }
}

/// 可以選擇的 WSL 發行版，第一個是預設的。Mac 與沒有 WSL 的電腦回傳空的清單。
pub fn list_distros() -> Vec<String> {
    distros(&["--list", "--quiet"])
}

/// 現在讀取這個位置，會不會把已經關掉的 WSL 叫醒。
pub fn is_asleep(place: &Place) -> bool {
    match place {
        Place::Host => false,
        Place::Wsl { distro } => !distros(&["--list", "--running", "--quiet"])
            .iter()
            .any(|name| name.eq_ignore_ascii_case(distro)),
    }
}

/// 只是詢問 Windows，不會啟動 WSL。
#[cfg(windows)]
fn distros(args: &[&str]) -> Vec<String> {
    let limit = std::time::Duration::from_secs(10);
    match crate::process::output(wsl().args(args), "", limit) {
        Ok(out) if out.status.success() => parse_distros(&out.stdout),
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
fn distros(_: &[&str]) -> Vec<String> {
    Vec::new()
}

/// `wsl.exe` 平常輸出 UTF-16，較新的版本在設定 `WSL_UTF8` 時輸出 UTF-8。
#[cfg(any(windows, test))]
fn parse_distros(output: &[u8]) -> Vec<String> {
    let text = if output.contains(&0) {
        let units: Vec<u16> = output
            .as_chunks()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(output).into_owned()
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        // Docker 自己用的發行版，不會有 Claude Code。
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .map(String::from)
        .collect()
}

/// `wsl.exe` 只有 Windows 才有，其他系統執行時會得到「找不到」。
pub(crate) fn wsl() -> std::process::Command {
    let mut command = std::process::Command::new("wsl.exe");
    command.env("WSL_UTF8", "1");
    #[cfg(windows)]
    hide_console(&mut command);
    command
}

/// 執行命令列程式時不要跳出黑色視窗。
#[cfg(windows)]
pub(crate) fn hide_console(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(windows)]
struct WslFiles {
    distro: String,
    /// 只有測試會指定，平常使用發行版裡的家目錄。
    home: Option<String>,
}

#[cfg(windows)]
impl WslFiles {
    /// 在發行版裡執行固定的腳本。`args` 是 `$1`、`$2`…，檔案內容走 stdin，都不拼進腳本。
    fn run(&self, script: &str, args: &[&str], stdin: &str) -> io::Result<std::process::Output> {
        /// WSL 卡住時不能一直等。平常不到一秒，剛開機時要好幾秒。
        const LIMIT: std::time::Duration = std::time::Duration::from_secs(40);
        let mut command = wsl();
        command.args(["-d", &self.distro, "--exec"]);
        if let Some(home) = &self.home {
            command.args(["env", &format!("HOME={home}")]);
        }
        command.args(["sh", "-c", script, "sh"]).args(args);
        crate::process::output(&mut command, stdin, LIMIT)
    }

    fn check(out: std::process::Output) -> io::Result<String> {
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        // wsl.exe 自己的錯誤（例如找不到發行版）會寫在 stdout。
        let text = if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        };
        Err(io::Error::other(format!(
            "WSL：{}",
            String::from_utf8_lossy(text).trim()
        )))
    }

    /// 把 Windows 路徑換成 WSL 裡的路徑，並確認真的寫得進去。
    fn inbox_path(&self, inbox: &Path) -> Result<String, ConnectError> {
        const SCRIPT: &str = r#"p=$(wslpath -u "$1") && t=$p.probe.$$ && printf '' > "$t" && rm -f "$t" && printf '%s' "$p" || exit 45"#;
        let out = self.run(SCRIPT, &[&inbox.to_string_lossy().replace('\\', "/")], "")?;
        if out.status.code() == Some(45) {
            return Err(ConnectError::InboxNotWritable);
        }
        Ok(Self::check(out)?)
    }
}

#[cfg(windows)]
impl Files for WslFiles {
    fn read(&self, path: &str) -> io::Result<Option<String>> {
        let out = self.run(
            r#"[ -e "$HOME/$1" ] || exit 44; cat "$HOME/$1""#,
            &[path],
            "",
        )?;
        if out.status.code() == Some(44) {
            return Ok(None);
        }
        Self::check(out).map(Some)
    }

    fn write(&self, path: &str, text: &str) -> io::Result<()> {
        // 先完整收下內容，再寫進原本的檔案；用 cat 覆寫才會保留符號連結與權限。
        // `umask` 讓新建的檔案只有自己能讀，備份裡可能有 API key。
        const SCRIPT: &str = r#"umask 077; f=$HOME/$1; t=$f.new.$$; mkdir -p "${f%/*}" && cat > "$t" && cat "$t" > "$f"; c=$?; rm -f "$t"; exit $c"#;
        Self::check(self.run(SCRIPT, &[path], text)?).map(drop)
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        const SCRIPT: &str = r#"f=$HOME/$1; rm -f "$f" && { rmdir "${f%/*}" 2>/dev/null || :; }"#;
        Self::check(self.run(SCRIPT, &[path], "")?).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    const INBOX: &str = "/mnt/c/Users/王 小明/AppData/Local/ai-quota-monitor/inbox/claude.json";
    const STAMP: &str = "20261231-142000";

    /// 存在記憶體裡的檔案。`fail_write` 指定的檔案只會寫入一半然後失敗一次。
    #[derive(Default)]
    struct Memory {
        files: RefCell<BTreeMap<String, String>>,
        fail_write: Cell<Option<&'static str>>,
        /// 之後的每一次寫入也都失敗。
        keeps_failing: Cell<bool>,
    }

    impl Memory {
        fn with_settings(text: &str) -> Memory {
            let m = Memory::default();
            m.files.borrow_mut().insert(SETTINGS.into(), text.into());
            m
        }
        fn get(&self, path: &str) -> Option<String> {
            self.files.borrow().get(path).cloned()
        }
        fn settings(&self) -> String {
            self.get(SETTINGS).unwrap()
        }
        fn names(&self) -> Vec<String> {
            self.files.borrow().keys().cloned().collect()
        }
    }

    impl Files for Memory {
        fn read(&self, path: &str) -> io::Result<Option<String>> {
            Ok(self.get(path))
        }
        fn write(&self, path: &str, text: &str) -> io::Result<()> {
            if self.fail_write.get() == Some(path) {
                if !self.keeps_failing.get() {
                    self.fail_write.set(None);
                }
                self.files
                    .borrow_mut()
                    .insert(path.into(), text[..text.len() / 2].into());
                return Err(io::Error::other("磁碟已滿"));
            }
            self.files.borrow_mut().insert(path.into(), text.into());
            Ok(())
        }
        fn remove(&self, path: &str) -> io::Result<()> {
            self.files.borrow_mut().remove(path);
            Ok(())
        }
    }

    const MINE: &str =
        "{\n  \"model\": \"opus\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \
                        \"command\": \"~/my line.sh\",\n    \"padding\": 1\n  }\n}\n";
    const PLAIN: &str = "{\n  \"model\": \"opus\"\n}\n";

    #[test]
    fn claude_code_must_be_there() {
        // 只有設定檔不算：Claude Code 可能裝在別的地方，連接後永遠不會有數字。
        let used = Memory::with_settings(MINE);
        let missing = connect_to(&used, || false, Bridge::Sh, || Ok(INBOX.into()), STAMP);
        assert_eq!(missing, Err(ConnectError::NotInstalled));
        assert_eq!(used.settings(), MINE);
        assert_eq!(used.names(), [SETTINGS]);

        let found = connect_to(&used, || true, Bridge::Sh, || Ok(INBOX.into()), STAMP);
        assert_eq!(found, Ok(()));
        assert_ne!(used.settings(), MINE);
    }

    #[test]
    fn places_have_names_people_recognise() {
        let wsl = Place::Wsl {
            distro: "Ubuntu".into(),
        };
        assert_eq!(wsl.name().as_deref(), Some("WSL（Ubuntu）"));
        // Mac 只有一個位置，不必說明。
        let host = cfg!(windows).then_some("Windows");
        assert_eq!(Place::Host.name().as_deref(), host);
    }

    #[test]
    fn connects_and_keeps_the_original_command() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        let settings: Value = serde_json::from_str(&m.settings()).unwrap();
        assert_eq!(
            settings["statusLine"],
            json!({
                "type": "command",
                "command": "sh \"$HOME/.claude/ai-quota-monitor/bridge.sh\"",
                "padding": 1
            })
        );
        assert_eq!(settings["model"], "opus");
        let dir = ".claude/ai-quota-monitor";
        assert_eq!(
            m.get(&format!("{dir}/original-command")).unwrap(),
            "~/my line.sh"
        );
        assert_eq!(
            m.get(&format!("{dir}/inbox-path")).unwrap().trim_end(),
            INBOX
        );
        assert!(m
            .get(&format!("{dir}/bridge.sh"))
            .unwrap()
            .starts_with("#!/bin/sh\n"));
    }

    #[test]
    fn windows_uses_powershell_with_an_absolute_path() {
        let m = Memory::default();
        let home = r"C:\Users\王 小明";
        install(
            &m,
            Bridge::PowerShell { home: home.into() },
            r"C:\x\claude.json",
            STAMP,
        )
        .unwrap();
        let settings: Value = serde_json::from_str(&m.settings()).unwrap();
        assert_eq!(
            settings["statusLine"]["command"],
            "powershell -NoProfile -ExecutionPolicy Bypass -File \
             \"C:/Users/王 小明/.claude/ai-quota-monitor/bridge.ps1\""
        );
        // Windows PowerShell 5.1 沒有 BOM 就會用系統字碼頁讀取腳本。
        let script = m.get(".claude/ai-quota-monitor/bridge.ps1").unwrap();
        assert!(script.starts_with('\u{feff}'));
    }

    /// 雙引號裡的 `$` 與反引號，Git Bash 和 PowerShell 都會當成指令的一部分。
    #[test]
    fn home_folder_name_is_never_run_as_a_command() {
        let command = |home: &str| Bridge::PowerShell { home: home.into() }.command();
        assert_eq!(
            command(r"C:\Users\a$(calc)`b"),
            Ok("powershell -NoProfile -ExecutionPolicy Bypass -File \
                 'C:/Users/a$(calc)`b/.claude/ai-quota-monitor/bridge.ps1'"
                .into())
        );
        assert!(command(r"C:\Users\O'Brien").is_ok_and(|c| c.contains("\"C:/Users/O'Brien/")));

        // 兩種引號都不安全就不連接，也不改任何檔案。
        let m = Memory::default();
        let home = r"C:\Users\O'$x".into();
        let result = install(&m, Bridge::PowerShell { home }, "inbox", STAMP);
        assert_eq!(result, Err(ConnectError::UnsafeHome));
        assert_eq!(m.names(), Vec::<String>::new());
    }

    #[test]
    fn scripts_use_unix_line_endings() {
        assert!(!Bridge::Sh.script().contains('\r'));
    }

    #[test]
    fn backs_up_before_writing() {
        let m = Memory::with_settings(MINE);
        m.fail_write.set(Some(SETTINGS));
        let _ = install(&m, Bridge::Sh, INBOX, STAMP);
        // 寫入設定失敗時，備份必須已經存在。
        assert_eq!(
            m.get(".claude/settings.json.backup-20261231-142000")
                .unwrap(),
            MINE
        );
    }

    #[test]
    fn invalid_settings_changes_nothing() {
        let m = Memory::with_settings("{ 壞掉的設定");
        assert_eq!(
            install(&m, Bridge::Sh, INBOX, STAMP),
            Err(ConnectError::InvalidSettings)
        );
        assert_eq!(m.names(), [SETTINGS]);
        assert_eq!(m.settings(), "{ 壞掉的設定");
    }

    #[test]
    fn failure_midway_restores_backup() {
        for fail in [SETTINGS, ".claude/ai-quota-monitor/bridge.sh"] {
            let m = Memory::with_settings(MINE);
            m.fail_write.set(Some(fail));
            let result = install(&m, Bridge::Sh, INBOX, STAMP);
            assert!(matches!(result, Err(ConnectError::Failed(_))), "{fail}");
            assert_eq!(m.settings(), MINE, "{fail}");
            assert!(
                !m.names().iter().any(|n| n.starts_with(DIR)),
                "{:?}",
                m.names()
            );
        }
    }

    #[test]
    fn failed_rollback_keeps_what_is_needed_to_recover() {
        let m = Memory::with_settings(MINE);
        m.fail_write.set(Some(SETTINGS));
        m.keeps_failing.set(true);
        let error = install(&m, Bridge::Sh, INBOX, STAMP).unwrap_err();
        assert!(error.to_string().contains("backup-"), "{error}");
        // 設定可能已經指向橋接腳本，所以腳本和原本的 status line 都要留著。
        for name in ["bridge.sh", "original-command", ORIGINAL] {
            assert!(m.get(&in_dir(name)).is_some(), "{name}");
        }
        assert_eq!(m.get(&backup_path(STAMP)).unwrap(), MINE);

        // 其實已經寫進去了，只是讀回來時失敗：之後仍能完整還原。
        m.fail_write.set(None);
        let patched = claude_settings::connect(MINE, &Bridge::Sh.command().unwrap()).unwrap();
        m.write(SETTINGS, &patched.text).unwrap();
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        assert_eq!(uninstall(&m, Bridge::Sh, STAMP), Ok(Disconnected::Restored));
        assert_eq!(m.settings(), MINE);
    }

    #[test]
    fn missing_record_is_not_reported_as_restored() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        m.remove(&in_dir(ORIGINAL)).unwrap();
        assert_eq!(uninstall(&m, Bridge::Sh, STAMP), Ok(Disconnected::NoRecord));

        // 原本就沒有 status line 時，記錄裡會寫明。
        let m = Memory::with_settings(PLAIN);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        assert_eq!(uninstall(&m, Bridge::Sh, STAMP), Ok(Disconnected::Restored));
        assert_eq!(m.settings(), PLAIN);
    }

    #[test]
    fn failure_without_settings_file_leaves_none() {
        let m = Memory::default();
        m.fail_write.set(Some(SETTINGS));
        assert!(install(&m, Bridge::Sh, INBOX, STAMP).is_err());
        assert_eq!(m.names(), Vec::<String>::new());
    }

    #[test]
    fn connecting_again_keeps_the_real_original() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, "/old/claude.json", STAMP).unwrap();
        let connected = m.settings();
        install(&m, Bridge::Sh, INBOX, "20270101-000000").unwrap();
        assert_eq!(m.settings(), connected);
        assert_eq!(
            m.get(".claude/ai-quota-monitor/original-command").unwrap(),
            "~/my line.sh"
        );
        assert_eq!(
            m.get(".claude/ai-quota-monitor/inbox-path")
                .unwrap()
                .trim_end(),
            INBOX
        );
        uninstall(&m, Bridge::Sh, STAMP).unwrap();
        assert_eq!(m.settings(), MINE);
    }

    #[test]
    fn disconnect_removes_bridge() {
        for before in [MINE, PLAIN] {
            let m = Memory::with_settings(before);
            install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
            assert_eq!(uninstall(&m, Bridge::Sh, STAMP), Ok(Disconnected::Restored));
            assert_eq!(m.settings(), before);
            assert!(
                !m.names().iter().any(|n| n.starts_with(DIR)),
                "{:?}",
                m.names()
            );
        }
    }

    #[test]
    fn disconnect_keeps_settings_changed_by_others() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        let changed = r#"{"statusLine":{"type":"command","command":"someone-else.sh"}}"#;
        m.write(SETTINGS, changed).unwrap();
        assert_eq!(
            uninstall(&m, Bridge::Sh, STAMP),
            Ok(Disconnected::ChangedByOthers)
        );
        assert_eq!(m.settings(), changed);
        assert!(
            !m.names().iter().any(|n| n.starts_with(DIR)),
            "{:?}",
            m.names()
        );
    }

    #[test]
    fn failed_disconnect_stays_connected() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        let connected = m.settings();
        m.fail_write.set(Some(SETTINGS));
        assert!(uninstall(&m, Bridge::Sh, STAMP).is_err());
        assert_eq!(m.settings(), connected);
        // 橋接腳本還在，原本的 status line 才不會消失。
        assert!(m.get(".claude/ai-quota-monitor/bridge.sh").is_some());
        assert_eq!(uninstall(&m, Bridge::Sh, STAMP), Ok(Disconnected::Restored));
        assert_eq!(m.settings(), MINE);
    }

    #[test]
    fn lost_original_is_not_silently_dropped() {
        let m = Memory::with_settings(MINE);
        install(&m, Bridge::Sh, INBOX, STAMP).unwrap();
        let connected = m.settings();
        m.write(
            ".claude/ai-quota-monitor/original-status-line.json",
            "{ 壞掉",
        )
        .unwrap();
        assert!(matches!(
            uninstall(&m, Bridge::Sh, STAMP),
            Err(ConnectError::Failed(_))
        ));
        assert_eq!(m.settings(), connected);
    }

    #[test]
    fn host_files_write_through_symlinks_and_clean_up() {
        let home = tempfile::tempdir().unwrap();
        let files = HostFiles {
            home: home.path().into(),
        };
        assert_eq!(files.read(SETTINGS).unwrap(), None);
        files.write(SETTINGS, "一").unwrap();
        assert_eq!(files.read(SETTINGS).unwrap().as_deref(), Some("一"));
        #[cfg(unix)]
        {
            // 用 dotfiles 管理設定的人，settings.json 常常是符號連結。
            let real = home.path().join("dotfiles.json");
            std::fs::write(&real, "舊").unwrap();
            std::fs::remove_file(home.path().join(SETTINGS)).unwrap();
            std::os::unix::fs::symlink(&real, home.path().join(SETTINGS)).unwrap();
            files.write(SETTINGS, "新").unwrap();
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "新");
        }
        #[cfg(unix)]
        {
            // 設定檔可能有 API key。備份不能比原檔更容易被別人讀到，原檔的權限也不能改變。
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &str| {
                let meta = std::fs::metadata(home.path().join(path)).unwrap();
                meta.permissions().mode() & 0o777
            };
            files.write(&backup_path(STAMP), "x").unwrap();
            assert_eq!(mode(&backup_path(STAMP)), 0o600);
            let open = std::fs::Permissions::from_mode(0o640);
            std::fs::set_permissions(home.path().join(SETTINGS), open).unwrap();
            files.write(SETTINGS, "新").unwrap();
            assert_eq!(mode(SETTINGS), 0o640);
        }
        files.write(&format!("{DIR}/a"), "x").unwrap();
        files.remove(&format!("{DIR}/a")).unwrap();
        files.remove(&format!("{DIR}/a")).unwrap(); // 已經不在也不算錯
        assert!(!home.path().join(DIR).exists());
        assert!(home.path().join(SETTINGS).exists());
    }

    #[test]
    fn wsl_list_output_utf16_is_parsed() {
        let text = "Ubuntu\r\ndocker-desktop\r\nDebian 測試\r\n\r\n";
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(parse_distros(&utf16), ["Ubuntu", "Debian 測試"]);
        let with_bom: Vec<u8> = [0xFF, 0xFE].into_iter().chain(utf16).collect();
        assert_eq!(parse_distros(&with_bom), ["Ubuntu", "Debian 測試"]);
        assert_eq!(parse_distros(text.as_bytes()), ["Ubuntu", "Debian 測試"]); // WSL_UTF8=1
        assert_eq!(parse_distros(b""), Vec::<String>::new());
    }

    /// 需要真的 WSL，所以平常略過：`cargo test -p quota-host -- --ignored`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_wsl_round_trip() {
        let distro = list_distros().first().cloned().expect("沒有 WSL 發行版");
        // 用暫存資料夾當 HOME，不碰使用者的設定。
        let home = "/tmp/aiqm wsl 測試";
        let files = WslFiles {
            distro,
            home: Some(home.into()),
        };
        assert_eq!(files.read(SETTINGS).unwrap(), None);
        let text = "{\"a\": \"$HOME `x` \\\\ 'q' 中文 100%\"}\n";
        files.write(SETTINGS, text).unwrap();
        assert_eq!(files.read(SETTINGS).unwrap().as_deref(), Some(text));
        let mode = files.run(r#"stat -c %a "$HOME/$1""#, &[SETTINGS], "");
        assert_eq!(WslFiles::check(mode.unwrap()).unwrap().trim(), "600");

        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("王 小明").join("claude.json");
        assert_eq!(
            files.inbox_path(&inbox),
            Err(ConnectError::InboxNotWritable)
        );
        std::fs::create_dir(inbox.parent().unwrap()).unwrap();
        let unix = files.inbox_path(&inbox).unwrap();
        assert!(
            unix.starts_with("/mnt/") && unix.ends_with("/王 小明/claude.json"),
            "{unix}"
        );
        assert_eq!(
            std::fs::read_dir(inbox.parent().unwrap()).unwrap().count(),
            0
        );

        files.remove(SETTINGS).unwrap();
        assert_eq!(files.read(SETTINGS).unwrap(), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn unknown_distro_is_reported() {
        let files = WslFiles {
            distro: "no-such-distro".into(),
            home: None,
        };
        assert!(files.read(SETTINGS).is_err());
    }
}
