//! Toolbar and button icons, drawn with simple shapes (no image files), so
//! they stay sharp at any size and take the colour of the theme.

use crate::ui::*;
use macroquad::prelude::*;
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    /// The game being played (a pawn).
    Game,
    NewGame,
    Analysis,
    /// Games of the series (a stack of score sheets).
    Games,
    Settings,
    First,
    Prev,
    Play,
    Pause,
    Next,
    Last,
    Undo,
    Resign,
    Flip,
    Save,
    TakeOver,
    Computer,
    TwoPlayers,
    Restart,
    Training,
    /// Online play (a globe).
    Online,
    /// Draw offer (an equal sign in a ring).
    Draw,
    /// Abort / stop (a cross in a ring).
    Abort,
}

/// Maps a point given in a [-1, 1] box to the screen.
struct Pen {
    c: Vec2,
    h: f32,
    color: Color,
    t: f32,
}

impl Pen {
    fn p(&self, x: f32, y: f32) -> Vec2 {
        self.c + vec2(x, y) * self.h
    }
    fn line(&self, a: (f32, f32), b: (f32, f32)) {
        let (a, b) = (self.p(a.0, a.1), self.p(b.0, b.1));
        draw_line(a.x, a.y, b.x, b.y, self.t, self.color);
        // Round caps.
        draw_circle(a.x, a.y, self.t / 2.0, self.color);
        draw_circle(b.x, b.y, self.t / 2.0, self.color);
    }
    fn polyline(&self, pts: &[(f32, f32)]) {
        for w in pts.windows(2) {
            self.line(w[0], w[1]);
        }
    }
    fn tri(&self, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
        draw_triangle(
            self.p(a.0, a.1),
            self.p(b.0, b.1),
            self.p(c.0, c.1),
            self.color,
        );
    }
    fn circle(&self, x: f32, y: f32, r: f32) {
        let c = self.p(x, y);
        draw_circle(c.x, c.y, r * self.h, self.color);
    }
    fn ring(&self, x: f32, y: f32, r: f32) {
        let c = self.p(x, y);
        draw_circle_lines(c.x, c.y, r * self.h, self.t, self.color);
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let a = self.p(x0, y0);
        let b = self.p(x1, y1);
        draw_rectangle(a.x, a.y, b.x - a.x, b.y - a.y, self.color);
    }
    /// Circular arc from `a0` to `a1` (radians, y down).
    fn arc(&self, x: f32, y: f32, r: f32, a0: f32, a1: f32) {
        let n = 18;
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        self.polyline(&pts);
    }
    /// Filled pie slice.
    fn fan(&self, x: f32, y: f32, r: f32, a0: f32, a1: f32) {
        let n = 16;
        for i in 0..n {
            let s = a0 + (a1 - a0) * i as f32 / n as f32;
            let e = a0 + (a1 - a0) * (i + 1) as f32 / n as f32;
            self.tri(
                (x, y),
                (x + r * s.cos(), y + r * s.sin()),
                (x + r * e.cos(), y + r * e.sin()),
            );
        }
    }
    fn rounded_box(&self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) {
        let a = self.p(x0, y0);
        let b = self.p(x1, y1);
        rounded_outline(
            Rect::new(a.x, a.y, b.x - a.x, b.y - a.y),
            radius * self.h,
            self.t,
            self.color,
        );
    }
}

use std::f32::consts::PI;

