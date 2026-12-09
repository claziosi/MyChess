//! Pure-Rust chess engine: rules, bitboard move generation, game state, and
//! a computer opponent (alpha-beta search, tapered evaluation, opening book).
//! It has no dependencies and knows nothing about rendering, so it can be
//! tested on its own and reused by any front-end.

pub mod ai;
pub mod bitboard;
pub mod book;
pub mod eval;
pub mod game;
pub mod nnue;
mod pesto;
pub mod position;
pub mod review;
pub mod search;
pub mod training;
pub mod types;

pub use ai::{
    best_move, evaluate, search, strength, think, Difficulty, LevelSettings, SearchResult,
    MAX_STRENGTH,
};
pub use game::{to_san, DrawReason, Game, GameStatus, MoveError};
pub use position::{CastlingRights, FenError, MoveList, Position, START_FEN};
pub use search::{Info, Limits, Searcher};
pub use types::{Color, Move, MoveKind, Piece, PieceKind, Square};
