//! Client for FICS, the Free Internet Chess Server (freechess.org).
//!
//! - `timeseal`: an original implementation of the Timeseal 2 protocol, which
//!   lets the server charge each player only for their own thinking time (the
//!   network lag is not taken from the clocks).
//! - `Connection`: the TCP link, on background threads (never blocks the UI).
//! - `Session`: logs in, turns the server's text into data (boards in
//!   "style 12", seeks, offers, game lists, history, chat...) and keeps track
//!   of the commands sent in "block mode" so each answer is matched to its
//!   request. It is pure text processing, tested without a network.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_HOST: &str = "freechess.org";
pub const DEFAULT_PORT: u16 = 5000;

// ----- Timeseal --------------------------------------------------------------

pub mod timeseal {
    //! Timeseal 2. Every line sent to the server carries a local timestamp and
    //! is scrambled with a fixed key; the server regularly sends a ping marker
    //! that the client answers right away, so it can measure the lag.

    const KEY: &[u8; 50] = b"Timestamp (FICS) v1.0 - programmed by Henrik Gram.";

    /// The first line sent after connecting.
    pub fn hello() -> String {
        format!(
            "TIMESEAL2|mychess|MyChess {} ({})|",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS
        )
    }

    /// Milliseconds on a wrapping local clock (only differences matter).
    pub fn timestamp() -> u64 {
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        (d.as_secs() % 10_000) * 1000 + u64::from(d.subsec_millis())
    }

    /// Encodes one line (without its newline) stamped with `ms`.
    pub fn encode(line: &[u8], ms: u64) -> Vec<u8> {
        let mut b: Vec<u8> = line.to_vec();
        b.push(0x18);
        b.extend_from_slice(ms.to_string().as_bytes());
        b.push(0x19);
        while !b.len().is_multiple_of(12) {
            b.push(b'1');
        }
        for block in b.chunks_mut(12) {
            block.swap(0, 11);
            block.swap(2, 9);
            block.swap(4, 7);
        }
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = ((*byte | 0x80) ^ KEY[i % KEY.len()]).wrapping_sub(32);
        }
        b.push(0x80);
        b.push(b'\n');
        b
    }

    /// The reverse of `encode` (used by the tests): the line and its
    /// timestamp.
    #[cfg(test)]
    pub fn decode(data: &[u8]) -> Option<(Vec<u8>, u64)> {
        let data = data.strip_suffix(b"\n").unwrap_or(data);
        let data = data.strip_suffix(&[0x80]).unwrap_or(data);
        if !data.len().is_multiple_of(12) {
            return None;
        }
        let mut b: Vec<u8> = data
            .iter()
            .enumerate()
            .map(|(i, &c)| (c.wrapping_add(32) ^ KEY[i % KEY.len()]) & 0x7f)
            .collect();
        for block in b.chunks_mut(12) {
            block.swap(0, 11);
            block.swap(2, 9);
            block.swap(4, 7);
        }
        let start = b.iter().position(|&c| c == 0x18)?;
        let end = b.iter().position(|&c| c == 0x19)?;
        let ms = std::str::from_utf8(&b[start + 1..end]).ok()?.parse().ok()?;
        b.truncate(start);
        Some((b, ms))
    }

    /// Answer to a ping (sent encoded).
    pub const PING_REPLY: &[u8] = b"\x029";

    /// Removes the server's ping markers from the incoming bytes, across
    /// reads, and counts them.
    #[derive(Default)]
    pub struct PingFilter {
        pending: Vec<u8>,
    }

    const MARKERS: [&[u8]; 2] = [b"[G]\0", b"[G]\n\r"];

    impl PingFilter {
        /// Returns the bytes to show and the number of pings to answer.
        pub fn feed(&mut self, data: &[u8]) -> (Vec<u8>, usize) {
            let mut buf = std::mem::take(&mut self.pending);
            buf.extend_from_slice(data);
            let mut out = Vec::with_capacity(buf.len());
            let mut pings = 0;
            let mut i = 0;
            'scan: while i < buf.len() {
                if buf[i] == b'[' {
                    for m in MARKERS {
                        let rest = &buf[i..];
                        if rest.starts_with(m) {
                            pings += 1;
                            i += m.len();
                            continue 'scan;
                        }
                        if m.starts_with(rest) {
                            // Maybe a marker cut by the read: wait for more.
                            self.pending = rest.to_vec();
                            return (out, pings);
                        }
                    }
                }
                out.push(buf[i]);
                i += 1;
            }
            (out, pings)
        }
    }
}

// ----- connection --------------------------------------------------------------

/// What the network threads report.
pub enum NetEvent {
    Connected,
    Text(String),
    Closed(String),
}

/// A TCP link to the server. Reading happens on a background thread; writing
/// is quick and done from the caller.
pub struct Connection {
    stream: Arc<Mutex<Option<TcpStream>>>,
    timeseal: bool,
    pub events: Receiver<NetEvent>,
}

impl Connection {
    pub fn open(host: &str, port: u16, timeseal: bool) -> Connection {
        let (tx, rx) = mpsc::channel();
        let stream: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let shared = stream.clone();
        let host = host.to_string();
        std::thread::spawn(move || run_reader(host, port, timeseal, shared, tx));
        Connection {
            stream,
            timeseal,
            events: rx,
        }
    }

    /// Sends one command line.
    pub fn send_line(&self, line: &str) -> bool {
        let mut guard = self.stream.lock().unwrap();
        let Some(s) = guard.as_mut() else {
            return false;
        };
        let line = ascii_line(line);
        let bytes = if self.timeseal {
            timeseal::encode(line.as_bytes(), timeseal::timestamp())
        } else {
            format!("{line}\n").into_bytes()
        };
        s.write_all(&bytes).is_ok()
    }

    pub fn close(&self) {
        if let Some(s) = self.stream.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

/// The server only takes ASCII: accents are dropped ("é" -> "e"), other
/// characters become '?'.
pub fn ascii_line(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_ascii() => c,
            'à' | 'â' | 'ä' | 'á' => 'a',
            'À' | 'Â' | 'Ä' | 'Á' => 'A',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'î' | 'ï' | 'í' => 'i',
            'Î' | 'Ï' => 'I',
            'ô' | 'ö' | 'ó' => 'o',
            'Ô' | 'Ö' => 'O',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'Ù' | 'Û' | 'Ü' => 'U',
            'ç' => 'c',
            'Ç' => 'C',
            'ñ' => 'n',
            '’' | '‘' => '\'',
            '“' | '”' | '«' | '»' => '"',
            '–' | '—' => '-',
            '…' => '.',
            _ => '?',
        })
        .collect()
}

fn run_reader(
    host: String,
    port: u16,
    timeseal: bool,
    shared: Arc<Mutex<Option<TcpStream>>>,
    tx: Sender<NetEvent>,
) {
    let addrs = match (host.as_str(), port).to_socket_addrs() {
        Ok(a) => a.collect::<Vec<_>>(),
        Err(e) => {
            let _ = tx.send(NetEvent::Closed(tr!("Serveur introuvable ({e})", e)));
            return;
        }
    };
    let mut stream = None;
    let mut last_err = String::from(tr("aucune adresse"));
    for a in addrs {
        match TcpStream::connect_timeout(&a, Duration::from_secs(10)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    let Some(mut reader) = stream else {
        let _ = tx.send(NetEvent::Closed(tr!(
            "Connexion impossible ({last_err})",
            last_err
        )));
        return;
    };
    let _ = reader.set_nodelay(true);
    let Ok(writer) = reader.try_clone() else {
        let _ = tx.send(NetEvent::Closed(tr("Connexion impossible").into()));
        return;
    };
    *shared.lock().unwrap() = Some(writer);
    if timeseal {
        let hello = timeseal::encode(timeseal::hello().as_bytes(), timeseal::timestamp());
        if let Some(s) = shared.lock().unwrap().as_mut() {
            let _ = s.write_all(&hello);
        }
    }
    let _ = tx.send(NetEvent::Connected);
    let mut filter = timeseal::PingFilter::default();
    let mut buf = [0u8; 16 * 1024];
    let mut utf8_tail: Vec<u8> = Vec::new();
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => {
                let _ = tx.send(NetEvent::Closed(
                    tr("Connexion fermée par le serveur").into(),
                ));
                break;
            }
            Ok(n) => n,
            Err(e) => {
                let msg = if shared.lock().unwrap().is_none() {
                    tr("Déconnecté").to_string()
                } else {
                    tr!("Connexion perdue ({e})", e)
                };
                let _ = tx.send(NetEvent::Closed(msg));
                break;
            }
        };
        let (data, pings) = if timeseal {
            filter.feed(&buf[..n])
        } else {
            (buf[..n].to_vec(), 0)
        };
        for _ in 0..pings {
            if let Some(s) = shared.lock().unwrap().as_mut() {
                let _ = s.write_all(&timeseal::encode(
                    timeseal::PING_REPLY,
                    timeseal::timestamp(),
                ));
            }
        }
        utf8_tail.extend_from_slice(&data);
        // Keep an incomplete UTF-8 sequence for the next read.
        let cut = match std::str::from_utf8(&utf8_tail) {
            Ok(_) => utf8_tail.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => utf8_tail.len(),
        };
        let text = String::from_utf8_lossy(&utf8_tail[..cut]).into_owned();
        utf8_tail.drain(..cut);
        if !text.is_empty() && tx.send(NetEvent::Text(text)).is_err() {
            break;
        }
    }
    shared.lock().unwrap().take();
}

