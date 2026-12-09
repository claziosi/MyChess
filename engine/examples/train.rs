//! Trains the NNUE on records written by the `datagen` example (the app's
//! training mode does the same thing with its own files).
//!
//! ```text
//! cargo run -p chess-engine --release --example train -- \
//!     --data data.bin --out mychess.nnue --epochs 20 --threads 4 \
//!     [--checkpoint ckpt.bin]
//! ```
//!
//! With `--checkpoint`, training resumes from that file and updates it.

use chess_engine::training::{read_records, Rng, Trainer};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = arg(&args, "--data").unwrap_or_else(|| "data.bin".into());
    let out = arg(&args, "--out").unwrap_or_else(|| "mychess.nnue".into());
    let ckpt = arg(&args, "--checkpoint");
    let epochs: usize = arg(&args, "--epochs").map_or(20, |v| v.parse().unwrap());
    let threads: usize = arg(&args, "--threads").map_or(4, |v| v.parse().unwrap());
    let lr0: f32 = arg(&args, "--lr").map_or(0.001, |v| v.parse().unwrap());
    let limit: usize = arg(&args, "--limit").map_or(usize::MAX, |v| v.parse().unwrap());

    let mut records = read_records(Path::new(&data), limit).expect("data file");
    let mut rng = Rng::new(0x1234_5678);
    for i in (1..records.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        records.swap(i, j);
    }
    let n_val = (records.len() / 100).clamp(1, 200_000);
    let val = records.split_off(records.len() - n_val);
    eprintln!(
        "{} positions, {} pour la validation",
        records.len(),
        val.len()
    );

    let mut t = ckpt
        .as_ref()
        .and_then(|c| Trainer::load_checkpoint(Path::new(c)).ok())
        .unwrap_or_else(|| Trainer::new(42));
    let stop = AtomicBool::new(false);
    for e in 0..epochs {
        let start = Instant::now();
        let lr =
            lr0 * (0.1 + 0.45 * (1.0 + (std::f32::consts::PI * e as f32 / epochs as f32).cos()));
        let loss = t
            .epoch(&mut records, lr, threads, &mut rng, &stop, |_| {})
            .unwrap();
        eprintln!(
            "époque {:2}  lr {lr:.5}  perte {loss:.6}  validation {:.6}  ({:.0} s)",
            e + 1,
            t.validate(&val),
            start.elapsed().as_secs_f64()
        );
        std::fs::write(&out, t.export()).expect("write network");
    }
    t.generation += 1;
    if let Some(c) = ckpt {
        t.save_checkpoint(Path::new(&c)).expect("checkpoint");
    }
}
