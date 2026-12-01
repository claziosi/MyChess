//! The computer opponent: difficulty levels on top of the opening book and
//! the search.

use crate::book;
use crate::position::Position;
use crate::search::{Info, Limits, Searcher};
use crate::types::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub use crate::eval::evaluate;
pub use crate::search::SearchResult;

/// Difficulty levels, from beginner to full strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
    Master,
}

/// How a level plays.
#[derive(Debug, Clone, Copy)]
pub struct LevelSettings {
    /// Maximum search depth (plies), if limited.
    pub depth: Option<u32>,
    /// Thinking time per move.
    pub time: Duration,
    /// Amplitude of the evaluation noise (centipawns), 0 for best play.
    pub noise: i32,
    /// Plays from the opening book while it can.
    pub book: bool,
    /// Chance (percent) of playing a random legal move instead of searching,
    /// like a beginner who overlooks things.
    pub blunder: u32,
}

/// Number of strength steps of [`strength`].
pub const MAX_STRENGTH: u8 = 10;

/// Settings for a strength from 1 (beginner) to [`MAX_STRENGTH`] (full
/// strength). The Elo each step reaches is measured with the `match` example.
pub fn strength(level: u8) -> LevelSettings {
    let ms = Duration::from_millis;
    let (depth, time, noise, blunder) = match level.clamp(1, MAX_STRENGTH) {
        1 => (Some(1), ms(200), 350, 15),
        2 => (Some(1), ms(250), 220, 8),
        3 => (Some(2), ms(300), 150, 4),
        4 => (Some(2), ms(300), 90, 2),
        5 => (Some(3), ms(400), 60, 1),
        6 => (Some(4), ms(500), 40, 0),
        7 => (Some(6), ms(600), 25, 0),
        8 => (Some(8), ms(800), 12, 0),
        9 => (Some(12), ms(1000), 0, 0),
        _ => (None, ms(2500), 0, 0),
    };
    LevelSettings {
        depth,
        time,
        noise,
        book: true,
        blunder,
    }
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Easy,
        Difficulty::Medium,
        Difficulty::Hard,
        Difficulty::Master,
    ];

    /// Settings of the level (on the [`strength`] scale, without random
    /// blunders so that the results stay reproducible).
    pub fn settings(self) -> LevelSettings {
        let s = strength(match self {
            Difficulty::Easy => 3,
            Difficulty::Medium => 5,
            Difficulty::Hard => 8,
            Difficulty::Master => MAX_STRENGTH,
        });
        LevelSettings { blunder: 0, ..s }
    }

    /// Maximum depth of the level (kept for compatibility).
    pub fn depth(self) -> u32 {
        self.settings().depth.unwrap_or(64)
    }

    pub fn next(self) -> Difficulty {
        match self {
            Difficulty::Easy => Difficulty::Medium,
            Difficulty::Medium => Difficulty::Hard,
            Difficulty::Hard => Difficulty::Master,
            Difficulty::Master => Difficulty::Easy,
        }
    }
}

fn random_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Chooses a move for the side to move.
///
/// * `history`: hashes of the earlier positions of the game (oldest first),
///   so that the engine knows about repetitions.
/// * `stop`: set it to abort the thinking early (the best move found so far
///   is returned).
/// * `on_info`: called after each completed search iteration.
pub fn think(
    searcher: &mut Searcher,
    pos: &Position,
    history: &[u64],
    s: LevelSettings,
    stop: Arc<AtomicBool>,
    on_info: impl FnMut(&Info),
) -> Option<Move> {
    let seed = random_seed();
    if s.book {
        if let Some(m) = book::book_move(pos, seed) {
            return Some(m);
        }
    }
    if s.blunder > 0 && seed % 100 < s.blunder as u64 {
        let moves = pos.legal_moves();
        if !moves.is_empty() {
            return Some(moves[(seed / 100) as usize % moves.len()]);
        }
    }
    searcher.set_stop_flag(stop);
    searcher.set_noise(s.noise, seed);
    let limits = Limits {
        depth: s.depth,
        ..Limits::movetime(s.time)
    };
    searcher.search(pos, history, limits, on_info).best_move
}

/// Picks a move at the given difficulty (convenience wrapper around [`think`]).
pub fn best_move(pos: &Position, difficulty: Difficulty) -> Option<Move> {
    let mut searcher = Searcher::new(16);
    think(
        &mut searcher,
        pos,
        &[],
        difficulty.settings(),
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
}

/// Fixed-depth search at full strength, without the book.
pub fn search(pos: &Position, depth: u32) -> SearchResult {
    Searcher::new(16).search(pos, &[], Limits::depth(depth), |_| {})
}