// ----- data ------------------------------------------------------------------

/// A board in "style 12", the format the server uses for every position of
/// a game that is played, observed or examined.
#[derive(Clone, Debug, PartialEq)]
pub struct Style12 {
    /// Ranks 8 to 1, files a to h; '-' for an empty square.
    pub ranks: [String; 8],
    pub white_to_move: bool,
    /// File (0-7) of a pawn that just moved two squares.
    pub double_push: Option<u8>,
    pub castle: [bool; 4],
    pub irreversible: u32,
    pub game: u32,
    pub white: String,
    pub black: String,
    /// -3 isolated position, -2 observing an examined game, 2 examiner,
    /// -1 playing (opponent to move), 1 playing (my move), 0 observing.
    pub relation: i32,
    pub base_min: u32,
    pub inc_secs: u32,
    /// Clocks, in milliseconds.
    pub white_ms: i64,
    pub black_ms: i64,
    /// Number of the move about to be played.
    pub move_number: u32,
    /// Last move in coordinates ("P/e2-e4", "o-o") and in SAN ("e4").
    pub last_verbose: String,
    pub last_time: String,
    pub last_san: String,
    pub flip: bool,
    pub ticking: bool,
    pub lag_ms: i64,
}

impl Style12 {
    pub fn parse(line: &str) -> Option<Style12> {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 31 || f[0] != "<12>" {
            return None;
        }
        let num = |s: &str| s.parse::<i64>().ok();
        let ranks: [String; 8] = std::array::from_fn(|i| f[1 + i].to_string());
        if ranks.iter().any(|r| r.chars().count() != 8) {
            return None;
        }
        let dp = num(f[10])?;
        Some(Style12 {
            ranks,
            white_to_move: f[9] == "W",
            double_push: (0..8).contains(&dp).then_some(dp as u8),
            castle: [f[11] == "1", f[12] == "1", f[13] == "1", f[14] == "1"],
            irreversible: num(f[15])? as u32,
            game: num(f[16])? as u32,
            white: f[17].to_string(),
            black: f[18].to_string(),
            relation: num(f[19])? as i32,
            base_min: num(f[20])? as u32,
            inc_secs: num(f[21])? as u32,
            white_ms: num(f[24])?,
            black_ms: num(f[25])?,
            move_number: num(f[26])? as u32,
            last_verbose: f[27].to_string(),
            last_time: f[28].to_string(),
            last_san: f[29].to_string(),
            flip: f[30] == "1",
            ticking: f.get(31).is_none_or(|s| *s == "1"),
            lag_ms: f.get(32).and_then(|s| num(s)).unwrap_or(0),
        })
    }

    /// The position in FEN.
    pub fn fen(&self) -> String {
        let mut board = String::new();
        for (i, r) in self.ranks.iter().enumerate() {
            if i > 0 {
                board.push('/');
            }
            let mut empty = 0;
            for c in r.chars() {
                if c == '-' {
                    empty += 1;
                } else {
                    if empty > 0 {
                        board.push_str(&empty.to_string());
                        empty = 0;
                    }
                    board.push(c);
                }
            }
            if empty > 0 {
                board.push_str(&empty.to_string());
            }
        }
        let mut castle = String::new();
        for (on, c) in self.castle.iter().zip(['K', 'Q', 'k', 'q']) {
            if *on {
                castle.push(c);
            }
        }
        if castle.is_empty() {
            castle.push('-');
        }
        let ep = match self.double_push {
            Some(f) => format!(
                "{}{}",
                (b'a' + f) as char,
                if self.white_to_move { 6 } else { 3 }
            ),
            None => "-".to_string(),
        };
        format!(
            "{board} {} {castle} {ep} {} {}",
            if self.white_to_move { "w" } else { "b" },
            self.irreversible,
            self.move_number.max(1)
        )
    }

    /// The piece letter (FEN style) on a square, file and rank from 0.
    pub fn piece_at(&self, file: u8, rank: u8) -> Option<char> {
        let c = self.ranks[7 - rank as usize].chars().nth(file as usize)?;
        (c != '-').then_some(c)
    }

    pub fn is_start(&self) -> bool {
        self.ranks
            == [
                "rnbqkbnr", "pppppppp", "--------", "--------", "--------", "--------", "PPPPPPPP",
                "RNBQKBNR",
            ]
            .map(String::from)
            && self.white_to_move
    }

    pub fn playing(&self) -> bool {
        self.relation == 1 || self.relation == -1
    }

    pub fn examining(&self) -> bool {
        self.relation == 2
    }
}

/// Kinds of games on FICS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameType {
    Lightning,
    Blitz,
    Standard,
    Untimed,
    /// Any variant (wild, crazyhouse, suicide...): not playable in MyChess.
    Variant,
}

impl GameType {
    pub fn from_name(s: &str) -> GameType {
        match s {
            "lightning" => GameType::Lightning,
            "blitz" => GameType::Blitz,
            "standard" => GameType::Standard,
            "untimed" => GameType::Untimed,
            _ => GameType::Variant,
        }
    }

    /// From the letter of game lists ("[ br  5   0]").
    pub fn from_letter(c: char) -> GameType {
        match c {
            'l' => GameType::Lightning,
            'b' => GameType::Blitz,
            's' => GameType::Standard,
            'u' => GameType::Untimed,
            _ => GameType::Variant,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GameType::Lightning => tr("éclair"),
            GameType::Blitz => tr("blitz"),
            GameType::Standard => tr("lente"),
            GameType::Untimed => tr("sans pendule"),
            GameType::Variant => tr("variante"),
        }
    }
}

/// Titles, from the hexadecimal flags of seeks.
pub fn titles_from_hex(hex: &str) -> String {
    let bits = u32::from_str_radix(hex, 16).unwrap_or(0);
    let mut out = Vec::new();
    for (bit, t) in [
        (0x1, "U"),
        (0x2, "C"),
        (0x4, "GM"),
        (0x8, "IM"),
        (0x10, "FM"),
        (0x20, "WGM"),
        (0x40, "WIM"),
        (0x80, "WFM"),
    ] {
        if bits & bit != 0 {
            out.push(t);
        }
    }
    out.join(" ")
}

/// A game offer on the seek list.
#[derive(Clone, Debug, PartialEq)]
pub struct Seek {
    pub id: u32,
    pub name: String,
    /// "GM", "C" (computer), "U" (unregistered)...
    pub titles: String,
    pub rating: u32,
    /// The rating is provisional ('P'), estimated ('E') or not known.
    pub rating_note: char,
    pub base_min: u32,
    pub inc_secs: u32,
    pub rated: bool,
    pub kind: GameType,
    /// The variant's name as given by the server ("blitz", "wild/fr"...).
    pub kind_name: String,
    /// 'W', 'B' or '?' (the color the seeker wants).
    pub color: char,
    pub range: (u32, u32),
    pub automatic: bool,
    pub formula: bool,
}

