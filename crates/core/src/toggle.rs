//! 判斷點圖示時該打開還是收起小視窗。
//!
//! 視窗開著時點圖示，視窗會先因為失去焦點而收起，放開滑鼠時才收到點擊。
//! 只看「現在有沒有顯示」的話，會馬上又打開，變成永遠關不掉。

/// 失去焦點而收起後，這段時間內的點擊視為「要關掉」。
const JUST_HIDDEN_MS: i64 = 200;

/// 時間都是毫秒，只用來比較先後。
#[derive(Debug, Default)]
pub struct Toggle {
    hidden_at: Option<i64>,
    /// 按下滑鼠時視窗是開著的，所以這次點擊是要關掉它。
    closing: Option<bool>,
}

impl Toggle {
    pub fn hidden(&mut self, now: i64) {
        self.hidden_at = Some(now);
    }

    pub fn pressed(&mut self, visible: bool, now: i64) {
        self.closing = Some(visible || self.just_hidden(now));
    }

    /// 放開滑鼠時呼叫。回傳 `true` 表示要打開，`false` 表示要收起。
    pub fn released(&mut self, visible: bool, now: i64) -> bool {
        let closing = match self.closing.take() {
            Some(closing) => closing,
            None => visible || self.just_hidden(now),
        };
        !closing
    }

    fn just_hidden(&self, now: i64) -> bool {
        self.hidden_at.is_some_and(|t| now - t < JUST_HIDDEN_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_when_closed() {
        let mut t = Toggle::default();
        t.pressed(false, 1_000);
        assert!(t.released(false, 1_080));
    }

    #[test]
    fn closes_when_open_and_focus_is_lost_before_the_press() {
        let mut t = Toggle::default();
        t.hidden(995);
        t.pressed(false, 1_000);
        assert!(!t.released(false, 1_080));
    }

    #[test]
    fn closes_when_open_and_focus_is_lost_after_the_press() {
        let mut t = Toggle::default();
        t.pressed(true, 1_000);
        t.hidden(1_005);
        // 按住很久才放開，也不能又打開。
        assert!(!t.released(false, 3_000));
    }

    #[test]
    fn closes_when_focus_is_never_lost() {
        let mut t = Toggle::default();
        t.pressed(true, 1_000);
        assert!(!t.released(true, 1_080));
    }

    #[test]
    fn opens_again_on_the_next_click() {
        let mut t = Toggle::default();
        t.pressed(true, 1_000);
        t.hidden(1_005);
        assert!(!t.released(false, 1_080));
        t.pressed(false, 1_500);
        assert!(t.released(false, 1_580));
    }

    #[test]
    fn works_without_a_press_event() {
        let mut t = Toggle::default();
        assert!(t.released(false, 1_000));
        t.hidden(2_000);
        assert!(!t.released(false, 2_150)); // 200 毫秒內
        assert!(t.released(false, 5_000));
        assert!(!t.released(true, 6_000));
    }
}
