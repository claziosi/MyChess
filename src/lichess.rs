//! Online play on Lichess (lichess.org), through its HTTP API.
//!
//! - Login with a personal access token, or OAuth (PKCE) in the browser on
//!   desktop systems. The app never sees the Lichess password.
//! - Board API when you play yourself, Bot API on a BOT account (MyChess
//!   plays for it, like a computer account on FICS).
//! - Incoming challenges (filtered like FICS seeks), public seeks, direct
//!   challenges, games against the Lichess AI, our games in progress and
//!   Lichess TV to observe, game history and player cards, game chat and
//!   messages, and a console for raw API calls.
//!
//! The session fills the same [`Lobby`] and sends the same [`Notice`]s as
//! the FICS one, so the interface and the game logic are shared.

use crate::fics::{
    ChatMsg, ConnState, GameEnd, GameEntry, GameType, HistoryEntry, Lobby, MoveList, Notice, Offer,
    Seek, Style12,
};
use crate::i18n::{n_, tr};
use chess_engine::{Color, Move, Position};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const DEFAULT_URL: &str = "https://lichess.org";
/// OAuth client id: Lichess needs no registration, any id names the app.
pub const CLIENT_ID: &str = "mychess";
/// Rights asked for: play (Board and Bot API), challenges, messages.
pub const SCOPES: &str = "board:play bot:play challenge:read challenge:write msg:write";

/// Ids of the offers about the game on the board (challenges use their own
/// numbers, which stay far below).
const OFFER_DRAW: u32 = 1_000_001;
const OFFER_TAKEBACK: u32 = 1_000_002;
const OFFER_CLAIM: u32 = 1_000_003;
const OFFER_SEEK: u32 = 1_000_004;

/// The server: lichess.org, or MYCHESS_LICHESS_URL (a local test server
/// while developing, e.g. http://127.0.0.1:8088).
pub fn base_url() -> String {
    std::env::var("MYCHESS_LICHESS_URL")
        .ok()
        .map(|u| u.trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| DEFAULT_URL.to_string())
}

/// The page where a personal token with the right scopes is created.
pub fn token_page() -> String {
    let scopes: String = SCOPES
        .split(' ')
        .map(|s| format!("scopes[]={s}&"))
        .collect();
    format!(
        "{}/account/oauth/token/create?{scopes}description=MyChess",
        base_url()
    )
}

/// OAuth in the browser: only where the app can open one and receive the
/// answer on this computer.
pub const OAUTH_AVAILABLE: bool = cfg!(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
));

/// Opens a web page in the system's browser (desktop systems).
pub fn open_url(url: &str) -> bool {
    use std::process::Command;
    let r = if cfg!(target_os = "macos") {
        Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
    } else if cfg!(target_os = "linux") {
        Command::new("xdg-open").arg(url).spawn()
    } else {
        return false;
    };
    r.is_ok()
}

// ----- small helpers -------------------------------------------------------------

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn n(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .unwrap_or(0)
}

/// Percent-encoding for URLs and forms.
pub fn enc(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn dec(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&text[i + 1..i + 3], 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Base64 without padding, URL alphabet (OAuth PKCE).
fn base64url(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let v = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        let k = chunk.len() + 1;
        for i in 0..k {
            out.push(A[((v >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn random_bytes(n: usize) -> Vec<u8> {
    use ring::rand::SecureRandom;
    let mut v = vec![0u8; n];
    if ring::rand::SystemRandom::new().fill(&mut v).is_err() {
        // Never expected; still unpredictable enough for a one-off state.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for (i, b) in v.iter_mut().enumerate() {
            *b = (t >> ((i % 16) * 8)) as u8 ^ (i as u8).wrapping_mul(97);
        }
    }
    v
}

/// Name of a Lichess speed, in the current language.
pub fn speed_label(speed: &str) -> &'static str {
    match speed {
        "ultraBullet" => tr("ultrabullet"),
        "bullet" => tr("bullet"),
        "blitz" => tr("blitz"),
        "rapid" => tr("rapide"),
        "classical" => tr("classique"),
        "correspondence" => tr("correspondance"),
        _ => "",
    }
}

/// Standard chess (also from a given position) is what MyChess plays.
fn playable_variant(variant: &str) -> bool {
    matches!(variant, "" | "standard" | "fromPosition")
}

/// The FICS-like kind of a Lichess game, for the shared filters.
pub fn game_type(speed: &str, variant: &str) -> GameType {
    if !playable_variant(variant) {
        return GameType::Variant;
    }
    match speed {
        "ultraBullet" | "bullet" => GameType::Lightning,
        "blitz" => GameType::Blitz,
        "correspondence" => GameType::Untimed,
        _ => GameType::Standard,
    }
}

/// The variant key of a game or challenge ("standard", "chess960"...).
fn variant_key(v: &Value) -> String {
    match &v["variant"] {
        Value::String(k) => k.clone(),
        o => s(&o["key"]),
    }
}

/// A player's name in games ("user"/"name", the AI level, or anonymous).
fn player_name(p: &Value) -> String {
    let name = s(&p["user"]["name"]);
    if !name.is_empty() {
        return name;
    }
    let name = s(&p["name"]);
    if !name.is_empty() {
        return name;
    }
    let ai = n(&p["aiLevel"]);
    if ai > 0 {
        return format!("IA-Lichess-{ai}");
    }
    tr("Anonyme").to_string()
}

fn player_id(p: &Value) -> String {
    let id = s(&p["user"]["id"]);
    if id.is_empty() {
        s(&p["id"])
    } else {
        id
    }
}

fn player_title(p: &Value) -> String {
    let t = s(&p["user"]["title"]);
    if t.is_empty() {
        s(&p["title"])
    } else {
        t
    }
}

fn player_rating(p: &Value) -> String {
    let r = n(&p["rating"]);
    if r <= 0 {
        return String::new();
    }
    if p["provisional"].as_bool() == Some(true) {
        format!("{r}?")
    } else {
        r.to_string()
    }
}

/// French reason of a Lichess game status.
pub fn french_status(status: &str, winner: &str) -> String {
    let by = |white: &'static str, black: &'static str, none: &'static str| match winner {
        "white" => tr(black),
        "black" => tr(white),
        _ => tr(none),
    };
    match status {
        "mate" => tr("échec et mat").into(),
        "resign" => by(
            n_("abandon des blancs"),
            n_("abandon des noirs"),
            n_("abandon"),
        )
        .into(),
        "stalemate" => tr("pat").into(),
        "timeout" => by(
            n_("départ des blancs"),
            n_("départ des noirs"),
            n_("départ"),
        )
        .into(),
        "outoftime" => by(
            n_("temps écoulé des blancs"),
            n_("temps écoulé des noirs"),
            n_("temps écoulé"),
        )
        .into(),
        "draw" => tr("nulle").into(),
        "aborted" => tr("partie annulée").into(),
        "noStart" => tr("partie non commencée").into(),
        "cheat" => tr("tricherie détectée").into(),
        "insufficientMaterialClaim" => tr("matériel insuffisant").into(),
        "variantEnd" => tr("fin de variante").into(),
        "unknownFinish" => tr("fin de partie").into(),
        other => other.to_string(),
    }
}

/// Short end code of the history list (see `HistoryEntry::end_label`).
fn end_code(status: &str) -> &'static str {
    match status {
        "mate" => "Mat",
        "resign" => "Res",
        "stalemate" => "Stm",
        "timeout" => "Dis",
        "outoftime" => "Fla",
        "insufficientMaterialClaim" => "NM",
        _ => "",
    }
}

fn result_of(status: &str, winner: &str) -> String {
    match winner {
        "white" => "1-0".into(),
        "black" => "0-1".into(),
        _ if matches!(status, "aborted" | "noStart" | "created" | "started") => "*".into(),
        _ => "1/2-1/2".into(),
    }
}

/// A board in the shared "style 12" form, from a FEN.
pub fn style12_from_fen(fen: &str) -> Option<Style12> {
    let f: Vec<&str> = fen.split_whitespace().collect();
    let rows: Vec<&str> = f.first()?.split('/').collect();
    if rows.len() != 8 {
        return None;
    }
    let mut ranks: [String; 8] = Default::default();
    for (i, r) in rows.iter().enumerate() {
        let mut row = String::new();
        for c in r.chars() {
            match c.to_digit(10) {
                Some(d) => row.push_str(&"-".repeat(d as usize)),
                None => row.push(c),
            }
        }
        if row.chars().count() != 8 {
            return None;
        }
        ranks[i] = row;
    }
    let castle = f.get(2).copied().unwrap_or("-");
    let ep = f.get(3).copied().unwrap_or("-");
    Some(Style12 {
        ranks,
        white_to_move: f.get(1).copied().unwrap_or("w") != "b",
        double_push: ep
            .bytes()
            .next()
            .filter(|c| (b'a'..=b'h').contains(c))
            .map(|c| c - b'a'),
        castle: [
            castle.contains('K'),
            castle.contains('Q'),
            castle.contains('k'),
            castle.contains('q'),
        ],
        irreversible: f.get(4).and_then(|x| x.parse().ok()).unwrap_or(0),
        game: 0,
        white: String::new(),
        black: String::new(),
        relation: 0,
        base_min: 0,
        inc_secs: 0,
        white_ms: 0,
        black_ms: 0,
        move_number: f.get(5).and_then(|x| x.parse().ok()).unwrap_or(1),
        last_verbose: String::new(),
        last_time: String::new(),
        last_san: String::new(),
        flip: false,
        ticking: false,
        lag_ms: 0,
    })
}

fn start_position(fen: &str) -> Position {
    if fen.is_empty() || fen == "startpos" {
        return Position::start();
    }
    Position::from_fen(fen).unwrap_or_else(|_| Position::start())
}

/// SAN of UCI moves from a start position (stops at the first bad move).
pub fn uci_to_sans(start: &Position, moves: &[String]) -> Vec<String> {
    let mut pos = *start;
    let mut out = Vec::new();
    for u in moves {
        let Some(m) = pos.parse_uci(u) else {
            break;
        };
        let legal = pos.legal_moves();
        out.push(chess_engine::game::to_san(&pos, m, &legal));
        pos = pos.make_move(m);
    }
    out
}

/// The text of an error answer: {"error": "..."} or the body itself.
fn error_text(code: u16, body: &str) -> String {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .map(|v| match &v["error"] {
            Value::String(e) => e.clone(),
            Value::Null => s(&v["message"]),
            other => other.to_string(),
        })
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| body.chars().take(160).collect());
    match code {
        401 => tr!("Jeton refusé ou expiré (401) {msg}", msg)
            .trim()
            .to_string(),
        403 => tr!("Action interdite pour ce compte (403) : {msg}", msg),
        404 => tr!("Introuvable (404) : {msg}", msg),
        429 => tr("Trop de requêtes : Lichess demande d'attendre une minute (429)").into(),
        _ => tr!("Lichess ({code}) : {msg}", code, msg),
    }
}

// ----- HTTP ----------------------------------------------------------------------

#[derive(Clone)]
struct Http {
    agent: ureq::Agent,
    /// Long reads for the streams (keep-alive lines every few seconds).
    stream_agent: ureq::Agent,
    base: String,
    token: Option<String>,
}

impl Http {
    fn new(base: String, token: Option<String>) -> Http {
        let ua = concat!("MyChess/", env!("CARGO_PKG_VERSION"));
        Http {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(30))
                .user_agent(ua)
                .build(),
            stream_agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(90))
                .user_agent(ua)
                .build(),
            base,
            token,
        }
    }

    fn request(&self, agent: &ureq::Agent, method: &str, path: &str) -> ureq::Request {
        let url = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{}{}", self.base, path)
        };
        let mut r = agent.request(method, &url);
        if let Some(t) = &self.token {
            r = r.set("Authorization", &format!("Bearer {t}"));
        }
        r
    }

    fn send(
        &self,
        r: ureq::Request,
        method: &str,
        form: &[(String, String)],
    ) -> Result<ureq::Response, String> {
        let res = if method == "POST" {
            let pairs: Vec<(&str, &str)> =
                form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            r.send_form(&pairs)
        } else {
            r.call()
        };
        match res {
            Ok(r) => Ok(r),
            Err(ureq::Error::Status(code, resp)) => {
                Err(error_text(code, &resp.into_string().unwrap_or_default()))
            }
            Err(e) => Err(tr!("Réseau : {e}", e)),
        }
    }

    /// A request answered with JSON (Null for an empty answer).
    fn json(&self, method: &str, path: &str, form: &[(String, String)]) -> Result<Value, String> {
        let r = self
            .request(&self.agent, method, path)
            .set("Accept", "application/json");
        let text = self
            .send(r, method, form)?
            .into_string()
            .map_err(|e| tr!("Réseau : {e}", e))?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        match serde_json::from_str(&text) {
            Ok(v) => Ok(v),
            Err(_) => Ok(Value::String(text)),
        }
    }

    /// A streamed answer, one JSON object per line, until it ends or `stop`.
    fn stream(
        &self,
        method: &str,
        path: &str,
        form: &[(String, String)],
        stop: &AtomicBool,
        mut f: impl FnMut(Value),
    ) -> Result<(), String> {
        let r = self
            .request(&self.stream_agent, method, path)
            .set("Accept", "application/x-ndjson");
        let resp = self.send(r, method, form)?;
        let reader = BufReader::new(resp.into_reader());
        for line in reader.lines() {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let line = line.map_err(|e| tr!("Réseau : {e}", e))?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                f(v);
            }
        }
        Ok(())
    }
}

