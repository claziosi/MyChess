//! NNUE evaluation: a small neural network trained on MyChess's own games.
//!
//! Inputs: 768 features per point of view (own / opponent piece, kind,
//! square seen from that side). Hidden layer of [`HIDDEN`] neurons shared by
//! both points of view, squared clipped ReLU, one output.

use crate::position::Position;
use crate::types::{Piece, Square};
// ----- training records --------------------------------------------------------

/// A training position: 32 bytes on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub occupancy: u64,
    /// Pieces in square order, one nibble each (`color * 6 + kind`).
    pub pieces: [u8; 16],
    /// Search score from White's point of view (centipawns).
    pub score: i16,
    /// 0 Black won, 1 draw, 2 White won.
    pub result: u8,
    /// 0 White to move, 1 Black.
    pub stm: u8,
}

impl Record {
    pub fn new(pos: &Position, score: i16, result: u8) -> Record {
        let mut occupancy = 0u64;
        let mut pieces = [0u8; 16];
        let mut n = 0;
        for sq in 0..64u8 {
            if let Some(p) = pos.piece_at(Square(sq)) {
                occupancy |= 1 << sq;
                let code = (p.color.index() * 6 + p.kind.index()) as u8;
                pieces[n / 2] |= code << ((n % 2) * 4);
                n += 1;
            }
        }
        Record {
            occupancy,
            pieces,
            score,
            result,
            stm: pos.side_to_move().index() as u8,
        }
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[..8].copy_from_slice(&self.occupancy.to_le_bytes());
        b[8..24].copy_from_slice(&self.pieces);
        b[24..26].copy_from_slice(&self.score.to_le_bytes());
        b[26] = self.result;
        b[27] = self.stm;
        b
    }

    pub fn from_bytes(b: &[u8]) -> Record {
        let mut pieces = [0u8; 16];
        pieces.copy_from_slice(&b[8..24]);
        Record {
            occupancy: u64::from_le_bytes(b[..8].try_into().unwrap()),
            pieces,
            score: i16::from_le_bytes([b[24], b[25]]),
            result: b[26],
            stm: b[27],
        }
    }

    /// (square, color index, kind index) of every piece.
    pub fn piece_list(&self) -> impl Iterator<Item = (u8, usize, usize)> + '_ {
        let mut occ = self.occupancy;
        let mut n = 0;
        std::iter::from_fn(move || {
            if occ == 0 {
                return None;
            }
            let sq = occ.trailing_zeros() as u8;
            occ &= occ - 1;
            let code = ((self.pieces[n / 2] >> ((n % 2) * 4)) & 15) as usize;
            n += 1;
            Some((sq, code / 6, code % 6))
        })
    }
}

/// Input index of a piece seen from `persp` (0 White, 1 Black).
#[inline]
pub fn feature(persp: usize, color: usize, kind: usize, sq: u8) -> usize {
    let (side, sq) = if persp == 0 {
        (color, sq)
    } else {
        (color ^ 1, sq ^ 56)
    };
    side * 384 + kind * 64 + sq as usize
}

// ----- network -------------------------------------------------------------------

pub const INPUTS: usize = 768;
pub const HIDDEN: usize = 256;
/// Quantization: hidden weights ×QA, output weights ×QB.
pub const QA: i32 = 255;
pub const QB: i32 = 64;
/// Output scale: network units to centipawns.
pub const SCALE: i32 = 400;

/// Quantized network, as written by the trainer (little-endian i16):
/// feature weights [INPUTS][HIDDEN], feature biases [HIDDEN],
/// output weights [2 * HIDDEN] (side to move first), output bias.
pub struct Network {
    pub ft_w: Vec<[i16; HIDDEN]>,
    pub ft_b: [i16; HIDDEN],
    pub out_w: [i16; 2 * HIDDEN],
    pub out_b: i16,
}

pub const NET_BYTES: usize = 2 * (INPUTS * HIDDEN + HIDDEN + 2 * HIDDEN + 1);