impl Seek {
    pub fn parse(line: &str) -> Option<Seek> {
        let mut it = line.split_whitespace();
        if it.next()? != "<s>" {
            return None;
        }
        let id = it.next()?.parse().ok()?;
        let mut kv = HashMap::new();
        for p in it {
            if let Some((k, v)) = p.split_once('=') {
                kv.insert(k, v);
            }
        }
        let rt = kv.get("rt").copied().unwrap_or("0");
        let note = rt
            .chars()
            .last()
            .filter(|c| !c.is_ascii_digit())
            .unwrap_or(' ');
        let rating = rt
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse()
            .unwrap_or(0);
        let (lo, hi) = kv
            .get("rr")
            .and_then(|r| r.split_once('-'))
            .map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(9999)))
            .unwrap_or((0, 9999));
        let kind_name = kv.get("tp").copied().unwrap_or("").to_string();
        Some(Seek {
            id,
            name: kv.get("w")?.to_string(),
            titles: titles_from_hex(kv.get("ti").copied().unwrap_or("0")),
            rating,
            rating_note: note,
            base_min: kv.get("t")?.parse().ok()?,
            inc_secs: kv.get("i")?.parse().ok()?,
            rated: kv.get("r") == Some(&"r"),
            kind: GameType::from_name(&kind_name),
            kind_name,
            color: kv.get("c").and_then(|c| c.chars().next()).unwrap_or('?'),
            range: (lo, hi),
            automatic: kv.get("a") != Some(&"f"),
            formula: kv.get("f") == Some(&"t"),
        })
    }

    pub fn is_computer(&self) -> bool {
        self.titles.split(' ').any(|t| t == "C" || t == "BOT")
    }
}

/// An offer between two players: a challenge, draw, takeback, abort...
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: u32,
    /// Sent by us (`<pt>`) or to us (`<pf>`).
    pub from_me: bool,
    pub who: String,
    /// "match", "draw", "abort", "takeback", "adjourn", "pause", "partner"...
    pub kind: String,
    pub params: String,
}

impl Offer {
    pub fn parse(line: &str) -> Option<Offer> {
        let (tag, rest) = line.split_once(' ')?;
        let from_me = match tag {
            "<pt>" => true,
            "<pf>" => false,
            _ => return None,
        };
        let mut it = rest.splitn(4, ' ');
        let id = it.next()?.parse().ok()?;
        let who = it.next()?.strip_prefix("w=")?.to_string();
        let kind = it.next()?.strip_prefix("t=")?.to_string();
        let params = it
            .next()
            .map(|p| p.strip_prefix("p=").unwrap_or(p).to_string())
            .unwrap_or_default();
        Some(Offer {
            id,
            from_me,
            who,
            kind,
            params,
        })
    }

    /// A French description, from our side.
    pub fn describe(&self) -> String {
        let what = match self.kind.as_str() {
            "match" => tr!("défi : {params}", params = self.params.trim()),
            "draw" => tr("nulle").to_string(),
            "abort" => tr("annuler la partie").to_string(),
            "takeback" => match self.params.trim().parse::<u32>() {
                Ok(n) if n > 1 => tr!("reprendre {n} demi-coups", n),
                _ => tr("reprendre le dernier coup").to_string(),
            },
            "adjourn" => tr("ajourner la partie").to_string(),
            "pause" => tr("mettre la partie en pause").to_string(),
            "unpause" => tr("reprendre la partie").to_string(),
            "switch" => tr("échanger les couleurs").to_string(),
            "simul" => tr("rejoindre une simultanée").to_string(),
            "partner" => tr("devenir partenaires (bughouse)").to_string(),
            "seek" => {
                return tr!(
                    "Recherche d'un adversaire : {params}",
                    params = self.params.trim()
                )
            }
            "claim" => {
                return tr!(
                    "{who} a quitté la partie : réclamer la victoire ?",
                    who = self.who
                )
            }
            other => other.to_string(),
        };
        if self.from_me {
            tr!("Vous proposez à {who} : {what}", who = self.who, what)
        } else {
            tr!("{who} propose : {what}", who = self.who, what)
        }
    }
}

/// A game in progress on the server (from `games`).
#[derive(Clone, Debug, PartialEq)]
pub struct GameEntry {
    pub id: u32,
    pub white: String,
    pub white_rating: String,
    pub black: String,
    pub black_rating: String,
    pub kind: GameType,
    pub rated: bool,
    pub private: bool,
    pub base_min: u32,
    pub inc_secs: u32,
    /// "2:15 - 3:01 (31-31) W: 12", or "examined".
    pub status: String,
    pub examined: bool,
}

/// Parses one line of `games`.
pub fn parse_game_line(line: &str) -> Option<GameEntry> {
    let t = line.trim();
    let (id_s, rest) = t.split_once(char::is_whitespace)?;
    let id: u32 = id_s.parse().ok()?;
    let rest = rest.trim_start();
    if let Some(r) = rest.strip_prefix('(') {
        // "(Exam. 2100 Bob 2100 Bob) [ uu 0 0] W: 1" or "(Setup ...)".
        let close = r.find(')')?;
        let inner: Vec<&str> = r[..close].split_whitespace().collect();
        if inner.len() < 5 {
            return None;
        }
        let (kind, rated, private, base, inc, after) = parse_bracket(&r[close + 1..])?;
        return Some(GameEntry {
            id,
            white_rating: inner[1].to_string(),
            white: inner[2].to_string(),
            black_rating: inner[3].to_string(),
            black: inner[4].to_string(),
            kind,
            rated,
            private,
            base_min: base,
            inc_secs: inc,
            status: after,
            examined: true,
        });
    }
    let open = rest.find('[')?;
    let head: Vec<&str> = rest[..open].split_whitespace().collect();
    if head.len() != 4 {
        return None;
    }
    let (kind, rated, private, base, inc, after) = parse_bracket(&rest[open..])?;
    Some(GameEntry {
        id,
        white_rating: head[0].to_string(),
        white: head[1].to_string(),
        black_rating: head[2].to_string(),
        black: head[3].to_string(),
        kind,
        rated,
        private,
        base_min: base,
        inc_secs: inc,
        status: after,
        examined: false,
    })
}

/// "[pbr  5   0] rest" -> (type, rated, private, base, inc, rest).
fn parse_bracket(s: &str) -> Option<(GameType, bool, bool, u32, u32, String)> {
    let s = s.trim_start();
    let s = s.strip_prefix('[')?;
    let close = s.find(']')?;
    let inner = &s[..close];
    let mut chars = inner.chars();
    let private = chars.next()? == 'p';
    let kind = GameType::from_letter(chars.next()?);
    let rated = chars.next()? == 'r';
    let nums: Vec<u32> = inner
        .get(3..)?
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    let (base, inc) = (*nums.first().unwrap_or(&0), *nums.get(1).unwrap_or(&0));
    Some((
        kind,
        rated,
        private,
        base,
        inc,
        s[close + 1..].trim().to_string(),
    ))
}

/// A finished game in a player's history (or a journal slot).
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    /// "12" for the history, "%03" for the journal: what `smoves` takes.
    pub slot: String,
    /// '+' won, '-' lost, '=' drawn (from the player's side), or the result
    /// ("1-0") for the journal.
    pub result: String,
    pub rating: String,
    /// 'W' or 'B': the player's color.
    pub color: char,
    pub opp_rating: String,
    pub opponent: String,
    pub kind: GameType,
    pub rated: bool,
    pub base_min: u32,
    pub inc_secs: u32,
    pub eco: String,
    /// "Res", "Mat", "Fla", "Agr", "Rep"...
    pub end: String,
    pub date: String,
}

impl HistoryEntry {
    pub fn end_label(&self) -> &'static str {
        match self.end.as_str() {
            "Res" => tr("abandon"),
            "Mat" => tr("mat"),
            "Fla" => tr("temps"),
            "Agr" => tr("nulle d'un commun accord"),
            "Rep" => tr("répétition"),
            "50" => tr("règle des 50 coups"),
            "Stm" => tr("pat"),
            "Dis" => tr("déconnexion"),
            "Abo" | "Adj" => tr("partie ajournée"),
            "NM" => tr("matériel insuffisant"),
            "TM" => tr("temps (matériel insuffisant)"),
            "WNM" | "BNM" => tr("temps, mat impossible"),
            _ => "",
        }
    }
}

