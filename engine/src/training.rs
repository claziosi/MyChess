//! Training the NNUE: self-play data generation and the optimizer.
//!
//! Used by the app's training mode and by the `datagen` / `train` examples.
//! Training can stop and resume at any time: the weights and the optimizer
//! state are kept in a checkpoint file.

use crate::game::{Game, GameStatus};
use crate::nnue::{feature, Network, Record, HIDDEN, INPUTS, QA, QB, SCALE};
use crate::search::{Limits, Searcher};
use crate::types::Color;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Small fast random generator (xorshift64*).
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

// ----- self-play -------------------------------------------------------------------

/// Plays one game of the engine against itself at `nodes` nodes per move,
/// from a random opening. Returns its quiet positions, with the search score
/// and the game's result. Returns nothing if `stop` is raised meanwhile.
pub fn self_play_game(
    searcher: &mut Searcher,
    rng: &mut Rng,
    nodes: u64,
    stop: &AtomicBool,
) -> Vec<Record> {
    searcher.clear();
    let mut game = Game::new();
    // A random opening (8 or 9 plies) for variety.
    let plies = 8 + (rng.next_u64() % 2) as usize;
    for _ in 0..plies {
        let moves = game.position().legal_moves();
        if moves.is_empty() {
            return Vec::new();
        }
        let m = moves[(rng.next_u64() % moves.len() as u64) as usize];
        game.play(m).unwrap();
    }
    let mut recs: Vec<Record> = Vec::new();
    let (mut win_streak, mut draw_streak) = (0, 0);
    let result: u8 = loop {
        if stop.load(Ordering::Relaxed) {
            return Vec::new();
        }
        match game.status() {
            GameStatus::Checkmate { winner } => break if winner == Color::White { 2 } else { 0 },
            GameStatus::Draw(_) => break 1,
            GameStatus::Ongoing => {}
        }
        if game.ply_count() > 400 {
            break 1;
        }
        let pos = *game.position();
        let limits = Limits {
            nodes: Some(nodes),
            ..Default::default()
        };
        let r = searcher.search(&pos, &game.history_hashes(), limits, |_| {});
        let Some(m) = r.best_move else { break 1 };
        let white_score = if pos.side_to_move() == Color::White {
            r.score
        } else {
            -r.score
        };
        // Adjudication keeps the games short.
        if white_score.abs() > 2000 {
            win_streak += 1;
            if win_streak >= 4 {
                break if white_score > 0 { 2 } else { 0 };
            }
        } else {
            win_streak = 0;
        }
        if game.ply_count() > 80 && white_score.abs() < 10 {
            draw_streak += 1;
            if draw_streak >= 10 {
                break 1;
            }
        } else {
            draw_streak = 0;
        }
        // Quiet positions only: not in check, best move not a capture or a
        // promotion, no mate scores.
        let quiet = !pos.is_in_check(pos.side_to_move())
            && !pos.is_capture(m)
            && m.promotion.is_none()
            && white_score.abs() < 3000;
        if quiet {
            recs.push(Record::new(&pos, white_score as i16, 1));
        }
        game.play(m).unwrap();
    };
    for r in &mut recs {
        r.result = result;
    }
    recs
}

// ----- optimizer ------------------------------------------------------------------

/// Parameters (and gradients, Adam moments) as one flat vector:
/// ft_w [INPUTS * HIDDEN], ft_b [HIDDEN], out_w [2 * HIDDEN], out_b [1].
const FT_W: usize = 0;
const FT_B: usize = INPUTS * HIDDEN;
const OUT_W: usize = FT_B + HIDDEN;
const OUT_B: usize = OUT_W + 2 * HIDDEN;
pub const N_PARAMS: usize = OUT_B + 1;
const BATCH: usize = 16_384;
const MAGIC: &[u8; 8] = b"MCNNUE01";

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Features of both points of view, side to move first, and the target.
fn sample(r: &Record, lambda: f32, feats: &mut [[u16; 32]; 2]) -> (usize, f32) {
    let stm = r.stm as usize;
    let mut n = 0;
    for (sq, color, kind) in r.piece_list() {
        if n == 32 {
            break;
        }
        feats[0][n] = feature(stm, color, kind, sq) as u16;
        feats[1][n] = feature(stm ^ 1, color, kind, sq) as u16;
        n += 1;
    }
    let score = if stm == 0 { r.score } else { -r.score } as f32;
    let result = if stm == 0 {
        r.result as f32 / 2.0
    } else {
        1.0 - r.result as f32 / 2.0
    };
    let target = lambda * sigmoid(score / SCALE as f32) + (1.0 - lambda) * result;
    (n, target)
}