impl Network {
    pub fn from_bytes(b: &[u8]) -> Option<Network> {
        if b.len() < NET_BYTES {
            return None;
        }
        let mut it = b.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c));
        let mut ft_w = vec![[0i16; HIDDEN]; INPUTS];
        for row in ft_w.iter_mut() {
            for w in row.iter_mut() {
                *w = it.next()?;
            }
        }
        let mut ft_b = [0i16; HIDDEN];
        for w in ft_b.iter_mut() {
            *w = it.next()?;
        }
        let mut out_w = [0i16; 2 * HIDDEN];
        for w in out_w.iter_mut() {
            *w = it.next()?;
        }
        let out_b = it.next()?;
        Some(Network {
            ft_w,
            ft_b,
            out_w,
            out_b,
        })
    }

    /// Hidden layer of both points of view, from scratch.
    pub fn accumulate(&self, pos: &Position) -> Acc {
        let mut acc = [self.ft_b; 2];
        let mut occ = pos.all_occupancy();
        while occ != 0 {
            let sq = occ.trailing_zeros() as u8;
            occ &= occ - 1;
            let Some(Piece { color, kind }) = pos.piece_at(Square(sq)) else {
                continue;
            };
            for (persp, a) in acc.iter_mut().enumerate() {
                let row = &self.ft_w[feature(persp, color.index(), kind.index(), sq)];
                for (x, w) in a.iter_mut().zip(row.iter()) {
                    *x = x.wrapping_add(*w);
                }
            }
        }
        acc
    }

    /// Score in centipawns for the side to move (from scratch).
    pub fn evaluate(&self, pos: &Position) -> i32 {
        let acc = self.accumulate(pos);
        self.output(&acc, pos.side_to_move().index())
    }

    /// Output layer: centipawns for `stm` (0 White, 1 Black).
    #[inline]
    pub fn output(&self, acc: &Acc, stm: usize) -> i32 {
        let mut sum: i64 = 0;
        for (half, a) in [&acc[stm], &acc[stm ^ 1]].into_iter().enumerate() {
            let w = &self.out_w[half * HIDDEN..(half + 1) * HIDDEN];
            let mut part: i64 = 0;
            for (x, w) in a.iter().zip(w.iter()) {
                let c = (*x as i32).clamp(0, QA);
                // c * w fits in an i32; times c needs 64 bits.
                part += ((c * *w as i32) as i64) * c as i64;
            }
            sum += part;
        }
        // sum is in QA*QA*QB units; bring it back to QA*QB, add the bias.
        let out = sum / QA as i64 + self.out_b as i64;
        (out * SCALE as i64 / (QA * QB) as i64) as i32
    }

    #[inline]
    fn add_piece(&self, acc: &mut Acc, color: usize, kind: usize, sq: u8, sign: i16) {
        for (persp, a) in acc.iter_mut().enumerate() {
            let row = &self.ft_w[feature(persp, color, kind, sq)];
            if sign > 0 {
                for (x, w) in a.iter_mut().zip(row.iter()) {
                    *x = x.wrapping_add(*w);
                }
            } else {
                for (x, w) in a.iter_mut().zip(row.iter()) {
                    *x = x.wrapping_sub(*w);
                }
            }
        }
    }
}

/// Hidden layer of both points of view (White's, then Black's).
pub type Acc = [[i16; HIDDEN]; 2];

/// Piece bitboards [color][kind] of a position.
type Boards = [[u64; 6]; 2];

fn boards(pos: &Position) -> Boards {
    let mut b = [[0u64; 6]; 2];
    for (c, color) in [crate::types::Color::White, crate::types::Color::Black]
        .into_iter()
        .enumerate()
    {
        for (k, kind) in PIECE_KINDS.into_iter().enumerate() {
            b[c][k] = pos.pieces_of(color, kind);
        }
    }
    b
}

const PIECE_KINDS: [crate::types::PieceKind; 6] = [
    crate::types::PieceKind::Pawn,
    crate::types::PieceKind::Knight,
    crate::types::PieceKind::Bishop,
    crate::types::PieceKind::Rook,
    crate::types::PieceKind::Queen,
    crate::types::PieceKind::King,
];

#[derive(Clone)]
struct Slot {
    acc: Acc,
    boards: Boards,
    valid: bool,
}

/// Accumulators along the search path, one per ply. A position's hidden
/// layer is derived from a nearby one by adding and removing only the
/// pieces that differ, which is what makes the network fast.
pub struct AccStack {
    slots: Vec<Slot>,
}