/// Parses one line of `history`: " 12: + 1650 W 1580 Bob [ br  5   0] B20 Res Wed Nov 25, 10:12 PST 2026".
pub fn parse_history_line(line: &str) -> Option<HistoryEntry> {
    let t = line.trim();
    let (slot, rest) = t.split_once(':')?;
    let slot = slot.trim();
    if slot.is_empty() || !slot.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let open = rest.find('[')?;
    let head: Vec<&str> = rest[..open].split_whitespace().collect();
    if head.len() != 5 {
        return None;
    }
    let (kind, rated, _, base, inc, after) = parse_bracket(&rest[open..])?;
    let mut tail = after.split_whitespace();
    let eco = tail.next().unwrap_or("").to_string();
    let end = tail.next().unwrap_or("").to_string();
    let date = tail.collect::<Vec<_>>().join(" ");
    Some(HistoryEntry {
        slot: slot.to_string(),
        result: head[0].to_string(),
        rating: head[1].to_string(),
        color: head[2].chars().next().unwrap_or('W'),
        opp_rating: head[3].to_string(),
        opponent: head[4].to_string(),
        kind,
        rated,
        base_min: base,
        inc_secs: inc,
        eco,
        end,
        date,
    })
}

/// Parses one line of `journal`: "%01: Alice 1500 Bob 1600 [ br 5 0] C20 Res 1-0".
pub fn parse_journal_line(line: &str) -> Option<HistoryEntry> {
    let t = line.trim();
    let slot = t.get(..3).filter(|s| s.starts_with('%'))?;
    let rest = t.get(3..)?.strip_prefix(':')?;
    let open = rest.find('[')?;
    let head: Vec<&str> = rest[..open].split_whitespace().collect();
    if head.len() != 4 {
        return None;
    }
    let (kind, rated, _, base, inc, after) = parse_bracket(&rest[open..])?;
    let tail: Vec<&str> = after.split_whitespace().collect();
    Some(HistoryEntry {
        slot: slot.to_string(),
        result: tail.get(2).unwrap_or(&"*").to_string(),
        rating: head[1].to_string(),
        color: 'W',
        opp_rating: head[3].to_string(),
        opponent: format!("{} – {}", head[0], head[2]),
        kind,
        rated,
        base_min: base,
        inc_secs: inc,
        eco: tail.first().unwrap_or(&"").to_string(),
        end: tail.get(1).unwrap_or(&"").to_string(),
        date: String::new(),
    })
}

/// A move list from `moves` or `smoves`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoveList {
    pub game: String,
    pub white: String,
    pub black: String,
    pub white_rating: String,
    pub black_rating: String,
    pub header: String,
    pub sans: Vec<String>,
    pub result: String,
    pub reason: String,
    /// The game starts from another position than the usual one.
    pub custom_start: bool,
}

pub fn parse_move_list(body: &str) -> Option<MoveList> {
    let mut ml = MoveList::default();
    let mut found = false;
    for line in body.lines() {
        let t = line.trim();
        if let Some(r) = t.strip_prefix("Movelist for game ") {
            ml.game = r.trim_end_matches(':').to_string();
            found = true;
        } else if t.contains(" vs. ") && t.contains("---") && ml.white.is_empty() {
            // "Alice (1500) vs. Bob (1600) --- Wed Nov 25, ..."
            let names = t.split("---").next().unwrap_or("");
            if let Some((w, b)) = names.split_once(" vs. ") {
                let split = |s: &str| -> (String, String) {
                    let s = s.trim();
                    match s.split_once(" (") {
                        Some((n, r)) => (n.to_string(), r.trim_end_matches(')').to_string()),
                        None => (s.to_string(), String::new()),
                    }
                };
                (ml.white, ml.white_rating) = split(w);
                (ml.black, ml.black_rating) = split(b);
            }
        } else if t.contains("initial time") {
            ml.header = t.to_string();
            if t.contains("Loaded from") || t.contains("wild") {
                ml.custom_start = true;
            }
        } else if t.starts_with('{') {
            if let Some(close) = t.find('}') {
                ml.reason = t[1..close].to_string();
                ml.result = t[close + 1..].trim().to_string();
            }
        } else if let Some((n, rest)) = t.split_once('.') {
            if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
                for tok in rest.split_whitespace() {
                    if tok.starts_with('(') || tok.ends_with(')') || tok == "..." {
                        continue;
                    }
                    ml.sans.push(tok.to_string());
                }
            }
        }
    }
    found.then_some(ml)
}

/// The end of a game: "{Game 12 (Alice vs. Bob) Bob resigns} 1-0".
#[derive(Clone, Debug, PartialEq)]
pub struct GameEnd {
    pub game: u32,
    pub white: String,
    pub black: String,
    pub reason: String,
    /// "1-0", "0-1", "1/2-1/2" or "*" (aborted, adjourned).
    pub result: String,
}

/// Parses the "{Game N (A vs. B) text} result" lines. The second value is
/// true for the end of a game, false for its start ("Creating ...").
pub fn parse_game_notice(line: &str) -> Option<(GameEnd, bool)> {
    let r = line.trim().strip_prefix("{Game ")?;
    let (num, r) = r.split_once(' ')?;
    let game = num.parse().ok()?;
    let r = r.strip_prefix('(')?;
    let close = r.find(')')?;
    let (white, black) = r[..close].split_once(" vs. ")?;
    let r = &r[close + 1..];
    let end = r.rfind('}')?;
    let reason = r[..end].trim().to_string();
    let result = r[end + 1..].trim().to_string();
    let notice = GameEnd {
        game,
        white: white.to_string(),
        black: black.to_string(),
        reason,
        result: result.clone(),
    };
    let over = matches!(result.as_str(), "1-0" | "0-1" | "1/2-1/2" | "*");
    Some((notice, over))
}

/// French wording of the usual end-of-game reasons.
pub fn french_reason(reason: &str, white: &str, black: &str) -> String {
    let first = reason.split_whitespace().next().unwrap_or("");
    let r = reason.to_lowercase();
    if r.contains("resigns") {
        tr!("abandon de {first}", first)
    } else if r.contains("checkmated") {
        tr("échec et mat").to_string()
    } else if r.contains("forfeits on time") {
        if first == white {
            tr("temps écoulé pour les blancs").to_string()
        } else if first == black {
            tr("temps écoulé pour les noirs").to_string()
        } else {
            tr("temps écoulé").to_string()
        }
    } else if r.contains("ran out of time and") && r.contains("no material") {
        tr("temps écoulé, mat impossible").to_string()
    } else if r.contains("stalemate") {
        tr("pat").to_string()
    } else if r.contains("mutual agreement") {
        tr("d'un commun accord").to_string()
    } else if r.contains("repetition") {
        tr("triple répétition").to_string()
    } else if r.contains("50 move") {
        tr("règle des 50 coups").to_string()
    } else if r.contains("neither player has mating material") {
        tr("matériel insuffisant").to_string()
    } else if r.contains("aborted") {
        tr("partie annulée").to_string()
    } else if r.contains("adjourned") {
        tr("partie ajournée").to_string()
    } else if r.contains("forfeits by disconnection") {
        tr!("{first} s'est déconnecté", first)
    } else {
        reason.to_string()
    }
}

/// A chat message.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatMsg {
    /// "tell", "channel 53", "say", "kibitz", "whisper", "shout", "me" (sent).
    pub kind: String,
    pub from: String,
    pub text: String,
    /// Where an answer goes (a name or a channel number).
    pub reply_to: String,
}

