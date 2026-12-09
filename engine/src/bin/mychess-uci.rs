//! UCI front-end for the MyChess engine, to play it in any chess GUI
//! (Arena, Cute Chess, ...) or measure it against other engines.
//! `cargo run -p chess-engine --release --bin mychess-uci`

use chess_engine::*;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

struct State {
    pos: Position,
    history: Vec<u64>,
    searcher: Option<Searcher>,
    running: Option<JoinHandle<Searcher>>,
    stop: Arc<AtomicBool>,
    hash_mb: usize,
    threads: usize,
    own_book: bool,
    move_overhead: u64,
    /// An app difficulty level to imitate (ignores the clock), or full strength.
    level: Option<LevelSettings>,
    /// The loaded network, and whether to use it.
    net: Option<Arc<chess_engine::nnue::Network>>,
    use_nnue: bool,
}

impl State {
    fn wait(&mut self) {
        if let Some(h) = self.running.take() {
            self.searcher = Some(h.join().expect("search thread"));
        }
    }

    fn searcher(&mut self) -> &mut Searcher {
        self.wait();
        let mb = self.hash_mb;
        let threads = self.threads;
        let net = self.net.clone().filter(|_| self.use_nnue);
        let s = self.searcher.get_or_insert_with(|| {
            let mut s = Searcher::new(mb);
            s.set_threads(threads);
            s
        });
        s.set_network(net);
        s
    }
}

fn format_score(score: i32) -> String {
    if score.abs() >= search::MATE_BOUND {
        let plies = search::MATE - score.abs();
        let moves = (plies + 1) / 2;
        format!("mate {}", if score > 0 { moves } else { -moves })
    } else {
        format!("cp {score}")
    }
}

fn set_position(st: &mut State, args: &[&str]) {
    let mut i = 0;
    let mut pos = Position::start();
    if args.first() == Some(&"fen") {
        let end = args
            .iter()
            .position(|&a| a == "moves")
            .unwrap_or(args.len());
        match Position::from_fen(&args[1..end].join(" ")) {
            Ok(p) => pos = p,
            Err(e) => {
                println!("info string {e}");
                return;
            }
        }
        i = end;
    } else if args.first() == Some(&"startpos") {
        i = 1;
    }
    let mut history = Vec::new();
    if args.get(i) == Some(&"moves") {
        for uci in &args[i + 1..] {
            match pos.parse_uci(uci) {
                Some(m) => {
                    history.push(pos.hash());
                    pos = pos.make_move(m);
                }
                None => {
                    println!("info string illegal move {uci}");
                    break;
                }
            }
        }
    }
    st.pos = pos;
    st.history = history;
}

fn go(st: &mut State, args: &[&str]) {
    let num = |key: &str| -> Option<u64> {
        args.iter()
            .position(|&a| a == key)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| v.max(0) as u64)
    };
    let us = st.pos.side_to_move();
    let (time, inc) = match us {
        Color::White => (num("wtime"), num("winc").unwrap_or(0)),
        Color::Black => (num("btime"), num("binc").unwrap_or(0)),
    };
    let mut limits = Limits {
        depth: num("depth").map(|d| d as u32),
        nodes: num("nodes"),
        ..Default::default()
    };
    if let Some(mt) = num("movetime") {
        let t = Duration::from_millis(mt.saturating_sub(st.move_overhead).max(1));
        limits.soft_time = Some(t);
        limits.hard_time = Some(t);
    } else if let Some(t) = time {
        let mtg = num("movestogo").unwrap_or(30).clamp(1, 40);
        let left = t.saturating_sub(st.move_overhead).max(1);
        let soft = left / mtg + inc * 3 / 4;
        let hard = (soft * 3).min(left / 3).max(1);
        limits.soft_time = Some(Duration::from_millis(soft.min(hard)));
        limits.hard_time = Some(Duration::from_millis(hard));
    }

    if let Some(s) = st.level {
        limits = Limits {
            depth: s.depth,
            ..Limits::movetime(s.time)
        };
    }

    if st.own_book && args.iter().all(|&a| a != "infinite") {
        if let Some(m) = book::book_move(&st.pos, st.pos.hash() ^ st.history.len() as u64 ^ seed())
        {
            println!("info string book");
            println!("bestmove {}", m.to_uci());
            return;
        }
    }

    let pos = st.pos;
    let history = st.history.clone();
    st.stop.store(false, Ordering::Relaxed);
    let stop = st.stop.clone();
    let mut searcher = {
        st.searcher();
        st.searcher.take().unwrap()
    };
    searcher.set_stop_flag(stop);
    searcher.set_noise(st.level.map_or(0, |l| l.noise), seed());
    st.running = Some(std::thread::spawn(move || {
        let r = searcher.search(&pos, &history, limits, |i| {
            let pv: Vec<String> = i.pv.iter().map(|m| m.to_uci()).collect();
            println!(
                "info depth {} seldepth {} score {} nodes {} nps {} time {} pv {}",
                i.depth,
                i.seldepth,
                format_score(i.score),
                i.nodes,
                i.nps(),
                i.time.as_millis(),
                pv.join(" ")
            );
            let _ = io::stdout().flush();
        });
        match r.best_move {
            Some(m) => println!("bestmove {}", m.to_uci()),
            None => println!("bestmove 0000"),
        }
        let _ = io::stdout().flush();
        searcher
    }));
}

