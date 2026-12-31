//! 解析 Codex `account/rateLimits/read` 的回應。

use crate::tool::{Account, Pool, ReadError};
use crate::usage::{Reading, Snapshot, WindowKind};
use serde_json::Value;

/// `message` 是 JSON-RPC 的一則回應，含有 `result` 或 `error`。
pub fn parse(message: &Value, seen_at: i64) -> Result<Account, ReadError> {
    if let Some(why) = message["error"]["message"].as_str() {
        return Err(if why.contains("authentication required") {
            ReadError::SignedOut
        } else {
            ReadError::Failed(why.into())
        });
    }
    let limits = &message["result"]["rateLimits"];
    // 有的方案只有其中一份，所以看長度，不看是 primary 還是 secondary。
    let window = |kind: WindowKind| {
        [&limits["primary"], &limits["secondary"]]
            .into_iter()
            .filter(|w| w["windowDurationMins"].as_i64() == Some(kind.length_secs() / 60))
            .find_map(|w| {
                Some(Reading {
                    used: w["usedPercent"].as_f64().filter(|p| *p >= 0.0)?.min(100.0),
                    resets_at: w["resetsAt"].as_i64().unwrap_or(0).max(0),
                    seen_at,
                    session_id: String::new(),
                })
            })
    };
    let snapshot = Snapshot {
        five_hour: window(WindowKind::FiveHour),
        seven_day: window(WindowKind::SevenDay),
    };
    if snapshot == Snapshot::default() {
        return Err(ReadError::BadFormat);
    }
    Ok(Account {
        plan: limits["planType"].as_str().and_then(plan_name),
        pools: vec![(Pool::Codex, snapshot)],
    })
}

fn plan_name(id: &str) -> Option<String> {
    let name = match id {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro",
        "team" => "Team",
        "business" => "Business",
        "enterprise" => "Enterprise",
        "edu" => "Edu",
        _ => return None,
    };
    Some(format!("ChatGPT {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::Pool;
    use crate::usage::Reading;
    use serde_json::json;

    const NOW: i64 = 1_798_698_000;

    fn sample() -> Value {
        let text = include_str!("../tests/fixtures/codex-rate-limits.json");
        json!({ "id": 2, "result": serde_json::from_str::<Value>(text).unwrap() })
    }

    fn reading(used: f64, resets_at: i64) -> Option<Reading> {
        Some(Reading {
            used,
            resets_at,
            seen_at: NOW,
            session_id: String::new(),
        })
    }

    #[test]
    fn reads_both_windows_and_the_plan() {
        let account = parse(&sample(), NOW).unwrap();
        assert_eq!(account.plan.as_deref(), Some("ChatGPT Plus"));
        let [(Pool::Codex, s)] = &account.pools[..] else {
            panic!("{:?}", account.pools)
        };
        assert_eq!(s.five_hour, reading(41.0, 1_798_704_480));
        assert_eq!(s.seven_day, reading(47.0, 1_798_977_600));
    }

    #[test]
    fn windows_are_recognised_by_length_not_by_position() {
        let mut m = sample();
        let limits = &mut m["result"]["rateLimits"];
        limits["primary"] = limits["secondary"].take();
        let s = &parse(&m, NOW).unwrap().pools[0].1;
        assert_eq!(s.five_hour, None);
        assert_eq!(s.seven_day, reading(47.0, 1_798_977_600));
    }

    #[test]
    fn missing_reset_time_means_not_started() {
        let mut m = sample();
        m["result"]["rateLimits"]["primary"]["resetsAt"] = Value::Null;
        assert_eq!(
            parse(&m, NOW).unwrap().pools[0].1.five_hour,
            reading(41.0, 0)
        );
    }

    #[test]
    fn unknown_shapes_are_rejected() {
        for windows in [
            json!({}),
            json!({ "primary": null, "secondary": null }),
            json!({ "primary": { "usedPercent": 10, "windowDurationMins": 43200, "resetsAt": 1 } }),
            json!({ "primary": { "usedPercent": -1, "windowDurationMins": 300, "resetsAt": 1 } }),
            json!({ "primary": { "usedPercent": "10", "windowDurationMins": 300 } }),
        ] {
            let m = json!({ "id": 2, "result": { "rateLimits": windows } });
            assert_eq!(parse(&m, NOW), Err(ReadError::BadFormat), "{m}");
        }
        assert_eq!(parse(&json!({ "id": 2 }), NOW), Err(ReadError::BadFormat));
    }

    #[test]
    fn over_100_percent_is_spent() {
        let mut m = sample();
        m["result"]["rateLimits"]["primary"]["usedPercent"] = json!(103);
        assert_eq!(
            parse(&m, NOW).unwrap().pools[0].1.five_hour,
            reading(100.0, 1_798_704_480)
        );
    }

    #[test]
    fn unknown_plan_is_left_out() {
        for plan in [json!("unknown"), json!("sci_plus"), Value::Null] {
            let mut m = sample();
            m["result"]["rateLimits"]["planType"] = plan;
            assert_eq!(parse(&m, NOW).unwrap().plan, None);
        }
    }

    #[test]
    fn errors() {
        let error = |text: &str| {
            parse(
                &json!({ "id": 2, "error": { "code": -32600, "message": text } }),
                NOW,
            )
        };
        // 這兩句是 Codex 實際的錯誤訊息。
        for text in [
            "codex account authentication required to read rate limits",
            "chatgpt authentication required to read rate limits",
        ] {
            assert_eq!(error(text), Err(ReadError::SignedOut));
        }
        assert_eq!(error("boom"), Err(ReadError::Failed("boom".into())));
    }
}