/// Recognises the chat lines: tells, channel tells, says, kibitzes, shouts.
pub fn parse_chat(line: &str) -> Option<ChatMsg> {
    let name_end = |s: &str| {
        s.find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(s.len())
    };
    let t = line.trim_end();
    if let Some(r) = t.strip_prefix("--> ") {
        let n = name_end(r);
        return Some(ChatMsg {
            kind: "it".into(),
            from: r[..n].to_string(),
            text: r[n..].trim().to_string(),
            reply_to: String::new(),
        });
    }
    let n = name_end(t);
    if n == 0 {
        return None;
    }
    let name = &t[..n];
    let mut rest = &t[n..];
    // Titles: "(GM)(TD)"; a channel: "(53)"; a game: "[123]".
    let mut channel = None;
    while let Some(r) = rest.strip_prefix('(') {
        let close = r.find(')')?;
        let inner = &r[..close];
        if inner.chars().all(|c| c.is_ascii_digit()) && !inner.is_empty() {
            channel = Some(inner.to_string());
        } else if !inner.chars().all(|c| c.is_ascii_uppercase() || c == '*') {
            return None;
        }
        rest = &r[close + 1..];
    }
    if let Some(r) = rest.strip_prefix('[') {
        // "Bob(1650)[12] kibitzes:": the number was a rating, not a channel.
        let close = r.find(']')?;
        rest = &r[close + 1..];
        channel = None;
    }
    let msg = |kind: &str, text: &str, reply: &str| ChatMsg {
        kind: kind.to_string(),
        from: name.to_string(),
        text: text.trim().to_string(),
        reply_to: reply.to_string(),
    };
    if let Some(ch) = channel {
        let text = rest.strip_prefix(':')?;
        return Some(msg(&tr!("canal {ch}", ch), text, &ch));
    }
    for (pat, kind, reply) in [
        (" tells you:", "tell", name),
        (" says:", "say", name),
        (" kibitzes:", "kibitz", ""),
        (" whispers:", "whisper", ""),
        (" shouts:", "shout", ""),
        (" c-shouts:", "shout", ""),
    ] {
        if let Some(text) = rest.strip_prefix(pat) {
            return Some(msg(kind, text, reply));
        }
    }
    None
}

// ----- session -----------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ConnState {
    #[default]
    Disconnected,
    Connecting,
    LoggingIn,
    Online,
    Failed(String),
}

/// Who logs in.
#[derive(Clone, Debug)]
pub enum Login {
    Guest,
    Account { user: String, password: String },
}

/// What a block-mode request was for, to route its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    History(String),
    Journal(String),
    Finger(String),
    Games,
    /// A move list to load in the app (`smoves`, or `moves` of a game shown).
    MoveList,
    /// A command typed by the user or sent by a button: its answer goes to
    /// the console (and a toast).
    Plain,
}

/// Something the app has to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    LoggedIn(String),
    Board(Box<Style12>),
    GameStart(GameEnd),
    GameEnd(GameEnd),
    MoveList(MoveList),
    /// A short message to show (the answer to a command, a notification).
    Info(String),
    Chat(ChatMsg),
    /// Details of a game: rated, kind, ratings ("<g1>" lines).
    GameInfo {
        game: u32,
        rated: bool,
        kind: String,
        white_rating: String,
        black_rating: String,
    },
    /// The observed or examined game is no longer followed.
    StoppedFollowing(u32),
    Closed(String),
}

/// Maximum lines kept in the console.
const CONSOLE_MAX: usize = 600;
const CHAT_MAX: usize = 300;

/// What the "En ligne" tab shows of a server (FICS or Lichess): the same
/// lists for both, so the interface does not depend on the server.
#[derive(Default)]
pub struct Lobby {
    pub state: ConnState,
    /// Our handle (e.g. "GuestXYZW"), once logged in.
    pub me: String,
    pub guest: bool,
    pub seeks: BTreeMap<u32, Seek>,
    pub offers: Vec<Offer>,
    pub games: Vec<GameEntry>,
    pub games_loading: bool,
    /// History or journal shown: whose, which, entries.
    pub history: Option<(String, bool, Vec<HistoryEntry>)>,
    pub history_loading: bool,
    pub finger: Option<(String, String)>,
    pub console: VecDeque<String>,
    pub chat: VecDeque<ChatMsg>,
    pub unread_chat: usize,
}

impl Lobby {
    pub fn log(&mut self, line: String) {
        self.console.push_back(line);
        while self.console.len() > CONSOLE_MAX {
            self.console.pop_front();
        }
    }

    pub fn push_chat(&mut self, m: ChatMsg) {
        self.chat.push_back(m);
        while self.chat.len() > CHAT_MAX {
            self.chat.pop_front();
        }
    }
}

pub struct Session {
    lobby: Lobby,
    conn: Option<Connection>,
    login: Option<Login>,
    buf: String,
    block_mode: bool,
    next_id: u32,
    requests: HashMap<u32, Request>,
    /// Lines sent before the session was ready.
    queued: Vec<(String, Request)>,
    notices: Vec<Notice>,
}

impl std::ops::Deref for Session {
    type Target = Lobby;
    fn deref(&self) -> &Lobby {
        &self.lobby
    }
}

impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Lobby {
        &mut self.lobby
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    pub fn new() -> Session {
        Session {
            lobby: Lobby::default(),
            conn: None,
            login: None,
            buf: String::new(),
            block_mode: false,
            next_id: 1,
            requests: HashMap::new(),
            queued: Vec::new(),
            notices: Vec::new(),
        }
    }

    pub fn connect(&mut self, host: &str, port: u16, timeseal: bool, login: Login) {
        self.disconnect();
        let (console, chat) = (
            std::mem::take(&mut self.console),
            std::mem::take(&mut self.chat),
        );
        *self = Session::new();
        self.console = console;
        self.chat = chat;
        self.state = ConnState::Connecting;
        self.login = Some(login);
        self.log(tr!(
            "Connexion à {host}:{port}{timeseal}…",
            host,
            port,
            timeseal = if timeseal { " (timeseal)" } else { "" }
        ));
        self.conn = Some(Connection::open(host, port, timeseal));
    }

    pub fn disconnect(&mut self) {
        if let Some(c) = self.conn.take() {
            c.send_line("quit");
            c.close();
        }
        if matches!(
            self.state,
            ConnState::Online | ConnState::LoggingIn | ConnState::Connecting
        ) {
            self.state = ConnState::Disconnected;
        }
        self.seeks.clear();
        self.offers.clear();
        self.block_mode = false;
    }

    /// Reads what arrived and returns what the app must act on.
    pub fn poll(&mut self) -> Vec<Notice> {
        let mut texts = Vec::new();
        let mut closed = None;
        if let Some(c) = &self.conn {
            loop {
                match c.events.try_recv() {
                    Ok(NetEvent::Connected) => {
                        self.lobby.state = ConnState::LoggingIn;
                    }
                    Ok(NetEvent::Text(t)) => texts.push(t),
                    Ok(NetEvent::Closed(why)) => {
                        closed = Some(why);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed = Some(tr("Connexion perdue").into());
                        break;
                    }
                }
            }
        }
        for t in texts {
            self.feed(&t);
        }
        if let Some(why) = closed {
            self.conn = None;
            self.log(why.clone());
            self.state = match self.state {
                ConnState::Online | ConnState::Disconnected => ConnState::Disconnected,
                _ => ConnState::Failed(why.clone()),
            };
            self.seeks.clear();
            self.offers.clear();
            self.notices.push(Notice::Closed(why));
        }
        std::mem::take(&mut self.notices)
    }

    fn write_raw(&mut self, line: &str) {
        if let Some(c) = &self.conn {
            c.send_line(line);
        }
    }

    /// Sends a command; its answer is routed by `req`.
    pub fn send(&mut self, cmd: &str, req: Request) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return;
        }
        if self.state != ConnState::Online {
            self.queued.push((cmd.to_string(), req));
            return;
        }
        if req == Request::Plain && !cmd.starts_with("tell ") {
            self.log(format!("> {cmd}"));
        }
        if self.block_mode {
            let id = self.next_id;
            self.next_id = if self.next_id >= 9999 {
                1
            } else {
                self.next_id + 1
            };
            self.requests.insert(id, req);
            self.write_raw(&format!("{id} {cmd}"));
        } else {
            self.write_raw(cmd);
        }
    }

    pub fn command(&mut self, cmd: &str) {
        self.send(cmd, Request::Plain);
    }

    /// Feeds raw text from the server (also used by the tests).
    pub fn feed(&mut self, text: &str) {
        self.buf.push_str(&text.replace(['\r', '\x07'], ""));
        loop {
            let nl = self.buf.find('\n');
            let bs = self.buf.find('\u{15}');
            match (nl, bs) {
                (_, Some(b)) if nl.is_none_or(|n| b < n) => {
                    // A block: wait until it is complete.
                    let Some(end) = self.buf[b..].find('\u{17}').map(|e| b + e) else {
                        break;
                    };
                    let before = self.buf[..b].to_string();
                    let block = self.buf[b + 1..end].to_string();
                    self.buf.drain(..=end);
                    if !strip_prompt(&before).trim().is_empty() {
                        self.handle_line(&before);
                    }
                    self.handle_block(&block);
                }
                (Some(n), _) => {
                    let line: String = self.buf.drain(..=n).collect();
                    self.handle_line(line.trim_end_matches('\n'));
                }
                _ => break,
            }
        }
        // Prompts without a newline during the login.
        let rest = strip_prompt(&self.buf).trim_end().to_string();
        if rest.ends_with("login:") {
            self.buf.clear();
            let user = match &self.login {
                Some(Login::Account { user, .. }) => user.clone(),
                _ => "guest".to_string(),
            };
            self.log(format!("login: {user}"));
            self.write_raw(&user);
        } else if rest.ends_with("password:") {
            self.buf.clear();
            let pw = match &self.login {
                Some(Login::Account { password, .. }) => password.clone(),
                _ => String::new(),
            };
            self.log("password: ********".into());
            self.write_raw(&pw);
        } else if rest.contains("Press return to enter the server as") {
            self.buf.clear();
            self.log(rest);
            self.write_raw("");
        }
    }

    fn handle_block(&mut self, block: &str) {
        let mut parts = block.splitn(3, '\u{16}');
        let id: u32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
        let _code = parts.next();
        let body = parts.next().unwrap_or("").to_string();
        let req = self.requests.remove(&id).unwrap_or(Request::Plain);
        match req {
            Request::History(who) | Request::Journal(who) => {
                let journal = body.contains("Journal for");
                let entries: Vec<HistoryEntry> = body
                    .lines()
                    .filter_map(|l| {
                        if journal {
                            parse_journal_line(l)
                        } else {
                            parse_history_line(l)
                        }
                    })
                    .collect();
                self.history_loading = false;
                if entries.is_empty() {
                    let msg = first_line(&body);
                    if !msg.is_empty() {
                        self.notices.push(Notice::Info(msg));
                    }
                }
                let name = body
                    .lines()
                    .find_map(|l| {
                        l.trim()
                            .strip_prefix("History for ")
                            .or_else(|| l.trim().strip_prefix("Journal for "))
                            .map(|n| n.trim_end_matches(':').to_string())
                    })
                    .unwrap_or(who);
                self.history = Some((name, journal, entries));
            }
            Request::Finger(who) => {
                let text = body.trim_matches('\n').to_string();
                self.finger = Some((who, text));
            }
            Request::Games => {
                self.games_loading = false;
                self.games = body.lines().filter_map(parse_game_line).collect();
            }
            Request::MoveList => match parse_move_list(&body) {
                Some(ml) => self.notices.push(Notice::MoveList(ml)),
                None => {
                    let msg = first_line(&body);
                    self.log(msg.clone());
                    self.notices.push(Notice::Info(msg));
                }
            },
            Request::Plain => {
                let mut shown = Vec::new();
                for line in body.lines() {
                    if let Some(l) = self.handle_line_inner(line) {
                        shown.push(l);
                    }
                }
                if let Some(first) = shown.iter().find(|l| !l.trim().is_empty()) {
                    self.notices.push(Notice::Info(first.trim().to_string()));
                }
            }
        }
    }

    fn handle_line(&mut self, line: &str) {
        let _ = self.handle_line_inner(line);
    }

    /// Handles one line; returns it when it is plain text (for the console).
    fn handle_line_inner(&mut self, raw: &str) -> Option<String> {
        let line = strip_prompt(raw);
        if line.trim().is_empty() {
            return None;
        }
        let t = line.trim_start();
        if t.starts_with("<12>") {
            if let Some(s) = Style12::parse(t) {
                self.notices.push(Notice::Board(Box::new(s)));
            }
            return None;
        }
        if t.starts_with("<s> ") {
            if let Some(s) = Seek::parse(t) {
                self.seeks.insert(s.id, s);
            }
            return None;
        }
        if let Some(ids) = t.strip_prefix("<sr>") {
            for id in ids.split_whitespace().filter_map(|i| i.parse::<u32>().ok()) {
                self.seeks.remove(&id);
            }
            return None;
        }
        if t.starts_with("<sc>") {
            self.seeks.clear();
            return None;
        }
        if t.starts_with("<pf>") || t.starts_with("<pt>") {
            if let Some(o) = Offer::parse(t) {
                if !o.from_me {
                    self.notices.push(Notice::Info(o.describe()));
                }
                self.offers.retain(|x| x.id != o.id);
                self.offers.push(o);
            }
            return None;
        }
        if let Some(ids) = t.strip_prefix("<pr>") {
            for id in ids.split_whitespace().filter_map(|i| i.parse::<u32>().ok()) {
                self.offers.retain(|o| o.id != id);
            }
            return None;
        }
        if let Some(r) = t.strip_prefix("<g1> ") {
            let mut it = r.split_whitespace();
            if let Some(game) = it.next().and_then(|g| g.parse().ok()) {
                let kv: HashMap<&str, &str> = it.filter_map(|p| p.split_once('=')).collect();
                let (wr, br) = kv
                    .get("rt")
                    .and_then(|r| r.split_once(','))
                    .unwrap_or(("", ""));
                self.notices.push(Notice::GameInfo {
                    game,
                    rated: kv.get("r") == Some(&"1"),
                    kind: kv.get("t").unwrap_or(&"").to_string(),
                    white_rating: wr.to_string(),
                    black_rating: br.to_string(),
                });
            }
            return None;
        }
        if t.starts_with("<b1>") || t.starts_with("<d1>") {
            return None;
        }
        if t.starts_with("<") && t.chars().nth(3) == Some('>') {
            return None; // other interface lines
        }
        self.log(line.to_string());
        if let Some(name) = t
            .strip_prefix("**** Starting FICS session as ")
            .and_then(|r| r.strip_suffix("****"))
        {
            self.logged_in(name.trim());
            return None;
        }
        if t.starts_with("**** Invalid password") {
            self.state = ConnState::Failed(tr("Mot de passe incorrect").into());
            if let Some(c) = self.conn.take() {
                c.close();
            }
            return None;
        }
        if t.contains("Press return to enter the server as") {
            self.write_raw("");
            return None;
        }
        if t.contains("is not a registered name") {
            // The server lets unregistered names in for unrated games.
            self.notices.push(Notice::Info(
                tr("Ce pseudo n'est pas enregistré : connexion comme invité").into(),
            ));
            return None;
        }
        if let Some((g, over)) = parse_game_notice(t) {
            self.notices.push(if over {
                Notice::GameEnd(g)
            } else {
                Notice::GameStart(g)
            });
            return None;
        }
        if t.starts_with("Removing game ") || t.starts_with("You are no longer examining game") {
            let n = t
                .split_whitespace()
                .find_map(|w| w.trim_end_matches(['.', ':']).parse::<u32>().ok())
                .unwrap_or(0);
            self.notices.push(Notice::StoppedFollowing(n));
        }
        if let Some(c) = parse_chat(t) {
            if self.state == ConnState::Online {
                self.unread_chat += 1;
                self.chat.push_back(c.clone());
                while self.chat.len() > CHAT_MAX {
                    self.chat.pop_front();
                }
                self.notices.push(Notice::Chat(c));
                return None;
            }
        }
        Some(line.to_string())
    }

    fn logged_in(&mut self, name: &str) {
        // "GuestABCD(U)" -> "GuestABCD".
        let handle: String = name
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        self.guest = name.contains("(U)");
        self.me = handle.clone();
        self.state = ConnState::Online;
        // Interface settings: boards in style 12 with milliseconds, seeks and
        // offers as data lines, no line wrapping, one fixed prompt.
        for cmd in [
            "set style 12",
            "iset nowrap 1",
            "iset defprompt 1",
            "iset ms 1",
            "iset seekremove 1",
            "iset seekinfo 1",
            "iset showownseek 1",
            "iset pendinfo 1",
            "iset gameinfo 1",
            "set seek 0",
            "set bell 0",
            "set interface MyChess",
            "iset block 1",
        ] {
            self.write_raw(cmd);
        }
        self.block_mode = true;
        self.send("iset lock 1", Request::Plain);
        for (cmd, req) in std::mem::take(&mut self.queued) {
            self.send(&cmd, req);
        }
        self.notices.push(Notice::LoggedIn(handle));
    }

    // ----- commands used by the interface ------------------------------------

    pub fn refresh_games(&mut self) {
        self.games_loading = true;
        self.send("games", Request::Games);
    }

    pub fn load_history(&mut self, who: &str, journal: bool) {
        self.history_loading = true;
        let who = who.trim();
        if journal {
            self.send(&format!("journal {who}"), Request::Journal(who.to_string()));
        } else {
            self.send(&format!("history {who}"), Request::History(who.to_string()));
        }
    }

    pub fn load_finger(&mut self, who: &str) {
        let who = who.trim();
        self.send(&format!("finger {who}"), Request::Finger(who.to_string()));
    }

    /// The moves of a finished game (`smoves who slot`), to load in the app.
    pub fn fetch_moves(&mut self, who: &str, slot: &str) {
        self.send(&format!("smoves {who} {slot}"), Request::MoveList);
    }

    /// The moves so far of a game being observed.
    pub fn fetch_game_moves(&mut self, game: u32) {
        self.send(&format!("moves {game}"), Request::MoveList);
    }

    pub fn tell(&mut self, to: &str, text: &str) {
        let to = to.trim();
        let cmd = match to {
            "" => format!("say {text}"),
            "shout" => format!("shout {text}"),
            "kibitz" => format!("kibitz {text}"),
            "whisper" => format!("whisper {text}"),
            _ => format!("tell {to} {text}"),
        };
        self.send(&cmd, Request::Plain);
        let me = self.me.clone();
        self.chat.push_back(ChatMsg {
            kind: "me".into(),
            from: me,
            text: text.to_string(),
            reply_to: to.to_string(),
        });
    }
}

