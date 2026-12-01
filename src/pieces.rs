//! Procedural piece drawing: no image assets are needed, so the app stays a
//! single self-contained binary on every platform.

use chess_engine::{Color as Side, PieceKind};
use macroquad::prelude::*;

/// A primitive shape in unit coordinates (0..1, y pointing down).
enum Shape {
    Circle(f32, f32, f32),
    Rect(f32, f32, f32, f32),
    /// Polygon filled as a fan from its first point (which must see every
    /// edge, i.e. the polygon is star-shaped around it). The first point is
    /// not part of the outline.
    Fan(&'static [(f32, f32)]),
    /// A line drawn in the outline color (decorative detail).
    Line(f32, f32, f32, f32),
}

use Shape::*;

const BASE: [Shape; 1] = [Rect(0.22, 0.78, 0.56, 0.10)];

const PAWN: &[Shape] = &[
    Fan(&[
        (0.50, 0.65),
        (0.31, 0.79),
        (0.69, 0.79),
        (0.57, 0.50),
        (0.43, 0.50),
    ]),
    Rect(0.37, 0.47, 0.26, 0.06),
    Circle(0.50, 0.36, 0.12),
];

const ROOK: &[Shape] = &[
    Fan(&[
        (0.50, 0.58),
        (0.30, 0.79),
        (0.70, 0.79),
        (0.65, 0.38),
        (0.35, 0.38),
    ]),
    Rect(0.27, 0.27, 0.46, 0.12),
    Rect(0.27, 0.16, 0.12, 0.12),
    Rect(0.44, 0.16, 0.12, 0.12),
    Rect(0.61, 0.16, 0.12, 0.12),
    Line(0.33, 0.66, 0.67, 0.66),
];

const KNIGHT: &[Shape] = &[Fan(&[
    (0.54, 0.52),
    (0.29, 0.79),
    (0.73, 0.79),
    (0.73, 0.58),
    (0.69, 0.40),
    (0.60, 0.25),
    (0.50, 0.19),
    (0.47, 0.11),
    (0.42, 0.20),
    (0.34, 0.27),
    (0.24, 0.42),
    (0.22, 0.50),
    (0.28, 0.55),
    (0.36, 0.50),
    (0.46, 0.44),
    (0.40, 0.58),
])];

const KNIGHT_DETAILS: &[Shape] = &[Circle(0.41, 0.31, 0.025), Line(0.24, 0.47, 0.29, 0.45)];

const BISHOP: &[Shape] = &[
    Fan(&[
        (0.50, 0.65),
        (0.32, 0.79),
        (0.68, 0.79),
        (0.57, 0.50),
        (0.43, 0.50),
    ]),
    Rect(0.36, 0.47, 0.28, 0.06),
    Fan(&[
        (0.50, 0.34),
        (0.36, 0.42),
        (0.37, 0.32),
        (0.50, 0.17),
        (0.63, 0.32),
        (0.64, 0.42),
    ]),
    Circle(0.50, 0.14, 0.04),
    Line(0.52, 0.27, 0.60, 0.37),
];

const QUEEN: &[Shape] = &[
    Fan(&[
        (0.50, 0.62),
        (0.29, 0.79),
        (0.71, 0.79),
        (0.60, 0.45),
        (0.40, 0.45),
    ]),
    Fan(&[
        (0.50, 0.40),
        (0.30, 0.47),
        (0.22, 0.22),
        (0.36, 0.38),
        (0.38, 0.17),
        (0.47, 0.36),
        (0.50, 0.14),
        (0.53, 0.36),
        (0.62, 0.17),
        (0.64, 0.38),
        (0.78, 0.22),
        (0.70, 0.47),
    ]),
    Circle(0.22, 0.20, 0.04),
    Circle(0.38, 0.15, 0.04),
    Circle(0.50, 0.12, 0.04),
    Circle(0.62, 0.15, 0.04),
    Circle(0.78, 0.20, 0.04),
];

const KING: &[Shape] = &[
    Fan(&[
        (0.50, 0.62),
        (0.29, 0.79),
        (0.71, 0.79),
        (0.61, 0.47),
        (0.39, 0.47),
    ]),
    Fan(&[
        (0.50, 0.38),
        (0.30, 0.48),
        (0.25, 0.36),
        (0.31, 0.28),
        (0.42, 0.29),
        (0.50, 0.36),
        (0.58, 0.29),
        (0.69, 0.28),
        (0.75, 0.36),
        (0.70, 0.48),
    ]),
    Rect(0.46, 0.08, 0.08, 0.22),
    Rect(0.39, 0.13, 0.22, 0.07),
];

fn shapes(kind: PieceKind) -> &'static [Shape] {
    match kind {
        PieceKind::Pawn => PAWN,
        PieceKind::Knight => KNIGHT,
        PieceKind::Bishop => BISHOP,
        PieceKind::Rook => ROOK,
        PieceKind::Queen => QUEEN,
        PieceKind::King => KING,
    }
}

fn colors(side: Side) -> (Color, Color) {
    match side {
        Side::White => (
            Color::from_rgba(250, 246, 236, 255),
            Color::from_rgba(40, 36, 32, 255),
        ),
        Side::Black => (
            Color::from_rgba(44, 42, 48, 255),
            Color::from_rgba(225, 220, 210, 255),
        ),
    }
}

fn draw_shape(shape: &Shape, x: f32, y: f32, s: f32, fill: Color, line: Color, w: f32) {
    let p = |px: f32, py: f32| vec2(x + px * s, y + py * s);
    match *shape {
        Circle(cx, cy, r) => {
            let c = p(cx, cy);
            draw_circle(c.x, c.y, r * s, fill);
            draw_circle_lines(c.x, c.y, r * s, w, line);
        }
        Rect(rx, ry, rw, rh) => {
            let o = p(rx, ry);
            draw_rectangle(o.x, o.y, rw * s, rh * s, fill);
            draw_rectangle_lines(o.x, o.y, rw * s, rh * s, w * 2.0, line);
        }
        Fan(points) => {
            let center = p(points[0].0, points[0].1);
            let rim = &points[1..];
            for i in 0..rim.len() {
                let a = p(rim[i].0, rim[i].1);
                let b = p(rim[(i + 1) % rim.len()].0, rim[(i + 1) % rim.len()].1);
                draw_triangle(center, a, b, fill);
            }
            for i in 0..rim.len() {
                let a = p(rim[i].0, rim[i].1);
                let b = p(rim[(i + 1) % rim.len()].0, rim[(i + 1) % rim.len()].1);
                draw_line(a.x, a.y, b.x, b.y, w, line);
                draw_circle(a.x, a.y, w * 0.5, line);
            }
        }
        Line(x1, y1, x2, y2) => {
            let a = p(x1, y1);
            let b = p(x2, y2);
            draw_line(a.x, a.y, b.x, b.y, w, line);
        }
    }
}

/// Draws a piece filling the square whose top-left corner is (x, y).
pub fn draw_piece(kind: PieceKind, side: Side, x: f32, y: f32, size: f32) {
    let (fill, line) = colors(side);
    let w = (size * 0.035).max(1.0);
    // Soft shadow under the piece.
    draw_ellipse(
        x + size * 0.5,
        y + size * 0.87,
        size * 0.30,
        size * 0.05,
        0.0,
        Color::new(0.0, 0.0, 0.0, 0.18),
    );
    for s in BASE.iter().chain(shapes(kind)) {
        draw_shape(s, x, y, size, fill, line, w);
    }
    if kind == PieceKind::Knight {
        for s in KNIGHT_DETAILS {
            draw_shape(s, x, y, size, line, line, w);
        }
    }
}
