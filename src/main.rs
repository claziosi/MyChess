//! MyChess: a cross-platform chess game (Android, iOS, Windows, macOS, Linux)
//! written in Rust with macroquad. All rules live in the `chess-engine` crate;
//! this crate handles layout, input and rendering.

mod assets;
mod opponents;
mod ui;
mod wood;

use assets::{Fonts, PieceArt, PieceSet, Portraits};
use chess_engine::{
    Color as Side, DrawReason, Game, GameStatus, Move, MoveKind, Piece, PieceKind, Searcher, Square,
};
use macroquad::prelude::*;
use opponents::OPPONENTS;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use ui::*;

const MOVE_ANIM_SECS: f64 = 0.22;
/// Portrait layout: height (in text units) of the status + moves block and
/// of the button grid under the board.
const PORTRAIT_INFO_UNITS: f32 = 3.6;
const PORTRAIT_BUTTONS_UNITS: f32 = 8.6;

// ----- state -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    VsComputer,
    TwoPlayers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    NewGame,
    Undo,
    ToggleColor,
    ToggleMode,
    ChooseOpponent,
    TogglePieces,
    Flip,
}

struct AiJob {
    rx: Receiver<Option<Move>>,
    started: f64,
    stop: Arc<AtomicBool>,
}

impl Drop for AiJob {
    /// A dropped job (new game, undo...) stops its search right away.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Search statistics shown discreetly under the computer's name.
#[derive(Clone, Copy)]
struct ThinkStats {
    nps: u64,
    depth: u32,
}

/// Transposition table size for the in-app engine.
const ENGINE_HASH_MB: usize = 32;

/// Pieces sliding from one square to another.
struct Anim {
    slides: Vec<(Piece, Square, Square)>,
    start: f64,
}

struct App {
    game: Game,
    mode: Mode,
    human: Side,
    /// Index in `OPPONENTS` of the computer opponent.
    opponent: usize,
    /// The opponent picker is shown.
    picker_open: bool,
    piece_set: PieceSet,
    /// When true, black is shown at the bottom.
    flipped: bool,
    selected: Option<Square>,
    targets: Vec<Move>,
    /// Square where a drag started, if the user is dragging a piece.
    dragging: Option<Square>,
    /// Pawn move waiting for the user to choose a promotion piece.
    promotion: Option<(Square, Square)>,
    /// The promotion picker ignores the tap that opened it.
    promotion_armed: bool,
    /// The end-of-game card was closed by the user.
    result_dismissed: bool,
    ai: Option<AiJob>,
    anim: Option<Anim>,
    /// The engine is kept between moves so its hash table stays warm.
    searcher: Arc<Mutex<Searcher>>,
    stats: Arc<Mutex<Option<ThinkStats>>>,
}

/// Graphics resources that depend on the screen size.
struct Gfx {
    fonts: Fonts,
    art: PieceArt,
    portraits: Portraits,
    board: Option<(u32, u32, Texture2D)>,
    backdrop: Option<(u32, u32, Texture2D)>,
}

impl Gfx {
    fn board(&mut self, sq: u32, border: u32) -> &Texture2D {
        let stale = self
            .board
            .as_ref()
            .is_none_or(|(s, b, _)| *s != sq || *b != border);
        if stale {
            self.board = Some((sq, border, wood::board_texture(sq, border)));
        }
        &self.board.as_ref().unwrap().2
    }

    fn backdrop(&mut self, w: u32, h: u32) -> &Texture2D {
        let stale = self
            .backdrop
            .as_ref()
            .is_none_or(|(bw, bh, _)| *bw != w || *bh != h);
        if stale {
            self.backdrop = Some((w, h, wood::backdrop_texture(w, h)));
        }
        &self.backdrop.as_ref().unwrap().2
    }
}

/// Screen geometry computed every frame (handles rotation and resizing).
struct Layout {
    portrait: bool,
    /// Top-left of the 8x8 playing area.
    board_x: f32,
    board_y: f32,
    sq: f32,
    border: f32,
    /// Base text size.
    unit: f32,
    /// Landscape: side panel. Portrait: area below the board.
    panel: Rect,
    /// Player strips (top = opponent side of the board).
    top_strip: Rect,
    bottom_strip: Rect,
}

impl Layout {
    fn compute() -> Layout {
        let (w, h) = (screen_width(), screen_height());
        let m = (w.min(h) * 0.025).max(8.0);
        if w > h * 1.1 {
            // Landscape: board on the left, panel on the right.
            let panel_w = (w * 0.31).clamp(260.0, 460.0);
            let avail_w = w - panel_w - 3.0 * m;
            let avail_h = h - 2.0 * m;
            let total = avail_w.min(avail_h);
            let sq = (total / (8.0 + 2.0 * 0.42)).floor();
            let border = (sq * 0.42).floor();
            let size = 8.0 * sq + 2.0 * border;
            let bx = (m + (avail_w - size) / 2.0).floor();
            let by = ((h - size) / 2.0).floor();
            let panel = Rect::new(w - panel_w - m, m, panel_w, h - 2.0 * m);
            let unit = (panel_w / 17.0).clamp(13.0, 26.0).round();
            let strip_h = unit * 3.0;
            Layout {
                portrait: false,
                board_x: bx + border,
                board_y: by + border,
                sq,
                border,
                unit,
                panel,
                top_strip: Rect::new(
                    panel.x + unit,
                    panel.y + unit * 4.2,
                    panel.w - 2.0 * unit,
                    strip_h,
                ),
                bottom_strip: Rect::new(panel.x + unit, 0.0, panel.w - 2.0 * unit, strip_h),
            }
        } else {
            // Portrait (phones): strips above/below the board, panel underneath.
            let unit = (w.min(h * 0.6) / 24.0).clamp(13.0, 34.0).round();
            let strip_h = unit * 2.6;
            let safe_top = m * 2.5; // room for status bars / notches
            let below = PORTRAIT_INFO_UNITS * unit + PORTRAIT_BUTTONS_UNITS * unit;
            let gap = m * 0.6;
            let avail_w = w - 2.0 * m;
            let avail_h = h - safe_top - 2.0 * strip_h - below - 4.0 * gap - m;
            let total = avail_w.min(avail_h);
            let sq = (total / (8.0 + 2.0 * 0.42)).floor();
            let border = (sq * 0.42).floor();
            let size = 8.0 * sq + 2.0 * border;
            // Center the whole column vertically in the remaining space.
            let content = 2.0 * strip_h + size + below + 3.0 * gap;
            let top = (safe_top + (h - safe_top - m - content) * 0.45)
                .max(safe_top)
                .floor();
            let bx = ((w - size) / 2.0).floor();
            let by = (top + strip_h + gap).floor();
            let top_strip = Rect::new(bx, top, size, strip_h);
            let bottom_strip = Rect::new(bx, by + size + gap, size, strip_h);
            let py = bottom_strip.y + strip_h + gap;
            let panel = Rect::new(bx, py, size, below);
            Layout {
                portrait: true,
                board_x: bx + border,
                board_y: by + border,
                sq,
                border,
                unit,
                panel,
                top_strip,
                bottom_strip,
            }
        }
    }