fn forward(p: &[f32], feats: &[[u16; 32]; 2], n: usize, acc: &mut [[f32; HIDDEN]; 2]) -> f32 {
    for k in 0..2 {
        acc[k].copy_from_slice(&p[FT_B..FT_B + HIDDEN]);
        for &f in &feats[k][..n] {
            let row = &p[FT_W + f as usize * HIDDEN..FT_W + (f as usize + 1) * HIDDEN];
            for (a, w) in acc[k].iter_mut().zip(row) {
                *a += w;
            }
        }
    }
    let mut out = p[OUT_B];
    for k in 0..2 {
        let w = &p[OUT_W + k * HIDDEN..OUT_W + (k + 1) * HIDDEN];
        for (a, w) in acc[k].iter().zip(w) {
            let c = a.clamp(0.0, 1.0);
            out += c * c * w;
        }
    }
    out
}

/// Adds the gradient of one record's loss to `g`; returns the loss.
fn backward(p: &[f32], r: &Record, lambda: f32, g: &mut [f32]) -> f32 {
    let mut feats = [[0u16; 32]; 2];
    let (n, target) = sample(r, lambda, &mut feats);
    let mut acc = [[0f32; HIDDEN]; 2];
    let pred = sigmoid(forward(p, &feats, n, &mut acc));
    let err = pred - target;
    let dout = 2.0 * err * pred * (1.0 - pred);
    g[OUT_B] += dout;
    let mut dacc = [0f32; HIDDEN];
    for k in 0..2 {
        for i in 0..HIDDEN {
            let a = acc[k][i];
            let c = a.clamp(0.0, 1.0);
            g[OUT_W + k * HIDDEN + i] += dout * c * c;
            dacc[i] = if a > 0.0 && a < 1.0 {
                dout * p[OUT_W + k * HIDDEN + i] * 2.0 * a
            } else {
                0.0
            };
        }
        for (gb, d) in g[FT_B..FT_B + HIDDEN].iter_mut().zip(&dacc) {
            *gb += d;
        }
        for &f in &feats[k][..n] {
            let row = &mut g[FT_W + f as usize * HIDDEN..FT_W + (f as usize + 1) * HIDDEN];
            for (gw, d) in row.iter_mut().zip(&dacc) {
                *gw += d;
            }
        }
    }
    err * err
}

/// The network being trained, in floating point, with Adam's state.
pub struct Trainer {
    pub params: Vec<f32>,
    m: Vec<f32>,
    v: Vec<f32>,
    step: i32,
    /// Training rounds completed (the network's "generation").
    pub generation: u32,
    /// Blend of search score (1.0) and game result (0.0) in the target.
    pub lambda: f32,
}

impl Trainer {
    /// A fresh, randomly initialized network.
    pub fn new(seed: u64) -> Trainer {
        let mut rng = Rng::new(seed);
        let mut p = vec![0f32; N_PARAMS];
        for x in &mut p[FT_W..FT_B] {
            *x = (rng.uniform() - 0.5) * 0.2;
        }
        for x in &mut p[FT_B..OUT_W] {
            *x = 0.1;
        }
        for x in &mut p[OUT_W..OUT_B] {
            *x = rng.uniform() - 0.5;
        }
        Trainer::with_params(p)
    }

    fn with_params(params: Vec<f32>) -> Trainer {
        Trainer {
            params,
            m: vec![0.0; N_PARAMS],
            v: vec![0.0; N_PARAMS],
            step: 0,
            generation: 0,
            lambda: 0.75,
        }
    }

