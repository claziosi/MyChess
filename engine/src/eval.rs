//! Static evaluation: PeSTO tapered piece-square tables plus pawn structure,
//! mobility, king safety, rooks on open files, bishop pair and endgame
//! knowledge. Scores are in centipawns from the side to move's point of view.

use crate::bitboard::*;
use crate::pesto::*;
use crate::position::Position;
use crate::types::*;

/// A middlegame / endgame score pair.
#[derive(Clone, Copy, Default)]
struct S(i32, i32);

impl std::ops::AddAssign for S {
    fn add_assign(&mut self, o: S) {
        self.0 += o.0;
        self.1 += o.1;
    }
}
impl std::ops::SubAssign for S {
    fn sub_assign(&mut self, o: S) {
        self.0 -= o.0;
        self.1 -= o.1;
    }
}
impl std::ops::Mul<i32> for S {
    type Output = S;
    fn mul(self, k: i32) -> S {
        S(self.0 * k, self.1 * k)
    }
}

const BISHOP_PAIR: S = S(30, 55);
const DOUBLED: S = S(-8, -22);
const ISOLATED: S = S(-12, -14);
const BACKWARD: S = S(-6, -8);
/// Passed pawn bonus by relative rank (0 = own back rank).
const PASSED: [S; 8] = [
    S(0, 0),
    S(2, 8),
    S(5, 14),
    S(10, 28),
    S(25, 50),
    S(45, 90),
    S(70, 140),
    S(0, 0),
];
const PASSED_FREE_PATH: S = S(5, 25);
const CONNECTED: S = S(6, 6);
const ROOK_OPEN: S = S(28, 8);
const ROOK_SEMI_OPEN: S = S(12, 6);
const ROOK_SEVENTH: S = S(10, 25);
const KNIGHT_OUTPOST: S = S(20, 10);
/// Mobility weight per extra reachable square, and the "neutral" count.
const MOBILITY: [(S, i32); 4] = [
    (S(4, 4), 4),  // knight
    (S(5, 5), 6),  // bishop
    (S(2, 4), 6),  // rook
    (S(1, 2), 12), // queen
];
const SHIELD: [i32; 4] = [-30, 0, 12, 18]; // pawns in front of the king (0..=3)
/// Attack weight per piece kind on the enemy king zone.
const ATTACK_WEIGHT: [i32; 6] = [0, 20, 20, 40, 80, 0];

/// Game phase: 24 with all pieces, 0 with only kings and pawns.
pub fn phase(pos: &Position) -> i32 {
    let mut ph = 0;
    for c in [Color::White, Color::Black] {
        ph += pos.pieces_of(c, PieceKind::Knight).count_ones() as i32;
        ph += pos.pieces_of(c, PieceKind::Bishop).count_ones() as i32;
        ph += 2 * pos.pieces_of(c, PieceKind::Rook).count_ones() as i32;
        ph += 4 * pos.pieces_of(c, PieceKind::Queen).count_ones() as i32;
    }
    ph.min(24)
}

#[inline]
fn rel_sq(c: Color, sq: u8) -> usize {
    match c {
        Color::White => sq as usize,
        Color::Black => (sq ^ 56) as usize,
    }
}

#[inline]
fn rel_rank(c: Color, sq: u8) -> u8 {
    match c {
        Color::White => sq / 8,
        Color::Black => 7 - sq / 8,
    }
}

/// Squares in front of `sq` (towards promotion) on the same file.
#[inline]
fn front_span(c: Color, sq: u8) -> Bitboard {
    match c {
        Color::White => RAYS[0][sq as usize],
        Color::Black => RAYS[4][sq as usize],
    }
}

#[inline]
fn adjacent_files(file: u8) -> Bitboard {
    let mut m = 0;
    if file > 0 {
        m |= file_mask(file - 1);
    }
    if file < 7 {
        m |= file_mask(file + 1);
    }
    m
}

/// Squares attacked by all pawns of `c`.
fn pawn_attacks(c: Color, pawns: Bitboard) -> Bitboard {
    const NOT_A: Bitboard = !FILE_A;
    const NOT_H: Bitboard = !(FILE_A << 7);
    match c {
        Color::White => ((pawns & NOT_A) << 7) | ((pawns & NOT_H) << 9),
        Color::Black => ((pawns & NOT_A) >> 9) | ((pawns & NOT_H) >> 7),
    }
}

