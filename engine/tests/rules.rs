use chess_engine::*;

fn pos(fen: &str) -> Position {
    Position::from_fen(fen).expect("valid FEN")
}

fn sq(s: &str) -> Square {
    Square::parse(s).unwrap()
}

// ----- perft: the reference test for move generators ------------------------
// Expected values from https://www.chessprogramming.org/Perft_Results

#[test]
fn perft_start_position() {
    let p = Position::start();
    assert_eq!(p.perft(1), 20);
    assert_eq!(p.perft(2), 400);
    assert_eq!(p.perft(3), 8_902);
    assert_eq!(p.perft(4), 197_281);
}

#[test]
fn perft_kiwipete() {
    // Castling, en passant, promotions and pins all at once.
    let p = pos("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1");
    assert_eq!(p.perft(1), 48);
    assert_eq!(p.perft(2), 2_039);
    assert_eq!(p.perft(3), 97_862);
}

#[test]
fn perft_position_3_en_passant_and_pins() {
    let p = pos("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1");
    assert_eq!(p.perft(1), 14);
    assert_eq!(p.perft(2), 191);
    assert_eq!(p.perft(3), 2_812);
    assert_eq!(p.perft(4), 43_238);
}

#[test]
fn perft_position_4_promotions() {
    let p = pos("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1");
    assert_eq!(p.perft(1), 6);
    assert_eq!(p.perft(2), 264);
    assert_eq!(p.perft(3), 9_467);
}

#[test]
fn perft_position_5() {
    let p = pos("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8");
    assert_eq!(p.perft(1), 44);
    assert_eq!(p.perft(2), 1_486);
    assert_eq!(p.perft(3), 62_379);
}

// ----- FEN -------------------------------------------------------------------

#[test]
fn fen_round_trip() {
    for fen in [
        START_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/8/8/3pP3/8/8/8/k6K w - d6 0 3",
        "4k3/8/8/8/8/8/8/4K3 b - - 12 40",
    ] {
        assert_eq!(pos(fen).to_fen(), fen);
    }
}

