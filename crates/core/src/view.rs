//! 把讀數變成小視窗、滑鼠提示與選單列要顯示的文字。

use crate::status::{elapsed_secs, status, Status};
use crate::tool::{Pool, Tool};
use crate::usage::{Reading, Snapshot, WindowKind};
use chrono::{DateTime, Datelike, TimeZone, Timelike};
use serde::Serialize;

/// 長條的顏色，只看剩下多少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Green,
    Orange,
    Red,
    /// 過時的數字。
    Grey,
    /// 沒有可用的數字，畫成空心。
    Empty,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LimitView {
    pub name: String,
    pub rule: String,
    pub num: String,
    pub left_pct: Option<u8>,
    pub time_left_pct: Option<u8>,
    pub reset: String,
    /// 只有一行空間時，代替 `reset` 與 `note`。
    pub brief: String,
    pub note: String,
    pub tone: Tone,
    /// `note` 是不是警告。
    pub warn: bool,
}

/// AGY 的一組模型，每份額度只占一行。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroupView {
    pub name: &'static str,
    pub limits: Vec<LimitView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolView {
    pub tool: Tool,
    pub title: &'static str,
    pub plan: Option<String>,
    pub limits: Vec<LimitView>,
    pub groups: Vec<GroupView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PanelView {
    /// 只有連接成功的工具，由上往下。
    pub tools: Vec<ToolView>,
    pub footer: String,
    /// Windows 滑鼠滑過圖示時的提示。
    #[serde(skip)]
    pub tooltip: String,
    /// Mac 選單列圖示旁的文字。
    #[serde(skip)]
    pub menu_title: String,
    /// 圖示左右兩條代表的額度：第一個已連接的工具的 5 小時與每週。
    #[serde(skip)]
    pub lead: [Option<LimitView>; 2],
}

/// 一個已連接的工具目前的資料。
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub tool: Tool,
    pub plan: Option<String>,
    pub pools: Vec<(Pool, Snapshot)>,
    /// 最近一次讀取失敗的原因。
    pub trouble: Option<String>,
    /// 工具裝在哪裡。只有一個位置可選時是 `None`。
    pub place: Option<String>,
}

const NO_NUMBER: &str = "–";

/// `sources` 要照顯示順序排好。
pub fn panel<Tz: TimeZone>(sources: &[Source], now: i64, tz: &Tz) -> PanelView {
    let clock = Clock { now, tz };
    let mut tools = Vec::new();
    let mut lead = None;
    for source in sources {
        let mut view = ToolView {
            tool: source.tool,
            title: source.tool.title(),
            plan: match source.tool {
                // Claude Code 不提供方案名稱，而目前只支援 Pro。
                Tool::Claude => Some("Pro".into()),
                _ => source.plan.clone(),
            },
            limits: Vec::new(),
            groups: Vec::new(),
        };
        for (pool, snapshot) in &source.pools {
            let entries = entries(*pool, snapshot, &clock);
            let limits = entries.iter().map(|e| e.view.clone()).collect();
            match group_name(*pool) {
                Some(name) => view.groups.push(GroupView { name, limits }),
                None => view.limits = limits,
            }
            lead.get_or_insert((*pool, entries));
        }
        tools.push(view);
    }

    let (tooltip, menu_title, lead) = match lead {
        None => (
            "AI 額度監控：沒有已連接的工具".into(),
            NO_NUMBER.into(),
            [None, None],
        ),
        Some((pool, entries)) => (
            format!("{} {}", pool.label(), summary(&entries, &clock)),
            menu_title(&entries, &clock),
            WindowKind::ALL.map(|kind| {
                let entry = entries.iter().find(|e| e.kind == kind);
                entry.map(|e| e.view.clone())
            }),
        ),
    };
    PanelView {
        tools,
        footer: footer(sources, &clock),
        tooltip,
        menu_title,
        lead,
    }
}

/// 一份額度的讀數、狀態與畫面。
struct Entry<'a> {
    kind: WindowKind,
    reading: Option<&'a Reading>,
    status: Status,
    view: LimitView,
}

