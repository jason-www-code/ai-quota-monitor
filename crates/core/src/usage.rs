//! 解析 Claude Code 的 status line JSON，並合併多個對話送來的讀數。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 重置時間相差在這個秒數內，視為同一輪。
const SAME_ROUND_SECS: i64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowKind {
    FiveHour,
    SevenDay,
}

impl WindowKind {
    pub const ALL: [WindowKind; 2] = [WindowKind::FiveHour, WindowKind::SevenDay];

    pub fn length_secs(self) -> i64 {
        match self {
            WindowKind::FiveHour => 18_000,
            WindowKind::SevenDay => 604_800,
        }
    }
}

/// 某一份額度最後讀到的數字。時間都是 Unix 秒。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// 已用百分比，0 到 100。
    pub used: f64,
    /// 0 表示沒有重置時間，通常是這一輪還沒開始計時。只有 Codex 與 AGY 會這樣。
    pub resets_at: i64,
    pub seen_at: i64,
    /// 哪一個 Claude Code 對話。Codex 與 AGY 直接向帳號查詢，所以是空的。
    pub session_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub five_hour: Option<Reading>,
    pub seven_day: Option<Reading>,
}

impl Snapshot {
    pub fn get(&self, kind: WindowKind) -> Option<&Reading> {
        match kind {
            WindowKind::FiveHour => self.five_hour.as_ref(),
            WindowKind::SevenDay => self.seven_day.as_ref(),
        }
    }

    pub fn absorb(&mut self, new: Snapshot) {
        self.five_hour = merge(self.five_hour.take(), new.five_hour);
        self.seven_day = merge(self.seven_day.take(), new.seven_day);
    }
}

#[derive(Debug)]
pub struct ParseError(serde_json::Error);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "不是有效的 JSON：{}", self.0)
    }
}

impl std::error::Error for ParseError {}

/// 只取出兩份額度與 `session_id`，其餘內容（專案路徑等）不保留。
/// 有問題的那一份回傳 `None`，不影響另一份。
pub fn parse_statusline(json: &str, seen_at: i64) -> Result<Snapshot, ParseError> {
    let root: Value = serde_json::from_str(json).map_err(ParseError)?;
    let session_id = root["session_id"].as_str().unwrap_or_default();
    let window = |name: &str| {
        let w = &root["rate_limits"][name];
        let used = w["used_percentage"]
            .as_f64()
            .filter(|p| (0.0..=100.0).contains(p))?;
        let resets_at = w["resets_at"].as_i64().filter(|t| *t > 0)?;
        Some(Reading {
            used,
            resets_at,
            seen_at,
            session_id: session_id.into(),
        })
    };
    Ok(Snapshot {
        five_hour: window("five_hour"),
        seven_day: window("seven_day"),
    })
}

pub(crate) fn same_round(a: i64, b: i64) -> bool {
    (a - b).abs() <= SAME_ROUND_SECS
}

