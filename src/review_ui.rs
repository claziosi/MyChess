//! Game review screen, in the spirit of chess.com's "Game Review": the
//! player picks the analysing engine (MyChess or Stockfish) and a depth, the
//! whole game is analysed in the background, then each player gets a score
//! out of 100 and every move a class, with explanations of the errors and
//! the better moves (shown with an arrow on the board).

use super::*;
use crate::icons::{nav_button, Icon};
use chess_engine::review::{self, Amount, Comment, Eval, MoveClass, PosEval, Review};
use chess_engine::{Limits, Position};
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Analyser {
    MyChess,
    Stockfish,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Depth {
    Quick,
    Normal,
    Deep,
}

impl Depth {
    const ALL: [Depth; 3] = [Depth::Quick, Depth::Normal, Depth::Deep];

    fn millis(self) -> u64 {
        match self {
            Depth::Quick => 250,
            Depth::Normal => 700,
            Depth::Deep => 1800,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Depth::Quick => tr("Rapide|analyse"),
            Depth::Normal => tr("Normale"),
            Depth::Deep => tr("Approfondie"),
        }
    }
}

type JobResult = Result<Vec<PosEval>, String>;

pub struct Job {
    rx: Receiver<JobResult>,
    done: Arc<AtomicUsize>,
    total: usize,
    stop: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub enum Phase {
    Setup,
    Running(Job),
    Done(Box<Review>),
    Failed(String),
}

pub struct ReviewState {
    analyser: Analyser,
    depth: Depth,
    phase: Phase,
    /// "Stockfish 19 · approfondie".
    engine_label: String,
    names: [String; 2],
}

/// An analysis of a saved game running in the background.
pub struct BgAnalysis {
    path: std::path::PathBuf,
    game: Game,
    analyser: Analyser,
    depth: Depth,
    label: String,
    job: Job,
}

/// The review of `game` from the evaluations of its positions.
fn build_review(game: &Game, evals: &[PosEval]) -> Review {
    let start = *game.position_at(0);
    let moves = game.moves().to_vec();
    let book = |i: usize| {
        i < 30
            && chess_engine::book::book_moves(game.position_at(i))
                .iter()
                .any(|(m, _)| *m == moves[i])
    };
    review::review(&start, &moves, evals, book)
}

/// What is kept of an analysis (see `storage::SavedAnalysis`).
fn analysis_record(
    game: &Game,
    evals: &[PosEval],
    r: &Review,
    analyser: Analyser,
    depth: Depth,
    label: String,
) -> storage::SavedAnalysis {
    let eval_text = |e: Eval| match e {
        Eval::Cp(c) => format!("cp:{c}"),
        Eval::Mate(m) => format!("mat:{m}"),
    };
    storage::SavedAnalysis {
        label,
        analyser: prefs::name_of(analyser, &prefs::ANALYSERS).to_string(),
        depth: prefs::name_of(depth, &prefs::DEPTHS).to_string(),
        moves: game.moves().iter().map(|m| m.to_uci()).collect(),
        scores: (r.white.score, r.black.score),
        evals: evals
            .iter()
            .map(|e| {
                (
                    eval_text(e.eval),
                    e.best.map_or(String::new(), |m| m.to_uci()),
                    e.pv.iter().map(|m| m.to_uci()).collect(),
                )
            })
            .collect(),
    }
}

impl ReviewState {
    /// The analyser and depth chosen (kept in the preferences).
    pub fn choice(&self) -> (Analyser, Depth) {
        (self.analyser, self.depth)
    }
}

/// Colour of a move class (chess.com-like palette).
pub fn class_color(c: MoveClass) -> Color {
    match c {
        MoveClass::Brilliant => Color::new(0.11, 0.73, 0.67, 1.0),
        MoveClass::Best => Color::new(0.47, 0.71, 0.24, 1.0),
        MoveClass::Excellent => Color::new(0.40, 0.66, 0.30, 1.0),
        MoveClass::Good => Color::new(0.55, 0.64, 0.45, 1.0),
        MoveClass::Book => Color::new(0.66, 0.53, 0.40, 1.0),
        MoveClass::Forced => Color::new(0.55, 0.55, 0.55, 1.0),
        MoveClass::Inaccuracy => Color::new(0.94, 0.76, 0.22, 1.0),
        MoveClass::Mistake => Color::new(0.91, 0.54, 0.20, 1.0),
        MoveClass::Miss => Color::new(0.86, 0.38, 0.38, 1.0),
        MoveClass::Blunder => Color::new(0.82, 0.22, 0.19, 1.0),
    }
}

/// Glyph drawn inside a class badge (plain characters the fonts have).
fn class_glyph(c: MoveClass) -> &'static str {
    match c {
        MoveClass::Brilliant => "!!",
        MoveClass::Best => "",
        MoveClass::Excellent => "!",
        MoveClass::Good => "",
        // Initial of the "Book" class name in each language.
        MoveClass::Book => tr("T"),
        MoveClass::Forced => "=",
        MoveClass::Inaccuracy => "?!",
        MoveClass::Mistake => "?",
        MoveClass::Miss => "×",
        MoveClass::Blunder => "??",
    }
}

/// A round badge for a move class: a star for the best move, a tick for a
/// good move, otherwise the annotation symbol.
fn badge(center: Vec2, radius: f32, c: MoveClass, gfx: &Gfx) {
    draw_circle(
        center.x + radius * 0.08,
        center.y + radius * 0.12,
        radius,
        Color::new(0.0, 0.0, 0.0, 0.35),
    );
    draw_circle(center.x, center.y, radius, class_color(c));
    draw_circle_lines(
        center.x,
        center.y,
        radius,
        1.2,
        Color::new(1.0, 1.0, 1.0, 0.55),
    );
    let white = Color::new(1.0, 1.0, 1.0, 0.97);
    match c {
        MoveClass::Best => {
            // Five-pointed star.
            let r_out = radius * 0.62;
            let r_in = r_out * 0.42;
            let pt = |k: usize, r: f32| {
                let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
                center + vec2(a.cos(), a.sin()) * r
            };
            for k in 0..5 {
                let tip = pt(2 * k, r_out);
                let l = pt(2 * k + 9, r_in);
                let r = pt(2 * k + 1, r_in);
                draw_triangle(tip, l, r, white);
                draw_triangle(center, l, r, white);
            }
        }
        MoveClass::Good => {
            let t = (radius * 0.2).max(1.5);
            let a = center + vec2(-0.45, 0.02) * radius;
            let b = center + vec2(-0.12, 0.35) * radius;
            let d = center + vec2(0.48, -0.35) * radius;
            draw_line(a.x, a.y, b.x, b.y, t, white);
            draw_line(b.x, b.y, d.x, d.y, t, white);
        }
        _ => {
            let g = class_glyph(c);
            let size = (radius * if g.len() > 1 { 1.05 } else { 1.3 }).round();
            text_in(
                g,
                Rect::new(
                    center.x - radius,
                    center.y - radius,
                    radius * 2.0,
                    radius * 2.0,
                ),
                &gfx.fonts.bold,
                size,
                white,
                true,
            );
        }
    }
}

/// An arrow between two points (best move suggestion).
fn arrow(from: Vec2, to: Vec2, width: f32, color: Color) {
    let d = to - from;
    let len = d.length();
    if len < 1.0 {
        return;
    }
    let dir = d / len;
    let n = vec2(-dir.y, dir.x);
    let head = width * 2.4;
    let base = to - dir * head;
    let a = from + n * width / 2.0;
    let b = from - n * width / 2.0;
    let c = base + n * width / 2.0;
    let e = base - n * width / 2.0;
    draw_triangle(a, b, c, color);
    draw_triangle(b, c, e, color);
    draw_triangle(to, base + n * head * 0.62, base - n * head * 0.62, color);
}

fn to_review_eval(s: Score) -> Eval {
    match s {
        Score::Cp(c) => Eval::Cp(c),
        Score::Mate(m) => Eval::Mate(m),
    }
}

/// Replays a UCI move list from `pos`, stopping at the first bad move.
fn parse_line(pos: &Position, line: &[String]) -> Vec<Move> {
    let mut p = *pos;
    let mut out = Vec::new();
    for s in line {
        match p.parse_uci(s) {
            Some(m) if p.legal_moves().contains(&m) => {
                out.push(m);
                p = p.make_move(m);
            }
            _ => break,
        }
    }
    out
}

impl App {
    fn review_names(&self) -> [String; 2] {
        [
            self.player_label(Side::White).0,
            self.player_label(Side::Black).0,
        ]
    }

    /// The review can be offered (a finished game, or a game between two
    /// people, with some moves).
    pub fn can_review(&self) -> bool {
        self.game.ply_count() >= 2
            && (self.is_over()
                || matches!(self.mode, Mode::TwoPlayers | Mode::Saved)
                || (self.mode == Mode::Online
                    && self.online.game.as_ref().is_some_and(|g| g.archived)))
            && self.ai.is_none()
    }

    pub fn open_review(&mut self) {
        self.open_review_with(true);
    }

    /// Opens the review: the saved analysis of this game when there is one
    /// (and `saved`), else the engine choice.
    fn open_review_with(&mut self, saved: bool) {
        if !self.can_review() {
            return;
        }
        if saved && self.load_saved_review() {
            return;
        }
        let (analyser, depth) = match self.review_choice {
            // The last choice, Stockfish only where this build has it.
            Some((Analyser::Stockfish, d)) if self.stockfish_source.is_none() => {
                (Analyser::MyChess, d)
            }
            Some(c) => c,
            None if self.stockfish_source.is_some() => (Analyser::Stockfish, Depth::Normal),
            None => (Analyser::MyChess, Depth::Normal),
        };
        self.review = Some(ReviewState {
            analyser,
            depth,
            phase: Phase::Setup,
            engine_label: String::new(),
            names: self.review_names(),
        });
        self.result_dismissed = true;
        self.reset_selection();
    }

    pub fn close_review(&mut self) {
        self.review = None;
    }

    pub fn review_open(&self) -> bool {
        self.review.is_some()
    }

    /// The analysis is finished and shown in the panel.
    pub fn review_ready(&self) -> bool {
        matches!(self.review.as_ref().map(|r| &r.phase), Some(Phase::Done(_)))
    }

    /// Starts analysing `game` in the background (one evaluation per
    /// position). Returns the job and the engine's label.
    fn spawn_analysis(
        &self,
        game: &Game,
        analyser: Analyser,
        depth: Depth,
    ) -> Result<(Job, String), String> {
        let net = self.engine_net();
        let moves = game.moves().to_vec();
        let positions: Vec<Position> = (0..=moves.len()).map(|i| *game.position_at(i)).collect();
        let total = positions.len();
        let done = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let ms = depth.millis();
        let threads = self.threads;
        let label = match analyser {
            Analyser::MyChess => format!("MyChess · {}", depth.label().to_lowercase()),
            Analyser::Stockfish => format!("Stockfish · {}", depth.label().to_lowercase()),
        };
        let (d, s) = (done.clone(), stop.clone());
        match analyser {
            Analyser::MyChess => {
                std::thread::spawn(move || {
                    let mut searcher = Searcher::new(64);
                    searcher.set_threads(threads);
                    searcher.set_network(net);
                    searcher.set_stop_flag(s.clone());
                    let mut out = Vec::new();
                    for (i, pos) in positions.iter().enumerate() {
                        if s.load(Ordering::Relaxed) {
                            return;
                        }
                        let hist: Vec<u64> = positions[..i].iter().map(|p| p.hash()).collect();
                        let limits = Limits::movetime(Duration::from_millis(ms));
                        out.push(review::mychess_eval(
                            &mut searcher,
                            pos,
                            &hist,
                            limits,
                            |_| {},
                        ));
                        d.store(i + 1, Ordering::Relaxed);
                    }
                    let _ = tx.send(Ok(out));
                });
            }
            Analyser::Stockfish => {
                let Some(source) = self.stockfish_source.clone() else {
                    return Err(tr("Stockfish n'est pas disponible.").into());
                };
                let engine = self.stockfish.clone();
                std::thread::spawn(move || {
                    let mut out = Vec::new();
                    for (i, pos) in positions.iter().enumerate() {
                        if s.load(Ordering::Relaxed) {
                            return;
                        }
                        let pe = match review::terminal_eval(pos) {
                            Some(pe) => pe,
                            None => {
                                // The engine is taken for one position at a
                                // time: a game against Stockfish going on
                                // meanwhile still gets its moves.
                                let mut guard = engine.lock().unwrap();
                                if guard.is_none() {
                                    match UciEngine::start(&source) {
                                        Ok(e) => *guard = Some(e),
                                        Err(e) => {
                                            let _ = tx.send(Err(format!(
                                                "Stockfish n'a pas démarré : {e}"
                                            )));
                                            return;
                                        }
                                    }
                                }
                                let e = guard.as_mut().unwrap();
                                e.configure(SfStrength::Full, threads, external::SF_HASH_MB);
                                let a = e.analyse(&moves[..i], &format!("movetime {ms}"), &s);
                                drop(guard);
                                let pv = parse_line(pos, &a.pv);
                                let best = a
                                    .best
                                    .as_deref()
                                    .and_then(|b| pos.parse_uci(b))
                                    .or(pv.first().copied());
                                PosEval {
                                    eval: a.score.map_or(Eval::Cp(0), to_review_eval),
                                    best,
                                    pv,
                                }
                            }
                        };
                        out.push(pe);
                        d.store(i + 1, Ordering::Relaxed);
                    }
                    let _ = tx.send(Ok(out));
                });
            }
        }
        Ok((
            Job {
                rx,
                done,
                total,
                stop,
            },
            label,
        ))
    }

    pub fn start_review(&mut self) {
        // A game from an online history (or observed): kept in "Parties"
        // first, so its analysis is kept with it.
        if self.mode == Mode::Online && self.game_file().is_none() && !self.online_busy() {
            let choice = self.review.as_ref().map(|s| s.choice());
            if self.keep_online_game() {
                self.open_review_with(false);
                if let (Some(st), Some((a, d))) = (self.review.as_mut(), choice) {
                    st.analyser = a;
                    st.depth = d;
                }
                self.tab = Tab::Analysis;
            }
        }
        let Some((analyser, depth)) = self.review.as_ref().map(|st| (st.analyser, st.depth)) else {
            return;
        };
        let res = self.spawn_analysis(&self.game, analyser, depth);
        let Some(st) = self.review.as_mut() else {
            return;
        };
        match res {
            Ok((job, label)) => {
                st.engine_label = label;
                st.phase = Phase::Running(job);
            }
            Err(e) => st.phase = Phase::Failed(e),
        }
    }

    /// Collects the finished analysis (called every frame).
    pub fn update_review(&mut self) {
        let Some(st) = self.review.as_mut() else {
            return;
        };
        let Phase::Running(job) = &st.phase else {
            return;
        };
        let res = match job.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("L'analyse s'est interrompue.").into()),
        };
        match res {
            Ok(evals) => {
                let r = build_review(&self.game, &evals);
                let (analyser, depth, label) = (st.analyser, st.depth, st.engine_label.clone());
                st.phase = Phase::Done(Box::new(r));
                self.save_review(&evals, analyser, depth, label);
                self.set_view(1);
            }
            Err(e) => st.phase = Phase::Failed(e),
        }
    }

    /// Keeps a finished analysis next to the game's file.
    fn save_review(&mut self, evals: &[PosEval], analyser: Analyser, depth: Depth, label: String) {
        let Some(path) = self.game_file() else {
            return; // a game that isn't saved (observed online...)
        };
        let Some(Phase::Done(r)) = self.review.as_ref().map(|s| &s.phase) else {
            return;
        };
        let a = analysis_record(&self.game, evals, r, analyser, depth, label);
        if storage::write_analysis(&path, &a).is_err() {
            self.toast = Some((tr("Impossible d'enregistrer l'analyse").into(), get_time()));
        }
        self.saved_games = None;
    }

    /// "Parties" tab: analyses a saved game in the background (several can
    /// run at once; Stockfish takes them one after the other).
    pub fn analyse_saved_in_background(&mut self, info: &storage::SavedGame) {
        if self.bg_analyses.iter().any(|b| b.path == info.path) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&info.path) else {
            return;
        };
        let game = storage::game_from_pgn(&text);
        if game.ply_count() < 2 {
            return;
        }
        let (analyser, depth) = match self.review_choice {
            Some((Analyser::Stockfish, d)) if self.stockfish_source.is_none() => {
                (Analyser::MyChess, d)
            }
            Some(c) => c,
            None if self.stockfish_source.is_some() => (Analyser::Stockfish, Depth::Normal),
            None => (Analyser::MyChess, Depth::Normal),
        };
        match self.spawn_analysis(&game, analyser, depth) {
            Ok((job, label)) => self.bg_analyses.push(BgAnalysis {
                path: info.path.clone(),
                game,
                analyser,
                depth,
                label,
                job,
            }),
            Err(e) => self.toast = Some((e, get_time())),
        }
    }

    /// Progress (0..=1) of the background analysis of a saved game.
    pub fn bg_progress(&self, path: &std::path::Path) -> Option<f32> {
        self.bg_analyses
            .iter()
            .find(|b| b.path == path)
            .map(|b| b.job.done.load(Ordering::Relaxed) as f32 / b.job.total.max(1) as f32)
    }

    /// Saves the background analyses that finished (called every frame).
    pub fn update_bg_analyses(&mut self) {
        let mut k = 0;
        while k < self.bg_analyses.len() {
            let res = match self.bg_analyses[k].job.rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    k += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err(tr("L'analyse s'est interrompue.").into()),
            };
            let b = self.bg_analyses.remove(k);
            match res {
                Ok(evals) => {
                    let r = build_review(&b.game, &evals);
                    let a = analysis_record(&b.game, &evals, &r, b.analyser, b.depth, b.label);
                    if storage::write_analysis(&b.path, &a).is_err() {
                        self.toast =
                            Some((tr("Impossible d'enregistrer l'analyse").into(), get_time()));
                    }
                    self.saved_games = None;
                }
                Err(e) => self.toast = Some((e, get_time())),
            }
        }
    }

    /// Shows the saved analysis of the game on the board, if it has one for
    /// exactly these moves. Returns true when it did.
    fn load_saved_review(&mut self) -> bool {
        let Some(a) = self.game_file().and_then(|p| storage::read_analysis(&p)) else {
            return false;
        };
        let moves = self.game.moves().to_vec();
        if a.moves.len() != moves.len() || a.moves.iter().zip(&moves).any(|(u, m)| *u != m.to_uci())
        {
            return false; // the game went on since
        }
        let mut evals = Vec::new();
        for (i, (e, best, pv)) in a.evals.iter().enumerate() {
            let eval = match e.split_once(':') {
                Some(("cp", v)) => v.parse().ok().map(Eval::Cp),
                Some(("mat", v)) => v.parse().ok().map(Eval::Mate),
                _ => None,
            };
            let Some(eval) = eval else {
                return false;
            };
            let pos = self.game.position_at(i);
            let mut line = Vec::new();
            let mut p = *pos;
            for u in pv {
                let Some(m) = p.parse_uci(u) else { break };
                line.push(m);
                p = p.make_move(m);
            }
            evals.push(PosEval {
                eval,
                best: pos.parse_uci(best),
                pv: line,
            });
        }
        let r = build_review(&self.game, &evals);
        self.review = Some(ReviewState {
            analyser: prefs::pick(&a.analyser, &prefs::ANALYSERS).unwrap_or(Analyser::MyChess),
            depth: prefs::pick(&a.depth, &prefs::DEPTHS).unwrap_or(Depth::Normal),
            phase: Phase::Done(Box::new(r)),
            engine_label: a.label,
            names: self.review_names(),
        });
        self.result_dismissed = true;
        self.reset_selection();
        self.set_view(1);
        true
    }

    /// The move shown (index in the game), when the review is ready.
    fn reviewed_move(&self) -> Option<&review::MoveReview> {
        let Some(Phase::Done(r)) = self.review.as_ref().map(|s| &s.phase) else {
            return None;
        };
        let ply = self.view.unwrap_or(self.game.ply_count());
        ply.checked_sub(1).and_then(|i| r.moves.get(i))
    }

    /// Badge on the moved piece and an arrow for the better move.
    pub fn draw_review_marks(&self, l: &Layout, gfx: &Gfx) {
        let Some(mr) = self.reviewed_move() else {
            return;
        };
        let centre = |sq: Square| self.square_origin(l, sq) + vec2(l.sq, l.sq) * 0.5;
        if let (Some(best), true) = (mr.best, mr.best != Some(mr.played)) {
            if mr.class != MoveClass::Book {
                arrow(
                    centre(best.from),
                    centre(best.to),
                    l.sq * 0.16,
                    Color::new(0.47, 0.71, 0.24, 0.78),
                );
            }
        }
        let o = self.square_origin(l, mr.played.to);
        let r = l.sq * 0.19;
        badge(
            vec2(o.x + l.sq - r * 0.75, o.y + r * 0.75),
            r,
            mr.class,
            gfx,
        );
    }

    /// The "Analyse" tab before the review is ready: engine and depth
    /// choice, progress, or an error, inside `area`.
    pub fn draw_review_setup(&mut self, area: Rect, u: f32, gfx: &Gfx) {
        let sf_ok = self.stockfish_source.is_some();
        let plies = self.game.ply_count();
        let Some(st) = self.review.as_mut() else {
            return;
        };
        let inner = area;
        let mut close = false;
        let mut start = false;
        let title = tr("Analyse de la partie");
        let tsize = fit_size(title, &gfx.fonts.title, u * 1.3, inner.w);
        text_in(
            title,
            Rect::new(inner.x, inner.y, inner.w, u * 2.0),
            &gfx.fonts.title,
            tsize,
            BRASS,
            false,
        );
        let bh = u * 2.3;
        match &st.phase {
            Phase::Setup => {
                let mut y = inner.y + u * 3.2;
                text(
                    tr("Moteur d'analyse"),
                    inner.x,
                    y,
                    &gfx.fonts.bold,
                    u * 0.95,
                    IVORY,
                );
                y += u * 0.6;
                let cw = (inner.w - u * 0.6) / 2.0;
                let sf_label = if sf_ok {
                    "Stockfish 19"
                } else {
                    tr("Stockfish (absent)")
                };
                for (k, (label, a)) in [
                    ("MyChess", Analyser::MyChess),
                    (sf_label, Analyser::Stockfish),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::new(inner.x + k as f32 * (cw + u * 0.6), y, cw, u * 2.0);
                    if chip(r, label, &gfx.fonts.regular, u * 0.95, st.analyser == a)
                        && (a == Analyser::MyChess || sf_ok)
                    {
                        st.analyser = a;
                    }
                }
                y += u * 3.0;
                let hint = match st.analyser {
                    Analyser::MyChess => tr("Notre moteur à pleine puissance."),
                    Analyser::Stockfish => tr("Le moteur le plus fort, intégré à l'application."),
                };
                let hs = fit_size(hint, &gfx.fonts.regular, u * 0.85, inner.w);
                text(hint, inner.x, y, &gfx.fonts.regular, hs, MUTED);
                y += u * 1.8;
                text(
                    tr("Profondeur"),
                    inner.x,
                    y,
                    &gfx.fonts.bold,
                    u * 0.95,
                    IVORY,
                );
                y += u * 0.6;
                let cw3 = (inner.w - u * 1.2) / 3.0;
                for (k, d) in Depth::ALL.into_iter().enumerate() {
                    let r = Rect::new(inner.x + k as f32 * (cw3 + u * 0.6), y, cw3, u * 2.0);
                    if chip(r, d.label(), &gfx.fonts.regular, u * 0.95, st.depth == d) {
                        st.depth = d;
                    }
                }
                y += u * 3.0;
                let secs = (plies + 1) as f64 * st.depth.millis() as f64 / 1000.0;
                let est = if secs < 60.0 {
                    tr!("Durée estimée : {s} s", s = secs.ceil())
                } else {
                    tr!(
                        "Durée estimée : {m} min {s} s",
                        m = (secs / 60.0) as u32,
                        s = format!("{:02}", secs as u32 % 60)
                    )
                };
                text(&est, inner.x, y, &gfx.fonts.regular, u * 0.85, MUTED);
                let by = (y + u * 1.2).min(inner.y + inner.h - bh);
                if button(
                    Rect::new(inner.x, by, inner.w, bh),
                    tr("Lancer l'analyse"),
                    &gfx.fonts.bold,
                    u * 1.0,
                    true,
                ) {
                    start = true;
                }
            }
            Phase::Running(job) => {
                let done = job.done.load(Ordering::Relaxed);
                let line = format!(
                    "{} · {}",
                    st.engine_label,
                    tr!(
                        "position {n} sur {total}",
                        n = done.min(job.total),
                        total = job.total
                    )
                );
                let size = fit_size(&line, &gfx.fonts.regular, u * 0.9, inner.w);
                text(
                    &line,
                    inner.x,
                    inner.y + u * 3.4,
                    &gfx.fonts.regular,
                    size,
                    IVORY,
                );
                let bar = Rect::new(inner.x, inner.y + u * 4.4, inner.w, u * 0.7);
                rounded_rect(bar, bar.h / 2.0, Color::new(1.0, 1.0, 1.0, 0.08));
                let f = done as f32 / job.total.max(1) as f32;
                if f > 0.0 {
                    rounded_rect(
                        Rect::new(bar.x, bar.y, (bar.w * f).max(bar.h), bar.h),
                        bar.h / 2.0,
                        BRASS,
                    );
                }
                if button(
                    Rect::new(inner.x, inner.y + u * 6.0, inner.w, bh),
                    tr("Annuler"),
                    &gfx.fonts.regular,
                    u * 0.95,
                    false,
                ) {
                    close = true;
                }
            }
            Phase::Failed(msg) => {
                let lines = wrap(msg, &gfx.fonts.regular, u * 0.9, inner.w);
                let mut y = inner.y + u * 3.4;
                for line in lines.iter().take(4) {
                    text(line, inner.x, y, &gfx.fonts.regular, u * 0.9, IVORY);
                    y += u * 1.3;
                }
                if button(
                    Rect::new(inner.x, y + u * 0.4, inner.w, bh),
                    tr("Fermer"),
                    &gfx.fonts.regular,
                    u * 0.95,
                    false,
                ) {
                    close = true;
                }
            }
            Phase::Done(_) => {}
        }
        if close {
            self.close_review();
        }
        if start {
            self.start_review();
        }
    }

    /// Jumps to the next (or previous) error of either player.
    fn jump_to_error(&mut self, forward: bool) {
        let Some(Phase::Done(r)) = self.review.as_ref().map(|s| &s.phase) else {
            return;
        };
        let cur = self.view.unwrap_or(self.game.ply_count());
        let errs: Vec<usize> = r
            .moves
            .iter()
            .filter(|m| m.class.is_error())
            .map(|m| m.ply + 1)
            .collect();
        let target = if forward {
            errs.into_iter().find(|&p| p > cur)
        } else {
            errs.into_iter().rev().find(|&p| p < cur)
        };
        if let Some(p) = target {
            self.set_view(p);
        }
    }

    /// The finished review in the "Analyse" tab, inside `area`. In portrait
    /// the scores and the curve take the places of the player strips.
    /// Returns a navigation action for the main loop, if any.
    pub fn draw_review_done(
        &mut self,
        l: &Layout,
        area: Rect,
        u: f32,
        gfx: &Gfx,
    ) -> Option<Action> {
        let st = self.review.as_ref()?;
        let Phase::Done(r) = &st.phase else {
            return None;
        };
        let r: &Review = r;
        let cur = self.view.unwrap_or(self.game.ply_count());
        let mr = cur.checked_sub(1).and_then(|i| r.moves.get(i));
        let mut action = None;
        let mut close = false;
        let mut jump = None;
        let inner = area;
        let nav_h = if l.portrait { u * 2.0 } else { u * 2.3 };
        let gap = u * 0.4;
        let buttons_top = inner.y + inner.h - 2.0 * nav_h - gap;
        let mut y = inner.y;

        if l.portrait {
            self.draw_scores(l.top_strip, u, r, &st.names, gfx);
            if let Some(p) = draw_curve(l.bottom_strip, r, cur, u) {
                action = Some(Action::ViewPly(p));
            }
        } else {
            text(
                &st.engine_label,
                inner.x,
                y + u * 0.9,
                &gfx.fonts.regular,
                u * 0.8,
                MUTED,
            );
            y += u * 1.5;
            let scores = Rect::new(inner.x, y, inner.w, u * 4.8);
            self.draw_scores(scores, u, r, &st.names, gfx);
            y += scores.h + u * 0.5;
            let graph = Rect::new(inner.x, y, inner.w, u * 3.4);
            if let Some(ply) = draw_curve(graph, r, cur, u) {
                action = Some(Action::ViewPly(ply));
            }
            y += graph.h + u * 0.5;
            // Counts per class, White | Black, when there is room.
            let rows: Vec<MoveClass> = MoveClass::ALL
                .into_iter()
                .filter(|c| *c != MoveClass::Forced)
                .collect();
            let rh = u * 1.1;
            let room_for_card = u * 6.5;
            if buttons_top - y - rows.len() as f32 * rh > room_for_card {
                let col_w = inner.x + inner.w * 0.68;
                let col_b = inner.x + inner.w * 0.88;
                for (k, c) in rows.iter().enumerate() {
                    let ry = y + k as f32 * rh;
                    let (nw, nb) = (r.white.count(*c), r.black.count(*c));
                    let dim = nw == 0 && nb == 0;
                    badge(vec2(inner.x + rh * 0.45, ry + rh * 0.5), rh * 0.42, *c, gfx);
                    let col = if dim { MUTED } else { IVORY };
                    text(
                        class_name(*c),
                        inner.x + rh * 1.2,
                        ry + rh * 0.72,
                        &gfx.fonts.regular,
                        u * 0.85,
                        col,
                    );
                    for (n, x) in [(nw, col_w), (nb, col_b)] {
                        let s = n.to_string();
                        let tw = text_width(&s, &gfx.fonts.bold, u * 0.9);
                        text(
                            &s,
                            x - tw / 2.0,
                            ry + rh * 0.72,
                            &gfx.fonts.bold,
                            u * 0.9,
                            if n > 0 { class_color(*c) } else { MUTED },
                        );
                    }
                }
                y += rows.len() as f32 * rh + u * 0.5;
            }
        }
        // Move card, then the navigation and error buttons at the bottom.
        let card = Rect::new(inner.x, y, inner.w, buttons_top - u * 0.5 - y);
        if card.h > u * 3.0 {
            draw_move_card(card, u, mr, self.game.ply_count(), gfx);
        }
        let n = 5.0;
        let bw = (inner.w - (n - 1.0) * gap) / n;
        let at_end = self.view.is_none();
        for (k, (icon, label, a, enabled)) in [
            (Icon::First, tr("Début"), Action::ViewStart, cur > 0),
            (Icon::Prev, tr("Coup précédent"), Action::ViewPrev, cur > 0),
            (
                if self.replay.is_some() {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                if self.replay.is_some() {
                    tr("Pause")
                } else {
                    tr("Rejouer les coups")
                },
                Action::ToggleReplay,
                true,
            ),
            (Icon::Next, tr("Coup suivant"), Action::ViewNext, !at_end),
            (Icon::Last, tr("Fin"), Action::ViewEnd, !at_end),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::new(inner.x + k as f32 * (bw + gap), buttons_top, bw, nav_h);
            if nav_button(b, icon, label, enabled) {
                action = Some(a);
            }
        }
        let y2 = buttons_top + nav_h + gap;
        let bw2 = (inner.w - 2.0 * gap) / 3.0;
        if button(
            Rect::new(inner.x, y2, bw2, nav_h),
            tr("Erreur préc."),
            &gfx.fonts.regular,
            u * 0.85,
            false,
        ) {
            jump = Some(false);
        }
        if button(
            Rect::new(inner.x + bw2 + gap, y2, bw2, nav_h),
            tr("Erreur suiv."),
            &gfx.fonts.bold,
            u * 0.85,
            true,
        ) {
            jump = Some(true);
        }
        if button(
            Rect::new(inner.x + 2.0 * (bw2 + gap), y2, bw2, nav_h),
            tr("Nouvelle analyse"),
            &gfx.fonts.regular,
            u * 0.85,
            false,
        ) {
            close = true;
        }
        if close {
            // Back to the engine choice.
            self.close_review();
            self.open_review_with(false);
            return None;
        }
        if let Some(f) = jump {
            self.jump_to_error(f);
            return None;
        }
        action
    }

    /// Both players' scores out of 100, side by side.
    fn draw_scores(&self, area: Rect, u: f32, r: &Review, names: &[String; 2], gfx: &Gfx) {
        let gap = u * 0.6;
        let w = (area.w - gap) / 2.0;
        for (k, side) in [Side::White, Side::Black].into_iter().enumerate() {
            let s = r.summary(side);
            let card = Rect::new(area.x + k as f32 * (w + gap), area.y, w, area.h);
            rounded_rect(card, u * 0.5, CARD_BG);
            rounded_outline(card, u * 0.5, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
            // Little pawn-coloured dot for the side.
            let dot = if side == Side::White {
                Color::new(0.95, 0.92, 0.85, 1.0)
            } else {
                Color::new(0.12, 0.10, 0.09, 1.0)
            };
            let small = (card.h * 0.2).min(u * 0.85);
            let cy = card.y + card.h * 0.2;
            draw_circle(card.x + u * 0.8, cy, small * 0.42, dot);
            draw_circle_lines(card.x + u * 0.8, cy, small * 0.42, 1.0, BRASS_SOFT);
            let name = ellipsize(&names[k], &gfx.fonts.bold, small, card.w - u * 1.8);
            text(
                &name,
                card.x + u * 1.4,
                cy + small * 0.36,
                &gfx.fonts.bold,
                small,
                IVORY,
            );
            let big = (card.h * 0.46).round();
            let score = s.score.to_string();
            let sw = text_width(&score, &gfx.fonts.title, big);
            let unit_s = "/100";
            let uw = text_width(unit_s, &gfx.fonts.regular, small);
            let x0 = card.x + (card.w - sw - uw - u * 0.2) / 2.0;
            let by = card.y + card.h * 0.74;
            let col = match s.score {
                90.. => Color::new(0.47, 0.71, 0.24, 1.0),
                75..=89 => BRASS,
                55..=74 => Color::new(0.94, 0.76, 0.22, 1.0),
                _ => Color::new(0.86, 0.38, 0.30, 1.0),
            };
            text(&score, x0, by, &gfx.fonts.title, big, col);
            text(
                unit_s,
                x0 + sw + u * 0.2,
                by,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            let label = tr("Note de précision");
            text_in(
                label,
                Rect::new(
                    card.x,
                    by + small * 0.2,
                    card.w,
                    card.y + card.h - by - small * 0.2,
                ),
                &gfx.fonts.regular,
                small * 0.9,
                MUTED,
                true,
            );
        }
    }
}

/// Evaluation graph (White up). Returns the clicked ply.
fn draw_curve(area: Rect, r: &Review, cur: usize, u: f32) -> Option<usize> {
    rounded_rect(area, u * 0.4, Color::new(0.10, 0.08, 0.07, 1.0));
    let n = r.curve.len();
    if n < 2 {
        return None;
    }
    let x_at = |i: usize| area.x + area.w * i as f32 / (n - 1) as f32;
    // White's winning chance as the height of the white area.
    let y_at = |e: Eval| {
        let w = e.win_percent() as f32 / 100.0;
        area.y + area.h * (1.0 - w)
    };
    let bottom = area.y + area.h;
    let white = Color::new(0.93, 0.90, 0.84, 0.92);
    for i in 0..n - 1 {
        let (x0, x1) = (x_at(i), x_at(i + 1));
        let (y0, y1) = (y_at(r.curve[i]), y_at(r.curve[i + 1]));
        draw_triangle(vec2(x0, y0), vec2(x1, y1), vec2(x0, bottom), white);
        draw_triangle(vec2(x1, y1), vec2(x1, bottom), vec2(x0, bottom), white);
    }
    let mid = area.y + area.h / 2.0;
    draw_line(
        area.x,
        mid,
        area.x + area.w,
        mid,
        1.0,
        Color::new(0.5, 0.45, 0.4, 0.5),
    );
    // Errors as dots on the curve.
    for m in &r.moves {
        if matches!(
            m.class,
            MoveClass::Mistake | MoveClass::Blunder | MoveClass::Miss | MoveClass::Brilliant
        ) {
            let x = x_at(m.ply + 1);
            let y = y_at(r.curve[m.ply + 1]);
            draw_circle(x, y, (u * 0.28).max(2.5), class_color(m.class));
        }
    }
    let cx = x_at(cur.min(n - 1));
    draw_line(cx, area.y, cx, bottom, 2.0, BRASS);
    let mouse = mouse();
    if is_mouse_button_released(MouseButton::Left) && area.contains(mouse) {
        let f = ((mouse.x - area.x) / area.w).clamp(0.0, 1.0);
        return Some((f * (n - 1) as f32).round() as usize);
    }
    None
}

/// The shown move: class, evaluation, explanation, better move.
fn draw_move_card(area: Rect, u: f32, mr: Option<&review::MoveReview>, plies: usize, gfx: &Gfx) {
    rounded_rect(area, u * 0.5, CARD_BG);
    rounded_outline(area, u * 0.5, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
    let pad = u * 0.7;
    let inner = Rect::new(
        area.x + pad,
        area.y + pad,
        area.w - 2.0 * pad,
        area.h - 2.0 * pad,
    );
    let Some(m) = mr else {
        let msg = tr!(
            "Position de départ. Avancez coup par coup ({plies} demi-coups) ou allez à l'erreur suivante.",
            plies
        );
        for (k, line) in wrap(&msg, &gfx.fonts.regular, u * 0.85, inner.w)
            .iter()
            .enumerate()
        {
            text(
                line,
                inner.x,
                inner.y + u * (0.9 + 1.2 * k as f32),
                &gfx.fonts.regular,
                u * 0.85,
                MUTED,
            );
        }
        return;
    };
    let rad = u * 0.75;
    badge(vec2(inner.x + rad, inner.y + rad), rad, m.class, gfx);
    let number = m.ply / 2 + 1;
    let head = if m.mover == Side::White {
        format!("{number}. {}", i18n::san(&m.san))
    } else {
        format!("{number}… {}", i18n::san(&m.san))
    };
    let hx = inner.x + rad * 2.0 + u * 0.5;
    text(
        &head,
        hx,
        inner.y + rad * 1.35,
        &gfx.fonts.bold,
        u * 1.05,
        IVORY,
    );
    let hw = text_width(&head, &gfx.fonts.bold, u * 1.05);
    text(
        &format!(" · {}", class_name(m.class)),
        hx + hw,
        inner.y + rad * 1.35,
        &gfx.fonts.bold,
        u * 1.0,
        class_color(m.class),
    );
    // Evaluation after the move, White's point of view.
    let white_eval = if m.mover == Side::White {
        m.after
    } else {
        m.after.flip()
    };
    let ev = white_eval.label_with(i18n::decimal_sep());
    let ew = text_width(&ev, &gfx.fonts.bold, u * 0.9);
    let eval_box = Rect::new(
        inner.x + inner.w - ew - u * 0.8,
        inner.y + rad * 0.35,
        ew + u * 0.8,
        rad * 1.3,
    );
    let white_better = white_eval.win_percent() >= 50.0;
    rounded_rect(
        eval_box,
        u * 0.3,
        if white_better {
            Color::new(0.93, 0.90, 0.84, 1.0)
        } else {
            Color::new(0.16, 0.13, 0.11, 1.0)
        },
    );
    text_in(
        &ev,
        eval_box,
        &gfx.fonts.bold,
        u * 0.9,
        if white_better {
            Color::new(0.12, 0.10, 0.09, 1.0)
        } else {
            IVORY
        },
        true,
    );
    let mut y = inner.y + rad * 2.0 + u * 0.9;
    let size = u * 0.88;
    let lh = size * 1.32;
    // `y` is a baseline: the last line only needs room for its descenders.
    let max_lines = ((inner.y + inner.h - y - size * 0.3) / lh + 1.0)
        .floor()
        .max(1.0) as usize;
    let lines = wrap(&comment_text(&m.comment), &gfx.fonts.regular, size, inner.w);
    let n = lines.len().min(max_lines);
    for (k, line) in lines.iter().take(n).enumerate() {
        let line = if k + 1 == n && lines.len() > n {
            format!("{line}…")
        } else {
            line.clone()
        };
        text(&line, inner.x, y, &gfx.fonts.regular, size, IVORY);
        y += lh;
    }
}

fn class_name(c: MoveClass) -> &'static str {
    match c {
        MoveClass::Brilliant => tr("Brillant"),
        MoveClass::Best => tr("Meilleur coup"),
        MoveClass::Excellent => tr("Excellent"),
        MoveClass::Good => tr("Bon coup"),
        MoveClass::Book => tr("Théorie"),
        MoveClass::Forced => tr("Forcé"),
        MoveClass::Inaccuracy => tr("Imprécision"),
        MoveClass::Mistake => tr("Erreur"),
        MoveClass::Miss => tr("Occasion manquée"),
        MoveClass::Blunder => tr("Gaffe"),
    }
}

fn amount(a: Amount) -> &'static str {
    match a {
        Amount::Pawn => tr("un pion"),
        Amount::TwoPawns => tr("deux pions"),
        Amount::Piece => tr("une pièce"),
        Amount::Rook => tr("une Tour (ou l'équivalent)"),
        Amount::Queen => tr("la Dame (ou l'équivalent)"),
    }
}

/// The explanation of a move, in the player's language.
fn comment_text(c: &Comment) -> String {
    let san = |s: &String| i18n::san(s);
    let better = |b: &Option<String>| {
        b.as_ref().map_or(String::new(), |b| {
            tr!(" Il fallait jouer {best}.", best = san(b))
        })
    };
    match c {
        Comment::Brilliant => tr("Un sacrifice brillant, et le meilleur coup !").to_string(),
        Comment::Best => tr("Le meilleur coup.").to_string(),
        Comment::Excellent => {
            tr("Excellent : presque aussi fort que le meilleur coup.").to_string()
        }
        Comment::Good { better: Some(b) } => {
            tr!(
                "Un bon coup. {best} était un peu plus précis.",
                best = san(b)
            )
        }
        Comment::Good { better: None } => tr("Un bon coup.").to_string(),
        Comment::Book => tr("Un coup de la théorie des ouvertures.").to_string(),
        Comment::Forced => tr("Le seul coup légal.").to_string(),
        Comment::AllowsMate {
            moves: 1,
            reply,
            better: b,
        } => {
            tr!(
                "Ce coup permet un mat immédiat : {reply}.",
                reply = san(reply)
            ) + &better(b)
        }
        Comment::AllowsMate {
            moves,
            reply,
            better: b,
        } => {
            tr!(
            "Ce coup permet à l'adversaire de mater en {moves} coups, en commençant par {reply}.",
            moves,
            reply = san(reply)
        ) + &better(b)
        }
        Comment::MissedMate { moves: 1, best } => {
            tr!("Vous aviez un mat en un coup : {best} !", best = san(best))
        }
        Comment::MissedMate { moves, best } => tr!(
            "Vous aviez un mat en {moves} coups qui commençait par {best}.",
            moves,
            best = san(best)
        ),
        Comment::LeavesHanging {
            reply,
            piece,
            square,
            better: b,
        } => {
            let what = match piece {
                PieceKind::Knight => tr!("le Cavalier en {square} n'est plus défendu", square),
                PieceKind::Bishop => tr!("le Fou en {square} n'est plus défendu", square),
                PieceKind::Rook => tr!("la Tour en {square} n'est plus défendue", square),
                _ => tr!("la Dame en {square} n'est plus défendue", square),
            };
            tr!("Après {reply}, {what}.", reply = san(reply), what) + &better(b)
        }
        Comment::LosesMaterial {
            reply: Some(reply),
            amount: a,
            better: b,
        } => {
            tr!(
                "Après {reply}, vous perdez {amount}.",
                reply = san(reply),
                amount = amount(*a)
            ) + &better(b)
        }
        Comment::LosesMaterial {
            reply: None,
            amount: a,
            better: b,
        } => tr!("Ce coup perd {amount}.", amount = amount(*a)) + &better(b),
        Comment::MissedCapture {
            best,
            piece,
            square,
        } => {
            let what = match piece {
                PieceKind::Knight => tr!("Le Cavalier en {square} était à prendre", square),
                PieceKind::Bishop => tr!("Le Fou en {square} était à prendre", square),
                PieceKind::Rook => tr!("La Tour en {square} était à prendre", square),
                _ => tr!("La Dame en {square} était à prendre", square),
            };
            tr!(
                "{best} gagnait du matériel : {what}.",
                best = san(best),
                what
            )
        }
        Comment::MissedGain { best, amount: a } => {
            tr!(
                "{best} gagnait {amount}.",
                best = san(best),
                amount = amount(*a)
            )
        }
        Comment::Worse {
            class,
            best,
            eval_best,
            eval_after,
            reply,
        } => {
            let base = match class {
                MoveClass::Miss => {
                    tr("L'adversaire venait de se tromper, mais ce coup laisse passer l'occasion.")
                }
                MoveClass::Blunder => tr("Ce coup gâche la position."),
                MoveClass::Mistake => tr("Ce coup dégrade nettement la position."),
                _ => tr("Il y avait plus précis."),
            };
            let reply = reply.as_ref().map_or(String::new(), |r| {
                tr!(
                    " L'adversaire peut maintenant répondre {reply}.",
                    reply = san(r)
                )
            });
            match best {
                Some(b) => tr!(
                    "{base} Le meilleur coup était {best} (évaluation {before} au lieu de {after}).",
                    base,
                    best = san(b),
                    before = eval_best.label_with(i18n::decimal_sep()),
                    after = eval_after.label_with(i18n::decimal_sep())
                ) + &reply,
                None => format!("{base}{reply}"),
            }
        }
    }
}
