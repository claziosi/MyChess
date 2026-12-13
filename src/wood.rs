//! Procedural wood textures for the board and its frame, and the backdrop.
//! The board is generated at its exact pixel size. The backdrop is a small,
//! reusable gradient independent of the window size.

use macroquad::prelude::*;

// ----- noise -----------------------------------------------------------------

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 0x00ff_ffff as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (xf, yf) = (smooth(x - x.floor()), smooth(y - y.floor()));
    let a = hash(xi, yi, seed);
    let b = hash(xi + 1, yi, seed);
    let c = hash(xi, yi + 1, seed);
    let d = hash(xi + 1, yi + 1, seed);
    let top = a + (b - a) * xf;
    let bottom = c + (d - c) * xf;
    top + (bottom - top) * yf
}

fn fbm(x: f32, y: f32, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value_noise(x * freq, y * freq, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

#[derive(Clone, Copy)]
struct Rgb(f32, f32, f32);

impl Rgb {
    fn lerp(self, o: Rgb, t: f32) -> Rgb {
        Rgb(
            self.0 + (o.0 - self.0) * t,
            self.1 + (o.1 - self.1) * t,
            self.2 + (o.2 - self.2) * t,
        )
    }
    fn scale(self, k: f32) -> Rgb {
        Rgb(self.0 * k, self.1 * k, self.2 * k)
    }
}

struct Species {
    early: Rgb,
    late: Rgb,
    rings: f32,
    warp: f32,
    /// How visible the growth rings are (1 = natural, lower = smoother).
    grain: f32,
}

const MAPLE: Species = Species {
    early: Rgb(0.93, 0.81, 0.62),
    late: Rgb(0.86, 0.71, 0.50),
    rings: 0.045,
    warp: 3.0,
    grain: 1.0,
};
const WALNUT: Species = Species {
    early: Rgb(0.55, 0.36, 0.22),
    late: Rgb(0.38, 0.23, 0.13),
    rings: 0.07,
    warp: 3.6,
    grain: 1.0,
};
const MAHOGANY: Species = Species {
    early: Rgb(0.42, 0.19, 0.11),
    late: Rgb(0.27, 0.11, 0.06),
    rings: 0.05,
    warp: 4.0,
    grain: 1.0,
};
/// Light theme: pale maple and an orange cherry, with a quiet grain.
const PALE_MAPLE: Species = Species {
    early: Rgb(0.96, 0.89, 0.75),
    late: Rgb(0.92, 0.83, 0.66),
    rings: 0.035,
    warp: 2.4,
    grain: 0.55,
};
const CHERRY: Species = Species {
    early: Rgb(0.86, 0.58, 0.35),
    late: Rgb(0.76, 0.47, 0.26),
    rings: 0.04,
    warp: 2.8,
    grain: 0.6,
};
const TEAK: Species = Species {
    early: Rgb(0.50, 0.33, 0.20),
    late: Rgb(0.38, 0.24, 0.14),
    rings: 0.05,
    warp: 3.6,
    grain: 0.9,
};

/// The look of the board.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoardTheme {
    /// Maple and walnut squares in a mahogany frame (the original board).
    Walnut,
    /// Lighter wood: pale maple and orange cherry, smooth, in a teak frame.
    Maple,
}

impl BoardTheme {
    pub const ALL: [BoardTheme; 2] = [BoardTheme::Walnut, BoardTheme::Maple];

    pub fn label(self) -> &'static str {
        match self {
            BoardTheme::Walnut => crate::i18n::tr("Noyer"),
            BoardTheme::Maple => crate::i18n::tr("Érable clair"),
        }
    }
}

