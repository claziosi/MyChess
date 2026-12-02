//! External UCI engine (Stockfish) on desktop. Stockfish is GPL software: it
//! is never bundled with MyChess, the player downloads it and the app runs it
//! as a separate program.

use chess_engine::{Move, Position};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Live statistics parsed from the engine's `info` lines.
#[derive(Clone, Copy, Default)]
pub struct ExtStats {
    pub nps: u64,
    pub depth: u32,
    pub nodes: u64,
    /// Evaluation for the side to move.
    pub score: Option<Score>,
}

/// An engine evaluation, from the side to move's point of view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Score {
    /// Centipawns.
    Cp(i32),
    /// Mate in so many moves (negative: being mated).
    Mate(i32),
}

/// How strong Stockfish should play: limited to an Elo, or full strength.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SfStrength {
    Elo(u32),
    Full,
}

impl SfStrength {
    pub const ALL: [SfStrength; 6] = [
        SfStrength::Elo(2400),
        SfStrength::Elo(2600),
        SfStrength::Elo(2800),
        SfStrength::Elo(3000),
        SfStrength::Elo(3190),
        SfStrength::Full,
    ];

    pub fn label(self) -> String {
        match self {
            SfStrength::Elo(e) => format!("{e}"),
            SfStrength::Full => "Pleine puissance".to_string(),
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod imp {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    /// Looks for a Stockfish executable: `MYCHESS_STOCKFISH`, next to the
    /// app, in the current folder, in the PATH, then usual install places.
    pub fn find_stockfish() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("MYCHESS_STOCKFISH") {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
        {
            dirs.push(d.join("stockfish"));
            dirs.push(d);
        }
        if let Ok(d) = std::env::current_dir() {
            dirs.push(d.join("stockfish"));
            dirs.push(d);
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        for d in [
            "/usr/games",
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/usr/bin",
        ] {
            dirs.push(PathBuf::from(d));
        }
        for d in dirs {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    p.is_file()
                        && name.starts_with("stockfish")
                        && (cfg!(not(windows)) || name.ends_with(".exe"))
                        && !name.ends_with(".zip")
                        && !name.ends_with(".tar")
                        && !name.ends_with(".txt")
                })
                .collect();
            found.sort();
            if let Some(p) = found.into_iter().next() {
                return Some(p);
            }
        }
        None
    }

    pub struct UciEngine {
        child: Child,
        stdin: Arc<Mutex<ChildStdin>>,
        stdout: BufReader<ChildStdout>,
        pub name: String,
    }

    impl UciEngine {
        pub fn start(path: &Path) -> std::io::Result<UciEngine> {
            let mut cmd = Command::new(path);
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let mut child = cmd.spawn()?;
            let stdin = Arc::new(Mutex::new(child.stdin.take().expect("piped")));
            let stdout = BufReader::new(child.stdout.take().expect("piped"));
            let mut e = UciEngine {
                child,
                stdin,
                stdout,
                name: "Stockfish".into(),
            };
            e.send("uci");
            while let Some(line) = e.line() {
                if let Some(n) = line.strip_prefix("id name ") {
                    e.name = n.trim().to_string();
                }
                if line.starts_with("uciok") {
                    break;
                }
            }
            Ok(e)
        }

        pub fn send(&self, s: &str) {
            let mut w = self.stdin.lock().unwrap();
            let _ = writeln!(w, "{s}");
            let _ = w.flush();
        }

        fn line(&mut self) -> Option<String> {
            let mut l = String::new();
            match self.stdout.read_line(&mut l) {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(l),
            }
        }

        fn sync(&mut self) {
            self.send("isready");
            while let Some(l) = self.line() {
                if l.starts_with("readyok") {
                    break;
                }
            }
        }

        pub fn configure(&mut self, strength: SfStrength, threads: usize, hash_mb: usize) {
            let threads = match strength {
                SfStrength::Full => threads,
                // Limited strength plays the same on one thread.
                SfStrength::Elo(_) => 1,
            };
            self.send(&format!("setoption name Threads value {threads}"));
            self.send(&format!("setoption name Hash value {hash_mb}"));
            match strength {
                SfStrength::Elo(e) => {
                    self.send("setoption name UCI_LimitStrength value true");
                    self.send(&format!("setoption name UCI_Elo value {e}"));
                }
                SfStrength::Full => self.send("setoption name UCI_LimitStrength value false"),
            }
            self.sync();
        }

        pub fn new_game(&mut self) {
            self.send("ucinewgame");
            self.sync();
        }

        /// Searches and returns the best move. `go` is the UCI go command's
        /// arguments; `stop` aborts it (the engine still answers).
        pub fn think(
            &mut self,
            moves: &[Move],
            go: &str,
            stop: &AtomicBool,
            stats: &Mutex<Option<ExtStats>>,
            pos: &Position,
        ) -> Option<Move> {
            let list: Vec<String> = moves.iter().map(|m| m.to_uci()).collect();
            if list.is_empty() {
                self.send("position startpos");
            } else {
                self.send(&format!("position startpos moves {}", list.join(" ")));
            }
            self.send(&format!("go {go}"));
            let mut stop_sent = false;
            loop {
                if !stop_sent && stop.load(Ordering::Relaxed) {
                    self.send("stop");
                    stop_sent = true;
                }
                let line = self.line()?;
                let words: Vec<&str> = line.split_whitespace().collect();
                match words.first() {
                    Some(&"info") => {
                        let get = |k: &str| {
                            words
                                .iter()
                                .position(|&w| w == k)
                                .and_then(|i| words.get(i + 1))
                                .and_then(|v| v.parse::<u64>().ok())
                        };
                        if let (Some(nps), Some(depth)) = (get("nps"), get("depth")) {
                            let score = words.iter().position(|&w| w == "score").and_then(|i| {
                                let v = words.get(i + 2)?.parse::<i32>().ok()?;
                                match *words.get(i + 1)? {
                                    "cp" => Some(Score::Cp(v)),
                                    "mate" => Some(Score::Mate(v)),
                                    _ => None,
                                }
                            });
                            let mut st = stats.lock().unwrap();
                            let old = st.and_then(|s| s.score);
                            *st = Some(ExtStats {
                                nps,
                                depth: depth as u32,
                                nodes: get("nodes").unwrap_or(0),
                                score: score.or(old),
                            });
                        }
                    }
                    Some(&"bestmove") => {
                        return words.get(1).and_then(|m| pos.parse_uci(m));
                    }
                    _ => {}
                }
            }
        }
    }

    impl Drop for UciEngine {
        fn drop(&mut self) {
            self.send("quit");
            let _ = self.child.wait();
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod imp {
    use super::*;
    use std::path::{Path, PathBuf};

    /// Mobile apps cannot run another program: no external engine there.
    pub fn find_stockfish() -> Option<PathBuf> {
        None
    }

    pub struct UciEngine {
        pub name: String,
    }

    impl UciEngine {
        pub fn start(_: &Path) -> std::io::Result<UciEngine> {
            Err(std::io::Error::other("unsupported"))
        }
        pub fn configure(&mut self, _: SfStrength, _: usize, _: usize) {}
        pub fn new_game(&mut self) {}
        pub fn think(
            &mut self,
            _: &[Move],
            _: &str,
            _: &AtomicBool,
            _: &Mutex<Option<ExtStats>>,
            _: &Position,
        ) -> Option<Move> {
            None
        }
    }
}

pub use imp::{find_stockfish, UciEngine};

/// Shared handle used by the app's background thinking thread.
pub type SharedEngine = Arc<Mutex<Option<UciEngine>>>;