// ----- events from the network threads -------------------------------------------

#[derive(Clone, Debug)]
enum Req {
    Account,
    Playing,
    Tv,
    Profile(String),
    /// The moves of a game followed (observed or joined late).
    Export(u32),
    CurrentGame(String),
    Console,
    /// A challenge we sent (its answer is the challenge).
    Challenge,
    /// A move refused: the board is put back.
    Move,
    Upgrade,
    /// Any other action: only its error matters.
    Action(&'static str),
}

enum Ev {
    Reply(Req, Result<Value, String>),
    Event(Value),
    EventsEnded(String),
    Game(u32, Value),
    GameStreamError(u32, String),
    History(String, Result<Vec<Value>, String>),
    SeekEnded(Option<String>),
    Token(Result<String, String>),
    Log(String),
}

/// The game on the board.
struct Follow {
    num: u32,
    id: String,
    /// We play it (Board or Bot API) or observe it.
    play: bool,
    stop: Arc<AtomicBool>,
    white: String,
    black: String,
    white_id: String,
    black_id: String,
    white_rating: String,
    black_rating: String,
    rated: bool,
    speed: String,
    base_min: u32,
    inc_secs: u32,
    start: Position,
    start_fen: String,
    /// Our color when we play.
    me: Option<Color>,
    moves: Vec<String>,
    white_ms: i64,
    black_ms: i64,
    /// Observed games: the last FEN and side to move.
    fen: String,
    white_to_move: bool,
    ended: bool,
    claim_at: Option<Instant>,
    /// The details ("GameInfo") were sent.
    announced: bool,
}

/// Enough to offer a rematch.
#[derive(Clone, Debug)]
struct LastGame {
    id: String,
    opponent: String,
    ai_level: i64,
    base_secs: i64,
    inc_secs: i64,
    rated: bool,
}

pub struct Session {
    lobby: Lobby,
    http: Http,
    tx: mpsc::Sender<(u64, Ev)>,
    rx: mpsc::Receiver<(u64, Ev)>,
    /// Bumped at each connection: older threads are ignored.
    epoch: u64,
    /// A BOT account (Bot API; MyChess plays its games).
    pub bot: bool,
    my_id: String,
    /// Ratings of the account, e.g. "blitz 1850 · rapide 1920".
    pub ratings: String,
    events_stop: Option<Arc<AtomicBool>>,
    seek_stop: Option<Arc<AtomicBool>>,
    follow: Option<Follow>,
    /// Lichess ids of games and challenges, by number (index + 1).
    ids: Vec<String>,
    challenges: HashMap<u32, Value>,
    /// Our games in progress, and Lichess TV.
    mine: Vec<GameEntry>,
    tv: Vec<GameEntry>,
    pending_lists: u32,
    history_games: Vec<Value>,
    last_game: Option<LastGame>,
    /// A game we asked for (seek, challenge): follow it when it starts.
    expecting: bool,
    oauth_stop: Option<Arc<AtomicBool>>,
    /// A token received by OAuth, for the app to remember.
    pub new_token: Option<String>,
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
        let (tx, rx) = mpsc::channel();
        Session {
            lobby: Lobby::default(),
            http: Http::new(base_url(), None),
            tx,
            rx,
            epoch: 0,
            bot: false,
            my_id: String::new(),
            ratings: String::new(),
            events_stop: None,
            seek_stop: None,
            follow: None,
            ids: Vec::new(),
            challenges: HashMap::new(),
            mine: Vec::new(),
            tv: Vec::new(),
            pending_lists: 0,
            history_games: Vec::new(),
            last_game: None,
            expecting: false,
            oauth_stop: None,
            new_token: None,
            notices: Vec::new(),
        }
    }

    pub fn is_online(&self) -> bool {
        self.state == ConnState::Online
    }

    /// The token of the connection (to remember it under the account).
    pub fn token(&self) -> Option<String> {
        self.http.token.clone()
    }

    pub fn seeking(&self) -> bool {
        self.seek_stop.is_some()
    }

    /// Logs in with a token (`None`: without an account, to observe games,
    /// histories and player cards).
    pub fn connect(&mut self, token: Option<String>) {
        self.disconnect_quietly();
        self.epoch += 1;
        self.http = Http::new(base_url(), token.clone());
        self.lobby.guest = token.is_none();
        self.lobby.me.clear();
        self.my_id.clear();
        self.bot = false;
        self.ratings.clear();
        let base = self.http.base.clone();
        match token {
            Some(_) => {
                self.lobby.state = ConnState::LoggingIn;
                self.lobby.log(tr!("Connexion à {base}…", base));
                self.spawn(Req::Account, "GET", "/api/account", vec![]);
            }
            None => {
                self.lobby.state = ConnState::Online;
                self.lobby.log(tr!(
                    "{base} sans compte : observation, historiques, fiches",
                    base
                ));
                self.notices.push(Notice::Info(
                    tr("Lichess sans compte : vous pouvez observer, voir les historiques et les fiches").into(),
                ));
            }
        }
    }

    fn disconnect_quietly(&mut self) {
        for s in [&self.events_stop, &self.seek_stop, &self.oauth_stop]
            .into_iter()
            .flatten()
        {
            s.store(true, Ordering::Relaxed);
        }
        if let Some(f) = &self.follow {
            f.stop.store(true, Ordering::Relaxed);
        }
        self.events_stop = None;
        self.seek_stop = None;
        self.oauth_stop = None;
        self.follow = None;
        self.challenges.clear();
        self.lobby.seeks.clear();
        self.lobby.offers.clear();
        self.mine.clear();
        self.lobby.games.clear();
        self.epoch += 1;
    }

    pub fn disconnect(&mut self) {
        let was = self.state.clone();
        self.disconnect_quietly();
        if matches!(
            was,
            ConnState::Online | ConnState::LoggingIn | ConnState::Connecting
        ) {
            self.lobby.state = ConnState::Disconnected;
            self.lobby.log(tr("Déconnecté de Lichess").into());
            self.notices
                .push(Notice::Closed(tr("Déconnecté de Lichess").into()));
        }
    }

    // ----- threads -----------------------------------------------------------------

    fn spawn(&self, req: Req, method: &'static str, path: &str, form: Vec<(String, String)>) {
        let (http, tx, ep, path) = (
            self.http.clone(),
            self.tx.clone(),
            self.epoch,
            path.to_string(),
        );
        std::thread::spawn(move || {
            let r = http.json(method, &path, &form);
            let _ = tx.send((ep, Ev::Reply(req, r)));
        });
    }

    fn post(&self, req: Req, path: &str, form: Vec<(String, String)>) {
        self.spawn(req, "POST", path, form);
    }