    fn board_rect(&self) -> Rect {
        Rect::new(
            self.board_x - self.border,
            self.board_y - self.border,
            8.0 * self.sq + 2.0 * self.border,
            8.0 * self.sq + 2.0 * self.border,
        )
    }

    fn play_area(&self) -> Rect {
        Rect::new(self.board_x, self.board_y, 8.0 * self.sq, 8.0 * self.sq)
    }
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::White => "Blancs",
        Side::Black => "Noirs",
    }
}

/// Positions per second, in the French style: "850 k pos/s", "1,2 M pos/s".
fn format_nps(nps: u64) -> String {
    if nps >= 1_000_000 {
        format!("{:.1} M pos/s", nps as f64 / 1e6).replace('.', ",")
    } else {
        format!("{} k pos/s", nps / 1000)
    }
}

fn piece_points(kind: PieceKind) -> i32 {
    match kind {
        PieceKind::Pawn => 1,
        PieceKind::Knight | PieceKind::Bishop => 3,
        PieceKind::Rook => 5,
        PieceKind::Queen => 9,
        PieceKind::King => 0,
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl App {
    fn new() -> App {
        // Desktop debugging aid: start from a custom position.
        let game = std::env::var("MYCHESS_FEN")
            .ok()
            .and_then(|fen| chess_engine::Position::from_fen(&fen).ok())
            .map(Game::from_position)
            .unwrap_or_default();
        App {
            game,
            mode: Mode::VsComputer,
            human: Side::White,
            opponent: 3,
            picker_open: false,
            piece_set: PieceSet::Classic,
            flipped: false,
            selected: None,
            targets: Vec::new(),
            dragging: None,
            promotion: None,
            promotion_armed: false,
            result_dismissed: false,
            ai: None,
            anim: None,
            searcher: Arc::new(Mutex::new(Searcher::new(ENGINE_HASH_MB))),
            stats: Arc::new(Mutex::new(None)),
        }
    }

    fn reset_selection(&mut self) {
        self.selected = None;
        self.targets.clear();
        self.dragging = None;
        self.promotion = None;
    }

    fn new_game(&mut self) {
        self.game = Game::new();
        self.ai = None; // a running search is stopped and its result dropped
        self.anim = None;
        *self.stats.lock().unwrap() = None;
        let searcher = self.searcher.clone();
        // Clearing waits for a stopped search to release the engine, so do it
        // off the UI thread.
        std::thread::spawn(move || searcher.lock().unwrap().clear());
        self.result_dismissed = false;
        self.flipped = self.mode == Mode::VsComputer && self.human == Side::Black;
        self.reset_selection();
    }

    fn is_human_turn(&self) -> bool {
        self.mode == Mode::TwoPlayers || self.game.side_to_move() == self.human
    }

    fn undo(&mut self) {
        self.ai = None;
        self.anim = None;
        self.result_dismissed = false;
        self.reset_selection();
        match self.mode {
            Mode::TwoPlayers => {
                self.game.undo();
            }
            Mode::VsComputer => {
                // Take back moves until it is the human's turn again.
                if self.game.undo() {
                    while self.game.side_to_move() != self.human && self.game.undo() {}
                }
            }
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::NewGame => self.new_game(),
            Action::Undo => self.undo(),
            Action::ToggleColor => {
                self.human = self.human.opposite();
                self.new_game();
            }
            Action::ToggleMode => {
                self.mode = match self.mode {
                    Mode::VsComputer => Mode::TwoPlayers,
                    Mode::TwoPlayers => Mode::VsComputer,
                };
                self.new_game();
            }
            Action::ChooseOpponent => self.picker_open = true,
            Action::TogglePieces => self.piece_set = self.piece_set.next(),
            Action::Flip => self.flipped = !self.flipped,
        }
    }

    /// Plays a legal move, optionally with a sliding animation.
    fn play(&mut self, m: Move, animate: bool) {
        let pos = *self.game.position();
        if self.game.play(m).is_err() {
            return;
        }
        self.anim = None;
        if animate {
            if let Some(p) = pos.piece_at(m.from) {
                let mut slides = vec![(p, m.from, m.to)];
                let rank = m.from.rank();
                let rook = Piece::new(p.color, PieceKind::Rook);
                match m.kind {
                    MoveKind::CastleKingside => {
                        slides.push((rook, Square::new(7, rank), Square::new(5, rank)))
                    }
                    MoveKind::CastleQueenside => {
                        slides.push((rook, Square::new(0, rank), Square::new(3, rank)))
                    }
                    _ => {}
                }
                self.anim = Some(Anim {
                    slides,
                    start: get_time(),
                });
            }
        }
    }

    // ----- AI ------------------------------------------------------------------

    fn update_ai(&mut self) {
        if self.mode != Mode::VsComputer || self.game.status().is_over() {
            self.ai = None;
            return;
        }
        if self.game.side_to_move() == self.human {
            return;
        }
        match &self.ai {
            None => {
                // Search on a background thread so the UI never freezes.
                let pos = *self.game.position();
                let history = self.game.history_hashes();
                let level = chess_engine::strength(OPPONENTS[self.opponent].strength);
                let stop = Arc::new(AtomicBool::new(false));
                let (searcher, stats) = (self.searcher.clone(), self.stats.clone());
                let job_stop = stop.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let mut searcher = searcher.lock().unwrap();
                    let m = chess_engine::think(&mut searcher, &pos, &history, level, stop, |i| {
                        *stats.lock().unwrap() = Some(ThinkStats {
                            nps: i.nps(),
                            depth: i.depth,
                        });
                    });
                    let _ = tx.send(m);
                });
                self.ai = Some(AiJob {
                    rx,
                    started: get_time(),
                    stop: job_stop,
                });
            }
            Some(job) => {
                // Leave a short pause so the player's own move is seen first.
                if get_time() - job.started < 0.45 {
                    return;
                }
                match job.rx.try_recv() {
                    Ok(Some(m)) => {
                        self.ai = None;
                        self.play(m, true);
                    }
                    Ok(None) | Err(TryRecvError::Disconnected) => self.ai = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
    }

    // ----- geometry ------------------------------------------------------------

    fn square_at(&self, l: &Layout, pos: Vec2) -> Option<Square> {
        let fx = ((pos.x - l.board_x) / l.sq).floor();
        let fy = ((pos.y - l.board_y) / l.sq).floor();
        if !(0.0..8.0).contains(&fx) || !(0.0..8.0).contains(&fy) {
            return None;
        }
        let (file, rank) = if self.flipped {
            (7 - fx as u8, fy as u8)
        } else {
            (fx as u8, 7 - fy as u8)
        };
        Some(Square::new(file, rank))
    }

    fn square_origin(&self, l: &Layout, sq: Square) -> Vec2 {
        let (col, row) = if self.flipped {
            (7 - sq.file(), sq.rank())
        } else {
            (sq.file(), 7 - sq.rank())
        };
        vec2(l.board_x + col as f32 * l.sq, l.board_y + row as f32 * l.sq)
    }

    // ----- input ---------------------------------------------------------------

    fn select(&mut self, sq: Square) {
        self.selected = Some(sq);
        self.targets = self
            .game
            .legal_moves()
            .into_iter()
            .filter(|m| m.from == sq)
            .collect();
    }

    /// Tries to move the selected piece to `to`. Returns true if handled.
    fn try_move_to(&mut self, to: Square, animate: bool) -> bool {
        let Some(from) = self.selected else {
            return false;
        };
        let candidates: Vec<Move> = self
            .targets
            .iter()
            .copied()
            .filter(|m| m.to == to)
            .collect();
        match candidates.len() {
            0 => false,
            1 => {
                self.reset_selection();
                self.play(candidates[0], animate);
                true
            }
            _ => {
                // Several moves to the same square = promotion choice.
                self.promotion = Some((from, to));
                self.promotion_armed = false;
                self.dragging = None;
                true
            }
        }
    }

    fn handle_board_input(&mut self, l: &Layout) {
        if !self.is_human_turn() || self.game.status().is_over() {
            return;
        }
        let mouse = Vec2::from(mouse_position());

        if is_mouse_button_pressed(MouseButton::Left) {
            let Some(sq) = self.square_at(l, mouse) else {
                // Taps outside the board (buttons...) keep the selection.
                if !l.board_rect().contains(mouse) {
                    return;
                }
                self.reset_selection();
                return;
            };
            if self.try_move_to(sq, true) {
                return;
            }
            let own = self
                .game
                .position()
                .piece_at(sq)
                .is_some_and(|p| p.color == self.game.side_to_move());
            if own {
                self.select(sq);
                self.dragging = Some(sq);
            } else {
                self.reset_selection();
            }
        }

        if is_mouse_button_released(MouseButton::Left) {
            if let Some(start) = self.dragging.take() {
                let dropped = self.square_at(l, mouse).filter(|&sq| sq != start);
                if let Some(sq) = dropped {
                    if !self.try_move_to(sq, false) {
                        self.reset_selection();
                    }
                }
            }
        }
    }

    // ----- drawing: board ------------------------------------------------------

    fn draw_board(&self, l: &Layout, gfx: &mut Gfx) {
        let br = l.board_rect();
        soft_shadow(br, l.sq * 0.08, l.sq * 0.35, vec2(0.0, l.sq * 0.12), 0.55);
        let tex = gfx.board(l.sq as u32, l.border as u32).clone();
        draw_texture(&tex, br.x, br.y, WHITE);

        // Coordinates engraved in the frame.
        let fsize = (l.border * 0.52).round().max(10.0);
        let coord = Color::new(0.95, 0.84, 0.62, 0.92);
        for i in 0..8u8 {
            let (file, rank) = if self.flipped { (7 - i, i) } else { (i, 7 - i) };
            let f = ((b'a' + file) as char).to_string();
            let r = ((b'1' + rank) as char).to_string();
            let cx = l.board_x + (i as f32 + 0.5) * l.sq;
            let cy = l.board_y + (i as f32 + 0.5) * l.sq;
            let fw = text_width(&f, &gfx.fonts.bold, fsize);
            let below = Rect::new(cx - fw / 2.0, l.board_y + 8.0 * l.sq, fw, l.border);
            text_in(&f, below, &gfx.fonts.bold, fsize, coord, false);
            let rw = text_width(&r, &gfx.fonts.bold, fsize);
            let left = Rect::new(br.x + (l.border - rw) / 2.0, cy - l.sq / 2.0, rw, l.sq);
            text_in(&r, left, &gfx.fonts.bold, fsize, coord, false);
        }

        // Square highlights.
        let tint = |sq: Square, c: Color| {
            let o = self.square_origin(l, sq);
            draw_rectangle(o.x, o.y, l.sq, l.sq, c);
        };
        if let Some(m) = self.game.last_move() {
            tint(m.from, Color::new(1.0, 0.82, 0.35, 0.30));
            tint(m.to, Color::new(1.0, 0.82, 0.35, 0.42));
        }
        if let Some(sq) = self.selected {
            tint(sq, Color::new(0.45, 0.80, 0.55, 0.42));
        }

        // King in check: a red glow.
        let pos = self.game.position();
        if self.game.is_check() {
            if let Some(k) = pos.king_square(pos.side_to_move()) {
                let c = self.square_origin(l, k) + vec2(l.sq, l.sq) * 0.5;
                for i in 0..10 {
                    let t = i as f32 / 10.0;
                    draw_circle(
                        c.x,
                        c.y,
                        l.sq * (0.62 - 0.5 * t),
                        Color::new(0.95, 0.10 + 0.2 * t, 0.05, 0.07 + 0.03 * t),
                    );
                }
            }
        }

        // Drag target outline.
        let mouse = Vec2::from(mouse_position());
        let dragging_now = self.dragging.is_some() && is_mouse_button_down(MouseButton::Left);
        if dragging_now {
            if let Some(sq) = self.square_at(l, mouse) {
                if self.targets.iter().any(|m| m.to == sq) {
                    let o = self.square_origin(l, sq);
                    draw_rectangle_lines(
                        o.x,
                        o.y,
                        l.sq,
                        l.sq,
                        (l.sq * 0.06).max(2.0),
                        Color::new(1.0, 0.95, 0.8, 0.7),
                    );
                }
            }
        }

        // Pieces.
        let now = get_time();
        let anim_t = self
            .anim
            .as_ref()
            .map(|a| ((now - a.start) / MOVE_ANIM_SECS).clamp(0.0, 1.0) as f32)
            .filter(|t| *t < 1.0);
        let animated: Vec<Square> = match (anim_t, &self.anim) {
            (Some(_), Some(a)) => a.slides.iter().map(|s| s.2).collect(),
            _ => Vec::new(),
        };
        for (sq, piece) in pos.pieces() {
            if (dragging_now && self.dragging == Some(sq)) || animated.contains(&sq) {
                continue;
            }
            let o = self.square_origin(l, sq);
            self.draw_piece(gfx, piece, o, l.sq, 1.0);
        }
        if let (Some(t), Some(a)) = (anim_t, &self.anim) {
            let k = ease_out(t);
            for &(piece, from, to) in &a.slides {
                let o = self
                    .square_origin(l, from)
                    .lerp(self.square_origin(l, to), k);
                // Draw the moved piece as it is now (e.g. promoted).
                let shown = pos.piece_at(to).unwrap_or(piece);
                self.draw_piece(gfx, shown, o, l.sq, 1.0);
            }
        }

        // Legal move hints.
        for m in &self.targets {
            let o = self.square_origin(l, m.to);
            let c = o + vec2(l.sq, l.sq) * 0.5;
            if pos.is_capture(*m) {
                // Corner wedges around the capturable piece.
                let s = l.sq * 0.24;
                let col = Color::new(0.08, 0.05, 0.02, 0.40);
                let (x0, y0, x1, y1) = (o.x, o.y, o.x + l.sq, o.y + l.sq);
                draw_triangle(vec2(x0, y0), vec2(x0 + s, y0), vec2(x0, y0 + s), col);
                draw_triangle(vec2(x1, y0), vec2(x1 - s, y0), vec2(x1, y0 + s), col);
                draw_triangle(vec2(x0, y1), vec2(x0 + s, y1), vec2(x0, y1 - s), col);
                draw_triangle(vec2(x1, y1), vec2(x1 - s, y1), vec2(x1, y1 - s), col);
            } else {
                draw_circle(c.x, c.y, l.sq * 0.17, Color::new(0.08, 0.05, 0.02, 0.18));
                draw_circle(c.x, c.y, l.sq * 0.14, Color::new(0.08, 0.05, 0.02, 0.22));
            }
        }

        // The dragged piece, a bit larger and above the finger.
        if dragging_now {
            if let Some(p) = self.dragging.and_then(|sq| pos.piece_at(sq)) {
                let size = l.sq * 1.2;
                let o = mouse - vec2(size / 2.0, size * 0.75);
                self.draw_piece(gfx, p, o, size, 1.0);
            }
        }
    }

    fn draw_piece(&self, gfx: &mut Gfx, p: Piece, o: Vec2, size: f32, alpha: f32) {
        let tex = gfx
            .art
            .texture(self.piece_set, p.color, p.kind, size)
            .clone();
        let params = || DrawTextureParams {
            dest_size: Some(vec2(size, size)),
            ..Default::default()
        };
        // Soft shadow: the silhouette tinted black, offset down-right.
        let off = (size * 0.03).max(1.0);
        draw_texture_ex(
            &tex,
            o.x + off,
            o.y + off * 1.4,
            Color::new(0.0, 0.0, 0.0, 0.30 * alpha),
            params(),
        );
        draw_texture_ex(
            &tex,
            o.x.round(),
            o.y.round(),
            Color::new(1.0, 1.0, 1.0, alpha),
            params(),
        );
    }

    // ----- drawing: panel ------------------------------------------------------

    fn status_text(&self) -> (String, Color) {
        match self.game.status() {
            GameStatus::Checkmate { winner } => (
                format!("Échec et mat ! Les {} gagnent.", side_name(winner)),
                BRASS,
            ),
            GameStatus::Draw(r) => (format!("Partie nulle : {}.", draw_reason(r)), BRASS),
            GameStatus::Ongoing => {
                let stm = self.game.side_to_move();
                let mut s = if self.mode == Mode::VsComputer && stm != self.human {
                    let dots = ((get_time() * 2.5) as usize % 3) + 1;
                    format!(
                        "{} réfléchit{}",
                        OPPONENTS[self.opponent].name,
                        ".".repeat(dots)
                    )
                } else if self.mode == Mode::VsComputer {
                    "À vous de jouer".to_string()
                } else {
                    format!("Aux {} de jouer", side_name(stm))
                };
                if self.game.is_check() {
                    s.push_str(" · Échec !");
                }
                (s, IVORY)
            }
        }
    }

    /// Pieces of `victim_color` that have been captured, and the material
    /// balance in favour of the other side.
    fn captured(&self, victim_color: Side) -> (Vec<PieceKind>, i32) {
        let start = [8, 2, 2, 2, 1];
        let kinds = [
            PieceKind::Pawn,
            PieceKind::Knight,
            PieceKind::Bishop,
            PieceKind::Rook,
            PieceKind::Queen,
        ];
        let pos = self.game.position();
        let count = |c: Side, k: PieceKind| {
            pos.pieces()
                .filter(|(_, p)| p.color == c && p.kind == k)
                .count()
        };
        let mut list = Vec::new();
        for (i, &k) in kinds.iter().enumerate() {
            let missing = start[i] - count(victim_color, k) as i32;
            for _ in 0..missing.max(0) {
                list.push(k);
            }
        }
        list.reverse(); // most valuable first
        let material = |c: Side| -> i32 {
            kinds
                .iter()
                .map(|&k| count(c, k) as i32 * piece_points(k))
                .sum()
        };
        let diff = material(victim_color.opposite()) - material(victim_color);
        (list, diff)
    }

    fn player_label(&self, side: Side) -> (String, String) {
        match self.mode {
            Mode::TwoPlayers => (
                format!("Joueur {}", if side == Side::White { 1 } else { 2 }),
                side_name(side).to_string(),
            ),
            Mode::VsComputer if side == self.human => {
                ("Vous".to_string(), side_name(side).to_string())
            }
            Mode::VsComputer => {
                let o = &OPPONENTS[self.opponent];
                let sub = match *self.stats.lock().unwrap() {
                    // Like analysis engines: speed and depth, kept discreet.
                    Some(st) => format!(
                        "≈ {} Elo · {} · prof. {}",
                        o.elo,
                        format_nps(st.nps),
                        st.depth
                    ),
                    None => format!("{} · ≈ {} Elo", side_name(side), o.elo),
                };
                (o.name.to_string(), sub)
            }
        }
    }

    fn draw_strip(&self, r: Rect, side: Side, l: &Layout, gfx: &mut Gfx) {
        let active = !self.game.status().is_over() && self.game.side_to_move() == side;
        rounded_rect(r, r.h * 0.22, CARD_BG);
        if active {
            rounded_outline(r, r.h * 0.22, 1.5, BRASS_SOFT);
        }
        let pad = r.h * 0.16;
        // Avatar: a king of that color on a round wooden medallion.
        let av = r.h - 2.0 * pad;
        let c = vec2(r.x + pad + av / 2.0, r.y + r.h / 2.0);
        draw_circle(
            c.x,
            c.y,
            av / 2.0,
            if side == Side::White {
                Color::new(0.80, 0.66, 0.46, 1.0)
            } else {
                Color::new(0.30, 0.19, 0.11, 1.0)
            },
        );
        if self.mode == Mode::VsComputer && side != self.human {
            let tex = gfx.portraits.texture(self.opponent, av);
            draw_texture(tex, c.x - av / 2.0, c.y - av / 2.0, WHITE);
        } else {
            let king = Piece::new(side, PieceKind::King);
            let ks = av * 0.78;
            self.draw_piece(gfx, king, c - vec2(ks / 2.0, ks / 2.0), ks, 1.0);
        }
        draw_circle_lines(
            c.x,
            c.y,
            av / 2.0,
            1.5,
            if active { BRASS } else { BRASS_SOFT },
        );

        let (name, sub) = self.player_label(side);
        let tx = r.x + pad * 2.0 + av;
        let name_size = (l.unit * 1.05).round();
        text(
            &name,
            tx,
            r.y + r.h * 0.45,
            &gfx.fonts.bold,
            name_size,
            if active { BRASS } else { IVORY },
        );
        let sub_size = (l.unit * 0.78).round();
        text(
            &sub,
            tx,
            r.y + r.h * 0.78,
            &gfx.fonts.regular,
            sub_size,
            MUTED,
        );

        // Captured pieces on the right, with the material balance.
        let (caps, diff) = self.captured(side.opposite());
        let icon = (r.h * 0.56).round();
        let mut x = r.x + r.w - pad;
        if diff > 0 {
            let t = format!("+{diff}");
            let w = text_width(&t, &gfx.fonts.bold, sub_size);
            x -= w;
            text(&t, x, r.y + r.h * 0.62, &gfx.fonts.bold, sub_size, MUTED);
            x -= pad * 0.6;
        }
        let name_w = text_width(&name, &gfx.fonts.bold, name_size).max(text_width(
            &sub,
            &gfx.fonts.regular,
            sub_size,
        ));
        let min_x = tx + name_w + pad;
        // Same pieces overlap; a small gap separates different kinds. The
        // spacing shrinks if many pieces were taken.
        let avail = (x - min_x).max(0.0);
        let kinds_changes = caps.windows(2).filter(|w| w[0] != w[1]).count() as f32;
        let n = caps.len() as f32;
        let natural = icon + (n - 1.0).max(0.0) * icon * 0.42 + kinds_changes * icon * 0.22;
        let k = if natural > avail && n > 1.0 {
            ((avail - icon) / (natural - icon)).max(0.3)
        } else {
            1.0
        };
        let (overlap, group_gap) = (icon * 0.42 * k, icon * 0.22 * k);
        let mut offsets = Vec::with_capacity(caps.len());
        let mut cursor = 0.0;
        for (i, kind) in caps.iter().enumerate() {
            if i > 0 {
                cursor += overlap + if caps[i - 1] != *kind { group_gap } else { 0.0 };
            }
            offsets.push(cursor);
        }
        let start = (x - (cursor + icon)).max(min_x);
        let dark = side.opposite() == Side::Black;
        for (kind, off) in caps.iter().zip(&offsets) {
            let ix = (start + off).round();
            let iy = (r.y + (r.h - icon) / 2.0).round();
            let p = Piece::new(side.opposite(), *kind);
            let tex = gfx
                .art
                .texture(self.piece_set, p.color, p.kind, icon)
                .clone();
            if dark {
                // A faint light halo keeps dark pieces readable on the dark card.
                let g = icon * 1.12;
                let d = (g - icon) / 2.0;
                draw_texture_ex(
                    &tex,
                    ix - d,
                    iy - d,
                    Color::new(0.95, 0.85, 0.65, 0.25),
                    DrawTextureParams {
                        dest_size: Some(vec2(g, g)),
                        ..Default::default()
                    },
                );
            }
            draw_texture_ex(
                &tex,
                ix,
                iy,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(icon, icon)),
                    ..Default::default()
                },
            );
        }
    }

    fn move_rows(&self) -> Vec<(usize, String, String)> {
        self.game
            .san_history()
            .chunks(2)
            .enumerate()
            .map(|(i, c)| {
                let black = c.get(1).map(|m| french_san(m)).unwrap_or_default();
                (i + 1, french_san(&c[0]), black)
            })
            .collect()
    }

    fn buttons(&self) -> Vec<(String, Action, bool)> {
        let mut b = vec![
            ("Nouvelle partie".to_string(), Action::NewGame, true),
            ("Annuler".to_string(), Action::Undo, false),
            (
                match self.mode {
                    Mode::VsComputer => "Contre l'ordinateur".to_string(),
                    Mode::TwoPlayers => "Deux joueurs".to_string(),
                },
                Action::ToggleMode,
                false,
            ),
        ];
        if self.mode == Mode::VsComputer {
            b.push((
                format!("Jouer les {}", side_name(self.human)),
                Action::ToggleColor,
                false,
            ));
            b.push((
                format!("Adversaire : {}", OPPONENTS[self.opponent].name),
                Action::ChooseOpponent,
                false,
            ));
        }
        b.push((
            format!("Pièces : {}", self.piece_set.label()),
            Action::TogglePieces,
            false,
        ));
        b.push(("Tourner le plateau".to_string(), Action::Flip, false));
        b
    }

    fn draw_buttons(&self, area: Rect, cols: usize, l: &Layout, gfx: &Gfx) -> Option<Action> {
        let list = self.buttons();
        // The primary button spans a full row.
        let rows = 1 + (list.len() - 1).div_ceil(cols);
        let gap = l.unit * 0.5;
        let bh = ((area.h - gap * (rows as f32 - 1.0)) / rows as f32).min(l.unit * 2.6);
        let top = area.y + area.h - (bh * rows as f32 + gap * (rows as f32 - 1.0));
        let bw = (area.w - gap * (cols as f32 - 1.0)) / cols as f32;
        // One font size for all secondary buttons, so the grid looks even.
        let size = list
            .iter()
            .skip(1)
            .map(|(label, _, _)| fit_size(label, &gfx.fonts.regular, l.unit * 0.95, bw * 0.88))
            .fold(l.unit * 0.95, f32::min);
        let mut clicked = None;
        for (i, (label, action, primary)) in list.iter().enumerate() {
            let r = if i == 0 {
                Rect::new(area.x, top, area.w, bh)
            } else {
                let j = i - 1;
                Rect::new(
                    area.x + (j % cols) as f32 * (bw + gap),
                    top + (1 + j / cols) as f32 * (bh + gap),
                    bw,
                    bh,
                )
            };
            let font = if *primary {
                &gfx.fonts.bold
            } else {
                &gfx.fonts.regular
            };
            let sz = if *primary { l.unit * 1.0 } else { size };
            if button(r, label, font, sz, *primary) {
                clicked = Some(*action);
            }
        }
        clicked
    }

    fn draw_moves(&self, area: Rect, l: &Layout, gfx: &Gfx) {
        let rows = self.move_rows();
        let size = (l.unit * 0.92).round();
        let line = size * 1.55;
        let fit = ((area.h / line).floor() as usize).max(1);
        let start = rows.len().saturating_sub(fit);
        let col_n = area.x;
        let col_w = area.x + area.w * 0.18;
        let col_b = area.x + area.w * 0.58;
        let last = self.game.san_history().len();
        for (i, (n, w, b)) in rows[start..].iter().enumerate() {
            let y = area.y + line * (i as f32 + 0.75);
            if i % 2 == 0 {
                draw_rectangle(
                    area.x - l.unit * 0.3,
                    y - size * 1.05,
                    area.w + l.unit * 0.6,
                    line,
                    Color::new(1.0, 0.95, 0.85, 0.03),
                );
            }
            text(&format!("{n}."), col_n, y, &gfx.fonts.regular, size, MUTED);
            let is_last_w = (n - 1) * 2 + 1 == last;
            let is_last_b = (n - 1) * 2 + 2 == last;
            text(
                w,
                col_w,
                y,
                &gfx.fonts.bold,
                size,
                if is_last_w { BRASS } else { IVORY },
            );
            text(
                b,
                col_b,
                y,
                &gfx.fonts.bold,
                size,
                if is_last_b { BRASS } else { IVORY },
            );
        }
        if rows.is_empty() {
            text(
                "Les coups joués s'afficheront ici.",
                area.x,
                area.y + line * 0.75,
                &gfx.fonts.regular,
                size,
                MUTED,
            );
        }
    }

    /// Draws everything around the board. Returns the clicked action, if any.
    fn draw_panels(&self, l: &Layout, gfx: &mut Gfx) -> Option<Action> {
        let bottom_side = if self.flipped {
            Side::Black
        } else {
            Side::White
        };
        let top_side = bottom_side.opposite();
        let u = l.unit;

        if l.portrait {
            self.draw_strip(l.top_strip, top_side, l, gfx);
            self.draw_strip(l.bottom_strip, bottom_side, l, gfx);
            let p = l.panel;
            // Status line and the latest moves.
            let (status, color) = self.status_text();
            let ssize = fit_size(&status, &gfx.fonts.bold, u * 1.1, p.w);
            text_in(
                &status,
                Rect::new(p.x, p.y, p.w, u * 1.8),
                &gfx.fonts.bold,
                ssize,
                color,
                true,
            );
            let recent: Vec<String> = self
                .move_rows()
                .iter()
                .map(|(n, w, b)| format!("{n}. {w} {b}"))
                .collect();
            let mut line = String::new();
            for m in recent.iter().rev() {
                let candidate = if line.is_empty() {
                    m.clone()
                } else {
                    format!("{m}   {line}")
                };
                if text_width(&candidate, &gfx.fonts.regular, u * 0.85) > p.w {
                    break;
                }
                line = candidate;
            }
            text_in(
                &line,
                Rect::new(p.x, p.y + u * 1.7, p.w, u * 1.4),
                &gfx.fonts.regular,
                u * 0.85,
                MUTED,
                true,
            );
            let area = Rect::new(
                p.x,
                p.y + u * PORTRAIT_INFO_UNITS,
                p.w,
                u * PORTRAIT_BUTTONS_UNITS,
            );
            self.draw_buttons(area, 3, l, gfx)
        } else {
            let p = l.panel;
            soft_shadow(p, u, u * 1.2, vec2(0.0, u * 0.4), 0.45);
            rounded_rect(p, u * 0.8, PANEL_BG);
            rounded_outline(p, u * 0.8, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
            let inner = Rect::new(p.x + u, p.y + u, p.w - 2.0 * u, p.h - 2.0 * u);

            // Title.
            let tsize = (u * 1.9).round();
            text_in(
                "MyChess",
                Rect::new(inner.x, inner.y, inner.w, u * 2.2),
                &gfx.fonts.title,
                tsize,
                BRASS,
                true,
            );
            let rule_y = inner.y + u * 2.7;
            draw_line(
                inner.x + inner.w * 0.25,
                rule_y,
                inner.x + inner.w * 0.75,
                rule_y,
                1.0,
                BRASS_SOFT,
            );

            let strip_h = l.top_strip.h;
            let top_strip = Rect::new(inner.x, rule_y + u * 0.9, inner.w, strip_h);
            self.draw_strip(top_strip, top_side, l, gfx);

            // Buttons at the bottom, bottom player strip right above them.
            let n_buttons = self.buttons().len();
            let rows = 1 + (n_buttons - 1).div_ceil(2);
            let btn_h = (u * 2.4) * rows as f32 + u * 0.5 * (rows as f32 - 1.0);
            let btn_area = Rect::new(inner.x, inner.y + inner.h - btn_h, inner.w, btn_h);
            let bottom_strip = Rect::new(inner.x, btn_area.y - u * 1.2 - strip_h, inner.w, strip_h);
            self.draw_strip(bottom_strip, bottom_side, l, gfx);

            // Status and move list between the strips.
            let mid_top = top_strip.y + strip_h + u * 0.8;
            let (status, color) = self.status_text();
            let ssize = (u * 1.05).round();
            let lines = wrap(&status, &gfx.fonts.bold, ssize, inner.w);
            let mut y = mid_top + ssize;
            for line in &lines {
                text(line, inner.x, y, &gfx.fonts.bold, ssize, color);
                y += ssize * 1.3;
            }
            let list_top = y - ssize * 0.3;
            let list = Rect::new(
                inner.x,
                list_top,
                inner.w,
                bottom_strip.y - u * 0.8 - list_top,
            );
            if list.h > u * 1.5 {
                draw_line(
                    inner.x,
                    list.y,
                    inner.x + inner.w,
                    list.y,
                    1.0,
                    Color::new(0.85, 0.70, 0.42, 0.15),
                );
                self.draw_moves(
                    Rect::new(list.x, list.y + u * 0.4, list.w, list.h - u * 0.4),
                    l,
                    gfx,
                );
            }
            self.draw_buttons(btn_area, 2, l, gfx)
        }
    }

    // ----- drawing: overlays ---------------------------------------------------

    /// Promotion picker drawn over the board; plays the chosen promotion.
    fn draw_promotion(&mut self, l: &Layout, gfx: &mut Gfx) {
        let Some((from, to)) = self.promotion else {
            return;
        };
        let side = self.game.side_to_move();
        let area = l.play_area();
        draw_rectangle(
            area.x,
            area.y,
            area.w,
            area.h,
            Color::new(0.0, 0.0, 0.0, 0.55),
        );
        let size = l.sq * 1.4;
        let gap = l.sq * 0.12;
        let total = size * 4.0 + gap * 3.0;
        let x0 = area.x + (area.w - total) / 2.0;
        let y0 = area.y + (area.h - size) / 2.0;
        let card = Rect::new(
            x0 - gap * 2.0,
            y0 - gap * 2.0 - l.unit * 2.0,
            total + gap * 4.0,
            size + gap * 4.0 + l.unit * 2.0,
        );
        soft_shadow(card, l.unit, l.unit * 1.5, vec2(0.0, l.unit * 0.5), 0.6);
        rounded_rect(card, l.unit * 0.8, Color::new(0.12, 0.09, 0.07, 0.97));
        rounded_outline(card, l.unit * 0.8, 1.0, BRASS_SOFT);
        text_in(
            "Promotion",
            Rect::new(card.x, card.y + gap, card.w, l.unit * 2.0),
            &gfx.fonts.title,
            (l.unit * 1.2).round(),
            BRASS,
            true,
        );
        let mouse = Vec2::from(mouse_position());
        // Ignore input until the tap that opened the picker is fully over
        // (press and release can land in the same frame on fast taps).
        let clicked = self.promotion_armed && is_mouse_button_pressed(MouseButton::Left);
        if !self.promotion_armed
            && !is_mouse_button_down(MouseButton::Left)
            && !is_mouse_button_pressed(MouseButton::Left)
        {
            self.promotion_armed = true;
        }
        for (i, kind) in PieceKind::PROMOTIONS.iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * (size + gap), y0, size, size);
            let hover = r.contains(mouse);
            rounded_rect(r, size * 0.12, if hover { BUTTON_HOVER } else { BUTTON_BG });
            if hover {
                rounded_outline(r, size * 0.12, 1.5, BRASS);
            }
            let inset = size * 0.08;
            self.draw_piece(
                gfx,
                Piece::new(side, *kind),
                vec2(r.x + inset, r.y + inset),
                size - 2.0 * inset,
                1.0,
            );
            if clicked && hover {
                if let Some(m) = self.game.position().find_legal_move(from, to, Some(*kind)) {
                    self.reset_selection();
                    self.play(m, true);
                }
                self.reset_selection();
                return;
            }
        }
        if clicked && !card.contains(mouse) {
            // Tap outside the picker cancels the move.
            self.reset_selection();
        }
    }

    /// End-of-game card over the board. Returns true if it consumed a click.
    /// The opponent picker: a card per character. Returns true while it is open
    /// (it then takes all input).
    fn draw_picker(&mut self, l: &Layout, gfx: &mut Gfx) -> bool {
        if !self.picker_open {
            return false;
        }
        let (w, h) = (screen_width(), screen_height());
        let u = l.unit;
        draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.55));
        let m = (w.min(h) * 0.03).max(8.0);
        let pw = (w - 2.0 * m).min(u * 70.0);
        let panel = Rect::new((w - pw) / 2.0, m, pw, h - 2.0 * m);
        soft_shadow(panel, u, u * 1.5, vec2(0.0, u * 0.5), 0.6);
        rounded_rect(panel, u * 0.8, Color::new(0.11, 0.085, 0.065, 0.97));
        rounded_outline(panel, u * 0.8, 1.0, BRASS_SOFT);

        let title = "Choisissez votre adversaire";
        let tsize = fit_size(title, &gfx.fonts.title, u * 1.7, panel.w - u * 6.0);
        text_in(
            title,
            Rect::new(
                panel.x + u * 3.0,
                panel.y + u * 0.6,
                panel.w - u * 6.0,
                u * 2.6,
            ),
            &gfx.fonts.title,
            tsize,
            BRASS,
            true,
        );
        let close = Rect::new(
            panel.x + panel.w - u * 3.0,
            panel.y + u * 0.8,
            u * 2.2,
            u * 2.2,
        );
        let mouse = Vec2::from(mouse_position());
        let released = is_mouse_button_released(MouseButton::Left);
        let mut closing = button(close, "×", &gfx.fonts.bold, u * 1.4, false)
            || is_key_pressed(KeyCode::Escape)
            || (released && !panel.contains(mouse));

        // Grid of cards.
        let cols = if panel.w > u * 44.0 { 2 } else { 1 };
        let rows = OPPONENTS.len().div_ceil(cols);
        let gap = u * 0.6;
        let grid = Rect::new(
            panel.x + u,
            panel.y + u * 3.6,
            panel.w - 2.0 * u,
            panel.h - u * 4.6,
        );
        let cw = (grid.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let ch = ((grid.h - gap * (rows as f32 - 1.0)) / rows as f32).min(u * 7.0);
        for (i, o) in OPPONENTS.iter().enumerate() {
            let (col, row) = (i / rows, i % rows);
            let r = Rect::new(
                grid.x + col as f32 * (cw + gap),
                grid.y + row as f32 * (ch + gap),
                cw,
                ch,
            );
            let hover = r.contains(mouse);
            let chosen = i == self.opponent;
            rounded_rect(
                r,
                ch * 0.18,
                if hover {
                    Color::new(1.0, 0.92, 0.78, 0.10)
                } else {
                    CARD_BG
                },
            );
            if chosen {
                rounded_outline(r, ch * 0.18, 1.5, BRASS);
            }
            let pad = ch * 0.12;
            let av = ch - 2.0 * pad;
            let tex = gfx.portraits.texture(i, av);
            draw_texture(tex, r.x + pad, r.y + pad, WHITE);
            draw_circle_lines(
                r.x + pad + av / 2.0,
                r.y + pad + av / 2.0,
                av / 2.0,
                1.5,
                if chosen { BRASS } else { BRASS_SOFT },
            );
            let tx = r.x + pad * 2.0 + av;
            let tw = r.x + r.w - pad - tx;
            let elo = format!("≈ {}", o.elo);
            let nsize = (u * 1.0).min(ch * 0.24).round();
            let ssize = (u * 0.8).min(ch * 0.19).round();
            let elo_w = text_width(&elo, &gfx.fonts.bold, ssize);
            let name_size = fit_size(o.name, &gfx.fonts.bold, nsize, tw - elo_w - pad);
            let lines_h = if ch > u * 4.6 { 3.0 } else { 2.0 };
            let top = r.y + (ch - (nsize + ssize * 1.35 * (lines_h - 1.0))) / 2.0;
            let y = top + nsize * 0.8;
            text(
                o.name,
                tx,
                y,
                &gfx.fonts.bold,
                name_size,
                if chosen { BRASS } else { IVORY },
            );
            text(
                &elo,
                r.x + r.w - pad - elo_w,
                y,
                &gfx.fonts.bold,
                ssize,
                BRASS,
            );
            let t_size = fit_size(o.title, &gfx.fonts.regular, ssize, tw);
            text(
                o.title,
                tx,
                y + ssize * 1.45,
                &gfx.fonts.regular,
                t_size,
                MUTED,
            );
            if lines_h > 2.0 {
                let bio = wrap(o.bio, &gfx.fonts.regular, ssize * 0.92, tw);
                if let Some(line) = bio.first() {
                    let line = if bio.len() > 1 {
                        format!("{line}…")
                    } else {
                        line.clone()
                    };
                    text(
                        &line,
                        tx,
                        y + ssize * 2.8,
                        &gfx.fonts.regular,
                        ssize * 0.92,
                        Color::new(0.72, 0.66, 0.58, 0.75),
                    );
                }
            }
            if hover && released {
                if i != self.opponent || self.mode != Mode::VsComputer {
                    self.opponent = i;
                    self.mode = Mode::VsComputer;
                    self.new_game();
                }
                closing = true;
            }
        }
        if closing {
            self.picker_open = false;
        }
        true
    }

    fn draw_result(&mut self, l: &Layout, gfx: &Gfx) -> bool {
        let status = self.game.status();
        if !status.is_over() || self.result_dismissed {
            return false;
        }
        // Let the final move finish sliding first.
        if self
            .anim
            .as_ref()
            .is_some_and(|a| get_time() - a.start < MOVE_ANIM_SECS + 0.3)
        {
            return false;
        }
        let area = l.play_area();
        draw_rectangle(
            area.x,
            area.y,
            area.w,
            area.h,
            Color::new(0.0, 0.0, 0.0, 0.35),
        );
        let (title, sub) = match status {
            GameStatus::Checkmate { winner } => {
                let sub = match self.mode {
                    Mode::VsComputer if winner == self.human => {
                        "Bravo, vous avez gagné !".to_string()
                    }
                    Mode::VsComputer => format!("{} l'emporte.", OPPONENTS[self.opponent].name),
                    Mode::TwoPlayers => format!("Les {} gagnent.", side_name(winner)),
                };
                ("Échec et mat".to_string(), sub)
            }
            GameStatus::Draw(r) => (
                "Partie nulle".to_string(),
                format!("Par {}.", draw_reason(r)),
            ),
            GameStatus::Ongoing => unreachable!(),
        };
        let w = (area.w * 0.78).min(l.unit * 24.0);
        let h = l.unit * 8.5;
        let card = Rect::new(
            area.x + (area.w - w) / 2.0,
            area.y + (area.h - h) / 2.0,
            w,
            h,
        );
        soft_shadow(card, l.unit, l.unit * 1.5, vec2(0.0, l.unit * 0.5), 0.6);
        rounded_rect(card, l.unit * 0.8, Color::new(0.12, 0.09, 0.07, 0.96));
        rounded_outline(card, l.unit * 0.8, 1.0, BRASS_SOFT);
        let tsize = fit_size(&title, &gfx.fonts.title, l.unit * 2.0, w * 0.9);
        text_in(
            &title,
            Rect::new(card.x, card.y + l.unit * 0.8, card.w, l.unit * 2.6),
            &gfx.fonts.title,
            tsize,
            BRASS,
            true,
        );
        text_in(
            &sub,
            Rect::new(card.x, card.y + l.unit * 3.4, card.w, l.unit * 1.6),
            &gfx.fonts.regular,
            l.unit * 1.0,
            IVORY,
            true,
        );
        let bw = w * 0.42;
        let gap = l.unit * 0.6;
        let by = card.y + h - l.unit * 3.2;
        let again = Rect::new(card.x + w / 2.0 - bw - gap / 2.0, by, bw, l.unit * 2.3);
        let view = Rect::new(card.x + w / 2.0 + gap / 2.0, by, bw, l.unit * 2.3);
        if button(again, "Rejouer", &gfx.fonts.bold, l.unit, true) {
            self.new_game();
            return true;
        }
        if button(view, "Voir la position", &gfx.fonts.regular, l.unit, false) {
            self.result_dismissed = true;
            return true;
        }
        is_mouse_button_released(MouseButton::Left) && card.contains(Vec2::from(mouse_position()))
    }
}

