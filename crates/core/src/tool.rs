//! 可以監控的工具，以及每個工具裡各自獨立的額度。

use crate::usage::Snapshot;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Claude,
    Codex,
    Agy,
}

impl Tool {
    /// 小視窗由上往下的順序。
    pub const ALL: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::Agy];

    pub fn title(self) -> &'static str {
        match self {
            Tool::Claude => "Claude",
            Tool::Codex => "Codex",
            Tool::Agy => "Gemini（AGY）",
        }
    }

    /// 提供數字的命令列工具。
    pub fn cli(self) -> &'static str {
        match self {
            Tool::Claude => "Claude Code",
            Tool::Codex => "Codex CLI",
            Tool::Agy => "Antigravity CLI",
        }
    }

    /// 在終端機輸入的指令名稱。
    pub fn command(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Agy => "agy",
        }
    }
}

/// 一組額度，各有自己的 5 小時與每週上限。AGY 的兩組模型分開計算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pool {
    Claude,
    Codex,
    AgyGemini,
    AgyOther,
}

impl Pool {
    /// 單獨出現時（通知、滑鼠提示）的名稱。
    pub fn label(self) -> &'static str {
        match self {
            Pool::Claude => "Claude",
            Pool::Codex => "Codex",
            Pool::AgyGemini => "Gemini",
            Pool::AgyOther => "AGY 的 Claude / GPT",
        }
    }
}

/// 向 Codex 或 AGY 查詢一次得到的結果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    pub plan: Option<String>,
    pub pools: Vec<(Pool, Snapshot)>,
}

/// 為什麼讀不到額度。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    NotInstalled,
    SignedOut,
    Timeout,
    BadFormat,
    Failed(String),
}

impl ReadError {
    pub fn message(&self, tool: Tool) -> String {
        let (cli, command) = (tool.cli(), tool.command());
        match self {
            ReadError::NotInstalled => {
                format!("找不到 {cli}。請確認裝在所選的位置，而且在終端機可以執行 {command}。")
            }
            ReadError::SignedOut => {
                format!("{cli} 還沒登入。請先在終端機執行 {command} 完成登入，再重新連接。")
            }
            ReadError::Timeout => format!("{cli} 太久沒有回應。"),
            ReadError::BadFormat => {
                format!("看不懂 {cli} 提供的額度，可能需要更新 {cli} 或本程式。")
            }
            ReadError::Failed(why) => format!("{cli} 無法提供額度：{}", shorten(why)),
        }
    }
}

impl ReadError {
    /// 從工具自己印出的文字判斷原因。
    pub fn explain(text: &str) -> ReadError {
        let lower = text.to_lowercase();
        let sign_in = ["sign in", "signed in", "log in", "logged in", "login"];
        if sign_in.iter().any(|words| lower.contains(words)) {
            return ReadError::SignedOut;
        }
        // 前兩句是互動式的 bash 沒有終端機時的抱怨，後兩句是 wsl.exe 附在錯誤後面的說明。
        let noise = [
            "terminal process group",
            "no job control in this shell",
            "Wsl/",
            "github.com/microsoft/WSL",
        ];
        let line = text
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty() && !noise.iter().any(|n| line.contains(n)));
        ReadError::Failed(line.unwrap_or("沒有說明原因").into())
    }
}

/// 變成一行，最多 200 個字。有的錯誤訊息會帶著一整個網頁。
fn shorten(text: &str) -> String {
    const LONGEST: usize = 200;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_reasons_are_cut_to_one_short_line() {
        let page = format!("403 <html>\n\n{}", "x".repeat(5_000));
        let text = ReadError::Failed(page).message(Tool::Codex);
        assert!(
            text.starts_with("Codex CLI 無法提供額度：403 <html> xxx"),
            "{text}"
        );
        assert!(text.ends_with('…') && text.chars().count() < 230, "{text}");
        assert!(!text.contains('\n'));
    }

    #[test]
    fn explains_from_text() {
        let failed = |text| ReadError::Failed(String::from(text));
        assert_eq!(
            ReadError::explain("a\n  the reason \n\n"),
            failed("the reason")
        );
        assert_eq!(ReadError::explain(" \n"), failed("沒有說明原因"));
        assert_eq!(
            ReadError::explain("Error: not logged in.\nbye"),
            ReadError::SignedOut
        );
        assert_eq!(
            ReadError::explain(
                "oops\nbash: cannot set terminal process group (-1): x\nbash: no job control in this shell"
            ),
            failed("oops")
        );
        assert_eq!(
            ReadError::explain("找不到發行版。\n錯誤碼： Wsl/Service/WSL_E_DISTRO_NOT_FOUND\n如果這是未預期的錯誤，請在 https://github.com/microsoft/WSL/issues 提交新問題。"),
            failed("找不到發行版。")
        );
    }
}