    fn start_events(&mut self) {
        let stop = Arc::new(AtomicBool::new(false));
        self.events_stop = Some(stop.clone());
        let (http, tx, ep) = (self.http.clone(), self.tx.clone(), self.epoch);
        std::thread::spawn(move || {
            let mut fails = 0u32;
            loop {
                let mut got = false;
                let r = http.stream("GET", "/api/stream/event", &[], &stop, |v| {
                    got = true;
                    let _ = tx.send((ep, Ev::Event(v)));
                });
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if got {
                    fails = 0;
                }
                match r {
                    Err(e) if e.contains("(401)") => {
                        let _ = tx.send((ep, Ev::EventsEnded(e)));
                        return;
                    }
                    Err(e) => {
                        fails += 1;
                        let _ = tx.send((ep, Ev::Log(tr!("Flux d'événements : {e}", e))));
                        if fails >= 6 {
                            let _ = tx.send((ep, Ev::EventsEnded(e)));
                            return;
                        }
                    }
                    Ok(()) => {}
                }
                std::thread::sleep(Duration::from_secs(2 + 3 * fails as u64));
            }
        });
    }

    /// Follows a game: plays it (ours) or observes it.
    fn follow_game(&mut self, id: &str, play: bool) {
        let num = self.num(id);
        if let Some(f) = &self.follow {
            if f.num == num && !f.ended && f.play == play {
                // Already on the board: show it again.
                self.reemit_board();
                return;
            }
            f.stop.store(true, Ordering::Relaxed);
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.follow = Some(Follow {
            num,
            id: id.to_string(),
            play,
            stop: stop.clone(),
            white: String::new(),
            black: String::new(),
            white_id: String::new(),
            black_id: String::new(),
            white_rating: String::new(),
            black_rating: String::new(),
            rated: false,
            speed: String::new(),
            base_min: 0,
            inc_secs: 0,
            start: Position::start(),
            start_fen: String::new(),
            me: None,
            moves: Vec::new(),
            white_ms: 0,
            black_ms: 0,
            fen: String::new(),
            white_to_move: true,
            ended: false,
            claim_at: None,
            announced: false,
        });
        self.clear_game_offers();
        let path = match (play, self.bot) {
            (true, true) => format!("/api/bot/game/stream/{id}"),
            (true, false) => format!("/api/board/game/stream/{id}"),
            (false, _) => format!("/api/stream/game/{id}"),
        };
        self.lobby.log(if play {
            tr!("Jeu : la partie {id}", id)
        } else {
            tr!("Observation de la partie {id}", id)
        });
        let (http, tx, ep) = (self.http.clone(), self.tx.clone(), self.epoch);
        std::thread::spawn(move || {
            let mut fails = 0u32;
            loop {
                let mut got = false;
                let r = http.stream("GET", &path, &[], &stop, |v| {
                    got = true;
                    let _ = tx.send((ep, Ev::Game(num, v)));
                });
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if got {
                    fails = 0;
                } else {
                    fails += 1;
                }
                if let Err(e) = r {
                    let _ = tx.send((ep, Ev::GameStreamError(num, e.clone())));
                    if e.contains("(404)") || e.contains("(401)") || e.contains("(403)") {
                        return;
                    }
                }
                if fails >= 8 {
                    return;
                }
                // The stream ended: the game is over, or the connection
                // dropped. Reconnect: the first line tells which.
                std::thread::sleep(Duration::from_secs(1 + 2 * fails as u64));
            }
        });
    }

    // ----- numbers ↔ Lichess ids --------------------------------------------------

    fn num(&mut self, id: &str) -> u32 {
        if let Some(i) = self.ids.iter().position(|x| x == id) {
            return i as u32 + 1;
        }
        self.ids.push(id.to_string());
        self.ids.len() as u32
    }

    fn id_of(&self, num: u32) -> Option<String> {
        self.ids.get((num as usize).checked_sub(1)?).cloned()
    }

    fn api(&self) -> &'static str {
        if self.bot {
            "bot"
        } else {
            "board"
        }
    }

    fn info(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        self.lobby.log(msg.clone());
        self.notices.push(Notice::Info(msg));
    }

    // ----- polling -----------------------------------------------------------------

