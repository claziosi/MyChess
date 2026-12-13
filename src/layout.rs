//! Window geometry in drawing units. The same proportions work at 1×, 2×
//! and reduced render resolutions. Only the board snaps to whole texels.

use macroquad::prelude::Rect;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub portrait: bool,
    pub board_x: f32,
    pub board_y: f32,
    pub sq: f32,
    pub border: f32,
    /// Base font size. Menus, spacing and hit targets all follow it.
    pub unit: f32,
    /// On wide desktops the tabs get their own column.
    pub sidebar: Option<Rect>,
    pub panel: Rect,
    pub top_strip: Rect,
    pub bottom_strip: Rect,
}

impl Layout {
    pub fn for_size(w: f32, h: f32, desktop: bool, pixels_per_point: f32) -> Self {
        let portrait = w < h * 1.08;
        let wide = desktop && w >= h * 1.56;
        // The densest menu sets the maximum size. Keep touch controls at
        // this size and use a tighter rhythm on desktop. Express the reading
        // floor in points so changing render resolution doesn't move the UI.
        let limit = if portrait {
            (w / 23.5).min(h / 43.0)
        } else {
            (h / 46.0).min(w / if wide { 78.0 } else { 64.0 })
        };
        let unit = if desktop {
            (limit * 0.80).max(14.5 * pixels_per_point).min(limit)
        } else {
            limit
        };
        if portrait {
            return Self::stacked(w, h, desktop, unit);
        }

        let margin = 1.1 * unit;
        let gutter = 1.25 * unit;
        let strip = 2.95 * unit;
        let gap = 0.42 * unit;
        let sidebar_w = if wide { 11.5 * unit } else { 0.0 };
        let before = if wide { sidebar_w + gutter } else { 0.0 };
        let available = w - 2.0 * margin - before - gutter;
        let max_board = h - 2.0 * (margin + strip + gap);
        // Keep the three columns together, including on ultrawide displays.
        let panel_w = (available - max_board).clamp(22.5 * unit, 28.0 * unit);
        let (sq, border, size) = board_size(max_board.min(available - panel_w));
        let left = ((w - before - size - gutter - panel_w) / 2.0).floor();
        let x = (left + before).round();
        let column = size + 2.0 * (strip + gap);
        let top = ((h - column) / 2.0).floor();
        let y = (top + strip + gap).round();
        Self {
            portrait: false,
            board_x: x + border,
            board_y: y + border,
            sq,
            border,
            unit,
            sidebar: wide.then(|| Rect::new(left, margin, sidebar_w, h - 2.0 * margin)),
            panel: Rect::new(x + size + gutter, margin, panel_w, h - 2.0 * margin),
            top_strip: Rect::new(x, top, size, strip),
            bottom_strip: Rect::new(x, y + size + gap, size, strip),
        }
    }

    fn stacked(w: f32, h: f32, desktop: bool, unit: f32) -> Self {
        let margin = 0.56 * unit;
        let safe_top = if desktop { margin } else { 1.65 * unit };
        let strip = 2.6 * unit;
        let gap = 0.34 * unit;
        let below = 12.8 * unit;
        let max_board = h - safe_top - margin - 2.0 * strip - 3.0 * gap - below;
        let (sq, border, size) = board_size((w - 2.0 * margin).min(max_board));
        let x = ((w - size) / 2.0).floor();
        let y = (safe_top + strip + gap).floor();
        let bottom_strip = Rect::new(x, y + size + gap, size, strip);
        let py = bottom_strip.bottom() + gap;
        // Extra height on tall phones goes to the score sheet, keeping the
        // navigation within thumb reach at the bottom.
        let pw = (w - 2.0 * margin).min(30.0 * unit).max(size);
        Self {
            portrait: true,
            board_x: x + border,
            board_y: y + border,
            sq,
            border,
            unit,
            sidebar: None,
            panel: Rect::new((w - pw) / 2.0, py, pw, h - margin - py),
            top_strip: Rect::new(x, safe_top, size, strip),
            bottom_strip,
        }
    }

    pub fn board_rect(&self) -> Rect {
        let size = 8.0 * self.sq + 2.0 * self.border;
        Rect::new(
            self.board_x - self.border,
            self.board_y - self.border,
            size,
            size,
        )
    }

    pub fn play_area(&self) -> Rect {
        Rect::new(self.board_x, self.board_y, 8.0 * self.sq, 8.0 * self.sq)
    }
}

fn board_size(available: f32) -> (f32, f32, f32) {
    let sq = (available / 8.64).floor().max(1.0);
    let border = (sq * 0.32).floor().max(1.0);
    (sq, border, 8.0 * sq + 2.0 * border)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_and_controls_stay_apart() {
        for (w, h) in [
            (320, 568),
            (390, 844),
            (768, 1024),
            (800, 800),
            (900, 800),
            (1024, 768),
            (1280, 720),
            (1440, 900),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
            (5120, 2880),
        ] {
            for desktop in [false, true] {
                for scale in [0.5, 1.0, 1.5, 2.0] {
                    let (w, h) = (w as f32 * scale, h as f32 * scale);
                    let l = Layout::for_size(w, h, desktop, scale);
                    let board = l.board_rect();
                    let mut parts = vec![board, l.panel, l.top_strip, l.bottom_strip];
                    parts.extend(l.sidebar);
                    for (i, part) in parts.iter().enumerate() {
                        assert!(part.x >= 0.0 && part.y >= 0.0 && part.w > 0.0 && part.h > 0.0);
                        assert!(part.right() <= w && part.bottom() <= h, "{l:?}");
                        assert!(!parts[..i].iter().any(|p| p.overlaps(part)), "{l:?}");
                    }
                    assert_eq!(board.w, board.h);
                    assert_eq!(l.sq.fract(), 0.0);
                    assert!(l.panel.w >= l.unit * 22.0);
                    assert!(l.panel.h >= l.unit * if l.portrait { 12.7 } else { 43.0 });
                }
            }
        }
    }

    #[test]
    fn desktop_scales_from_hd_to_4k() {
        let hd = Layout::for_size(1920.0, 1080.0, true, 1.0);
        let uhd = Layout::for_size(3840.0, 2160.0, true, 1.0);
        assert!((18.0..19.0).contains(&hd.unit));
        assert!(uhd.sidebar.is_some());
        assert!(uhd.board_rect().w > 1700.0);
        assert!((uhd.sq - 2.0 * hd.sq).abs() <= 1.0);
        assert_eq!(uhd.unit, 2.0 * hd.unit);
        assert!(Layout::for_size(1024.0, 768.0, true, 1.0).sidebar.is_none());
    }

    #[test]
    fn small_window_keeps_readable_type_at_each_render_scale() {
        for scale in [0.5, 1.0, 1.5, 2.0] {
            let layout = Layout::for_size(1280.0 * scale, 720.0 * scale, true, scale);
            assert_eq!(layout.unit / scale, 14.5);
        }
    }
}
