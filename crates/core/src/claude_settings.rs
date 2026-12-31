//! 修改與還原 Claude Code 的 `settings.json`。只處理文字，不碰檔案。

use serde::Serialize;
use serde_json::{json, ser::PrettyFormatter, Map, Value};

const KEY: &str = "statusLine";
/// 橋接腳本固定放在這個資料夾，用來認出已經連接過的設定。
const BRIDGE_MARK: &str = "ai-quota-monitor/bridge.";

#[derive(Debug, PartialEq)]
pub struct Patched {
    pub text: String,
    /// 使用者原本的 `statusLine`，還原時需要。
    pub original: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    InvalidJson,
    AlreadyConnected,
    ChangedByOthers,
}

/// 把 status line 的指令換成橋接腳本，其他設定維持不變。
pub fn connect(settings: &str, bridge_cmd: &str) -> Result<Patched, PatchError> {
    let mut root = parse(settings)?;
    let original = root.get(KEY).cloned();
    if original
        .as_ref()
        .is_some_and(|line| is_bridge(line, bridge_cmd))
    {
        return Err(PatchError::AlreadyConnected);
    }
    let mut line = match &original {
        Some(Value::Object(line)) => line.clone(),
        _ => Map::new(),
    };
    line.insert("type".into(), json!("command"));
    line.insert("command".into(), json!(bridge_cmd));
    root.insert(KEY.into(), Value::Object(line));
    Ok(Patched {
        text: print(&root, settings),
        original,
    })
}

/// 還原成連接前的 `statusLine`。現在的設定不是橋接腳本時，不覆蓋。
pub fn disconnect(
    settings: &str,
    bridge_cmd: &str,
    original: Option<&Value>,
) -> Result<String, PatchError> {
    let mut root = parse(settings)?;
    if !root
        .get(KEY)
        .is_some_and(|line| is_bridge(line, bridge_cmd))
    {
        return Err(PatchError::ChangedByOthers);
    }
    match original {
        Some(line) => root.insert(KEY.into(), line.clone()),
        None => root.shift_remove(KEY), // `remove` 會打亂其他設定的順序
    };
    Ok(print(&root, settings))
}

fn is_bridge(line: &Value, bridge_cmd: &str) -> bool {
    line["command"]
        .as_str()
        .is_some_and(|c| c == bridge_cmd || c.replace('\\', "/").contains(BRIDGE_MARK))
}

fn parse(settings: &str) -> Result<Map<String, Value>, PatchError> {
    let text = settings.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(text).map_err(|_| PatchError::InvalidJson)
}

