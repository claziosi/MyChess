//! Measures the engine's strength by playing matches against another UCI
//! engine (typically Stockfish limited with UCI_LimitStrength / UCI_Elo).
//!
//! ```text
//! cargo build -p chess-engine --release --bin mychess-uci
//! cargo run -p chess-engine --release --example match -- \
//!     --engine target/release/mychess-uci --opponent /usr/games/stockfish \
//!     --elo 1800 --games 100 --concurrency 4 --tc 10+0.1
//! ```
//!
//! Options of our engine can be passed with `--engine-opt Name=Value`
//! (e.g. `--engine-opt Level=Medium`). The result is printed as W/D/L with an
//! Elo difference and its 95% error margin.

use chess_engine::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Engine {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Engine {
    fn start(path: &str, options: &[(String, String)]) -> Engine {
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {path}: {e}"));
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut e = Engine {
            child,
            stdin,
            stdout,
        };
        e.send("uci");
        e.wait_for("uciok");
        for (k, v) in options {
            e.send(&format!("setoption name {k} value {v}"));
        }
        e.send("isready");
        e.wait_for("readyok");
        e
    }

    fn send(&mut self, s: &str) {
        writeln!(self.stdin, "{s}").expect("engine stdin");
        self.stdin.flush().unwrap();
    }

    fn wait_for(&mut self, prefix: &str) -> String {
        let mut line = String::new();
        loop {
            line.clear();
            if self.stdout.read_line(&mut line).unwrap_or(0) == 0 {
                panic!("engine exited while waiting for {prefix}");
            }
            if line.starts_with(prefix) {
                return line.trim().to_string();
            }
        }
    }

    fn new_game(&mut self) {
        self.send("ucinewgame");
        self.send("isready");
        self.wait_for("readyok");
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let _ = self.child.wait();
    }
}

#[derive(Clone)]
struct Config {
    engine: String,
    opponent: String,
    engine_opts: Vec<(String, String)>,
    opponent_opts: Vec<(String, String)>,
    base_ms: u64,
    inc_ms: u64,
    games: usize,
    concurrency: usize,
    opening_plies: usize,
    pgn: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Win,
    Draw,
    Loss,
}

/// Plays one game; `engine_white` says which color our engine has.
fn play_game(cfg: &Config, opening: &[String], engine_white: bool) -> (Outcome, String, String) {
    let mut ours = Engine::start(&cfg.engine, &cfg.engine_opts);
    let mut theirs = Engine::start(&cfg.opponent, &cfg.opponent_opts);
    ours.new_game();
    theirs.new_game();

    let mut game = Game::new();
    let mut ucis: Vec<String> = Vec::new();
    for m in opening {
        game.play_uci(m).expect("legal opening");
        ucis.push(m.clone());
    }
    let mut clock = [cfg.base_ms as i64, cfg.base_ms as i64];
    let reason;
    let outcome_white: Option<bool>; // Some(true) white wins, Some(false) black wins, None draw
    loop {
        match game.status() {
            GameStatus::Checkmate { winner } => {
                outcome_white = Some(winner == Color::White);
                reason = "mat".to_string();
                break;
            }
            GameStatus::Draw(r) => {
                outcome_white = None;
                reason = format!("{r:?}");
                break;
            }
            GameStatus::Ongoing => {}
        }
        if ucis.len() >= 400 {
            outcome_white = None;
            reason = "trop long".into();
            break;
        }
        let white_to_move = game.side_to_move() == Color::White;
        let side = if white_to_move { 0 } else { 1 };
        let eng = if white_to_move == engine_white {
            &mut ours
        } else {
            &mut theirs
        };
        eng.send(&format!("position startpos moves {}", ucis.join(" ")));
        let t = Instant::now();
        eng.send(&format!(
            "go wtime {} btime {} winc {} binc {}",
            clock[0].max(1),
            clock[1].max(1),
            cfg.inc_ms,
            cfg.inc_ms
        ));
        let line = eng.wait_for("bestmove");
        let used = t.elapsed().as_millis() as i64;
        clock[side] -= used;
        if clock[side] < 0 {
            outcome_white = Some(!white_to_move);
            reason = "temps".into();
            break;
        }
        clock[side] += cfg.inc_ms as i64;
        let mv = line.split_whitespace().nth(1).unwrap_or("0000").to_string();
        if game.play_uci(&mv).is_err() {
            outcome_white = Some(!white_to_move);
            reason = format!("coup illégal {mv}");
            break;
        }
        ucis.push(mv);
    }
    let outcome = match outcome_white {
        None => Outcome::Draw,
        Some(w) if w == engine_white => Outcome::Win,
        Some(_) => Outcome::Loss,
    };
    let result = match outcome_white {
        None => "1/2-1/2",
        Some(true) => "1-0",
        Some(false) => "0-1",
    };
    let (w, b) = if engine_white {
        ("MyChess", "Adversaire")
    } else {
        ("Adversaire", "MyChess")
    };
    let mut pgn = format!(
        "[White \"{w}\"]\n[Black \"{b}\"]\n[Result \"{result}\"]\n[Termination \"{reason}\"]\n\n"
    );
    for (i, san) in game.san_history().iter().enumerate() {
        if i % 2 == 0 {
            pgn.push_str(&format!("{}. ", i / 2 + 1));
        }
        pgn.push_str(san);
        pgn.push(' ');
    }
    pgn.push_str(result);
    pgn.push_str("\n\n");
    (outcome, reason, pgn)
}

/// Distinct short openings taken from the engine's book.
fn openings(plies: usize) -> Vec<Vec<String>> {
    const LINES: &str = include_str!("../src/book.txt");
    let mut out: Vec<Vec<String>> = Vec::new();
    for line in LINES.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let moves: Vec<String> = line
            .split_whitespace()
            .take(plies)
            .map(String::from)
            .collect();
        if moves.len() == plies && !out.contains(&moves) {
            out.push(moves);
        }
    }
    out
}