/// 閒置的對話可能送來較舊的數字，所以不能直接採用最後收到的。
pub fn merge(old: Option<Reading>, new: Option<Reading>) -> Option<Reading> {
    let (old, new) = match (old, new) {
        (Some(old), Some(new)) => (old, new),
        (old, new) => return new.or(old),
    };
    let take_new = if same_round(old.resets_at, new.resets_at) {
        new.session_id == old.session_id || new.used >= old.used
    } else {
        new.resets_at > old.resets_at
    };
    Some(if take_new { new } else { old })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRO: &str = include_str!("../tests/fixtures/statusline-pro.json");
    const RESET: i64 = 1_798_716_600;

    fn reading(used: f64, resets_at: i64, session: &str, seen_at: i64) -> Option<Reading> {
        Some(Reading {
            used,
            resets_at,
            seen_at,
            session_id: session.into(),
        })
    }

    fn json(five_hour: &str, seven_day: &str) -> String {
        format!(
            r#"{{"session_id":"s1","rate_limits":{{"five_hour":{five_hour},"seven_day":{seven_day}}}}}"#
        )
    }

    const OK_WINDOW: &str = r#"{"used_percentage":41.5,"resets_at":1799308800}"#;

    #[test]
    fn parses_real_pro_fixture() {
        let s = parse_statusline(PRO, 1_798_712_005).unwrap();
        let session = "00000000-0000-4000-8000-000000000001";
        assert_eq!(
            s.five_hour,
            reading(18.0, 1_798_716_600, session, 1_798_712_005)
        );
        assert_eq!(
            s.seven_day,
            reading(1.0, 1_799_308_800, session, 1_798_712_005)
        );
    }

    #[test]
    fn integer_percentage_is_accepted() {
        let s = parse_statusline(
            &json(
                r#"{"used_percentage":38,"resets_at":1798716600}"#,
                OK_WINDOW,
            ),
            7,
        )
        .unwrap();
        assert_eq!(s.five_hour, reading(38.0, RESET, "s1", 7));
        assert_eq!(s.seven_day, reading(41.5, 1_799_308_800, "s1", 7));
    }

    #[test]
    fn null_or_missing_window_is_none() {
        let s = parse_statusline(&json("null", OK_WINDOW), 7).unwrap();
        assert_eq!(s.five_hour, None);
        assert!(s.seven_day.is_some());

        let only_week =
            format!(r#"{{"session_id":"s1","rate_limits":{{"seven_day":{OK_WINDOW}}}}}"#);
        let s = parse_statusline(&only_week, 7).unwrap();
        assert_eq!(s.five_hour, None);
        assert!(s.seven_day.is_some());

        assert_eq!(
            parse_statusline(r#"{"session_id":"s1"}"#, 7).unwrap(),
            Snapshot::default()
        );
        assert_eq!(
            parse_statusline(r#"{"rate_limits":null}"#, 7).unwrap(),
            Snapshot::default()
        );
    }

    #[test]
    fn broken_window_does_not_hide_the_other() {
        for bad in [
            r#"{"used_percentage":null,"resets_at":1798716600}"#,
            r#"{"used_percentage":"38","resets_at":1798716600}"#,
            r#"{"used_percentage":38}"#,
            r#"{"used_percentage":38,"resets_at":null}"#,
            r#"{"used_percentage":38,"resets_at":0}"#,
            r#"{"used_percentage":38,"resets_at":-9223372036854775808}"#,
            r#"[]"#,
        ] {
            let s = parse_statusline(&json(bad, OK_WINDOW), 7).unwrap();
            assert_eq!(s.five_hour, None, "{bad}");
            assert!(s.seven_day.is_some(), "{bad}");
        }
    }

    #[test]
    fn out_of_range_is_dropped() {
        for bad in ["-1", "101"] {
            let window = format!(r#"{{"used_percentage":{bad},"resets_at":1798716600}}"#);
            assert_eq!(
                parse_statusline(&json(&window, OK_WINDOW), 7)
                    .unwrap()
                    .five_hour,
                None,
                "{bad}"
            );
        }
        for ok in ["0", "100"] {
            let window = format!(r#"{{"used_percentage":{ok},"resets_at":1798716600}}"#);
            assert!(
                parse_statusline(&json(&window, OK_WINDOW), 7)
                    .unwrap()
                    .five_hour
                    .is_some(),
                "{ok}"
            );
        }
    }

    #[test]
    fn invalid_json_is_error() {
        assert!(parse_statusline("{", 7).is_err());
        assert!(parse_statusline("", 7).is_err());
    }

    #[test]
    fn later_reset_wins() {
        let new = reading(3.0, RESET + 18_000, "b", 20);
        assert_eq!(merge(reading(90.0, RESET, "a", 10), new.clone()), new);
    }

    #[test]
    fn earlier_reset_is_ignored() {
        let old = reading(3.0, RESET, "a", 10);
        assert_eq!(
            merge(old.clone(), reading(90.0, RESET - 18_000, "b", 20)),
            old
        );
    }

    #[test]
    fn same_round_same_session_accepts_lower() {
        let new = reading(40.0, RESET, "a", 20);
        assert_eq!(merge(reading(62.0, RESET, "a", 10), new.clone()), new);
    }

    #[test]
    fn same_round_other_session_keeps_higher() {
        let old = reading(62.0, RESET, "a", 10);
        assert_eq!(merge(old.clone(), reading(40.0, RESET, "b", 20)), old);
        let new = reading(70.0, RESET, "b", 20);
        assert_eq!(merge(old, new.clone()), new);
    }

    #[test]
    fn same_number_from_other_session_refreshes_time() {
        let new = reading(62.0, RESET, "b", 20);
        assert_eq!(merge(reading(62.0, RESET, "a", 10), new.clone()), new);
    }

    #[test]
    fn reset_within_300s_is_same_round() {
        let old = reading(62.0, RESET, "a", 10);
        // 300 秒內是同一輪：不同對話、較小的數字不採用。
        assert_eq!(merge(old.clone(), reading(40.0, RESET + 300, "b", 20)), old);
        // 301 秒是新的一輪：採用，即使數字較小。
        let next = reading(40.0, RESET + 301, "b", 20);
        assert_eq!(merge(old.clone(), next.clone()), next);
        // 往前也一樣：300 秒內同一輪，較大的數字採用；301 秒是舊的一輪，忽略。
        let same = reading(70.0, RESET - 300, "b", 20);
        assert_eq!(merge(old.clone(), same.clone()), same);
        assert_eq!(merge(old.clone(), reading(70.0, RESET - 301, "b", 20)), old);
    }

    #[test]
    fn missing_new_keeps_old() {
        let old = reading(62.0, RESET, "a", 10);
        assert_eq!(merge(old.clone(), None), old);
        assert_eq!(merge(None, old.clone()), old);
        assert_eq!(merge(None, None), None);
    }

    #[test]
    fn absorb_merges_each_window_separately() {
        let mut s = Snapshot {
            five_hour: reading(62.0, RESET, "a", 10),
            seven_day: None,
        };
        s.absorb(Snapshot {
            five_hour: None,
            seven_day: reading(5.0, RESET, "b", 20),
        });
        assert_eq!(s.five_hour, reading(62.0, RESET, "a", 10));
        assert_eq!(s.seven_day, reading(5.0, RESET, "b", 20));
    }
}