    /// Starts from an existing (quantized) network.
    pub fn from_network(net: &Network) -> Trainer {
        let mut p = vec![0f32; N_PARAMS];
        for (f, row) in net.ft_w.iter().enumerate() {
            for (i, &w) in row.iter().enumerate() {
                p[FT_W + f * HIDDEN + i] = w as f32 / QA as f32;
            }
        }
        for (i, &b) in net.ft_b.iter().enumerate() {
            p[FT_B + i] = b as f32 / QA as f32;
        }
        for (i, &w) in net.out_w.iter().enumerate() {
            p[OUT_W + i] = w as f32 / QB as f32;
        }
        p[OUT_B] = net.out_b as f32 / (QA * QB) as f32;
        Trainer::with_params(p)
    }

    /// One pass over `data` (shuffled in place). Returns the mean loss, or
    /// `None` if `stop` was raised (the weights keep what was learned).
    pub fn epoch(
        &mut self,
        data: &mut [Record],
        lr: f32,
        threads: usize,
        rng: &mut Rng,
        stop: &AtomicBool,
        mut progress: impl FnMut(f32),
    ) -> Option<f64> {
        for i in (1..data.len()).rev() {
            let j = (rng.next_u64() % (i as u64 + 1)) as usize;
            data.swap(i, j);
        }
        let threads = threads.max(1);
        let mut grads: Vec<Vec<f32>> = (0..threads).map(|_| vec![0f32; N_PARAMS]).collect();
        let (b1, b2, eps) = (0.9f32, 0.999f32, 1e-8f32);
        let mut loss = 0f64;
        let batches = data.len().div_ceil(BATCH);
        for (bi, batch) in data.chunks(BATCH).enumerate() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let per = batch.len().div_ceil(threads);
            let lambda = self.lambda;
            let p = &self.params;
            let losses: Vec<f64> = std::thread::scope(|sc| {
                let hs: Vec<_> = grads
                    .iter_mut()
                    .zip(batch.chunks(per))
                    .map(|(g, part)| {
                        sc.spawn(move || {
                            g.iter_mut().for_each(|x| *x = 0.0);
                            part.iter()
                                .map(|r| backward(p, r, lambda, g) as f64)
                                .sum::<f64>()
                        })
                    })
                    .collect();
                hs.into_iter().map(|h| h.join().unwrap()).collect()
            });
            loss += losses.iter().sum::<f64>();
            let used = batch.len().div_ceil(per);
            self.step += 1;
            let (c1, c2) = (1.0 - b1.powi(self.step), 1.0 - b2.powi(self.step));
            let scale = 1.0 / batch.len() as f32;
            for i in 0..N_PARAMS {
                let gi = grads[..used].iter().map(|g| g[i]).sum::<f32>() * scale;
                self.m[i] = b1 * self.m[i] + (1.0 - b1) * gi;
                self.v[i] = b2 * self.v[i] + (1.0 - b2) * gi * gi;
                self.params[i] -= lr * (self.m[i] / c1) / ((self.v[i] / c2).sqrt() + eps);
            }
            // Keep the weights inside their quantized range.
            for x in &mut self.params[FT_W..OUT_W] {
                *x = x.clamp(-1.98, 1.98);
            }
            for x in &mut self.params[OUT_W..OUT_B] {
                *x = x.clamp(-8.0, 8.0);
            }
            progress((bi + 1) as f32 / batches as f32);
        }
        Some(loss / data.len().max(1) as f64)
    }

    /// Mean loss on `data`, without learning.
    pub fn validate(&self, data: &[Record]) -> f64 {
        let mut acc = [[0f32; HIDDEN]; 2];
        let mut feats = [[0u16; 32]; 2];
        let total: f64 = data
            .iter()
            .map(|r| {
                let (n, t) = sample(r, self.lambda, &mut feats);
                let e = sigmoid(forward(&self.params, &feats, n, &mut acc)) - t;
                (e * e) as f64
            })
            .sum();
        total / data.len().max(1) as f64
    }

    /// The quantized network, in the format `Network::from_bytes` reads.
    pub fn export(&self) -> Vec<u8> {
        let q = |x: f32, s: i32| (x * s as f32).round().clamp(-32767.0, 32767.0) as i16;
        let p = &self.params;
        let mut out: Vec<u8> = Vec::with_capacity(2 * N_PARAMS);
        for &x in &p[FT_W..OUT_W] {
            out.extend_from_slice(&q(x, QA).to_le_bytes());
        }
        for &x in &p[OUT_W..OUT_B] {
            out.extend_from_slice(&q(x, QB).to_le_bytes());
        }
        out.extend_from_slice(&q(p[OUT_B], QA * QB).to_le_bytes());
        out
    }

    pub fn network(&self) -> Arc<Network> {
        Arc::new(Network::from_bytes(&self.export()).expect("valid network"))
    }

    /// Writes weights and optimizer state, to resume later.
    pub fn save_checkpoint(&self, path: &std::path::Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        {
            let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            f.write_all(MAGIC)?;
            f.write_all(&self.generation.to_le_bytes())?;
            f.write_all(&self.step.to_le_bytes())?;
            for v in [&self.params, &self.m, &self.v] {
                for x in v.iter() {
                    f.write_all(&x.to_le_bytes())?;
                }
            }
            f.flush()?;
        }
        // Replace atomically, so a crash never leaves a half-written file.
        std::fs::rename(tmp, path)
    }

    pub fn load_checkpoint(path: &std::path::Path) -> std::io::Result<Trainer> {
        let mut b = Vec::new();
        std::fs::File::open(path)?.read_to_end(&mut b)?;
        let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "checkpoint");
        if b.len() != 16 + 12 * N_PARAMS || &b[..8] != MAGIC {
            return Err(bad());
        }
        let generation = u32::from_le_bytes(b[8..12].try_into().unwrap());
        let step = i32::from_le_bytes(b[12..16].try_into().unwrap());
        let floats: Vec<f32> = b[16..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        Ok(Trainer {
            params: floats[..N_PARAMS].to_vec(),
            m: floats[N_PARAMS..2 * N_PARAMS].to_vec(),
            v: floats[2 * N_PARAMS..].to_vec(),
            step,
            generation,
            lambda: 0.75,
        })
    }
}