fn seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

fn main() {
    let mut st = State {
        pos: Position::start(),
        history: Vec::new(),
        searcher: None,
        running: None,
        stop: Arc::new(AtomicBool::new(false)),
        hash_mb: 32,
        threads: 1,
        own_book: true,
        move_overhead: 20,
        level: None,
        net: None,
        use_nnue: true,
    };
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(&cmd) = words.first() else { continue };
        match cmd {
            "uci" => {
                println!("id name MyChess {}", env!("CARGO_PKG_VERSION"));
                println!("id author claziosi");
                println!("option name Hash type spin default 32 min 1 max 1024");
                println!("option name Threads type spin default 1 min 1 max 256");
                println!("option name OwnBook type check default true");
                println!("option name Move Overhead type spin default 20 min 0 max 1000");
                println!("option name Strength type spin default 0 min 0 max 10");
                println!("option name EvalFile type string default <embedded>");
                println!("option name UseNNUE type check default true");
                println!("uciok");
            }
            "isready" => println!("readyok"),
            "setoption" => {
                let name_end = words
                    .iter()
                    .position(|&w| w == "value")
                    .unwrap_or(words.len());
                let name = words
                    .get(2..name_end)
                    .unwrap_or(&[])
                    .join(" ")
                    .to_lowercase();
                let value = words.get(name_end + 1).copied().unwrap_or("");
                match name.as_str() {
                    "hash" => {
                        st.wait();
                        st.hash_mb = value.parse().unwrap_or(32);
                        st.searcher = None;
                    }
                    "threads" => {
                        st.wait();
                        st.threads = value.parse().unwrap_or(1);
                        if let Some(s) = st.searcher.as_mut() {
                            s.set_threads(st.threads);
                        }
                    }
                    "ownbook" => st.own_book = value == "true",
                    "strength" => {
                        st.level = match value.parse::<u8>().unwrap_or(0) {
                            0 => None,
                            n => Some(ai::strength(n)),
                        }
                    }
                    "move overhead" => st.move_overhead = value.parse().unwrap_or(20),
                    "evalfile" => {
                        let path = words.get(name_end + 1..).unwrap_or(&[]).join(" ");
                        match std::fs::read(&path)
                            .ok()
                            .and_then(|b| chess_engine::nnue::Network::from_bytes(&b))
                        {
                            Some(n) => st.net = Some(Arc::new(n)),
                            None => println!("info string cannot load network {path}"),
                        }
                    }
                    "usennue" => st.use_nnue = value == "true",
                    _ => {}
                }
            }
            "ucinewgame" => st.searcher().clear(),
            "position" => {
                st.wait();
                set_position(&mut st, &words[1..]);
            }
            "go" => {
                st.wait();
                go(&mut st, &words[1..]);
            }
            "stop" => {
                st.stop.store(true, Ordering::Relaxed);
                st.wait();
            }
            "d" => println!("{}\n{}", st.pos, st.pos.to_fen()),
            "eval" => println!("eval {}", evaluate(&st.pos)),
            "quit" => {
                st.stop.store(true, Ordering::Relaxed);
                st.wait();
                break;
            }
            _ => println!("info string unknown command {cmd}"),
        }
        let _ = io::stdout().flush();
    }
}
