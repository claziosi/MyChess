//! MyChess: a cross-platform chess game (Android, iOS, Windows, macOS, Linux)
//! written in Rust with macroquad. All rules live in the `chess-engine` crate;
//! this file only handles layout, input and rendering.

mod pieces;

use chess_engine::{
    Color as Side, Difficulty, DrawReason, Game, GameStatus, Move, PieceKind, Square,
};
use macroquad::prelude::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

// ----- palette ---------------------------------------------------------------

const BG: Color = Color::new(0.13, 0.14, 0.16, 1.0);
const PANEL: Color = Color::new(0.19, 0.20, 0.23, 1.0);
const LIGHT_SQ: Color = Color::new(0.93, 0.85, 0.71, 1.0);
const DARK_SQ: Color = Color::new(0.71, 0.53, 0.39, 1.0);
const LAST_MOVE: Color = Color::new(0.95, 0.85, 0.25, 0.45);
const SELECTED: Color = Color::new(0.35, 0.75, 0.35, 0.55);
const HINT: Color = Color::new(0.10, 0.10, 0.10, 0.28);
const CHECK: Color = Color::new(0.90, 0.15, 0.15, 0.65);
const TEXT: Color = Color::new(0.93, 0.93, 0.93, 1.0);
const TEXT_DIM: Color = Color::new(0.65, 0.66, 0.70, 1.0);
const BUTTON: Color = Color::new(0.28, 0.30, 0.35, 1.0);
const BUTTON_HOVER: Color = Color::new(0.36, 0.39, 0.45, 1.0);
const ACCENT: Color = Color::new(0.38, 0.62, 0.90, 1.0);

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
    ToggleLevel,
    Flip,
}

struct AiJob {
    rx: Receiver<Option<Move>>,
    started: f64,
}

struct App {
    game: Game,
    mode: Mode,
    human: Side,
    level: Difficulty,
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
    ai: Option<AiJob>,
}

/// Screen geometry computed every frame (handles rotation and resizing).
struct Layout {
    board_x: f32,
    board_y: f32,
    sq: f32,
    panel: Rect,
    font: f32,
}