    /// Reads what arrived and returns what the app must act on.
    pub fn poll(&mut self) -> Vec<Notice> {
        while let Ok((ep, ev)) = self.rx.try_recv() {
            if ep == self.epoch {
                self.handle(ev);
            } else if let Ev::Token(t) = ev {
                // The OAuth answer outlives the connection that asked.
                self.on_token(t);
            }
        }
        let claim = self
            .follow
            .as_mut()
            .filter(|f| f.claim_at.is_some_and(|t| Instant::now() >= t) && !f.ended)
            .map(|f| {
                f.claim_at = None;
                if f.me == Some(Color::White) {
                    f.black.clone()
                } else {
                    f.white.clone()
                }
            });
        if let Some(opp) = claim {
            self.set_offer(Offer {
                id: OFFER_CLAIM,
                from_me: false,
                who: opp,
                kind: "claim".into(),
                params: String::new(),
            });
            self.info(tr(
                "Votre adversaire a quitté la partie : vous pouvez réclamer la victoire",
            ));
        }
        std::mem::take(&mut self.notices)
    }

    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Reply(req, r) => self.on_reply(req, r),
            Ev::Event(v) => self.on_event(v),
            Ev::EventsEnded(why) => {
                self.lobby.log(why.clone());
                self.disconnect_quietly();
                self.lobby.state = ConnState::Failed(why.clone());
                self.notices.push(Notice::Closed(why));
            }
            Ev::Game(num, v) => self.on_game_line(num, v),
            Ev::GameStreamError(num, e) => {
                if self
                    .follow
                    .as_ref()
                    .is_some_and(|f| f.num == num && !f.ended)
                {
                    self.lobby.log(tr!("Partie : {e}", e));
                    if e.contains("(404)") || e.contains("(403)") {
                        self.info(e);
                    }
                }
            }
            Ev::History(who, r) => {
                self.lobby.history_loading = false;
                match r {
                    Ok(mut games) => {
                        // Oldest first, like FICS (the list shows the newest
                        // first).
                        games.reverse();
                        let entries = games
                            .iter()
                            .enumerate()
                            .map(|(i, g)| history_entry(i, g, &who))
                            .collect();
                        self.history_games = games;
                        self.lobby.history = Some((who, false, entries));
                    }
                    Err(e) => {
                        self.lobby.history = Some((who, false, Vec::new()));
                        self.info(e);
                    }
                }
            }
            Ev::SeekEnded(err) => {
                self.seek_stop = None;
                self.remove_offer(OFFER_SEEK);
                if let Some(e) = err {
                    self.expecting = false;
                    self.info(e);
                }
            }
            Ev::Token(t) => self.on_token(t),
            Ev::Log(l) => self.lobby.log(l),
        }
    }

    fn on_token(&mut self, t: Result<String, String>) {
        self.oauth_stop = None;
        match t {
            Ok(tok) => {
                self.new_token = Some(tok.clone());
                self.connect(Some(tok));
            }
            Err(e) => {
                self.lobby.state = ConnState::Failed(e.clone());
                self.lobby.log(e);
            }
        }
    }

    fn on_reply(&mut self, req: Req, r: Result<Value, String>) {
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                match req {
                    Req::Account => {
                        self.lobby.log(e.clone());
                        self.lobby.state = ConnState::Failed(e);
                    }
                    Req::Playing | Req::Tv => self.list_done(),
                    Req::Profile(who) => self.lobby.finger = Some((who, e)),
                    Req::Console => {
                        for l in e.lines() {
                            self.lobby.log(l.to_string());
                        }
                    }
                    Req::Move => {
                        self.info(tr!("Coup refusé : {e}", e));
                        self.reemit_board();
                    }
                    Req::Action(what) => self.info(tr!("{what} : {e}", what, e)),
                    Req::Upgrade => self.info(tr!("Passage en compte BOT impossible : {e}", e)),
                    _ => self.info(e),
                }
                return;
            }
        };
        match req {
            Req::Account => {
                let me = s(&v["username"]);
                if me.is_empty() {
                    self.lobby.state = ConnState::Failed(tr("Compte Lichess illisible").into());
                    return;
                }
                let was_online = self.is_online();
                self.my_id = s(&v["id"]);
                self.bot = s(&v["title"]) == "BOT";
                self.ratings = account_ratings(&v);
                self.lobby.me = me.clone();
                self.lobby.state = ConnState::Online;
                self.lobby.log(format!(
                    "{}{}{}",
                    tr!("Connecté : {me}", me),
                    if self.bot { tr(" (compte BOT)") } else { "" },
                    if self.ratings.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", self.ratings)
                    }
                ));
                if !was_online {
                    self.notices.push(Notice::LoggedIn(me));
                    self.start_events();
                }
            }
            Req::Playing => {
                let mut list = Vec::new();
                for g in v["nowPlaying"].as_array().into_iter().flatten() {
                    let id = s(&g["gameId"]);
                    let num = self.num(&id);
                    list.push(playing_entry(num, g, &self.lobby.me));
                }
                self.mine = list;
                self.list_done();
            }
            Req::Tv => {
                let mut list = Vec::new();
                if let Some(map) = v.as_object() {
                    for (channel, c) in map {
                        let id = s(&c["gameId"]);
                        if id.is_empty() {
                            continue;
                        }
                        let num = self.num(&id);
                        let name = player_name(c);
                        let title = player_title(c);
                        list.push(GameEntry {
                            id: num,
                            white: if title.is_empty() {
                                name
                            } else {
                                format!("{title} {name}")
                            },
                            white_rating: player_rating(c),
                            black: String::new(),
                            black_rating: String::new(),
                            kind: tv_kind(channel),
                            rated: true,
                            private: false,
                            base_min: 0,
                            inc_secs: 0,
                            status: format!("TV {channel}"),
                            examined: false,
                        });
                    }
                }
                self.tv = list;
                self.list_done();
            }
            Req::Profile(who) => {
                let text = profile_text(&v);
                self.lobby.finger = Some((who, text));
            }
            Req::Export(num) => {
                let Some(f) = self.follow.as_ref().filter(|f| f.num == num) else {
                    return;
                };
                let sans: Vec<String> = s(&v["moves"])
                    .split_whitespace()
                    .map(String::from)
                    .collect();
                let initial = s(&v["initialFen"]);
                let ml = MoveList {
                    game: num.to_string(),
                    white: f.white.clone(),
                    black: f.black.clone(),
                    white_rating: f.white_rating.clone(),
                    black_rating: f.black_rating.clone(),
                    header: String::new(),
                    sans,
                    result: "*".into(),
                    reason: String::new(),
                    custom_start: !initial.is_empty()
                        && start_position(&initial).hash() != Position::start().hash(),
                };
                self.notices.push(Notice::MoveList(ml));
            }
            Req::CurrentGame(who) => {
                let id = s(&v["id"]);
                if id.is_empty() {
                    self.info(tr!("{who} ne joue pas en ce moment", who));
                    return;
                }
                let finished = !matches!(
                    status_name(&v["status"]).as_str(),
                    "created" | "started" | ""
                );
                if finished {
                    self.info(tr!(
                        "{who} ne joue pas en ce moment (dernière partie terminée)",
                        who
                    ));
                    return;
                }
                let ours = [&v["players"]["white"], &v["players"]["black"]]
                    .iter()
                    .any(|p| !self.my_id.is_empty() && player_id(p) == self.my_id);
                self.follow_game(&id, ours);
            }
            Req::Console => {
                let text = match &v {
                    Value::String(t) => t.clone(),
                    Value::Null => tr("(réponse vide : OK)").into(),
                    other => serde_json::to_string_pretty(other).unwrap_or_default(),
                };
                for l in text.lines().take(400) {
                    self.lobby.log(l.to_string());
                }
            }
            Req::Challenge => {
                let c = if v["challenge"].is_object() {
                    v["challenge"].clone()
                } else {
                    v
                };
                if c["id"].is_string() {
                    if c["challenger"].is_object() {
                        self.add_challenge(&c, false);
                    } else {
                        // A game against the AI starts at once.
                        self.expecting = true;
                    }
                }
            }
            Req::Move => {}
            Req::Upgrade => {
                self.info(tr("Compte converti en BOT : MyChess jouera ses parties"));
                self.spawn(Req::Account, "GET", "/api/account", vec![]);
            }
            Req::Action(_) => {}
        }
    }

    fn list_done(&mut self) {
        self.pending_lists = self.pending_lists.saturating_sub(1);
        let mut all = self.mine.clone();
        all.extend(self.tv.iter().cloned());
        self.lobby.games = all;
        if self.pending_lists == 0 {
            self.lobby.games_loading = false;
        }
    }

    // ----- the event stream --------------------------------------------------------

    fn on_event(&mut self, v: Value) {
        match s(&v["type"]).as_str() {
            "gameStart" => {
                let g = &v["game"];
                let id = {
                    let id = s(&g["gameId"]);
                    if id.is_empty() {
                        s(&g["id"])
                    } else {
                        id
                    }
                };
                if id.is_empty() {
                    return;
                }
                let num = self.num(&id);
                let entry = playing_entry(num, g, &self.lobby.me);
                self.mine.retain(|e| e.id != num);
                self.mine.insert(0, entry);
                self.list_done();
                self.lobby.log(tr!("← début de partie {id}", id));
                let busy = self
                    .follow
                    .as_ref()
                    .is_some_and(|f| f.play && !f.ended && f.num != num);
                let correspondence = s(&g["speed"]) == "correspondence";
                if !busy && (self.expecting || !correspondence) {
                    self.expecting = false;
                    if let Some(st) = self.seek_stop.take() {
                        st.store(true, Ordering::Relaxed);
                        self.remove_offer(OFFER_SEEK);
                    }
                    self.follow_game(&id, true);
                } else if busy {
                    self.info(tr(
                        "Une autre de vos parties a commencé : voyez « En cours »",
                    ));
                }
            }
            "gameFinish" => {
                let g = &v["game"];
                let id = {
                    let id = s(&g["gameId"]);
                    if id.is_empty() {
                        s(&g["id"])
                    } else {
                        id
                    }
                };
                let num = self.num(&id);
                self.mine.retain(|e| e.id != num);
                self.list_done();
                self.lobby.log(tr!("← fin de partie {id}", id));
            }
            "challenge" => {
                let c = v["challenge"].clone();
                self.add_challenge(&c, true);
            }
            "challengeCanceled" | "challengeDeclined" => {
                let c = &v["challenge"];
                let id = s(&c["id"]);
                let num = self.num(&id);
                let ours = player_id(&c["challenger"]) == self.my_id;
                self.challenges.remove(&num);
                self.lobby.seeks.remove(&num);
                self.remove_offer(num);
                if s(&v["type"]) == "challengeDeclined" && ours {
                    let reason = s(&c["declineReason"]);
                    let who = player_name(&c["destUser"]);
                    self.info(if reason.is_empty() {
                        tr!("{who} refuse votre défi", who)
                    } else {
                        tr!("{who} refuse votre défi : {reason}", who, reason)
                    });
                } else {
                    self.lobby.log(tr!("← défi {id} retiré", id));
                }
            }
            other => {
                if !other.is_empty() {
                    self.lobby.log(format!("← {other}"));
                }
            }
        }
    }

    fn add_challenge(&mut self, c: &Value, from_event: bool) {
        let id = s(&c["id"]);
        if id.is_empty() {
            return;
        }
        let status = s(&c["status"]);
        if !status.is_empty() && status != "created" && status != "offline" {
            return;
        }
        let num = self.num(&id);
        let challenger = &c["challenger"];
        let ours = !self.my_id.is_empty() && player_id(challenger) == self.my_id;
        let speed = s(&c["speed"]);
        let variant = variant_key(c);
        let tc = &c["timeControl"];
        let (base, inc) = match s(&tc["type"]).as_str() {
            "clock" => (n(&tc["limit"]), n(&tc["increment"])),
            _ => (0, 0),
        };
        let rated = c["rated"].as_bool() == Some(true);
        let params = challenge_params(c);
        self.challenges.insert(num, c.clone());
        if ours {
            self.set_offer(Offer {
                id: num,
                from_me: true,
                who: player_name(&c["destUser"]),
                kind: "match".into(),
                params,
            });
            return;
        }
        let name = player_name(challenger);
        let title = player_title(challenger);
        let rating = n(&challenger["rating"]).max(0) as u32;
        self.lobby.seeks.insert(
            num,
            Seek {
                id: num,
                name: name.clone(),
                titles: title,
                rating,
                rating_note: if challenger["provisional"].as_bool() == Some(true) {
                    'P'
                } else {
                    ' '
                },
                base_min: (base / 60) as u32,
                inc_secs: inc as u32,
                rated,
                kind: game_type(&speed, &variant),
                kind_name: if playable_variant(&variant) {
                    speed_label(&speed).to_string()
                } else {
                    let name = s(&c["variant"]["name"]);
                    if name.is_empty() {
                        variant.clone()
                    } else {
                        name
                    }
                },
                color: match s(&c["color"]).as_str() {
                    "white" => 'W',
                    "black" => 'B',
                    _ => '?',
                },
                range: (0, 9999),
                automatic: false,
                formula: false,
            },
        );
        let fresh = !self.lobby.offers.iter().any(|o| o.id == num);
        self.set_offer(Offer {
            id: num,
            from_me: false,
            who: name.clone(),
            kind: "match".into(),
            params: params.clone(),
        });
        if fresh && from_event {
            self.info(tr!("{name} vous défie : {params}", name, params));
        }
    }

    fn set_offer(&mut self, o: Offer) {
        let offers = &mut self.lobby.offers;
        match offers.iter_mut().find(|x| x.id == o.id) {
            Some(x) => *x = o,
            None => offers.push(o),
        }
    }

    fn remove_offer(&mut self, id: u32) {
        self.lobby.offers.retain(|o| o.id != id);
    }

    fn clear_game_offers(&mut self) {
        self.lobby
            .offers
            .retain(|o| !matches!(o.id, OFFER_DRAW | OFFER_TAKEBACK | OFFER_CLAIM));
    }

    // ----- the game on the board ---------------------------------------------------

    fn on_game_line(&mut self, num: u32, v: Value) {
        if !self.follow.as_ref().is_some_and(|f| f.num == num) {
            return;
        }
        let kind = s(&v["type"]);
        match kind.as_str() {
            "gameFull" => {
                let my_id = self.my_id.clone();
                let f = self.follow.as_mut().unwrap();
                f.white = player_name(&v["white"]);
                f.black = player_name(&v["black"]);
                f.white_id = player_id(&v["white"]);
                f.black_id = player_id(&v["black"]);
                f.white_rating = player_rating(&v["white"]);
                f.black_rating = player_rating(&v["black"]);
                f.rated = v["rated"].as_bool() == Some(true);
                f.speed = s(&v["speed"]);
                f.base_min = (n(&v["clock"]["initial"]) / 60_000) as u32;
                f.inc_secs = (n(&v["clock"]["increment"]) / 1000) as u32;
                f.start_fen = s(&v["initialFen"]);
                f.start = start_position(&f.start_fen);
                f.me = if !my_id.is_empty() && f.white_id == my_id {
                    Some(Color::White)
                } else if !my_id.is_empty() && f.black_id == my_id {
                    Some(Color::Black)
                } else {
                    None
                };
                if f.me.is_none() {
                    f.play = false;
                }
                let ai = [&v["white"], &v["black"]]
                    .iter()
                    .map(|p| n(&p["aiLevel"]))
                    .max()
                    .unwrap_or(0);
                let opp = if f.me == Some(Color::White) {
                    f.black_id.clone()
                } else {
                    f.white_id.clone()
                };
                self.last_game = Some(LastGame {
                    id: f.id.clone(),
                    opponent: opp,
                    ai_level: ai,
                    base_secs: n(&v["clock"]["initial"]) / 1000,
                    inc_secs: n(&v["clock"]["increment"]) / 1000,
                    rated: f.rated,
                });
                self.announce();
                let state = v["state"].clone();
                self.apply_state(&state);
            }
            "gameState" => self.apply_state(&v),
            "chatLine" => {
                let room = s(&v["room"]);
                let from = s(&v["username"]);
                let text = s(&v["text"]);
                if from.eq_ignore_ascii_case(&self.lobby.me) {
                    return;
                }
                let m = ChatMsg {
                    kind: if room == "spectator" {
                        tr("spectateurs").into()
                    } else {
                        "say".into()
                    },
                    from,
                    text,
                    reply_to: String::new(),
                };
                self.lobby.push_chat(m.clone());
                self.lobby.unread_chat += 1;
                self.notices.push(Notice::Chat(m));
            }
            "opponentGone" => {
                let f = self.follow.as_mut().unwrap();
                if v["gone"].as_bool() == Some(true) {
                    let wait = n(&v["claimWinInSeconds"]).max(0) as u64;
                    f.claim_at = Some(Instant::now() + Duration::from_secs(wait));
                    if wait > 0 {
                        self.info(tr!(
                            "Votre adversaire a quitté la partie : victoire réclamable dans {wait} s",
                            wait
                        ));
                    }
                } else {
                    f.claim_at = None;
                    self.remove_offer(OFFER_CLAIM);
                }
            }
            _ => self.on_watch_line(&v),
        }
    }

    /// The details of the game, before its first board.
    fn announce(&mut self) {
        let f = self.follow.as_mut().unwrap();
        if f.announced {
            return;
        }
        f.announced = true;
        let kind = speed_label(&f.speed).to_string();
        let info = Notice::GameInfo {
            game: f.num,
            rated: f.rated,
            kind,
            white_rating: f.white_rating.clone(),
            black_rating: f.black_rating.clone(),
        };
        self.notices.push(info);
    }

    /// A state of a game we play: moves, clocks, offers, end.
    fn apply_state(&mut self, st: &Value) {
        let f = self.follow.as_mut().unwrap();
        f.moves = s(&st["moves"])
            .split_whitespace()
            .map(String::from)
            .collect();
        f.white_ms = n(&st["wtime"]);
        f.black_ms = n(&st["btime"]);
        let status = s(&st["status"]);
        let winner = s(&st["winner"]);
        let me = f.me;
        let opp_name = if me == Some(Color::White) {
            f.black.clone()
        } else {
            f.white.clone()
        };
        let flag = |w: &str, b: &str, mine: bool| -> bool {
            let white = me == Some(Color::White);
            let key = if white == mine { w } else { b };
            st[key].as_bool() == Some(true)
        };
        let offers = [
            (OFFER_DRAW, "draw", flag("wdraw", "bdraw", false), false),
            (OFFER_DRAW, "draw", flag("wdraw", "bdraw", true), true),
            (
                OFFER_TAKEBACK,
                "takeback",
                flag("wtakeback", "btakeback", false),
                false,
            ),
            (
                OFFER_TAKEBACK,
                "takeback",
                flag("wtakeback", "btakeback", true),
                true,
            ),
        ];
        let playing = f.play;
        self.reemit_board();
        if playing {
            self.remove_offer(OFFER_DRAW);
            self.remove_offer(OFFER_TAKEBACK);
            for (id, kind, on, mine) in offers {
                if on {
                    self.set_offer(Offer {
                        id,
                        from_me: mine,
                        who: opp_name.clone(),
                        kind: kind.into(),
                        params: String::new(),
                    });
                }
            }
        }
        if !matches!(status.as_str(), "" | "created" | "started") {
            self.finish(&status, &winner);
        }
    }

    /// The game ended: its result, and the stream stops.
    fn finish(&mut self, status: &str, winner: &str) {
        let Some(f) = self.follow.as_mut() else {
            return;
        };
        if f.ended {
            return;
        }
        f.ended = true;
        f.claim_at = None;
        f.stop.store(true, Ordering::Relaxed);
        let end = GameEnd {
            game: f.num,
            white: f.white.clone(),
            black: f.black.clone(),
            reason: french_status(status, winner),
            result: result_of(status, winner),
        };
        let num = f.num;
        self.mine.retain(|e| e.id != num);
        self.clear_game_offers();
        self.lobby.log(tr!(
            "Fin de partie : {result} ({reason})",
            result = end.result,
            reason = end.reason
        ));
        self.notices.push(Notice::GameEnd(end));
    }

    /// Sends the board as we have it (after a state, or to undo a move the
    /// server refused).
    fn reemit_board(&mut self) {
        let Some(f) = &self.follow else {
            return;
        };
        let mut st = if f.play {
            let mut pos = f.start;
            for u in &f.moves {
                match pos.parse_uci(u) {
                    Some(m) => pos = pos.make_move(m),
                    None => break,
                }
            }
            let Some(mut st) = style12_from_fen(&pos.to_fen()) else {
                return;
            };
            let my_move = f.me.is_some_and(|c| c == pos.side_to_move());
            st.relation = if my_move { 1 } else { -1 };
            st.ticking = f.moves.len() >= 2 && !f.ended;
            st
        } else {
            let Some(mut st) = style12_from_fen(&f.fen) else {
                return;
            };
            if f.fen.split_whitespace().count() < 2 {
                st.white_to_move = f.white_to_move;
            }
            st.relation = 0;
            st.ticking = !f.ended && f.white_ms + f.black_ms > 0;
            st
        };
        st.game = f.num;
        st.white = f.white.clone();
        st.black = f.black.clone();
        st.base_min = f.base_min;
        st.inc_secs = f.inc_secs;
        st.white_ms = f.white_ms;
        st.black_ms = f.black_ms;
        st.flip = f.me == Some(Color::Black);
        self.notices.push(Notice::Board(Box::new(st)));
    }

    /// Lines of an observed game: the game first, then each move.
    fn on_watch_line(&mut self, v: &Value) {
        let f = self.follow.as_mut().unwrap();
        if v["players"].is_object() || v["id"].is_string() {
            let p = &v["players"];
            f.white = player_name(&p["white"]);
            f.black = player_name(&p["black"]);
            f.white_id = player_id(&p["white"]);
            f.black_id = player_id(&p["black"]);
            f.white_rating = player_rating(&p["white"]);
            f.black_rating = player_rating(&p["black"]);
            f.rated = v["rated"].as_bool() == Some(true);
            f.speed = s(&v["speed"]);
            f.start_fen = s(&v["initialFen"]);
            if v["clock"].is_object() {
                f.base_min = (n(&v["clock"]["initial"]) / 60) as u32;
                f.inc_secs = n(&v["clock"]["increment"]) as u32;
            }
            f.fen = s(&v["fen"]);
            f.white_to_move = s(&v["player"]) != "black";
            if v["wc"].is_number() {
                f.white_ms = n(&v["wc"]) * 1000;
                f.black_ms = n(&v["bc"]) * 1000;
            }
            self.announce();
            self.reemit_board();
            let status = status_name(&v["status"]);
            if !matches!(status.as_str(), "" | "created" | "started") {
                let winner = s(&v["winner"]);
                self.finish(&status, &winner);
            }
        } else if v["fen"].is_string() {
            let fen = s(&v["fen"]);
            if fen.split_whitespace().count() < 2 && !f.fen.is_empty() && fen != f.fen {
                f.white_to_move = !f.white_to_move;
            }
            f.fen = fen;
            if v["wc"].is_number() {
                f.white_ms = n(&v["wc"]) * 1000;
                f.black_ms = n(&v["bc"]) * 1000;
            }
            self.reemit_board();
        }
    }

    // ----- commands from the interface --------------------------------------------

    /// The moves so far of the game on the board (joined during the game).
    pub fn fetch_game_moves(&mut self, num: u32) {
        let Some(f) = self.follow.as_ref().filter(|f| f.num == num) else {
            return;
        };
        if f.play {
            let custom = f.start.hash() != Position::start().hash();
            let ml = MoveList {
                game: num.to_string(),
                white: f.white.clone(),
                black: f.black.clone(),
                white_rating: f.white_rating.clone(),
                black_rating: f.black_rating.clone(),
                header: String::new(),
                sans: uci_to_sans(&f.start, &f.moves),
                result: "*".into(),
                reason: String::new(),
                custom_start: custom,
            };
            self.notices.push(Notice::MoveList(ml));
        } else {
            let id = f.id.clone();
            self.spawn(
                Req::Export(num),
                "GET",
                &format!("/game/export/{id}?moves=true&clocks=false&evals=false&opening=false"),
                vec![],
            );
        }
    }

    pub fn send_move(&mut self, m: Move) {
        let Some(f) = self.follow.as_ref().filter(|f| f.play && !f.ended) else {
            return;
        };
        let path = format!("/api/{}/game/{}/move/{}", self.api(), f.id, m.to_uci());
        self.post(Req::Move, &path, vec![]);
    }

    fn game_post(&self, what: &'static str, action: &str) {
        let Some(f) = self.follow.as_ref().filter(|f| f.play && !f.ended) else {
            return;
        };
        let path = format!("/api/{}/game/{}/{action}", self.api(), f.id);
        self.post(Req::Action(what), &path, vec![]);
    }

    pub fn draw(&mut self) {
        self.game_post(tr("Nulle"), "draw/yes");
    }

    pub fn abort(&mut self) {
        self.game_post(tr("Annulation"), "abort");
    }

    pub fn resign(&mut self) {
        self.game_post(tr("Abandon"), "resign");
    }

    pub fn takeback(&mut self) {
        if self.bot {
            self.info(tr(
                "Les comptes BOT ne peuvent pas reprendre de coup sur Lichess",
            ));
            return;
        }
        self.game_post(tr("Reprise"), "takeback/yes");
    }

    pub fn rematch(&mut self) {
        let Some(g) = self.last_game.clone() else {
            self.info(tr("Aucune partie à rejouer"));
            return;
        };
        let mut form = vec![
            ("clock.limit".to_string(), g.base_secs.to_string()),
            ("clock.increment".to_string(), g.inc_secs.to_string()),
        ];
        if g.base_secs == 0 && g.inc_secs == 0 {
            form.clear();
        }
        if g.ai_level > 0 {
            form.push(("level".into(), g.ai_level.to_string()));
            self.expecting = true;
            self.post(Req::Challenge, "/api/challenge/ai", form);
        } else if !g.opponent.is_empty() {
            form.push(("rated".into(), g.rated.to_string()));
            form.push(("rematchOf".into(), g.id.clone()));
            self.expecting = true;
            self.post(
                Req::Challenge,
                &format!("/api/challenge/{}", enc(&g.opponent)),
                form,
            );
        }
    }

    pub fn accept_challenge(&mut self, num: u32) {
        let Some(c) = self.challenges.get(&num) else {
            return;
        };
        if !playable_variant(&variant_key(c)) {
            self.info(tr("Variante non jouable dans MyChess"));
            return;
        }
        let id = s(&c["id"]);
        self.expecting = true;
        self.post(
            Req::Action(tr("Acceptation du défi")),
            &format!("/api/challenge/{id}/accept"),
            vec![],
        );
    }

    pub fn accept_offer(&mut self, id: u32) {
        match id {
            OFFER_DRAW => self.game_post(tr("Nulle"), "draw/yes"),
            OFFER_TAKEBACK => self.game_post(tr("Reprise"), "takeback/yes"),
            OFFER_CLAIM => {
                self.remove_offer(OFFER_CLAIM);
                self.game_post(tr("Victoire"), "claim-victory");
            }
            n => self.accept_challenge(n),
        }
    }

    pub fn decline_offer(&mut self, id: u32) {
        match id {
            OFFER_DRAW => self.game_post(tr("Nulle"), "draw/no"),
            OFFER_TAKEBACK => self.game_post(tr("Reprise"), "takeback/no"),
            OFFER_CLAIM => self.remove_offer(OFFER_CLAIM),
            n => {
                if let Some(c) = self.challenges.remove(&n) {
                    let id = s(&c["id"]);
                    self.post(
                        Req::Action(tr("Refus du défi")),
                        &format!("/api/challenge/{id}/decline"),
                        vec![("reason".into(), "generic".into())],
                    );
                }
                self.lobby.seeks.remove(&n);
                self.remove_offer(n);
            }
        }
    }

    pub fn withdraw_offer(&mut self, id: u32) {
        match id {
            OFFER_DRAW => self.game_post(tr("Nulle"), "draw/no"),
            OFFER_TAKEBACK => self.game_post(tr("Reprise"), "takeback/no"),
            OFFER_SEEK => self.unseek(),
            n => {
                if let Some(c) = self.challenges.remove(&n) {
                    let id = s(&c["id"]);
                    self.post(
                        Req::Action(tr("Retrait du défi")),
                        &format!("/api/challenge/{id}/cancel"),
                        vec![],
                    );
                }
                self.remove_offer(n);
            }
        }
    }

    /// A public seek: the server pairs us with someone (not for BOTs).
    pub fn seek(
        &mut self,
        base_min: u32,
        inc: u32,
        rated: bool,
        color: Option<bool>,
        range: (u32, u32),
    ) {
        if self.bot {
            self.info(tr(
                "Les comptes BOT ne peuvent pas chercher d'adversaire : défiez un joueur",
            ));
            return;
        }
        if base_min == 0 && inc == 0 {
            self.info(tr("Choisissez une cadence (minutes ou incrément)"));
            return;
        }
        self.unseek();
        let mut form = vec![
            ("rated".to_string(), rated.to_string()),
            ("time".to_string(), base_min.to_string()),
            ("increment".to_string(), inc.to_string()),
            ("variant".to_string(), "standard".to_string()),
            (
                "color".to_string(),
                match color {
                    Some(true) => "white",
                    Some(false) => "black",
                    None => "random",
                }
                .to_string(),
            ),
        ];
        if range.0 > 0 || range.1 < 9999 {
            form.push((
                "ratingRange".into(),
                format!("{}-{}", range.0, range.1.min(3500)),
            ));
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.seek_stop = Some(stop.clone());
        self.expecting = true;
        let params = format!(
            "{base_min}+{inc} {}",
            if rated { tr("classée") } else { tr("amicale") }
        );
        self.set_offer(Offer {
            id: OFFER_SEEK,
            from_me: true,
            who: "Lichess".into(),
            kind: "seek".into(),
            params,
        });
        let (http, tx, ep) = (self.http.clone(), self.tx.clone(), self.epoch);
        std::thread::spawn(move || {
            let r = http.stream("POST", "/api/board/seek", &form, &stop, |_| {});
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send((ep, Ev::SeekEnded(r.err())));
            }
        });
    }

    pub fn unseek(&mut self) {
        if let Some(s) = self.seek_stop.take() {
            s.store(true, Ordering::Relaxed);
        }
        self.remove_offer(OFFER_SEEK);
    }

    pub fn challenge(
        &mut self,
        who: &str,
        base_min: u32,
        inc: u32,
        rated: bool,
        color: Option<bool>,
    ) {
        let mut form = vec![
            ("rated".to_string(), rated.to_string()),
            ("variant".to_string(), "standard".to_string()),
            ("color".to_string(), color_param(color).to_string()),
        ];
        if base_min > 0 || inc > 0 {
            form.push(("clock.limit".into(), (base_min * 60).to_string()));
            form.push(("clock.increment".into(), inc.to_string()));
        }
        self.expecting = true;
        self.post(
            Req::Challenge,
            &format!("/api/challenge/{}", enc(who.trim())),
            form,
        );
    }

    /// A game against Lichess's own AI (levels 1 to 8).
    pub fn challenge_ai(&mut self, level: u32, base_min: u32, inc: u32, color: Option<bool>) {
        let mut form = vec![
            ("level".to_string(), level.clamp(1, 8).to_string()),
            ("variant".to_string(), "standard".to_string()),
            ("color".to_string(), color_param(color).to_string()),
        ];
        if base_min > 0 || inc > 0 {
            form.push(("clock.limit".into(), (base_min * 60).to_string()));
            form.push(("clock.increment".into(), inc.to_string()));
        }
        self.expecting = true;
        self.post(Req::Challenge, "/api/challenge/ai", form);
    }

    /// Our games in progress and Lichess TV.
    pub fn refresh_games(&mut self) {
        self.lobby.games_loading = true;
        self.pending_lists = 1;
        self.spawn(Req::Tv, "GET", "/api/tv/channels", vec![]);
        if !self.lobby.guest {
            self.pending_lists += 1;
            self.spawn(Req::Playing, "GET", "/api/account/playing?nb=30", vec![]);
        }
    }

    /// A game of the "En cours" list: one of ours (play) or one to observe.
    pub fn observe(&mut self, num: u32) {
        let Some(id) = self.id_of(num) else {
            return;
        };
        let ours = self.mine.iter().any(|e| e.id == num);
        if !ours && self.follow.as_ref().is_some_and(|f| f.play && !f.ended) {
            self.info(tr("Terminez d'abord votre partie en cours"));
            return;
        }
        self.follow_game(&id, ours);
    }

    pub fn observe_player(&mut self, who: &str) {
        let who = who.trim().to_string();
        self.spawn(
            Req::CurrentGame(who.clone()),
            "GET",
            &format!("/api/user/{}/current-game?moves=false", enc(&who)),
            vec![],
        );
    }

    /// Stops observing (our own games go on on the server).
    pub fn unobserve(&mut self) {
        if let Some(f) = self.follow.take() {
            f.stop.store(true, Ordering::Relaxed);
            self.notices.push(Notice::StoppedFollowing(f.num));
        }
    }

    pub fn load_history(&mut self, who: &str) {
        let who = who.trim().to_string();
        if who.is_empty() {
            self.info(tr("Entrez un pseudo Lichess"));
            return;
        }
        self.lobby.history_loading = true;
        self.lobby.history = None;
        let (http, tx, ep) = (self.http.clone(), self.tx.clone(), self.epoch);
        let path = format!(
            "/api/games/user/{}?max=50&moves=true&clocks=false&evals=false&opening=false",
            enc(&who)
        );
        std::thread::spawn(move || {
            let mut games = Vec::new();
            let stop = AtomicBool::new(false);
            let r = http.stream("GET", &path, &[], &stop, |v| games.push(v));
            let _ = tx.send((ep, Ev::History(who, r.map(|_| games))));
        });
    }

    pub fn load_finger(&mut self, who: &str) {
        let who = who.trim().to_string();
        if who.is_empty() {
            return;
        }
        self.lobby.finger = None;
        self.spawn(
            Req::Profile(who.clone()),
            "GET",
            &format!("/api/user/{}", enc(&who)),
            vec![],
        );
    }

    /// A game of the history shown, for review (as a move list).
    pub fn load_game(&mut self, index: usize) {
        let Some(g) = self.history_games.get(index) else {
            return;
        };
        let status = status_name(&g["status"]);
        let winner = s(&g["winner"]);
        let initial = s(&g["initialFen"]);
        let ml = MoveList {
            game: String::new(),
            white: player_name(&g["players"]["white"]),
            black: player_name(&g["players"]["black"]),
            white_rating: player_rating(&g["players"]["white"]),
            black_rating: player_rating(&g["players"]["black"]),
            header: if g["rated"].as_bool() == Some(true) {
                "Rated".into()
            } else {
                "Casual".into()
            },
            sans: s(&g["moves"])
                .split_whitespace()
                .map(String::from)
                .collect(),
            result: result_of(&status, &winner),
            reason: french_status(&status, &winner),
            custom_start: !playable_variant(&variant_key(g))
                || (!initial.is_empty()
                    && start_position(&initial).hash() != Position::start().hash()),
        };
        self.notices.push(Notice::MoveList(ml));
    }

    /// The game chat (empty `to`), or a private message.
    pub fn tell(&mut self, to: &str, text: &str) {
        let to = to.trim();
        if to.is_empty() {
            let Some(f) = self.follow.as_ref().filter(|f| f.play) else {
                self.info(tr("Le chat de partie n'est possible que dans vos parties"));
                return;
            };
            let path = format!("/api/{}/game/{}/chat", self.api(), f.id);
            self.post(
                Req::Action(tr("Message")),
                &path,
                vec![
                    ("room".into(), "player".into()),
                    ("text".into(), text.to_string()),
                ],
            );
        } else {
            if self.lobby.guest {
                self.info(tr("Connectez-vous pour envoyer des messages"));
                return;
            }
            self.post(
                Req::Action(tr("Message")),
                &format!("/inbox/{}", enc(to)),
                vec![("text".into(), text.to_string())],
            );
        }
        let me = self.lobby.me.clone();
        self.lobby.push_chat(ChatMsg {
            kind: "me".into(),
            from: me,
            text: text.to_string(),
            reply_to: to.to_string(),
        });
    }

    /// The console: "GET /api/…" or "POST /api/… a=1&b=2".
    pub fn console(&mut self, cmd: &str) {
        self.lobby.log(format!("> {cmd}"));
        let mut parts = cmd.trim().splitn(3, ' ');
        let first = parts.next().unwrap_or("");
        let (method, path, body) = match first.to_ascii_uppercase().as_str() {
            "GET" | "POST" => (
                if first.eq_ignore_ascii_case("post") {
                    "POST"
                } else {
                    "GET"
                },
                parts.next().unwrap_or("").to_string(),
                parts.next().unwrap_or("").to_string(),
            ),
            _ => ("GET", first.to_string(), String::new()),
        };
        if !path.starts_with('/') {
            self.lobby.log(
                "Syntaxe : GET /api/user/pseudo, ou POST /api/challenge/pseudo rated=false&clock.limit=300"
                    .into(),
            );
            return;
        }
        let form = body
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (dec(k), dec(v)))
            .collect();
        self.spawn(Req::Console, method, &path, form);
    }

    /// Turns the account into a BOT account (irreversible, Lichess only
    /// allows it for accounts that never played).
    pub fn upgrade_bot(&mut self) {
        self.post(Req::Upgrade, "/api/bot/account/upgrade", vec![]);
    }

    // ----- OAuth (PKCE) ---------------------------------------------------------------

    /// Starts the browser login: returns the page to open. The answer comes
    /// back to a local port, then the token is fetched and the session logs in.
    pub fn start_oauth(&mut self) -> Result<String, String> {
        self.cancel_oauth();
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Port local indisponible : {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let verifier = base64url(&random_bytes(32));
        let challenge =
            base64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
        let state = base64url(&random_bytes(12));
        let redirect = format!("http://127.0.0.1:{port}/");
        let base = base_url();
        let url = format!(
            "{base}/oauth?response_type=code&client_id={CLIENT_ID}&redirect_uri={}&code_challenge_method=S256&code_challenge={challenge}&scope={}&state={state}",
            enc(&redirect),
            enc(SCOPES)
        );
        let stop = Arc::new(AtomicBool::new(false));
        self.oauth_stop = Some(stop.clone());
        self.lobby.state = ConnState::Connecting;
        self.lobby.log(tr("Connexion par le navigateur…").into());
        let (tx, ep) = (self.tx.clone(), self.epoch);
        let http = Http::new(base, None);
        std::thread::spawn(move || {
            let r = oauth_wait(&listener, &stop, &state, &redirect, &verifier, &http);
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send((ep, Ev::Token(r)));
            }
        });
        Ok(url)
    }

    pub fn cancel_oauth(&mut self) {
        if let Some(s) = self.oauth_stop.take() {
            s.store(true, Ordering::Relaxed);
            if self.lobby.state == ConnState::Connecting {
                self.lobby.state = ConnState::Disconnected;
            }
        }
    }
}