/// Removes the "fics% " prompts at the start of a line.
fn strip_prompt(mut s: &str) -> &str {
    loop {
        let t = s.trim_start_matches('\n');
        if let Some(r) = t.strip_prefix("fics% ") {
            s = r;
        } else if let Some(r) = t.strip_prefix("fics%") {
            s = r;
        } else {
            return t;
        }
    }
}

fn first_line(body: &str) -> String {
    body.lines()
        .map(|l| strip_prompt(l).trim())
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Our move in the notation FICS accepts: "e2e4", "e7e8=Q", "o-o".
pub fn move_command(m: chess_engine::Move) -> String {
    use chess_engine::{MoveKind, PieceKind};
    match m.kind {
        MoveKind::CastleKingside => "o-o".to_string(),
        MoveKind::CastleQueenside => "o-o-o".to_string(),
        _ => {
            let sq =
                |s: chess_engine::Square| format!("{}{}", (b'a' + s.file()) as char, s.rank() + 1);
            let mut s = format!("{}{}", sq(m.from), sq(m.to));
            if let Some(p) = m.promotion {
                s.push('=');
                s.push(match p {
                    PieceKind::Knight => 'N',
                    PieceKind::Bishop => 'B',
                    PieceKind::Rook => 'R',
                    _ => 'Q',
                });
            }
            s
        }
    }
}

/// Finds the legal move written in SAN (as FICS writes it) in `pos`.
pub fn san_to_move(pos: &chess_engine::Position, san: &str) -> Option<chess_engine::Move> {
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, '+' | '#' | '!' | '?' | '='))
            .collect::<String>()
            .replace('0', "O")
    };
    let want = clean(san);
    let legal = pos.legal_moves();
    legal
        .iter()
        .copied()
        .find(|&m| clean(&chess_engine::game::to_san(pos, m, &legal)) == want)
}

