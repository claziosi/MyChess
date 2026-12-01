//! Board representation (bitboards plus a mailbox), FEN parsing, move
//! generation and move execution, with an incrementally updated Zobrist hash.

use crate::bitboard::*;
use crate::types::*;
use std::fmt;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Castling rights for both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CastlingRights {
    pub white_kingside: bool,
    pub white_queenside: bool,
    pub black_kingside: bool,
    pub black_queenside: bool,
}

impl CastlingRights {
    pub fn all() -> CastlingRights {
        CastlingRights {
            white_kingside: true,
            white_queenside: true,
            black_kingside: true,
            black_queenside: true,
        }
    }

    /// The rights as a 4-bit mask (K = 1, Q = 2, k = 4, q = 8).
    pub fn mask(&self) -> usize {
        self.white_kingside as usize
            | (self.white_queenside as usize) << 1
            | (self.black_kingside as usize) << 2
            | (self.black_queenside as usize) << 3
    }

    fn kingside(&self, c: Color) -> bool {
        match c {
            Color::White => self.white_kingside,
            Color::Black => self.black_kingside,
        }
    }

    fn queenside(&self, c: Color) -> bool {
        match c {
            Color::White => self.white_queenside,
            Color::Black => self.black_queenside,
        }
    }

    /// Clears rights affected by a piece leaving or arriving on `sq`.
    fn touch(&mut self, sq: u8) {
        match sq {
            0 => self.white_queenside = false,
            7 => self.white_kingside = false,
            4 => {
                self.white_kingside = false;
                self.white_queenside = false;
            }
            56 => self.black_queenside = false,
            63 => self.black_kingside = false,
            60 => {
                self.black_kingside = false;
                self.black_queenside = false;
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FenError {
    WrongFieldCount,
    BadBoard,
    BadSideToMove,
    BadCastling,
    BadEnPassant,
    BadCounter,
    MissingKing,
}

impl fmt::Display for FenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid FEN: {self:?}")
    }
}

impl std::error::Error for FenError {}

const NULL_MOVE: Move = Move {
    from: Square(0),
    to: Square(0),
    promotion: None,
    kind: MoveKind::Normal,
};

/// A fixed-capacity move list (no allocation during search).
#[derive(Clone)]
pub struct MoveList {
    moves: [Move; 256],
    len: usize,
}

impl Default for MoveList {
    fn default() -> Self {
        MoveList::new()
    }
}

impl MoveList {
    pub fn new() -> MoveList {
        MoveList {
            moves: [NULL_MOVE; 256],
            len: 0,
        }
    }
    #[inline]
    pub fn push(&mut self, m: Move) {
        self.moves[self.len] = m;
        self.len += 1;
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }
    pub fn as_mut_slice(&mut self) -> &mut [Move] {
        &mut self.moves[..self.len]
    }
}

/// A complete chess position. It is `Copy`, so search uses copy-make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    board: [Option<Piece>; 64],
    bb: [[Bitboard; 6]; 2],
    occ: [Bitboard; 2],
    side_to_move: Color,
    castling: CastlingRights,
    en_passant: Option<Square>,
    halfmove_clock: u32,
    fullmove_number: u32,
    hash: u64,
}

impl Default for Position {
    fn default() -> Self {
        Position::start()
    }
}

impl Position {
    pub fn start() -> Position {
        Position::from_fen(START_FEN).expect("start FEN is valid")
    }

    /// An empty board with white to move (useful to build positions in tests).
    pub fn empty() -> Position {
        Position {
            board: [None; 64],
            bb: [[0; 6]; 2],
            occ: [0; 2],
            side_to_move: Color::White,
            castling: CastlingRights::default(),
            en_passant: None,
            halfmove_clock: 0,
            fullmove_number: 1,
            hash: 0,
        }
    }