fn elo(score: f64) -> f64 {
    let s = score.clamp(0.001, 0.999);
    -400.0 * (1.0 / s - 1.0).log10()
}

fn parse_opt(s: &str) -> (String, String) {
    let (k, v) = s.split_once('=').expect("option as Name=Value");
    (k.to_string(), v.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let all = |k: &str| -> Vec<(String, String)> {
        args.windows(2)
            .filter(|w| w[0] == k)
            .map(|w| parse_opt(&w[1]))
            .collect()
    };
    let tc = get("--tc").unwrap_or_else(|| "10+0.1".into());
    let (base, inc) = tc.split_once('+').unwrap_or((&tc, "0"));
    let mut opponent_opts = vec![
        ("Threads".to_string(), "1".to_string()),
        ("Hash".into(), "16".into()),
    ];
    if let Some(e) = get("--elo") {
        opponent_opts.push(("UCI_LimitStrength".into(), "true".into()));
        opponent_opts.push(("UCI_Elo".into(), e));
    }
    opponent_opts.extend(all("--opponent-opt"));
    let mut engine_opts = vec![("Hash".to_string(), "16".to_string())];
    engine_opts.extend(all("--engine-opt"));
    let cfg = Config {
        engine: get("--engine").unwrap_or_else(|| "target/release/mychess-uci".into()),
        opponent: get("--opponent").unwrap_or_else(|| "/usr/games/stockfish".into()),
        engine_opts,
        opponent_opts,
        base_ms: (base.parse::<f64>().expect("tc base") * 1000.0) as u64,
        inc_ms: (inc.parse::<f64>().expect("tc inc") * 1000.0) as u64,
        games: get("--games").map_or(100, |g| g.parse().unwrap()),
        concurrency: get("--concurrency").map_or(4, |c| c.parse().unwrap()),
        opening_plies: get("--plies").map_or(6, |c| c.parse().unwrap()),
        pgn: get("--pgn"),
    };

    let books = openings(cfg.opening_plies);
    eprintln!(
        "{} parties, cadence {tc}, {} ouvertures, adversaire {:?}",
        cfg.games,
        books.len(),
        cfg.opponent_opts
    );
    let next = Arc::new(AtomicUsize::new(0));
    let results = Arc::new(Mutex::new((0usize, 0usize, 0usize, String::new())));
    let mut handles = Vec::new();
    for _ in 0..cfg.concurrency {
        let (cfg, books, next, results) =
            (cfg.clone(), books.clone(), next.clone(), results.clone());
        handles.push(std::thread::spawn(move || loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            if i >= cfg.games {
                break;
            }
            let opening = &books[(i / 2) % books.len()];
            let engine_white = i % 2 == 0;
            let (o, reason, pgn) = play_game(&cfg, opening, engine_white);
            let mut r = results.lock().unwrap();
            match o {
                Outcome::Win => r.0 += 1,
                Outcome::Draw => r.1 += 1,
                Outcome::Loss => r.2 += 1,
            }
            r.3.push_str(&pgn);
            let n = r.0 + r.1 + r.2;
            let score = (r.0 as f64 + 0.5 * r.1 as f64) / n as f64;
            eprintln!(
                "partie {:3} ({}) {:5} ({reason:>20}) | +{} ={} -{}  score {:.1}%  Elo {:+.0}",
                i + 1,
                if engine_white { "blancs" } else { "noirs " },
                match o {
                    Outcome::Win => "gagne",
                    Outcome::Draw => "nulle",
                    Outcome::Loss => "perd",
                },
                r.0,
                r.1,
                r.2,
                score * 100.0,
                elo(score)
            );
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let r = results.lock().unwrap();
    let n = (r.0 + r.1 + r.2) as f64;
    let score = (r.0 as f64 + 0.5 * r.1 as f64) / n;
    // 95% margin from the per-game score variance.
    let var = (r.0 as f64 * (1.0 - score).powi(2)
        + r.1 as f64 * (0.5 - score).powi(2)
        + r.2 as f64 * score.powi(2))
        / n;
    let margin = 1.96 * (var / n).sqrt();
    let (lo, hi) = (elo(score - margin), elo(score + margin));
    println!(
        "RESULTAT +{} ={} -{}  score {:.1}%  Elo {:+.0}  (95% : {:+.0} .. {:+.0})",
        r.0,
        r.1,
        r.2,
        score * 100.0,
        elo(score),
        lo,
        hi
    );
    if let Some(path) = &cfg.pgn {
        std::fs::write(path, &r.3).expect("write pgn");
    }
}