/// Wood color at a point. `u` runs across the grain, `v` along it (pixels).
fn wood(sp: &Species, u: f32, v: f32, scale: f32, seed: u32) -> Rgb {
    let u = u / scale;
    let v = v / scale;
    let warp = fbm(u * 0.012, v * 0.0025, seed, 4) * sp.warp;
    let t = u * sp.rings + warp * 6.0;
    let ring = 0.5 + 0.5 * (t * std::f32::consts::TAU).sin();
    let ring = ring.powf(2.2);
    let fibre = fbm(u * 0.9, v * 0.035, seed + 7, 3);
    let pores = fbm(u * 3.0, v * 0.25, seed + 13, 2);
    let base = sp
        .early
        .lerp(sp.late, (ring * 0.85 + (fibre - 0.5) * 0.35) * sp.grain);
    base.scale(1.0 - 0.06 * sp.grain + 0.12 * sp.grain * pores)
}

fn put(buf: &mut [u8], w: usize, x: usize, y: usize, c: Rgb) {
    let i = (y * w + x) * 4;
    buf[i] = (c.0.clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 1] = (c.1.clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 2] = (c.2.clamp(0.0, 1.0) * 255.0) as u8;
    buf[i + 3] = 255;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BoardSpec {
    sq: u32,
    border: u32,
    theme: BoardTheme,
}

/// Keep a single CPU job in flight. OpenGL textures are only ever created
/// on the main thread, and stale results never replace the current board.
#[derive(Default)]
pub struct BoardCache {
    current: Option<(BoardSpec, Texture2D)>,
    pending: Option<(BoardSpec, f64)>,
    worker: Option<std::thread::JoinHandle<(BoardSpec, Image)>>,
}

impl BoardCache {
    fn upload(&mut self, spec: BoardSpec, pixels: Image) {
        let tex = Texture2D::from_image(&pixels);
        tex.set_filter(FilterMode::Linear);
        self.current = Some((spec, tex));
    }

    pub fn texture(&mut self, sq: u32, border: u32, theme: BoardTheme) -> &Texture2D {
        let wanted = BoardSpec { sq, border, theme };
        if self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            let job = self.worker.take().unwrap();
            if let Ok((spec, image)) = job.join() {
                if spec == wanted {
                    self.upload(spec, image);
                }
            }
        }
        // On launch or a theme change, show a small preview immediately.
        // On a resize, stretch the previous board until the window settles.
        if self.current.as_ref().is_none_or(|(s, _)| s.theme != theme) {
            let preview = if sq <= 40 {
                wanted
            } else {
                BoardSpec {
                    sq: 40,
                    border: 13,
                    theme,
                }
            };
            self.upload(preview, board_image(preview));
        }
        let now = get_time();
        if self
            .current
            .as_ref()
            .is_some_and(|(spec, _)| *spec == wanted)
        {
            self.pending = None;
        } else if let Some((_, since)) = self.pending.filter(|(s, _)| *s == wanted) {
            if self.worker.is_none() && now - since >= 0.15 {
                let job = std::thread::Builder::new()
                    .name("board".into())
                    .spawn(move || (wanted, board_image(wanted)));
                match job {
                    Ok(job) => self.worker = Some(job),
                    Err(_) => self.upload(wanted, board_image(wanted)),
                }
            }
        } else {
            self.pending = Some((wanted, now));
        }
        &self.current.as_ref().unwrap().1
    }
}