fn color_param(color: Option<bool>) -> &'static str {
    match color {
        Some(true) => "white",
        Some(false) => "black",
        None => "random",
    }
}

/// Waits for the browser to come back with the code, then gets the token.
fn oauth_wait(
    listener: &std::net::TcpListener,
    stop: &AtomicBool,
    state: &str,
    redirect: &str,
    verifier: &str,
    http: &Http,
) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(600);
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return Err(tr("Connexion annulée").into());
        }
        let (mut sock, _) = match listener.accept() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = sock.set_nonblocking(false);
        let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 4096];
        let mut req = Vec::new();
        while !req.windows(4).any(|w| w == b"\r\n\r\n") && req.len() < 16_384 {
            match sock.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(k) => req.extend_from_slice(&buf[..k]),
            }
        }
        let text = String::from_utf8_lossy(&req).to_string();
        let target = text
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/")
            .to_string();
        let query = target.split_once('?').map(|x| x.1).unwrap_or("");
        let params: HashMap<String, String> = query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (dec(k), dec(v)))
            .collect();
        if params.get("state").map(String::as_str) != Some(state) {
            // Not our answer (a favicon, another page): keep waiting.
            let _ = sock.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            continue;
        }
        let (ok, msg) = match (params.get("code"), params.get("error")) {
            (Some(_), _) => (true, tr("MyChess est connecté à Lichess. Vous pouvez fermer cette page et revenir dans l'application.")),
            _ => (false, tr("La connexion à Lichess a été refusée. Vous pouvez fermer cette page.")),
        };
        let lang = crate::i18n::current().code();
        let page = format!(
            "<!DOCTYPE html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>MyChess</title></head><body style=\"font-family:sans-serif;background:#2b2420;color:#f3ead8;text-align:center;padding-top:15vh\"><h1>MyChess</h1><p>{msg}</p></body></html>"
        );
        let _ = sock.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            )
            .as_bytes(),
        );
        if !ok {
            return Err(tr("Autorisation refusée sur Lichess").into());
        }
        let code = params.get("code").cloned().unwrap_or_default();
        let form = vec![
            ("grant_type".to_string(), "authorization_code".to_string()),
            ("code".to_string(), code),
            ("code_verifier".to_string(), verifier.to_string()),
            ("redirect_uri".to_string(), redirect.to_string()),
            ("client_id".to_string(), CLIENT_ID.to_string()),
        ];
        let v = http.json("POST", "/api/token", &form)?;
        let token = s(&v["access_token"]);
        return if token.is_empty() {
            Err(tr("Lichess n'a pas donné de jeton").into())
        } else {
            Ok(token)
        };
    }
    Err(tr("Délai dépassé : la connexion par le navigateur n'a pas abouti").into())
}

