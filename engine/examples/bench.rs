use chess_engine::*;
use std::time::Instant;
fn main() {
    for fen in [
        START_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    ] {
        let p = Position::from_fen(fen).unwrap();
        for d in 1..=4 {
            let t = Instant::now();
            let r = search(&p, d);
            println!(
                "d{d} {:?} {} nodes {:?}",
                r.best_move.map(|m| m.to_uci()),
                r.nodes,
                t.elapsed()
            );
        }
    }
}
