//! 判斷每份額度目前的狀態。

use crate::usage::{Reading, WindowKind};

/// 讀數超過這個秒數就算過時。
const STALE_SECS: i64 = 1_800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NoData,
    Reset,
    Spent,
    Stale,
    /// 沒有重置時間：這一輪還沒開始計時。
    NotStarted,
    JustStarted,
    Fast {
        runs_out_at: i64,
    },
    Fine,
}

/// 讀到數字的那一刻，這一輪已經過了幾秒。
pub(crate) fn elapsed_secs(kind: WindowKind, r: &Reading) -> i64 {
    let length = kind.length_secs();
    (r.seen_at - (r.resets_at - length)).clamp(0, length)
}

/// 由上往下判斷，符合第一個就採用。
pub fn status(kind: WindowKind, r: Option<&Reading>, now: i64) -> Status {
    let Some(r) = r else { return Status::NoData };
    let has_reset_time = r.resets_at > 0;
    if has_reset_time && now >= r.resets_at {
        return Status::Reset;
    }
    if r.used >= 100.0 {
        return Status::Spent;
    }
    if now - r.seen_at > STALE_SECS {
        return Status::Stale;
    }
    if !has_reset_time {
        return Status::NotStarted;
    }
    let elapsed = elapsed_secs(kind, r);
    if elapsed * 20 < kind.length_secs() {
        return Status::JustStarted;
    }
    if r.used <= 0.0 {
        return Status::Fine;
    }
    // 用讀到數字的時間來預估，否則放著不動，預估也會一直改變。
    let started_at = r.resets_at - kind.length_secs();
    let runs_out_at = started_at + (elapsed as f64 / (r.used / 100.0)) as i64;
    if runs_out_at < r.resets_at {
        Status::Fast { runs_out_at }
    } else {
        Status::Fine
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::WindowKind::{FiveHour, SevenDay};

    const NOW: i64 = 1_798_698_000; // 2026-12-31 14:20（UTC+8）
    const MIN: i64 = 60;

    /// 5 小時額度：已過 `elapsed` 秒時讀到 `used`，而讀到的時間是 `age` 秒前。
    fn five(used: f64, elapsed: i64, age: i64) -> Reading {
        let seen_at = NOW - age;
        Reading {
            used,
            seen_at,
            resets_at: seen_at - elapsed + 18_000,
            session_id: "a".into(),
        }
    }

    #[test]
    fn without_a_reset_time() {
        let r = |used, age| Reading {
            used,
            resets_at: 0,
            seen_at: NOW - age,
            session_id: String::new(),
        };
        assert_eq!(status(FiveHour, Some(&r(0.0, 0)), NOW), Status::NotStarted);
        assert_eq!(status(FiveHour, Some(&r(100.0, 0)), NOW), Status::Spent);
        assert_eq!(
            status(FiveHour, Some(&r(0.0, 31 * MIN)), NOW),
            Status::Stale
        );
    }

    #[test]
    fn no_data() {
        assert_eq!(status(FiveHour, None, NOW), Status::NoData);
    }

    #[test]
    fn fine_when_pace_lasts_until_reset() {
        assert_eq!(
            status(FiveHour, Some(&five(38.0, 170 * MIN, 0)), NOW),
            Status::Fine
        );
        // 剛好在重置那一刻用完，不算提早用完。
        assert_eq!(
            status(FiveHour, Some(&five(50.0, 150 * MIN, 0)), NOW),
            Status::Fine
        );
        // 完全沒用過，無法預估，也不會用完。
        assert_eq!(
            status(FiveHour, Some(&five(0.0, 150 * MIN, 0)), NOW),
            Status::Fine
        );
    }

    #[test]
    fn week_uses_its_own_length() {
        // 每週過了一半、用了 60%：會提早用完。
        let r = Reading {
            used: 60.0,
            seen_at: NOW,
            resets_at: NOW + 302_400,
            session_id: "a".into(),
        };
        assert_eq!(
            status(SevenDay, Some(&r), NOW),
            Status::Fast {
                runs_out_at: NOW + 201_600
            }
        );
    }

    #[test]
    fn spent_at_100_percent() {
        assert_eq!(
            status(FiveHour, Some(&five(100.0, 192 * MIN, 0)), NOW),
            Status::Spent
        );
        assert_ne!(
            status(FiveHour, Some(&five(99.9, 192 * MIN, 0)), NOW),
            Status::Spent
        );
    }

    #[test]
    fn spent_beats_stale() {
        assert_eq!(
            status(FiveHour, Some(&five(100.0, 100 * MIN, 40 * MIN)), NOW),
            Status::Spent
        );
    }

    #[test]
    fn reset_beats_spent() {
        let mut r = five(100.0, 100 * MIN, 0);
        r.resets_at = NOW;
        assert_eq!(status(FiveHour, Some(&r), NOW), Status::Reset);
        r.resets_at = NOW + 1;
        assert_eq!(status(FiveHour, Some(&r), NOW), Status::Spent);
    }

    #[test]
    fn stale_after_30_minutes() {
        assert_eq!(
            status(FiveHour, Some(&five(38.0, 170 * MIN, 1_800)), NOW),
            Status::Fine
        );
        assert_eq!(
            status(FiveHour, Some(&five(38.0, 170 * MIN, 1_801)), NOW),
            Status::Stale
        );
    }

    #[test]
    fn just_started_below_5_percent() {
        assert_eq!(
            status(FiveHour, Some(&five(30.0, 899, 0)), NOW),
            Status::JustStarted
        );
        assert!(matches!(
            status(FiveHour, Some(&five(30.0, 900, 0)), NOW),
            Status::Fast { .. }
        ));
    }

    #[test]
    fn fast_projection() {
        let Status::Fast { runs_out_at } = status(FiveHour, Some(&five(84.0, 192 * MIN, 0)), NOW)
        else {
            panic!("應該是快用完");
        };
        // 192 分鐘 ÷ 0.84 ＝ 228.57 分鐘，也就是 36.57 分鐘後。
        assert_eq!(runs_out_at - NOW, 2_194);
    }

    #[test]
    fn projection_uses_seen_at() {
        let r = five(84.0, 192 * MIN, 0);
        let first = status(FiveHour, Some(&r), NOW);
        assert!(matches!(first, Status::Fast { .. }));
        assert_eq!(status(FiveHour, Some(&r), NOW + 20 * MIN), first);
    }
}