/// Draws `icon` centred on `c`, about `size` pixels wide. `bg` is the colour
/// behind it (for the holes of the gear and similar cut-outs).
pub fn draw_icon(icon: Icon, c: Vec2, size: f32, color: Color, bg: Color) {
    let pen = Pen {
        c,
        h: size / 2.0,
        color,
        t: (size * 0.095).max(1.5),
    };
    let hole = Pen { color: bg, ..pen };
    match icon {
        Icon::Game => {
            pen.circle(0.0, -0.52, 0.27);
            pen.tri((0.0, -0.32), (-0.36, 0.48), (0.36, 0.48));
            pen.rect(-0.22, -0.22, 0.22, -0.12);
            pen.rect(-0.6, 0.48, 0.6, 0.78);
        }
        Icon::NewGame => {
            pen.rounded_box(-0.82, -0.82, 0.82, 0.82, 0.28);
            let t = Pen {
                t: pen.t * 1.35,
                ..pen
            };
            t.line((0.0, -0.42), (0.0, 0.42));
            t.line((-0.42, 0.0), (0.42, 0.0));
        }
        Icon::Analysis => {
            pen.ring(-0.15, -0.15, 0.6);
            let t = Pen {
                t: pen.t * 1.6,
                ..pen
            };
            t.line((0.32, 0.32), (0.8, 0.8));
            // A small rising curve inside the lens.
            pen.polyline(&[(-0.48, 0.05), (-0.25, -0.12), (-0.08, 0.0), (0.18, -0.38)]);
        }
        Icon::Games => {
            // Two score sheets, the front one with lines.
            pen.rounded_box(-0.45, -0.85, 0.75, 0.55, 0.12);
            draw_rect_fill(&hole, -0.75, -0.55, 0.45, 0.85);
            pen.rounded_box(-0.75, -0.55, 0.45, 0.85, 0.12);
            for y in [-0.22, 0.08, 0.38] {
                pen.line((-0.5, y), (0.2, y));
            }
        }
        Icon::Settings => {
            let teeth = 8;
            for i in 0..teeth {
                let a = i as f32 / teeth as f32 * 2.0 * PI;
                let thick = Pen {
                    t: pen.h * 0.36,
                    ..pen
                };
                let (s, e) = (0.45, 0.78);
                let a1 = (a.cos() * s, a.sin() * s);
                let b1 = (a.cos() * e, a.sin() * e);
                let (p, q) = (thick.p(a1.0, a1.1), thick.p(b1.0, b1.1));
                draw_line(p.x, p.y, q.x, q.y, thick.t, color);
            }
            pen.circle(0.0, 0.0, 0.6);
            hole.circle(0.0, 0.0, 0.25);
        }
        Icon::First => {
            pen.line((-0.55, -0.6), (-0.55, 0.6));
            pen.polyline(&[(0.45, -0.6), (-0.2, 0.0), (0.45, 0.6)]);
        }
        Icon::Prev => pen.polyline(&[(0.25, -0.65), (-0.35, 0.0), (0.25, 0.65)]),
        Icon::Next => pen.polyline(&[(-0.25, -0.65), (0.35, 0.0), (-0.25, 0.65)]),
        Icon::Last => {
            pen.line((0.55, -0.6), (0.55, 0.6));
            pen.polyline(&[(-0.45, -0.6), (0.2, 0.0), (-0.45, 0.6)]);
        }
        Icon::Play => pen.tri((-0.45, -0.7), (-0.45, 0.7), (0.65, 0.0)),
        Icon::Pause => {
            pen.rect(-0.5, -0.65, -0.15, 0.65);
            pen.rect(0.15, -0.65, 0.5, 0.65);
        }
        Icon::Undo => {
            pen.arc(0.05, 0.1, 0.55, -PI * 0.95, PI * 0.55);
            pen.tri((-0.88, -0.25), (-0.22, -0.05), (-0.62, 0.42));
        }
        Icon::Resign => {
            pen.line((-0.55, -0.8), (-0.55, 0.85));
            pen.tri((-0.5, -0.78), (0.7, -0.45), (-0.5, -0.1));
        }
        Icon::Flip => {
            pen.line((-0.35, 0.75), (-0.35, -0.6));
            pen.tri((-0.35, -0.85), (-0.7, -0.4), (0.0, -0.4));
            pen.line((0.35, -0.75), (0.35, 0.6));
            pen.tri((0.35, 0.85), (0.0, 0.4), (0.7, 0.4));
        }
        Icon::Save => {
            pen.line((0.0, -0.85), (0.0, 0.25));
            pen.polyline(&[(-0.4, -0.15), (0.0, 0.3), (0.4, -0.15)]);
            pen.polyline(&[(-0.8, 0.2), (-0.8, 0.75), (0.8, 0.75), (0.8, 0.2)]);
        }
        Icon::TakeOver => {
            // A head and shoulders with a small "play" arrow.
            pen.circle(-0.2, -0.4, 0.32);
            pen.fan(-0.2, 0.75, 0.6, PI, 2.0 * PI);
            pen.tri((0.45, -0.25), (0.45, 0.35), (0.9, 0.05));
        }
        Icon::Computer => {
            pen.rounded_box(-0.85, -0.7, 0.85, 0.4, 0.12);
            pen.line((0.0, 0.45), (0.0, 0.7));
            pen.line((-0.45, 0.75), (0.45, 0.75));
            pen.circle(-0.3, -0.15, 0.13);
            pen.circle(0.3, -0.15, 0.13);
        }
        Icon::TwoPlayers => {
            pen.circle(-0.35, -0.35, 0.28);
            pen.fan(-0.35, 0.65, 0.55, PI, 2.0 * PI);
            pen.circle(0.42, -0.2, 0.24);
            pen.fan(0.42, 0.65, 0.45, PI, 2.0 * PI);
        }
        Icon::Restart => {
            pen.arc(0.0, 0.0, 0.62, -PI * 0.35, PI * 1.45);
            pen.tri((0.25, -0.95), (0.75, -0.62), (0.2, -0.3));
        }
        Icon::Online => {
            pen.ring(0.0, 0.0, 0.8);
            let thin = Pen {
                t: pen.t * 0.8,
                ..pen
            };
            thin.line((-0.8, 0.0), (0.8, 0.0));
            thin.line((0.0, -0.8), (0.0, 0.8));
            // Meridian and parallels.
            thin.arc(0.95, 0.0, 1.25, PI * 0.79, PI * 1.21);
            thin.arc(-0.95, 0.0, 1.25, -PI * 0.21, PI * 0.21);
            thin.line((-0.68, -0.42), (0.68, -0.42));
            thin.line((-0.68, 0.42), (0.68, 0.42));
        }
        Icon::Draw => {
            pen.ring(0.0, 0.0, 0.8);
            let t = Pen {
                t: pen.t * 1.2,
                ..pen
            };
            t.line((-0.38, -0.2), (0.38, -0.2));
            t.line((-0.38, 0.2), (0.38, 0.2));
        }
        Icon::Abort => {
            pen.ring(0.0, 0.0, 0.8);
            let t = Pen {
                t: pen.t * 1.2,
                ..pen
            };
            t.line((-0.33, -0.33), (0.33, 0.33));
            t.line((-0.33, 0.33), (0.33, -0.33));
        }
        Icon::Training => {
            let nodes = [
                (-0.6, -0.5),
                (-0.6, 0.5),
                (0.0, 0.0),
                (0.0, -0.75),
                (0.6, -0.35),
                (0.6, 0.55),
            ];
            let edges = [(0, 2), (1, 2), (0, 3), (2, 4), (2, 5), (3, 4), (1, 5)];
            let thin = Pen {
                t: pen.t * 0.7,
                ..pen
            };
            for (a, b) in edges {
                thin.line(nodes[a], nodes[b]);
            }
            for (x, y) in nodes {
                pen.circle(x, y, 0.17);
            }
        }
    }
}