#[test]
fn fen_rejects_garbage() {
    assert!(Position::from_fen("").is_err());
    assert!(Position::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP w KQkq - 0 1").is_err());
    assert!(
        Position::from_fen("rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").is_err()
    );
    assert!(Position::from_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_err()); // no kings
    assert!(Position::from_fen("4k3/8/8/8/8/8/8/4K3 x - - 0 1").is_err());
}

// ----- special moves ---------------------------------------------------------

#[test]
fn castling_both_sides() {
    let mut g = Game::from_position(pos("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1"));
    g.play_uci("e1g1").unwrap();
    assert_eq!(
        g.position().piece_at(sq("g1")).unwrap().kind,
        PieceKind::King
    );
    assert_eq!(
        g.position().piece_at(sq("f1")).unwrap().kind,
        PieceKind::Rook
    );
    assert!(g.position().piece_at(sq("h1")).is_none());
    g.play_uci("e8c8").unwrap();
    assert_eq!(
        g.position().piece_at(sq("c8")).unwrap().kind,
        PieceKind::King
    );
    assert_eq!(
        g.position().piece_at(sq("d8")).unwrap().kind,
        PieceKind::Rook
    );
    assert!(g.position().piece_at(sq("a8")).is_none());
    assert_eq!(g.san_history(), &["O-O", "O-O-O"]);
    let c = g.position().castling();
    assert!(!c.white_kingside && !c.white_queenside && !c.black_kingside && !c.black_queenside);
}

#[test]
fn cannot_castle_through_or_out_of_check() {
    // Black rook on f8 attacks f1: kingside castling is illegal.
    let p = pos("4kr2/8/8/8/8/8/8/R3K2R w KQ - 0 1");
    assert!(p.parse_uci("e1g1").is_none());
    assert!(p.parse_uci("e1c1").is_some());
    // King in check: no castling at all.
    let p = pos("4r1k1/8/8/8/8/8/8/R3K2R w KQ - 0 1");
    assert!(p.parse_uci("e1g1").is_none());
    assert!(p.parse_uci("e1c1").is_none());
    // Piece in the way.
    let p = pos("4k3/8/8/8/8/8/8/RN2K2R w KQ - 0 1");
    assert!(p.parse_uci("e1c1").is_none());
    // b1 attacked does not prevent queenside castling.
    let p = pos("1r2k3/8/8/8/8/8/8/R3K3 w Q - 0 1");
    assert!(p.parse_uci("e1c1").is_some());
}

#[test]
fn moving_rook_or_king_loses_castling_rights() {
    let mut g = Game::from_position(pos("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1"));
    g.play_uci("h1h2").unwrap();
    assert!(!g.position().castling().white_kingside);
    assert!(g.position().castling().white_queenside);
    g.play_uci("e8e7").unwrap();
    assert!(!g.position().castling().black_kingside);
    assert!(!g.position().castling().black_queenside);
}

#[test]
fn capturing_a_rook_removes_castling_right() {
    let mut g = Game::from_position(pos("r3k2r/8/8/8/8/8/8/R3K2B w KQkq - 0 1"));
    // Bishop h1 takes rook a8.
    g.play_uci("h1a8").unwrap();
    assert!(!g.position().castling().black_queenside);
    assert!(g.position().castling().black_kingside);
}

#[test]
fn en_passant_capture() {
    let mut g = Game::new();
    for m in ["e2e4", "a7a6", "e4e5", "d7d5"] {
        g.play_uci(m).unwrap();
    }
    assert_eq!(g.position().en_passant(), Some(sq("d6")));
    g.play_uci("e5d6").unwrap();
    assert!(g.position().piece_at(sq("d5")).is_none());
    assert_eq!(
        g.position().piece_at(sq("d6")),
        Some(Piece::new(Color::White, PieceKind::Pawn))
    );
    assert_eq!(g.san_history().last().unwrap(), "exd6");
}

#[test]
fn en_passant_expires_after_one_move() {
    let mut g = Game::new();
    for m in ["e2e4", "a7a6", "e4e5", "d7d5", "h2h3", "h7h6"] {
        g.play_uci(m).unwrap();
    }
    assert!(g.play_uci("e5d6").is_err());
}

#[test]
fn en_passant_illegal_when_it_exposes_king() {
    // Taking en passant would remove both pawns from rank 5 and expose the king.
    let p = pos("8/8/8/K2pP2r/8/8/8/7k w - d6 0 1");
    assert!(p.parse_uci("e5d6").is_none());
}

#[test]
fn promotion_to_each_piece() {
    let p = pos("7k/P7/8/8/8/8/8/K7 w - - 0 1");
    let promos: Vec<_> = p
        .legal_moves()
        .into_iter()
        .filter(|m| m.from == sq("a7"))
        .filter_map(|m| m.promotion)
        .collect();
    assert_eq!(promos.len(), 4);
    for kind in PieceKind::PROMOTIONS {
        let next = p.make_move(p.find_legal_move(sq("a7"), sq("a8"), Some(kind)).unwrap());
        assert_eq!(
            next.piece_at(sq("a8")),
            Some(Piece::new(Color::White, kind))
        );
    }
    // A pawn cannot reach the last rank without promoting.
    assert!(p.find_legal_move(sq("a7"), sq("a8"), None).is_none());
}

#[test]
fn promotion_san_with_check() {
    let mut g = Game::from_position(pos("7k/P7/8/8/8/8/8/K7 w - - 0 1"));
    g.play_uci("a7a8q").unwrap();
    assert_eq!(g.san_history(), &["a8=Q+"]);
}

#[test]
fn pinned_piece_cannot_move() {
    // Knight on e2 is pinned by the rook on e8.
    let p = pos("4r2k/8/8/8/8/8/4N3/4K3 w - - 0 1");
    assert!(p.legal_moves_from(sq("e2")).is_empty());
}

#[test]
fn king_cannot_walk_into_check() {
    let p = pos("7k/8/8/8/8/8/r7/4K3 w - - 0 1");
    for m in p.legal_moves() {
        assert_ne!(m.to.rank(), 1, "king moved onto the attacked 2nd rank: {m}");
    }
}

// ----- game status -----------------------------------------------------------

#[test]
fn fools_mate_is_checkmate() {
    let mut g = Game::new();
    for m in ["f2f3", "e7e5", "g2g4", "d8h4"] {
        g.play_uci(m).unwrap();
    }
    assert_eq!(
        g.status(),
        GameStatus::Checkmate {
            winner: Color::Black
        }
    );
    assert_eq!(g.san_history().last().unwrap(), "Qh4#");
    assert!(g.legal_moves().is_empty());
    assert_eq!(g.play_uci("a2a3"), Err(MoveError::GameOver));
}

#[test]
fn stalemate_detected() {
    let g = Game::from_position(pos("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1"));
    assert_eq!(g.status(), GameStatus::Draw(DrawReason::Stalemate));
}

#[test]
fn insufficient_material() {
    for fen in [
        "4k3/8/8/8/8/8/8/4K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/4KN2 w - - 0 1",
        "4k3/8/8/8/8/8/8/4KB2 w - - 0 1",
        "4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1", // bishops on same color (f8, c1 are dark)
    ] {
        assert_eq!(
            Game::from_position(pos(fen)).status(),
            GameStatus::Draw(DrawReason::InsufficientMaterial),
            "{fen}"
        );
    }
    for fen in [
        "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/3NKN2 w - - 0 1",
        "4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1", // bishop pair
    ] {
        assert_eq!(
            Game::from_position(pos(fen)).status(),
            GameStatus::Ongoing,
            "{fen}"
        );
    }
}

#[test]
fn fifty_move_rule() {
    let g = Game::from_position(pos("4k3/8/8/8/8/8/8/R3K3 w - - 100 80"));
    assert_eq!(g.status(), GameStatus::Draw(DrawReason::FiftyMoveRule));
    let g = Game::from_position(pos("4k3/8/8/8/8/8/8/R3K3 w - - 99 80"));
    assert_eq!(g.status(), GameStatus::Ongoing);
}

#[test]
fn threefold_repetition() {
    let mut g = Game::new();
    for _ in 0..2 {
        for m in ["g1f3", "g8f6", "f3g1", "f6g8"] {
            assert_eq!(g.status(), GameStatus::Ongoing);
            g.play_uci(m).unwrap();
        }
    }
    assert_eq!(g.repetition_count(), 3);
    assert_eq!(
        g.status(),
        GameStatus::Draw(DrawReason::ThreefoldRepetition)
    );
}

#[test]
fn undo_restores_previous_position() {
    let mut g = Game::new();
    let start = *g.position();
    g.play_uci("e2e4").unwrap();
    g.play_uci("e7e5").unwrap();
    assert!(g.undo());
    assert!(g.undo());
    assert_eq!(*g.position(), start);
    assert!(!g.undo());
}

#[test]
fn illegal_moves_are_rejected() {
    let mut g = Game::new();
    assert_eq!(g.play_uci("e2e5"), Err(MoveError::Illegal));
    assert_eq!(g.play_uci("e7e5"), Err(MoveError::Illegal)); // wrong side
    assert_eq!(g.play_uci("zz"), Err(MoveError::Illegal));
    assert!(g.moves().is_empty());
}

#[test]
fn san_disambiguation() {
    // Two knights can reach d2.
    let mut g = Game::from_position(pos("4k3/8/8/8/8/8/8/1N2KN2 w - - 0 1"));
    g.play_uci("b1d2").unwrap();
    assert_eq!(g.san_history(), &["Nbd2"]);
    // Two rooks on the same file.
    let mut g = Game::from_position(pos("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1"));
    g.play_uci("a1a3").unwrap();
    assert_eq!(g.san_history(), &["R1a3"]);
}

#[test]
fn pgn_export_and_history() {
    let mut g = Game::new();
    for m in ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5"] {
        g.play_uci(m).unwrap();
    }
    assert_eq!(g.ply_count(), 5);
    assert_eq!(*g.position_at(0), Position::start());
    assert!(g
        .position_at(2)
        .piece_at(Square::parse("e5").unwrap())
        .is_some());
    let pgn = g.to_pgn(&[("White", "Moi".to_string())], "*");
    assert!(pgn.contains("[White \"Moi\"]"));
    assert!(pgn.contains("1. e4 e5 2. Nf3 Nc6 3. Bb5 *"), "{pgn}");
}
