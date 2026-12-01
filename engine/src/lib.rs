//! Pure-Rust chess engine: rules, legal move generation, game state and a
//! simple AI. It has no dependencies and knows nothing about rendering, so it
//! can be tested on its own and reused by any front-end.

pub mod ai;
pub mod bitboard;
mod pesto;
pub mod game;
pub mod position;
pub mod types;

pub use ai::{best_move, evaluate, search, Difficulty};
pub use game::{to_san, DrawReason, Game, GameStatus, MoveError};
pub use position::{CastlingRights, FenError, MoveList, Position, START_FEN};
pub use types::{Color, Move, MoveKind, Piece, PieceKind, Square};