    pub fn from_fen(fen: &str) -> Result<Position, FenError> {
        let fields: Vec<&str> = fen.split_whitespace().collect();
        if fields.len() < 4 || fields.len() > 6 {
            return Err(FenError::WrongFieldCount);
        }
        let mut pos = Position::empty();

        let ranks: Vec<&str> = fields[0].split('/').collect();
        if ranks.len() != 8 {
            return Err(FenError::BadBoard);
        }
        for (i, rank_str) in ranks.iter().enumerate() {
            let rank = 7 - i as u8;
            let mut file = 0u8;
            for c in rank_str.chars() {
                if let Some(d) = c.to_digit(10) {
                    if !(1..=8).contains(&d) {
                        return Err(FenError::BadBoard);
                    }
                    file += d as u8;
                } else {
                    let piece = Piece::from_fen_char(c).ok_or(FenError::BadBoard)?;
                    if file >= 8 {
                        return Err(FenError::BadBoard);
                    }
                    pos.put(rank * 8 + file, piece);
                    file += 1;
                }
                if file > 8 {
                    return Err(FenError::BadBoard);
                }
            }
            if file != 8 {
                return Err(FenError::BadBoard);
            }
        }

        pos.side_to_move = match fields[1] {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return Err(FenError::BadSideToMove),
        };

        if fields[2] != "-" {
            for c in fields[2].chars() {
                match c {
                    'K' => pos.castling.white_kingside = true,
                    'Q' => pos.castling.white_queenside = true,
                    'k' => pos.castling.black_kingside = true,
                    'q' => pos.castling.black_queenside = true,
                    _ => return Err(FenError::BadCastling),
                }
            }
        }

        pos.en_passant = if fields[3] == "-" {
            None
        } else {
            Some(Square::parse(fields[3]).ok_or(FenError::BadEnPassant)?)
        };

        if let Some(h) = fields.get(4) {
            pos.halfmove_clock = h.parse().map_err(|_| FenError::BadCounter)?;
        }
        if let Some(f) = fields.get(5) {
            pos.fullmove_number = f.parse().map_err(|_| FenError::BadCounter)?;
        }

        if pos.king_square(Color::White).is_none() || pos.king_square(Color::Black).is_none() {
            return Err(FenError::MissingKing);
        }
        pos.hash = pos.compute_hash();
        Ok(pos)
    }

