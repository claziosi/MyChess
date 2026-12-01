//! A simple computer opponent: negamax with alpha-beta pruning, quiescence
//! search, MVV-LVA move ordering and piece-square table evaluation.

use crate::position::Position;
use crate::types::*;

const MATE: i32 = 1_000_000;
const INF: i32 = 10_000_000;

/// Difficulty levels map to search depths (in plies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

impl Difficulty {
    pub fn depth(self) -> u32 {
        match self {
            Difficulty::Easy => 1,
            Difficulty::Medium => 3,
            Difficulty::Hard => 4,
        }
    }

    pub fn next(self) -> Difficulty {
        match self {
            Difficulty::Easy => Difficulty::Medium,
            Difficulty::Medium => Difficulty::Hard,
            Difficulty::Hard => Difficulty::Easy,
        }
    }
}

fn piece_value(kind: PieceKind) -> i32 {
    match kind {
        PieceKind::Pawn => 100,
        PieceKind::Knight => 320,
        PieceKind::Bishop => 330,
        PieceKind::Rook => 500,
        PieceKind::Queen => 900,
        PieceKind::King => 20_000,
    }
}

// Piece-square tables from white's point of view, index 0 = a8 (row-major
// from the top, as usually printed). Values from the "simplified evaluation
// function" by Tomasz Michniewski.
#[rustfmt::skip]
const PAWN_PST: [i32; 64] = [
     0,  0,  0,  0,  0,  0,  0,  0,
    50, 50, 50, 50, 50, 50, 50, 50,
    10, 10, 20, 30, 30, 20, 10, 10,
     5,  5, 10, 25, 25, 10,  5,  5,
     0,  0,  0, 20, 20,  0,  0,  0,
     5, -5,-10,  0,  0,-10, -5,  5,
     5, 10, 10,-20,-20, 10, 10,  5,
     0,  0,  0,  0,  0,  0,  0,  0,
];
#[rustfmt::skip]
const KNIGHT_PST: [i32; 64] = [
    -50,-40,-30,-30,-30,-30,-40,-50,
    -40,-20,  0,  0,  0,  0,-20,-40,
    -30,  0, 10, 15, 15, 10,  0,-30,
    -30,  5, 15, 20, 20, 15,  5,-30,
    -30,  0, 15, 20, 20, 15,  0,-30,
    -30,  5, 10, 15, 15, 10,  5,-30,
    -40,-20,  0,  5,  5,  0,-20,-40,
    -50,-40,-30,-30,-30,-30,-40,-50,
];
#[rustfmt::skip]
const BISHOP_PST: [i32; 64] = [
    -20,-10,-10,-10,-10,-10,-10,-20,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -10,  0,  5, 10, 10,  5,  0,-10,
    -10,  5,  5, 10, 10,  5,  5,-10,
    -10,  0, 10, 10, 10, 10,  0,-10,
    -10, 10, 10, 10, 10, 10, 10,-10,
    -10,  5,  0,  0,  0,  0,  5,-10,
    -20,-10,-10,-10,-10,-10,-10,-20,
];
#[rustfmt::skip]
const ROOK_PST: [i32; 64] = [
     0,  0,  0,  0,  0,  0,  0,  0,
     5, 10, 10, 10, 10, 10, 10,  5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
     0,  0,  0,  5,  5,  0,  0,  0,
];
#[rustfmt::skip]
const QUEEN_PST: [i32; 64] = [
    -20,-10,-10, -5, -5,-10,-10,-20,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -10,  0,  5,  5,  5,  5,  0,-10,
     -5,  0,  5,  5,  5,  5,  0, -5,
      0,  0,  5,  5,  5,  5,  0, -5,
    -10,  5,  5,  5,  5,  5,  0,-10,
    -10,  0,  5,  0,  0,  0,  0,-10,
    -20,-10,-10, -5, -5,-10,-10,-20,
];
#[rustfmt::skip]
const KING_PST: [i32; 64] = [
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -20,-30,-30,-40,-40,-30,-30,-20,
    -10,-20,-20,-20,-20,-20,-20,-10,
     20, 20,  0,  0,  0,  0, 20, 20,
     20, 30, 10,  0,  0, 10, 30, 20,
];

fn pst(kind: PieceKind) -> &'static [i32; 64] {
    match kind {
        PieceKind::Pawn => &PAWN_PST,
        PieceKind::Knight => &KNIGHT_PST,
        PieceKind::Bishop => &BISHOP_PST,
        PieceKind::Rook => &ROOK_PST,
        PieceKind::Queen => &QUEEN_PST,
        PieceKind::King => &KING_PST,
    }
}

