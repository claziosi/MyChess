//! The app's NNUE training mode (desktop): self-play games and training
//! rounds in the background, saved in Documents/MyChess/nnue so that the
//! work goes on from one day to the next.
//!
//! Files: `data.bin` (positions), `checkpoint.bin` (weights and optimizer
//! state), `mychess.nnue` (latest network) and `generations/gen-NNNN.nnue`.

use chess_engine::nnue::{Network, Record};
use chess_engine::training::{read_records, self_play_game, Rng, Trainer};
use chess_engine::Searcher;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// A finished network and its generation, handed to the app.
pub type NetSlot = Arc<Mutex<Option<(Arc<Network>, u32)>>>;

/// New positions between two training rounds.
pub const ROUND_POSITIONS: u64 = 2_000_000;
/// Training uses at most the latest positions.
const WINDOW: usize = 20_000_000;
/// The data file is trimmed to `KEEP` positions once it exceeds `MAX_KEEP`.
const MAX_KEEP: u64 = 60_000_000;
const KEEP: usize = 40_000_000;
/// Generation from which the self-play games use the network.
const SELF_PLAY_NET_FROM: u32 = 5;
/// Nodes per move in the self-play games.
const NODES: u64 = 6_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Idle,
    Playing,
    Training { epoch: u32, epochs: u32 },
}

/// What the training screen shows.
#[derive(Clone, Debug)]
pub struct Status {
    pub phase: Phase,
    /// Positions in the data file.
    pub positions: u64,
    /// Positions since the last training round.
    pub fresh: u64,
    /// Positions generated since the training was started this time.
    pub session: u64,
    /// Positions generated since the very first session (kept in
    /// `total.txt`, as the data file drops its oldest positions).
    pub all_time: u64,
    pub threads: usize,
    pub generation: u32,
    pub val_loss: Option<f64>,
    pub positions_per_sec: f64,
    /// Progress of the current phase, 0 to 1.
    pub progress: f32,
    pub error: Option<String>,
}

pub fn dir() -> Option<PathBuf> {
    crate::series::save_dir().map(|d| d.join("nnue"))
}

/// The latest network trained on this computer, if any.
pub fn load_network() -> Option<(Arc<Network>, u32)> {
    let d = dir()?;
    let bytes = std::fs::read(d.join("mychess.nnue")).ok()?;
    let net = Network::from_bytes(&bytes)?;
    let generation =
        Trainer::load_checkpoint(&d.join("checkpoint.bin")).map_or(0, |t| t.generation);
    Some((Arc::new(net), generation))
}

