//! Small drawing helpers: palette, rounded panels, shadows, text and buttons.

use macroquad::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};

// ----- render resolution -------------------------------------------------------

/// Drawing units per logical (point) pixel. Macroquad works in points; on a
/// Retina or high-DPI screen there are 2 (or more) real pixels per point, so
/// drawing in points renders the board and pieces at half resolution. The app
/// therefore draws in its own units: `render_scale()` of them per point, and
/// generates every texture at that size. With the screen's DPI scale, one
/// unit is one real pixel (the sharpest, "optimal" resolution).
static SCALE_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

pub fn render_scale() -> f32 {
    f32::from_bits(SCALE_BITS.load(Ordering::Relaxed))
}

pub fn set_render_scale(s: f32) {
    SCALE_BITS.store(s.clamp(0.25, 8.0).to_bits(), Ordering::Relaxed);
}

/// Screen width in drawing units.
pub fn sw() -> f32 {
    screen_width() * render_scale()
}

/// Screen height in drawing units.
pub fn sh() -> f32 {
    screen_height() * render_scale()
}

/// Mouse (or touch) position in drawing units.
pub fn mouse() -> Vec2 {
    Vec2::from(mouse_position()) * render_scale()
}

/// A size given in points, in drawing units.
pub fn pt(v: f32) -> f32 {
    v * render_scale()
}

/// Makes the drawing units map onto the whole window (call every frame).
pub fn apply_render_scale() {
    // `Camera2D::from_display_rect` is upside down on screen in macroquad 0.4:
    // build the y-down camera by hand.
    let (w, h) = (sw(), sh());
    set_camera(&Camera2D {
        target: vec2(w / 2.0, h / 2.0),
        zoom: vec2(2.0 / w, 2.0 / h),
        ..Default::default()
    });
}

/// Font size and scale for macroquad, which rasterises glyphs at
/// `font_size` times the DPI scale: glyphs come out at one texel per real
/// pixel whatever the render scale.
fn font_params(size: f32) -> (u16, f32) {
    let s = render_scale();
    let fs = (size / s).round().max(1.0);
    (fs as u16, size / fs)
}

pub const BRASS: Color = Color::new(0.85, 0.70, 0.42, 1.0);
pub const BRASS_SOFT: Color = Color::new(0.85, 0.70, 0.42, 0.35);
pub const IVORY: Color = Color::new(0.96, 0.93, 0.87, 1.0);
pub const MUTED: Color = Color::new(0.72, 0.66, 0.58, 1.0);
pub const PANEL_BG: Color = Color::new(0.09, 0.075, 0.06, 0.82);
pub const CARD_BG: Color = Color::new(1.0, 0.95, 0.85, 0.05);
pub const BUTTON_BG: Color = Color::new(0.24, 0.17, 0.12, 1.0);
pub const BUTTON_HOVER: Color = Color::new(0.33, 0.23, 0.15, 1.0);
pub const BUTTON_PRIMARY: Color = Color::new(0.62, 0.46, 0.24, 1.0);
pub const BUTTON_PRIMARY_HOVER: Color = Color::new(0.72, 0.55, 0.30, 1.0);

pub fn rounded_rect(r: Rect, radius: f32, color: Color) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad < 0.5 {
        draw_rectangle(r.x, r.y, r.w, r.h, color);
        return;
    }
    // Three rectangles plus four quarter circles, without overlaps so that
    // translucent colors stay uniform.
    draw_rectangle(r.x + rad, r.y, r.w - 2.0 * rad, r.h, color);
    draw_rectangle(r.x, r.y + rad, rad, r.h - 2.0 * rad, color);
    draw_rectangle(r.x + r.w - rad, r.y + rad, rad, r.h - 2.0 * rad, color);
    let corners = [
        (r.x + rad, r.y + rad, 180.0),
        (r.x + r.w - rad, r.y + rad, 270.0),
        (r.x + r.w - rad, r.y + r.h - rad, 0.0),
        (r.x + rad, r.y + r.h - rad, 90.0),
    ];
    for (cx, cy, start) in corners {
        quarter_circle(cx, cy, rad, start, color);
    }
}