fn entries<'a, Tz: TimeZone>(
    pool: Pool,
    snapshot: &'a Snapshot,
    clock: &Clock<Tz>,
) -> Vec<Entry<'a>> {
    let mut entries: Vec<Entry> = WindowKind::ALL
        .into_iter()
        // Claude 一定有兩份額度，還沒收到也要留位置。其他工具沒有提供的就不顯示。
        .filter(|kind| pool == Pool::Claude || snapshot.get(*kind).is_some())
        .map(|kind| {
            let reading = snapshot.get(kind);
            let status = status(kind, reading, clock.now);
            Entry {
                kind,
                reading,
                status,
                view: limit(pool, kind, reading, status, clock),
            }
        })
        .collect();
    if let [five, week] = &mut entries[..] {
        if week.status == Status::Spent {
            five.view.note = "每週額度已用完，要等每週重置".into();
            five.view.brief = "要等每週重置".into();
        }
    }
    entries
}

fn group_name(pool: Pool) -> Option<&'static str> {
    match pool {
        Pool::Claude | Pool::Codex => None,
        Pool::AgyGemini => Some("Gemini 模型"),
        Pool::AgyOther => Some("Claude / GPT 模型"),
    }
}

/// 滑鼠提示：先說已經用完的，再說快用完的，每週優先於 5 小時。
fn summary<Tz: TimeZone>(entries: &[Entry], clock: &Clock<Tz>) -> String {
    let spent = entries.iter().rev().find_map(|e| {
        let back = back_at(e, clock)?;
        Some(format!("{}已用完，{back}", short_name(e.kind)))
    });
    let fast = entries.iter().find_map(|e| match e.status {
        Status::Fast { runs_out_at } if runs_out_at > clock.now => Some(format!(
            "{}{}，約 {} 用完",
            short_name(e.kind),
            e.view.num,
            clock.nearest_minute(runs_out_at)
        )),
        _ => None,
    });
    spent.or(fast).unwrap_or_else(|| {
        let each = entries.iter().map(|e| {
            let space = if e.view.num == NO_NUMBER { " " } else { "" };
            let seen = match (e.status, e.reading) {
                (Status::Stale, Some(r)) => format!("（{} 的數字）", clock.when(r.seen_at)),
                _ => String::new(),
            };
            format!("{}{space}{}{seen}", short_name(e.kind), e.view.num)
        });
        each.collect::<Vec<_>>().join("，")
    })
}

fn menu_title<Tz: TimeZone>(entries: &[Entry], clock: &Clock<Tz>) -> String {
    let spent = entries.iter().rev().find_map(|e| back_at(e, clock));
    let first = entries.first().filter(|e| e.status != Status::Stale);
    spent
        .or(first.map(|e| e.view.num.clone()))
        .unwrap_or_else(|| NO_NUMBER.into())
}

/// 已用完的額度什麼時候恢復。不知道時間，或沒有用完時是 `None`。
fn back_at<Tz: TimeZone>(e: &Entry, clock: &Clock<Tz>) -> Option<String> {
    let resets_at = e.reading.map(|r| r.resets_at).filter(|t| *t > 0)?;
    (e.status == Status::Spent).then(|| format!("{} 恢復", clock.when(resets_at)))
}

/// 每行一件事：先說需要使用者處理的，最後是更新時間。
fn footer<Tz: TimeZone>(sources: &[Source], clock: &Clock<Tz>) -> String {
    let mut lines = Vec::new();
    let mut updated = Vec::new();
    for source in sources {
        let readings = || {
            let all = source
                .pools
                .iter()
                .flat_map(|(_, snapshot)| WindowKind::ALL.map(|kind| (kind, snapshot.get(kind))));
            all.filter_map(|(kind, r)| Some((kind, r?)))
        };
        let last_seen = readings().map(|(_, r)| r.seen_at).max();
        let outdated = readings().any(|(kind, r)| {
            matches!(
                status(kind, Some(r), clock.now),
                Status::Reset | Status::Stale
            )
        });
        if source.tool == Tool::Claude && last_seen.is_none() {
            lines.push(match &source.place {
                None => "在 Claude Code 送出一則訊息就會出現數字".into(),
                // 兩邊都裝了 Claude Code 時，可能連到平常沒在用的那一個。
                Some(place) => {
                    let gap = if place.is_ascii() { " " } else { "" };
                    format!(
                        "在 {place}{gap}的 Claude Code 送出一則訊息就會出現數字。\n\
                     如果你用的不是這一個，請在設定取消勾選 Claude，再重新連接。"
                    )
                }
            });
        } else if source.tool == Tool::Claude && outdated {
            lines.push("開啟 Claude Code 並送出訊息，就會更新".into());
        } else {
            lines.extend(source.trouble.clone());
            updated.extend(last_seen.map(|t| (source.tool.cli(), clock.when(t))));
        }
    }
    if let Some((_, first)) = updated.first() {
        lines.push(if updated.iter().all(|(_, time)| time == first) {
            let names: Vec<_> = updated.iter().map(|(cli, _)| *cli).collect();
            format!("{first} 由 {} 更新", names.join("、"))
        } else {
            let each: Vec<_> = updated.iter().map(|(c, t)| format!("{c} {t}")).collect();
            format!("更新時間：{}", each.join("、"))
        });
    }
    lines.join("\n")
}

