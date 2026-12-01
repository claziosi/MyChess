use chess_engine::*;

fn pos(fen: &str) -> Position {
    Position::from_fen(fen).expect("valid FEN")
}

#[test]
fn finds_mate_in_one() {
    // Back-rank mate: Ra1-a8#.
    let p = pos("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1");
    for d in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
        assert_eq!(best_move(&p, d).unwrap().to_uci(), "a1a8", "{d:?}");
    }
}

#[test]
fn captures_hanging_queen() {
    let p = pos("4k3/8/8/3q4/8/8/8/3RK3 w - - 0 1");
    assert_eq!(best_move(&p, Difficulty::Easy).unwrap().to_uci(), "d1d5");
}

#[test]
fn avoids_losing_the_queen() {
    // Qxb7?? loses the queen to Rxb7 — a 3-ply search must see it.
    let p = pos("1r2k3/1p6/8/8/8/8/8/1Q2K3 w - - 0 1");
    let m = best_move(&p, Difficulty::Medium).unwrap();
    assert_ne!(m.to_uci(), "b1b7");
}

#[test]
fn finds_mate_in_two() {
    // Doubled rooks: 1. Re8+ Rxe8 2. Rxe8#
    let p = pos("2r3k1/5ppp/8/8/8/8/4RPPP/4R1K1 w - - 0 1");
    let r = search(&p, 3);
    assert_eq!(r.best_move.unwrap().to_uci(), "e2e8");
    assert!(
        r.score > 900_000,
        "should report a mate score, got {}",
        r.score
    );
}

#[test]
fn ai_move_is_always_legal_and_none_when_game_over() {
    let mut g = Game::new();
    for _ in 0..20 {
        if g.status().is_over() {
            break;
        }
        let m = best_move(g.position(), Difficulty::Easy).unwrap();
        g.play(m).unwrap();
    }
    // Checkmated position: no move to return.
    let mated = pos("rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3");
    assert!(best_move(&mated, Difficulty::Hard).is_none());
}

#[test]
fn evaluation_is_symmetric() {
    assert_eq!(evaluate(&Position::start()), 0);
    let white_up = pos("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
    let black_to_move = pos("4k3/8/8/8/8/8/8/3QK3 b - - 0 1");
    assert!(evaluate(&white_up) > 800);
    assert_eq!(evaluate(&white_up), -evaluate(&black_to_move));
}
