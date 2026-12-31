//! 決定小視窗要出現在哪裡：靠近圖示，而且完整落在螢幕內。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 回傳視窗左上角的位置。`work` 是圖示所在螢幕扣掉工作列後的範圍，
/// `gap` 是視窗與工作列、螢幕邊緣的距離。單位都是實體像素。
pub fn popover_origin(tray: Rect, win: (i32, i32), work: Rect, gap: i32) -> (i32, i32) {
    let (w, h) = win;
    let (cx, cy) = (tray.x + tray.w / 2, tray.y + tray.h / 2);
    let (right, bottom) = (work.x + work.w, work.y + work.h);
    let centred = (cx - w / 2, cy - h / 2);

    let (x, y) = if cy >= bottom {
        (centred.0, bottom - gap - h)
    } else if cy < work.y {
        (centred.0, work.y + gap)
    } else if cx < work.x {
        (work.x + gap, centred.1)
    } else if cx >= right {
        (right - gap - w, centred.1)
    } else if cy - work.y > bottom - cy {
        // 圖示在工作範圍裡（隱藏圖示的面板、自動隱藏的工作列）：放在空間較大的那一側。
        (centred.0, tray.y - gap - h)
    } else {
        (centred.0, tray.y + tray.h + gap)
    };
    (
        keep_inside(x, w, work.x, work.w, gap),
        keep_inside(y, h, work.y, work.h, gap),
    )
}

/// 螢幕放得下就連同間距一起留在範圍內；放不下就貼齊起點，讓標題與按鈕看得到。
fn keep_inside(pos: i32, len: i32, start: i32, room: i32, gap: i32) -> i32 {
    let last = start + room - len;
    if last < start {
        start
    } else if last - gap < start + gap {
        pos.clamp(start, last)
    } else {
        pos.clamp(start + gap, last - gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: (i32, i32) = (340, 440);
    const GAP: i32 = 8;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// 檢查視窗完整落在 `work` 內、不蓋住圖示，並回傳位置。
    fn place(tray: Rect, work: Rect) -> (i32, i32) {
        let (x, y) = popover_origin(tray, WIN, work, GAP);
        assert!(
            x >= work.x && x + WIN.0 <= work.x + work.w,
            "左右超出螢幕：{x}"
        );
        assert!(
            y >= work.y && y + WIN.1 <= work.y + work.h,
            "上下超出螢幕：{y}"
        );
        let apart = x + WIN.0 <= tray.x
            || tray.x + tray.w <= x
            || y + WIN.1 <= tray.y
            || tray.y + tray.h <= y;
        assert!(apart, "蓋住圖示：({x}, {y})");
        (x, y)
    }

    #[test]
    fn taskbar_at_bottom() {
        let at = place(rect(1500, 1040, 24, 40), rect(0, 0, 1920, 1032));
        assert_eq!(at, (1342, 584)); // 水平置中於圖示，底邊離工作列 8
    }

    #[test]
    fn icon_near_the_corner_stays_on_screen() {
        let at = place(rect(1890, 1040, 24, 40), rect(0, 0, 1920, 1032));
        assert_eq!(at, (1572, 584)); // 右邊也留 8
    }

    #[test]
    fn taskbar_at_top_and_mac_menu_bar() {
        assert_eq!(
            place(rect(1500, 0, 24, 48), rect(0, 48, 1920, 1032)),
            (1342, 56)
        );
        assert_eq!(
            place(rect(1200, 0, 60, 24), rect(0, 25, 1440, 875)),
            (1060, 33)
        );
    }

    #[test]
    fn taskbar_at_left() {
        assert_eq!(
            place(rect(10, 1000, 40, 24), rect(62, 0, 1858, 1080)),
            (70, 632)
        );
    }

    #[test]
    fn taskbar_at_right() {
        assert_eq!(
            place(rect(1870, 1000, 40, 24), rect(0, 0, 1858, 1080)),
            (1510, 632)
        );
    }

    #[test]
    fn second_monitor_with_negative_coordinates() {
        let at = place(rect(-60, 1040, 24, 40), rect(-1920, 0, 1920, 1032));
        assert_eq!(at, (-348, 584));
        let at = place(rect(-1000, -40, 24, 40), rect(-1920, -1080, 1920, 1040));
        assert_eq!(at, (-1158, -488));
    }

    #[test]
    fn icon_inside_the_work_area() {
        // Windows 的「顯示隱藏的圖示」面板，或自動隱藏的工作列。
        assert_eq!(
            place(rect(1600, 900, 32, 32), rect(0, 0, 1920, 1032)),
            (1446, 452)
        );
        assert_eq!(
            place(rect(1600, 0, 32, 32), rect(0, 0, 1920, 1080)),
            (1446, 40)
        );
    }

    #[test]
    fn tiny_screen_does_not_panic() {
        let work = rect(0, 0, 300, 400);
        assert_eq!(
            popover_origin(rect(280, 400, 20, 20), WIN, work, GAP),
            (0, 0)
        );
    }
}
