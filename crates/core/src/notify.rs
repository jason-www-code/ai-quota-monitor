//! 決定什麼時候該跳通知。

use crate::status::{status, Status};
use crate::tool::Pool;
use crate::usage::{same_round, Snapshot, WindowKind};
use crate::view::{limit_name, Clock};
use chrono::TimeZone;
use serde::{Deserialize, Serialize};

/// 用量低於這個百分比時，用得再快也不通知，避免一開始就跳通知。
const WARN_FROM_PERCENT: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    RunningOut { kind: WindowKind, runs_out_at: i64 },
    Restored { kind: WindowKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// 會在重置前用完時通知。
    pub running_out: bool,
    /// 用完的額度恢復時通知。
    pub restored: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            running_out: true,
            restored: true,
        }
    }
}

/// 已經處理過哪一輪。每一輪用它的重置時間來辨認。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyState {
    five_hour: Rounds,
    seven_day: Rounds,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Rounds {
    /// 已提醒過「會提早用完」的那一輪。
    warned: Option<i64>,
    /// 用完了、還在等恢復的那一輪。
    spent: Option<i64>,
}

pub fn due_notices(s: &Snapshot, st: &mut NotifyState, p: Prefs, now: i64) -> Vec<Notice> {
    let week_spent = status(WindowKind::SevenDay, s.seven_day.as_ref(), now) == Status::Spent;
    let mut due = Vec::new();
    for kind in WindowKind::ALL {
        let Some(r) = s.get(kind) else { continue };
        // 每週用完時，5 小時的額度剩多少都不能用。
        let blocked = kind == WindowKind::FiveHour && week_spent;
        let rounds = match kind {
            WindowKind::FiveHour => &mut st.five_hour,
            WindowKind::SevenDay => &mut st.seven_day,
        };

        // 時間到了，或官方提前重置、已經收到新一輪的數字。0 是沒有重置時間。
        let is_back = |spent: i64| {
            let time_is_up = spent > 0 && now >= spent;
            let new_round = r.resets_at > spent && !same_round(r.resets_at, spent);
            time_is_up || (r.used < 100.0 && (new_round || r.resets_at == 0))
        };
        if rounds.spent.is_some_and(is_back) {
            rounds.spent = None;
            if p.restored && !blocked {
                due.push(Notice::Restored { kind });
            }
        }

        match status(kind, Some(r), now) {
            Status::Spent => rounds.spent = Some(r.resets_at),
            Status::Fast { runs_out_at }
                if p.running_out
                    && !blocked
                    && r.used >= WARN_FROM_PERCENT
                    && runs_out_at > now
                    && !rounds.warned.is_some_and(|w| same_round(w, r.resets_at)) =>
            {
                rounds.warned = Some(r.resets_at);
                due.push(Notice::RunningOut { kind, runs_out_at });
            }
            _ => {}
        }
    }
    due
}

