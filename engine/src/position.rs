//! Board representation, FEN parsing, move generation and move execution.

use crate::types::*;
use std::fmt;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

const KNIGHT_OFFSETS: [(i8, i8); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];
const KING_OFFSETS: [(i8, i8); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
const ROOK_DIRS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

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
    fn touch(&mut self, sq: Square) {
        match sq.0 {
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

/// A complete chess position. It is small and `Copy`, so search uses copy-make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    board: [Option<Piece>; 64],
    side_to_move: Color,
    castling: CastlingRights,
    en_passant: Option<Square>,
    halfmove_clock: u32,
    fullmove_number: u32,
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
            side_to_move: Color::White,
            castling: CastlingRights::default(),
            en_passant: None,
            halfmove_clock: 0,
            fullmove_number: 1,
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
                    pos.board[Square::new(file, rank).index()] = Some(piece);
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

    // ----- accessors -------------------------------------------------------

    pub fn piece_at(&self, sq: Square) -> Option<Piece> {
        self.board[sq.index()]
    }

    pub fn set_piece(&mut self, sq: Square, piece: Option<Piece>) {
        self.board[sq.index()] = piece;
    }

    pub fn side_to_move(&self) -> Color {
        self.side_to_move
    }

    pub fn set_side_to_move(&mut self, c: Color) {
        self.side_to_move = c;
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

    pub fn king_square(&self, color: Color) -> Option<Square> {
        (0..64u8)
            .map(Square)
            .find(|&sq| self.board[sq.index()] == Some(Piece::new(color, PieceKind::King)))
    }

    /// Iterates over all occupied squares.
    pub fn pieces(&self) -> impl Iterator<Item = (Square, Piece)> + '_ {
        (0..64u8)
            .map(Square)
            .filter_map(move |sq| self.board[sq.index()].map(|p| (sq, p)))
    }

    /// Key used for repetition detection (board, side, castling, en passant).
    pub fn repetition_key(&self) -> ([Option<Piece>; 64], Color, CastlingRights, Option<Square>) {
        // Only keep the en-passant square if a capture is actually possible,
        // as the FIDE rules require for repetition.
        let ep = self.en_passant.filter(|_| {
            self.pseudo_legal_moves()
                .iter()
                .any(|m| m.kind == MoveKind::EnPassant)
        });
        (self.board, self.side_to_move, self.castling, ep)
    }

    // ----- attacks ---------------------------------------------------------

    /// Is `sq` attacked by any piece of color `by`?
    pub fn is_square_attacked(&self, sq: Square, by: Color) -> bool {
        // Pawns: a pawn of color `by` attacks sq if it sits diagonally "behind" it.
        let pawn_dir: i8 = if by == Color::White { -1 } else { 1 };
        for df in [-1, 1] {
            if sq
                .offset(df, pawn_dir)
                .is_some_and(|s| self.piece_at(s) == Some(Piece::new(by, PieceKind::Pawn)))
            {
                return true;
            }
        }
        for (df, dr) in KNIGHT_OFFSETS {
            if sq
                .offset(df, dr)
                .is_some_and(|s| self.piece_at(s) == Some(Piece::new(by, PieceKind::Knight)))
            {
                return true;
            }
        }
        for (df, dr) in KING_OFFSETS {
            if sq
                .offset(df, dr)
                .is_some_and(|s| self.piece_at(s) == Some(Piece::new(by, PieceKind::King)))
            {
                return true;
            }
        }
        for (dirs, kind) in [
            (ROOK_DIRS, PieceKind::Rook),
            (BISHOP_DIRS, PieceKind::Bishop),
        ] {
            for (df, dr) in dirs {
                let mut cur = sq;
                while let Some(s) = cur.offset(df, dr) {
                    if let Some(p) = self.piece_at(s) {
                        if p.color == by && (p.kind == kind || p.kind == PieceKind::Queen) {
                            return true;
                        }
                        break;
                    }
                    cur = s;
                }
            }
        }
        false
    }

    /// Is the given side's king currently attacked?
    pub fn is_in_check(&self, color: Color) -> bool {
        match self.king_square(color) {
            Some(k) => self.is_square_attacked(k, color.opposite()),
            None => false,
        }
    }

    // ----- move generation -------------------------------------------------

    /// Generates moves that follow piece movement rules but may leave the
    /// king in check.
    pub fn pseudo_legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(64);
        let us = self.side_to_move;
        for (from, piece) in self.pieces() {
            if piece.color != us {
                continue;
            }
            match piece.kind {
                PieceKind::Pawn => self.gen_pawn(from, &mut moves),
                PieceKind::Knight => self.gen_steps(from, &KNIGHT_OFFSETS, &mut moves),
                PieceKind::King => {
                    self.gen_steps(from, &KING_OFFSETS, &mut moves);
                    self.gen_castling(from, &mut moves);
                }
                PieceKind::Bishop => self.gen_slides(from, &BISHOP_DIRS, &mut moves),
                PieceKind::Rook => self.gen_slides(from, &ROOK_DIRS, &mut moves),
                PieceKind::Queen => {
                    self.gen_slides(from, &BISHOP_DIRS, &mut moves);
                    self.gen_slides(from, &ROOK_DIRS, &mut moves);
                }
            }
        }
        moves
    }

    /// All fully legal moves for the side to move.
    pub fn legal_moves(&self) -> Vec<Move> {
        let us = self.side_to_move;
        self.pseudo_legal_moves()
            .into_iter()
            .filter(|m| !self.make_move(*m).is_in_check(us))
            .collect()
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

    fn push_target(&self, from: Square, to: Square, moves: &mut Vec<Move>) {
        match self.piece_at(to) {
            None => moves.push(Move::new(from, to)),
            Some(p) if p.color != self.side_to_move => moves.push(Move::new(from, to)),
            _ => {}
        }
    }

    fn gen_steps(&self, from: Square, offsets: &[(i8, i8)], moves: &mut Vec<Move>) {
        for &(df, dr) in offsets {
            if let Some(to) = from.offset(df, dr) {
                self.push_target(from, to, moves);
            }
        }
    }

    fn gen_slides(&self, from: Square, dirs: &[(i8, i8)], moves: &mut Vec<Move>) {
        for &(df, dr) in dirs {
            let mut cur = from;
            while let Some(to) = cur.offset(df, dr) {
                match self.piece_at(to) {
                    None => moves.push(Move::new(from, to)),
                    Some(p) => {
                        if p.color != self.side_to_move {
                            moves.push(Move::new(from, to));
                        }
                        break;
                    }
                }
                cur = to;
            }
        }
    }

    fn push_pawn_move(from: Square, to: Square, kind: MoveKind, moves: &mut Vec<Move>) {
        if to.rank() == 0 || to.rank() == 7 {
            for promo in PieceKind::PROMOTIONS {
                moves.push(Move {
                    from,
                    to,
                    promotion: Some(promo),
                    kind,
                });
            }
        } else {
            moves.push(Move {
                from,
                to,
                promotion: None,
                kind,
            });
        }
    }

    fn gen_pawn(&self, from: Square, moves: &mut Vec<Move>) {
        let us = self.side_to_move;
        let (dir, start_rank) = match us {
            Color::White => (1i8, 1u8),
            Color::Black => (-1i8, 6u8),
        };
        // Pushes.
        let one = from
            .offset(0, dir)
            .filter(|&sq| self.piece_at(sq).is_none());
        if let Some(one) = one {
            Self::push_pawn_move(from, one, MoveKind::Normal, moves);
            let two = one.offset(0, dir).filter(|&sq| self.piece_at(sq).is_none());
            if let (true, Some(two)) = (from.rank() == start_rank, two) {
                moves.push(Move {
                    from,
                    to: two,
                    promotion: None,
                    kind: MoveKind::DoublePawnPush,
                });
            }
        }
        // Captures.
        for df in [-1, 1] {
            if let Some(to) = from.offset(df, dir) {
                match self.piece_at(to) {
                    Some(p) if p.color != us => {
                        Self::push_pawn_move(from, to, MoveKind::Normal, moves)
                    }
                    None if Some(to) == self.en_passant => moves.push(Move {
                        from,
                        to,
                        promotion: None,
                        kind: MoveKind::EnPassant,
                    }),
                    _ => {}
                }
            }
        }
    }

    fn gen_castling(&self, from: Square, moves: &mut Vec<Move>) {
        let us = self.side_to_move;
        let them = us.opposite();
        let back = if us == Color::White { 0 } else { 7 };
        if from != Square::new(4, back) || self.is_square_attacked(from, them) {
            return;
        }
        let empty = |f: u8| self.piece_at(Square::new(f, back)).is_none();
        let safe = |f: u8| !self.is_square_attacked(Square::new(f, back), them);
        let rook = Some(Piece::new(us, PieceKind::Rook));

        if self.castling.kingside(us)
            && self.piece_at(Square::new(7, back)) == rook
            && empty(5)
            && empty(6)
            && safe(5)
            && safe(6)
        {
            moves.push(Move {
                from,
                to: Square::new(6, back),
                promotion: None,
                kind: MoveKind::CastleKingside,
            });
        }
        if self.castling.queenside(us)
            && self.piece_at(Square::new(0, back)) == rook
            && empty(1)
            && empty(2)
            && empty(3)
            && safe(2)
            && safe(3)
        {
            moves.push(Move {
                from,
                to: Square::new(2, back),
                promotion: None,
                kind: MoveKind::CastleQueenside,
            });
        }
    }

    // ----- making moves ----------------------------------------------------

    /// Returns the position after playing `m`. The move is assumed to be at
    /// least pseudo-legal; use [`Position::legal_moves`] to validate input.
    pub fn make_move(&self, m: Move) -> Position {
        let mut next = *self;
        let us = self.side_to_move;
        let moving = self
            .piece_at(m.from)
            .expect("make_move called with an empty origin square");
        let captured = self.piece_at(m.to);

        next.board[m.from.index()] = None;
        let placed = match m.promotion {
            Some(kind) => Piece::new(us, kind),
            None => moving,
        };
        next.board[m.to.index()] = Some(placed);

        let mut is_capture = captured.is_some();
        match m.kind {
            MoveKind::EnPassant => {
                let victim = Square::new(m.to.file(), m.from.rank());
                next.board[victim.index()] = None;
                is_capture = true;
            }
            MoveKind::CastleKingside => {
                let back = m.from.rank();
                next.board[Square::new(7, back).index()] = None;
                next.board[Square::new(5, back).index()] = Some(Piece::new(us, PieceKind::Rook));
            }
            MoveKind::CastleQueenside => {
                let back = m.from.rank();
                next.board[Square::new(0, back).index()] = None;
                next.board[Square::new(3, back).index()] = Some(Piece::new(us, PieceKind::Rook));
            }
            MoveKind::Normal | MoveKind::DoublePawnPush => {}
        }

        next.en_passant = if m.kind == MoveKind::DoublePawnPush {
            Some(Square::new(
                m.from.file(),
                (m.from.rank() + m.to.rank()) / 2,
            ))
        } else {
            None
        };

        next.castling.touch(m.from);
        next.castling.touch(m.to);

        next.halfmove_clock = if moving.kind == PieceKind::Pawn || is_capture {
            0
        } else {
            self.halfmove_clock + 1
        };
        if us == Color::Black {
            next.fullmove_number += 1;
        }
        next.side_to_move = us.opposite();
        next
    }

    /// Would `m` capture something (including en passant)?
    pub fn is_capture(&self, m: Move) -> bool {
        m.kind == MoveKind::EnPassant || self.piece_at(m.to).is_some()
    }

    /// True when neither side can possibly deliver mate
    /// (K vs K, K+minor vs K, K+B vs K+B with same-colored bishops).
    pub fn is_insufficient_material(&self) -> bool {
        let mut minors: Vec<(Color, PieceKind, Square)> = Vec::new();
        for (sq, p) in self.pieces() {
            match p.kind {
                PieceKind::King => {}
                PieceKind::Knight | PieceKind::Bishop => minors.push((p.color, p.kind, sq)),
                _ => return false,
            }
        }
        match minors.len() {
            0 | 1 => true,
            _ => {
                // Any number of bishops all on the same square color.
                let all_bishops = minors.iter().all(|(_, k, _)| *k == PieceKind::Bishop);
                if !all_bishops {
                    return false;
                }
                let shade = |sq: &Square| (sq.file() + sq.rank()) % 2;
                let first = shade(&minors[0].2);
                minors.iter().all(|(_, _, sq)| shade(sq) == first)
            }
        }
    }

    /// Standard performance test: counts leaf nodes of the legal move tree.
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let moves = self.legal_moves();
        if depth == 1 {
            return moves.len() as u64;
        }
        moves
            .iter()
            .map(|m| self.make_move(*m).perft(depth - 1))
            .sum()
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