/// Reads the last `max` records of a data file.
pub fn read_records(path: &std::path::Path, max: usize) -> std::io::Result<Vec<Record>> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len() / 32;
    let n = len.min(max as u64);
    f.seek(SeekFrom::Start((len - n) * 32))?;
    let mut b = vec![0u8; (n * 32) as usize];
    f.read_exact(&mut b)?;
    Ok(b.as_chunks::<32>()
        .0
        .iter()
        .map(|c| Record::from_bytes(c))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_and_export_roundtrip() {
        let mut t = Trainer::new(3);
        t.generation = 5;
        let dir = std::env::temp_dir().join(format!("mychess-ckpt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ckpt.bin");
        t.save_checkpoint(&path).unwrap();
        let back = Trainer::load_checkpoint(&path).unwrap();
        assert_eq!(back.generation, 5);
        assert_eq!(back.params, t.params);
        // Export, read back, and restart from it: weights survive rounding.
        let net = t.network();
        let again = Trainer::from_network(&net);
        assert_eq!(again.export(), t.export());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn learning_lowers_the_loss() {
        let stop = AtomicBool::new(false);
        let mut s = Searcher::new(4);
        let mut rng = Rng::new(11);
        let mut data = Vec::new();
        while data.len() < 3000 {
            data.extend(self_play_game(&mut s, &mut rng, 300, &stop));
        }
        let mut t = Trainer::new(1);
        let before = t.validate(&data);
        for _ in 0..3 {
            t.epoch(&mut data, 0.002, 2, &mut rng, &stop, |_| {})
                .unwrap();
        }
        assert!(t.validate(&data) < before);
    }
}