/// True when `pos` shows the same pieces and side to move as `s`.
pub fn same_board(pos: &chess_engine::Position, s: &Style12) -> bool {
    use chess_engine::{Color, Square};
    if (pos.side_to_move() == Color::White) != s.white_to_move {
        return false;
    }
    for rank in 0..8u8 {
        for file in 0..8u8 {
            let ours = pos
                .piece_at(Square::new(file, rank))
                .map(|p| p.to_fen_char());
            if ours != s.piece_at(file, rank) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const START12: &str = "<12> rnbqkbnr pppppppp -------- -------- ----P--- -------- PPPP-PPP RNBQKBNR B 4 1 1 1 1 0 7 Newton Einstein 1 2 12 39 39 119000 122000 1 P/e2-e4 (0:06.000) e4 1 1 0";

    #[test]
    fn timeseal_round_trip() {
        for line in [
            "",
            "e2e4",
            "tell 53 bonjour a tous",
            "a much longer line of text here",
        ] {
            let enc = timeseal::encode(line.as_bytes(), 123_456);
            assert_eq!(*enc.last().unwrap(), b'\n');
            assert_eq!(enc[enc.len() - 2], 0x80);
            assert_eq!((enc.len() - 2) % 12, 0);
            let (dec, ms) = timeseal::decode(&enc).unwrap();
            assert_eq!(dec, line.as_bytes());
            assert_eq!(ms, 123_456);
        }
    }

    #[test]
    fn timeseal_known_bytes() {
        // First block of "e2e4" stamped 0: "e2e4\x180\x191111..." after the
        // swaps, then each byte (b | 0x80) ^ key - 32.
        let enc = timeseal::encode(b"e2e4", 0);
        let key = b"Timestamp (FICS) v1.0 - programmed by Henrik Gram.";
        let mut plain = *b"e2e4\x180\x19111111";
        plain.swap(0, 11);
        plain.swap(2, 9);
        plain.swap(4, 7);
        for i in 0..12 {
            assert_eq!(enc[i], ((plain[i] | 0x80) ^ key[i]).wrapping_sub(32));
        }
    }

    #[test]
    fn ping_filter_across_reads() {
        let mut f = timeseal::PingFilter::default();
        let (a, n1) = f.feed(b"hello [G");
        let (b, n2) = f.feed(b"]\0world [x] [G]\n\r!");
        assert_eq!(n1 + n2, 2);
        let all = [a, b].concat();
        assert_eq!(all, b"hello world [x] !");
    }

    #[test]
    fn style12() {
        let s = Style12::parse(START12).unwrap();
        assert!(!s.white_to_move);
        assert_eq!(s.double_push, Some(4));
        assert_eq!(s.game, 7);
        assert_eq!(s.relation, 1);
        assert_eq!(s.white_ms, 119000);
        assert_eq!(s.last_san, "e4");
        assert_eq!(
            s.fen(),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1"
        );
        let pos = chess_engine::Position::from_fen(&s.fen()).unwrap();
        assert!(same_board(&pos, &s));
        assert_eq!(s.piece_at(4, 3), Some('P'));
    }

    #[test]
    fn seeks() {
        let s = Seek::parse(
            "<s> 23 w=Alice ti=02 rt=1850E t=5 i=2 r=r tp=blitz c=W rr=1500-2000 a=t f=f",
        )
        .unwrap();
        assert_eq!(s.id, 23);
        assert_eq!(s.name, "Alice");
        assert!(s.is_computer());
        assert_eq!(s.rating, 1850);
        assert_eq!(s.rating_note, 'E');
        assert_eq!((s.base_min, s.inc_secs), (5, 2));
        assert!(s.rated);
        assert_eq!(s.kind, GameType::Blitz);
        assert_eq!(s.range, (1500, 2000));
        let mut sess = Session::new();
        sess.feed("<s> 23 w=Alice ti=02 rt=1850E t=5 i=2 r=r tp=blitz c=W rr=1500-2000 a=t f=f\n\rfics% <s> 24 w=Bob ti=00 rt=0P t=1 i=0 r=u tp=wild/fr c=? rr=0-9999 a=t f=f\n");
        assert_eq!(sess.seeks.len(), 2);
        assert_eq!(sess.seeks[&24].kind, GameType::Variant);
        sess.feed("<sr> 23\n");
        assert_eq!(sess.seeks.len(), 1);
        sess.feed("<sc>\n");
        assert!(sess.seeks.is_empty());
    }

    #[test]
    fn offers() {
        let o = Offer::parse("<pf> 39 w=GuestDVXV t=match p=GuestDVXV (----) [black] GuestNXMP (----) unrated blitz 2 12").unwrap();
        assert_eq!(o.id, 39);
        assert!(!o.from_me);
        assert_eq!(o.kind, "match");
        assert!(o.params.contains("unrated blitz 2 12"));
        let d = Offer::parse("<pf> 40 w=Bob t=draw p=#").unwrap();
        assert_eq!(d.describe(), "Bob propose : nulle");
        let mut sess = Session::new();
        sess.feed("<pf> 40 w=Bob t=draw p=#\n<pt> 41 w=Bob t=abort p=#\n");
        assert_eq!(sess.offers.len(), 2);
        sess.feed("<pr> 40\n");
        assert_eq!(sess.offers.len(), 1);
        assert!(sess.offers[0].from_me);
    }

    #[test]
    fn game_lines() {
        let g = parse_game_line(
            "  2 1897 Foo         1937 Bar         [ br  3   0]   2:27 -  2:31 (31-31) B:  9",
        )
        .unwrap();
        assert_eq!(g.id, 2);
        assert_eq!(g.white, "Foo");
        assert_eq!(g.black_rating, "1937");
        assert_eq!(g.kind, GameType::Blitz);
        assert!(g.rated);
        assert_eq!((g.base_min, g.inc_secs), (3, 0));
        assert!(g.status.starts_with("2:27"));
        let g = parse_game_line(
            " 81 ++++ GuestA      ++++ GuestB      [pbu  2  12]   2:34 -  2:21 (39-39) W:  3",
        )
        .unwrap();
        assert!(g.private && !g.rated);
        let e = parse_game_line("  5 (Exam. 2100 Bob         2100 Bob        ) [ uu  0   0] W:  1")
            .unwrap();
        assert!(e.examined);
        assert_eq!(e.white, "Bob");
        assert!(parse_game_line("  134 games displayed.").is_none());
    }

    #[test]
    fn history_lines() {
        let h = parse_history_line(
            " 12: + 1650 W 1580 Bob             [ br  5   0] B20 Res Wed Nov 25, 10:12 PST 2026",
        )
        .unwrap();
        assert_eq!(h.slot, "12");
        assert_eq!(h.result, "+");
        assert_eq!(h.color, 'W');
        assert_eq!(h.opponent, "Bob");
        assert_eq!(h.eco, "B20");
        assert_eq!(h.end, "Res");
        assert!(h.date.starts_with("Wed Nov 25"));
        assert!(parse_history_line("History for Alice:").is_none());
        let j = parse_journal_line("%01: Alice 1500 Bob 1600 [ br  5   0] C20 Res 1-0").unwrap();
        assert_eq!(j.slot, "%01");
        assert_eq!(j.result, "1-0");
    }

    #[test]
    fn blocks_route_answers() {
        let mut sess = Session::new();
        sess.state = ConnState::Online;
        sess.block_mode = true;
        sess.send("history Alice", Request::History("Alice".into()));
        let id = sess.next_id - 1;
        let body = "\nHistory for Alice:\n                  Opponent      Type         ECO End Date\n 0: - 1450 B 1520 Bar           [ br  5   0] B01 Mat Wed Dec  9, 12:30 PST 2026\n 1: = 1450 W 1520 Bar           [ lr  1   0] A00 Rep Wed Dec  9, 12:40 PST 2026\n";
        sess.feed(&format!("\u{15}{id}\u{16}51\u{16}{body}\u{17}\n\rfics% "));
        let (who, journal, entries) = sess.history.clone().unwrap();
        assert_eq!(who, "Alice");
        assert!(!journal);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].kind, GameType::Lightning);
        // A block split across reads, with a board inside it.
        sess.send("e4", Request::Plain);
        let id = sess.next_id - 1;
        sess.feed(&format!("\u{15}{id}\u{16}1\u{16}\n{START12}"));
        assert!(sess.poll().is_empty());
        sess.feed("\n\u{17}");
        let n = sess.poll();
        assert!(matches!(n.first(), Some(Notice::Board(_))));
    }

    #[test]
    fn move_lists() {
        let body = "\nMovelist for game 45:\n\nAlice (1500) vs. Bob (1600) --- Wed Dec  9, 12:30 PST 2026\nRated blitz match, initial time: 5 minutes, increment: 0 seconds.\n\nMove  Alice                   Bob\n----  ---------------------   ---------------------\n  1.  e4      (0:00.000)      e5      (0:00.000)\n  2.  Nf3     (0:02.123)      Nc6     (0:01.456)\n  3.  Bb5     (0:01.000)\n      {Bob resigns} 1-0\n";
        let ml = parse_move_list(body).unwrap();
        assert_eq!(ml.game, "45");
        assert_eq!(ml.white, "Alice");
        assert_eq!(ml.black_rating, "1600");
        assert_eq!(ml.sans, ["e4", "e5", "Nf3", "Nc6", "Bb5"]);
        assert_eq!(ml.result, "1-0");
        assert_eq!(ml.reason, "Bob resigns");
        let mut pos = chess_engine::Position::start();
        for san in &ml.sans {
            let m = san_to_move(&pos, san).unwrap();
            pos = pos.make_move(m);
        }
    }

    #[test]
    fn notices_and_chat() {
        let (g, over) = parse_game_notice("{Game 12 (Alice vs. Bob) Bob resigns} 1-0").unwrap();
        assert!(over);
        assert_eq!(g.game, 12);
        assert_eq!(g.black, "Bob");
        assert_eq!(
            french_reason(&g.reason, &g.white, &g.black),
            "abandon de Bob"
        );
        let (_, over) =
            parse_game_notice("{Game 12 (Alice vs. Bob) Creating rated blitz match.}").unwrap();
        assert!(!over);
        let c = parse_chat("Alice(GM)(TD) tells you: salut").unwrap();
        assert_eq!(
            (c.kind.as_str(), c.from.as_str(), c.text.as_str()),
            ("tell", "Alice", "salut")
        );
        let c = parse_chat("Bob(53): hello all").unwrap();
        assert_eq!(c.kind, "canal 53");
        assert_eq!(c.reply_to, "53");
        let c = parse_chat("Bob(1650)[12] kibitzes: nice").unwrap();
        assert_eq!(c.kind, "kibitz");
        let c = parse_chat("Carol says: gg").unwrap();
        assert_eq!(c.kind, "say");
        assert!(parse_chat("Creating: Alice (1500) Bob (1600) rated blitz 5 0").is_none());
        assert!(parse_chat("You are now observing game 12.").is_none());
    }

    #[test]
    fn login_flow() {
        let mut sess = Session::new();
        sess.login = Some(Login::Guest);
        sess.state = ConnState::LoggingIn;
        sess.feed("Welcome\n\rlogin: ");
        sess.feed("\n\rPress return to enter the server as \"GuestABCD\":\n\r");
        sess.feed("**** Starting FICS session as GuestABCD(U) ****\n\rfics% ");
        assert_eq!(sess.state, ConnState::Online);
        assert_eq!(sess.me, "GuestABCD");
        assert!(sess.guest);
        assert!(sess
            .poll()
            .iter()
            .any(|n| matches!(n, Notice::LoggedIn(m) if m == "GuestABCD")));
    }

    #[test]
    fn moves_for_fics() {
        let pos = chess_engine::Position::start();
        let m = pos.parse_uci("g1f3").unwrap();
        assert_eq!(move_command(m), "g1f3");
        let p = chess_engine::Position::from_fen("8/4P3/8/8/8/8/k7/4K3 w - - 0 1").unwrap();
        let m = p.parse_uci("e7e8n").unwrap();
        assert_eq!(move_command(m), "e7e8=N");
        let c = chess_engine::Position::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        assert_eq!(move_command(c.parse_uci("e1g1").unwrap()), "o-o");
        assert_eq!(move_command(c.parse_uci("e1c1").unwrap()), "o-o-o");
    }
}