/// 沿用原檔的縮排，以及結尾有沒有換行。
fn print(root: &Map<String, Value>, like: &str) -> String {
    let indent = like
        .lines()
        .skip(1)
        .find(|line| !line.trim().is_empty())
        .map(|line| &line[..line.len() - line.trim_start().len()])
        .filter(|indent| !indent.is_empty())
        .unwrap_or("  ");
    let mut out = Vec::new();
    let formatter = PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    root.serialize(&mut serializer).expect("寫入記憶體不會失敗");
    let mut text = String::from_utf8(out).expect("serde_json 只會輸出 UTF-8");
    if like.trim().is_empty() || like.ends_with('\n') {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRIDGE: &str = "sh '/home/user/.claude/ai-quota-monitor/bridge.sh'";

    fn value(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn empty_file_becomes_valid_settings() {
        for empty in ["", "  \n", "{}"] {
            let p = connect(empty, BRIDGE).unwrap();
            assert_eq!(
                value(&p.text),
                json!({"statusLine": {"type": "command", "command": BRIDGE}})
            );
            assert_eq!(p.original, None);
        }
    }

    #[test]
    fn keeps_other_keys_and_order() {
        let before = r#"{
  "zeta": 1,
  "alpha": {
    "b": [1, 2],
    "a": null
  },
  "中文": "保留"
}
"#;
        let after = connect(before, BRIDGE).unwrap().text;
        let expected = r#"{
  "zeta": 1,
  "alpha": {
    "b": [
      1,
      2
    ],
    "a": null
  },
  "中文": "保留",
  "statusLine": {
    "type": "command",
    "command": "sh '/home/user/.claude/ai-quota-monitor/bridge.sh'"
  }
}
"#;
        assert_eq!(after, expected);
    }

    #[test]
    fn keeps_indentation_style() {
        let tabs = connect("{\n\t\"a\": 1\n}", BRIDGE).unwrap().text;
        assert!(
            tabs.starts_with("{\n\t\"a\": 1,\n\t\"statusLine\": {\n\t\t\"type\""),
            "{tabs}"
        );
        assert!(!tabs.ends_with('\n'));
        let four = connect("{\n    \"a\": 1\n}\n", BRIDGE).unwrap().text;
        assert!(four.starts_with("{\n    \"a\": 1,\n"), "{four}");
    }

    #[test]
    fn keeps_padding_and_refresh_interval() {
        let before = json!({"statusLine": {
            "type": "command", "command": "~/my-line.sh", "padding": 2, "refreshInterval": 5
        }, "model": "opus"});
        let p = connect(&before.to_string(), BRIDGE).unwrap();
        assert_eq!(
            value(&p.text),
            json!({"statusLine": {
                "type": "command", "command": BRIDGE, "padding": 2, "refreshInterval": 5
            }, "model": "opus"})
        );
        assert_eq!(p.original, Some(before["statusLine"].clone()));
    }

    #[test]
    fn connect_twice_is_already_connected() {
        let once = connect(r#"{"statusLine":{"type":"command","command":"x"}}"#, BRIDGE).unwrap();
        assert_eq!(
            connect(&once.text, BRIDGE),
            Err(PatchError::AlreadyConnected)
        );
    }

    #[test]
    fn bridge_written_differently_is_still_recognised() {
        // 把橋接腳本當成「原本的 status line」會讓它無限呼叫自己。
        for command in [
            r"bash ~/.claude/ai-quota-monitor/bridge.sh",
            r"powershell -File C:\Users\u\.claude\ai-quota-monitor\bridge.ps1",
        ] {
            let text = json!({"statusLine": {"type": "command", "command": command}}).to_string();
            assert_eq!(
                connect(&text, BRIDGE),
                Err(PatchError::AlreadyConnected),
                "{command}"
            );
        }
    }

    #[test]
    fn invalid_json_is_refused() {
        for bad in ["{", "[]", "\"text\"", "{\"a\": 1,}", "// 註解\n{}"] {
            assert_eq!(connect(bad, BRIDGE), Err(PatchError::InvalidJson), "{bad}");
            assert_eq!(
                disconnect(bad, BRIDGE, None),
                Err(PatchError::InvalidJson),
                "{bad}"
            );
        }
    }

    #[test]
    fn byte_order_mark_is_accepted() {
        assert!(connect("\u{feff}{\"a\": 1}", BRIDGE).is_ok());
    }

    #[test]
    fn round_trip_restores_statusline() {
        let without = "{\n  \"b\": 1,\n  \"a\": 2\n}\n";
        let with = "{\n  \"b\": 1,\n  \"statusLine\": {\n    \"type\": \"command\",\n    \
                    \"command\": \"echo \\\"hi\\\"\",\n    \"padding\": 0\n  },\n  \"a\": 2\n}\n";
        for before in [without, with] {
            let p = connect(before, BRIDGE).unwrap();
            assert_ne!(p.text, before);
            assert_eq!(
                disconnect(&p.text, BRIDGE, p.original.as_ref()).unwrap(),
                before
            );
        }
    }

    #[test]
    fn disconnect_keeps_keys_added_later() {
        let connected = connect("{\"a\": 1}", BRIDGE).unwrap().text;
        let mut later = value(&connected);
        later["z"] = json!(1);
        later["y"] = json!(2);
        let after = disconnect(&later.to_string(), BRIDGE, None).unwrap();
        let keys: Vec<_> = value(&after).as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["a", "z", "y"]);
    }

    #[test]
    fn disconnect_refuses_when_changed() {
        for changed in [
            r#"{"statusLine":{"type":"command","command":"other.sh"}}"#,
            r#"{"statusLine":null}"#,
            r#"{}"#,
        ] {
            let original = json!({"type": "command", "command": "mine.sh"});
            assert_eq!(
                disconnect(changed, BRIDGE, Some(&original)),
                Err(PatchError::ChangedByOthers),
                "{changed}"
            );
        }
    }
}