fn read_status(d: &Path) -> Status {
    let positions = std::fs::metadata(d.join("data.bin")).map_or(0, |m| m.len() / 32);
    let trained = std::fs::read_to_string(d.join("trained.txt"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let generation =
        Trainer::load_checkpoint(&d.join("checkpoint.bin")).map_or(0, |t| t.generation);
    let all_time = std::fs::read_to_string(d.join("total.txt"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(positions)
        .max(positions);
    Status {
        phase: Phase::Idle,
        positions,
        fresh: positions.saturating_sub(trained),
        session: 0,
        all_time,
        threads: 0,
        generation,
        val_loss: None,
        positions_per_sec: 0.0,
        progress: 0.0,
        error: None,
    }
}

/// The background training, started and paused from the training screen.
pub struct Training {
    pub status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    /// A network finished by the last round, for the app to pick up.
    pub new_net: NetSlot,
}

impl Training {
    pub fn new() -> Training {
        let status = dir().map_or(
            Status {
                phase: Phase::Idle,
                positions: 0,
                fresh: 0,
                session: 0,
                all_time: 0,
                threads: 0,
                generation: 0,
                val_loss: None,
                positions_per_sec: 0.0,
                progress: 0.0,
                error: None,
            },
            |d| read_status(&d),
        );
        Training {
            status: Arc::new(Mutex::new(status)),
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
            new_net: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }

    pub fn start(&mut self, threads: usize) {
        if self.is_running() {
            return;
        }
        let Some(d) = dir() else { return };
        self.stop.store(false, Ordering::Relaxed);
        let (stop, status, new_net) =
            (self.stop.clone(), self.status.clone(), self.new_net.clone());
        self.handle = Some(std::thread::spawn(move || {
            if let Err(e) = run(
                &d,
                threads.max(1),
                ROUND_POSITIONS,
                &stop,
                &status,
                &new_net,
            ) {
                status.lock().unwrap().error = Some(e.to_string());
            }
            let mut s = status.lock().unwrap();
            s.phase = Phase::Idle;
            s.positions_per_sec = 0.0;
        }));
    }

    /// A pause was asked and the training has not stopped yet.
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Asks the training to pause; it stops within a few seconds.
    pub fn pause(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Training {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    d: &Path,
    threads: usize,
    round: u64,
    stop: &Arc<AtomicBool>,
    status: &Arc<Mutex<Status>>,
    new_net: &NetSlot,
) -> std::io::Result<()> {
    std::fs::create_dir_all(d.join("generations"))?;
    {
        let mut s = status.lock().unwrap();
        *s = Status {
            threads,
            ..read_status(d)
        };
    }
    while !stop.load(Ordering::Relaxed) {
        let fresh = status.lock().unwrap().fresh;
        if fresh < round {
            play(d, threads, round - fresh, round, stop, status)?;
        } else {
            train_round(d, threads, stop, status, new_net)?;
        }
    }
    Ok(())
}

/// Self-play until `goal` new positions.
fn play(
    d: &Path,
    threads: usize,
    goal: u64,
    round: u64,
    stop: &Arc<AtomicBool>,
    status: &Arc<Mutex<Status>>,
) -> std::io::Result<()> {
    // Early networks play worse than the classic evaluation, whose games
    // make better lessons; the network takes over once it has learned enough.
    let net = load_network()
        .filter(|(_, g)| *g >= SELF_PLAY_NET_FROM)
        .map(|(n, _)| n);
    let file = Arc::new(Mutex::new(std::io::BufWriter::new(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(d.join("data.bin"))?,
    )));
    let made = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    status.lock().unwrap().phase = Phase::Playing;
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |t| t.as_nanos() as u64);
    let counted = std::thread::scope(|sc| {
        for t in 0..threads {
            let (file, made, net) = (file.clone(), made.clone(), net.clone());
            sc.spawn(move || {
                let mut rng = Rng::new(seed ^ (t as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let mut searcher = Searcher::new(16);
                searcher.set_network(net);
                while !stop.load(Ordering::Relaxed) && made.load(Ordering::Relaxed) < goal {
                    let recs: Vec<Record> = self_play_game(&mut searcher, &mut rng, NODES, stop);
                    if recs.is_empty() {
                        continue;
                    }
                    let mut f = file.lock().unwrap();
                    for r in &recs {
                        let _ = f.write_all(&r.to_bytes());
                    }
                    made.fetch_add(recs.len() as u64, Ordering::Relaxed);
                }
            });
        }
        // Progress while the games are played.
        let mut last = 0;
        let mut ticks = 0u32;
        while made.load(Ordering::Relaxed) < goal && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let m = made.load(Ordering::Relaxed);
            let mut s = status.lock().unwrap();
            add(&mut s, m - last);
            last = m;
            ticks += 1;
            if ticks.is_multiple_of(40) {
                save_total(d, s.all_time);
            }
            s.positions_per_sec = m as f64 / start.elapsed().as_secs_f64().max(0.001);
            s.progress = s.fresh as f32 / round as f32;
        }
        last
        // Workers finish their game (or drop it when pausing).
    });
    {
        let mut s = status.lock().unwrap();
        add(&mut s, made.load(Ordering::Relaxed) - counted);
        save_total(d, s.all_time);
    }
    file.lock().unwrap().flush()?;
    // Whole records only (a crash could leave a partial one).
    let path = d.join("data.bin");
    let len = std::fs::metadata(&path)?.len();
    if len % 32 != 0 {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(len - len % 32)?;
    }
    Ok(())
}

fn add(s: &mut Status, n: u64) {
    s.positions += n;
    s.fresh += n;
    s.session += n;
    s.all_time += n;
}

fn save_total(d: &Path, all_time: u64) {
    let tmp = d.join("total.tmp");
    if std::fs::write(&tmp, all_time.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, d.join("total.txt"));
    }
}

/// One training round on the latest positions; saves the new generation.
fn train_round(
    d: &Path,
    threads: usize,
    stop: &Arc<AtomicBool>,
    status: &Arc<Mutex<Status>>,
    new_net: &NetSlot,
) -> std::io::Result<()> {
    let data_path = d.join("data.bin");
    let total = std::fs::metadata(&data_path)?.len() / 32;
    if total > MAX_KEEP {
        let keep = read_records(&data_path, KEEP)?;
        let tmp = d.join("data.tmp");
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        for r in &keep {
            f.write_all(&r.to_bytes())?;
        }
        f.flush()?;
        drop(f);
        std::fs::rename(&tmp, &data_path)?;
    }
    let mut records = read_records(&data_path, WINDOW)?;
    let mut rng = Rng::new(total ^ 0x5eed);
    for i in (1..records.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        records.swap(i, j);
    }
    let n_val = (records.len() / 100).clamp(1, 100_000);
    let val = records.split_off(records.len() - n_val);

    let ckpt = d.join("checkpoint.bin");
    let mut trainer = Trainer::load_checkpoint(&ckpt).unwrap_or_else(|_| Trainer::new(42));
    // A first network learns from scratch; later rounds refine it.
    let epochs: u32 = if trainer.generation == 0 { 12 } else { 4 };
    for e in 0..epochs {
        {
            let mut s = status.lock().unwrap();
            s.phase = Phase::Training {
                epoch: e + 1,
                epochs,
            };
            s.progress = 0.0;
        }
        let lr =
            0.001 * (0.1 + 0.45 * (1.0 + (std::f32::consts::PI * e as f32 / epochs as f32).cos()));
        let res = trainer.epoch(&mut records, lr, threads, &mut rng, stop, |p| {
            status.lock().unwrap().progress = p;
        });
        if res.is_none() {
            // Paused mid-round: the round starts again next time.
            return Ok(());
        }
    }
    trainer.generation += 1;
    let val_loss = trainer.validate(&val);
    let net_bytes = trainer.export();
    trainer.save_checkpoint(&ckpt)?;
    std::fs::write(
        d.join("generations")
            .join(format!("gen-{:04}.nnue", trainer.generation)),
        &net_bytes,
    )?;
    let tmp = d.join("mychess.tmp");
    std::fs::write(&tmp, &net_bytes)?;
    std::fs::rename(&tmp, d.join("mychess.nnue"))?;
    std::fs::write(d.join("trained.txt"), total.to_string())?;
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(d.join("journal.txt"))?;
    writeln!(
        log,
        "génération {} : {} positions, perte de validation {:.6}",
        trainer.generation, total, val_loss
    )?;
    if let Some(net) = Network::from_bytes(&net_bytes) {
        *new_net.lock().unwrap() = Some((Arc::new(net), trainer.generation));
    }
    let mut s = status.lock().unwrap();
    s.generation = trainer.generation;
    s.val_loss = Some(val_loss);
    s.fresh = 0;
    s.positions = std::fs::metadata(&data_path)?.len() / 32;
    s.progress = 0.0;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny round from start to finish, then a second session that picks
    /// up the counters where the first one left them.
    #[test]
    fn round_trip_and_resume() {
        let d = std::env::temp_dir().join(format!("mychess-train-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(read_status(&d)));
        let new_net: NetSlot = Arc::new(Mutex::new(None));
        let watcher = {
            let (stop, new_net) = (stop.clone(), new_net.clone());
            std::thread::spawn(move || {
                while new_net.lock().unwrap().is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                stop.store(true, Ordering::Relaxed);
            })
        };
        run(&d, 2, 1_500, &stop, &status, &new_net).unwrap();
        watcher.join().unwrap();
        let s = status.lock().unwrap().clone();
        assert_eq!(s.generation, 1);
        assert!(s.session >= 1_500 && s.all_time == s.session, "{s:?}");
        assert!(d.join("mychess.nnue").exists());
        assert!(d.join("generations/gen-0001.nnue").exists());
        let again = read_status(&d);
        assert_eq!(again.all_time, s.all_time);
        assert_eq!(again.fresh, 0);
        assert_eq!(again.session, 0);
        assert_eq!(again.generation, 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