fn quarter_circle(cx: f32, cy: f32, r: f32, start_deg: f32, color: Color) {
    let steps = 10;
    let c = vec2(cx, cy);
    for i in 0..steps {
        let a0 = (start_deg + 90.0 * i as f32 / steps as f32).to_radians();
        let a1 = (start_deg + 90.0 * (i + 1) as f32 / steps as f32).to_radians();
        draw_triangle(
            c,
            c + vec2(a0.cos(), a0.sin()) * r,
            c + vec2(a1.cos(), a1.sin()) * r,
            color,
        );
    }
}

pub fn rounded_outline(r: Rect, radius: f32, thickness: f32, color: Color) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0);
    let t = thickness;
    draw_line(r.x + rad, r.y, r.x + r.w - rad, r.y, t, color);
    draw_line(r.x + rad, r.y + r.h, r.x + r.w - rad, r.y + r.h, t, color);
    draw_line(r.x, r.y + rad, r.x, r.y + r.h - rad, t, color);
    draw_line(r.x + r.w, r.y + rad, r.x + r.w, r.y + r.h - rad, t, color);
    let corners = [
        (r.x + rad, r.y + rad, 180.0f32),
        (r.x + r.w - rad, r.y + rad, 270.0),
        (r.x + r.w - rad, r.y + r.h - rad, 0.0),
        (r.x + rad, r.y + r.h - rad, 90.0),
    ];
    for (cx, cy, start) in corners {
        let steps = 8;
        for i in 0..steps {
            let a0 = (start + 90.0 * i as f32 / steps as f32).to_radians();
            let a1 = (start + 90.0 * (i + 1) as f32 / steps as f32).to_radians();
            draw_line(
                cx + a0.cos() * rad,
                cy + a0.sin() * rad,
                cx + a1.cos() * rad,
                cy + a1.sin() * rad,
                t,
                color,
            );
        }
    }
}

/// Soft drop shadow made of stacked translucent rounded rectangles.
pub fn soft_shadow(r: Rect, radius: f32, spread: f32, offset: Vec2, strength: f32) {
    let layers = 8;
    for i in 0..layers {
        let k = i as f32 / layers as f32;
        let grow = spread * (1.0 - k);
        let rr = Rect::new(
            r.x - grow + offset.x,
            r.y - grow + offset.y,
            r.w + 2.0 * grow,
            r.h + 2.0 * grow,
        );
        rounded_rect(
            rr,
            radius + grow,
            Color::new(0.0, 0.0, 0.0, strength / layers as f32),
        );
    }
}

pub fn text_width(text: &str, font: &Font, size: f32) -> f32 {
    let (fs, k) = font_params(size.round().max(1.0));
    measure_text(text, Some(font), fs, k).width
}

/// Draws text with its baseline at `y`.
pub fn text(s: &str, x: f32, y: f32, font: &Font, size: f32, color: Color) {
    draw_text_ex(
        s,
        x.round(),
        y.round(),
        TextParams {
            font: Some(font),
            font_size: font_params(size.round().max(1.0)).0,
            font_scale: font_params(size.round().max(1.0)).1,
            color,
            ..Default::default()
        },
    );
}

/// Draws text vertically centered in `r` (left aligned, or centered if `center`).
pub fn text_in(s: &str, r: Rect, font: &Font, size: f32, color: Color, center: bool) {
    let (fs, k) = font_params(size.round().max(1.0));
    let m = measure_text(s, Some(font), fs, k);
    let x = if center {
        r.x + (r.w - m.width) / 2.0
    } else {
        r.x
    };
    // Center on the cap height rather than the full box for a balanced look.
    let cap = size * 0.70;
    let y = r.y + (r.h + cap) / 2.0;
    text(s, x, y, font, size, color);
}

/// Shrinks the font size until `s` fits in `max_w`.
pub fn fit_size(s: &str, font: &Font, size: f32, max_w: f32) -> f32 {
    let mut sz = size;
    while sz > 9.0 && text_width(s, font, sz) > max_w {
        sz -= 1.0;
    }
    sz
}

