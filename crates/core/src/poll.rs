//! 決定什麼時候該再向 Codex 或 AGY 查詢一次。

use crate::tool::ReadError;

/// 平常的間隔。每次查詢都要啟動一個程式，不適合太頻繁。
const EVERY_SECS: i64 = 300;
/// 連續失敗時，間隔最長到這裡。
const LONGEST_SECS: i64 = 3_600;
/// 任何情況下，兩次查詢至少相隔這麼久。
const SHORTEST_SECS: i64 = 60;

/// 為什麼現在要查詢。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 使用者剛打開小視窗，正在等數字。
    Asked,
    /// 時間到了，沒有人在等。
    Schedule,
}

#[derive(Debug, Clone, Default)]
pub struct Poll {
    last_try: Option<i64>,
    /// 時間到了但決定不查詢，例如 WSL 沒有在執行。
    skipped: Option<i64>,
    failures: u32,
    /// 需要使用者登入：不再自動讀取，否則 AGY 可能一直打開瀏覽器。
    paused: bool,
}

impl Poll {
    /// `asked_at` 是最近一次打開小視窗的時間，`reset_at` 是最近一次有額度重置的時間。
    pub fn why(&self, now: i64, asked_at: i64, reset_at: Option<i64>) -> Option<Why> {
        let within =
            |since: Option<i64>, secs| since.is_some_and(|t| (0..secs).contains(&(now - t)));
        if self.paused || within(self.last_try, SHORTEST_SECS) {
            return None;
        }
        if asked_at > self.last_try.unwrap_or(0) {
            return Some(Why::Asked);
        }
        if within(self.skipped, EVERY_SECS) {
            return None;
        }
        let every = (EVERY_SECS << self.failures.min(4)).min(LONGEST_SECS);
        let just_reset = self
            .last_try
            .zip(reset_at)
            .is_some_and(|(last, reset)| last < reset + EVERY_SECS);
        // 還沒查過，或電腦的時間被往回調，也都算時間到了。
        (!within(self.last_try, every) || just_reset).then_some(Why::Schedule)
    }

    /// 時間到了，但這次不查詢。下次時間到，或使用者打開小視窗時再說。
    pub fn skip(&mut self, now: i64) {
        self.skipped = Some(now);
    }

    pub fn record(&mut self, now: i64, error: Option<&ReadError>) {
        self.last_try = Some(now);
        self.skipped = None;
        self.failures = match error {
            Some(_) => self.failures.saturating_add(1),
            None => 0,
        };
        self.paused = error == Some(&ReadError::SignedOut);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_798_698_000;
    const MIN: i64 = 60;

    fn after(results: &[Option<ReadError>]) -> Poll {
        let mut p = Poll::default();
        for r in results {
            p.record(T, r.as_ref());
        }
        p
    }

    impl Poll {
        fn due(&self, now: i64, asked_at: i64, reset_at: Option<i64>) -> bool {
            self.why(now, asked_at, reset_at).is_some()
        }
    }

    #[test]
    fn first_time_is_immediate_then_every_five_minutes() {
        assert!(Poll::default().due(T, 0, None));
        let p = after(&[None]);
        assert!(!p.due(T + 5 * MIN - 1, 0, None));
        assert!(p.due(T + 5 * MIN, 0, None));
    }

    #[test]
    fn opening_the_window_refreshes_but_not_more_than_once_a_minute() {
        let p = after(&[None]);
        assert!(!p.due(T + 59, T + 30, None));
        assert!(p.due(T + 60, T + 30, None));
        assert!(!p.due(T + 60, T - 1, None)); // 上次讀取之前就打開的不算
    }

    #[test]
    fn reads_again_right_after_a_reset() {
        let p = after(&[None]);
        assert!(p.due(T + 90, 0, Some(T + 80)));
        assert!(!p.due(T + 30, 0, Some(T + 20)));
        // 重置很久之後仍收到舊的重置時間，就回到平常的間隔。
        assert!(!p.due(T + 90, 0, Some(T - 10 * MIN)));
    }

    #[test]
    fn failures_back_off_up_to_an_hour() {
        let failed = Some(ReadError::Timeout);
        let wait = |n: usize| {
            let p = after(&vec![failed.clone(); n]);
            (0..=120).find(|m| p.due(T + m * MIN, 0, None)).unwrap()
        };
        assert_eq!([1, 2, 3, 4, 5, 40].map(wait), [10, 20, 40, 60, 60, 60]);
        assert!(!after(&[failed.clone(), None]).due(T + 4 * MIN, 0, None));
        assert!(after(&[failed, None]).due(T + 5 * MIN, 0, None));
    }

    #[test]
    fn signed_out_stops_until_reconnected() {
        let mut p = after(&[Some(ReadError::SignedOut)]);
        assert!(!p.due(T + 10_000 * MIN, T + 9_999 * MIN, Some(T + 1)));
        p.record(T, None);
        assert!(p.due(T + 5 * MIN, 0, None));
    }

    #[test]
    fn clock_moved_back_does_not_block_reading() {
        assert!(after(&[None]).due(T - 60 * MIN, 0, None));
    }

    #[test]
    fn tells_whether_the_user_is_waiting() {
        let p = after(&[None]);
        assert_eq!(p.why(T + 90, T + 30, None), Some(Why::Asked));
        assert_eq!(p.why(T + 400, T - 1, None), Some(Why::Schedule));
        assert_eq!(p.why(T + 90, 0, Some(T + 80)), Some(Why::Schedule));
        assert_eq!(Poll::default().why(T, 0, None), Some(Why::Schedule));
        assert_eq!(Poll::default().why(T, T - 5, None), Some(Why::Asked));
    }

    #[test]
    fn skipping_waits_but_the_user_does_not() {
        // WSL 沒有在執行，這次不讀。
        let mut p = after(&[None]);
        p.skip(T + 300);
        assert_eq!(p.why(T + 302, 0, None), None);
        assert_eq!(p.why(T + 302, T + 301, None), Some(Why::Asked));
        assert_eq!(p.why(T + 600, 0, None), Some(Why::Schedule));

        let mut p = Poll::default();
        p.skip(T);
        assert_eq!(p.why(T + 2, 0, None), None);
        assert_eq!(p.why(T + 2, T + 1, None), Some(Why::Asked));
    }
}
