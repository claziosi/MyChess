//! Small embedded opening book: well-known main lines, indexed by position
//! hash so that transpositions are recognised.

use crate::position::Position;
use crate::types::Move;
use std::collections::HashMap;
use std::sync::OnceLock;

const LINES: &str = include_str!("book.txt");

type Book = HashMap<u64, Vec<(Move, u32)>>;

fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        let mut map: Book = HashMap::new();
        for line in LINES.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut pos = Position::start();
            for uci in line.split_whitespace() {
                let Some(m) = pos.parse_uci(uci) else {
                    debug_assert!(false, "illegal book move {uci} in: {line}");
                    break;
                };
                let entry = map.entry(pos.hash()).or_default();
                match entry.iter_mut().find(|(bm, _)| *bm == m) {
                    Some((_, w)) => *w += 1,
                    None => entry.push((m, 1)),
                }
                pos = pos.make_move(m);
            }
        }
        map
    })
}

/// All book moves for `pos` with their weights.
pub fn book_moves(pos: &Position) -> Vec<(Move, u32)> {
    book().get(&pos.hash()).cloned().unwrap_or_default()
}

/// Picks a book move at random (weighted), using `seed` as the source of
/// randomness. Returns `None` when the position is out of book.
pub fn book_move(pos: &Position, seed: u64) -> Option<Move> {
    let moves = book().get(&pos.hash())?;
    let total: u32 = moves.iter().map(|(_, w)| w).sum();
    let mut x = mix(seed) % total as u64;
    for &(m, w) in moves {
        if x < w as u64 {
            return Some(m);
        }
        x -= w as u64;
    }
    None
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_book_line_is_legal() {
        for line in LINES
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            let mut pos = Position::start();
            for uci in line.split_whitespace() {
                let m = pos
                    .parse_uci(uci)
                    .unwrap_or_else(|| panic!("illegal move {uci} in line: {line}"));
                pos = pos.make_move(m);
            }
        }
    }

    #[test]
    fn start_position_is_in_book() {
        let moves = book_moves(&Position::start());
        assert!(moves.len() >= 3);
        assert!(book_move(&Position::start(), 42).is_some());
    }
}
