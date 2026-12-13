//! Stockfish, talked to over UCI. By default it is compiled into the app
//! (crate `stockfish-embedded`, GPLv3): nothing to install. Builds without the
//! `stockfish` feature can still use a Stockfish executable on desktop.

use crate::i18n::tr;
use chess_engine::{Move, Position};
use std::path::PathBuf;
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
            SfStrength::Full => tr("Pleine puissance").to_string(),
        }
    }
}

/// Where Stockfish comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Compiled into MyChess.
    #[cfg_attr(not(feature = "stockfish"), allow(dead_code))]
    Embedded,
    /// A separate program (desktop builds without the embedded engine).
    External(PathBuf),
}

impl Source {
    pub fn describe(&self) -> String {
        match self {
            Source::Embedded => tr("Stockfish 19 · intégré à MyChess").to_string(),
            Source::External(p) => p.display().to_string(),
        }
    }
}

/// Stockfish can be offered at all in this build (embedded, or desktop).
pub const POSSIBLE: bool =
    cfg!(feature = "stockfish") || cfg!(not(any(target_os = "android", target_os = "ios")));

/// Finds Stockfish: the embedded engine when its network is there, else an
/// executable (desktop).
pub fn find_stockfish() -> Option<Source> {
    #[cfg(feature = "stockfish")]
    if embedded::available() {
        return Some(Source::Embedded);
    }
    desktop::find_executable().map(Source::External)
}

#[cfg(feature = "stockfish")]
mod embedded {
    use crate::i18n::tr;
    use std::path::PathBuf;
    use stockfish_embedded as sf;