// ----- converting answers ------------------------------------------------------

/// "mate", or {"id": 30, "name": "mate"}.
fn status_name(v: &Value) -> String {
    match v {
        Value::String(t) => t.clone(),
        o => s(&o["name"]),
    }
}

fn tv_kind(channel: &str) -> GameType {
    match channel.to_ascii_lowercase().as_str() {
        "bullet" | "ultrabullet" => GameType::Lightning,
        "blitz" => GameType::Blitz,
        "rapid" | "classical" | "best" | "top rated" | "bot" | "computer" => GameType::Standard,
        _ => GameType::Variant,
    }
}

/// "5+3 · classée · blitz · vous avez les noirs".
fn challenge_params(c: &Value) -> String {
    let tc = &c["timeControl"];
    let mut parts = Vec::new();
    match s(&tc["type"]).as_str() {
        "clock" => parts.push(format!(
            "{}+{}",
            fmt_minutes(n(&tc["limit"])),
            n(&tc["increment"])
        )),
        "correspondence" => parts.push(tr!("{n} j/coup", n = n(&tc["daysPerTurn"]))),
        _ => parts.push(tr("sans pendule").into()),
    }
    parts.push(
        if c["rated"].as_bool() == Some(true) {
            tr("classée")
        } else {
            tr("amicale")
        }
        .into(),
    );
    let variant = variant_key(c);
    if playable_variant(&variant) {
        let sp = speed_label(&s(&c["speed"]));
        if !sp.is_empty() {
            parts.push(sp.into());
        }
    } else {
        parts.push(s(&c["variant"]["name"]));
    }
    match s(&c["color"]).as_str() {
        "white" => parts.push(tr("il prend les blancs").into()),
        "black" => parts.push(tr("il prend les noirs").into()),
        _ => {}
    }
    parts.join(" · ")
}