fn short_name(kind: WindowKind) -> &'static str {
    match kind {
        WindowKind::FiveHour => "5 小時",
        WindowKind::SevenDay => "每週",
    }
}

fn rule(pool: Pool, kind: WindowKind) -> &'static str {
    match (pool, kind) {
        (Pool::Claude, WindowKind::FiveHour) => "從第一則訊息起算",
        (Pool::Claude, WindowKind::SevenDay) => "所有模型合計，固定時間重置",
        (Pool::Codex, WindowKind::FiveHour) => "起算時刻官方未公布",
        (Pool::Codex, WindowKind::SevenDay) => "和 ChatGPT 共用",
        (Pool::AgyGemini | Pool::AgyOther, _) => "",
    }
}

fn limit<Tz: TimeZone>(
    pool: Pool,
    kind: WindowKind,
    r: Option<&Reading>,
    st: Status,
    clock: &Clock<Tz>,
) -> LimitView {
    let name = match group_name(pool) {
        Some(_) => short_name(kind),
        None => limit_name(kind),
    };
    let mut v = LimitView {
        name: name.into(),
        rule: rule(pool, kind).into(),
        num: NO_NUMBER.into(),
        left_pct: None,
        time_left_pct: None,
        reset: "還沒有資料".into(),
        brief: "還沒有資料".into(),
        note: String::new(),
        tone: Tone::Empty,
        warn: false,
    };
    let Some(r) = r else { return v };

    let left = 100 - shown_percent(r.used);
    if st == Status::Reset {
        v.reset = format!("這一輪已在 {} 重置", clock.when(r.resets_at));
        v.brief = v.reset.clone();
        v.note = format!("重置前最後讀到剩 {left}%");
        return v;
    }

    v.num = format!("剩 {left}%");
    v.left_pct = Some(left);
    v.tone = match left {
        _ if st == Status::Stale => Tone::Grey,
        0..20 => Tone::Red,
        20..=50 => Tone::Orange,
        _ => Tone::Green,
    };
    let time = (elapsed_secs(kind, r) as f64 / kind.length_secs() as f64 * 100.0).round() as u8;
    if r.resets_at > 0 {
        let verb = if st == Status::Spent {
            "恢復"
        } else {
            "重置"
        };
        let wait = countdown(r.resets_at - clock.now);
        v.time_left_pct = Some(100 - time);
        v.reset = format!("{} {verb}，還有{wait}", clock.when(r.resets_at));
        v.brief = format!("{}後{verb}", wait.trim_start());
    } else {
        v.reset = if left == 100 {
            "還沒開始計時".into()
        } else {
            "沒有提供重置時間".into()
        };
        v.brief = v.reset.clone();
    }
    (v.warn, v.note) = match st {
        Status::Spent => (true, "已用完，恢復前無法使用".into()),
        Status::Stale => {
            let seen = clock.when(r.seen_at);
            v.brief = format!("{seen} 的數字");
            (false, format!("{seen} 的數字，之後可能又用了一些"))
        }
        Status::NotStarted if left == 100 => (false, "開始使用後才會計時".into()),
        Status::NotStarted => (false, String::new()),
        Status::JustStarted => (false, "剛開始，還看不出速度".into()),
        Status::Fast { runs_out_at } if runs_out_at <= clock.now => {
            (true, format!("時間才過 {time}%，現在可能已經用完"))
        }
        Status::Fast { runs_out_at } => {
            let runs_out = clock.nearest_minute(runs_out_at);
            (true, format!("時間才過 {time}%，約 {runs_out} 就會用完"))
        }
        Status::Fine | Status::NoData | Status::Reset => {
            (false, format!("時間過了 {time}%，撐得到重置"))
        }
    };
    v
}

