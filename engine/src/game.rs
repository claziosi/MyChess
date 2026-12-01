//! A game: a position plus its history, with end-of-game detection and undo.

use crate::position::Position;
use crate::types::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawReason {
    Stalemate,
    FiftyMoveRule,
    ThreefoldRepetition,
    InsufficientMaterial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameStatus {
    Ongoing,
    /// The given color delivered checkmate.
    Checkmate {
        winner: Color,
    },
    Draw(DrawReason),
}

impl GameStatus {
    pub fn is_over(self) -> bool {
        self != GameStatus::Ongoing
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    Illegal,
    GameOver,
}

#[derive(Debug, Clone)]
pub struct Game {
    /// `positions[0]` is the initial position, the last one is the current one.
    positions: Vec<Position>,
    moves: Vec<Move>,
    sans: Vec<String>,
}

impl Default for Game {
    fn default() -> Self {
        Game::new()
    }
}

impl Game {
    pub fn new() -> Game {
        Game::from_position(Position::start())
    }

    pub fn from_position(pos: Position) -> Game {
        Game {
            positions: vec![pos],
            moves: Vec::new(),
            sans: Vec::new(),
        }
    }

    pub fn position(&self) -> &Position {
        self.positions.last().expect("history is never empty")
    }

    pub fn side_to_move(&self) -> Color {
        self.position().side_to_move()
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    /// Moves played so far in Standard Algebraic Notation.
    pub fn san_history(&self) -> &[String] {
        &self.sans
    }

    pub fn last_move(&self) -> Option<Move> {
        self.moves.last().copied()
    }

    pub fn legal_moves(&self) -> Vec<Move> {
        if self.status().is_over() {
            Vec::new()
        } else {
            self.position().legal_moves()
        }
    }

    /// Plays `m` if it is legal in the current position.
    pub fn play(&mut self, m: Move) -> Result<(), MoveError> {
        if self.status().is_over() {
            return Err(MoveError::GameOver);
        }
        let pos = *self.position();
        let legal = pos.legal_moves();
        if !legal.contains(&m) {
            return Err(MoveError::Illegal);
        }
        let san = to_san(&pos, m, &legal);
        self.positions.push(pos.make_move(m));
        self.moves.push(m);
        self.sans.push(san);
        Ok(())
    }

    /// Plays a move given in UCI notation (`e2e4`, `e7e8q`).
    pub fn play_uci(&mut self, uci: &str) -> Result<(), MoveError> {
        if self.status().is_over() {
            return Err(MoveError::GameOver);
        }
        let m = self.position().parse_uci(uci).ok_or(MoveError::Illegal)?;
        self.play(m)
    }

    /// Takes back the last move. Returns `false` if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        if self.moves.is_empty() {
            return false;
        }
        self.positions.pop();
        self.moves.pop();
        self.sans.pop();
        true
    }

    /// Number of moves (plies) played.
    pub fn ply_count(&self) -> usize {
        self.moves.len()
    }

    /// Position after `ply` moves (0 = the initial position).
    pub fn position_at(&self, ply: usize) -> &Position {
        &self.positions[ply.min(self.moves.len())]
    }

    /// The game in PGN. `tags` are written in order after the mandatory
    /// Event/Site/Date/Round/White/Black ones the caller provides; `result`
    /// is "1-0", "0-1", "1/2-1/2" or "*".
    pub fn to_pgn(&self, tags: &[(&str, String)], result: &str) -> String {
        let mut s = String::new();
        for (k, v) in tags {
            s.push_str(&format!("[{k} \"{}\"]\n", v.replace('"', "'")));
        }
        s.push_str(&format!("[Result \"{result}\"]\n"));
        let start = &self.positions[0];
        if *start != Position::start() {
            s.push_str(&format!("[SetUp \"1\"]\n[FEN \"{}\"]\n", start.to_fen()));
        }
        s.push('\n');
        let mut line = String::new();
        let mut number = start.fullmove_number();
        let mut white = start.side_to_move() == Color::White;
        let mut tokens = Vec::new();
        for (i, san) in self.sans.iter().enumerate() {
            if white {
                tokens.push(format!("{number}."));
            } else if i == 0 {
                tokens.push(format!("{number}..."));
            }
            tokens.push(san.clone());
            if !white {
                number += 1;
            }
            white = !white;
        }
        tokens.push(result.to_string());
        for t in tokens {
            if line.len() + t.len() + 1 > 79 {
                s.push_str(line.trim_end());
                s.push('\n');
                line.clear();
            }
            line.push_str(&t);
            line.push(' ');
        }
        s.push_str(line.trim_end());
        s.push_str("\n\n");
        s
    }

    /// Hashes of the positions before the current one (oldest first), for
    /// the engine's repetition detection.
    pub fn history_hashes(&self) -> Vec<u64> {
        let n = self.positions.len() - 1;
        self.positions[..n].iter().map(|p| p.hash()).collect()
    }

    /// Number of times the current position occurred in the game.
    pub fn repetition_count(&self) -> usize {
        let key = self.position().repetition_key();
        // Only positions since the last irreversible move can repeat.
        let window = self.position().halfmove_clock() as usize + 1;
        self.positions
            .iter()
            .rev()
            .take(window)
            .filter(|p| p.side_to_move() == self.side_to_move() && p.repetition_key() == key)
            .count()
    }

    pub fn status(&self) -> GameStatus {
        let pos = self.position();
        let us = pos.side_to_move();
        if pos.legal_moves().is_empty() {
            return if pos.is_in_check(us) {
                GameStatus::Checkmate {
                    winner: us.opposite(),
                }
            } else {
                GameStatus::Draw(DrawReason::Stalemate)
            };
        }
        if pos.is_insufficient_material() {
            return GameStatus::Draw(DrawReason::InsufficientMaterial);
        }
        if pos.halfmove_clock() >= 100 {
            return GameStatus::Draw(DrawReason::FiftyMoveRule);
        }
        if self.repetition_count() >= 3 {
            return GameStatus::Draw(DrawReason::ThreefoldRepetition);
        }
        GameStatus::Ongoing
    }

    pub fn is_check(&self) -> bool {
        let pos = self.position();
        pos.is_in_check(pos.side_to_move())
    }
}

/// Converts a legal move to Standard Algebraic Notation (e.g. `Nbd7`, `exd5`,
/// `O-O`, `e8=Q+`, `Qh5#`). `legal` must be the legal moves of `pos`.
pub fn to_san(pos: &Position, m: Move, legal: &[Move]) -> String {
    let mut s = match m.kind {
        MoveKind::CastleKingside => "O-O".to_string(),
        MoveKind::CastleQueenside => "O-O-O".to_string(),
        _ => {
            let piece = pos.piece_at(m.from).expect("move from an occupied square");
            let capture = pos.is_capture(m);
            let mut s = String::new();
            if piece.kind == PieceKind::Pawn {
                if capture {
                    s.push((b'a' + m.from.file()) as char);
                }
            } else {
                s.push(piece.kind.letter().to_ascii_uppercase());
                // Disambiguation.
                let others: Vec<&Move> = legal
                    .iter()
                    .filter(|o| {
                        o.to == m.to && o.from != m.from && pos.piece_at(o.from) == Some(piece)
                    })
                    .collect();
                if !others.is_empty() {
                    let same_file = others.iter().any(|o| o.from.file() == m.from.file());
                    let same_rank = others.iter().any(|o| o.from.rank() == m.from.rank());
                    if !same_file {
                        s.push((b'a' + m.from.file()) as char);
                    } else if !same_rank {
                        s.push((b'1' + m.from.rank()) as char);
                    } else {
                        s.push_str(&m.from.to_string());
                    }
                }
            }
            if capture {
                s.push('x');
            }
            s.push_str(&m.to.to_string());
            if let Some(p) = m.promotion {
                s.push('=');
                s.push(p.letter().to_ascii_uppercase());
            }
            s
        }
    };
    let next = pos.make_move(m);
    if next.is_in_check(next.side_to_move()) {
        if next.legal_moves().is_empty() {
            s.push('#');
        } else {
            s.push('+');
        }
    }
    s
}