impl Layout {
    fn compute() -> Layout {
        let (w, h) = (screen_width(), screen_height());
        let margin = (w.min(h) * 0.03).max(6.0);
        if w > h * 1.15 {
            // Landscape: board on the left, panel on the right.
            let panel_w = (w * 0.32).clamp(220.0, 480.0);
            let board = (h - 2.0 * margin).min(w - panel_w - 3.0 * margin);
            let sq = (board / 8.0).floor();
            let board_x = margin + ((w - panel_w - 3.0 * margin) - sq * 8.0) / 2.0;
            let board_y = (h - sq * 8.0) / 2.0;
            let panel = Rect::new(w - panel_w - margin, margin, panel_w, h - 2.0 * margin);
            Layout {
                board_x,
                board_y,
                sq,
                panel,
                font: (sq * 0.36).clamp(14.0, 34.0),
            }
        } else {
            // Portrait (phones): board on top, panel underneath.
            let panel_h = (h * 0.30).max(170.0);
            let top = margin * 2.0; // leave room for status bars / notches
            let board = (w - 2.0 * margin).min(h - panel_h - top - margin);
            let sq = (board / 8.0).floor();
            let board_x = (w - sq * 8.0) / 2.0;
            let board_y = top;
            let py = board_y + sq * 8.0 + margin;
            let panel = Rect::new(margin, py, w - 2.0 * margin, h - py - margin);
            Layout {
                board_x,
                board_y,
                sq,
                panel,
                font: (w.min(h) / 26.0).clamp(14.0, 40.0),
            }
        }
    }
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
            level: Difficulty::Medium,
            flipped: false,
            selected: None,
            targets: Vec::new(),
            dragging: None,
            promotion: None,
            promotion_armed: false,
            ai: None,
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
        self.ai = None; // any running search result is simply dropped
        self.flipped = self.mode == Mode::VsComputer && self.human == Side::Black;
        self.reset_selection();
    }

    fn is_human_turn(&self) -> bool {
        self.mode == Mode::TwoPlayers || self.game.side_to_move() == self.human
    }

    fn undo(&mut self) {
        self.ai = None;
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
            Action::ToggleLevel => self.level = self.level.next(),
            Action::Flip => self.flipped = !self.flipped,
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
                let level = self.level;
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(chess_engine::best_move(&pos, level));
                });
                self.ai = Some(AiJob {
                    rx,
                    started: get_time(),
                });
            }
            Some(job) => {
                // Leave a short pause so the computer's move is visible.
                if get_time() - job.started < 0.35 {
                    return;
                }
                match job.rx.try_recv() {
                    Ok(Some(m)) => {
                        let _ = self.game.play(m);
                        self.ai = None;
                    }
                    Ok(None) | Err(TryRecvError::Disconnected) => self.ai = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
    }

    // ----- input ---------------------------------------------------------------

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
    fn try_move_to(&mut self, to: Square) -> bool {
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
                let _ = self.game.play(candidates[0]);
                self.reset_selection();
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
                self.reset_selection();
                return;
            };
            if self.try_move_to(sq) {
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
                    if !self.try_move_to(sq) {
                        self.reset_selection();
                    }
                }
            }
        }
    }

    // ----- drawing -------------------------------------------------------------

    fn draw_board(&self, l: &Layout) {
        let pos = self.game.position();
        let label = l.sq * 0.2;
        for rank in 0..8u8 {
            for file in 0..8u8 {
                let sq = Square::new(file, rank);
                let o = self.square_origin(l, sq);
                let light = (file + rank) % 2 == 1;
                draw_rectangle(o.x, o.y, l.sq, l.sq, if light { LIGHT_SQ } else { DARK_SQ });

                if self
                    .game
                    .last_move()
                    .is_some_and(|m| m.from == sq || m.to == sq)
                {
                    draw_rectangle(o.x, o.y, l.sq, l.sq, LAST_MOVE);
                }
                if self.selected == Some(sq) {
                    draw_rectangle(o.x, o.y, l.sq, l.sq, SELECTED);
                }

                // Coordinates on the bottom row / left column.
                let label_color = if light { DARK_SQ } else { LIGHT_SQ };
                let bottom = if self.flipped { rank == 7 } else { rank == 0 };
                let left = if self.flipped { file == 7 } else { file == 0 };
                if bottom {
                    let t = ((b'a' + file) as char).to_string();
                    draw_text(
                        &t,
                        o.x + l.sq - label * 0.8,
                        o.y + l.sq - label * 0.25,
                        label * 1.3,
                        label_color,
                    );
                }
                if left {
                    let t = ((b'1' + rank) as char).to_string();
                    draw_text(
                        &t,
                        o.x + label * 0.2,
                        o.y + label * 0.95,
                        label * 1.3,
                        label_color,
                    );
                }
            }
        }

        // King in check.
        let checked_king = pos
            .king_square(pos.side_to_move())
            .filter(|_| self.game.is_check());
        if let Some(k) = checked_king {
            let o = self.square_origin(l, k);
            let c = o + vec2(l.sq, l.sq) * 0.5;
            draw_circle(c.x, c.y, l.sq * 0.48, CHECK);
        }

        // Pieces (the dragged one is drawn last, under the finger).
        let mouse = Vec2::from(mouse_position());
        for (sq, piece) in pos.pieces() {
            if self.dragging == Some(sq) && is_mouse_button_down(MouseButton::Left) {
                continue;
            }
            let o = self.square_origin(l, sq);
            pieces::draw_piece(piece.kind, piece.color, o.x, o.y, l.sq);
        }

        // Legal move hints.
        for m in &self.targets {
            let o = self.square_origin(l, m.to);
            let c = o + vec2(l.sq, l.sq) * 0.5;
            if pos.is_capture(*m) {
                draw_circle_lines(c.x, c.y, l.sq * 0.45, l.sq * 0.07, HINT);
            } else {
                draw_circle(c.x, c.y, l.sq * 0.15, HINT);
            }
        }

        let dragged = self
            .dragging
            .filter(|_| is_mouse_button_down(MouseButton::Left))
            .and_then(|sq| pos.piece_at(sq));
        if let Some(p) = dragged {
            // Draw a bit larger and above the finger so it stays visible on touch screens.
            let size = l.sq * 1.25;
            pieces::draw_piece(
                p.kind,
                p.color,
                mouse.x - size / 2.0,
                mouse.y - size * 0.8,
                size,
            );
        }
    }

    fn status_text(&self) -> (String, Color) {
        let side_name = |s: Side| match s {
            Side::White => "Blancs",
            Side::Black => "Noirs",
        };
        match self.game.status() {
            GameStatus::Checkmate { winner } => (
                format!("Echec et mat ! Les {} gagnent", side_name(winner)),
                ACCENT,
            ),
            GameStatus::Draw(r) => {
                let why = match r {
                    DrawReason::Stalemate => "pat",
                    DrawReason::FiftyMoveRule => "regle des 50 coups",
                    DrawReason::ThreefoldRepetition => "triple repetition",
                    DrawReason::InsufficientMaterial => "materiel insuffisant",
                };
                (format!("Partie nulle ({why})"), ACCENT)
            }
            GameStatus::Ongoing => {
                let stm = self.game.side_to_move();
                let mut s = if self.mode == Mode::VsComputer && stm != self.human {
                    "L'ordinateur reflechit...".to_string()
                } else if self.mode == Mode::VsComputer {
                    "A vous de jouer".to_string()
                } else {
                    format!("Aux {} de jouer", side_name(stm))
                };
                if self.game.is_check() {
                    s.push_str(" - Echec !");
                }
                (s, TEXT)
            }
        }
    }

    fn move_list(&self, max_chars: usize) -> String {
        let mut parts = Vec::new();
        for (i, san) in self.game.san_history().iter().enumerate() {
            if i % 2 == 0 {
                parts.push(format!("{}. {}", i / 2 + 1, san));
            } else {
                parts.push(san.clone());
            }
        }
        let full = parts.join(" ");
        if full.len() > max_chars {
            // Keep the most recent moves (SAN is ASCII so byte slicing is safe).
            let cut = full.len() - max_chars;
            let start = full[cut..].find(' ').map(|i| cut + i + 1).unwrap_or(cut);
            format!("... {}", &full[start..])
        } else {
            full
        }
    }

    /// Draws the panel and returns the action of a clicked button, if any.
    fn draw_panel(&self, l: &Layout) -> Option<Action> {
        let p = l.panel;
        draw_rectangle(p.x, p.y, p.w, p.h, PANEL);
        let pad = l.font * 0.6;
        let mut y = p.y + pad + l.font;

        draw_text("MyChess", p.x + pad, y, l.font * 1.3, TEXT);
        y += l.font * 1.3;
        let (status, color) = self.status_text();
        draw_wrapped(&status, p.x + pad, &mut y, p.w - 2.0 * pad, l.font, color);

        let chars_per_line = ((p.w - 2.0 * pad) / (l.font * 0.5)).max(10.0) as usize;
        let moves = self.move_list(chars_per_line * 2);
        if !moves.is_empty() {
            y += l.font * 0.2;
            draw_wrapped(
                &moves,
                p.x + pad,
                &mut y,
                p.w - 2.0 * pad,
                l.font * 0.85,
                TEXT_DIM,
            );
        }

        // Buttons in a grid at the bottom of the panel.
        let mode = match self.mode {
            Mode::VsComputer => "Mode : vs IA",
            Mode::TwoPlayers => "Mode : 2 joueurs",
        };
        let color = match self.human {
            Side::White => "Vous : Blancs",
            Side::Black => "Vous : Noirs",
        };
        let level = match self.level {
            Difficulty::Easy => "Niveau : Facile",
            Difficulty::Medium => "Niveau : Moyen",
            Difficulty::Hard => "Niveau : Difficile",
        };
        let mut buttons: Vec<(&str, Action)> = vec![
            ("Nouvelle partie", Action::NewGame),
            ("Annuler coup", Action::Undo),
            (mode, Action::ToggleMode),
        ];
        if self.mode == Mode::VsComputer {
            buttons.push((color, Action::ToggleColor));
            buttons.push((level, Action::ToggleLevel));
        }
        buttons.push(("Tourner", Action::Flip));

        let cols = 2;
        let rows = buttons.len().div_ceil(cols);
        let gap = pad * 0.6;
        let bh = (l.font * 2.0)
            .min((p.y + p.h - y - pad) / rows as f32 - gap)
            .max(l.font * 1.3);
        let bw = (p.w - 2.0 * pad - gap * (cols as f32 - 1.0)) / cols as f32;
        let grid_top = p.y + p.h - pad - rows as f32 * (bh + gap) + gap;
        let mut clicked = None;
        for (i, (label, action)) in buttons.iter().enumerate() {
            let r = Rect::new(
                p.x + pad + (i % cols) as f32 * (bw + gap),
                grid_top + (i / cols) as f32 * (bh + gap),
                bw,
                bh,
            );
            if button(r, label, l.font * 0.8) {
                clicked = Some(*action);
            }
        }
        clicked
    }

    /// Promotion picker drawn over the board; plays the chosen promotion.
    fn draw_promotion(&mut self, l: &Layout) {
        let Some((from, to)) = self.promotion else {
            return;
        };
        let side = self.game.side_to_move();
        let board = l.sq * 8.0;
        draw_rectangle(
            l.board_x,
            l.board_y,
            board,
            board,
            Color::new(0.0, 0.0, 0.0, 0.55),
        );
        let size = l.sq * 1.5;
        let total = size * 4.0;
        let x0 = l.board_x + (board - total) / 2.0;
        let y0 = l.board_y + (board - size) / 2.0;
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
        draw_rectangle(x0 - 8.0, y0 - 8.0, total + 16.0, size + 16.0, PANEL);
        for (i, kind) in PieceKind::PROMOTIONS.iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * size, y0, size, size);
            let hover = r.contains(mouse);
            draw_rectangle(
                r.x + 2.0,
                r.y + 2.0,
                r.w - 4.0,
                r.h - 4.0,
                if hover { BUTTON_HOVER } else { BUTTON },
            );
            pieces::draw_piece(*kind, side, r.x, r.y, size);
            if clicked && hover {
                if let Some(m) = self.game.position().find_legal_move(from, to, Some(*kind)) {
                    let _ = self.game.play(m);
                }
                self.reset_selection();
                return;
            }
        }
        if clicked {
            // Tap outside the picker cancels the move.
            self.reset_selection();
        }
    }
}

