//! 把讀數變成小視窗、滑鼠提示與選單列要顯示的文字。

use crate::status::{elapsed_secs, status, Status};
use crate::usage::{Reading, Snapshot, WindowKind};
use chrono::{DateTime, Datelike, TimeZone, Timelike};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Blue,
    Orange,
    Grey,
    /// 沒有可用的數字，畫成空心。
    Empty,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LimitView {
    pub name: String,
    pub rule: String,
    pub num: String,
    pub used_pct: Option<u8>,
    pub time_pct: Option<u8>,
    pub reset: String,
    pub note: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PanelView {
    pub five_hour: LimitView,
    pub seven_day: LimitView,
    pub footer: String,
    /// Windows 滑鼠滑過圖示時的提示。
    pub tooltip: String,
    /// Mac 選單列圖示旁的文字。
    pub menu_title: String,
}

const NO_NUMBER: &str = "–";

pub fn panel<Tz: TimeZone>(s: &Snapshot, now: i64, tz: &Tz) -> PanelView {
    let clock = Clock { now, tz };
    let five_status = status(WindowKind::FiveHour, s.five_hour.as_ref(), now);
    let week_status = status(WindowKind::SevenDay, s.seven_day.as_ref(), now);
    let mut five_hour = limit(
        WindowKind::FiveHour,
        s.five_hour.as_ref(),
        five_status,
        &clock,
    );
    let seven_day = limit(
        WindowKind::SevenDay,
        s.seven_day.as_ref(),
        week_status,
        &clock,
    );
    if week_status == Status::Spent {
        five_hour.note = "每週額度已用完，要等每週重置".into();
    }

    let last_seen = [&s.five_hour, &s.seven_day]
        .into_iter()
        .flatten()
        .map(|r| r.seen_at)
        .max();
    let outdated = |st| matches!(st, Status::Reset | Status::Stale);
    let footer = match last_seen {
        None => "在 Claude Code 送出一則訊息就會出現數字".into(),
        Some(_) if outdated(five_status) || outdated(week_status) => {
            "開啟 Claude Code 並送出訊息，就會更新".into()
        }
        Some(t) => format!("{} 由 Claude Code 更新", clock.when(t)),
    };

    let back_at = |r: &Option<Reading>| {
        r.as_ref()
            .map(|r| format!("{} 恢復", clock.when(r.resets_at)))
    };
    let tooltip = match (week_status, five_status) {
        (Status::Spent, _) => back_at(&s.seven_day).map(|t| format!("每週已用完，{t}")),
        (_, Status::Spent) => back_at(&s.five_hour).map(|t| format!("5 小時已用完，{t}")),
        (_, Status::Fast { runs_out_at }) if runs_out_at > now => Some(format!(
            "5 小時 {}，約 {} 用完",
            five_hour.num,
            clock.nearest_minute(runs_out_at)
        )),
        (Status::Fast { runs_out_at }, _) if runs_out_at > now => Some(format!(
            "每週 {}，約 {} 用完",
            seven_day.num,
            clock.nearest_minute(runs_out_at)
        )),
        _ => None,
    }
    .unwrap_or_else(|| {
        let short = |v: &LimitView, r: Option<&Reading>, st| match (st, r) {
            (Status::Stale, Some(r)) => format!("{}（{} 的數字）", v.num, clock.when(r.seen_at)),
            _ => v.num.clone(),
        };
        format!(
            "5 小時 {}，每週 {}",
            short(&five_hour, s.five_hour.as_ref(), five_status),
            short(&seven_day, s.seven_day.as_ref(), week_status),
        )
    });
    let menu_title = match (week_status, five_status) {
        (Status::Spent, _) => back_at(&s.seven_day),
        (_, Status::Spent) => back_at(&s.five_hour),
        (_, Status::Stale) => None,
        _ => Some(five_hour.num.clone()),
    }
    .unwrap_or_else(|| NO_NUMBER.into());

    PanelView {
        five_hour,
        seven_day,
        footer,
        tooltip,
        menu_title,
    }
}

pub(crate) fn limit_name(kind: WindowKind) -> &'static str {
    match kind {
        WindowKind::FiveHour => "每 5 小時",
        WindowKind::SevenDay => "每週",
    }
}