/// Wraps `s` to `max_w`, returning the lines.
pub fn wrap(s: &str, font: &Font, size: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split(' ') {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && text_width(&candidate, font, size) > max_w {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A rounded button. Returns true when it is tapped/clicked (on release).
pub fn button(r: Rect, label: &str, font: &Font, size: f32, primary: bool) -> bool {
    let mouse = mouse();
    let hover = r.contains(mouse);
    let pressed = hover && is_mouse_button_down(MouseButton::Left);
    let radius = r.h * 0.22;
    let (bg, bg_hover) = if primary {
        (BUTTON_PRIMARY, BUTTON_PRIMARY_HOVER)
    } else {
        (BUTTON_BG, BUTTON_HOVER)
    };
    let dy = if pressed { 1.0 } else { 0.0 };
    // Bottom edge gives a little depth.
    rounded_rect(
        Rect::new(r.x, r.y + 2.0, r.w, r.h),
        radius,
        Color::new(0.0, 0.0, 0.0, 0.35),
    );
    let face = Rect::new(r.x, r.y + dy, r.w, r.h);
    rounded_rect(face, radius, if hover { bg_hover } else { bg });
    // Top highlight.
    draw_line(
        face.x + radius,
        face.y + 1.0,
        face.x + face.w - radius,
        face.y + 1.0,
        1.0,
        Color::new(1.0, 0.9, 0.7, if primary { 0.35 } else { 0.12 }),
    );
    let sz = fit_size(label, font, size, r.w * 0.88);
    let color = if primary {
        Color::new(0.12, 0.08, 0.04, 1.0)
    } else if hover {
        BRASS
    } else {
        IVORY
    };
    text_in(label, face, font, sz, color, true);
    hover && is_mouse_button_released(MouseButton::Left)
}

/// A selectable chip (toggle). Returns true when tapped (on release).
pub fn chip(r: Rect, label: &str, font: &Font, size: f32, selected: bool) -> bool {
    let mouse = mouse();
    let hover = r.contains(mouse);
    let radius = r.h * 0.5;
    let bg = match (selected, hover) {
        (true, _) => BUTTON_PRIMARY,
        (false, true) => BUTTON_HOVER,
        (false, false) => BUTTON_BG,
    };
    rounded_rect(r, radius, bg);
    if !selected {
        rounded_outline(r, radius, 1.0, BRASS_SOFT);
    }
    let color = if selected {
        Color::new(0.12, 0.08, 0.04, 1.0)
    } else if hover {
        BRASS
    } else {
        IVORY
    };
    let sz = fit_size(label, font, size, r.w * 0.9);
    text_in(label, r, font, sz, color, true);
    hover && is_mouse_button_released(MouseButton::Left)
}

/// Lays out chips left to right, wrapping to new rows.
pub struct Flow {
    pub x0: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub gap: f32,
}

impl Flow {
    pub fn new(x: f32, y: f32, w: f32, h: f32, gap: f32) -> Flow {
        Flow {
            x0: x,
            x,
            y,
            w,
            h,
            gap,
        }
    }

    /// Next rectangle of width `cw` (wraps if the row is full).
    pub fn next(&mut self, cw: f32) -> Rect {
        let cw = cw.min(self.w);
        if self.x > self.x0 && self.x + cw > self.x0 + self.w {
            self.x = self.x0;
            self.y += self.h + self.gap;
        }
        let r = Rect::new(self.x, self.y, cw, self.h);
        self.x += cw + self.gap;
        r
    }

    /// Bottom of the last row.
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Shortens `s` with an ellipsis so that it fits in `max_w`.
pub fn ellipsize(s: &str, font: &Font, size: f32, max_w: f32) -> String {
    if text_width(s, font, size) <= max_w {
        return s.to_string();
    }
    let mut chars: Vec<char> = s.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let t: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if text_width(&t, font, size) <= max_w {
            return t;
        }
    }
    String::new()
}

// ----- text fields ---------------------------------------------------------------

use std::sync::atomic::AtomicBool;

/// A text field had the keyboard focus this frame (keyboard shortcuts are
/// then off).
static TEXT_FOCUS: AtomicBool = AtomicBool::new(false);

/// Call at the start of each frame.
pub fn begin_text_frame() {
    TEXT_FOCUS.store(false, Ordering::Relaxed);
}

pub fn text_focused() -> bool {
    TEXT_FOCUS.load(Ordering::Relaxed)
}

/// A one-line text input (login, chat, commands).
#[derive(Clone, Debug, Default)]
pub struct TextField {
    pub text: String,
    pub focused: bool,
    /// Shows dots instead of the characters (passwords).
    pub masked: bool,
    pub max_len: usize,
    /// Backspace held: when it started repeating.
    repeat_at: f64,
}

impl TextField {
    pub fn new(max_len: usize) -> TextField {
        TextField {
            max_len,
            ..TextField::default()
        }
    }

    pub fn masked(max_len: usize) -> TextField {
        TextField {
            masked: true,
            max_len,
            ..TextField::default()
        }
    }

    pub fn focus(&mut self, on: bool) {
        if on != self.focused {
            self.focused = on;
            miniquad::window::show_keyboard(on);
        }
    }

    /// Draws the field and handles typing. Returns true when Enter is pressed.
    pub fn draw(&mut self, r: Rect, placeholder: &str, font: &Font, size: f32) -> bool {
        let m = mouse();
        if is_mouse_button_pressed(MouseButton::Left) {
            self.focus(r.contains(m));
        }
        let mut submit = false;
        if self.focused {
            TEXT_FOCUS.store(true, Ordering::Relaxed);
            while let Some(c) = get_char_pressed() {
                if !c.is_control() && self.text.chars().count() < self.max_len.max(1) {
                    self.text.push(c);
                }
            }
            let now = get_time();
            if is_key_pressed(KeyCode::Backspace) {
                self.text.pop();
                self.repeat_at = now + 0.45;
            } else if is_key_down(KeyCode::Backspace) && now > self.repeat_at {
                self.text.pop();
                self.repeat_at = now + 0.04;
            }
            let cmd = is_key_down(KeyCode::LeftControl)
                || is_key_down(KeyCode::RightControl)
                || is_key_down(KeyCode::LeftSuper)
                || is_key_down(KeyCode::RightSuper);
            if cmd && is_key_pressed(KeyCode::V) {
                // The V itself may have been queued as a character: remove it.
                if self.text.ends_with(['v', 'V']) {
                    self.text.pop();
                }
                if let Some(clip) = miniquad::window::clipboard_get() {
                    for c in clip.chars().filter(|c| !c.is_control()) {
                        if self.text.chars().count() < self.max_len.max(1) {
                            self.text.push(c);
                        }
                    }
                }
            }
            if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) {
                submit = true;
            }
            if is_key_pressed(KeyCode::Escape) {
                self.focus(false);
            }
        }
        let radius = r.h * 0.22;
        rounded_rect(r, radius, Color::new(0.0, 0.0, 0.0, 0.32));
        rounded_outline(
            r,
            radius,
            if self.focused { 1.5 } else { 1.0 },
            if self.focused { BRASS } else { BRASS_SOFT },
        );
        let pad = r.h * 0.32;
        let inner = r.w - 2.0 * pad;
        let shown: String = if self.masked {
            "•".repeat(self.text.chars().count())
        } else {
            self.text.clone()
        };
        let baseline = r.y + r.h * 0.5 + size * 0.36;
        if shown.is_empty() && !self.focused {
            let p = ellipsize(placeholder, font, size, inner);
            text(&p, r.x + pad, baseline, font, size, MUTED);
        } else {
            // Show the end of a long text.
            let mut chars: Vec<char> = shown.chars().collect();
            while !chars.is_empty()
                && text_width(&chars.iter().collect::<String>(), font, size) > inner - size * 0.5
            {
                chars.remove(0);
            }
            let s: String = chars.iter().collect();
            text(&s, r.x + pad, baseline, font, size, IVORY);
            if self.focused && (get_time() * 2.0) as i64 % 2 == 0 {
                let x = r.x + pad + text_width(&s, font, size) + 1.0;
                draw_line(x, r.y + r.h * 0.22, x, r.y + r.h * 0.78, 1.5, BRASS);
            }
        }
        submit
    }
}