fn eval_side(pos: &Position, us: Color, king_attack: &mut i32) -> S {
    let them = us.opposite();
    let u = us;
    let mut s = S::default();
    let occ = pos.all_occupancy();
    let own = pos.occupancy(us);
    let my_pawns = pos.pieces_of(us, PieceKind::Pawn);
    let their_pawns = pos.pieces_of(them, PieceKind::Pawn);
    let their_pawn_att = pawn_attacks(them, their_pawns);
    let my_pawn_att = pawn_attacks(us, my_pawns);
    let mobility_area = !own & !their_pawn_att;

    // Enemy king zone for king-safety.
    let their_king = pos
        .pieces_of(them, PieceKind::King)
        .trailing_zeros()
        .min(63) as u8;
    let zone = KING_ATTACKS[their_king as usize] | bit(their_king);
    let mut attackers = 0;
    let mut attack_units = 0;

    // Material and piece-square tables.
    for (k, kind) in [
        PieceKind::Pawn,
        PieceKind::Knight,
        PieceKind::Bishop,
        PieceKind::Rook,
        PieceKind::Queen,
        PieceKind::King,
    ]
    .into_iter()
    .enumerate()
    {
        for sq in Bits(pos.pieces_of(u, kind)) {
            let r = rel_sq(us, sq);
            s += S(MG_VALUE[k] + MG_PST[k][r], EG_VALUE[k] + EG_PST[k][r]);
        }
    }

    if pos.pieces_of(us, PieceKind::Bishop).count_ones() >= 2 {
        s += BISHOP_PAIR;
    }

    // Pawn structure.
    for sq in Bits(my_pawns) {
        let file = sq % 8;
        let adj = adjacent_files(file);
        let front = front_span(us, sq);
        if my_pawns & front != 0 {
            s += DOUBLED;
        }
        if my_pawns & adj == 0 {
            s += ISOLATED;
        } else if PAWN_ATTACKS[them.index()][sq as usize] & my_pawns != 0
            || (KING_ATTACKS[sq as usize] & rank_mask(sq / 8) & my_pawns) != 0
        {
            s += CONNECTED;
        } else {
            // Backward: no friendly pawn level with or behind it on the
            // adjacent files, and its stop square is held by an enemy pawn.
            let stop = match us {
                Color::White => sq + 8,
                Color::Black => sq - 8,
            };
            if adj & my_pawns & !front_cone(us, sq) == 0 && their_pawn_att & bit(stop) != 0 {
                s += BACKWARD;
            }
        }
        // Passed pawn: no enemy pawn in front on this or adjacent files.
        let cone = front | (adj & front_cone(us, sq));
        if their_pawns & cone == 0 && my_pawns & front == 0 {
            let rr = rel_rank(us, sq) as usize;
            s += PASSED[rr];
            if occ & front == 0 {
                s += PASSED_FREE_PATH * ((rr as i32 - 2).max(0) / 2);
            }
            // King proximity in the endgame.
            let my_king = pos.pieces_of(us, PieceKind::King).trailing_zeros() as u8;
            let stop = match us {
                Color::White => (sq + 8).min(63),
                Color::Black => sq.saturating_sub(8),
            };
            s += S(
                0,
                (distance(their_king, stop) * 5 - distance(my_king, stop) * 2) * rr as i32 / 2,
            );
        }
    }

    // Pieces.
    let all_rooks_queens = pos.pieces_of(us, PieceKind::Rook) | pos.pieces_of(us, PieceKind::Queen);
    let all_diag = pos.pieces_of(us, PieceKind::Bishop) | pos.pieces_of(us, PieceKind::Queen);
    for sq in Bits(pos.pieces_of(us, PieceKind::Knight)) {
        let att = KNIGHT_ATTACKS[sq as usize];
        let (w, base) = MOBILITY[0];
        s += w * ((att & mobility_area).count_ones() as i32 - base);
        if att & zone != 0 {
            attackers += 1;
            attack_units += ATTACK_WEIGHT[1] * (att & zone).count_ones() as i32;
        }
        let rr = rel_rank(us, sq);
        if (3..=5).contains(&rr)
            && my_pawn_att & bit(sq) != 0
            && their_pawns & adjacent_files(sq % 8) & front_cone(us, sq) == 0
        {
            s += KNIGHT_OUTPOST;
        }
    }
    for sq in Bits(pos.pieces_of(us, PieceKind::Bishop)) {
        // X-ray through own queens.
        let att = bishop_attacks(sq, occ & !all_diag);
        let (w, base) = MOBILITY[1];
        s += w * ((att & mobility_area).count_ones() as i32 - base);
        if att & zone != 0 {
            attackers += 1;
            attack_units += ATTACK_WEIGHT[2] * (att & zone).count_ones() as i32;
        }
    }
    for sq in Bits(pos.pieces_of(us, PieceKind::Rook)) {
        let att = rook_attacks(sq, occ & !all_rooks_queens);
        let (w, base) = MOBILITY[2];
        s += w * ((att & mobility_area).count_ones() as i32 - base);
        if att & zone != 0 {
            attackers += 1;
            attack_units += ATTACK_WEIGHT[3] * (att & zone).count_ones() as i32;
        }
        let f = file_mask(sq % 8);
        if my_pawns & f == 0 {
            s += if their_pawns & f == 0 {
                ROOK_OPEN
            } else {
                ROOK_SEMI_OPEN
            };
        }
        if rel_rank(us, sq) == 6 && rel_rank(us, their_king) >= 6 {
            s += ROOK_SEVENTH;
        }
    }
    for sq in Bits(pos.pieces_of(us, PieceKind::Queen)) {
        let att = rook_attacks(sq, occ) | bishop_attacks(sq, occ);
        let (w, base) = MOBILITY[3];
        s += w * ((att & mobility_area).count_ones() as i32 - base);
        if att & zone != 0 {
            attackers += 1;
            attack_units += ATTACK_WEIGHT[4] * (att & zone).count_ones() as i32;
        }
    }

    // Our attack on their king (only counts with two or more attackers and
    // when we still have a queen or enough material).
    if attackers >= 2 && pos.pieces_of(us, PieceKind::Queen) != 0 {
        *king_attack = attack_units * attackers.min(5) / 4;
    } else if attackers >= 2 {
        *king_attack = attack_units * attackers.min(5) / 8;
    } else {
        *king_attack = 0;
    }

    // Own king shelter (middlegame only).
    let my_king = pos.pieces_of(us, PieceKind::King).trailing_zeros().min(63) as u8;
    let kf = my_king % 8;
    let mut shelter = 0;
    for f in kf.saturating_sub(1)..=(kf + 1).min(7) {
        let col = my_pawns & file_mask(f) & front_cone_full(us, my_king);
        let near = Bits(col).any(|p| distance(p, my_king) <= 2);
        shelter += SHIELD[if near {
            3
        } else if col != 0 {
            1
        } else {
            0
        }] / 3;
        // Open file next to our king.
        if (my_pawns | their_pawns) & file_mask(f) == 0 {
            shelter -= 12;
        }
    }
    s += S(shelter, 0);

    s
}