/// Generates the full board image: a mahogany frame of `border` pixels around
/// 8x8 inlaid squares of `sq` pixels (maple and walnut).
fn board_image(BoardSpec { sq, border, theme }: BoardSpec) -> Image {
    let (light_sp, dark_sp, frame_sp) = match theme {
        BoardTheme::Walnut => (&MAPLE, &WALNUT, &MAHOGANY),
        BoardTheme::Maple => (&PALE_MAPLE, &CHERRY, &TEAK),
    };
    let seam = if theme == BoardTheme::Maple {
        0.93
    } else {
        0.82
    };
    let inner = sq * 8;
    let size = inner + 2 * border;
    let w = size as usize;
    let mut buf = vec![0u8; w * w * 4];
    // Grain scale relative to a 80px square so the look is size-independent.
    let scale = sq as f32 / 80.0;
    let b = border as f32;
    let s = size as f32;

    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let inside = x >= border && y >= border && x < border + inner && y < border + inner;
            let c = if inside {
                let lx = x - border;
                let ly = y - border;
                let (file, row) = (lx / sq, ly / sq);
                let light = (file + row) % 2 == 0;
                let seed = 17 + file * 31 + row * 7;
                let sp = if light { light_sp } else { dark_sp };
                // Grain runs vertically; each square has its own offset.
                let mut c = wood(
                    sp,
                    fx + seed as f32 * 37.0 * scale,
                    fy + seed as f32 * 91.0 * scale,
                    scale,
                    seed,
                );
                // Thin dark seam between squares (inlay).
                let (px, py) = (lx % sq, ly % sq);
                let edge = px.min(py).min(sq - 1 - px).min(sq - 1 - py);
                if edge == 0 {
                    c = c.scale(seam);
                }
                // Varnish: a soft light sheen from the top-left.
                let sheen = 1.0 + 0.06 * (1.0 - (fx + fy) / (2.0 * s));
                c.scale(sheen)
            } else {
                // Frame: grain follows each side of the frame (mitred corners).
                let dx = fx.min(s - fx);
                let dy = fy.min(s - fy);
                let horizontal = dy < dx;
                let (u, v) = if horizontal { (fy, fx) } else { (fx, fy) };
                let seed = if horizontal { 3 } else { 5 };
                let mut c = wood(frame_sp, u * 1.3, v, scale, seed);
                // Bevel: outer and inner edges catch light / shadow.
                let d = dx.min(dy); // distance to the outer edge
                let inner_d = b - d; // distance to the playing area
                let bevel = (d / (b * 0.18)).min(1.0);
                c = c.scale(0.75 + 0.25 * bevel);
                if inner_d < b * 0.10 {
                    c = c.scale(0.80);
                }
                // Light from the top-left, shade on the bottom-right.
                let top_left = fx < s - fy;
                c.scale(if top_left { 1.05 } else { 0.92 })
            };
            put(&mut buf, w, x as usize, y as usize, c);
        }
    }

    // A fine gold fillet between frame and squares.
    let gold = Rgb(0.80, 0.64, 0.33);
    let g0 = border.saturating_sub((border / 14).max(2));
    let g1 = border.saturating_sub(1);
    for y in g0..size - g0 {
        for x in g0..size - g0 {
            let ring = x < g1 || y < g1 || x >= size - g1 || y >= size - g1;
            if ring {
                put(&mut buf, w, x as usize, y as usize, gold);
            }
        }
    }

    Image {
        bytes: buf,
        width: size as u16,
        height: size as u16,
    }
}

/// A soft vignette, reused across window resizes and resolution changes.
pub fn backdrop_texture() -> Texture2D {
    let (tw, th) = (384, 256);
    let mut buf = vec![0u8; (tw * th * 4) as usize];
    let center = vec2(tw as f32 * 0.4, th as f32 * 0.35);
    let reach = (tw as f32).hypot(th as f32) * 0.75;
    for y in 0..th {
        for x in 0..tw {
            let d = vec2(x as f32, y as f32).distance(center) / reach;
            let k = (1.0 - d * d).clamp(0.0, 1.0);
            let n = fbm(x as f32 * 0.05, y as f32 * 0.05, 99, 3);
            let c = Rgb(0.026, 0.052, 0.052)
                .lerp(Rgb(0.095, 0.176, 0.158), k)
                .scale(0.96 + 0.08 * n);
            put(&mut buf, tw as usize, x as usize, y as usize, c);
        }
    }
    let tex = Texture2D::from_rgba8(tw as u16, th as u16, &buf);
    tex.set_filter(FilterMode::Linear);
    tex
}
