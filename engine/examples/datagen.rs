//! Training data for the NNUE: MyChess plays itself at a fixed node count and
//! writes the quiet positions it meets, with the search score and the final
//! result of the game.
//!
//! ```text
//! cargo run -p chess-engine --release --example datagen -- \
//!     --out data.bin --positions 20000000 --threads 4 --nodes 6000
//! ```
//!
//! Each record is 32 bytes (see `nnue::Record`). Several runs can simply be
//! concatenated. The app's training mode does the same thing.

use chess_engine::training::{self_play_game, Rng};
use chess_engine::*;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = arg(&args, "--out").unwrap_or_else(|| "data.bin".into());
    let target: u64 = arg(&args, "--positions").map_or(1_000_000, |v| v.parse().unwrap());
    let threads: usize = arg(&args, "--threads").map_or(4, |v| v.parse().unwrap());
    let nodes: u64 = arg(&args, "--nodes").map_or(6000, |v| v.parse().unwrap());
    let seed: u64 = arg(&args, "--seed").map_or(0x5eed, |v| v.parse().unwrap());

    let file = Arc::new(Mutex::new(std::io::BufWriter::new(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&out)
            .expect("output file"),
    )));
    let written = Arc::new(AtomicU64::new(0));
    let games = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let mut handles = Vec::new();
    for t in 0..threads {
        let (file, written, games) = (file.clone(), written.clone(), games.clone());
        handles.push(std::thread::spawn(move || {
            let mut rng = Rng::new(seed ^ (t as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let stop = std::sync::atomic::AtomicBool::new(false);
            let mut searcher = Searcher::new(16);
            while written.load(Ordering::Relaxed) < target {
                let recs = self_play_game(&mut searcher, &mut rng, nodes, &stop);
                let n = recs.len() as u64;
                {
                    let mut f = file.lock().unwrap();
                    for r in &recs {
                        f.write_all(&r.to_bytes()).unwrap();
                    }
                }
                let total = written.fetch_add(n, Ordering::Relaxed) + n;
                let g = games.fetch_add(1, Ordering::Relaxed) + 1;
                if g % 200 == 0 {
                    let el = start.elapsed().as_secs_f64();
                    eprintln!(
                        "{g} parties, {total} positions, {:.0} pos/s",
                        total as f64 / el
                    );
                }
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    file.lock().unwrap().flush().unwrap();
    eprintln!(
        "fini : {} positions en {:.0} s",
        written.load(Ordering::Relaxed),
        start.elapsed().as_secs_f64()
    );
}