/// Squares strictly in front of `sq`'s rank (towards promotion), all files.
#[inline]
fn front_cone(c: Color, sq: u8) -> Bitboard {
    let r = sq / 8;
    match c {
        Color::White => {
            if r >= 7 {
                0
            } else {
                !0u64 << (8 * (r + 1))
            }
        }
        Color::Black => {
            if r == 0 {
                0
            } else {
                !0u64 >> (8 * (8 - r))
            }
        }
    }
}

/// Like [`front_cone`] but including the king's own rank.
#[inline]
fn front_cone_full(c: Color, sq: u8) -> Bitboard {
    front_cone(c, sq) | rank_mask(sq / 8)
}

#[inline]
fn distance(a: u8, b: u8) -> i32 {
    let df = (a % 8) as i32 - (b % 8) as i32;
    let dr = (a / 8) as i32 - (b / 8) as i32;
    df.abs().max(dr.abs())
}

#[inline]
fn center_distance(sq: u8) -> i32 {
    let f = (sq % 8) as i32;
    let r = (sq / 8) as i32;
    (3 - f).max(f - 4) + (3 - r).max(r - 4)
}

/// King danger in centipawns from attack units (quadratic, capped).
fn king_danger(units: i32) -> i32 {
    let u = units.max(0);
    (u * u / 400).min(500)
}