/// Static evaluation in centipawns from the side to move's point of view.
pub fn evaluate(pos: &Position) -> i32 {
    let mut score = 0;
    for (sq, p) in pos.pieces() {
        // Table index: tables are printed with rank 8 first.
        let idx = match p.color {
            Color::White => (7 - sq.rank() as usize) * 8 + sq.file() as usize,
            Color::Black => sq.rank() as usize * 8 + sq.file() as usize,
        };
        let v = piece_value(p.kind) + pst(p.kind)[idx];
        if p.color == Color::White {
            score += v;
        } else {
            score -= v;
        }
    }
    match pos.side_to_move() {
        Color::White => score,
        Color::Black => -score,
    }
}

/// Move ordering score: captures first (most valuable victim, least valuable
/// attacker), then promotions.
fn order_score(pos: &Position, m: &Move) -> i32 {
    let mut s = 0;
    if pos.is_capture(*m) {
        let victim = pos
            .piece_at(m.to)
            .map(|p| p.kind)
            .unwrap_or(PieceKind::Pawn);
        let attacker = pos
            .piece_at(m.from)
            .map(|p| p.kind)
            .unwrap_or(PieceKind::Pawn);
        s += 10 * piece_value(victim) - piece_value(attacker) + 100_000;
    }
    if let Some(p) = m.promotion {
        s += piece_value(p) + 50_000;
    }
    s
}

fn ordered(pos: &Position, mut moves: Vec<Move>) -> Vec<Move> {
    moves.sort_by_key(|m| -order_score(pos, m));
    moves
}

pub struct SearchResult {
    pub best_move: Option<Move>,
    pub score: i32,
    pub nodes: u64,
}

struct Searcher {
    nodes: u64,
}

impl Searcher {
    fn quiescence(&mut self, pos: &Position, mut alpha: i32, beta: i32) -> i32 {
        self.nodes += 1;
        let stand_pat = evaluate(pos);
        if stand_pat >= beta {
            return beta;
        }
        if stand_pat > alpha {
            alpha = stand_pat;
        }
        let us = pos.side_to_move();
        let captures: Vec<Move> = pos
            .pseudo_legal_moves()
            .into_iter()
            .filter(|m| pos.is_capture(*m) || m.promotion == Some(PieceKind::Queen))
            .collect();
        for m in ordered(pos, captures) {
            let next = pos.make_move(m);
            if next.is_in_check(us) {
                continue;
            }
            let score = -self.quiescence(&next, -beta, -alpha);
            if score >= beta {
                return beta;
            }
            if score > alpha {
                alpha = score;
            }
        }
        alpha
    }

    fn negamax(&mut self, pos: &Position, depth: u32, ply: i32, mut alpha: i32, beta: i32) -> i32 {
        let moves = pos.legal_moves();
        if moves.is_empty() {
            return if pos.is_in_check(pos.side_to_move()) {
                -MATE + ply
            } else {
                0
            };
        }
        if pos.halfmove_clock() >= 100 || pos.is_insufficient_material() {
            return 0;
        }
        if depth == 0 {
            return self.quiescence(pos, alpha, beta);
        }
        self.nodes += 1;
        for m in ordered(pos, moves) {
            let score = -self.negamax(&pos.make_move(m), depth - 1, ply + 1, -beta, -alpha);
            if score >= beta {
                return beta;
            }
            if score > alpha {
                alpha = score;
            }
        }
        alpha
    }
}

/// Searches `pos` to `depth` plies and returns the best move found.
pub fn search(pos: &Position, depth: u32) -> SearchResult {
    let mut searcher = Searcher { nodes: 0 };
    let moves = ordered(pos, pos.legal_moves());
    let mut best_move = None;
    let mut alpha = -INF;
    let beta = INF;
    for m in moves {
        let score = -searcher.negamax(&pos.make_move(m), depth.saturating_sub(1), 1, -beta, -alpha);
        if best_move.is_none() || score > alpha {
            alpha = score;
            best_move = Some(m);
        }
    }
    SearchResult {
        best_move,
        score: alpha,
        nodes: searcher.nodes,
    }
}

/// Convenience wrapper: best move at the given difficulty.
pub fn best_move(pos: &Position, difficulty: Difficulty) -> Option<Move> {
    search(pos, difficulty.depth()).best_move
}