    pub fn to_fen(&self) -> String {
        let mut s = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.piece_at(Square::new(file, rank)) {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            s.push_str(&empty.to_string());
                            empty = 0;
                        }
                        s.push(p.to_fen_char());
                    }
                }
            }
            if empty > 0 {
                s.push_str(&empty.to_string());
            }
            if rank > 0 {
                s.push('/');
            }
        }
        s.push(' ');
        s.push(match self.side_to_move {
            Color::White => 'w',
            Color::Black => 'b',
        });
        s.push(' ');
        let c = &self.castling;
        let mut any = false;
        for (flag, ch) in [
            (c.white_kingside, 'K'),
            (c.white_queenside, 'Q'),
            (c.black_kingside, 'k'),
            (c.black_queenside, 'q'),
        ] {
            if flag {
                s.push(ch);
                any = true;
            }
        }
        if !any {
            s.push('-');
        }
        s.push(' ');
        match self.en_passant {
            Some(sq) => s.push_str(&sq.to_string()),
            None => s.push('-'),
        }
        s.push_str(&format!(
            " {} {}",
            self.halfmove_clock, self.fullmove_number
        ));
        s
    }

    // ----- low-level board updates ------------------------------------------

    #[inline]
    fn put(&mut self, sq: u8, p: Piece) {
        let (c, k) = (p.color.index(), p.kind.index());
        self.board[sq as usize] = Some(p);
        self.bb[c][k] |= bit(sq);
        self.occ[c] |= bit(sq);
        self.hash ^= ZOBRIST.pieces[c][k][sq as usize];
    }

    #[inline]
    fn remove(&mut self, sq: u8) -> Option<Piece> {
        let p = self.board[sq as usize].take()?;
        let (c, k) = (p.color.index(), p.kind.index());
        self.bb[c][k] &= !bit(sq);
        self.occ[c] &= !bit(sq);
        self.hash ^= ZOBRIST.pieces[c][k][sq as usize];
        Some(p)
    }

    /// Hash contribution of the en-passant square: only counted when a pawn
    /// of the side to move can actually capture there (as FIDE rules require
    /// for repetitions).
    #[inline]
    fn ep_hash(&self) -> u64 {
        match self.en_passant {
            Some(ep) => {
                let us = self.side_to_move;
                let capturers = PAWN_ATTACKS[us.opposite().index()][ep.index()]
                    & self.bb[us.index()][PieceKind::Pawn.index()];
                if capturers != 0 {
                    ZOBRIST.en_passant_file[ep.file() as usize]
                } else {
                    0
                }
            }
            None => 0,
        }
    }

    fn compute_hash(&self) -> u64 {
        let mut h = 0;
        for (sq, p) in self.pieces() {
            h ^= ZOBRIST.pieces[p.color.index()][p.kind.index()][sq.index()];
        }
        if self.side_to_move == Color::Black {
            h ^= ZOBRIST.black_to_move;
        }
        h ^= ZOBRIST.castling[self.castling.mask()];
        h ^ self.ep_hash()
    }

    // ----- accessors -------------------------------------------------------

    pub fn piece_at(&self, sq: Square) -> Option<Piece> {
        self.board[sq.index()]
    }

    pub fn set_piece(&mut self, sq: Square, piece: Option<Piece>) {
        self.remove(sq.0);
        if let Some(p) = piece {
            self.put(sq.0, p);
        }
        self.hash = self.compute_hash();
    }

    pub fn side_to_move(&self) -> Color {
        self.side_to_move
    }

    pub fn set_side_to_move(&mut self, c: Color) {
        self.side_to_move = c;
        self.hash = self.compute_hash();
    }

    pub fn castling(&self) -> CastlingRights {
        self.castling
    }

    pub fn en_passant(&self) -> Option<Square> {
        self.en_passant
    }

    pub fn halfmove_clock(&self) -> u32 {
        self.halfmove_clock
    }

    pub fn fullmove_number(&self) -> u32 {
        self.fullmove_number
    }

    /// Zobrist hash of the position (pieces, side, castling, usable en passant).
    #[inline]
    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// Bitboard of the pieces of one color and kind.
    #[inline]
    pub fn pieces_of(&self, color: Color, kind: PieceKind) -> Bitboard {
        self.bb[color.index()][kind.index()]
    }

    /// Bitboard of all pieces of one color.
    #[inline]
    pub fn occupancy(&self, color: Color) -> Bitboard {
        self.occ[color.index()]
    }

    #[inline]
    pub fn all_occupancy(&self) -> Bitboard {
        self.occ[0] | self.occ[1]
    }

    /// Does `color` have anything besides pawns and the king? (null-move guard)
    pub fn has_non_pawn_material(&self, color: Color) -> bool {
        let c = color.index();
        self.occ[c] & !self.bb[c][PieceKind::Pawn.index()] & !self.bb[c][PieceKind::King.index()]
            != 0
    }

    pub fn king_square(&self, color: Color) -> Option<Square> {
        let k = self.bb[color.index()][PieceKind::King.index()];
        if k == 0 {
            None
        } else {
            Some(Square(k.trailing_zeros() as u8))
        }
    }

    /// Iterates over all occupied squares.
    pub fn pieces(&self) -> impl Iterator<Item = (Square, Piece)> + '_ {
        Bits(self.all_occupancy()).map(move |s| (Square(s), self.board[s as usize].unwrap()))
    }

    /// Key used for repetition detection (board, side, castling, en passant).
    pub fn repetition_key(&self) -> u64 {
        self.hash
    }

    // ----- attacks ---------------------------------------------------------

    /// All pieces (both colors) attacking `sq`, given the occupancy `occ`.
    #[inline]
    pub fn attackers_to(&self, sq: u8, occ: Bitboard) -> Bitboard {
        let s = sq as usize;
        let [w, b] = &self.bb;
        let p = PieceKind::Pawn.index();
        let n = PieceKind::Knight.index();
        let bi = PieceKind::Bishop.index();
        let r = PieceKind::Rook.index();
        let q = PieceKind::Queen.index();
        let k = PieceKind::King.index();
        (PAWN_ATTACKS[1][s] & w[p])
            | (PAWN_ATTACKS[0][s] & b[p])
            | (KNIGHT_ATTACKS[s] & (w[n] | b[n]))
            | (KING_ATTACKS[s] & (w[k] | b[k]))
            | (bishop_attacks(sq, occ) & (w[bi] | b[bi] | w[q] | b[q]))
            | (rook_attacks(sq, occ) & (w[r] | b[r] | w[q] | b[q]))
    }

    /// Is `sq` attacked by any piece of color `by`?
    #[inline]
    pub fn attacked_by(&self, sq: u8, by: Color) -> bool {
        let s = sq as usize;
        let c = &self.bb[by.index()];
        let occ = self.all_occupancy();
        PAWN_ATTACKS[by.opposite().index()][s] & c[PieceKind::Pawn.index()] != 0
            || KNIGHT_ATTACKS[s] & c[PieceKind::Knight.index()] != 0
            || KING_ATTACKS[s] & c[PieceKind::King.index()] != 0
            || bishop_attacks(sq, occ)
                & (c[PieceKind::Bishop.index()] | c[PieceKind::Queen.index()])
                != 0
            || rook_attacks(sq, occ) & (c[PieceKind::Rook.index()] | c[PieceKind::Queen.index()])
                != 0
    }

    pub fn is_square_attacked(&self, sq: Square, by: Color) -> bool {
        self.attacked_by(sq.0, by)
    }

    /// Is the given side's king currently attacked?
    pub fn is_in_check(&self, color: Color) -> bool {
        match self.king_square(color) {
            Some(k) => self.attacked_by(k.0, color.opposite()),
            None => false,
        }
    }

    // ----- move generation -------------------------------------------------

    /// Generates pseudo-legal moves into `list`. With `captures_only`, only
    /// captures (including en passant) and queen promotions are generated.
    pub fn generate(&self, list: &mut MoveList, captures_only: bool) {
        let us = self.side_to_move;
        let u = us.index();
        let them_occ = self.occ[us.opposite().index()];
        let all = self.all_occupancy();
        let targets = if captures_only {
            them_occ
        } else {
            !self.occ[u]
        };

        // Pawns.
        let (dir, start_rank, promo_rank): (i8, u8, u8) = match us {
            Color::White => (8, 1, 7),
            Color::Black => (-8, 6, 0),
        };
        for from in Bits(self.bb[u][PieceKind::Pawn.index()]) {
            let to = (from as i8 + dir) as u8;
            let promo = to / 8 == promo_rank;
            if all & bit(to) == 0 {
                if promo {
                    push_promotions(list, from, to, captures_only);
                } else if !captures_only {
                    list.push(mv(from, to, MoveKind::Normal));
                    let two = (to as i8 + dir) as u8;
                    if from / 8 == start_rank && all & bit(two) == 0 {
                        list.push(mv(from, two, MoveKind::DoublePawnPush));
                    }
                }
            }
            for to in Bits(PAWN_ATTACKS[u][from as usize] & them_occ) {
                if promo {
                    push_promotions(list, from, to, false);
                } else {
                    list.push(mv(from, to, MoveKind::Normal));
                }
            }
            if let Some(ep) = self.en_passant {
                if PAWN_ATTACKS[u][from as usize] & bit(ep.0) != 0 {
                    list.push(mv(from, ep.0, MoveKind::EnPassant));
                }
            }
        }

        // Pieces.
        for from in Bits(self.bb[u][PieceKind::Knight.index()]) {
            for to in Bits(KNIGHT_ATTACKS[from as usize] & targets) {
                list.push(mv(from, to, MoveKind::Normal));
            }
        }
        let queens = self.bb[u][PieceKind::Queen.index()];
        for from in Bits(self.bb[u][PieceKind::Bishop.index()] | queens) {
            for to in Bits(bishop_attacks(from, all) & targets) {
                list.push(mv(from, to, MoveKind::Normal));
            }
        }
        for from in Bits(self.bb[u][PieceKind::Rook.index()] | queens) {
            for to in Bits(rook_attacks(from, all) & targets) {
                list.push(mv(from, to, MoveKind::Normal));
            }
        }
        let ksq = self.bb[u][PieceKind::King.index()];
        if ksq == 0 {
            return;
        }
        let from = ksq.trailing_zeros() as u8;
        for to in Bits(KING_ATTACKS[from as usize] & targets) {
            list.push(mv(from, to, MoveKind::Normal));
        }

        // Castling.
        if captures_only {
            return;
        }
        let back = if us == Color::White { 0u8 } else { 56 };
        let them = us.opposite();
        if from != back + 4 {
            return;
        }
        let rook = self.bb[u][PieceKind::Rook.index()];
        let can_k = self.castling.kingside(us)
            && rook & bit(back + 7) != 0
            && all & (bit(back + 5) | bit(back + 6)) == 0;
        let can_q = self.castling.queenside(us)
            && rook & bit(back) != 0
            && all & (bit(back + 1) | bit(back + 2) | bit(back + 3)) == 0;
        if (can_k || can_q) && !self.attacked_by(from, them) {
            if can_k && !self.attacked_by(back + 5, them) && !self.attacked_by(back + 6, them) {
                list.push(mv(from, back + 6, MoveKind::CastleKingside));
            }
            if can_q && !self.attacked_by(back + 3, them) && !self.attacked_by(back + 2, them) {
                list.push(mv(from, back + 2, MoveKind::CastleQueenside));
            }
        }
    }

    /// Generates moves that follow piece movement rules but may leave the
    /// king in check.
    pub fn pseudo_legal_moves(&self) -> Vec<Move> {
        let mut list = MoveList::new();
        self.generate(&mut list, false);
        list.as_slice().to_vec()
    }

    /// All fully legal moves for the side to move.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut list = MoveList::new();
        self.generate(&mut list, false);
        list.as_slice()
            .iter()
            .copied()
            .filter(|&m| self.try_make(m).is_some())
            .collect()
    }

    /// Is there at least one legal move?
    pub fn has_legal_move(&self) -> bool {
        let mut list = MoveList::new();
        self.generate(&mut list, false);
        list.as_slice().iter().any(|&m| self.try_make(m).is_some())
    }

    /// Legal moves starting from `from`.
    pub fn legal_moves_from(&self, from: Square) -> Vec<Move> {
        self.legal_moves()
            .into_iter()
            .filter(|m| m.from == from)
            .collect()
    }

    /// Finds the legal move matching from/to/promotion, if any.
    pub fn find_legal_move(
        &self,
        from: Square,
        to: Square,
        promotion: Option<PieceKind>,
    ) -> Option<Move> {
        self.legal_moves()
            .into_iter()
            .find(|m| m.from == from && m.to == to && m.promotion == promotion)
    }

    /// Parses a UCI move string (e.g. `e2e4`, `e7e8q`) into a legal move.
    pub fn parse_uci(&self, s: &str) -> Option<Move> {
        if s.len() < 4 || s.len() > 5 || !s.is_ascii() {
            return None;
        }
        let from = Square::parse(&s[0..2])?;
        let to = Square::parse(&s[2..4])?;
        let promo = match s.chars().nth(4) {
            Some(c) => Some(PieceKind::from_letter(c)?),
            None => None,
        };
        self.find_legal_move(from, to, promo)
    }

    // ----- making moves ----------------------------------------------------

    /// Returns the position after playing `m`. The move is assumed to be at
    /// least pseudo-legal; use [`Position::legal_moves`] to validate input.
    pub fn make_move(&self, m: Move) -> Position {
        let mut next = *self;
        let us = self.side_to_move;
        let (from, to) = (m.from.0, m.to.0);

        next.hash ^= self.ep_hash() ^ ZOBRIST.castling[self.castling.mask()];

        let moving = next
            .remove(from)
            .expect("make_move called with an empty origin square");
        let mut is_capture = next.remove(to).is_some();
        let placed = match m.promotion {
            Some(kind) => Piece::new(us, kind),
            None => moving,
        };
        next.put(to, placed);

        match m.kind {
            MoveKind::EnPassant => {
                let victim = m.from.rank() * 8 + m.to.file();
                next.remove(victim);
                is_capture = true;
            }
            MoveKind::CastleKingside => {
                let back = from - 4;
                let rook = next.remove(back + 7).expect("castling rook");
                next.put(back + 5, rook);
            }
            MoveKind::CastleQueenside => {
                let back = from - 4;
                let rook = next.remove(back).expect("castling rook");
                next.put(back + 3, rook);
            }
            MoveKind::Normal | MoveKind::DoublePawnPush => {}
        }

        next.en_passant = if m.kind == MoveKind::DoublePawnPush {
            Some(Square((from + to) / 2))
        } else {
            None
        };

        next.castling.touch(from);
        next.castling.touch(to);

        next.halfmove_clock = if moving.kind == PieceKind::Pawn || is_capture {
            0
        } else {
            self.halfmove_clock + 1
        };
        if us == Color::Black {
            next.fullmove_number += 1;
        }
        next.side_to_move = us.opposite();
        next.hash ^=
            ZOBRIST.black_to_move ^ ZOBRIST.castling[next.castling.mask()] ^ next.ep_hash();
        next
    }

    /// Plays a pseudo-legal move, returning `None` if it leaves the king in check.
    #[inline]
    pub fn try_make(&self, m: Move) -> Option<Position> {
        let next = self.make_move(m);
        if next.is_in_check(self.side_to_move) {
            None
        } else {
            Some(next)
        }
    }

    /// Passes the turn (used by null-move pruning).
    pub fn make_null(&self) -> Position {
        let mut next = *self;
        next.hash ^= self.ep_hash() ^ ZOBRIST.black_to_move;
        next.en_passant = None;
        next.side_to_move = self.side_to_move.opposite();
        next.halfmove_clock += 1;
        next
    }

    /// Would `m` capture something (including en passant)?
    pub fn is_capture(&self, m: Move) -> bool {
        m.kind == MoveKind::EnPassant || self.piece_at(m.to).is_some()
    }

    /// True when neither side can possibly deliver mate
    /// (K vs K, K+minor vs K, K+B vs K+B with same-colored bishops).
    pub fn is_insufficient_material(&self) -> bool {
        let heavy = |c: usize| {
            self.bb[c][PieceKind::Pawn.index()]
                | self.bb[c][PieceKind::Rook.index()]
                | self.bb[c][PieceKind::Queen.index()]
        };
        if heavy(0) | heavy(1) != 0 {
            return false;
        }
        let knights = self.bb[0][PieceKind::Knight.index()] | self.bb[1][PieceKind::Knight.index()];
        let bishops = self.bb[0][PieceKind::Bishop.index()] | self.bb[1][PieceKind::Bishop.index()];
        let minors = (knights | bishops).count_ones();
        if minors <= 1 {
            return true;
        }
        // Any number of bishops, all on the same square color.
        const DARK: Bitboard = 0xaa55_aa55_aa55_aa55;
        knights == 0 && (bishops & DARK == 0 || bishops & !DARK == 0)
    }

    /// Standard performance test: counts leaf nodes of the legal move tree.
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let mut list = MoveList::new();
        self.generate(&mut list, false);
        let mut n = 0;
        for &m in list.as_slice() {
            if let Some(next) = self.try_make(m) {
                n += if depth == 1 { 1 } else { next.perft(depth - 1) };
            }
        }
        n
    }
}

#[inline]
fn mv(from: u8, to: u8, kind: MoveKind) -> Move {
    Move {
        from: Square(from),
        to: Square(to),
        promotion: None,
        kind,
    }
}

#[inline]
fn push_promotions(list: &mut MoveList, from: u8, to: u8, queen_only: bool) {
    for kind in PieceKind::PROMOTIONS {
        list.push(Move {
            from: Square(from),
            to: Square(to),
            promotion: Some(kind),
            kind: MoveKind::Normal,
        });
        if queen_only {
            break;
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for rank in (0..8).rev() {
            for file in 0..8 {
                let c = self
                    .piece_at(Square::new(file, rank))
                    .map(|p| p.to_fen_char())
                    .unwrap_or('.');
                write!(f, "{c} ")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}
