//! 決定什麼時候該再向 Codex 或 AGY 查詢一次。

use crate::tool::ReadError;

/// 平常的間隔。每次查詢都要啟動一個程式，不適合太頻繁。
const EVERY_SECS: i64 = 300;
/// 連續失敗時，間隔最長到這裡。
const LONGEST_SECS: i64 = 3_600;
/// 任何情況下，兩次查詢至少相隔這麼久。
const SHORTEST_SECS: i64 = 60;

#[derive(Debug, Clone, Default)]
pub struct Poll {
    last_try: Option<i64>,
    failures: u32,
    /// 需要使用者登入：不再自動讀取，否則 AGY 可能一直打開瀏覽器。
    paused: bool,
}

impl Poll {
    /// `asked_at` 是最近一次打開小視窗的時間，`reset_at` 是最近一次有額度重置的時間。
    pub fn due(&self, now: i64, asked_at: i64, reset_at: Option<i64>) -> bool {
        if self.paused {
            return false;
        }
        let Some(last) = self.last_try else {
            return true;
        };
        let waited = now - last;
        if waited < 0 {
            return true; // 電腦的時間被往回調
        }
        if waited < SHORTEST_SECS {
            return false;
        }
        let every = (EVERY_SECS << self.failures.min(4)).min(LONGEST_SECS);
        waited >= every || asked_at > last || reset_at.is_some_and(|t| last < t + EVERY_SECS)
    }

    pub fn record(&mut self, now: i64, error: Option<&ReadError>) {
        self.last_try = Some(now);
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
}
