//! Quick speed check: perft and a fixed-time search on a few positions.
//! `THREADS=4 cargo run -p chess-engine --release --example bench`
use chess_engine::*;
use std::time::{Duration, Instant};

fn main() {
    // THREADS=4 to measure the multi-threaded search.
    let threads: usize = std::env::var("THREADS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(1);
    println!("{threads} thread(s)");
    let t = Instant::now();
    let n = Position::start().perft(5);
    let el = t.elapsed();
    println!(
        "perft(5) = {n} en {el:?} ({:.1} M coups/s)",
        n as f64 / el.as_secs_f64() / 1e6
    );
    for fen in [
        START_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP1B1PPP/R2QKB1R w KQ - 0 8",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    ] {
        let p = Position::from_fen(fen).unwrap();
        let mut s = Searcher::new(64);
        s.set_threads(threads);
        let r = s.search(&p, &[], Limits::movetime(Duration::from_secs(5)), |i| {
            println!(
                "  prof {:2}/{:2} score {:6} nœuds {:9} {:6} kn/s  {}",
                i.depth,
                i.seldepth,
                i.score,
                i.nodes,
                i.nps() / 1000,
                i.pv.iter()
                    .map(|m| m.to_uci())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        });
        println!("{fen}\n  => {:?}", r.best_move.map(|m| m.to_uci()));
    }
}
