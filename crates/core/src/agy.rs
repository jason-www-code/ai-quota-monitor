//! 解析 `agy usage --json` 的輸出。

use crate::tool::{Account, Pool, ReadError};
use crate::usage::{Reading, Snapshot};
use chrono::DateTime;
use serde_json::Value;

/// 官方沒有說明欄位；格式依據多個公開專案貼出的實際輸出。對不上就回報錯誤，不猜測。
pub fn parse(stdout: &str, seen_at: i64) -> Result<Account, ReadError> {
    let root = first_object(stdout).ok_or(ReadError::BadFormat)?;
    if root["status"].as_str().is_some_and(|s| s != "SUCCESS") {
        return Err(failure(&root));
    }
    let buckets: Vec<&Value> = root["command"]["data"]["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|group| group["buckets"].as_array())
        .flatten()
        .collect();
    let read = |id: &str| {
        let bucket = buckets.iter().find(|b| b["id"] == id)?;
        reading(bucket, seen_at)
    };
    let pools: Vec<_> = [
        (Pool::AgyGemini, "gemini-5h", "gemini-weekly"),
        (Pool::AgyOther, "3p-5h", "3p-weekly"),
    ]
    .into_iter()
    .map(|(pool, five_hour, seven_day)| {
        let snapshot = Snapshot {
            five_hour: read(five_hour),
            seven_day: read(seven_day),
        };
        (pool, snapshot)
    })
    .filter(|(_, snapshot)| *snapshot != Snapshot::default())
    .collect();
    if pools.is_empty() {
        return Err(ReadError::BadFormat);
    }
    Ok(Account { plan: None, pools })
}

/// 登入 shell 可能先印出別的文字，所以從每一個以 `{` 開頭的行試著解析。
fn first_object(text: &str) -> Option<Value> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with('{') {
            let mut values = serde_json::Deserializer::from_str(&text[start..]).into_iter();
            if let Some(Ok(value)) = values.next() {
                return Some(value);
            }
        }
        start += line.len();
    }
    None
}

fn failure(root: &Value) -> ReadError {
    let why = [&root["error"], &root["response"]]
        .into_iter()
        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    ReadError::explain(why)
}

fn reading(bucket: &Value, seen_at: i64) -> Option<Reading> {
    if bucket["disabled"] == true {
        return None;
    }
    let left = bucket["remaining_fraction"]
        .as_f64()
        .filter(|f| (0.0..=1.0).contains(f))?;
    let resets_at = match bucket["reset_time"].as_str() {
        Some(time) => DateTime::parse_from_rfc3339(time).ok()?.timestamp(),
        None => 0,
    };
    Some(Reading {
        used: (1.0 - left) * 100.0,
        resets_at: resets_at.max(0),
        seen_at,
        session_id: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::Pool;
    use crate::usage::{Reading, Snapshot};

    const NOW: i64 = 1_798_698_000;
    const SAMPLE: &str = include_str!("../tests/fixtures/agy-usage.json");

    fn close(r: &Option<Reading>, used: f64, resets_at: i64) {
        let r = r.as_ref().unwrap();
        assert!((r.used - used).abs() < 0.01, "{r:?}");
        assert_eq!((r.resets_at, r.seen_at), (resets_at, NOW));
    }

    fn pools(text: &str) -> Vec<(Pool, Snapshot)> {
        parse(text, NOW).unwrap().pools
    }

    #[test]
    fn reads_both_model_groups() {
        let pools = pools(SAMPLE);
        let [(Pool::AgyGemini, gemini), (Pool::AgyOther, other)] = &pools[..] else {
            panic!("{pools:?}")
        };
        close(&gemini.five_hour, 22.46, 1_798_710_300);
        close(&gemini.seven_day, 63.0, 1_798_848_000);
        // 沒用過的額度，重置時間是 1970 年。
        close(&other.seven_day, 0.0, 0);
        // 停用的額度不顯示。
        assert_eq!(other.five_hour, None);
    }

    #[test]
    fn ignores_text_printed_before_the_json() {
        assert_eq!(pools(&format!("Welcome!\n{SAMPLE}\nbye\n")).len(), 2);
    }

    #[test]
    fn group_without_known_buckets_is_left_out() {
        let text = SAMPLE.replace("3p-", "credits-");
        let pools = pools(&text);
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0].0, Pool::AgyGemini);
    }

    #[test]
    fn unknown_shapes_are_rejected() {
        for text in [
            "",
            "not json",
            "{}",
            r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#,
            r#"{"command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","remaining_fraction":1.5}]}]}}}"#,
            r#"{"command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","remaining_amount":"5"}]}]}}}"#,
            r#"{"command":{"data":{"groups":[{"buckets":[{"id":"gemini-5h","remaining_fraction":0.5,"reset_time":"soon"}]}]}}}"#,
        ] {
            assert_eq!(parse(text, NOW), Err(ReadError::BadFormat), "{text}");
        }
    }

    #[test]
    fn errors() {
        let signed_out = r#"{"status":"ERROR","response":"Please sign in with agy login"}"#;
        assert_eq!(parse(signed_out, NOW), Err(ReadError::SignedOut));
        let other = r#"{"status":"ERROR","error":"quota service unavailable"}"#;
        assert_eq!(
            parse(other, NOW),
            Err(ReadError::Failed("quota service unavailable".into()))
        );
    }
}