fn draw_rect_fill(pen: &Pen, x0: f32, y0: f32, x1: f32, y1: f32) {
    pen.rect(x0, y0, x1, y1);
}

thread_local! {
    static TOOLTIP: RefCell<Option<(String, Rect)>> = const { RefCell::new(None) };
}

/// Asks for a tooltip under or above `anchor` (drawn at the end of the frame).
pub fn set_tooltip(label: &str, anchor: Rect) {
    TOOLTIP.with(|t| *t.borrow_mut() = Some((label.to_string(), anchor)));
}

/// Forgets the tooltip asked for this frame (a modal screen is open).
pub fn clear_tooltip() {
    TOOLTIP.with(|t| *t.borrow_mut() = None);
}

/// Draws the tooltip asked for this frame, if any, then forgets it.
pub fn draw_tooltip(font: &Font, unit: f32) {
    let Some((label, a)) = TOOLTIP.with(|t| t.borrow_mut().take()) else {
        return;
    };
    // Touch screens have no hover: no tooltips while a finger is down.
    if !crate::DESKTOP {
        return;
    }
    let size = (unit * 0.8).round();
    let w = text_width(&label, font, size) + unit * 1.2;
    let h = unit * 1.6;
    let mut x = a.x + a.w / 2.0 - w / 2.0;
    x = x.clamp(pt(4.0), sw() - w - pt(4.0));
    let mut y = a.y - h - unit * 0.3;
    if y < 4.0 {
        y = a.y + a.h + unit * 0.3;
    }
    let r = Rect::new(x, y, w, h);
    rounded_rect(r, h * 0.25, Color::new(0.05, 0.04, 0.03, 0.96));
    rounded_outline(r, h * 0.25, 1.0, BRASS_SOFT);
    text_in(&label, r, font, size, IVORY, true);
}