/// Converts SAN piece letters to French notation (Roi, Dame, Tour, Fou, Cavalier).
fn french_san(san: &str) -> String {
    san.chars()
        .map(|c| match c {
            'K' => 'R',
            'Q' => 'D',
            'R' => 'T',
            'B' => 'F',
            'N' => 'C',
            other => other,
        })
        .collect()
}

fn draw_reason(r: DrawReason) -> &'static str {
    match r {
        DrawReason::Stalemate => "pat",
        DrawReason::FiftyMoveRule => "règle des 50 coups",
        DrawReason::ThreefoldRepetition => "triple répétition",
        DrawReason::InsufficientMaterial => "matériel insuffisant",
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "MyChess".to_owned(),
        window_width: 1100,
        window_height: 760,
        high_dpi: true,
        // Many phone GPUs offer no 8x (sometimes no) multisampled surface, and
        // miniquad aborts when none matches: that was a black screen on
        // Android. Desktop gets MSAA; mobiles have dense screens anyway.
        sample_count: if cfg!(any(target_os = "android", target_os = "ios")) {
            1
        } else {
            4
        },
        window_resizable: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    // Make panics visible in `adb logcat` / the console instead of a silent
    // black screen.
    std::panic::set_hook(Box::new(|info| {
        macroquad::logging::error!("MyChess panic: {}", info);
    }));
    let mut app = App::new();
    let mut gfx = Gfx {
        fonts: Fonts::load(),
        art: PieceArt::load(),
        portraits: Portraits::load(&OPPONENTS.map(|o| o.portrait)),
        board: None,
        backdrop: None,
    };
    loop {
        let layout = Layout::compute();
        let (w, h) = (screen_width(), screen_height());
        let bg = gfx.backdrop(w as u32, h as u32).clone();
        draw_texture_ex(
            &bg,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(w, h)),
                ..Default::default()
            },
        );

        let overlay_open = app.picker_open
            || app.promotion.is_some()
            || (app.game.status().is_over() && !app.result_dismissed);
        if !overlay_open {
            app.handle_board_input(&layout);
        }
        app.update_ai();

        app.draw_board(&layout, &mut gfx);
        let action = app.draw_panels(&layout, &mut gfx);
        app.draw_promotion(&layout, &mut gfx);
        let picker_was_open = app.picker_open;
        let consumed = !picker_was_open && app.draw_result(&layout, &gfx);
        app.draw_picker(&layout, &mut gfx);
        if let Some(a) = action.filter(|_| app.promotion.is_none() && !consumed && !picker_was_open)
        {
            app.apply(a);
        }

        // Keyboard shortcuts on desktop.
        if is_key_pressed(KeyCode::N) {
            app.apply(Action::NewGame);
        }
        if is_key_pressed(KeyCode::U) || is_key_pressed(KeyCode::Backspace) {
            app.apply(Action::Undo);
        }
        if is_key_pressed(KeyCode::F) {
            app.apply(Action::Flip);
        }
        if is_key_pressed(KeyCode::P) {
            app.apply(Action::TogglePieces);
        }

        next_frame().await;
    }
}