/// Evaluates the position from the side to move's point of view.
pub fn evaluate(pos: &Position) -> i32 {
    let (mut wa, mut ba) = (0, 0);
    let mut s = eval_side(pos, Color::White, &mut wa);
    s -= eval_side(pos, Color::Black, &mut ba);
    s += S(king_danger(wa) - king_danger(ba), 0);

    let ph = phase(pos);
    let mut score = (s.0 * ph + s.1 * (24 - ph)) / 24;

    // Endgame knowledge.
    let strong = if score > 0 {
        Color::White
    } else {
        Color::Black
    };
    let weak = strong.opposite();
    let material = |c: Color| {
        pos.pieces_of(c, PieceKind::Knight).count_ones() as i32 * 300
            + pos.pieces_of(c, PieceKind::Bishop).count_ones() as i32 * 300
            + pos.pieces_of(c, PieceKind::Rook).count_ones() as i32 * 500
            + pos.pieces_of(c, PieceKind::Queen).count_ones() as i32 * 900
    };
    let strong_pawns = pos.pieces_of(strong, PieceKind::Pawn).count_ones();
    let (ms, mw) = (material(strong), material(weak));
    if strong_pawns == 0 && ms - mw <= 300 {
        // Not enough to win without pawns (e.g. minor piece up, R vs B).
        score /= if ms < 500 { 16 } else { 4 };
    } else if pos.occupancy(weak).count_ones() == 1 && ms >= 500 {
        // Mop-up: drive the lone king to the edge and approach it.
        let sk = pos.pieces_of(strong, PieceKind::King).trailing_zeros() as u8;
        let wk = pos.pieces_of(weak, PieceKind::King).trailing_zeros() as u8;
        let bonus = 10 * center_distance(wk) + 4 * (14 - distance(sk, wk) * 2) + 200;
        score += if strong == Color::White {
            bonus
        } else {
            -bonus
        };
    } else if strong_pawns == 0 && ms > mw {
        score /= 2;
    }
    // Opposite-colored bishops endings are drawish.
    if ph <= 2 {
        let wb = pos.pieces_of(Color::White, PieceKind::Bishop);
        let bb = pos.pieces_of(Color::Black, PieceKind::Bishop);
        const DARK: Bitboard = 0xaa55_aa55_aa55_aa55;
        if wb.count_ones() == 1
            && bb.count_ones() == 1
            && material(Color::White) == 300
            && material(Color::Black) == 300
            && ((wb & DARK == 0) != (bb & DARK == 0))
        {
            score /= 2;
        }
    }

    match pos.side_to_move() {
        Color::White => score,
        Color::Black => -score,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirror(fen: &str) -> String {
        // Flip the board vertically and swap colors.
        let parts: Vec<&str> = fen.split(' ').collect();
        let board: Vec<String> = parts[0]
            .split('/')
            .rev()
            .map(|r| {
                r.chars()
                    .map(|c| {
                        if c.is_ascii_uppercase() {
                            c.to_ascii_lowercase()
                        } else {
                            c.to_ascii_uppercase()
                        }
                    })
                    .collect()
            })
            .collect();
        let side = if parts[1] == "w" { "b" } else { "w" };
        let castle: String = if parts[2] == "-" {
            "-".into()
        } else {
            let mut v: Vec<char> = parts[2]
                .chars()
                .map(|c| {
                    if c.is_ascii_uppercase() {
                        c.to_ascii_lowercase()
                    } else {
                        c.to_ascii_uppercase()
                    }
                })
                .collect();
            v.sort_by_key(|c| (c.is_ascii_lowercase(), *c != 'K' && *c != 'k'));
            v.into_iter().collect()
        };
        format!("{} {} {} - 0 1", board.join("/"), side, castle)
    }

    #[test]
    fn evaluation_is_color_symmetric() {
        for fen in [
            crate::position::START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            "6k1/5ppp/8/8/8/8/1R6/6K1 b - - 0 1",
            "8/8/4k3/8/8/8/3QK3/8 w - - 0 1",
        ] {
            let a = evaluate(&Position::from_fen(fen).unwrap());
            let b = evaluate(&Position::from_fen(&mirror(fen)).unwrap());
            assert_eq!(a, b, "{fen}");
        }
    }
}