/// A square-ish icon button. `on` marks a toggled state. Returns true when
/// clicked (on release). Shows `label` as a tooltip on hover.
pub fn icon_button(r: Rect, icon: Icon, label: &str, enabled: bool, on: bool) -> bool {
    let mouse = mouse();
    let hover = enabled && r.contains(mouse);
    let pressed = hover && is_mouse_button_down(MouseButton::Left);
    let radius = r.h.min(r.w) * 0.2;
    let bg = if on {
        Color::new(0.85, 0.70, 0.42, 0.22)
    } else if hover {
        Color::new(1.0, 0.92, 0.78, 0.10)
    } else {
        Color::new(1.0, 0.92, 0.78, 0.0)
    };
    rounded_rect(r, radius, bg);
    let color = if !enabled {
        Color::new(0.72, 0.66, 0.58, 0.35)
    } else if hover || on {
        BRASS
    } else {
        Color::new(0.82, 0.76, 0.68, 1.0)
    };
    let s = r.h.min(r.w) * 0.52;
    let c = vec2(
        r.x + r.w / 2.0,
        r.y + r.h / 2.0 + if pressed { 1.0 } else { 0.0 },
    );
    draw_icon(icon, c, s, color, Color::new(0.11, 0.09, 0.07, 1.0));
    if hover {
        set_tooltip(label, r);
    }
    hover && is_mouse_button_released(MouseButton::Left)
}

/// A wide button with an icon on the left of its label, in the style of the
/// navigation buttons. Returns true when clicked.
pub fn nav_button(r: Rect, icon: Icon, label: &str, enabled: bool) -> bool {
    let mouse = mouse();
    let hover = enabled && r.contains(mouse);
    let pressed = hover && is_mouse_button_down(MouseButton::Left);
    let radius = r.h * 0.2;
    rounded_rect(
        Rect::new(r.x, r.y + 2.0, r.w, r.h),
        radius,
        Color::new(0.0, 0.0, 0.0, 0.30),
    );
    let face = Rect::new(r.x, r.y + if pressed { 1.0 } else { 0.0 }, r.w, r.h);
    rounded_rect(face, radius, if hover { BUTTON_HOVER } else { BUTTON_BG });
    let color = if !enabled {
        Color::new(0.72, 0.66, 0.58, 0.35)
    } else if hover {
        BRASS
    } else {
        IVORY
    };
    let s = (r.h * 0.42).min(r.w * 0.5);
    draw_icon(
        icon,
        vec2(face.x + face.w / 2.0, face.y + face.h / 2.0),
        s,
        color,
        BUTTON_BG,
    );
    if hover {
        set_tooltip(label, r);
    }
    hover && is_mouse_button_released(MouseButton::Left)
}