fn limit<Tz: TimeZone>(
    kind: WindowKind,
    r: Option<&Reading>,
    st: Status,
    clock: &Clock<Tz>,
) -> LimitView {
    let rule = match kind {
        WindowKind::FiveHour => "從第一則訊息起算",
        WindowKind::SevenDay => "所有模型合計，固定時間重置",
    };
    let mut v = LimitView {
        name: limit_name(kind).into(),
        rule: rule.into(),
        num: NO_NUMBER.into(),
        used_pct: None,
        time_pct: None,
        reset: "還沒有資料".into(),
        note: String::new(),
        tone: Tone::Empty,
    };
    let Some(r) = r else { return v };

    let used = shown_percent(r.used);
    if st == Status::Reset {
        v.reset = format!("這一輪已在 {} 重置", clock.when(r.resets_at));
        v.note = format!("重置前最後讀到 {used}%");
        return v;
    }

    let time = (elapsed_secs(kind, r) as f64 / kind.length_secs() as f64 * 100.0).round() as u8;
    let verb = if st == Status::Spent {
        "恢復"
    } else {
        "重置"
    };
    v.num = format!("{used}%");
    v.used_pct = Some(used);
    v.time_pct = Some(time);
    v.reset = format!(
        "{} {verb}，還有{}",
        clock.when(r.resets_at),
        countdown(r.resets_at - clock.now)
    );
    (v.tone, v.note) = match st {
        Status::Spent => (Tone::Orange, "已用完，恢復前無法使用".into()),
        Status::Stale => (
            Tone::Grey,
            format!("{} 的數字，之後可能又用了一些", clock.when(r.seen_at)),
        ),
        Status::JustStarted => (Tone::Blue, "剛開始，還看不出速度".into()),
        Status::Fast { runs_out_at } if runs_out_at <= clock.now => {
            (Tone::Orange, format!("時間才過 {time}%，現在可能已經用完"))
        }
        Status::Fast { runs_out_at } => (
            Tone::Orange,
            format!(
                "時間才過 {time}%，約 {} 就會用完",
                clock.nearest_minute(runs_out_at)
            ),
        ),
        Status::Fine | Status::NoData | Status::Reset => {
            (Tone::Blue, format!("時間過了 {time}%，撐得到重置"))
        }
    };
    v
}

/// 四捨五入；還沒用完就不顯示成 100%。
pub(crate) fn shown_percent(used: f64) -> u8 {
    let rounded = used.round() as u8;
    if used < 100.0 {
        rounded.min(99)
    } else {
        100
    }
}

pub(crate) struct Clock<'a, Tz: TimeZone> {
    pub(crate) now: i64,
    pub(crate) tz: &'a Tz,
}

impl<Tz: TimeZone> Clock<'_, Tz> {
    fn local(&self, t: i64) -> DateTime<Tz> {
        // 超出範圍的時間只可能來自損壞的資料，退回 1970 年而不是中止程式。
        DateTime::from_timestamp(t, 0)
            .unwrap_or_default()
            .with_timezone(self.tz)
    }

    pub(crate) fn nearest_minute(&self, t: i64) -> String {
        self.when(t + 30)
    }

    /// 今天只寫時間，其他日子加上日期：「16:30」、「1/4（一）09:00」。
    pub(crate) fn when(&self, t: i64) -> String {
        let (d, today) = (self.local(t), self.local(self.now));
        let time = format!("{:02}:{:02}", d.hour(), d.minute());
        if d.num_days_from_ce() == today.num_days_from_ce() {
            return time;
        }
        let weekday =
            ["一", "二", "三", "四", "五", "六", "日"][d.weekday().num_days_from_monday() as usize];
        format!("{}/{}（{weekday}）{time}", d.month(), d.day())
    }
}