    /// Places where the network file may sit (Apple bundle, development).
    fn net_candidates() -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Some(d) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        {
            v.push(d.join(sf::NET_FILE));
            v.push(d.join("../Resources").join(sf::NET_FILE));
        }
        if let Ok(d) = std::env::current_dir() {
            v.push(d.join(sf::NET_FILE));
            v.push(d.join("stockfish/nets").join(sf::NET_FILE));
        }
        v.push(
            PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/stockfish/nets"))
                .join(sf::NET_FILE),
        );
        v
    }

    /// True when the engine can start (does not load the network yet).
    pub fn available() -> bool {
        if sf::unsupported_reason().is_some() {
            return false;
        }
        if sf::network_compiled_in() || sf::has_network() {
            return true;
        }
        if cfg!(target_os = "android") {
            // Shipped in the APK assets.
            return true;
        }
        net_candidates().iter().any(|p| p.is_file())
    }

    #[cfg(target_os = "android")]
    fn read_net() -> Option<Vec<u8>> {
        use macroquad::miniquad::native::android::{attach_jni_env, ndk_sys, ACTIVITY};
        // SAFETY: JNI calls on the app's activity, as miniquad does for its
        // own assets; the buffer is sized from the asset length.
        unsafe {
            let env = attach_jni_env();
            let get_method_id = (**env).GetMethodID.unwrap();
            let get_object_class = (**env).GetObjectClass.unwrap();
            let call_object_method = (**env).CallObjectMethod.unwrap();
            let mid = get_method_id(
                env,
                get_object_class(env, ACTIVITY),
                c"getAssets".as_ptr(),
                c"()Landroid/content/res/AssetManager;".as_ptr(),
            );
            let am = call_object_method(env, ACTIVITY, mid);
            let mgr = ndk_sys::AAssetManager_fromJava(env, am);
            let name = std::ffi::CString::new(sf::NET_FILE).ok()?;
            let asset = ndk_sys::AAssetManager_open(
                mgr,
                name.as_ptr(),
                ndk_sys::AASSET_MODE_STREAMING as _,
            );
            if asset.is_null() {
                return None;
            }
            let len = ndk_sys::AAsset_getLength64(asset) as usize;
            let mut buf = vec![0u8; len];
            let mut done = 0;
            while done < len {
                let chunk = (len - done).min(1 << 20);
                let n = ndk_sys::AAsset_read(asset, buf[done..].as_mut_ptr() as _, chunk as _);
                if n <= 0 {
                    break;
                }
                done += n as usize;
            }
            ndk_sys::AAsset_close(asset);
            (done == len).then_some(buf)
        }
    }

    #[cfg(not(target_os = "android"))]
    fn read_net() -> Option<Vec<u8>> {
        net_candidates().iter().find_map(|p| std::fs::read(p).ok())
    }

    pub fn start() -> std::io::Result<sf::Engine> {
        if !sf::has_network() {
            let bytes = read_net()
                .ok_or_else(|| std::io::Error::other(tr("réseau NNUE de Stockfish introuvable")))?;
            sf::set_network(bytes);
        }
        sf::Engine::start().map_err(std::io::Error::other)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop {
    use std::path::{Path, PathBuf};

    /// Looks for a Stockfish executable: `MYCHESS_STOCKFISH`, next to the
    /// app, in the current folder, in the PATH, then usual install places.
    pub fn find_executable() -> Option<PathBuf> {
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
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod desktop {
    /// Mobile apps cannot run another program.
    pub fn find_executable() -> Option<std::path::PathBuf> {
        None
    }
}

/// One line of an engine analysis.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    /// Best move (UCI notation).
    pub best: Option<String>,
    /// Evaluation for the side to move.
    pub score: Option<Score>,
    /// Principal variation (UCI notation), starting with the best move.
    pub pv: Vec<String>,
    pub depth: u32,
}

enum Link {
    #[cfg(feature = "stockfish")]
    Embedded(stockfish_embedded::Engine),
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    Process {
        child: std::process::Child,
        stdin: std::process::ChildStdin,
        stdout: std::io::BufReader<std::process::ChildStdout>,
    },
    #[allow(dead_code)]
    None,
}

pub struct UciEngine {
    link: Link,
    pub name: String,
    /// The options last set (strength, threads, hash): the embedded engine
    /// is shared by a game and analyses, each sets its own before use.
    config: Option<(SfStrength, usize, usize)>,
}

/// Hash table of Stockfish, the same for games and analyses (changing it
/// clears the table).
pub const SF_HASH_MB: usize = 128;

impl UciEngine {
    pub fn start(source: &Source) -> std::io::Result<UciEngine> {
        let link = match source {
            #[cfg(feature = "stockfish")]
            Source::Embedded => Link::Embedded(embedded::start()?),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            Source::External(path) => {
                use std::process::{Command, Stdio};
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
                let stdin = child.stdin.take().expect("piped");
                let stdout = std::io::BufReader::new(child.stdout.take().expect("piped"));
                Link::Process {
                    child,
                    stdin,
                    stdout,
                }
            }
            #[allow(unreachable_patterns)]
            _ => return Err(std::io::Error::other(tr("Stockfish indisponible"))),
        };
        let mut e = UciEngine {
            link,
            name: "Stockfish".into(),
            config: None,
        };
        if matches!(source, Source::Embedded) {
            // The embedded engine already answered "uci" when it started.
            e.name = "Stockfish 19".into();
            e.sync();
        } else {
            e.send("uci");
            while let Some(line) = e.line() {
                if let Some(n) = line.strip_prefix("id name ") {
                    e.name = n.trim().to_string();
                }
                if line.starts_with("uciok") {
                    break;
                }
            }
        }
        Ok(e)
    }

    pub fn send(&mut self, s: &str) {
        match &mut self.link {
            #[cfg(feature = "stockfish")]
            Link::Embedded(e) => e.send(s),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            Link::Process { stdin, .. } => {
                use std::io::Write;
                let _ = writeln!(stdin, "{s}");
                let _ = stdin.flush();
            }
            Link::None => {}
        }
    }

    fn line(&mut self) -> Option<String> {
        match &mut self.link {
            #[cfg(feature = "stockfish")]
            Link::Embedded(e) => e.recv(),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            Link::Process { stdout, .. } => {
                use std::io::BufRead;
                let mut l = String::new();
                match stdout.read_line(&mut l) {
                    Ok(0) | Err(_) => None,
                    Ok(_) => Some(l),
                }
            }
            Link::None => None,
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
        if self.config == Some((strength, threads, hash_mb)) {
            return;
        }
        self.config = Some((strength, threads, hash_mb));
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

    fn set_position(&mut self, moves: &[Move]) {
        let list: Vec<String> = moves.iter().map(|m| m.to_uci()).collect();
        if list.is_empty() {
            self.send("position startpos");
        } else {
            self.send(&format!("position startpos moves {}", list.join(" ")));
        }
    }

    /// Runs `go` and collects the analysis until `bestmove`. `on_info` sees
    /// every `info` line with a score.
    fn go(
        &mut self,
        go: &str,
        stop: &AtomicBool,
        mut on_info: impl FnMut(&Analysis, u64, u64),
    ) -> Analysis {
        self.send(&format!("go {go}"));
        let mut stop_sent = false;
        let mut a = Analysis::default();
        loop {
            if !stop_sent && stop.load(Ordering::Relaxed) {
                self.send("stop");
                stop_sent = true;
            }
            let Some(line) = self.line() else {
                return a;
            };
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
                    // Only the main line (MultiPV 1) and exact scores.
                    if get("multipv").is_some_and(|m| m != 1)
                        || words.contains(&"lowerbound")
                        || words.contains(&"upperbound")
                    {
                        continue;
                    }
                    let score = words.iter().position(|&w| w == "score").and_then(|i| {
                        let v = words.get(i + 2)?.parse::<i32>().ok()?;
                        match *words.get(i + 1)? {
                            "cp" => Some(Score::Cp(v)),
                            "mate" => Some(Score::Mate(v)),
                            _ => None,
                        }
                    });
                    if score.is_some() {
                        a.score = score;
                        a.depth = get("depth").unwrap_or(0) as u32;
                        if let Some(i) = words.iter().position(|&w| w == "pv") {
                            a.pv = words[i + 1..].iter().map(|s| s.to_string()).collect();
                        }
                    }
                    if let Some(nps) = get("nps") {
                        on_info(&a, nps, get("nodes").unwrap_or(0));
                    }
                }
                Some(&"bestmove") => {
                    a.best = words
                        .get(1)
                        .filter(|m| **m != "(none)")
                        .map(|m| m.to_string());
                    if a.pv.first() != a.best.as_ref() {
                        a.pv = a.best.iter().cloned().collect();
                    }
                    return a;
                }
                _ => {}
            }
        }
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
        self.set_position(moves);
        let a = self.go(go, stop, |a, nps, nodes| {
            let mut st = stats.lock().unwrap();
            let old = st.and_then(|s| s.score);
            *st = Some(ExtStats {
                nps,
                depth: a.depth,
                nodes,
                score: a.score.or(old),
            });
        });
        a.best.and_then(|m| pos.parse_uci(&m))
    }

    /// Full-strength analysis of the position after `moves`.
    pub fn analyse(&mut self, moves: &[Move], go: &str, stop: &AtomicBool) -> Analysis {
        self.set_position(moves);
        self.go(go, stop, |_, _, _| {})
    }
}

impl Drop for UciEngine {
    fn drop(&mut self) {
        match &mut self.link {
            #[cfg(feature = "stockfish")]
            // The embedded engine lives on: just make sure it is idle.
            Link::Embedded(e) => {
                e.send("stop");
                e.send("isready");
                while let Some(l) = e.recv_timeout(std::time::Duration::from_secs(5)) {
                    if l.starts_with("readyok") {
                        break;
                    }
                }
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            Link::Process { child, stdin, .. } => {
                use std::io::Write;
                let _ = writeln!(stdin, "quit");
                let _ = stdin.flush();
                let _ = child.wait();
            }
            Link::None => {}
        }
    }
}

/// Shared handle used by the app's background thinking thread.
pub type SharedEngine = Arc<Mutex<Option<UciEngine>>>;