fn fmt_minutes(secs: i64) -> String {
    match secs {
        15 => "¼".into(),
        30 => "½".into(),
        45 => "¾".into(),
        90 => "1½".into(),
        s => (s / 60).to_string(),
    }
}

/// An entry of "En cours" for one of our games (nowPlaying / gameStart).
fn playing_entry(num: u32, g: &Value, me: &str) -> GameEntry {
    let opp = &g["opponent"];
    let opp_name = {
        let u = s(&opp["username"]);
        if u.is_empty() {
            let ai = n(&opp["ai"]);
            if ai > 0 {
                format!("IA-Lichess-{ai}")
            } else {
                "?".into()
            }
        } else {
            u
        }
    };
    let opp_rating = {
        let r = n(&opp["rating"]);
        if r > 0 {
            r.to_string()
        } else {
            String::new()
        }
    };
    let white = s(&g["color"]) != "black";
    let speed = s(&g["speed"]);
    let mut status = tr!("vous · {speed}", speed = speed_label(&speed));
    if g["isMyTurn"].as_bool() == Some(true) {
        status.push_str(tr(" · à vous"));
    }
    let (w, wr, b, br) = if white {
        (me.to_string(), String::new(), opp_name, opp_rating)
    } else {
        (opp_name, opp_rating, me.to_string(), String::new())
    };
    GameEntry {
        id: num,
        white: w,
        white_rating: wr,
        black: b,
        black_rating: br,
        kind: game_type(&speed, &variant_key(g)),
        rated: g["rated"].as_bool() == Some(true),
        private: false,
        base_min: 0,
        inc_secs: 0,
        status,
        examined: false,
    }
}

/// A game of `/api/games/user` as a history entry (from `who`'s side).
fn history_entry(i: usize, g: &Value, who: &str) -> HistoryEntry {
    let p = &g["players"];
    let white_name = player_name(&p["white"]);
    let is_white =
        white_name.eq_ignore_ascii_case(who) || player_id(&p["white"]) == who.to_lowercase();
    let (mine, theirs) = if is_white {
        (&p["white"], &p["black"])
    } else {
        (&p["black"], &p["white"])
    };
    let winner = s(&g["winner"]);
    let status = status_name(&g["status"]);
    let result = match winner.as_str() {
        "white" if is_white => "+",
        "black" if !is_white => "+",
        "white" | "black" => "-",
        _ if matches!(
            status.as_str(),
            "aborted" | "noStart" | "started" | "created"
        ) =>
        {
            "*"
        }
        _ => "=",
    };
    let date = g["createdAt"]
        .as_i64()
        .map(|ms| format_date(ms / 1000))
        .unwrap_or_default();
    HistoryEntry {
        slot: i.to_string(),
        result: result.into(),
        rating: player_rating(mine),
        color: if is_white { 'W' } else { 'B' },
        opp_rating: player_rating(theirs),
        opponent: player_name(theirs),
        kind: game_type(&s(&g["speed"]), &variant_key(g)),
        rated: g["rated"].as_bool() == Some(true),
        base_min: (n(&g["clock"]["initial"]) / 60) as u32,
        inc_secs: n(&g["clock"]["increment"]) as u32,
        eco: String::new(),
        end: end_code(&status).into(),
        date,
    }
}

