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
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [
        Difficulty::Easy,
        Difficulty::Medium,
        Difficulty::Hard,
        Difficulty::Master,
    ];

    pub fn settings(self) -> LevelSettings {
        match self {
            Difficulty::Easy => LevelSettings {
                depth: Some(2),
                time: Duration::from_millis(300),
                noise: 120,
                book: true,
            },
            Difficulty::Medium => LevelSettings {
                depth: Some(4),
                time: Duration::from_millis(600),
                noise: 40,
                book: true,
            },
            Difficulty::Hard => LevelSettings {
                depth: None,
                time: Duration::from_millis(1000),
                noise: 0,
                book: true,
            },
            Difficulty::Master => LevelSettings {
                depth: None,
                time: Duration::from_millis(3000),
                noise: 0,
                book: true,
            },
        }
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
    level: Difficulty,
    stop: Arc<AtomicBool>,
    on_info: impl FnMut(&Info),
) -> Option<Move> {
    let s = level.settings();
    let seed = random_seed();
    if s.book {
        if let Some(m) = book::book_move(pos, seed) {
            return Some(m);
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
        difficulty,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
}

/// Fixed-depth search at full strength, without the book.
pub fn search(pos: &Position, depth: u32) -> SearchResult {
    Searcher::new(16).search(pos, &[], Limits::depth(depth), |_| {})
}
