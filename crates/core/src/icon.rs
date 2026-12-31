//! 畫出系統匣圖示：左條是 5 小時，右條是每週，高度代表剩下的比例。

use crate::view::{LimitView, Tone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Fill {
        pct: u8,
        tone: Tone,
    },
    /// 沒有可信的數字：只畫外框。
    Hollow,
}

impl From<Option<&LimitView>> for Bar {
    fn from(v: Option<&LimitView>) -> Self {
        match v.and_then(|v| Some((v.tone, v.left_pct?))) {
            Some((tone @ (Tone::Green | Tone::Orange | Tone::Red), pct)) => Bar::Fill { pct, tone },
            _ => Bar::Hollow,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palette {
    LightTaskbar,
    DarkTaskbar,
    /// Mac 的樣板圖示：系統只看透明度，自己上色。
    Template,
}

type Rgb = [u8; 3];

impl Palette {
    fn ink(self) -> Rgb {
        match self {
            Palette::LightTaskbar => [0x16, 0x20, 0x2B],
            Palette::DarkTaskbar => [0xFF, 0xFF, 0xFF],
            Palette::Template => [0, 0, 0],
        }
    }

    fn fill(self, tone: Tone) -> Rgb {
        match (self, tone) {
            (Palette::LightTaskbar, Tone::Green) => [0x2E, 0x7D, 0x4F],
            (Palette::LightTaskbar, Tone::Orange) => [0xB8, 0x48, 0x0A],
            (Palette::LightTaskbar, Tone::Red) => [0x9F, 0x1D, 0x1D],
            (Palette::DarkTaskbar, Tone::Green) => [0x7F, 0xD6, 0xA0],
            (Palette::DarkTaskbar, Tone::Orange) => [0xFF, 0xB0, 0x5C],
            (Palette::DarkTaskbar, Tone::Red) => [0xFF, 0x8A, 0x8A],
            _ => self.ink(),
        }
    }
}

// 以 16 × 16 的格子設計，再放大到需要的尺寸。
const GRID: f32 = 16.0;
const BAR_LEFT: [f32; 2] = [1.5, 9.0];
const BAR_WIDTH: f32 = 5.5;
const BAR_TOP: f32 = 1.0;
const BAR_HEIGHT: f32 = 14.0;
const RADIUS: f32 = 1.0;
/// 剩下再少也畫這麼高，才看得到顏色。
const LEAST_HEIGHT: f32 = 2.0;
const OUTLINE: f32 = 1.2;
const TRACK_ALPHA: f32 = 0.24;
/// 每個像素每邊取幾個樣本，讓邊緣平滑。
const SAMPLES: u32 = 4;

/// 回傳 `size * size * 4` 個位元組的 RGBA。
pub fn draw(five: Bar, week: Bar, size: u32, palette: Palette) -> Vec<u8> {
    let bars = [five, week];
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0_f32; 4]; // 顏色已乘上透明度
            for i in 0..SAMPLES * SAMPLES {
                let at = |pixel: u32, sub: u32| {
                    (pixel as f32 + (sub as f32 + 0.5) / SAMPLES as f32) * GRID / size as f32
                };
                if let Some((rgb, alpha)) =
                    sample(bars, palette, at(x, i % SAMPLES), at(y, i / SAMPLES))
                {
                    for (s, c) in sum.iter_mut().zip(rgb) {
                        *s += c as f32 * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let alpha = sum[3];
            let colour = |s: f32| {
                if alpha > 0.0 {
                    (s / alpha).round() as u8
                } else {
                    0
                }
            };
            let coverage = alpha / (SAMPLES * SAMPLES) as f32;
            out.extend([
                colour(sum[0]),
                colour(sum[1]),
                colour(sum[2]),
                (coverage * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// 格子座標 (x, y) 這一點的顏色與透明度。
fn sample(bars: [Bar; 2], palette: Palette, x: f32, y: f32) -> Option<(Rgb, f32)> {
    let i = BAR_LEFT
        .iter()
        .position(|left| (*left..left + BAR_WIDTH).contains(&x))?;
    let x = x - BAR_LEFT[i];
    let y = y - BAR_TOP;
    if !in_rounded_rect(x, y, BAR_WIDTH, BAR_HEIGHT, RADIUS) {
        return None;
    }
    match bars[i] {
        Bar::Hollow => {
            let (w, h) = (BAR_WIDTH - OUTLINE * 2.0, BAR_HEIGHT - OUTLINE * 2.0);
            let inside = in_rounded_rect(x - OUTLINE, y - OUTLINE, w, h, 0.0);
            (!inside).then(|| (palette.ink(), 1.0))
        }
        Bar::Fill { pct, tone } => {
            let height = (BAR_HEIGHT * pct.min(100) as f32 / 100.0).max(LEAST_HEIGHT);
            let radius = RADIUS.min(height / 2.0);
            let filled = in_rounded_rect(x, y - (BAR_HEIGHT - height), BAR_WIDTH, height, radius);
            Some(if filled {
                (palette.fill(tone), 1.0)
            } else {
                (palette.ink(), TRACK_ALPHA)
            })
        }
    }
}

/// 點 (x, y) 是否在左上角為原點、圓角半徑 `r` 的長方形裡。
fn in_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> bool {
    if x < 0.0 || y < 0.0 || x >= w || y >= h {
        return false;
    }
    let (dx, dy) = (r - x.min(w - x), r - y.min(h - y));
    dx <= 0.0 || dy <= 0.0 || dx * dx + dy * dy <= r * r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Tone;

    const SIZE: u32 = 32;

    fn fill(pct: u8) -> Bar {
        Bar::Fill {
            pct,
            tone: Tone::Green,
        }
    }

    fn pixel(buf: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * SIZE + x) * 4) as usize;
        buf[i..i + 4].try_into().unwrap()
    }

    /// 從左條（x = 8）或右條（x = 23）的中線往上數，有幾個像素是不透明的。
    fn solid_height(buf: &[u8], x: u32) -> usize {
        (0..SIZE).filter(|y| pixel(buf, x, *y)[3] > 200).count()
    }

    #[test]
    fn buffer_is_rgba() {
        for size in [16, 32, 44] {
            let buf = draw(fill(38), fill(41), size, Palette::LightTaskbar);
            assert_eq!(buf.len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn taller_when_more_is_left() {
        let height = |pct| solid_height(&draw(fill(pct), fill(0), SIZE, Palette::LightTaskbar), 8);
        assert_eq!(height(50), 14);
        assert_eq!(height(100), 28);
        // 用完時留一小截，才看得到紅色，也不會和「沒有資料」搞混。
        assert_eq!(height(0), 4);
        assert_eq!(height(5), 4);
    }

    #[test]
    fn left_is_five_hour_and_right_is_week() {
        let buf = draw(fill(100), fill(0), SIZE, Palette::LightTaskbar);
        assert_eq!(solid_height(&buf, 8), 28);
        assert_eq!(solid_height(&buf, 23), 4);
        // 用掉的部分仍看得到底色，才知道占多少。
        assert!(pixel(&buf, 23, 16)[3] > 0);
    }

    #[test]
    fn fills_from_the_bottom() {
        let buf = draw(fill(25), fill(0), SIZE, Palette::LightTaskbar);
        assert!(pixel(&buf, 8, 27)[3] > 200);
        assert!(pixel(&buf, 8, 5)[3] < 200);
    }

    #[test]
    fn hollow_has_outline_but_empty_centre() {
        let buf = draw(Bar::Hollow, fill(41), SIZE, Palette::LightTaskbar);
        assert_eq!(pixel(&buf, 8, 16)[3], 0);
        assert!(pixel(&buf, 4, 16)[3] > 200);
    }

    #[test]
    fn tone_changes_the_colour() {
        let orange = Bar::Fill {
            pct: 100,
            tone: Tone::Orange,
        };
        let red = Bar::Fill {
            pct: 100,
            tone: Tone::Red,
        };
        let buf = draw(orange, fill(100), SIZE, Palette::LightTaskbar);
        assert_eq!(pixel(&buf, 8, 16), [0xB8, 0x48, 0x0A, 255]);
        assert_eq!(pixel(&buf, 23, 16), [0x2E, 0x7D, 0x4F, 255]);
        let buf = draw(red, red, SIZE, Palette::LightTaskbar);
        assert_eq!(pixel(&buf, 8, 16), [0x9F, 0x1D, 0x1D, 255]);
    }

    #[test]
    fn dark_taskbar_uses_lighter_colours() {
        let luma = |p: [u8; 4]| p[0] as u32 * 2 + p[1] as u32 * 5 + p[2] as u32;
        for tone in [Tone::Green, Tone::Orange, Tone::Red] {
            let bar = Bar::Fill { pct: 100, tone };
            let light = pixel(&draw(bar, bar, SIZE, Palette::LightTaskbar), 8, 16);
            let dark = pixel(&draw(bar, bar, SIZE, Palette::DarkTaskbar), 8, 16);
            assert!(luma(dark) > luma(light) + 300, "{tone:?}");
        }
        // 空心的外框在深色工作列上要是淺色。
        let outline = pixel(
            &draw(Bar::Hollow, Bar::Hollow, SIZE, Palette::DarkTaskbar),
            4,
            16,
        );
        assert!(outline[0] > 200 && outline[3] > 200);
    }

    #[test]
    fn template_only_uses_alpha() {
        let orange = Bar::Fill {
            pct: 60,
            tone: Tone::Orange,
        };
        let buf = draw(orange, Bar::Hollow, SIZE, Palette::Template);
        assert!(buf.chunks(4).all(|p| p[..3] == [0, 0, 0]));
        assert!(buf.chunks(4).any(|p| p[3] == 255));
    }

    #[test]
    fn bar_follows_the_view() {
        let view = |tone, left_pct| crate::view::LimitView {
            name: String::new(),
            rule: String::new(),
            num: String::new(),
            left_pct,
            time_left_pct: None,
            reset: String::new(),
            brief: String::new(),
            note: String::new(),
            tone,
            warn: false,
        };
        let bar = |tone, left| Bar::from(Some(&view(tone, left)));
        assert_eq!(bar(Tone::Green, Some(62)), fill(62));
        let tone = Tone::Red;
        assert_eq!(bar(tone, Some(0)), Bar::Fill { pct: 0, tone });
        assert_eq!(bar(Tone::Grey, Some(62)), Bar::Hollow); // 過時
        assert_eq!(bar(Tone::Empty, None), Bar::Hollow); // 已重置或沒有資料
        assert_eq!(Bar::from(None), Bar::Hollow); // 沒有連接
    }
}