fn draw_wrapped(text: &str, x: f32, y: &mut f32, max_w: f32, size: f32, color: Color) {
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if measure_text(&candidate, None, size as u16, 1.0).width > max_w && !line.is_empty() {
            draw_text(&line, x, *y, size, color);
            *y += size * 1.1;
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        draw_text(&line, x, *y, size, color);
        *y += size * 1.1;
    }
}

fn button(r: Rect, label: &str, size: f32) -> bool {
    let mouse = Vec2::from(mouse_position());
    let hover = r.contains(mouse);
    draw_rectangle(
        r.x,
        r.y,
        r.w,
        r.h,
        if hover { BUTTON_HOVER } else { BUTTON },
    );
    let mut s = size;
    let mut dims = measure_text(label, None, s as u16, 1.0);
    while dims.width > r.w * 0.92 && s > 8.0 {
        s -= 1.0;
        dims = measure_text(label, None, s as u16, 1.0);
    }
    draw_text(
        label,
        r.x + (r.w - dims.width) / 2.0,
        r.y + (r.h + dims.offset_y) / 2.0 - dims.height * 0.05,
        s,
        TEXT,
    );
    hover && is_mouse_button_released(MouseButton::Left)
}

fn window_conf() -> Conf {
    Conf {
        window_title: "MyChess".to_owned(),
        window_width: 1000,
        window_height: 720,
        high_dpi: true,
        sample_count: 4,
        window_resizable: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let mut app = App::new();
    loop {
        let layout = Layout::compute();
        clear_background(BG);

        if app.promotion.is_none() {
            app.handle_board_input(&layout);
        }
        app.update_ai();

        app.draw_board(&layout);
        let action = app.draw_panel(&layout);
        app.draw_promotion(&layout);
        if let Some(a) = action.filter(|_| app.promotion.is_none()) {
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

        next_frame().await;
    }
}
