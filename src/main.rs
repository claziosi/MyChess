//! MyChess: a cross-platform chess game (Android, iOS, Windows, macOS, Linux)
//! written in Rust with macroquad. All rules live in the `chess-engine` crate;
//! this crate handles layout, input and rendering.

mod assets;
mod clock;
mod external;
mod opponents;
mod review_ui;
mod series;
mod training;
mod ui;
mod wood;

use assets::{Fonts, PieceArt, PieceSet, Portraits};
use chess_engine::nnue::Network;
use chess_engine::{
    Color as Side, DrawReason, Game, GameStatus, Move, MoveKind, Piece, PieceKind, Searcher, Square,
};
use clock::{format_time, Clock, TimeControl, TIME_CONTROLS};
use external::{ExtStats, Score, SfStrength, SharedEngine, Source, UciEngine};
use macroquad::prelude::*;
use opponents::OPPONENTS;
use series::{Outcome, Record, Series, SERIES_LENGTHS};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use ui::*;

const MOVE_ANIM_SECS: f64 = 0.22;
/// Custom time control steps: base minutes and increment seconds.
const CUSTOM_BASES: [u32; 16] = [1, 2, 3, 4, 5, 7, 10, 12, 15, 20, 25, 30, 45, 60, 90, 120];
const CUSTOM_INCS: [u32; 12] = [0, 1, 2, 3, 5, 7, 10, 15, 20, 30, 45, 60];
/// Engine matches: pause between two games of a series.
const AUTO_NEXT_SECS: f64 = 4.0;
/// Portrait layout: height (in text units) of the status + moves block and
/// of the button grid under the board.
const PORTRAIT_INFO_UNITS: f32 = 3.6;
const PORTRAIT_BUTTONS_UNITS: f32 = 8.6;

// ----- state -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    VsComputer,
    TwoPlayers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    NewGame,
    Undo,
    Resign,
    ToggleMode,
    OpenSetup,
    TogglePieces,
    Flip,
    SavePgn,
    ViewStart,
    ViewPrev,
    ViewNext,
    ViewEnd,
    ViewPly(usize),
    /// Engine match: the player takes over MyChess's side.
    TakeOver,
    /// The NNUE training screen (desktop).
    OpenTraining,
    /// Game review (score out of 100, errors, better moves).
    OpenReview,
}

/// Who the human plays against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rival {
    /// One of the built-in characters (index in `OPPONENTS`).
    Bot(usize),
    /// Stockfish, run as an external program (desktop only).
    Stockfish(SfStrength),
}

/// Choices being edited in the setup screen.
#[derive(Clone, Copy)]
struct Setup {
    /// 0: choose the opponent, 1: time control, series, colors, threads.
    step: u8,
    rival: Rival,
    tc: Option<TimeControl>,
    length: usize,
    human: Side,
    threads: usize,
    /// Our engine plays instead of the human (engine against engine).
    autoplay: bool,
    /// Custom time control being edited (base seconds, increment).
    custom: TimeControl,
    /// The custom time control is the one chosen.
    custom_on: bool,
    /// MyChess at full strength evaluates with the trained network.
    use_nnue: bool,
}

struct AiJob {
    rx: Receiver<Option<Move>>,
    started: f64,
    stop: Arc<AtomicBool>,
}

impl Drop for AiJob {
    /// A dropped job (new game, undo...) stops its search right away.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Search statistics shown discreetly under the computer's name.
#[derive(Clone, Copy)]
struct ThinkStats {
    nps: u64,
    depth: u32,
    threads: usize,
    nodes: u64,
    /// Evaluation from White's point of view.
    score: Option<Score>,
}

/// Our engine's score (side to move) as a display score for White.
fn own_score(score: i32, white_to_move: bool) -> Score {
    let s = if white_to_move { score } else { -score };
    if s.abs() >= chess_engine::search::MATE_BOUND {
        let plies = chess_engine::search::MATE - s.abs();
        let moves = (plies + 1) / 2;
        Score::Mate(if s > 0 { moves } else { -moves })
    } else {
        Score::Cp(s)
    }
}

/// "+0,35", "−1,20", "M5", "−M3" (White's point of view).
fn score_label(s: Score) -> String {
    match s {
        Score::Cp(cp) => {
            let sign = if cp > 0 {
                "+"
            } else if cp < 0 {
                "−"
            } else {
                ""
            };
            if cp.abs() >= 1000 {
                format!("{sign}{},{}", cp.abs() / 100, cp.abs() % 100 / 10)
            } else {
                format!("{sign}{},{:02}", cp.abs() / 100, cp.abs() % 100)
            }
        }
        Score::Mate(m) if m >= 0 => format!("M{m}"),
        Score::Mate(m) => format!("−M{}", -m),
    }
}

/// Transposition table size for the in-app engine.
const ENGINE_HASH_MB: usize = 32;

/// Pieces sliding from one square to another.
struct Anim {
    slides: Vec<(Piece, Square, Square)>,
    start: f64,
}

struct App {
    game: Game,
    mode: Mode,
    human: Side,
    rival: Rival,
    /// The setup screen (opponent, time control, series...), when open.
    setup: Option<Setup>,
    tc: Option<TimeControl>,
    clock: Option<Clock>,
    series: Series,
    /// Search threads for our engine (and Stockfish at full strength).
    threads: usize,
    /// Ply shown while reviewing the game (`None` = live position).
    view: Option<usize>,
    /// The side that resigned, or whose flag fell.
    resigned: Option<Side>,
    flagged: Option<Side>,
    /// The finished game was added to the series.
    recorded: bool,
    stockfish_source: Option<Source>,
    stockfish: SharedEngine,
    /// Tells the Stockfish thread to start a new game.
    stockfish_new_game: Arc<AtomicBool>,
    ext_stats: Arc<Mutex<Option<ExtStats>>>,
    /// A short message (e.g. "saved to ..."), with the time it appeared.
    toast: Option<(String, f64)>,
    piece_set: PieceSet,
    /// When true, black is shown at the bottom.
    flipped: bool,
    selected: Option<Square>,
    targets: Vec<Move>,
    /// Square where a drag started, if the user is dragging a piece.
    dragging: Option<Square>,
    /// Pawn move waiting for the user to choose a promotion piece.
    promotion: Option<(Square, Square)>,
    /// The promotion picker ignores the tap that opened it.
    promotion_armed: bool,
    /// The end-of-game card was closed by the user.
    result_dismissed: bool,
    ai: Option<AiJob>,
    anim: Option<Anim>,
    /// The engine is kept between moves so its hash table stays warm.
    searcher: Arc<Mutex<Searcher>>,
    stats: Arc<Mutex<Option<ThinkStats>>>,
    /// Engine against engine: MyChess plays the `human` side.
    autoplay: bool,
    /// When the finished game ended (to start the next one automatically).
    ended_at: Option<f64>,
    /// Our engine when it plays for the human side (its own hash table).
    own_searcher: Arc<Mutex<Searcher>>,
    own_stats: Arc<Mutex<Option<ThinkStats>>>,
    custom_tc: TimeControl,
    /// NNUE training in the background (desktop).
    training: training::Training,
    /// The training screen is open.
    training_open: bool,
    training_threads: usize,
    /// The latest trained network and its generation.
    nnue: Option<(Arc<Network>, u32)>,
    /// MyChess at full strength uses `nnue` instead of the classic evaluation.
    use_nnue: bool,
    /// Game review, when open.
    review: Option<review_ui::ReviewState>,
}

/// Graphics resources that depend on the screen size.
struct Gfx {
    fonts: Fonts,
    art: PieceArt,
    portraits: Portraits,
    board: Option<(u32, u32, Texture2D)>,
    backdrop: Option<(u32, u32, Texture2D)>,
}

impl Gfx {
    fn board(&mut self, sq: u32, border: u32) -> &Texture2D {
        let stale = self
            .board
            .as_ref()
            .is_none_or(|(s, b, _)| *s != sq || *b != border);
        if stale {
            self.board = Some((sq, border, wood::board_texture(sq, border)));
        }
        &self.board.as_ref().unwrap().2
    }

    fn backdrop(&mut self, w: u32, h: u32) -> &Texture2D {
        let stale = self
            .backdrop
            .as_ref()
            .is_none_or(|(bw, bh, _)| *bw != w || *bh != h);
        if stale {
            self.backdrop = Some((w, h, wood::backdrop_texture(w, h)));
        }
        &self.backdrop.as_ref().unwrap().2
    }
}

/// Landscape side panel proportions, in units (see `draw_panels`).
const PANEL_STRIP_UNITS: f32 = 3.0;
const PANEL_NAV_UNITS: f32 = 1.6;
const PANEL_BUTTON_UNITS: f32 = 1.9;
const PANEL_BUTTON_GAP: f32 = 0.45;
/// Room kept for at least a few moves of the score sheet.
const PANEL_MIN_MOVES_UNITS: f32 = 4.0;

/// Screen geometry computed every frame (handles rotation and resizing).
#[derive(Clone, Copy)]
struct Layout {
    portrait: bool,
    /// Top-left of the 8x8 playing area.
    board_x: f32,
    board_y: f32,
    sq: f32,
    border: f32,
    /// Base text size.
    unit: f32,
    /// Landscape: side panel. Portrait: area below the board.
    panel: Rect,
    /// Player strips (top = opponent side of the board).
    top_strip: Rect,
    bottom_strip: Rect,
}

impl Layout {
    fn compute() -> Layout {
        let (w, h) = (screen_width(), screen_height());
        let m = (w.min(h) * 0.025).max(8.0);
        if w > h * 1.1 {
            // Landscape: board on the left, panel on the right.
            let panel_w = (w * 0.36).clamp(260.0, 620.0);
            let avail_w = w - panel_w - 3.0 * m;
            let avail_h = h - 2.0 * m;
            let total = avail_w.min(avail_h);
            let sq = (total / (8.0 + 2.0 * 0.42)).floor();
            let border = (sq * 0.42).floor();
            let size = 8.0 * sq + 2.0 * border;
            let bx = (m + (avail_w - size) / 2.0).floor();
            let by = ((h - size) / 2.0).floor();
            let panel = Rect::new(w - panel_w - m, m, panel_w, h - 2.0 * m);
            let unit = (panel_w / 22.0).clamp(12.0, 22.0).round();
            let strip_h = unit * PANEL_STRIP_UNITS;
            Layout {
                portrait: false,
                board_x: bx + border,
                board_y: by + border,
                sq,
                border,
                unit,
                panel,
                top_strip: Rect::new(
                    panel.x + unit,
                    panel.y + unit * 4.2,
                    panel.w - 2.0 * unit,
                    strip_h,
                ),
                bottom_strip: Rect::new(panel.x + unit, 0.0, panel.w - 2.0 * unit, strip_h),
            }
        } else {
            // Portrait (phones): strips above/below the board, panel underneath.
            let unit = (w.min(h * 0.6) / 24.0).clamp(13.0, 34.0).round();
            let strip_h = unit * 2.6;
            let safe_top = m * 2.5; // room for status bars / notches
            let below = PORTRAIT_INFO_UNITS * unit + PORTRAIT_BUTTONS_UNITS * unit;
            let gap = m * 0.6;
            let avail_w = w - 2.0 * m;
            let avail_h = h - safe_top - 2.0 * strip_h - below - 4.0 * gap - m;
            let total = avail_w.min(avail_h);
            let sq = (total / (8.0 + 2.0 * 0.42)).floor();
            let border = (sq * 0.42).floor();
            let size = 8.0 * sq + 2.0 * border;
            // Center the whole column vertically in the remaining space.
            let content = 2.0 * strip_h + size + below + 3.0 * gap;
            let top = (safe_top + (h - safe_top - m - content) * 0.45)
                .max(safe_top)
                .floor();
            let bx = ((w - size) / 2.0).floor();
            let by = (top + strip_h + gap).floor();
            let top_strip = Rect::new(bx, top, size, strip_h);
            let bottom_strip = Rect::new(bx, by + size + gap, size, strip_h);
            let py = bottom_strip.y + strip_h + gap;
            let panel = Rect::new(bx, py, size, below);
            Layout {
                portrait: true,
                board_x: bx + border,
                board_y: by + border,
                sq,
                border,
                unit,
                panel,
                top_strip,
                bottom_strip,
            }
        }
    }

    fn board_rect(&self) -> Rect {
        Rect::new(
            self.board_x - self.border,
            self.board_y - self.border,
            8.0 * self.sq + 2.0 * self.border,
            8.0 * self.sq + 2.0 * self.border,
        )
    }

    fn play_area(&self) -> Rect {
        Rect::new(self.board_x, self.board_y, 8.0 * self.sq, 8.0 * self.sq)
    }
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::White => "Blancs",
        Side::Black => "Noirs",
    }
}

/// Positions per second, in the French style: "850 k pos/s", "1,2 M pos/s".
fn format_nps(nps: u64) -> String {
    if nps >= 1_000_000 {
        format!("{:.1} M pos/s", nps as f64 / 1e6).replace('.', ",")
    } else {
        format!("{} k pos/s", nps / 1000)
    }
}

/// All the processor threads, up to 16.
/// Logical processors of the machine (at most 64).
fn max_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 64)
}

/// By default the engine uses every processor, up to 16.
fn default_threads() -> usize {
    max_threads().min(16)
}

/// Thread counts offered in the setup: powers of two, then the maximum.
fn thread_choices() -> Vec<usize> {
    let max = max_threads();
    let mut v: Vec<usize> = (0..7).map(|i| 1 << i).filter(|&n| n < max).collect();
    v.push(max);
    v
}

const DESKTOP: bool = cfg!(not(any(target_os = "android", target_os = "ios")));

/// "12,3 M", "850 k", "920".
fn format_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} G", n as f64 / 1e9).replace('.', ",")
    } else if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1e6).replace('.', ",")
    } else if n >= 10_000 {
        format!("{} k", n / 1000)
    } else {
        n.to_string()
    }
}

fn threads_label(n: usize) -> String {
    if n > 1 {
        format!("{n} threads")
    } else {
        "1 thread".to_string()
    }
}