/// 前面含一個空格，接在「還有」後面：「 2 小時 10 分」、「不到 1 分」。
fn countdown(secs: i64) -> String {
    let (days, hours, minutes) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => "不到 1 分".into(),
        (0, 0, m) => format!(" {m} 分"),
        (0, h, 0) => format!(" {h} 小時"),
        (0, h, m) => format!(" {h} 小時 {m} 分"),
        (d, 0, _) => format!(" {d} 天"),
        (d, h, _) => format!(" {d} 天 {h} 小時"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Reading;
    use chrono::FixedOffset;

    const NOW: i64 = 1_798_698_000; // 2026-12-31 14:20（UTC+8，星期四）
    const MIN: i64 = 60;
    const HOUR: i64 = 3_600;
    const WEEK_RESET: i64 = NOW + 90 * HOUR + 40 * MIN; // 2027-01-04 09:00（星期一）

    fn at(used: f64, resets_at: i64, seen_at: i64) -> Option<Reading> {
        Some(Reading {
            used,
            resets_at,
            seen_at,
            session_id: "a".into(),
        })
    }

    fn show_at(five_hour: Option<Reading>, seven_day: Option<Reading>, now: i64) -> PanelView {
        panel(
            &Snapshot {
                five_hour,
                seven_day,
            },
            now,
            &FixedOffset::east_opt(8 * 3_600).unwrap(),
        )
    }

    fn show(five_hour: Option<Reading>, seven_day: Option<Reading>) -> PanelView {
        show_at(five_hour, seven_day, NOW)
    }

    fn week() -> Option<Reading> {
        at(41.0, WEEK_RESET, NOW)
    }

    #[test]
    fn normal() {
        let v = show(at(38.0, NOW + 130 * MIN, NOW), week());
        assert_eq!(
            v.five_hour,
            LimitView {
                name: "每 5 小時".into(),
                rule: "從第一則訊息起算".into(),
                num: "38%".into(),
                used_pct: Some(38),
                time_pct: Some(57),
                reset: "16:30 重置，還有 2 小時 10 分".into(),
                note: "時間過了 57%，撐得到重置".into(),
                tone: Tone::Blue,
            }
        );
        assert_eq!(
            v.seven_day,
            LimitView {
                name: "每週".into(),
                rule: "所有模型合計，固定時間重置".into(),
                num: "41%".into(),
                used_pct: Some(41),
                time_pct: Some(46),
                reset: "1/4（一）09:00 重置，還有 3 天 18 小時".into(),
                note: "時間過了 46%，撐得到重置".into(),
                tone: Tone::Blue,
            }
        );
        assert_eq!(v.footer, "14:20 由 Claude Code 更新");
        assert_eq!(v.tooltip, "5 小時 38%，每週 41%");
        assert_eq!(v.menu_title, "38%");
    }

    #[test]
    fn fast() {
        let v = show(at(84.0, NOW + 108 * MIN, NOW), week());
        assert_eq!(v.five_hour.reset, "16:08 重置，還有 1 小時 48 分");
        assert_eq!(v.five_hour.note, "時間才過 64%，約 14:57 就會用完");
        assert_eq!(v.five_hour.tone, Tone::Orange);
        assert_eq!(v.menu_title, "84%");
        assert_eq!(v.tooltip, "5 小時 84%，約 14:57 用完");
    }

    #[test]
    fn fast_after_projected_time_does_not_promise_the_future() {
        // 14:20 讀到 98%，預估 14:23 用完，而現在是 14:40：讀數還不算過時，但預估時間已經過了。
        let v = show_at(at(98.0, NOW + 108 * MIN, NOW), week(), NOW + 20 * MIN);
        assert_eq!(v.five_hour.note, "時間才過 64%，現在可能已經用完");
    }

    #[test]
    fn spent() {
        let v = show(at(100.0, NOW + 108 * MIN, NOW), week());
        assert_eq!(v.five_hour.num, "100%");
        assert_eq!(v.five_hour.reset, "16:08 恢復，還有 1 小時 48 分");
        assert_eq!(v.five_hour.note, "已用完，恢復前無法使用");
        assert_eq!(v.five_hour.tone, Tone::Orange);
        assert_eq!(v.menu_title, "16:08 恢復");
        assert_eq!(v.tooltip, "5 小時已用完，16:08 恢復");
    }

    #[test]
    fn almost_spent_is_not_shown_as_100() {
        assert_eq!(
            show(at(99.7, NOW + 108 * MIN, NOW), week()).five_hour.num,
            "99%"
        );
    }

    #[test]
    fn reset() {
        let v = show(
            at(62.0, NOW - 70 * MIN, NOW - 75 * MIN),
            at(40.0, WEEK_RESET, NOW - 195 * MIN),
        );
        assert_eq!(v.five_hour.num, "–");
        assert_eq!(v.five_hour.used_pct, None);
        assert_eq!(v.five_hour.time_pct, None);
        assert_eq!(v.five_hour.reset, "這一輪已在 13:10 重置");
        assert_eq!(v.five_hour.note, "重置前最後讀到 62%");
        assert_eq!(v.five_hour.tone, Tone::Empty);
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn stale() {
        let v = show(
            at(62.0, NOW - 70 * MIN, NOW - 75 * MIN),
            at(40.0, WEEK_RESET, NOW - 195 * MIN),
        );
        assert_eq!(v.seven_day.num, "40%");
        assert_eq!(v.seven_day.reset, "1/4（一）09:00 重置，還有 3 天 18 小時");
        assert_eq!(v.seven_day.note, "11:05 的數字，之後可能又用了一些");
        assert_eq!(v.seven_day.tone, Tone::Grey);
        assert_eq!(v.footer, "開啟 Claude Code 並送出訊息，就會更新");
        assert_eq!(v.tooltip, "5 小時 –，每週 40%（11:05 的數字）");
    }

    #[test]
    fn stale_from_another_day_shows_the_date() {
        let v = show(None, at(40.0, WEEK_RESET, NOW - 24 * HOUR));
        assert_eq!(
            v.seven_day.note,
            "12/30（三）14:20 的數字，之後可能又用了一些"
        );
    }

    #[test]
    fn stale_five_hour_number_is_not_in_the_menu_bar() {
        let v = show(at(38.0, NOW + 130 * MIN, NOW - 31 * MIN), week());
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn just_started() {
        let v = show(at(2.0, NOW + 295 * MIN, NOW), week());
        assert_eq!(v.five_hour.note, "剛開始，還看不出速度");
        assert_eq!(v.five_hour.tone, Tone::Blue);
    }

    #[test]
    fn no_data() {
        let v = show(None, None);
        assert_eq!(v.five_hour.num, "–");
        assert_eq!(v.five_hour.reset, "還沒有資料");
        assert_eq!(v.five_hour.note, "");
        assert_eq!(v.five_hour.tone, Tone::Empty);
        assert_eq!(v.footer, "在 Claude Code 送出一則訊息就會出現數字");
        assert_eq!(v.tooltip, "5 小時 –，每週 –");
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn footer_uses_latest_reading() {
        let v = show(at(38.0, NOW + 130 * MIN, NOW - 10 * MIN), week());
        assert_eq!(v.footer, "14:20 由 Claude Code 更新");
    }

    #[test]
    fn spent_week_explains_the_five_hour_limit() {
        let v = show(at(38.0, NOW + 130 * MIN, NOW), at(100.0, WEEK_RESET, NOW));
        assert_eq!(v.five_hour.note, "每週額度已用完，要等每週重置");
        assert_eq!(v.seven_day.reset, "1/4（一）09:00 恢復，還有 3 天 18 小時");
        // 每週用完時，5 小時的數字沒有意義，選單列改為每週的恢復時間。
        assert_eq!(v.menu_title, "1/4（一）09:00 恢復");
        assert_eq!(v.tooltip, "每週已用完，1/4（一）09:00 恢復");
    }

    #[test]
    fn tooltip_warns_about_a_fast_week() {
        // 每週過了 46%、用了 80%：77.33 ÷ 0.8 ＝ 96.67 小時，也就是 19 小時 20 分後用完。
        let v = show(at(38.0, NOW + 130 * MIN, NOW), at(80.0, WEEK_RESET, NOW));
        assert_eq!(v.tooltip, "每週 80%，約 1/1（五）09:40 用完");
    }

    #[test]
    fn countdown_wording() {
        let left = |secs| show(at(38.0, NOW + secs, NOW), week()).five_hour.reset;
        assert_eq!(left(4 * HOUR), "18:20 重置，還有 4 小時");
        assert_eq!(left(9 * MIN), "14:29 重置，還有 9 分");
        assert_eq!(left(59), "14:20 重置，還有不到 1 分");
        let week_left = |secs| show(None, at(41.0, NOW + secs, NOW)).seven_day.reset;
        assert_eq!(
            week_left(48 * HOUR + 5 * MIN),
            "1/2（六）14:25 重置，還有 2 天"
        );
    }
}