pub(crate) fn limit_name(kind: WindowKind) -> &'static str {
    match kind {
        WindowKind::FiveHour => "每 5 小時",
        WindowKind::SevenDay => "每週",
    }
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

    fn week() -> Option<Reading> {
        at(41.0, WEEK_RESET, NOW)
    }

    fn snap(five_hour: Option<Reading>, seven_day: Option<Reading>) -> Snapshot {
        Snapshot {
            five_hour,
            seven_day,
        }
    }

    fn source(tool: Tool, pools: Vec<(Pool, Snapshot)>) -> Source {
        Source {
            tool,
            plan: None,
            pools,
            trouble: None,
            place: None,
        }
    }

    fn view_at(sources: &[Source], now: i64) -> PanelView {
        panel(sources, now, &FixedOffset::east_opt(8 * 3_600).unwrap())
    }

    /// 只連接 Claude 時的畫面，以及它的兩份額度。
    fn show_at(
        five_hour: Option<Reading>,
        seven_day: Option<Reading>,
        now: i64,
    ) -> (PanelView, LimitView, LimitView) {
        let claude = source(
            Tool::Claude,
            vec![(Pool::Claude, snap(five_hour, seven_day))],
        );
        let v = view_at(&[claude], now);
        let [five, week] = v.tools[0].limits.clone().try_into().unwrap();
        (v, five, week)
    }

    fn show(
        five_hour: Option<Reading>,
        seven_day: Option<Reading>,
    ) -> (PanelView, LimitView, LimitView) {
        show_at(five_hour, seven_day, NOW)
    }

    #[test]
    fn normal() {
        let (v, five, seven) = show(at(38.0, NOW + 130 * MIN, NOW), week());
        assert_eq!(
            five,
            LimitView {
                name: "每 5 小時".into(),
                rule: "從第一則訊息起算".into(),
                num: "剩 62%".into(),
                left_pct: Some(62),
                time_left_pct: Some(43),
                reset: "16:30 重置，還有 2 小時 10 分".into(),
                brief: "2 小時 10 分後重置".into(),
                note: "時間過了 57%，撐得到重置".into(),
                tone: Tone::Green,
                warn: false,
            }
        );
        assert_eq!(
            seven,
            LimitView {
                name: "每週".into(),
                rule: "所有模型合計，固定時間重置".into(),
                num: "剩 59%".into(),
                left_pct: Some(59),
                time_left_pct: Some(54),
                reset: "1/4（一）09:00 重置，還有 3 天 18 小時".into(),
                brief: "3 天 18 小時後重置".into(),
                note: "時間過了 46%，撐得到重置".into(),
                tone: Tone::Green,
                warn: false,
            }
        );
        assert_eq!(v.tools[0].title, "Claude");
        assert_eq!(v.tools[0].plan.as_deref(), Some("Pro"));
        assert_eq!(v.footer, "14:20 由 Claude Code 更新");
        assert_eq!(v.tooltip, "Claude 5 小時剩 62%，每週剩 59%");
        assert_eq!(v.menu_title, "剩 62%");
    }

    #[test]
    fn colour_depends_only_on_what_is_left() {
        let tone = |used| show(at(used, NOW + 130 * MIN, NOW), week()).1.tone;
        assert_eq!(tone(0.0), Tone::Green);
        assert_eq!(tone(49.4), Tone::Green); // 剩 51%
        assert_eq!(tone(50.0), Tone::Orange);
        assert_eq!(tone(80.0), Tone::Orange); // 剩 20%
        assert_eq!(tone(81.0), Tone::Red);
        assert_eq!(tone(100.0), Tone::Red);
    }

    #[test]
    fn fast() {
        let (v, five, _) = show(at(84.0, NOW + 108 * MIN, NOW), week());
        assert_eq!(five.num, "剩 16%");
        assert_eq!(five.reset, "16:08 重置，還有 1 小時 48 分");
        assert_eq!(five.note, "時間才過 64%，約 14:57 就會用完");
        assert!(five.warn);
        assert_eq!(v.menu_title, "剩 16%");
        assert_eq!(v.tooltip, "Claude 5 小時剩 16%，約 14:57 用完");
    }

    #[test]
    fn fast_after_projected_time_does_not_promise_the_future() {
        // 14:20 讀到 98%，預估 14:23 用完，而現在是 14:40：讀數還不算過時，但預估時間已經過了。
        let (_, five, _) = show_at(at(98.0, NOW + 108 * MIN, NOW), week(), NOW + 20 * MIN);
        assert_eq!(five.note, "時間才過 64%，現在可能已經用完");
    }

    #[test]
    fn spent() {
        let (v, five, _) = show(at(100.0, NOW + 108 * MIN, NOW), week());
        assert_eq!(five.num, "剩 0%");
        assert_eq!(five.reset, "16:08 恢復，還有 1 小時 48 分");
        assert_eq!(five.brief, "1 小時 48 分後恢復");
        assert_eq!(five.note, "已用完，恢復前無法使用");
        assert!(five.warn);
        assert_eq!(v.menu_title, "16:08 恢復");
        assert_eq!(v.tooltip, "Claude 5 小時已用完，16:08 恢復");
    }

    #[test]
    fn almost_spent_is_not_shown_as_0() {
        let (_, five, _) = show(at(99.7, NOW + 108 * MIN, NOW), week());
        assert_eq!(five.num, "剩 1%");
    }

    #[test]
    fn reset() {
        let (v, five, _) = show(
            at(62.0, NOW - 70 * MIN, NOW - 75 * MIN),
            at(40.0, WEEK_RESET, NOW - 195 * MIN),
        );
        assert_eq!(five.num, "–");
        assert_eq!((five.left_pct, five.time_left_pct), (None, None));
        assert_eq!(five.reset, "這一輪已在 13:10 重置");
        assert_eq!(five.brief, "這一輪已在 13:10 重置");
        assert_eq!(five.note, "重置前最後讀到剩 38%");
        assert_eq!(five.tone, Tone::Empty);
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn stale() {
        let (v, _, seven) = show(
            at(62.0, NOW - 70 * MIN, NOW - 75 * MIN),
            at(40.0, WEEK_RESET, NOW - 195 * MIN),
        );
        assert_eq!(seven.num, "剩 60%");
        assert_eq!(seven.reset, "1/4（一）09:00 重置，還有 3 天 18 小時");
        assert_eq!(seven.brief, "11:05 的數字");
        assert_eq!(seven.note, "11:05 的數字，之後可能又用了一些");
        assert_eq!(seven.tone, Tone::Grey);
        assert_eq!(v.footer, "開啟 Claude Code 並送出訊息，就會更新");
        assert_eq!(v.tooltip, "Claude 5 小時 –，每週剩 60%（11:05 的數字）");
    }

    #[test]
    fn stale_from_another_day_shows_the_date() {
        let (_, _, seven) = show(None, at(40.0, WEEK_RESET, NOW - 24 * HOUR));
        assert_eq!(seven.note, "12/30（三）14:20 的數字，之後可能又用了一些");
    }

    #[test]
    fn stale_five_hour_number_is_not_in_the_menu_bar() {
        let (v, ..) = show(at(38.0, NOW + 130 * MIN, NOW - 31 * MIN), week());
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn just_started() {
        let (_, five, _) = show(at(2.0, NOW + 295 * MIN, NOW), week());
        assert_eq!(five.note, "剛開始，還看不出速度");
        assert!(!five.warn);
    }

    #[test]
    fn no_data() {
        let (v, five, _) = show(None, None);
        assert_eq!(five.num, "–");
        assert_eq!(five.reset, "還沒有資料");
        assert_eq!(five.note, "");
        assert_eq!(five.tone, Tone::Empty);
        assert_eq!(v.footer, "在 Claude Code 送出一則訊息就會出現數字");
        assert_eq!(v.tooltip, "Claude 5 小時 –，每週 –");
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn footer_uses_latest_reading() {
        let (v, ..) = show(at(38.0, NOW + 130 * MIN, NOW - 10 * MIN), week());
        assert_eq!(v.footer, "14:20 由 Claude Code 更新");
    }

    #[test]
    fn spent_week_explains_the_five_hour_limit() {
        let (v, five, seven) = show(at(38.0, NOW + 130 * MIN, NOW), at(100.0, WEEK_RESET, NOW));
        assert_eq!(five.note, "每週額度已用完，要等每週重置");
        assert_eq!(five.brief, "要等每週重置");
        assert_eq!(seven.reset, "1/4（一）09:00 恢復，還有 3 天 18 小時");
        // 每週用完時，5 小時的數字沒有意義，選單列改為每週的恢復時間。
        assert_eq!(v.menu_title, "1/4（一）09:00 恢復");
        assert_eq!(v.tooltip, "Claude 每週已用完，1/4（一）09:00 恢復");
    }

    #[test]
    fn tooltip_warns_about_a_fast_week() {
        // 每週過了 46%、用了 80%：77.33 ÷ 0.8 ＝ 96.67 小時，也就是 19 小時 20 分後用完。
        let (v, ..) = show(at(38.0, NOW + 130 * MIN, NOW), at(80.0, WEEK_RESET, NOW));
        assert_eq!(v.tooltip, "Claude 每週剩 20%，約 1/1（五）09:40 用完");
    }

    #[test]
    fn countdown_wording() {
        let left = |secs| show(at(38.0, NOW + secs, NOW), week()).1;
        assert_eq!(left(4 * HOUR).reset, "18:20 重置，還有 4 小時");
        assert_eq!(left(9 * MIN).reset, "14:29 重置，還有 9 分");
        assert_eq!(left(59).reset, "14:20 重置，還有不到 1 分");
        assert_eq!(left(59).brief, "不到 1 分後重置");
        let week_left = |secs| show(None, at(41.0, NOW + secs, NOW)).2.reset;
        assert_eq!(
            week_left(48 * HOUR + 5 * MIN),
            "1/2（六）14:25 重置，還有 2 天"
        );
    }

    fn three() -> [Source; 3] {
        let five = |used| at(used, NOW + 108 * MIN, NOW);
        let mut codex = source(Tool::Codex, vec![(Pool::Codex, snap(five(41.0), week()))]);
        codex.plan = Some("ChatGPT Plus".into());
        [
            source(Tool::Claude, vec![(Pool::Claude, snap(five(38.0), week()))]),
            codex,
            source(
                Tool::Agy,
                vec![
                    (Pool::AgyGemini, snap(five(22.0), week())),
                    (
                        Pool::AgyOther,
                        snap(at(0.0, 0, NOW), at(91.0, WEEK_RESET, NOW)),
                    ),
                ],
            ),
        ]
    }

    #[test]
    fn three_tools_in_order() {
        let v = view_at(&three(), NOW);
        let titles: Vec<_> = v
            .tools
            .iter()
            .map(|t| (t.title, t.plan.as_deref()))
            .collect();
        assert_eq!(
            titles,
            [
                ("Claude", Some("Pro")),
                ("Codex", Some("ChatGPT Plus")),
                ("Gemini（AGY）", None)
            ]
        );
        let rules: Vec<_> = v.tools[1].limits.iter().map(|l| l.rule.as_str()).collect();
        assert_eq!(rules, ["起算時刻官方未公布", "和 ChatGPT 共用"]);

        let agy = &v.tools[2];
        assert!(agy.limits.is_empty());
        let groups: Vec<_> = agy.groups.iter().map(|g| g.name).collect();
        assert_eq!(groups, ["Gemini 模型", "Claude / GPT 模型"]);
        let row = &agy.groups[1].limits[1];
        assert_eq!(
            (
                row.name.as_str(),
                row.num.as_str(),
                row.brief.as_str(),
                row.tone
            ),
            ("每週", "剩 9%", "3 天 18 小時後重置", Tone::Red)
        );
        assert_eq!(agy.groups[0].limits[0].name, "5 小時");
        assert_eq!(
            v.footer,
            "14:20 由 Claude Code、Codex CLI、Antigravity CLI 更新"
        );
    }

    #[test]
    fn unused_limit_has_no_countdown() {
        let v = view_at(&three(), NOW);
        let unused = &v.tools[2].groups[1].limits[0];
        assert_eq!(unused.num, "剩 100%");
        assert_eq!(unused.brief, "還沒開始計時");
        assert_eq!(unused.time_left_pct, None);
        assert_eq!(unused.tone, Tone::Green);

        // 用過了卻沒有重置時間，就照實說。
        let codex = source(
            Tool::Codex,
            vec![(Pool::Codex, snap(at(30.0, 0, NOW), at(100.0, 0, NOW)))],
        );
        let limits = &view_at(&[codex], NOW).tools[0].limits;
        assert_eq!(limits[0].reset, "沒有提供重置時間");
        assert_eq!((limits[1].num.as_str(), limits[1].warn), ("剩 0%", true));
        assert_eq!(limits[1].reset, "沒有提供重置時間");
    }

    #[test]
    fn missing_window_is_left_out_except_for_claude() {
        let codex = source(Tool::Codex, vec![(Pool::Codex, snap(None, week()))]);
        let v = view_at(&[codex], NOW);
        let names: Vec<_> = v.tools[0].limits.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["每週"]);
        assert_eq!(v.tooltip, "Codex 每週剩 59%");
        assert_eq!(v.menu_title, "剩 59%");
    }

    #[test]
    fn icon_shows_the_first_connected_tool() {
        let v = view_at(&three(), NOW);
        assert_eq!(v.lead[0].as_ref().unwrap().num, "剩 62%");
        let v = view_at(&three()[1..], NOW);
        assert_eq!(v.lead[0].as_ref().unwrap().num, "剩 59%");
        assert!(v.tooltip.starts_with("Codex "));
        let v = view_at(&three()[2..], NOW);
        assert_eq!(v.lead[0].as_ref().unwrap().num, "剩 78%");
        assert!(v.tooltip.starts_with("Gemini "));
    }

    #[test]
    fn nothing_connected() {
        let v = view_at(&[], NOW);
        assert!(v.tools.is_empty());
        assert_eq!(v.lead, [None, None]);
        assert_eq!(v.footer, "");
        assert_eq!(v.tooltip, "AI 額度監控：沒有已連接的工具");
        assert_eq!(v.menu_title, "–");
    }

    #[test]
    fn footer_lists_times_when_they_differ() {
        let mut sources = three();
        sources[1].pools[0].1 = snap(None, at(41.0, WEEK_RESET, NOW - 4 * MIN));
        assert_eq!(
            view_at(&sources, NOW).footer,
            "更新時間：Claude Code 14:20、Codex CLI 14:16、Antigravity CLI 14:20"
        );
    }

    #[test]
    fn waiting_says_which_claude_code_it_listens_to() {
        let mut claude = source(Tool::Claude, vec![(Pool::Claude, Snapshot::default())]);
        claude.place = Some("Windows".into());
        assert_eq!(
            view_at(&[claude], NOW).footer,
            "在 Windows 的 Claude Code 送出一則訊息就會出現數字。\n\
             如果你用的不是這一個，請在設定取消勾選 Claude，再重新連接。"
        );
        let mut claude = source(Tool::Claude, vec![(Pool::Claude, Snapshot::default())]);
        claude.place = Some("WSL（Ubuntu）".into());
        let footer = view_at(&[claude], NOW).footer;
        assert!(
            footer.starts_with("在 WSL（Ubuntu）的 Claude Code"),
            "{footer}"
        );
    }

    #[test]
    fn footer_explains_what_went_wrong() {
        let mut sources = three();
        sources[0].pools[0].1 = Snapshot::default();
        sources[1].trouble = Some("Codex CLI 太久沒有回應。".into());
        assert_eq!(
            view_at(&sources, NOW).footer,
            "在 Claude Code 送出一則訊息就會出現數字\n\
             Codex CLI 太久沒有回應。\n\
             14:20 由 Codex CLI、Antigravity CLI 更新"
        );
    }

    #[test]
    fn claude_waiting_for_a_new_round_after_a_poll_does_not_hide_others() {
        let mut sources = three();
        sources[0].pools[0].1 = snap(at(62.0, NOW - 70 * MIN, NOW - 75 * MIN), None);
        assert_eq!(
            view_at(&sources, NOW).footer,
            "開啟 Claude Code 並送出訊息，就會更新\n14:20 由 Codex CLI、Antigravity CLI 更新"
        );
    }
}