/// 通知的內文。
pub fn message<Tz: TimeZone>(
    pool: Pool,
    notice: Notice,
    s: &Snapshot,
    now: i64,
    tz: &Tz,
) -> String {
    let clock = Clock { now, tz };
    let pool = pool.label();
    match notice {
        Notice::Restored { kind } => format!("{pool} {}額度已恢復", limit_name(kind)),
        Notice::RunningOut { kind, runs_out_at } => {
            let runs_out = clock.nearest_minute(runs_out_at);
            let reset = s
                .get(kind)
                .map(|r| format!("，{} 才重置", clock.when(r.resets_at)));
            format!(
                "{pool} {}額度約 {runs_out} 會用完{}",
                limit_name(kind),
                reset.unwrap_or_default()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Reading;
    use crate::usage::WindowKind::{FiveHour, SevenDay};

    const NOW: i64 = 1_798_698_000;
    const MIN: i64 = 60;
    const HOUR: i64 = 3_600;
    const RESET: i64 = NOW + 108 * MIN;
    const ON: Prefs = Prefs {
        running_out: true,
        restored: true,
    };

    fn five(used: f64, resets_at: i64, seen_at: i64) -> Snapshot {
        let r = Reading {
            used,
            resets_at,
            seen_at,
            session_id: "a".into(),
        };
        Snapshot {
            five_hour: Some(r),
            seven_day: None,
        }
    }

    fn with_week(mut s: Snapshot, used: f64, resets_at: i64) -> Snapshot {
        s.seven_day = Some(Reading {
            used,
            resets_at,
            seen_at: NOW,
            session_id: "a".into(),
        });
        s
    }

    fn is_running_out(n: &[Notice]) -> bool {
        matches!(n, [Notice::RunningOut { kind: FiveHour, .. }])
    }

    #[test]
    fn warns_once_per_round() {
        let mut st = NotifyState::default();
        assert_eq!(
            due_notices(&five(84.0, RESET, NOW), &mut st, ON, NOW),
            [Notice::RunningOut {
                kind: FiveHour,
                runs_out_at: NOW + 2_194
            }]
        );
        assert_eq!(
            due_notices(&five(84.0, RESET, NOW), &mut st, ON, NOW + MIN),
            []
        );
        // 同一輪的重置時間可能差幾秒，不能因此再通知一次。
        assert_eq!(
            due_notices(&five(90.0, RESET + 5, NOW + MIN), &mut st, ON, NOW + MIN),
            []
        );
    }

    #[test]
    fn no_warning_below_50_percent() {
        // 過了 40%（120 分鐘）：49% 與 50% 都算快用完，但只有 50% 會通知。
        let reset = NOW + 180 * MIN;
        let mut st = NotifyState::default();
        assert_eq!(due_notices(&five(49.0, reset, NOW), &mut st, ON, NOW), []);
        assert!(is_running_out(&due_notices(
            &five(50.0, reset, NOW),
            &mut st,
            ON,
            NOW
        )));
    }

    #[test]
    fn no_warning_after_the_projected_time() {
        let mut st = NotifyState::default();
        // 98% 預估 4 分鐘內用完，但 20 分鐘後才處理到。
        assert_eq!(
            due_notices(&five(98.0, RESET, NOW), &mut st, ON, NOW + 20 * MIN),
            []
        );
    }

    #[test]
    fn warns_again_next_round() {
        let mut st = NotifyState::default();
        assert!(is_running_out(&due_notices(
            &five(84.0, RESET, NOW),
            &mut st,
            ON,
            NOW
        )));
        let later = NOW + 5 * HOUR;
        assert!(is_running_out(&due_notices(
            &five(84.0, RESET + 5 * HOUR, later),
            &mut st,
            ON,
            later
        )));
    }

    #[test]
    fn restored_only_if_was_spent() {
        let mut st = NotifyState::default();
        due_notices(&five(99.0, RESET, NOW), &mut st, ON, NOW);
        assert_eq!(due_notices(&five(99.0, RESET, NOW), &mut st, ON, RESET), []);

        let mut st = NotifyState::default();
        let spent = five(100.0, RESET, NOW);
        assert_eq!(due_notices(&spent, &mut st, ON, NOW), []);
        assert_eq!(due_notices(&spent, &mut st, ON, RESET - 1), []);
        assert_eq!(
            due_notices(&spent, &mut st, ON, RESET),
            [Notice::Restored { kind: FiveHour }]
        );
        assert_eq!(due_notices(&spent, &mut st, ON, RESET + MIN), []);
    }

    #[test]
    fn five_hour_restored_suppressed_while_week_spent() {
        let week_reset = NOW + 48 * HOUR;
        let s = with_week(five(100.0, RESET, NOW), 100.0, week_reset);
        let mut st = NotifyState::default();
        due_notices(&s, &mut st, ON, NOW);
        assert_eq!(due_notices(&s, &mut st, ON, RESET), []);
        // 每週恢復時只通知每週，不補發 5 小時的。
        assert_eq!(
            due_notices(&s, &mut st, ON, week_reset),
            [Notice::Restored { kind: SevenDay }]
        );
    }

    #[test]
    fn no_five_hour_warning_while_week_spent() {
        let s = with_week(five(84.0, RESET, NOW), 100.0, NOW + 48 * HOUR);
        assert_eq!(due_notices(&s, &mut NotifyState::default(), ON, NOW), []);
    }

    #[test]
    fn restored_after_sleep_fires_once() {
        let spent = five(100.0, RESET, NOW);
        let mut st = NotifyState::default();
        due_notices(&spent, &mut st, ON, NOW);
        let woke = RESET + 3 * HOUR;
        assert_eq!(
            due_notices(&spent, &mut st, ON, woke),
            [Notice::Restored { kind: FiveHour }]
        );
        assert_eq!(due_notices(&spent, &mut st, ON, woke + MIN), []);
    }

    #[test]
    fn early_new_round_counts_as_restored_now() {
        let mut st = NotifyState::default();
        due_notices(&five(100.0, RESET, NOW), &mut st, ON, NOW);
        // 官方提前重置：還沒到原本的時間，就收到新一輪的數字。
        let fresh = five(1.0, NOW + 5 * HOUR, NOW + MIN);
        let first = due_notices(&fresh, &mut st, ON, NOW + MIN);
        assert_eq!(first, [Notice::Restored { kind: FiveHour }]);
        assert_eq!(due_notices(&fresh, &mut st, ON, RESET), []);
    }

    #[test]
    fn prefs_off_returns_empty() {
        let off = Prefs {
            running_out: false,
            restored: false,
        };
        let mut st = NotifyState::default();
        assert_eq!(due_notices(&five(84.0, RESET, NOW), &mut st, off, NOW), []);
        let spent = five(100.0, RESET, NOW);
        assert_eq!(due_notices(&spent, &mut st, off, NOW), []);
        assert_eq!(due_notices(&spent, &mut st, off, RESET), []);
        // 之後才打開設定，不補發已經過去的恢復通知。
        assert_eq!(due_notices(&spent, &mut st, ON, RESET + MIN), []);
    }

    #[test]
    fn unused_limits_are_silent_but_an_early_reset_is_not() {
        let mut st = NotifyState::default();
        assert_eq!(due_notices(&five(0.0, 0, NOW), &mut st, ON, NOW), []);
        due_notices(&five(100.0, RESET, NOW), &mut st, ON, NOW);
        // 用完的額度變成「還沒開始計時」，就是已經恢復了。
        let fresh = five(0.0, 0, NOW + MIN);
        assert_eq!(
            due_notices(&fresh, &mut st, ON, NOW + MIN),
            [Notice::Restored { kind: FiveHour }]
        );
        assert_eq!(due_notices(&fresh, &mut st, ON, RESET), []);
    }

    #[test]
    fn spent_without_a_reset_time_is_restored_once() {
        let mut st = NotifyState::default();
        let spent = five(100.0, 0, NOW);
        assert_eq!(due_notices(&spent, &mut st, ON, NOW), []);
        assert_eq!(due_notices(&spent, &mut st, ON, NOW + MIN), []);
        let back = five(3.0, RESET, NOW + 2 * MIN);
        assert_eq!(
            due_notices(&back, &mut st, ON, NOW + 2 * MIN),
            [Notice::Restored { kind: FiveHour }]
        );
        assert_eq!(due_notices(&back, &mut st, ON, NOW + 3 * MIN), []);
    }

    #[test]
    fn message_wording() {
        let tz = chrono::FixedOffset::east_opt(8 * 3_600).unwrap();
        let s = with_week(five(84.0, RESET, NOW), 80.0, NOW + 90 * HOUR + 40 * MIN);
        let text = |notice| message(Pool::Claude, notice, &s, NOW, &tz);
        assert_eq!(
            text(Notice::RunningOut {
                kind: FiveHour,
                runs_out_at: NOW + 2_194
            }),
            "Claude 每 5 小時額度約 14:57 會用完，16:08 才重置"
        );
        assert_eq!(
            text(Notice::RunningOut {
                kind: SevenDay,
                runs_out_at: NOW + 24 * HOUR
            }),
            "Claude 每週額度約 1/1（五）14:20 會用完，1/4（一）09:00 才重置"
        );
        assert_eq!(
            text(Notice::Restored { kind: FiveHour }),
            "Claude 每 5 小時額度已恢復"
        );
        assert_eq!(
            text(Notice::Restored { kind: SevenDay }),
            "Claude 每週額度已恢復"
        );
        assert_eq!(
            message(
                Pool::AgyOther,
                Notice::Restored { kind: SevenDay },
                &s,
                NOW,
                &tz
            ),
            "AGY 的 Claude / GPT 每週額度已恢復"
        );
    }

    #[test]
    fn state_survives_restart() {
        let mut st = NotifyState::default();
        due_notices(&five(84.0, RESET, NOW), &mut st, ON, NOW);
        let text = serde_json::to_string(&st).unwrap();
        let mut st: NotifyState = serde_json::from_str(&text).unwrap();
        assert_eq!(due_notices(&five(84.0, RESET, NOW), &mut st, ON, NOW), []);
    }
}