/// "2026-12-10" from a Unix time (UTC).
pub fn format_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn account_ratings(v: &Value) -> String {
    let mut out = Vec::new();
    for key in ["bullet", "blitz", "rapid", "classical", "correspondence"] {
        let p = &v["perfs"][key];
        let games = n(&p["games"]);
        if games > 0 {
            out.push(format!("{} {}", speed_label(key), n(&p["rating"])));
        }
    }
    out.join(" · ")
}

/// A player card (like FICS "finger").
fn profile_text(v: &Value) -> String {
    let mut l = Vec::new();
    let name = s(&v["username"]);
    let title = s(&v["title"]);
    l.push(if title.is_empty() {
        name.clone()
    } else {
        format!("{title} {name}")
    });
    if v["disabled"].as_bool() == Some(true) {
        l.push(tr("Compte fermé").into());
    }
    if v["tosViolation"].as_bool() == Some(true) {
        l.push(tr("Compte signalé pour non-respect des règles").into());
    }
    if v["online"].as_bool() == Some(true) {
        l.push(tr("En ligne").into());
    } else if let Some(t) = v["seenAt"].as_i64() {
        l.push(tr!("Vu le {date}", date = format_date(t / 1000)));
    }
    if v["playing"].is_string() {
        l.push(tr("Joue en ce moment").into());
    }
    if let Some(t) = v["createdAt"].as_i64() {
        l.push(tr!("Inscrit le {date}", date = format_date(t / 1000)));
    }
    let c = &v["count"];
    if c.is_object() {
        l.push(tr!(
            "Parties : {all} ({win} gains, {draw} nulles, {loss} pertes)",
            all = n(&c["all"]),
            win = n(&c["win"]),
            draw = n(&c["draw"]),
            loss = n(&c["loss"])
        ));
    }
    l.push(String::new());
    let names = [
        ("ultraBullet", tr("Ultrabullet")),
        ("bullet", tr("Bullet")),
        ("blitz", tr("Blitz")),
        ("rapid", tr("Rapide")),
        ("classical", tr("Classique")),
        ("correspondence", tr("Correspondance")),
        ("puzzle", tr("Problèmes")),
    ];
    for (key, label) in names {
        let p = &v["perfs"][key];
        if !p.is_object() {
            continue;
        }
        let games = n(&p["games"]);
        let runs = n(&p["runs"]);
        if games == 0 && runs == 0 {
            continue;
        }
        let prov = if p["prov"].as_bool() == Some(true) {
            "?"
        } else {
            ""
        };
        l.push(if games > 0 {
            tr!(
                "{label} : {rating} ({games} parties)",
                label,
                rating = format!("{}{prov}", n(&p["rating"])),
                games
            )
        } else {
            tr!(
                "{label} : {value}",
                label,
                value = format!("{}{prov}", n(&p["rating"]))
            )
        });
    }
    let prof = &v["profile"];
    for (key, label) in [
        ("flag", tr("Pays")),
        ("location", tr("Lieu")),
        ("fideRating", "Elo FIDE"),
        ("bio", ""),
    ] {
        let t = s(&prof[key]);
        if !t.is_empty() {
            l.push(String::new());
            l.push(if label.is_empty() {
                t
            } else {
                tr!("{label} : {value}", label, value = t)
            });
        }
    }
    let url = s(&v["url"]);
    if !url.is_empty() {
        l.push(String::new());
        l.push(url);
    }
    l.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn pkce_challenge_rfc7636() {
        // RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let c =
            base64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
        assert_eq!(c, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn encoding() {
        assert_eq!(
            enc("http://127.0.0.1:80/"),
            "http%3A%2F%2F127.0.0.1%3A80%2F"
        );
        assert_eq!(dec("a%20b+c"), "a b c");
        assert_eq!(dec(&enc("é & ?")), "é & ?");
    }

    #[test]
    fn fen_to_style12() {
        let st = style12_from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1")
            .unwrap();
        assert_eq!(st.ranks[4], "----P---");
        assert!(!st.white_to_move);
        assert_eq!(st.double_push, Some(4));
        assert_eq!(st.castle, [true; 4]);
        let start = style12_from_fen(&Position::start().to_fen()).unwrap();
        assert!(start.is_start());
    }

    #[test]
    fn sans_from_uci() {
        let moves: Vec<String> = "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1"
            .split(' ')
            .map(String::from)
            .collect();
        let sans = uci_to_sans(&Position::start(), &moves);
        assert_eq!(sans, ["e4", "e5", "Nf3", "Nc6", "Bc4", "Nf6", "O-O"]);
    }

    #[test]
    fn dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_796_860_800), "2026-12-10");
    }

    #[test]
    fn history_from_json() {
        let g: Value = serde_json::from_str(
            r#"{"id":"abc","rated":true,"variant":"standard","speed":"blitz","status":"resign","winner":"black","createdAt":1796860800000,
            "players":{"white":{"user":{"name":"Alice","id":"alice"},"rating":1500},"black":{"user":{"name":"Bob","id":"bob"},"rating":1600,"provisional":true}},
            "moves":"e4 e5","clock":{"initial":300,"increment":3,"totalTime":420}}"#,
        )
        .unwrap();
        let e = history_entry(0, &g, "alice");
        assert_eq!(e.result, "-");
        assert_eq!(e.opponent, "Bob");
        assert_eq!(e.opp_rating, "1600?");
        assert_eq!((e.base_min, e.inc_secs), (5, 3));
        assert_eq!(e.kind, GameType::Blitz);
        assert_eq!(e.end_label(), "abandon");
        assert_eq!(e.date, "2026-12-10");
    }

    /// Against tools/fake_lichess.py:
    /// `python3 tools/fake_lichess.py 8088 &` then
    /// `MYCHESS_LICHESS_URL=http://127.0.0.1:8088 cargo test --bin mychess fake_server -- --ignored`
    #[test]
    #[ignore]
    fn fake_server() {
        fn wait(
            s: &mut Session,
            all: &mut Vec<Notice>,
            what: &str,
            ok: impl Fn(&Session, &[Notice]) -> bool,
        ) {
            for _ in 0..150 {
                all.extend(s.poll());
                if ok(s, all) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("timeout waiting for {what}: {:?}", s.console);
        }
        let last_board = |all: &[Notice]| -> Option<Style12> {
            all.iter().rev().find_map(|n| match n {
                Notice::Board(b) => Some((**b).clone()),
                _ => None,
            })
        };
        let mut s = Session::new();
        let mut all = Vec::new();
        s.connect(Some("lip_test".into()));
        wait(&mut s, &mut all, "login", |_, a| {
            a.iter()
                .any(|n| matches!(n, Notice::LoggedIn(m) if m == "Testeur"))
        });
        assert!(!s.bot);
        wait(&mut s, &mut all, "challenge", |s, _| {
            s.seeks.len() == 1 && s.offers.iter().any(|o| o.kind == "match" && !o.from_me)
        });
        let id = *s.seeks.keys().next().unwrap();
        s.accept_offer(id);
        wait(&mut s, &mut all, "game", |_, a| {
            last_board(a).is_some_and(|b| b.relation == 1 && b.is_start())
        });
        assert!(all
            .iter()
            .any(|n| matches!(n, Notice::GameInfo { rated: true, .. })));
        assert!(s.seeks.is_empty(), "accepted challenge leaves the list");
        let mut pos = Position::start();
        for (mine, theirs) in [("e2e4", "e7e5"), ("g1f3", "b8c6"), ("f1c4", "g8f6")] {
            let m = pos.parse_uci(mine).unwrap();
            pos = pos.make_move(m);
            s.send_move(m);
            let r = pos.parse_uci(theirs).unwrap();
            pos = pos.make_move(r);
            let want = style12_from_fen(&pos.to_fen()).unwrap().ranks;
            wait(&mut s, &mut all, theirs, |_, a| {
                last_board(a).is_some_and(|b| b.ranks == want && b.relation == 1)
            });
        }
        assert!(all
            .iter()
            .any(|n| matches!(n, Notice::Chat(c) if c.from == "Alice")));
        // Alice offers a draw after three moves.
        wait(&mut s, &mut all, "draw offer", |s, _| {
            s.offers.iter().any(|o| o.kind == "draw" && !o.from_me)
        });
        s.accept_offer(OFFER_DRAW);
        wait(&mut s, &mut all, "end", |_, a| {
            a.iter()
                .any(|n| matches!(n, Notice::GameEnd(e) if e.result == "1/2-1/2"))
        });
        // History, player card, TV.
        s.load_history("Testeur");
        wait(&mut s, &mut all, "history", |s, _| {
            s.history.as_ref().is_some_and(|h| h.2.len() == 3)
        });
        all.clear();
        s.load_game(2);
        wait(&mut s, &mut all, "moves", |_, a| {
            a.iter()
                .any(|n| matches!(n, Notice::MoveList(m) if m.sans.len() == 7 && m.result == "1-0"))
        });
        s.load_finger("Bob");
        wait(&mut s, &mut all, "card", |s, _| {
            s.finger
                .as_ref()
                .is_some_and(|f| f.1.contains("Blitz : 1720"))
        });
        s.refresh_games();
        wait(&mut s, &mut all, "tv", |s, _| {
            !s.games_loading && s.games.len() >= 3
        });
        // Observe a TV game: its moves arrive.
        let tv = s
            .games
            .iter()
            .find(|g| g.status.contains("Blitz"))
            .unwrap()
            .id;
        all.clear();
        s.observe(tv);
        wait(&mut s, &mut all, "observed move", |_, a| {
            last_board(a)
                .is_some_and(|b| b.relation == 0 && b.ranks[4] == "----P---" && !b.white_to_move)
        });
        s.unobserve();
        // OAuth: the fake /oauth sends the browser straight back.
        let url = s.start_oauth().unwrap();
        std::thread::spawn(move || {
            let _ = ureq::get(&url).call();
        });
        all.clear();
        wait(&mut s, &mut all, "oauth login", |s, a| {
            s.new_token.is_some() || a.iter().any(|n| matches!(n, Notice::LoggedIn(_)))
        });
        assert_eq!(s.new_token.as_deref(), Some("lip_test"));
        s.disconnect();
    }
}
