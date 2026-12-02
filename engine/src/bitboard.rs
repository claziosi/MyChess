//! Bitboard helpers and precomputed attack tables (built at compile time).

pub type Bitboard = u64;

pub const FILE_A: Bitboard = 0x0101_0101_0101_0101;
pub const RANK_1: Bitboard = 0xff;

pub const fn bit(sq: u8) -> Bitboard {
    1u64 << sq
}

pub const fn file_mask(file: u8) -> Bitboard {
    FILE_A << file
}

pub const fn rank_mask(rank: u8) -> Bitboard {
    RANK_1 << (8 * rank)
}

/// Iterates over the set squares of a bitboard.
#[derive(Clone, Copy)]
pub struct Bits(pub Bitboard);

impl Iterator for Bits {
    type Item = u8;
    #[inline]
    fn next(&mut self) -> Option<u8> {
        if self.0 == 0 {
            None
        } else {
            let s = self.0.trailing_zeros() as u8;
            self.0 &= self.0 - 1;
            Some(s)
        }
    }
}

const fn step_table(offsets: [(i8, i8); 8]) -> [Bitboard; 64] {
    let mut table = [0u64; 64];
    let mut sq = 0;
    while sq < 64 {
        let (f, r) = ((sq % 8) as i8, (sq / 8) as i8);
        let mut i = 0;
        while i < 8 {
            let (nf, nr) = (f + offsets[i].0, r + offsets[i].1);
            if nf >= 0 && nf < 8 && nr >= 0 && nr < 8 {
                table[sq] |= 1u64 << (nr * 8 + nf);
            }
            i += 1;
        }
        sq += 1;
    }
    table
}

pub const KNIGHT_ATTACKS: [Bitboard; 64] = step_table([
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
]);

pub const KING_ATTACKS: [Bitboard; 64] = step_table([
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
]);

const fn pawn_table(dir: i8) -> [Bitboard; 64] {
    let mut table = [0u64; 64];
    let mut sq = 0;
    while sq < 64 {
        let (f, r) = ((sq % 8) as i8, (sq / 8) as i8);
        let nr = r + dir;
        if nr >= 0 && nr < 8 {
            if f > 0 {
                table[sq] |= 1u64 << (nr * 8 + f - 1);
            }
            if f < 7 {
                table[sq] |= 1u64 << (nr * 8 + f + 1);
            }
        }
        sq += 1;
    }
    table
}

/// `PAWN_ATTACKS[color][sq]`: squares attacked by a pawn of that color on `sq`.
pub const PAWN_ATTACKS: [[Bitboard; 64]; 2] = [pawn_table(1), pawn_table(-1)];

/// Ray directions. The first four increase the square index (use the lowest
/// blocker), the last four decrease it (use the highest blocker).
pub const DIRS: [(i8, i8); 8] = [
    (0, 1),   // N
    (1, 1),   // NE
    (1, 0),   // E
    (-1, 1),  // NW
    (0, -1),  // S
    (-1, -1), // SW
    (-1, 0),  // W
    (1, -1),  // SE
];

const fn ray_table() -> [[Bitboard; 64]; 8] {
    let mut t = [[0u64; 64]; 8];
    let mut d = 0;
    while d < 8 {
        let mut sq = 0;
        while sq < 64 {
            let (mut f, mut r) = ((sq % 8) as i8, (sq / 8) as i8);
            loop {
                f += DIRS[d].0;
                r += DIRS[d].1;
                if f < 0 || f > 7 || r < 0 || r > 7 {
                    break;
                }
                t[d][sq] |= 1u64 << (r * 8 + f);
            }
            sq += 1;
        }
        d += 1;
    }
    t
}

pub const RAYS: [[Bitboard; 64]; 8] = ray_table();

#[inline]
fn ray_attacks(dir: usize, sq: u8, occ: Bitboard) -> Bitboard {
    let ray = RAYS[dir][sq as usize];
    let blockers = ray & occ;
    if blockers == 0 {
        return ray;
    }
    let first = if dir < 4 {
        blockers.trailing_zeros()
    } else {
        63 - blockers.leading_zeros()
    };
    ray ^ RAYS[dir][first as usize]
}

#[inline]
pub fn rook_attacks(sq: u8, occ: Bitboard) -> Bitboard {
    ray_attacks(0, sq, occ)
        | ray_attacks(2, sq, occ)
        | ray_attacks(4, sq, occ)
        | ray_attacks(6, sq, occ)
}

#[inline]
pub fn bishop_attacks(sq: u8, occ: Bitboard) -> Bitboard {
    ray_attacks(1, sq, occ)
        | ray_attacks(3, sq, occ)
        | ray_attacks(5, sq, occ)
        | ray_attacks(7, sq, occ)
}

/// Squares strictly between two aligned squares (0 if not aligned).
pub fn between(a: u8, b: u8) -> Bitboard {
    for ray in &RAYS {
        if ray[a as usize] & bit(b) != 0 {
            return ray[a as usize] & !ray[b as usize] & !bit(b);
        }
    }
    0
}

// ----- Zobrist keys -----------------------------------------------------------

const fn splitmix(state: u64) -> (u64, u64) {
    let s = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (s, z ^ (z >> 31))
}

pub struct ZobristKeys {
    /// `[color][kind][square]`
    pub pieces: [[[u64; 64]; 6]; 2],
    pub black_to_move: u64,
    /// Indexed by the 4-bit castling rights mask.
    pub castling: [u64; 16],
    pub en_passant_file: [u64; 8],
}

const fn zobrist() -> ZobristKeys {
    let mut z = ZobristKeys {
        pieces: [[[0; 64]; 6]; 2],
        black_to_move: 0,
        castling: [0; 16],
        en_passant_file: [0; 8],
    };
    let mut state = 0x1234_5678_9abc_def0u64;
    let mut c = 0;
    while c < 2 {
        let mut k = 0;
        while k < 6 {
            let mut s = 0;
            while s < 64 {
                let (ns, v) = splitmix(state);
                state = ns;
                z.pieces[c][k][s] = v;
                s += 1;
            }
            k += 1;
        }
        c += 1;
    }
    let (ns, v) = splitmix(state);
    state = ns;
    z.black_to_move = v;
    let mut i = 1;
    while i < 16 {
        let (ns, v) = splitmix(state);
        state = ns;
        z.castling[i] = v;
        i += 1;
    }
    let mut f = 0;
    while f < 8 {
        let (ns, v) = splitmix(state);
        state = ns;
        z.en_passant_file[f] = v;
        f += 1;
    }
    z
}

pub static ZOBRIST: ZobristKeys = zobrist();