impl AccStack {
    pub fn new(plies: usize) -> AccStack {
        AccStack {
            slots: vec![
                Slot {
                    acc: [[0; HIDDEN]; 2],
                    boards: [[0; 6]; 2],
                    valid: false,
                };
                plies + 2
            ],
        }
    }

    /// Forgets every accumulator (after a change of network).
    pub fn reset(&mut self) {
        for s in &mut self.slots {
            s.valid = false;
        }
    }

    /// Centipawns for the side to move of `pos`, met at `ply` of the search.
    pub fn evaluate(&mut self, net: &Network, pos: &Position, ply: usize) -> i32 {
        let ply = ply.min(self.slots.len() - 1);
        let cur = boards(pos);
        let changes = |b: &Boards| -> u32 {
            let mut n = 0;
            for c in 0..2 {
                for k in 0..6 {
                    n += (b[c][k] ^ cur[c][k]).count_ones();
                }
            }
            n
        };
        // The closest accumulator: this ply's (a sibling) or the parent's.
        let mut best: Option<(usize, u32)> = None;
        for p in [ply, ply.saturating_sub(1)] {
            let s = &self.slots[p];
            if s.valid {
                let d = changes(&s.boards);
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((p, d));
                }
            }
        }
        match best {
            Some((src, d)) if d <= 8 => {
                if src != ply {
                    let (a, b) = self.slots.split_at_mut(ply);
                    b[0].acc = a[src].acc;
                    b[0].boards = a[src].boards;
                }
                let slot = &mut self.slots[ply];
                #[allow(clippy::needless_range_loop)] // indexes three arrays
                for c in 0..2 {
                    for k in 0..6 {
                        let mut gone = slot.boards[c][k] & !cur[c][k];
                        while gone != 0 {
                            let sq = gone.trailing_zeros() as u8;
                            gone &= gone - 1;
                            net.add_piece(&mut slot.acc, c, k, sq, -1);
                        }
                        let mut new = cur[c][k] & !slot.boards[c][k];
                        while new != 0 {
                            let sq = new.trailing_zeros() as u8;
                            new &= new - 1;
                            net.add_piece(&mut slot.acc, c, k, sq, 1);
                        }
                    }
                }
            }
            _ => self.slots[ply].acc = net.accumulate(pos),
        }
        let slot = &mut self.slots[ply];
        slot.boards = cur;
        slot.valid = true;
        net.output(&slot.acc, pos.side_to_move().index())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_net() -> Network {
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut r = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 201) as i16 - 100
        };
        let mut ft_w = vec![[0i16; HIDDEN]; INPUTS];
        for row in ft_w.iter_mut() {
            for w in row.iter_mut() {
                *w = r();
            }
        }
        let mut ft_b = [0i16; HIDDEN];
        ft_b.iter_mut().for_each(|w| *w = r());
        let mut out_w = [0i16; 2 * HIDDEN];
        out_w.iter_mut().for_each(|w| *w = r());
        Network {
            ft_w,
            ft_b,
            out_w,
            out_b: r(),
        }
    }

    #[test]
    fn incremental_matches_refresh() {
        let net = random_net();
        let mut stack = AccStack::new(64);
        let mut pos = Position::from_fen(
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        )
        .unwrap();
        // Walk down random lines, evaluating at each ply, then siblings.
        let mut seed = 7u64;
        for line in 0..40 {
            let mut p = pos;
            for ply in 0..24 {
                assert_eq!(
                    stack.evaluate(&net, &p, ply),
                    net.evaluate(&p),
                    "line {line} ply {ply}"
                );
                let moves = p.legal_moves();
                if moves.is_empty() {
                    break;
                }
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                p = p.make_move(moves[(seed >> 33) as usize % moves.len()]);
            }
            if line == 20 {
                pos = Position::start();
            }
        }
    }

    #[test]
    fn record_roundtrip() {
        let pos = Position::from_fen("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1").unwrap();
        let r = Record::new(&pos, -42, 2);
        let back = Record::from_bytes(&r.to_bytes());
        assert_eq!(r, back);
        let pieces: Vec<_> = back.piece_list().collect();
        assert_eq!(pieces.len(), pos.all_occupancy().count_ones() as usize);
    }
}