fn piece_points(kind: PieceKind) -> i32 {
    match kind {
        PieceKind::Pawn => 1,
        PieceKind::Knight | PieceKind::Bishop => 3,
        PieceKind::Rook => 5,
        PieceKind::Queen => 9,
        PieceKind::King => 0,
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl App {
    fn new() -> App {
        // Desktop debugging aid: start from a custom position.
        let game = std::env::var("MYCHESS_FEN")
            .ok()
            .and_then(|fen| chess_engine::Position::from_fen(&fen).ok())
            .map(Game::from_position)
            .unwrap_or_default();
        App {
            game,
            mode: Mode::VsComputer,
            human: Side::White,
            rival: Rival::Bot(3),
            setup: None,
            tc: None,
            clock: None,
            series: Series::new(1),
            threads: default_threads(),
            view: None,
            resigned: None,
            flagged: None,
            recorded: false,
            stockfish_source: external::find_stockfish(),
            stockfish: Arc::new(Mutex::new(None)),
            stockfish_new_game: Arc::new(AtomicBool::new(true)),
            ext_stats: Arc::new(Mutex::new(None)),
            toast: None,
            piece_set: PieceSet::Classic,
            flipped: false,
            selected: None,
            targets: Vec::new(),
            dragging: None,
            promotion: None,
            promotion_armed: false,
            result_dismissed: false,
            ai: None,
            anim: None,
            searcher: Arc::new(Mutex::new(Searcher::new(ENGINE_HASH_MB))),
            stats: Arc::new(Mutex::new(None)),
            autoplay: false,
            ended_at: None,
            own_searcher: Arc::new(Mutex::new(Searcher::new(ENGINE_HASH_MB))),
            own_stats: Arc::new(Mutex::new(None)),
            custom_tc: TimeControl::new(15, 10),
            training: training::Training::new(),
            training_open: false,
            training_threads: default_threads(),
            nnue: if DESKTOP {
                training::load_network()
            } else {
                None
            },
            use_nnue: false,
            review: None,
        }
    }

    /// The network MyChess at full strength plays with, if NNUE is chosen.
    fn engine_net(&self) -> Option<Arc<Network>> {
        if self.use_nnue {
            self.nnue.as_ref().map(|(n, _)| n.clone())
        } else {
            None
        }
    }

    /// "MyChess" or "MyChess NNUE g3".
    fn engine_label(&self) -> String {
        match (&self.nnue, self.use_nnue) {
            (Some((_, g)), true) => format!("MyChess NNUE g{g}"),
            _ => "MyChess".to_string(),
        }
    }

    fn reset_selection(&mut self) {
        self.selected = None;
        self.targets.clear();
        self.dragging = None;
        self.promotion = None;
    }

    fn new_game(&mut self) {
        self.game = Game::new();
        self.review = None;
        self.ai = None; // a running search is stopped and its result dropped
        self.anim = None;
        *self.stats.lock().unwrap() = None;
        *self.ext_stats.lock().unwrap() = None;
        *self.own_stats.lock().unwrap() = None;
        self.ended_at = None;
        // Clearing waits for a stopped search to release the engine, so do it
        // off the UI thread.
        for searcher in [self.searcher.clone(), self.own_searcher.clone()] {
            std::thread::spawn(move || searcher.lock().unwrap().clear());
        }
        self.stockfish_new_game.store(true, Ordering::Relaxed);
        self.clock = self.tc.map(Clock::new);
        self.resigned = None;
        self.flagged = None;
        self.recorded = false;
        self.view = None;
        self.result_dismissed = false;
        self.flipped = self.mode == Mode::VsComputer && self.human == Side::Black;
        self.reset_selection();
    }

    /// Starts a series with the setup's choices.
    fn start_series(&mut self, s: Setup) {
        self.rival = s.rival;
        self.tc = s.tc;
        self.human = s.human;
        self.threads = s.threads;
        self.autoplay = s.autoplay;
        self.custom_tc = s.custom;
        self.use_nnue = s.use_nnue && self.nnue.is_some();
        self.mode = Mode::VsComputer;
        self.series = Series::new(s.length);
        self.new_game();
    }

    /// Next game of the series: same opponent, colors swapped.
    fn next_game(&mut self) {
        if self.series.is_finished() {
            self.series = Series::new(self.series.length);
        } else {
            self.human = self.human.opposite();
        }
        self.new_game();
    }

    /// Number of the game on the board within the series (1-based).
    fn game_number(&self) -> usize {
        self.series.records.len() + usize::from(!self.recorded)
    }

    /// Who plays the `human` side.
    fn own_name(&self) -> String {
        if self.autoplay {
            self.engine_label()
        } else {
            "Joueur".to_string()
        }
    }

    fn rival_name(&self) -> String {
        match self.rival {
            Rival::Bot(i) => OPPONENTS[i].name.to_string(),
            Rival::Stockfish(SfStrength::Elo(e)) => format!("Stockfish {e}"),
            Rival::Stockfish(SfStrength::Full) => "Stockfish".to_string(),
        }
    }

    /// Winner (`None` for a draw) and how the game ended, once it is over.
    fn result(&self) -> Option<(Option<Side>, String)> {
        if let Some(s) = self.resigned {
            return Some((
                Some(s.opposite()),
                format!("Les {} abandonnent", side_name(s).to_lowercase()),
            ));
        }
        if let Some(s) = self.flagged {
            // No mating material left for the opponent: the game is drawn.
            let pos = self.game.position();
            if pos.occupancy(s.opposite()).count_ones() == 1 {
                return Some((None, "temps écoulé, mat impossible".to_string()));
            }
            return Some((
                Some(s.opposite()),
                format!("temps écoulé pour les {}", side_name(s).to_lowercase()),
            ));
        }
        match self.game.status() {
            GameStatus::Ongoing => None,
            GameStatus::Checkmate { winner } => Some((Some(winner), "échec et mat".to_string())),
            GameStatus::Draw(r) => Some((None, draw_reason(r).to_string())),
        }
    }

    fn is_over(&self) -> bool {
        self.result().is_some()
    }

    /// The game in PGN, with its result so far.
    fn game_pgn(&self) -> String {
        let (white, black) = match self.mode {
            Mode::TwoPlayers => ("Joueur 1".to_string(), "Joueur 2".to_string()),
            Mode::VsComputer if self.human == Side::White => (self.own_name(), self.rival_name()),
            Mode::VsComputer => (self.rival_name(), self.own_name()),
        };
        let result = match self.result() {
            None => "*",
            Some((None, _)) => "1/2-1/2",
            Some((Some(Side::White), _)) => "1-0",
            Some((Some(Side::Black), _)) => "0-1",
        };
        let mut tags = vec![
            (
                "Event",
                format!("{} contre {}", self.own_name(), self.rival_name()),
            ),
            ("Site", "MyChess".to_string()),
            ("Date", self.series.date.clone()),
            ("Round", self.game_number().to_string()),
            ("White", white),
            ("Black", black),
        ];
        if let Some(tc) = self.tc {
            tags.push(("TimeControl", tc.pgn()));
        }
        if let Some((_, why)) = self.result() {
            tags.push(("Termination", why));
        }
        self.game.to_pgn(&tags, result)
    }

    /// Per-frame bookkeeping: clocks, flag fall, recording finished games.
    fn tick(&mut self) {
        let now = get_time();
        if self.result().is_none() {
            if let Some(c) = self.clock.as_mut() {
                // As online: the clocks start once White has made a move.
                if self.game.ply_count() > 0 {
                    c.start(self.game.side_to_move(), now);
                }
                if let Some(side) = c.flagged(now) {
                    c.stop(now);
                    self.flagged = Some(side);
                }
            }
        }
        if let Some((winner, _)) = self.result() {
            if let Some(c) = self.clock.as_mut() {
                c.stop(now);
            }
            if !self.recorded && self.mode == Mode::VsComputer {
                let pgn = self.game_pgn();
                self.recorded = true;
                self.ended_at = Some(now);
                let outcome = match winner {
                    None => Outcome::Draw,
                    Some(w) if w == self.human => Outcome::Win,
                    Some(_) => Outcome::Loss,
                };
                self.series.records.push(Record { outcome, pgn });
                if self.autoplay && DESKTOP {
                    // Engine matches keep every game without asking.
                    self.save_pgn();
                }
            }
            // Engine matches go on by themselves.
            if self.autoplay
                && !self.series.is_finished()
                && self.view.is_none()
                && self.ended_at.is_some_and(|t| now - t > AUTO_NEXT_SECS)
            {
                self.next_game();
            }
        }
        // A training round finished: its network is the one to play with now.
        let fresh_net = self.training.new_net.lock().unwrap().take();
        if let Some((net, generation)) = fresh_net {
            self.nnue = Some((net, generation));
            self.toast = Some((format!("Réseau NNUE : génération {generation} prête"), now));
        }
        if self.toast.as_ref().is_some_and(|(_, t)| now - t > 5.0) {
            self.toast = None;
        }
    }

    /// Saves the game and the whole series as PGN files (desktop).
    fn save_pgn(&mut self) {
        let base = format!(
            "{}_{}",
            self.series.stamp,
            series::file_safe(&self.rival_name())
        );
        let game_name = format!("{base}_partie{}.pgn", self.game_number());
        let mut all = self.series.all_pgn();
        if !self.recorded {
            all.push_str(&self.game_pgn());
        }
        let msg = match (
            series::save_file(&game_name, &self.game_pgn()),
            series::save_file(&format!("{base}_serie.pgn"), &all),
        ) {
            (Ok(p), Ok(_)) => format!(
                "Partie et série enregistrées dans {}",
                p.parent()
                    .map_or(String::new(), |d| d.display().to_string())
            ),
            _ => "Impossible d'enregistrer le fichier PGN".to_string(),
        };
        self.toast = Some((msg, get_time()));
    }

    /// The position on the board: the live one, or the one being reviewed.
    fn shown_position(&self) -> &chess_engine::Position {
        match self.view {
            Some(p) => self.game.position_at(p),
            None => self.game.position(),
        }
    }

    fn shown_last_move(&self) -> Option<Move> {
        match self.view {
            Some(0) => None,
            Some(p) => self.game.moves().get(p - 1).copied(),
            None => self.game.last_move(),
        }
    }

    fn set_view(&mut self, ply: usize) {
        let n = self.game.ply_count();
        self.view = (ply < n).then_some(ply);
        self.reset_selection();
    }

    fn is_human_turn(&self) -> bool {
        self.mode == Mode::TwoPlayers || (!self.autoplay && self.game.side_to_move() == self.human)
    }

    fn undo(&mut self) {
        if self.flagged.is_some() {
            return; // time is up: no taking back
        }
        if self.recorded {
            self.series.records.pop();
            self.recorded = false;
        }
        self.resigned = None;
        self.view = None;
        self.ai = None;
        self.anim = None;
        self.result_dismissed = false;
        self.reset_selection();
        match self.mode {
            Mode::TwoPlayers => {
                self.game.undo();
            }
            Mode::VsComputer => {
                // Take back moves until it is the human's turn again.
                if self.game.undo() {
                    while self.game.side_to_move() != self.human && self.game.undo() {}
                }
            }
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::NewGame => self.new_game(),
            Action::Undo => self.undo(),
            Action::Resign => {
                if !self.is_over() {
                    self.resigned = Some(match self.mode {
                        Mode::VsComputer => self.human,
                        Mode::TwoPlayers => self.game.side_to_move(),
                    });
                    self.ai = None;
                }
            }
            Action::SavePgn => self.save_pgn(),
            Action::TakeOver => {
                self.autoplay = false;
                self.ai = None;
            }
            Action::OpenTraining => self.training_open = true,
            Action::OpenReview => self.open_review(),
            Action::ViewStart => self.set_view(0),
            Action::ViewPrev => {
                let cur = self.view.unwrap_or(self.game.ply_count());
                self.set_view(cur.saturating_sub(1));
            }
            Action::ViewNext => {
                if let Some(p) = self.view {
                    self.set_view(p + 1);
                }
            }
            Action::ViewEnd => self.set_view(usize::MAX),
            Action::ViewPly(p) => self.set_view(p),
            Action::ToggleMode => {
                self.autoplay = false;
                self.mode = match self.mode {
                    Mode::VsComputer => Mode::TwoPlayers,
                    Mode::TwoPlayers => Mode::VsComputer,
                };
                self.new_game();
            }
            Action::OpenSetup => {
                self.setup = Some(Setup {
                    step: 1,
                    rival: self.rival,
                    tc: self.tc,
                    length: self.series.length,
                    human: self.human,
                    threads: self.threads,
                    autoplay: self.autoplay,
                    custom: self.custom_tc,
                    custom_on: self.tc.is_some_and(|tc| !TIME_CONTROLS.contains(&tc)),
                    use_nnue: self.use_nnue,
                })
            }
            Action::TogglePieces => self.piece_set = self.piece_set.next(),
            Action::Flip => self.flipped = !self.flipped,
        }
    }

    /// Plays a legal move, optionally with a sliding animation.
    fn play(&mut self, m: Move, animate: bool) {
        let pos = *self.game.position();
        if self.is_over() || self.game.play(m).is_err() {
            return;
        }
        if let Some(c) = self.clock.as_mut() {
            c.moved(pos.side_to_move(), get_time());
        }
        self.view = None;
        self.anim = None;
        if animate {
            if let Some(p) = pos.piece_at(m.from) {
                let mut slides = vec![(p, m.from, m.to)];
                let rank = m.from.rank();
                let rook = Piece::new(p.color, PieceKind::Rook);
                match m.kind {
                    MoveKind::CastleKingside => {
                        slides.push((rook, Square::new(7, rank), Square::new(5, rank)))
                    }
                    MoveKind::CastleQueenside => {
                        slides.push((rook, Square::new(0, rank), Square::new(3, rank)))
                    }
                    _ => {}
                }
                self.anim = Some(Anim {
                    slides,
                    start: get_time(),
                });
            }
        }
    }

    // ----- AI ------------------------------------------------------------------

    fn update_ai(&mut self) {
        if self.mode != Mode::VsComputer || self.is_over() {
            self.ai = None;
            return;
        }
        if self.game.side_to_move() == self.human && !self.autoplay {
            return;
        }
        match &self.ai {
            None => self.start_ai(),
            Some(job) => {
                // Leave a short pause so the player's own move is seen first.
                if get_time() - job.started < 0.45 {
                    return;
                }
                match job.rx.try_recv() {
                    Ok(Some(m)) => {
                        self.ai = None;
                        self.play(m, true);
                    }
                    Ok(None) | Err(TryRecvError::Disconnected) => self.ai = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
    }

    /// Starts the computer's thinking on a background thread, so the UI
    /// never freezes.
    fn start_ai(&mut self) {
        let pos = *self.game.position();
        let stop = Arc::new(AtomicBool::new(false));
        let job_stop = stop.clone();
        let (tx, rx) = mpsc::channel();
        let now = get_time();
        let side = pos.side_to_move();
        let white = side == Side::White;
        let threads = self.threads;
        if self.autoplay && side == self.human {
            // MyChess at full strength, on all the chosen threads.
            let mut level = chess_engine::strength(chess_engine::MAX_STRENGTH);
            level.time = match &self.clock {
                Some(c) => std::time::Duration::from_secs_f64(c.budget(side, now)),
                None => std::time::Duration::from_secs(5),
            };
            let history = self.game.history_hashes();
            let (searcher, stats) = (self.own_searcher.clone(), self.own_stats.clone());
            let net = self.engine_net();
            std::thread::spawn(move || {
                let mut searcher = searcher.lock().unwrap();
                if searcher.threads() != threads {
                    searcher.set_threads(threads);
                }
                searcher.set_network(net);
                let m = chess_engine::think(&mut searcher, &pos, &history, level, stop, |i| {
                    *stats.lock().unwrap() = Some(ThinkStats {
                        nps: i.nps(),
                        depth: i.depth,
                        threads,
                        nodes: i.nodes,
                        score: Some(own_score(i.score, white)),
                    });
                });
                let _ = tx.send(m);
            });
            self.ai = Some(AiJob {
                rx,
                started: now,
                stop: job_stop,
            });
            return;
        }
        match self.rival {
            Rival::Bot(i) => {
                let mut level = chess_engine::strength(OPPONENTS[i].strength);
                let full = OPPONENTS[i].strength >= chess_engine::MAX_STRENGTH;
                if let Some(c) = &self.clock {
                    let budget = std::time::Duration::from_secs_f64(c.budget(side, now));
                    level.time = if full { budget } else { level.time.min(budget) };
                } else if full {
                    // Without a clock, the strongest opponent takes its time.
                    level.time = std::time::Duration::from_secs(5);
                }
                // The weaker characters are limited by depth: one thread is enough.
                let threads = if level.depth.is_some_and(|d| d <= 6) {
                    1
                } else {
                    threads
                };
                let history = self.game.history_hashes();
                let (searcher, stats) = (self.searcher.clone(), self.stats.clone());
                // Only the full-strength character uses the network.
                let net = if full { self.engine_net() } else { None };
                std::thread::spawn(move || {
                    let mut searcher = searcher.lock().unwrap();
                    if searcher.threads() != threads {
                        searcher.set_threads(threads);
                    }
                    searcher.set_network(net);
                    let m = chess_engine::think(&mut searcher, &pos, &history, level, stop, |i| {
                        *stats.lock().unwrap() = Some(ThinkStats {
                            nps: i.nps(),
                            depth: i.depth,
                            threads,
                            nodes: i.nodes,
                            score: Some(own_score(i.score, white)),
                        });
                    });
                    let _ = tx.send(m);
                });
            }
            Rival::Stockfish(strength) => {
                let Some(source) = self.stockfish_source.clone() else {
                    return;
                };
                // Same opening book as MyChess, for a fair match.
                let seed = (get_time() * 1e6) as u64 ^ self.game.ply_count() as u64;
                if let Some(m) = chess_engine::book::book_move(&pos, seed) {
                    let _ = tx.send(Some(m));
                    self.ai = Some(AiJob {
                        rx,
                        started: now,
                        stop: job_stop,
                    });
                    return;
                }
                let go = match &self.clock {
                    Some(c) => format!(
                        "wtime {} btime {} winc {} binc {}",
                        (c.remaining(Side::White, now) * 1000.0) as u64,
                        (c.remaining(Side::Black, now) * 1000.0) as u64,
                        c.tc.inc_secs * 1000,
                        c.tc.inc_secs * 1000
                    ),
                    None => "movetime 3000".to_string(),
                };
                let moves = self.game.moves().to_vec();
                let engine = self.stockfish.clone();
                let new_game = self.stockfish_new_game.clone();
                let stats = self.ext_stats.clone();
                std::thread::spawn(move || {
                    let mut guard = engine.lock().unwrap();
                    if guard.is_none() {
                        match UciEngine::start(&source) {
                            Ok(e) => *guard = Some(e),
                            Err(_) => {
                                let _ = tx.send(None);
                                return;
                            }
                        }
                    }
                    let e = guard.as_mut().unwrap();
                    if new_game.swap(false, Ordering::Relaxed) {
                        e.configure(strength, threads, 64);
                        e.new_game();
                    }
                    let m = e.think(&moves, &go, &stop, &stats, &pos);
                    let _ = tx.send(m);
                });
            }
        }
        self.ai = Some(AiJob {
            rx,
            started: now,
            stop: job_stop,
        });
    }

    // ----- geometry ------------------------------------------------------------

    fn square_at(&self, l: &Layout, pos: Vec2) -> Option<Square> {
        let fx = ((pos.x - l.board_x) / l.sq).floor();
        let fy = ((pos.y - l.board_y) / l.sq).floor();
        if !(0.0..8.0).contains(&fx) || !(0.0..8.0).contains(&fy) {
            return None;
        }
        let (file, rank) = if self.flipped {
            (7 - fx as u8, fy as u8)
        } else {
            (fx as u8, 7 - fy as u8)
        };
        Some(Square::new(file, rank))
    }

    fn square_origin(&self, l: &Layout, sq: Square) -> Vec2 {
        let (col, row) = if self.flipped {
            (7 - sq.file(), sq.rank())
        } else {
            (sq.file(), 7 - sq.rank())
        };
        vec2(l.board_x + col as f32 * l.sq, l.board_y + row as f32 * l.sq)
    }

    // ----- input ---------------------------------------------------------------

    fn select(&mut self, sq: Square) {
        self.selected = Some(sq);
        self.targets = self
            .game
            .legal_moves()
            .into_iter()
            .filter(|m| m.from == sq)
            .collect();
    }

    /// Tries to move the selected piece to `to`. Returns true if handled.
    fn try_move_to(&mut self, to: Square, animate: bool) -> bool {
        let Some(from) = self.selected else {
            return false;
        };
        let candidates: Vec<Move> = self
            .targets
            .iter()
            .copied()
            .filter(|m| m.to == to)
            .collect();
        match candidates.len() {
            0 => false,
            1 => {
                self.reset_selection();
                self.play(candidates[0], animate);
                true
            }
            _ => {
                // Several moves to the same square = promotion choice.
                self.promotion = Some((from, to));
                self.promotion_armed = false;
                self.dragging = None;
                true
            }
        }
    }

    fn handle_board_input(&mut self, l: &Layout) {
        if !self.is_human_turn() || self.is_over() || self.view.is_some() {
            return;
        }
        let mouse = Vec2::from(mouse_position());

        if is_mouse_button_pressed(MouseButton::Left) {
            let Some(sq) = self.square_at(l, mouse) else {
                // Taps outside the board (buttons...) keep the selection.
                if !l.board_rect().contains(mouse) {
                    return;
                }
                self.reset_selection();
                return;
            };
            if self.try_move_to(sq, true) {
                return;
            }
            let own = self
                .game
                .position()
                .piece_at(sq)
                .is_some_and(|p| p.color == self.game.side_to_move());
            if own {
                self.select(sq);
                self.dragging = Some(sq);
            } else {
                self.reset_selection();
            }
        }

        if is_mouse_button_released(MouseButton::Left) {
            if let Some(start) = self.dragging.take() {
                let dropped = self.square_at(l, mouse).filter(|&sq| sq != start);
                if let Some(sq) = dropped {
                    if !self.try_move_to(sq, false) {
                        self.reset_selection();
                    }
                }
            }
        }
    }

    // ----- drawing: board ------------------------------------------------------

    fn draw_board(&self, l: &Layout, gfx: &mut Gfx) {
        let br = l.board_rect();
        soft_shadow(br, l.sq * 0.08, l.sq * 0.35, vec2(0.0, l.sq * 0.12), 0.55);
        let tex = gfx.board(l.sq as u32, l.border as u32).clone();
        draw_texture(&tex, br.x, br.y, WHITE);

        // Coordinates engraved in the frame.
        let fsize = (l.border * 0.52).round().max(10.0);
        let coord = Color::new(0.95, 0.84, 0.62, 0.92);
        for i in 0..8u8 {
            let (file, rank) = if self.flipped { (7 - i, i) } else { (i, 7 - i) };
            let f = ((b'a' + file) as char).to_string();
            let r = ((b'1' + rank) as char).to_string();
            let cx = l.board_x + (i as f32 + 0.5) * l.sq;
            let cy = l.board_y + (i as f32 + 0.5) * l.sq;
            let fw = text_width(&f, &gfx.fonts.bold, fsize);
            let below = Rect::new(cx - fw / 2.0, l.board_y + 8.0 * l.sq, fw, l.border);
            text_in(&f, below, &gfx.fonts.bold, fsize, coord, false);
            let rw = text_width(&r, &gfx.fonts.bold, fsize);
            let left = Rect::new(br.x + (l.border - rw) / 2.0, cy - l.sq / 2.0, rw, l.sq);
            text_in(&r, left, &gfx.fonts.bold, fsize, coord, false);
        }

        // Square highlights.
        let tint = |sq: Square, c: Color| {
            let o = self.square_origin(l, sq);
            draw_rectangle(o.x, o.y, l.sq, l.sq, c);
        };
        if let Some(m) = self.shown_last_move() {
            tint(m.from, Color::new(1.0, 0.82, 0.35, 0.30));
            tint(m.to, Color::new(1.0, 0.82, 0.35, 0.42));
        }
        if let Some(sq) = self.selected {
            tint(sq, Color::new(0.45, 0.80, 0.55, 0.42));
        }

        // King in check: a red glow.
        let pos = self.shown_position();
        if pos.is_in_check(pos.side_to_move()) {
            if let Some(k) = pos.king_square(pos.side_to_move()) {
                let c = self.square_origin(l, k) + vec2(l.sq, l.sq) * 0.5;
                for i in 0..10 {
                    let t = i as f32 / 10.0;
                    draw_circle(
                        c.x,
                        c.y,
                        l.sq * (0.62 - 0.5 * t),
                        Color::new(0.95, 0.10 + 0.2 * t, 0.05, 0.07 + 0.03 * t),
                    );
                }
            }
        }

        // Drag target outline.
        let mouse = Vec2::from(mouse_position());
        let dragging_now = self.dragging.is_some() && is_mouse_button_down(MouseButton::Left);
        if dragging_now {
            if let Some(sq) = self.square_at(l, mouse) {
                if self.targets.iter().any(|m| m.to == sq) {
                    let o = self.square_origin(l, sq);
                    draw_rectangle_lines(
                        o.x,
                        o.y,
                        l.sq,
                        l.sq,
                        (l.sq * 0.06).max(2.0),
                        Color::new(1.0, 0.95, 0.8, 0.7),
                    );
                }
            }
        }

        // Pieces.
        let now = get_time();
        let anim_t = self
            .anim
            .as_ref()
            .map(|a| ((now - a.start) / MOVE_ANIM_SECS).clamp(0.0, 1.0) as f32)
            .filter(|t| *t < 1.0);
        let animated: Vec<Square> = match (anim_t, &self.anim) {
            (Some(_), Some(a)) => a.slides.iter().map(|s| s.2).collect(),
            _ => Vec::new(),
        };
        for (sq, piece) in pos.pieces() {
            if (dragging_now && self.dragging == Some(sq)) || animated.contains(&sq) {
                continue;
            }
            let o = self.square_origin(l, sq);
            self.draw_piece(gfx, piece, o, l.sq, 1.0);
        }
        if let (Some(t), Some(a)) = (anim_t, &self.anim) {
            let k = ease_out(t);
            for &(piece, from, to) in &a.slides {
                let o = self
                    .square_origin(l, from)
                    .lerp(self.square_origin(l, to), k);
                // Draw the moved piece as it is now (e.g. promoted).
                let shown = pos.piece_at(to).unwrap_or(piece);
                self.draw_piece(gfx, shown, o, l.sq, 1.0);
            }
        }

        // Legal move hints.
        for m in &self.targets {
            let o = self.square_origin(l, m.to);
            let c = o + vec2(l.sq, l.sq) * 0.5;
            if pos.is_capture(*m) {
                // Corner wedges around the capturable piece.
                let s = l.sq * 0.24;
                let col = Color::new(0.08, 0.05, 0.02, 0.40);
                let (x0, y0, x1, y1) = (o.x, o.y, o.x + l.sq, o.y + l.sq);
                draw_triangle(vec2(x0, y0), vec2(x0 + s, y0), vec2(x0, y0 + s), col);
                draw_triangle(vec2(x1, y0), vec2(x1 - s, y0), vec2(x1, y0 + s), col);
                draw_triangle(vec2(x0, y1), vec2(x0 + s, y1), vec2(x0, y1 - s), col);
                draw_triangle(vec2(x1, y1), vec2(x1 - s, y1), vec2(x1, y1 - s), col);
            } else {
                draw_circle(c.x, c.y, l.sq * 0.17, Color::new(0.08, 0.05, 0.02, 0.18));
                draw_circle(c.x, c.y, l.sq * 0.14, Color::new(0.08, 0.05, 0.02, 0.22));
            }
        }

        // The dragged piece, a bit larger and above the finger.
        if dragging_now {
            if let Some(p) = self.dragging.and_then(|sq| pos.piece_at(sq)) {
                let size = l.sq * 1.2;
                let o = mouse - vec2(size / 2.0, size * 0.75);
                self.draw_piece(gfx, p, o, size, 1.0);
            }
        }
    }

    fn draw_piece(&self, gfx: &mut Gfx, p: Piece, o: Vec2, size: f32, alpha: f32) {
        let tex = gfx
            .art
            .texture(self.piece_set, p.color, p.kind, size)
            .clone();
        let params = || DrawTextureParams {
            dest_size: Some(vec2(size, size)),
            ..Default::default()
        };
        // Soft shadow: the silhouette tinted black, offset down-right.
        let off = (size * 0.03).max(1.0);
        draw_texture_ex(
            &tex,
            o.x + off,
            o.y + off * 1.4,
            Color::new(0.0, 0.0, 0.0, 0.30 * alpha),
            params(),
        );
        draw_texture_ex(
            &tex,
            o.x.round(),
            o.y.round(),
            Color::new(1.0, 1.0, 1.0, alpha),
            params(),
        );
    }

    // ----- drawing: panel ------------------------------------------------------

    fn status_text(&self) -> (String, Color) {
        if let Some(p) = self.view {
            return (
                format!("Revue : coup {} sur {}", p, self.game.ply_count()),
                MUTED,
            );
        }
        if let Some((winner, why)) = self.result() {
            let mut why = why;
            if let Some(c) = why.get(..1) {
                why = c.to_uppercase() + &why[1..];
            }
            let s = match winner {
                Some(w) => format!("{why} : les {} gagnent.", side_name(w).to_lowercase()),
                None => format!("Partie nulle : {why}."),
            };
            return (s, BRASS);
        }
        let stm = self.game.side_to_move();
        let mut s = if self.mode == Mode::VsComputer && (stm != self.human || self.autoplay) {
            let dots = ((get_time() * 2.5) as usize % 3) + 1;
            let who = if stm == self.human {
                self.own_name()
            } else {
                self.rival_name()
            };
            format!("{who} réfléchit{}", ".".repeat(dots))
        } else if self.mode == Mode::VsComputer {
            "À vous de jouer".to_string()
        } else {
            format!("Aux {} de jouer", side_name(stm))
        };
        if self.game.is_check() {
            s.push_str(" · Échec !");
        }
        (s, IVORY)
    }

    /// Pieces of `victim_color` that have been captured, and the material
    /// balance in favour of the other side.
    fn captured(&self, victim_color: Side) -> (Vec<PieceKind>, i32) {
        let start = [8, 2, 2, 2, 1];
        let kinds = [
            PieceKind::Pawn,
            PieceKind::Knight,
            PieceKind::Bishop,
            PieceKind::Rook,
            PieceKind::Queen,
        ];
        let pos = self.shown_position();
        let count = |c: Side, k: PieceKind| {
            pos.pieces()
                .filter(|(_, p)| p.color == c && p.kind == k)
                .count()
        };
        let mut list = Vec::new();
        for (i, &k) in kinds.iter().enumerate() {
            let missing = start[i] - count(victim_color, k) as i32;
            for _ in 0..missing.max(0) {
                list.push(k);
            }
        }
        list.reverse(); // most valuable first
        let material = |c: Side| -> i32 {
            kinds
                .iter()
                .map(|&k| count(c, k) as i32 * piece_points(k))
                .sum()
        };
        let diff = material(victim_color.opposite()) - material(victim_color);
        (list, diff)
    }

    fn player_label(&self, side: Side) -> (String, String) {
        match self.mode {
            Mode::TwoPlayers => (
                format!("Joueur {}", if side == Side::White { 1 } else { 2 }),
                side_name(side).to_string(),
            ),
            Mode::VsComputer if side == self.human && self.autoplay => {
                let sub = match *self.own_stats.lock().unwrap() {
                    Some(st) => format!(
                        "{} · {} · {} · prof. {}",
                        self.series.score_label(),
                        format_nps(st.nps),
                        threads_label(st.threads),
                        st.depth
                    ),
                    None => format!("{} · {}", side_name(side), self.series.score_label()),
                };
                (self.engine_label(), sub)
            }
            Mode::VsComputer if side == self.human => {
                let sub = if self.series.length > 1 {
                    format!(
                        "{} · partie {}/{} · {}",
                        side_name(side),
                        self.game_number(),
                        self.series.length,
                        self.series.score_label()
                    )
                } else {
                    side_name(side).to_string()
                };
                ("Vous".to_string(), sub)
            }
            Mode::VsComputer => {
                let elo = match self.rival {
                    Rival::Bot(i) => format!("≈ {} Elo", OPPONENTS[i].elo),
                    Rival::Stockfish(SfStrength::Elo(e)) => format!("{e} Elo"),
                    Rival::Stockfish(SfStrength::Full) => "pleine puissance".to_string(),
                };
                let stats = self.rival_stats();
                // Stockfish's name already tells its strength.
                let elo_part = match self.rival {
                    Rival::Bot(_) => format!("{elo} · "),
                    Rival::Stockfish(_) => String::new(),
                };
                let sub = match stats {
                    // Like analysis engines: speed, threads and depth, discreet.
                    Some(st) => format!(
                        "{elo_part}{} · {} · prof. {}",
                        format_nps(st.nps),
                        threads_label(st.threads),
                        st.depth
                    ),
                    None => format!("{} · {elo}", side_name(side)),
                };
                (self.rival_name(), sub)
            }
        }
    }

    /// The opponent engine's latest search statistics.
    fn rival_stats(&self) -> Option<ThinkStats> {
        match self.rival {
            Rival::Bot(_) => *self.stats.lock().unwrap(),
            Rival::Stockfish(st) => {
                let threads = match st {
                    SfStrength::Full => self.threads,
                    SfStrength::Elo(_) => 1,
                };
                let flip = self.human == Side::White; // Stockfish has Black
                self.ext_stats.lock().unwrap().map(|e| ThinkStats {
                    nps: e.nps,
                    depth: e.depth,
                    threads,
                    nodes: e.nodes,
                    // Stockfish speaks for the side it plays.
                    score: e.score.map(|sc| match sc {
                        Score::Cp(c) if flip => Score::Cp(-c),
                        Score::Mate(m) if flip => Score::Mate(-m),
                        other => other,
                    }),
                })
            }
        }
    }

    /// Engine statistics table (landscape panel): one row per engine.
    fn draw_stats(&self, r: Rect, l: &Layout, gfx: &Gfx) {
        let u = l.unit;
        let mut rows: Vec<(String, Option<ThinkStats>)> = Vec::new();
        if self.autoplay {
            let name = match (&self.nnue, self.use_nnue) {
                (Some((_, g)), true) => format!("NNUE g{g}"),
                _ => "MyChess".to_string(),
            };
            rows.push((name, *self.own_stats.lock().unwrap()));
        }
        rows.push((self.rival_name(), self.rival_stats()));
        rounded_rect(r, u * 0.5, CARD_BG);
        let fs = (u * 0.72).round();
        let hs = (u * 0.62).round();
        let head = ["Moteur", "Éval.", "Prof.", "Vitesse", "Nœuds", "Thr."];
        // Column bounds, as fractions of the width: the name is left-aligned,
        // the figures are right-aligned so they line up under their header.
        let bounds = [
            (0.0, 0.32),
            (0.32, 0.46),
            (0.46, 0.57),
            (0.57, 0.76),
            (0.76, 0.91),
            (0.91, 1.0),
        ];
        let x0 = r.x + u * 0.6;
        let w = r.w - u * 1.2;
        let head_h = u * 1.0;
        let row_h = u * 1.2;
        let cell = |s: &str, k: usize, y: f32, font: &Font, size: f32, color: Color| {
            let (a, b) = bounds[k];
            let room = w * (b - a) - u * 0.25;
            let s = ellipsize(s, font, size, room);
            let x = if k == 0 {
                x0 + w * a
            } else {
                x0 + w * b - text_width(&s, font, size)
            };
            text(&s, x, y, font, size, color);
        };
        let mut y = r.y + u * 0.25;
        for (k, h) in head.iter().enumerate() {
            cell(h, k, y + head_h * 0.72, &gfx.fonts.regular, hs, MUTED);
        }
        y += head_h;
        draw_line(x0, y, x0 + w, y, 1.0, Color::new(0.85, 0.70, 0.42, 0.12));
        for (name, st) in rows {
            let cells = match st {
                Some(st) => vec![
                    name,
                    st.score.map_or("–".to_string(), score_label),
                    st.depth.to_string(),
                    format_nps(st.nps).replace(" pos/s", "/s"),
                    format_count(st.nodes),
                    st.threads.to_string(),
                ],
                None => vec![
                    name,
                    "–".into(),
                    "–".into(),
                    "–".into(),
                    "–".into(),
                    "–".into(),
                ],
            };
            for (k, c) in cells.iter().enumerate() {
                let font = if k == 0 {
                    &gfx.fonts.bold
                } else {
                    &gfx.fonts.regular
                };
                cell(c, k, y + row_h * 0.7, font, fs, IVORY);
            }
            y += row_h;
        }
    }

    /// Height of the engine stats card, in units.
    fn stats_units(&self) -> f32 {
        let rows = if self.autoplay { 2.0 } else { 1.0 };
        0.5 + 1.0 + 1.2 * rows
    }

    fn draw_strip(&self, r: Rect, side: Side, l: &Layout, gfx: &mut Gfx) {
        let active = !self.is_over() && self.game.side_to_move() == side;
        rounded_rect(r, r.h * 0.22, CARD_BG);
        if active {
            rounded_outline(r, r.h * 0.22, 1.5, BRASS_SOFT);
        }
        let pad = r.h * 0.16;
        // Avatar: a king of that color on a round wooden medallion.
        let av = r.h - 2.0 * pad;
        let c = vec2(r.x + pad + av / 2.0, r.y + r.h / 2.0);
        draw_circle(
            c.x,
            c.y,
            av / 2.0,
            if side == Side::White {
                Color::new(0.80, 0.66, 0.46, 1.0)
            } else {
                Color::new(0.30, 0.19, 0.11, 1.0)
            },
        );
        let portrait = match (self.mode, self.rival) {
            (Mode::VsComputer, Rival::Bot(i)) if side != self.human => Some(i),
            _ => None,
        };
        if let Some(i) = portrait {
            let tex = gfx.portraits.texture(i, av);
            draw_texture(tex, c.x - av / 2.0, c.y - av / 2.0, WHITE);
        } else {
            let king = Piece::new(side, PieceKind::King);
            let ks = av * 0.78;
            self.draw_piece(gfx, king, c - vec2(ks / 2.0, ks / 2.0), ks, 1.0);
        }
        draw_circle_lines(
            c.x,
            c.y,
            av / 2.0,
            1.5,
            if active { BRASS } else { BRASS_SOFT },
        );

        // Clock on the right of the name row; the details line below then
        // has the whole width.
        let mut x = r.x + r.w - pad;
        let clocked = self.clock.is_some();
        if let Some(c) = &self.clock {
            let now = get_time();
            let left = c.remaining(side, now);
            let t = format_time(left);
            let ch = (r.h * 0.44).round();
            let csize = (ch * 0.72).round();
            let cw = text_width("00:00.0", &gfx.fonts.bold, csize).max(text_width(
                &t,
                &gfx.fonts.bold,
                csize,
            )) + pad * 1.6;
            let cr = Rect::new(x - cw, r.y + pad * 0.8, cw, ch);
            let running = c.is_running(side) && !self.is_over();
            let low = left < 20.0;
            let bg = match (running, low) {
                (true, true) => Color::new(0.70, 0.16, 0.12, 1.0),
                (true, false) => Color::new(0.93, 0.88, 0.78, 1.0),
                _ => Color::new(0.0, 0.0, 0.0, 0.30),
            };
            rounded_rect(cr, ch * 0.2, bg);
            let fg = match (running, low) {
                (true, false) => Color::new(0.12, 0.08, 0.04, 1.0),
                (true, true) => IVORY,
                _ => MUTED,
            };
            text_in(&t, cr, &gfx.fonts.bold, csize, fg, true);
            x = cr.x - pad;
        }

        // Name and details.
        let (name, sub) = self.player_label(side);
        let tx = r.x + pad * 2.0 + av;
        let name_w_max = (x - tx - pad).max(l.unit * 3.0);
        let name_size = fit_size(&name, &gfx.fonts.bold, (l.unit * 1.05).round(), name_w_max)
            .max((l.unit * 0.85).round());
        let name = ellipsize(&name, &gfx.fonts.bold, name_size, name_w_max);
        let (name_y, sub_y) = if clocked { (0.42, 0.82) } else { (0.45, 0.78) };
        text(
            &name,
            tx,
            r.y + r.h * name_y,
            &gfx.fonts.bold,
            name_size,
            if active { BRASS } else { IVORY },
        );
        let sub_size = (l.unit * 0.78).round();
        let sub_w_max = if clocked {
            r.x + r.w - pad - tx
        } else {
            name_w_max
        };
        let sub_fit = fit_size(&sub, &gfx.fonts.regular, sub_size, sub_w_max).max(sub_size * 0.82);
        let sub = ellipsize(&sub, &gfx.fonts.regular, sub_fit, sub_w_max);
        text(
            &sub,
            tx,
            r.y + r.h * sub_y,
            &gfx.fonts.regular,
            sub_fit,
            MUTED,
        );

        // Captured pieces, with the material balance: on the name row when
        // there is a clock, else on the right of the strip.
        let (caps, diff) = self.captured(side.opposite());
        let (icon, row_mid) = if clocked {
            ((r.h * 0.34).round(), r.y + pad * 0.8 + r.h * 0.22)
        } else {
            ((r.h * 0.56).round(), r.y + r.h / 2.0)
        };
        if diff > 0 {
            let t = format!("+{diff}");
            let w = text_width(&t, &gfx.fonts.bold, sub_size);
            x -= w;
            text(
                &t,
                x,
                row_mid + sub_size * 0.35,
                &gfx.fonts.bold,
                sub_size,
                MUTED,
            );
            x -= pad * 0.6;
        }
        let name_w = if clocked {
            text_width(&name, &gfx.fonts.bold, name_size)
        } else {
            text_width(&name, &gfx.fonts.bold, name_size).max(text_width(
                &sub,
                &gfx.fonts.regular,
                sub_fit,
            ))
        };
        let min_x = tx + name_w + pad;
        // Same pieces overlap; a small gap separates different kinds. The
        // spacing shrinks if many pieces were taken.
        let avail = (x - min_x).max(0.0);
        let kinds_changes = caps.windows(2).filter(|w| w[0] != w[1]).count() as f32;
        let n = caps.len() as f32;
        let natural = icon + (n - 1.0).max(0.0) * icon * 0.42 + kinds_changes * icon * 0.22;
        if clocked && natural > avail {
            return; // no room beside the clock: the balance above is enough
        }
        let k = if natural > avail && n > 1.0 {
            ((avail - icon) / (natural - icon)).max(0.3)
        } else {
            1.0
        };
        let (overlap, group_gap) = (icon * 0.42 * k, icon * 0.22 * k);
        let mut offsets = Vec::with_capacity(caps.len());
        let mut cursor = 0.0;
        for (i, kind) in caps.iter().enumerate() {
            if i > 0 {
                cursor += overlap + if caps[i - 1] != *kind { group_gap } else { 0.0 };
            }
            offsets.push(cursor);
        }
        let start = (x - (cursor + icon)).max(min_x);
        let dark = side.opposite() == Side::Black;
        for (kind, off) in caps.iter().zip(&offsets) {
            let ix = (start + off).round();
            let iy = (row_mid - icon / 2.0).round();
            let p = Piece::new(side.opposite(), *kind);
            let tex = gfx
                .art
                .texture(self.piece_set, p.color, p.kind, icon)
                .clone();
            if dark {
                // A faint light halo keeps dark pieces readable on the dark card.
                let g = icon * 1.12;
                let d = (g - icon) / 2.0;
                draw_texture_ex(
                    &tex,
                    ix - d,
                    iy - d,
                    Color::new(0.95, 0.85, 0.65, 0.25),
                    DrawTextureParams {
                        dest_size: Some(vec2(g, g)),
                        ..Default::default()
                    },
                );
            }
            draw_texture_ex(
                &tex,
                ix,
                iy,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(icon, icon)),
                    ..Default::default()
                },
            );
        }
    }

    fn move_rows(&self) -> Vec<(usize, String, String)> {
        self.game
            .san_history()
            .chunks(2)
            .enumerate()
            .map(|(i, c)| {
                let black = c.get(1).map(|m| french_san(m)).unwrap_or_default();
                (i + 1, french_san(&c[0]), black)
            })
            .collect()
    }

    fn buttons(&self) -> Vec<(String, Action, bool)> {
        let primary = if self.mode == Mode::VsComputer {
            "Nouvelle série…"
        } else {
            "Nouvelle partie"
        };
        let mut b = vec![
            (
                primary.to_string(),
                if self.mode == Mode::VsComputer {
                    Action::OpenSetup
                } else {
                    Action::NewGame
                },
                true,
            ),
            if self.autoplay {
                ("Prendre la main".to_string(), Action::TakeOver, false)
            } else {
                ("Annuler le coup".to_string(), Action::Undo, false)
            },
            ("Abandonner".to_string(), Action::Resign, false),
            (
                match self.mode {
                    Mode::VsComputer => "Mode : ordinateur".to_string(),
                    Mode::TwoPlayers => "Mode : 2 joueurs".to_string(),
                },
                Action::ToggleMode,
                false,
            ),
            (
                format!("Pièces : {}", self.piece_set.label()),
                Action::TogglePieces,
                false,
            ),
            ("Tourner le plateau".to_string(), Action::Flip, false),
        ];
        if self.can_review() {
            b.push(("Analyser la partie".to_string(), Action::OpenReview, false));
        }
        if series::save_dir().is_some() {
            b.push(("Sauver en PGN".to_string(), Action::SavePgn, false));
        }
        if DESKTOP && training::dir().is_some() {
            let label = if self.training.is_running() {
                "Entraînement (en cours)"
            } else {
                "Entraînement NNUE…"
            };
            b.push((label.to_string(), Action::OpenTraining, false));
        }
        b
    }

    fn draw_buttons(&self, area: Rect, cols: usize, l: &Layout, gfx: &Gfx) -> Option<Action> {
        let list = self.buttons();
        // The primary button spans a full row.
        let rows = 1 + (list.len() - 1).div_ceil(cols);
        let gap = l.unit * PANEL_BUTTON_GAP;
        let bh = ((area.h - gap * (rows as f32 - 1.0)) / rows as f32).min(l.unit * 2.6);
        let top = area.y + area.h - (bh * rows as f32 + gap * (rows as f32 - 1.0));
        let bw = (area.w - gap * (cols as f32 - 1.0)) / cols as f32;
        // One font size for all secondary buttons, so the grid looks even.
        let size = list
            .iter()
            .skip(1)
            .map(|(label, _, _)| fit_size(label, &gfx.fonts.regular, l.unit * 0.95, bw * 0.88))
            .fold(l.unit * 0.95, f32::min);
        let mut clicked = None;
        for (i, (label, action, primary)) in list.iter().enumerate() {
            let r = if i == 0 {
                Rect::new(area.x, top, area.w, bh)
            } else {
                let j = i - 1;
                Rect::new(
                    area.x + (j % cols) as f32 * (bw + gap),
                    top + (1 + j / cols) as f32 * (bh + gap),
                    bw,
                    bh,
                )
            };
            let font = if *primary {
                &gfx.fonts.bold
            } else {
                &gfx.fonts.regular
            };
            let sz = if *primary { l.unit * 1.0 } else { size };
            if button(r, label, font, sz, *primary) {
                clicked = Some(*action);
            }
        }
        clicked
    }

    /// Move list; clicking a move shows the position after it. Returns the
    /// clicked ply.
    fn draw_moves(&self, area: Rect, l: &Layout, gfx: &Gfx) -> Option<usize> {
        let rows = self.move_rows();
        let size = (l.unit * 0.92).round();
        let line = size * 1.5;
        // A wide panel shows the moves in two columns, like a score sheet.
        let blocks = if area.w > l.unit * 18.0 { 2 } else { 1 };
        let gap = l.unit * 1.2;
        let block_w = (area.w - gap * (blocks as f32 - 1.0)) / blocks as f32;
        let per_block = ((area.h / line).floor() as usize).max(1);
        let fit = per_block * blocks;
        let total = self.game.ply_count();
        // The highlighted ply: the one reviewed, or the last one played.
        let current = self.view.unwrap_or(total);
        let focus_row = current.saturating_sub(1) / 2;
        let start = if rows.len() <= fit {
            0
        } else {
            (focus_row + 1).saturating_sub(fit).min(rows.len() - fit)
        };
        let mouse = Vec2::from(mouse_position());
        let released = is_mouse_button_released(MouseButton::Left);
        let mut clicked = None;
        for (i, (n, w, b)) in rows[start..].iter().enumerate().take(fit) {
            let (blk, row) = (i / per_block, i % per_block);
            let bx = area.x + blk as f32 * (block_w + gap);
            let col_n = bx;
            let col_w = bx + block_w * 0.2;
            let col_b = bx + block_w * 0.6;
            let y = area.y + line * (row as f32 + 0.75);
            if row % 2 == 0 {
                draw_rectangle(
                    bx - l.unit * 0.3,
                    y - size * 1.05,
                    block_w + l.unit * 0.6,
                    line,
                    Color::new(1.0, 0.95, 0.85, 0.03),
                );
            }
            text(&format!("{n}."), col_n, y, &gfx.fonts.regular, size, MUTED);
            for (k, (san, x, x_end)) in [(w, col_w, col_b), (b, col_b, bx + block_w)]
                .into_iter()
                .enumerate()
            {
                if san.is_empty() {
                    continue;
                }
                let ply = (n - 1) * 2 + k + 1;
                let hit = Rect::new(x - l.unit * 0.3, y - size * 1.05, x_end - x, line);
                if ply == current && current > 0 {
                    rounded_rect(hit, l.unit * 0.3, Color::new(0.85, 0.70, 0.42, 0.18));
                }
                let color = if ply == current { BRASS } else { IVORY };
                text(san, x, y, &gfx.fonts.bold, size, color);
                if released && hit.contains(mouse) {
                    clicked = Some(ply);
                }
            }
        }
        if rows.is_empty() {
            text(
                "Les coups joués s'afficheront ici.",
                area.x,
                area.y + line * 0.75,
                &gfx.fonts.regular,
                size,
                MUTED,
            );
        }
        clicked
    }

    /// The four review buttons: start, back, forward, live position.
    fn draw_nav(&self, r: Rect, l: &Layout, gfx: &Gfx) -> Option<Action> {
        let gap = l.unit * 0.4;
        let bw = (r.w - 3.0 * gap) / 4.0;
        let mut out = None;
        for (k, (label, action)) in [
            ("«", Action::ViewStart),
            ("‹", Action::ViewPrev),
            ("›", Action::ViewNext),
            ("»", Action::ViewEnd),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::new(r.x + k as f32 * (bw + gap), r.y, bw, r.h);
            if button(b, label, &gfx.fonts.bold, r.h * 0.62, false) {
                out = Some(action);
            }
        }
        out
    }

    /// Draws everything around the board. Returns the clicked action, if any.
    fn draw_panels(&self, l: &Layout, gfx: &mut Gfx) -> Option<Action> {
        let bottom_side = if self.flipped {
            Side::Black
        } else {
            Side::White
        };
        let top_side = bottom_side.opposite();
        let u = l.unit;

        if l.portrait {
            self.draw_strip(l.top_strip, top_side, l, gfx);
            self.draw_strip(l.bottom_strip, bottom_side, l, gfx);
            let p = l.panel;
            // Status line and the latest moves.
            let (status, color) = self.status_text();
            let ssize = fit_size(&status, &gfx.fonts.bold, u * 1.1, p.w);
            text_in(
                &status,
                Rect::new(p.x, p.y, p.w, u * 1.8),
                &gfx.fonts.bold,
                ssize,
                color,
                true,
            );
            let recent: Vec<String> = self
                .move_rows()
                .iter()
                .map(|(n, w, b)| format!("{n}. {w} {b}"))
                .collect();
            // Review arrows on both ends of the line of recent moves.
            let nav_w = u * 2.2;
            let line_y = p.y + u * 1.75;
            let mut nav = None;
            let back = Rect::new(p.x, line_y, nav_w, u * 1.5);
            let fwd = Rect::new(p.x + p.w - nav_w, line_y, nav_w, u * 1.5);
            if button(back, "‹", &gfx.fonts.bold, u * 1.2, false) {
                nav = Some(Action::ViewPrev);
            }
            if button(fwd, "›", &gfx.fonts.bold, u * 1.2, false) {
                nav = Some(Action::ViewNext);
            }
            let room = p.w - 2.0 * nav_w - u;
            let mut line = String::new();
            for m in recent.iter().rev() {
                let candidate = if line.is_empty() {
                    m.clone()
                } else {
                    format!("{m}   {line}")
                };
                if text_width(&candidate, &gfx.fonts.regular, u * 0.85) > room {
                    break;
                }
                line = candidate;
            }
            text_in(
                &line,
                Rect::new(p.x + nav_w, line_y, p.w - 2.0 * nav_w, u * 1.5),
                &gfx.fonts.regular,
                u * 0.85,
                MUTED,
                true,
            );
            let area = Rect::new(
                p.x,
                p.y + u * PORTRAIT_INFO_UNITS,
                p.w,
                u * PORTRAIT_BUTTONS_UNITS,
            );
            self.draw_buttons(area, 3, l, gfx).or(nav)
        } else {
            let p = l.panel;
            // Everything in the panel scales with one unit, chosen so the
            // whole column (title, both players, status, review buttons,
            // engine stats, a few moves, buttons) fits the panel's height:
            // short windows get a smaller, still proportioned, panel instead
            // of overlapping blocks.
            let n_buttons = self.buttons().len();
            let stats_units = if self.mode == Mode::VsComputer {
                self.stats_units() + 0.5
            } else {
                0.0
            };
            let (status, color) = self.status_text();
            let status_lines = wrap(&status, &gfx.fonts.bold, (u * 1.0).round(), p.w - 2.0 * u)
                .len()
                .max(1) as f32;
            let need_for = |cols: usize| {
                let rows = (1 + (n_buttons - 1).div_ceil(cols)) as f32;
                2.0 // panel padding
                    + 3.1 // title and rule
                    + 2.0 * PANEL_STRIP_UNITS
                    + 0.7
                    + 1.0 * (0.45 + 1.3 * status_lines)
                    + PANEL_NAV_UNITS
                    + 0.5
                    + stats_units
                    + PANEL_MIN_MOVES_UNITS
                    + 0.7
                    + 1.0
                    + rows * PANEL_BUTTON_UNITS
                    + (rows - 1.0) * PANEL_BUTTON_GAP
            };
            let fit = |cols: usize| (l.unit.min(p.h / need_for(cols))).floor().max(8.0);
            // Two or three columns of buttons: whichever gives the larger
            // button labels (three columns leave more room for the moves).
            let labels: Vec<String> = self.buttons().into_iter().skip(1).map(|b| b.0).collect();
            let label_size = |cols: usize| {
                let u = fit(cols);
                let gap = u * PANEL_BUTTON_GAP;
                let bw = (p.w - 2.0 * u - gap * (cols as f32 - 1.0)) / cols as f32;
                let size = labels
                    .iter()
                    .map(|t| fit_size(t, &gfx.fonts.regular, u * 0.95, bw * 0.88))
                    .fold(u * 0.95, f32::min);
                (u, size)
            };
            let ((u2, s2), (u3, s3)) = (label_size(2), label_size(3));
            let (u, btn_cols) = if s3 >= s2 * 0.97 { (u3, 3) } else { (u2, 2) };
            let strip_h = (u * PANEL_STRIP_UNITS).round();
            let lu = Layout { unit: u, ..*l };
            let l = &lu;

            soft_shadow(p, u, u * 1.2, vec2(0.0, u * 0.4), 0.45);
            rounded_rect(p, u * 0.8, PANEL_BG);
            rounded_outline(p, u * 0.8, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
            let inner = Rect::new(p.x + u, p.y + u, p.w - 2.0 * u, p.h - 2.0 * u);

            // Title.
            let tsize = (u * 1.4).round();
            text_in(
                "MyChess",
                Rect::new(inner.x, inner.y, inner.w, u * 2.0),
                &gfx.fonts.title,
                tsize,
                BRASS,
                true,
            );
            let rule_y = inner.y + u * 2.3;
            draw_line(
                inner.x + inner.w * 0.25,
                rule_y,
                inner.x + inner.w * 0.75,
                rule_y,
                1.0,
                BRASS_SOFT,
            );

            let top_strip = Rect::new(inner.x, rule_y + u * 0.8, inner.w, strip_h);
            self.draw_strip(top_strip, top_side, l, gfx);

            // Buttons at the bottom, bottom player strip right above them.
            let rows = 1 + (n_buttons - 1).div_ceil(btn_cols);
            let btn_h =
                (u * PANEL_BUTTON_UNITS) * rows as f32 + u * PANEL_BUTTON_GAP * (rows as f32 - 1.0);
            let btn_area = Rect::new(inner.x, inner.y + inner.h - btn_h, inner.w, btn_h);
            let bottom_strip = Rect::new(inner.x, btn_area.y - u * 1.0 - strip_h, inner.w, strip_h);
            self.draw_strip(bottom_strip, bottom_side, l, gfx);

            // Status and move list between the strips.
            let mid_top = top_strip.y + strip_h + u * 0.7;
            let ssize = (u * 1.0).round();
            let lines = wrap(&status, &gfx.fonts.bold, ssize, inner.w);
            let mut y = mid_top + ssize;
            for line in &lines {
                text(line, inner.x, y, &gfx.fonts.bold, ssize, color);
                y += ssize * 1.3;
            }
            let nav_r = Rect::new(inner.x, y - ssize * 0.55, inner.w, u * PANEL_NAV_UNITS);
            let nav = self.draw_nav(nav_r, l, gfx);
            let mut list_top = nav_r.y + nav_r.h + u * 0.5;
            if self.mode == Mode::VsComputer {
                let card = Rect::new(inner.x, list_top, inner.w, u * self.stats_units());
                self.draw_stats(card, l, gfx);
                list_top = card.y + card.h + u * 0.5;
            }
            let list = Rect::new(
                inner.x,
                list_top,
                inner.w,
                bottom_strip.y - u * 0.7 - list_top,
            );
            let mut picked = None;
            if list.h > u * 1.5 {
                draw_line(
                    inner.x,
                    list.y,
                    inner.x + inner.w,
                    list.y,
                    1.0,
                    Color::new(0.85, 0.70, 0.42, 0.15),
                );
                picked = self.draw_moves(
                    Rect::new(list.x, list.y + u * 0.4, list.w, list.h - u * 0.4),
                    l,
                    gfx,
                );
            }
            self.draw_buttons(btn_area, btn_cols, l, gfx)
                .or(nav)
                .or(picked.map(Action::ViewPly))
        }
    }

    // ----- drawing: overlays ---------------------------------------------------

    /// Promotion picker drawn over the board; plays the chosen promotion.
    fn draw_promotion(&mut self, l: &Layout, gfx: &mut Gfx) {
        let Some((from, to)) = self.promotion else {
            return;
        };
        let side = self.game.side_to_move();
        let area = l.play_area();
        draw_rectangle(
            area.x,
            area.y,
            area.w,
            area.h,
            Color::new(0.0, 0.0, 0.0, 0.55),
        );
        let size = l.sq * 1.4;
        let gap = l.sq * 0.12;
        let total = size * 4.0 + gap * 3.0;
        let x0 = area.x + (area.w - total) / 2.0;
        let y0 = area.y + (area.h - size) / 2.0;
        let card = Rect::new(
            x0 - gap * 2.0,
            y0 - gap * 2.0 - l.unit * 2.0,
            total + gap * 4.0,
            size + gap * 4.0 + l.unit * 2.0,
        );
        soft_shadow(card, l.unit, l.unit * 1.5, vec2(0.0, l.unit * 0.5), 0.6);
        rounded_rect(card, l.unit * 0.8, Color::new(0.12, 0.09, 0.07, 0.97));
        rounded_outline(card, l.unit * 0.8, 1.0, BRASS_SOFT);
        text_in(
            "Promotion",
            Rect::new(card.x, card.y + gap, card.w, l.unit * 2.0),
            &gfx.fonts.title,
            (l.unit * 1.2).round(),
            BRASS,
            true,
        );
        let mouse = Vec2::from(mouse_position());
        // Ignore input until the tap that opened the picker is fully over
        // (press and release can land in the same frame on fast taps).
        let clicked = self.promotion_armed && is_mouse_button_pressed(MouseButton::Left);
        if !self.promotion_armed
            && !is_mouse_button_down(MouseButton::Left)
            && !is_mouse_button_pressed(MouseButton::Left)
        {
            self.promotion_armed = true;
        }
        for (i, kind) in PieceKind::PROMOTIONS.iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * (size + gap), y0, size, size);
            let hover = r.contains(mouse);
            rounded_rect(r, size * 0.12, if hover { BUTTON_HOVER } else { BUTTON_BG });
            if hover {
                rounded_outline(r, size * 0.12, 1.5, BRASS);
            }
            let inset = size * 0.08;
            self.draw_piece(
                gfx,
                Piece::new(side, *kind),
                vec2(r.x + inset, r.y + inset),
                size - 2.0 * inset,
                1.0,
            );
            if clicked && hover {
                if let Some(m) = self.game.position().find_legal_move(from, to, Some(*kind)) {
                    self.reset_selection();
                    self.play(m, true);
                }
                self.reset_selection();
                return;
            }
        }
        if clicked && !card.contains(mouse) {
            // Tap outside the picker cancels the move.
            self.reset_selection();
        }
    }

    /// The series setup screen: step 0 chooses the opponent, step 1 the time
    /// control, the number of games, colors and computing power. Returns
    /// true while it is open (it then takes all input).
    fn draw_setup(&mut self, l: &Layout, gfx: &mut Gfx) -> bool {
        let Some(mut s) = self.setup else {
            return false;
        };
        let (w, h) = (screen_width(), screen_height());
        let u = l.unit;
        draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.55));
        let m = (w.min(h) * 0.03).max(8.0);
        let pw = (w - 2.0 * m).min(u * 70.0);
        let panel = Rect::new((w - pw) / 2.0, m, pw, h - 2.0 * m);
        soft_shadow(panel, u, u * 1.5, vec2(0.0, u * 0.5), 0.6);
        rounded_rect(panel, u * 0.8, Color::new(0.11, 0.085, 0.065, 0.97));
        rounded_outline(panel, u * 0.8, 1.0, BRASS_SOFT);

        let title = if s.step == 0 {
            "Choisissez votre adversaire"
        } else {
            "Votre série"
        };
        let tsize = fit_size(title, &gfx.fonts.title, u * 1.7, panel.w - u * 6.0);
        text_in(
            title,
            Rect::new(
                panel.x + u * 3.0,
                panel.y + u * 0.6,
                panel.w - u * 6.0,
                u * 2.6,
            ),
            &gfx.fonts.title,
            tsize,
            BRASS,
            true,
        );
        let close = Rect::new(
            panel.x + panel.w - u * 3.0,
            panel.y + u * 0.8,
            u * 2.2,
            u * 2.2,
        );
        let mouse = Vec2::from(mouse_position());
        let released = is_mouse_button_released(MouseButton::Left);
        let closing = button(close, "×", &gfx.fonts.bold, u * 1.4, false)
            || is_key_pressed(KeyCode::Escape)
            || (released && !panel.contains(mouse));
        let body = Rect::new(
            panel.x + u,
            panel.y + u * 3.6,
            panel.w - 2.0 * u,
            panel.h - u * 4.6,
        );
        let start = if s.step == 0 {
            self.setup_rivals(&mut s, body, l, gfx);
            false
        } else {
            self.setup_options(&mut s, body, l, gfx)
        };
        if start {
            self.setup = None;
            self.start_series(s);
        } else if closing {
            self.setup = None;
        } else {
            self.setup = Some(s);
        }
        true
    }

    /// Setup step 0: a card per character, plus Stockfish on desktop.
    fn setup_rivals(&mut self, s: &mut Setup, grid: Rect, l: &Layout, gfx: &mut Gfx) {
        let u = l.unit;
        let mouse = Vec2::from(mouse_position());
        let released = is_mouse_button_released(MouseButton::Left);
        let count = OPPONENTS.len() + usize::from(external::POSSIBLE);
        let cols = if grid.w > u * 44.0 { 2 } else { 1 };
        let rows = count.div_ceil(cols);
        let gap = u * 0.6;
        let cw = (grid.w - gap * (cols as f32 - 1.0)) / cols as f32;
        let ch = ((grid.h - gap * (rows as f32 - 1.0)) / rows as f32).min(u * 7.0);
        #[allow(clippy::needless_range_loop)] // the last card is not an opponent
        for i in 0..count {
            let (col, row) = (i / rows, i % rows);
            let r = Rect::new(
                grid.x + col as f32 * (cw + gap),
                grid.y + row as f32 * (ch + gap),
                cw,
                ch,
            );
            let is_sf = i == OPPONENTS.len();
            let hover = r.contains(mouse);
            let chosen = if is_sf {
                matches!(s.rival, Rival::Stockfish(_))
            } else {
                s.rival == Rival::Bot(i)
            };
            rounded_rect(
                r,
                ch * 0.18,
                if hover {
                    Color::new(1.0, 0.92, 0.78, 0.10)
                } else {
                    CARD_BG
                },
            );
            if chosen {
                rounded_outline(r, ch * 0.18, 1.5, BRASS);
            }
            let pad = ch * 0.12;
            let av = ch - 2.0 * pad;
            let (cx, cy) = (r.x + pad + av / 2.0, r.y + pad + av / 2.0);
            if is_sf {
                draw_circle(cx, cy, av / 2.0, Color::new(0.16, 0.2, 0.17, 1.0));
                text_in(
                    "SF",
                    Rect::new(r.x + pad, r.y + pad, av, av),
                    &gfx.fonts.title,
                    av * 0.42,
                    IVORY,
                    true,
                );
            } else {
                let tex = gfx.portraits.texture(i, av);
                draw_texture(tex, r.x + pad, r.y + pad, WHITE);
            }
            draw_circle_lines(
                cx,
                cy,
                av / 2.0,
                1.5,
                if chosen { BRASS } else { BRASS_SOFT },
            );
            let found = self.stockfish_source.is_some();
            let (name, title, bio, elo) = if is_sf {
                (
                    "Stockfish",
                    if matches!(self.stockfish_source, Some(Source::External(_))) {
                        "Moteur externe · de 2400 à pleine puissance"
                    } else {
                        "Stockfish 19 intégré · de 2400 à pleine puissance"
                    },
                    if found {
                        "Le plus fort moteur libre. Choisissez sa force à l'étape suivante."
                    } else if cfg!(feature = "stockfish") {
                        "Indisponible sur cet appareil (processeur trop ancien)."
                    } else {
                        "Introuvable : téléchargez-le sur stockfishchess.org et placez-le à côté de MyChess."
                    },
                    "2400+".to_string(),
                )
            } else {
                let o = &OPPONENTS[i];
                (o.name, o.title, o.bio, format!("≈ {}", o.elo))
            };
            let tx = r.x + pad * 2.0 + av;
            let tw = r.x + r.w - pad - tx;
            let nsize = (u * 1.0).min(ch * 0.24).round();
            let ssize = (u * 0.8).min(ch * 0.19).round();
            let elo_w = text_width(&elo, &gfx.fonts.bold, ssize);
            let name_size = fit_size(name, &gfx.fonts.bold, nsize, tw - elo_w - pad);
            let lines_h = if ch > u * 4.6 { 3.0 } else { 2.0 };
            let top = r.y + (ch - (nsize + ssize * 1.35 * (lines_h - 1.0))) / 2.0;
            let y = top + nsize * 0.8;
            text(
                name,
                tx,
                y,
                &gfx.fonts.bold,
                name_size,
                if chosen { BRASS } else { IVORY },
            );
            text(
                &elo,
                r.x + r.w - pad - elo_w,
                y,
                &gfx.fonts.bold,
                ssize,
                BRASS,
            );
            let t_size = fit_size(title, &gfx.fonts.regular, ssize, tw);
            text(
                title,
                tx,
                y + ssize * 1.45,
                &gfx.fonts.regular,
                t_size,
                MUTED,
            );
            // Without room for the bio, a missing Stockfish still says so.
            let bio_y = if lines_h > 2.0 {
                Some(y + ssize * 2.8)
            } else {
                None
            };
            if let Some(by) = bio_y {
                let lines = wrap(bio, &gfx.fonts.regular, ssize * 0.92, tw);
                if let Some(line) = lines.first() {
                    let line = if lines.len() > 1 {
                        format!("{line}…")
                    } else {
                        line.clone()
                    };
                    let color = if is_sf && !found {
                        Color::new(0.95, 0.6, 0.45, 0.95)
                    } else {
                        Color::new(0.72, 0.66, 0.58, 0.75)
                    };
                    text(&line, tx, by, &gfx.fonts.regular, ssize * 0.92, color);
                }
            }
            if hover && released {
                if is_sf {
                    // Look again: the player may just have put it in place.
                    self.stockfish_source = external::find_stockfish();
                    if self.stockfish_source.is_some() {
                        if !matches!(s.rival, Rival::Stockfish(_)) {
                            s.rival = Rival::Stockfish(SfStrength::Elo(2400));
                        }
                        s.step = 1;
                    } else {
                        self.toast = Some((
                            if cfg!(feature = "stockfish") {
                                "Stockfish ne peut pas fonctionner sur cet appareil.".to_string()
                            } else {
                                "Stockfish introuvable : placez l'exécutable « stockfish » à côté de MyChess, ou indiquez son chemin dans MYCHESS_STOCKFISH.".to_string()
                            },
                            get_time(),
                        ));
                    }
                } else {
                    s.rival = Rival::Bot(i);
                    s.step = 1;
                }
            }
        }
    }

    /// Setup step 1: options of the series. Returns true on "Commencer".
    fn setup_options(&mut self, s: &mut Setup, body: Rect, l: &Layout, gfx: &mut Gfx) -> bool {
        let u = l.unit;
        let mut y = body.y;
        // Opponent reminder, with a way back to the list.
        let head = Rect::new(body.x, y, body.w, u * 3.4);
        rounded_rect(head, u * 0.6, CARD_BG);
        let av = head.h - u * 0.8;
        let (ax, ay) = (head.x + u * 0.4, head.y + u * 0.4);
        match s.rival {
            Rival::Bot(i) => {
                let tex = gfx.portraits.texture(i, av);
                draw_texture(tex, ax, ay, WHITE);
            }
            Rival::Stockfish(_) => {
                draw_circle(
                    ax + av / 2.0,
                    ay + av / 2.0,
                    av / 2.0,
                    Color::new(0.16, 0.2, 0.17, 1.0),
                );
                text_in(
                    "SF",
                    Rect::new(ax, ay, av, av),
                    &gfx.fonts.title,
                    av * 0.42,
                    IVORY,
                    true,
                );
            }
        }
        draw_circle_lines(ax + av / 2.0, ay + av / 2.0, av / 2.0, 1.5, BRASS);
        let change = Rect::new(
            head.x + head.w - u * 6.4,
            head.y + u * 0.7,
            u * 6.0,
            u * 2.0,
        );
        let (name, sub) = match s.rival {
            Rival::Bot(i) => (
                OPPONENTS[i].name.to_string(),
                format!("{} · ≈ {} Elo", OPPONENTS[i].title, OPPONENTS[i].elo),
            ),
            Rival::Stockfish(_) => (
                "Stockfish".to_string(),
                self.stockfish_source
                    .as_ref()
                    .map_or(String::new(), Source::describe),
            ),
        };
        let tx = ax + av + u * 0.8;
        let tw = change.x - tx - u * 0.5;
        text(
            &name,
            tx,
            head.y + u * 1.5,
            &gfx.fonts.bold,
            fit_size(&name, &gfx.fonts.bold, u * 1.05, tw),
            IVORY,
        );
        text(
            &sub,
            tx,
            head.y + u * 2.65,
            &gfx.fonts.regular,
            fit_size(&sub, &gfx.fonts.regular, u * 0.8, tw),
            MUTED,
        );
        if button(change, "Changer", &gfx.fonts.regular, u * 0.85, false) {
            s.step = 0;
        }
        y += head.h + u * 0.8;

        let chip_h = u * 2.0;
        let fs = u * 0.85;
        let font = &gfx.fonts.regular;
        let chip_w = |label: &str| (text_width(label, font, fs) + u * 1.6).max(u * 3.2);
        let section = |y: &mut f32, label: &str, hint: &str| {
            text(label, body.x, *y + u * 0.9, &gfx.fonts.bold, u * 0.9, BRASS);
            if !hint.is_empty() {
                let lw = text_width(label, &gfx.fonts.bold, u * 0.9);
                let hs = fit_size(hint, font, u * 0.75, body.w - lw - u);
                text(hint, body.x + lw + u * 0.6, *y + u * 0.9, font, hs, MUTED);
            }
            *y += u * 1.4;
        };
        // The same, for a column of the body.
        let section_in = |y: f32, x: f32, w: f32, label: &str, hint: &str| {
            text(label, x, y + u * 0.9, &gfx.fonts.bold, u * 0.9, BRASS);
            if !hint.is_empty() {
                let lw = text_width(label, &gfx.fonts.bold, u * 0.9);
                let hs = fit_size(hint, font, u * 0.75, w - lw - u);
                text(hint, x + lw + u * 0.6, y + u * 0.9, font, hs, MUTED);
            }
        };

        // Who faces the opponent: the player, or our engine.
        section(
            &mut y,
            "Face à lui",
            if s.autoplay {
                "MyChess à pleine puissance joue seul, la série s'enchaîne"
            } else {
                "c'est vous qui jouez"
            },
        );
        let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
        for (label, auto) in [("Vous", false), ("MyChess (notre moteur)", true)] {
            if chip(f.next(chip_w(label)), label, font, fs, s.autoplay == auto) {
                s.autoplay = auto;
            }
        }
        y = f.bottom() + u * 0.9;

        // Stockfish strength.
        if let Rival::Stockfish(cur) = s.rival {
            let hint = match cur {
                SfStrength::Elo(_) => "bridé (UCI_Elo), 1 thread",
                SfStrength::Full => "aucune limite, tous les threads choisis",
            };
            section(&mut y, "Force de Stockfish", hint);
            let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
            for st in SfStrength::ALL {
                let label = st.label();
                if chip(f.next(chip_w(&label)), &label, font, fs, st == cur) {
                    s.rival = Rival::Stockfish(st);
                }
            }
            y = f.bottom() + u * 0.9;
        }

        // Time control.
        let hint = match s.tc {
            None => "chacun prend son temps".to_string(),
            Some(tc) if tc.inc_secs == 0 => format!("{} · temps fixe", tc.family()),
            Some(tc) => format!("{} · Fischer, +{} s par coup", tc.family(), tc.inc_secs),
        };
        section(&mut y, "Cadence", &hint);
        let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
        if chip(
            f.next(chip_w("Sans pendule")),
            "Sans pendule",
            font,
            fs,
            s.tc.is_none(),
        ) {
            s.tc = None;
            s.custom_on = false;
        }
        for tc in TIME_CONTROLS {
            let label = tc.label();
            let on = !s.custom_on && s.tc == Some(tc);
            if chip(f.next(chip_w(&label)), &label, font, fs, on) {
                s.tc = Some(tc);
                s.custom_on = false;
            }
        }
        let is_custom = s.custom_on;
        let label = "Personnalisée…";
        if chip(f.next(chip_w(label)), label, font, fs, is_custom) {
            s.tc = Some(s.custom);
            s.custom_on = true;
        }
        y = f.bottom() + u * 0.9;
        if is_custom {
            // Base time and increment, with − / + steppers.
            let mut changed = false;
            let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
            let base_min = s.custom.base_secs / 60;
            let steppers: [(&str, String, &[u32], u32, bool); 2] = [
                (
                    "Temps initial",
                    format!("{base_min} min"),
                    &CUSTOM_BASES,
                    base_min,
                    true,
                ),
                (
                    "Incrément",
                    format!("+{} s", s.custom.inc_secs),
                    &CUSTOM_INCS,
                    s.custom.inc_secs,
                    false,
                ),
            ];
            for (name, value, list, cur, is_base) in steppers {
                let r = f.next(text_width(name, font, fs) + u * 0.6);
                text_in(name, r, font, fs, MUTED, false);
                let minus = f.next(chip_h);
                let shown = f.next(u * 4.2);
                let plus = f.next(chip_h);
                f.x += u * 0.8;
                text_in(&value, shown, &gfx.fonts.bold, fs, IVORY, true);
                let i = list.iter().position(|&v| v >= cur).unwrap_or(0);
                let mut pick = None;
                if button(minus, "−", &gfx.fonts.bold, fs, false) && i > 0 {
                    pick = Some(list[i - 1]);
                }
                if button(plus, "+", &gfx.fonts.bold, fs, false) && i + 1 < list.len() {
                    pick = Some(list[i + 1]);
                }
                if let Some(v) = pick {
                    changed = true;
                    if is_base {
                        s.custom.base_secs = v * 60;
                    } else {
                        s.custom.inc_secs = v;
                    }
                }
            }
            if changed {
                s.tc = Some(s.custom);
            }
            y = f.bottom() + u * 0.9;
        }

        // Number of games.
        section(
            &mut y,
            "Nombre de parties",
            "score mis à jour après chaque partie",
        );
        let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
        for n in SERIES_LENGTHS {
            let label = n.to_string();
            if chip(f.next(u * 3.2), &label, font, fs, s.length == n) {
                s.length = n;
            }
        }
        y = f.bottom() + u * 0.9;

        // Colors, and beside them the evaluation of our engine at full
        // strength (classic or the network trained on this computer).
        let full_engine = s.autoplay
            || matches!(s.rival, Rival::Bot(i) if OPPONENTS[i].strength >= chess_engine::MAX_STRENGTH);
        let eval_choice = DESKTOP && full_engine;
        let left_w = if eval_choice { body.w * 0.42 } else { body.w };
        section_in(
            y,
            body.x,
            left_w,
            if s.autoplay {
                "Pièces de MyChess"
            } else {
                "Vos pièces"
            },
            if s.length > 1 {
                "pour la 1re partie, puis on alterne"
            } else {
                ""
            },
        );
        let mut f = Flow::new(body.x, y + u * 1.4, left_w, chip_h, u * 0.5);
        for side in [Side::White, Side::Black] {
            let label = side_name(side);
            if chip(f.next(u * 5.5), label, font, fs, s.human == side) {
                s.human = side;
            }
        }
        let mut bottom = f.bottom();
        if eval_choice {
            let x = body.x + body.w * 0.45;
            let w = body.w - body.w * 0.45;
            match &self.nnue {
                Some((_, g)) => {
                    section_in(
                        y,
                        x,
                        w,
                        "Évaluation de MyChess",
                        "classique ou réseau entraîné ici",
                    );
                    let mut f = Flow::new(x, y + u * 1.4, w, chip_h, u * 0.5);
                    let nnue = format!("NNUE (génération {g})");
                    for (label, on) in [("Classique", false), (nnue.as_str(), true)] {
                        if chip(f.next(chip_w(label)), label, font, fs, s.use_nnue == on) {
                            s.use_nnue = on;
                        }
                    }
                    bottom = bottom.max(f.bottom());
                }
                None => {
                    section_in(y, x, w, "Évaluation de MyChess", "");
                    let note = "classique · pas encore de réseau NNUE (voir Entraînement)";
                    text(
                        note,
                        x,
                        y + u * 2.6,
                        font,
                        fit_size(note, font, u * 0.75, w),
                        MUTED,
                    );
                }
            }
        }
        y = bottom + u * 0.9;

        // Computing power.
        let max = max_threads();
        let note = match s.rival {
            Rival::Stockfish(SfStrength::Elo(_)) if s.autoplay => {
                format!("{max} disponibles · pour MyChess (Stockfish bridé joue sur 1)")
            }
            Rival::Stockfish(SfStrength::Full) if s.autoplay => {
                format!("{max} disponibles · pour MyChess et pour Stockfish")
            }
            _ if s.autoplay => format!("{max} disponibles · pour MyChess"),
            Rival::Stockfish(SfStrength::Elo(_)) => {
                format!("{max} disponibles · Stockfish bridé n'en utilise qu'un")
            }
            Rival::Bot(i)
                if chess_engine::strength(OPPONENTS[i].strength)
                    .depth
                    .is_some_and(|d| d <= 6) =>
            {
                format!("{max} disponibles · ce personnage joue sur 1 thread")
            }
            _ => format!("{max} processeurs logiques disponibles"),
        };
        section(&mut y, "Threads de calcul", &note);
        let mut f = Flow::new(body.x, y, body.w, chip_h, u * 0.5);
        for n in thread_choices() {
            let label = n.to_string();
            if chip(f.next(u * 3.2), &label, font, fs, s.threads == n) {
                s.threads = n;
            }
        }

        // Actions.
        let bh = u * 2.4;
        let by = body.y + body.h - bh;
        let bw = (body.w * 0.4).min(u * 14.0);
        let go = Rect::new(body.x + body.w - bw, by, bw, bh);
        let back = Rect::new(go.x - bw * 0.6 - u * 0.6, by, bw * 0.6, bh);
        if button(back, "Retour", &gfx.fonts.regular, u * 0.95, false) {
            s.step = 0;
        }
        let label = if s.length > 1 {
            "Commencer la série"
        } else {
            "Commencer la partie"
        };
        button(go, label, &gfx.fonts.bold, u * 1.0, true)
    }

    /// The NNUE training screen: progress, counters, threads, start / pause.
    fn draw_training(&mut self, l: &Layout, gfx: &Gfx) {
        if !self.training_open {
            return;
        }
        let (w, h) = (screen_width(), screen_height());
        let u = l.unit;
        draw_rectangle(0.0, 0.0, w, h, Color::new(0.0, 0.0, 0.0, 0.55));
        let m = (w.min(h) * 0.03).max(8.0);
        let pw = (w - 2.0 * m).min(u * 44.0);
        let ph = (h - 2.0 * m).min(u * 37.0);
        let panel = Rect::new((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
        soft_shadow(panel, u, u * 1.5, vec2(0.0, u * 0.5), 0.6);
        rounded_rect(panel, u * 0.8, Color::new(0.11, 0.085, 0.065, 0.97));
        rounded_outline(panel, u * 0.8, 1.0, BRASS_SOFT);
        let title = "Entraînement NNUE";
        text_in(
            title,
            Rect::new(
                panel.x + u * 1.5,
                panel.y + u * 0.6,
                panel.w - u * 5.0,
                u * 2.6,
            ),
            &gfx.fonts.title,
            fit_size(title, &gfx.fonts.title, u * 1.7, panel.w - u * 6.0),
            BRASS,
            false,
        );
        let close = Rect::new(
            panel.x + panel.w - u * 3.0,
            panel.y + u * 0.8,
            u * 2.2,
            u * 2.2,
        );
        let mouse = Vec2::from(mouse_position());
        let released = is_mouse_button_released(MouseButton::Left);
        if button(close, "×", &gfx.fonts.bold, u * 1.4, false)
            || is_key_pressed(KeyCode::Escape)
            || (released && !panel.contains(mouse))
        {
            self.training_open = false;
        }

        let st = self.training.status.lock().unwrap().clone();
        let running = self.training.is_running();
        let x = panel.x + u * 1.5;
        let bw = panel.w - u * 3.0;
        let font = &gfx.fonts.regular;
        let mut y = panel.y + u * 4.0;

        // Phase and progress bar.
        let (phase, progress) = match st.phase {
            _ if !running => ("En pause".to_string(), None),
            training::Phase::Idle => ("Pause en cours…".to_string(), None),
            training::Phase::Playing => (
                format!(
                    "Parties contre lui-même · {} / {} positions avant l'apprentissage",
                    format_count(st.fresh.min(training::ROUND_POSITIONS)),
                    format_count(training::ROUND_POSITIONS)
                ),
                Some(st.progress),
            ),
            training::Phase::Training { epoch, epochs } => (
                format!(
                    "Apprentissage de la génération {} · époque {epoch} / {epochs}",
                    st.generation + 1
                ),
                Some(st.progress),
            ),
        };
        let fs = u * 0.9;
        text(
            &phase,
            x,
            y,
            &gfx.fonts.bold,
            fit_size(&phase, &gfx.fonts.bold, fs, bw),
            IVORY,
        );
        y += u * 0.8;
        let bar = Rect::new(x, y, bw, u * 0.7);
        rounded_rect(bar, u * 0.35, CARD_BG);
        if let Some(p) = progress {
            let p = p.clamp(0.0, 1.0);
            if p > 0.0 {
                rounded_rect(
                    Rect::new(bar.x, bar.y, (bar.w * p).max(bar.h), bar.h),
                    u * 0.35,
                    BRASS,
                );
            }
        }
        y += u * 1.9;

        // Counters.
        let speed = if running && st.positions_per_sec > 0.0 {
            format!("{:.0} positions/s", st.positions_per_sec)
        } else {
            "–".to_string()
        };
        let rows = [
            ("Positions cette session", format_count(st.session)),
            (
                "Positions au total (depuis le début)",
                format_count(st.all_time),
            ),
            (
                "Positions gardées pour l'apprentissage",
                format_count(st.positions),
            ),
            ("Vitesse de génération", speed),
            (
                "Génération du réseau",
                if st.generation == 0 {
                    "aucune (1re après 2 M positions)".to_string()
                } else {
                    st.generation.to_string()
                },
            ),
            (
                "Perte de validation (dernière génération)",
                st.val_loss.map_or("–".to_string(), |v| format!("{v:.5}")),
            ),
        ];
        let row_h = u * 1.45;
        let card = Rect::new(x, y - u * 0.3, bw, row_h * rows.len() as f32 + u * 0.4);
        rounded_rect(card, u * 0.5, CARD_BG);
        for (label, value) in rows {
            let ty = y + row_h * 0.75;
            text(
                label,
                x + u * 0.6,
                ty,
                font,
                fit_size(label, font, fs, bw * 0.62),
                MUTED,
            );
            let vw = text_width(&value, &gfx.fonts.bold, fs);
            text(
                &value,
                x + bw - u * 0.6 - vw,
                ty,
                &gfx.fonts.bold,
                fs,
                IVORY,
            );
            y += row_h;
        }
        y += u * 1.2;

        // Threads.
        let label = "Threads";
        text(label, x, y + u * 0.9, &gfx.fonts.bold, fs, BRASS);
        let hint = if running && st.threads != self.training_threads {
            format!(
                "{} en cours · le nouveau choix vaut à la reprise",
                st.threads
            )
        } else {
            format!("{} processeurs logiques disponibles", max_threads())
        };
        let lw = text_width(label, &gfx.fonts.bold, fs);
        text(
            &hint,
            x + lw + u * 0.6,
            y + u * 0.9,
            font,
            fit_size(&hint, font, u * 0.75, bw - lw - u),
            MUTED,
        );
        y += u * 1.4;
        let chip_h = u * 2.0;
        let mut f = Flow::new(x, y, bw, chip_h, u * 0.5);
        let max = max_threads();
        let mut choices: Vec<usize> = (1..=max.min(8)).collect();
        for n in [12, 16, 24, 32, 48, 64, 96, 128] {
            if n <= max {
                choices.push(n);
            }
        }
        if !choices.contains(&max) {
            choices.push(max);
        }
        for n in choices {
            let label = n.to_string();
            if chip(
                f.next(u * 2.6),
                &label,
                font,
                u * 0.85,
                self.training_threads == n,
            ) {
                self.training_threads = n;
            }
        }
        y = f.bottom() + u * 1.0;

        // Where the files are, and a word on what to expect.
        let folder = training::dir().map_or(String::new(), |d| d.display().to_string());
        let notes = [
            format!("Dossier : {folder}"),
            "Tout est sauvegardé : vous pouvez fermer l'application et reprendre le lendemain."
                .to_string(),
            "Les premières générations jouent moins bien que l'évaluation classique ;".to_string(),
            "le réseau la dépasse en général après plusieurs dizaines de millions de positions."
                .to_string(),
        ];
        let ns = u * 0.72;
        for n in &notes {
            let n = ellipsize(n, font, ns, bw);
            text(&n, x, y + u * 0.7, font, ns, MUTED);
            y += u * 1.05;
        }

        // Start / pause.
        let bh = u * 2.4;
        let by = panel.y + panel.h - bh - u * 1.2;
        let bwid = (bw * 0.45).min(u * 15.0);
        let go = Rect::new(panel.x + panel.w - u * 1.5 - bwid, by, bwid, bh);
        let stopping = running && self.training.stopping();
        let label = if !running {
            if st.all_time > 0 {
                "Reprendre l'entraînement"
            } else {
                "Démarrer l'entraînement"
            }
        } else if stopping {
            "Pause en cours…"
        } else {
            "Mettre en pause"
        };
        if button(go, label, &gfx.fonts.bold, u * 0.95, !running) && !stopping {
            if running {
                self.training.pause();
            } else {
                self.training.start(self.training_threads);
            }
        }
        if let Some(e) = &st.error {
            let e = ellipsize(&format!("Erreur : {e}"), font, ns, go.x - x - u);
            text(
                &e,
                x,
                by + bh * 0.65,
                font,
                ns,
                Color::new(0.95, 0.5, 0.4, 1.0),
            );
        }
    }

    /// End-of-game card over the board. Returns true if it consumed a click.
    fn draw_result(&mut self, l: &Layout, gfx: &Gfx) -> bool {
        if self.result_dismissed || self.view.is_some() {
            return false;
        }
        let Some((winner, why)) = self.result() else {
            return false;
        };
        // Let the final move finish sliding first.
        if self
            .anim
            .as_ref()
            .is_some_and(|a| get_time() - a.start < MOVE_ANIM_SECS + 0.3)
        {
            return false;
        }
        let u = l.unit;
        let area = l.play_area();
        draw_rectangle(
            area.x,
            area.y,
            area.w,
            area.h,
            Color::new(0.0, 0.0, 0.0, 0.35),
        );
        let vs = self.mode == Mode::VsComputer;
        let title = match winner {
            None => "Partie nulle".to_string(),
            Some(w) if vs && self.autoplay && w == self.human => "MyChess gagne".to_string(),
            Some(w) if vs && w == self.human => "Victoire !".to_string(),
            Some(_) if vs => format!("{} l'emporte", self.rival_name()),
            Some(w) => format!("Les {} gagnent", side_name(w).to_lowercase()),
        };
        let mut sub = why;
        if let Some(c) = sub.get(..1) {
            sub = c.to_uppercase() + &sub[1..];
        }
        sub.push('.');
        let series_line = (vs && self.series.length > 1).then(|| {
            if self.series.is_finished() {
                format!(
                    "Série terminée : {}  ·  {} / {}",
                    self.series.score_label(),
                    self.series.points(),
                    self.series.length
                )
            } else {
                format!(
                    "Série : partie {}/{}  ·  {}",
                    self.series.records.len(),
                    self.series.length,
                    self.series.score_label()
                )
            }
        });
        let w = (area.w * 0.84).min(u * 26.0);
        let h = u * if series_line.is_some() { 10.4 } else { 8.8 };
        let card = Rect::new(
            area.x + (area.w - w) / 2.0,
            area.y + (area.h - h) / 2.0,
            w,
            h,
        );
        soft_shadow(card, u, u * 1.5, vec2(0.0, u * 0.5), 0.6);
        rounded_rect(card, u * 0.8, Color::new(0.12, 0.09, 0.07, 0.96));
        rounded_outline(card, u * 0.8, 1.0, BRASS_SOFT);
        let tsize = fit_size(&title, &gfx.fonts.title, u * 2.0, w * 0.9);
        text_in(
            &title,
            Rect::new(card.x, card.y + u * 0.8, card.w, u * 2.6),
            &gfx.fonts.title,
            tsize,
            BRASS,
            true,
        );
        let ssize = fit_size(&sub, &gfx.fonts.regular, u, w * 0.9);
        text_in(
            &sub,
            Rect::new(card.x, card.y + u * 3.4, card.w, u * 1.6),
            &gfx.fonts.regular,
            ssize,
            IVORY,
            true,
        );
        if let Some(line) = &series_line {
            let size = fit_size(line, &gfx.fonts.bold, u * 0.95, w * 0.9);
            text_in(
                line,
                Rect::new(card.x, card.y + u * 5.0, card.w, u * 1.6),
                &gfx.fonts.bold,
                size,
                BRASS,
                true,
            );
        }
        let mut labels: Vec<(&str, u8)> = Vec::new();
        let countdown;
        let next = if !vs || self.series.length == 1 {
            "Rejouer"
        } else if self.series.is_finished() {
            "Rejouer la série"
        } else if let (true, Some(t)) = (self.autoplay, self.ended_at) {
            let left = (AUTO_NEXT_SECS - (get_time() - t)).ceil().max(1.0);
            countdown = format!("Suivante ({left} s)");
            &countdown
        } else {
            "Partie suivante"
        };
        labels.push((next, 0));
        labels.push(("Voir la partie", 1));
        labels.push(("Analyser", 3));
        if DESKTOP {
            labels.push(("Sauver PGN", 2));
        }
        let gap = u * 0.5;
        let pad = u * 0.8;
        let n = labels.len() as f32;
        let bw = (w - 2.0 * pad - gap * (n - 1.0)) / n;
        let by = card.y + h - u * 3.2;
        for (k, (label, id)) in labels.iter().enumerate() {
            let r = Rect::new(card.x + pad + k as f32 * (bw + gap), by, bw, u * 2.3);
            let font = if *id == 0 {
                &gfx.fonts.bold
            } else {
                &gfx.fonts.regular
            };
            if button(r, label, font, u * 0.95, *id == 0) {
                match id {
                    0 if vs => self.next_game(),
                    0 => self.new_game(),
                    1 => self.result_dismissed = true,
                    3 => self.open_review(),
                    _ => self.save_pgn(),
                }
                return true;
            }
        }
        is_mouse_button_released(MouseButton::Left) && card.contains(Vec2::from(mouse_position()))
    }

    /// A short message at the bottom of the screen (e.g. where a file was saved).
    fn draw_toast(&self, l: &Layout, gfx: &Gfx) {
        let Some((msg, since)) = &self.toast else {
            return;
        };
        let u = l.unit;
        let (w, h) = (screen_width(), screen_height());
        let fade = ((5.0 - (get_time() - since)) as f32).clamp(0.0, 1.0);
        let max_w = (w - 4.0 * u).min(u * 44.0);
        let lines = wrap(msg, &gfx.fonts.regular, u * 0.85, max_w - 2.0 * u);
        let lh = u * 1.25;
        let tw = lines
            .iter()
            .map(|s| text_width(s, &gfx.fonts.regular, u * 0.85))
            .fold(0.0, f32::max);
        let r = Rect::new(
            (w - tw) / 2.0 - u,
            h - u * 2.0 - lh * lines.len() as f32 - u,
            tw + 2.0 * u,
            lh * lines.len() as f32 + u,
        );
        rounded_rect(r, u * 0.6, Color::new(0.08, 0.06, 0.05, 0.94 * fade));
        rounded_outline(r, u * 0.6, 1.0, Color::new(0.85, 0.70, 0.42, 0.5 * fade));
        for (i, line) in lines.iter().enumerate() {
            text(
                line,
                r.x + u,
                r.y + u * 0.5 + lh * (i as f32 + 0.78),
                &gfx.fonts.regular,
                u * 0.85,
                Color::new(0.96, 0.93, 0.87, fade),
            );
        }
    }
}

/// Converts SAN piece letters to French notation (Roi, Dame, Tour, Fou, Cavalier).
fn french_san(san: &str) -> String {
    san.chars()
        .map(|c| match c {
            'K' => 'R',
            'Q' => 'D',
            'R' => 'T',
            'B' => 'F',
            'N' => 'C',
            other => other,
        })
        .collect()
}

fn draw_reason(r: DrawReason) -> &'static str {
    match r {
        DrawReason::Stalemate => "pat",
        DrawReason::FiftyMoveRule => "règle des 50 coups",
        DrawReason::ThreefoldRepetition => "triple répétition",
        DrawReason::InsufficientMaterial => "matériel insuffisant",
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "MyChess".to_owned(),
        window_width: 1480,
        window_height: 940,
        high_dpi: true,
        // Many phone GPUs offer no 8x (sometimes no) multisampled surface, and
        // miniquad aborts when none matches: that was a black screen on
        // Android. Desktop gets MSAA; mobiles have dense screens anyway.
        sample_count: if cfg!(any(target_os = "android", target_os = "ios")) {
            1
        } else {
            4
        },
        window_resizable: true,
        icon: Some(window_icon()),
        ..Default::default()
    }
}

/// The app icon for the window and the taskbar (tools/icon.py).
fn window_icon() -> miniquad::conf::Icon {
    fn rgba<const N: usize>(png: &[u8]) -> [u8; N] {
        let img = Image::from_file_with_format(png, Some(ImageFormat::Png))
            .expect("embedded icon is a valid PNG");
        img.bytes.try_into().expect("icon size")
    }
    miniquad::conf::Icon {
        small: rgba(include_bytes!("../assets/icon/png/icon-16.png")),
        medium: rgba(include_bytes!("../assets/icon/png/icon-32.png")),
        big: rgba(include_bytes!("../assets/icon/png/icon-64.png")),
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    // Make panics visible in `adb logcat` / the console instead of a silent
    // black screen.
    std::panic::set_hook(Box::new(|info| {
        macroquad::logging::error!("MyChess panic: {}", info);
    }));
    let mut app = App::new();
    // Development aid: MYCHESS_REVIEW_DEMO="e2e4 e7e5 ..." loads a game
    // between two players and opens its review.
    if let Ok(moves) = std::env::var("MYCHESS_REVIEW_DEMO") {
        app.mode = Mode::TwoPlayers;
        app.new_game();
        for m in moves.split_whitespace() {
            let _ = app.game.play_uci(m);
        }
        app.open_review();
    }
    let mut gfx = Gfx {
        fonts: Fonts::load(),
        art: PieceArt::load(),
        portraits: Portraits::load(&OPPONENTS.map(|o| o.portrait)),
        board: None,
        backdrop: None,
    };
    loop {
        let layout = Layout::compute();
        let (w, h) = (screen_width(), screen_height());
        let bg = gfx.backdrop(w as u32, h as u32).clone();
        draw_texture_ex(
            &bg,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(w, h)),
                ..Default::default()
            },
        );

        app.tick();
        app.update_review();
        let overlay_open = app.review_open()
            || app.setup.is_some()
            || app.training_open
            || app.promotion.is_some()
            || (app.is_over() && !app.result_dismissed && app.view.is_none());
        if !overlay_open {
            app.handle_board_input(&layout);
        }
        app.update_ai();

        app.draw_board(&layout, &mut gfx);
        let reviewing = app.review_ready();
        let action = if reviewing {
            app.draw_review_marks(&layout, &gfx);
            app.draw_review_panel(&layout, &gfx)
        } else {
            app.draw_panels(&layout, &mut gfx)
        };
        app.draw_promotion(&layout, &mut gfx);
        let setup_was_open = app.setup.is_some() || app.training_open;
        let consumed = !setup_was_open
            && (app.draw_review_overlay(&layout, &gfx) || app.draw_result(&layout, &gfx));
        app.draw_setup(&layout, &mut gfx);
        app.draw_training(&layout, &gfx);
        app.draw_toast(&layout, &gfx);
        if let Some(a) = action.filter(|_| app.promotion.is_none() && !consumed && !setup_was_open)
        {
            app.apply(a);
        }

        // Keyboard shortcuts on desktop (only navigation while reviewing).
        if reviewing {
            for (k, a) in [
                (KeyCode::Left, Action::ViewPrev),
                (KeyCode::Right, Action::ViewNext),
                (KeyCode::Home, Action::ViewStart),
                (KeyCode::End, Action::ViewEnd),
                (KeyCode::F, Action::Flip),
            ] {
                if is_key_pressed(k) {
                    app.apply(a);
                }
            }
        } else if !setup_was_open && app.promotion.is_none() && !app.review_open() {
            let keys = [
                (KeyCode::Left, Action::ViewPrev),
                (KeyCode::Right, Action::ViewNext),
                (KeyCode::Home, Action::ViewStart),
                (KeyCode::End, Action::ViewEnd),
                (KeyCode::F, Action::Flip),
                (KeyCode::P, Action::TogglePieces),
                (KeyCode::U, Action::Undo),
                (KeyCode::Backspace, Action::Undo),
            ];
            for (k, a) in keys {
                if is_key_pressed(k) {
                    app.apply(a);
                }
            }
            if is_key_pressed(KeyCode::S) && DESKTOP {
                app.apply(Action::SavePgn);
            }
        }

        next_frame().await;
    }
}
