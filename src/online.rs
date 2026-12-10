//! Online play on FICS: the state kept by the app, and how the server's
//! boards, offers and results drive the game on the board.

use super::*;
use crate::credentials;
use crate::fics::{self, Login, Notice, Session, Style12};
use crate::ui::TextField;

/// Pages of the "En ligne" tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OnlineView {
    Seeks,
    Create,
    Games,
    History,
    Chat,
    Console,
}

impl OnlineView {
    pub const ALL: [OnlineView; 6] = [
        OnlineView::Seeks,
        OnlineView::Create,
        OnlineView::Games,
        OnlineView::History,
        OnlineView::Chat,
        OnlineView::Console,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OnlineView::Seeks => "Offres",
            OnlineView::Create => "Créer",
            OnlineView::Games => "En cours",
            OnlineView::History => "Historique",
            OnlineView::Chat => "Chat",
            OnlineView::Console => "Console",
        }
    }
}

/// What the history page shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HistoryKind {
    History,
    Journal,
    Finger,
}

/// Speed filter of the seek list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Speed {
    All,
    Lightning,
    Blitz,
    Standard,
}

/// Clicks in the "En ligne" tab and the game tab during an online game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OnlineAction {
    Connect,
    Guest,
    Cancel,
    Disconnect,
    View(OnlineView),
    AcceptSeek(u32),
    Seek,
    Unseek,
    Challenge,
    AcceptOffer(u32),
    DeclineOffer(u32),
    WithdrawOffer(u32),
    Draw,
    Abort,
    Takeback,
    Resign,
    Rematch,
    Observe(u32),
    ObservePlayer,
    Unobserve,
    RefreshGames,
    LoadHistory(HistoryKind),
    /// Loads a game of the history shown (index) for review.
    LoadGame(usize),
    /// Examines a game of the history on the server (index).
    Examine(usize),
    ToggleEngine,
    SendChat,
    SendCommand,
    /// Goes back to the online game on the board.
    ShowGame,
}

/// The game on the board when it comes from the server.
#[derive(Clone, Debug)]
pub struct OnlineGame {
    pub number: u32,
    pub white: String,
    pub black: String,
    pub white_rating: String,
    pub black_rating: String,
    /// See `Style12::relation`.
    pub relation: i32,
    pub rated: bool,
    pub kind: String,
    pub base_min: u32,
    pub inc_secs: u32,
    /// Winner (`None`: draw or no result) and how it ended.
    pub result: Option<(Option<Side>, String)>,
    /// A game loaded from a history (not live).
    pub archived: bool,
}

impl OnlineGame {
    pub fn playing(&self) -> bool {
        (self.relation == 1 || self.relation == -1) && self.result.is_none() && !self.archived
    }

    pub fn observing(&self) -> bool {
        (self.relation == 0 || self.relation == -2) && self.result.is_none() && !self.archived
    }

    pub fn examining(&self) -> bool {
        self.relation == 2 && self.result.is_none() && !self.archived
    }

    pub fn live(&self) -> bool {
        self.playing() || self.observing() || self.examining()
    }
}

pub struct Online {
    pub session: Session,
    pub user: TextField,
    pub password: TextField,
    pub remember: bool,
    pub timeseal: bool,
    pub view: OnlineView,
    pub speed: Speed,
    /// Rated filter: `None` all, `Some(true)` rated only, `Some(false)` unrated.
    pub rated_filter: Option<bool>,
    pub min_rating: u32,
    pub max_rating: u32,
    pub standard_only: bool,
    pub hide_computers: bool,
    /// Our seek / challenge.
    pub seek_base: u32,
    pub seek_inc: u32,
    pub seek_rated: bool,
    pub seek_color: Option<Side>,
    pub seek_min: u32,
    pub seek_max: u32,
    pub challenge: TextField,
    pub who: TextField,
    pub history_kind: HistoryKind,
    pub chat_to: TextField,
    pub chat_input: TextField,
    pub console_input: TextField,
    pub game: Option<OnlineGame>,
    /// MyChess plays our moves.
    pub engine: bool,
    pub engine_job: Option<AiJob>,
    /// A move entered before our turn (from, to).
    pub premove: Option<(Square, Square)>,
    /// A loaded history game is awaited (its move list).
    pub awaiting_moves: bool,
    pub list_scroll: usize,
    /// Scroll from the bottom of the chat / console.
    pub log_scroll: usize,
    /// Latest game details ("<g1>"): they can come before the first board.
    pub infos: Vec<(u32, bool, String, String, String)>,
}

impl Online {
    pub fn new() -> Online {
        let saved = credentials::load();
        let mut user = TextField::new(17);
        let mut password = TextField::masked(64);
        if saved.remember {
            user.text = saved.user.clone();
            if let Some(pw) = credentials::password(&saved.user) {
                password.text = pw;
            }
        }
        Online {
            session: Session::new(),
            user,
            password,
            remember: saved.remember,
            timeseal: saved.timeseal,
            view: OnlineView::Seeks,
            speed: Speed::All,
            rated_filter: None,
            min_rating: 0,
            max_rating: 3000,
            standard_only: true,
            hide_computers: false,
            seek_base: 5,
            seek_inc: 0,
            seek_rated: false,
            seek_color: None,
            seek_min: 0,
            seek_max: 9999,
            challenge: TextField::new(17),
            who: TextField::new(17),
            history_kind: HistoryKind::History,
            chat_to: TextField::new(20),
            chat_input: TextField::new(400),
            console_input: TextField::new(400),
            game: None,
            engine: false,
            engine_job: None,
            premove: None,
            awaiting_moves: false,
            list_scroll: 0,
            log_scroll: 0,
            infos: Vec::new(),
        }
    }

    /// Seeks that pass the filters, best rated first.
    pub fn filtered_seeks(&self) -> Vec<fics::Seek> {
        let mut v: Vec<fics::Seek> = self
            .session
            .seeks
            .values()
            .filter(|s| s.name != self.session.me)
            .filter(|s| !self.standard_only || s.kind != fics::GameType::Variant)
            .filter(|s| !self.hide_computers || !s.is_computer())
            .filter(|s| self.rated_filter.is_none_or(|r| r == s.rated))
            .filter(|s| match self.speed {
                Speed::All => true,
                Speed::Lightning => s.kind == fics::GameType::Lightning,
                Speed::Blitz => s.kind == fics::GameType::Blitz,
                Speed::Standard => {
                    s.kind == fics::GameType::Standard || s.kind == fics::GameType::Untimed
                }
            })
            .filter(|s| {
                // Unrated players (guests) always pass the rating filter.
                s.rating == 0 || (s.rating >= self.min_rating && s.rating <= self.max_rating)
            })
            .cloned()
            .collect();
        v.sort_by(|a, b| b.rating.cmp(&a.rating).then(a.id.cmp(&b.id)));
        v
    }

    /// Offers waiting for an answer (to us), and ours.
    pub fn pending_offers(&self) -> Vec<fics::Offer> {
        self.session.offers.clone()
    }

    pub fn playing(&self) -> bool {
        self.game.as_ref().is_some_and(|g| g.playing())
    }
}

/// The server: freechess.org, or MYCHESS_FICS_HOST="host:port" (a local
/// test server while developing).
fn server() -> (String, u16) {
    std::env::var("MYCHESS_FICS_HOST")
        .ok()
        .and_then(|h| {
            let (host, port) = h.rsplit_once(':')?;
            Some((host.to_string(), port.parse().ok()?))
        })
        .unwrap_or((fics::DEFAULT_HOST.to_string(), fics::DEFAULT_PORT))
}

impl App {
    /// Called every frame: reads the server and drives the online game.
    pub fn update_online(&mut self) {
        let notices = self.online.session.poll();
        for n in notices {
            self.online_notice(n);
        }
        self.update_online_engine();
    }

    fn online_notice(&mut self, n: Notice) {
        let now = get_time();
        match n {
            Notice::LoggedIn(me) => {
                self.toast = Some((format!("Connecté à FICS : {me}"), now));
                if self.online.who.text.is_empty() {
                    self.online.who.text = me;
                }
            }
            Notice::Board(s) => self.online_board(*s),
            Notice::GameInfo {
                game,
                rated,
                kind,
                white_rating,
                black_rating,
            } => {
                if let Some(g) = self.online.game.as_mut().filter(|g| g.number == game) {
                    g.rated = rated;
                    g.kind.clone_from(&kind);
                    g.white_rating.clone_from(&white_rating);
                    g.black_rating.clone_from(&black_rating);
                }
                let infos = &mut self.online.infos;
                infos.retain(|i| i.0 != game);
                infos.push((game, rated, kind, white_rating, black_rating));
                if infos.len() > 20 {
                    infos.remove(0);
                }
            }
            Notice::GameStart(_) => {}
            Notice::GameEnd(e) => {
                let Some(g) = self.online.game.as_mut() else {
                    return;
                };
                if g.number != e.game || g.result.is_some() || g.archived {
                    return;
                }
                let winner = match e.result.as_str() {
                    "1-0" => Some(Side::White),
                    "0-1" => Some(Side::Black),
                    _ => None,
                };
                let why = fics::french_reason(&e.reason, &e.white, &e.black);
                g.result = Some((winner, why));
                self.online.premove = None;
                self.online.engine_job = None;
                // Offers about this game are over with it.
                self.online.session.offers.retain(|o| o.kind == "match");
                if let Some(c) = self.clock.as_mut() {
                    c.stop(now);
                }
                self.result_dismissed = false;
                self.ended_at = Some(now);
            }
            Notice::MoveList(ml) => self.online_move_list(ml),
            Notice::Info(msg) => {
                if msg.starts_with("Illegal move") || msg.starts_with("It is not your move") {
                    // Our move was refused: get the server's board back.
                    self.online.session.command("refresh");
                }
                self.toast = Some((msg, now));
            }
            Notice::Chat(c) => {
                if self.tab != Tab::Online || self.online.view != OnlineView::Chat {
                    let t = match c.kind.as_str() {
                        "tell" => format!("{} vous écrit : {}", c.from, c.text),
                        "say" => format!("{} : {}", c.from, c.text),
                        _ => return,
                    };
                    self.toast = Some((t, now));
                } else {
                    self.online.session.unread_chat = 0;
                }
            }
            Notice::StoppedFollowing(n) => {
                if let Some(g) = self.online.game.as_mut() {
                    if g.number == n && g.result.is_none() && !g.playing() {
                        g.result = Some((None, "partie quittée".to_string()));
                        self.result_dismissed = true;
                        if let Some(c) = self.clock.as_mut() {
                            c.stop(now);
                        }
                    }
                }
            }
            Notice::Closed(why) => {
                self.online.engine_job = None;
                if let Some(g) = self.online.game.as_mut() {
                    if g.result.is_none() && !g.archived {
                        g.result = Some((None, "déconnexion".to_string()));
                        if let Some(c) = self.clock.as_mut() {
                            c.stop(now);
                        }
                    }
                }
                self.toast = Some((why, now));
            }
        }
    }

    /// Our side in the game shown, from the names.
    fn online_side(&self, s: &Style12) -> Side {
        let me = &self.online.session.me;
        if s.relation == 1 {
            if s.white_to_move {
                Side::White
            } else {
                Side::Black
            }
        } else if s.relation == -1 {
            if s.white_to_move {
                Side::Black
            } else {
                Side::White
            }
        } else if s.black.eq_ignore_ascii_case(me) {
            Side::Black
        } else {
            Side::White
        }
    }

    /// A board from the server: start following its game or bring ours to it.
    fn online_board(&mut self, s: Style12) {
        if s.relation == -3 {
            return; // an isolated position ("ref" and the like)
        }
        let now = get_time();
        let current = self.online.game.as_ref();
        // A game we play always wins over an observed one.
        if !s.playing() && current.is_some_and(|g| g.playing() && g.number != s.game) {
            return;
        }
        let new = current.is_none_or(|g| g.number != s.game || g.archived || g.result.is_some())
            || self.mode != Mode::Online;
        if new {
            if self.mode == Mode::VsComputer || self.mode == Mode::TwoPlayers {
                // Leaving a local game: its search stops.
                self.ai = None;
                self.autoplay = false;
            }
            self.mode = Mode::Online;
            self.review = None;
            self.anim = None;
            self.setup = None;
            self.view = None;
            self.replay = None;
            self.resigned = None;
            self.flagged = None;
            self.result_dismissed = false;
            self.ended_at = None;
            self.recorded = true; // not part of a local series
            self.game_serial += 1; // a new file for the automatic save
            self.reset_selection();
            self.online.premove = None;
            self.online.engine_job = None;
            self.game = if s.is_start() {
                Game::new()
            } else {
                chess_engine::Position::from_fen(&s.fen())
                    .map(Game::from_position)
                    .unwrap_or_default()
            };
            self.human = self.online_side(&s);
            self.flipped = if s.playing() {
                self.human == Side::Black
            } else {
                s.flip
            };
            self.online.game = Some(OnlineGame {
                number: s.game,
                white: s.white.clone(),
                black: s.black.clone(),
                white_rating: String::new(),
                black_rating: String::new(),
                relation: s.relation,
                rated: false,
                kind: String::new(),
                base_min: s.base_min,
                inc_secs: s.inc_secs,
                result: None,
                archived: false,
            });
            if let Some((_, rated, kind, wr, br)) =
                self.online.infos.iter().find(|i| i.0 == s.game).cloned()
            {
                if let Some(g) = self.online.game.as_mut() {
                    (g.rated, g.kind, g.white_rating, g.black_rating) = (rated, kind, wr, br);
                }
            }
            self.tc = (s.base_min > 0 || s.inc_secs > 0)
                .then(|| TimeControl::new(s.base_min, s.inc_secs));
            self.tab = Tab::Game;
            self.info_tab = false;
            // Joined during the game: fetch the moves played so far.
            if !s.is_start() && !s.examining() {
                self.online.session.fetch_game_moves(s.game);
            }
        } else {
            self.online_sync(&s);
            if let Some(g) = self.online.game.as_mut() {
                g.relation = s.relation;
                g.white.clone_from(&s.white);
                g.black.clone_from(&s.black);
            }
            if s.examining() {
                self.human = if s.white_to_move {
                    Side::White
                } else {
                    Side::Black
                };
            }
        }
        // Clocks as the server has them.
        let side = if s.white_to_move {
            Side::White
        } else {
            Side::Black
        };
        let running = s.ticking.then_some(side);
        let tc = TimeControl::new(s.base_min, s.inc_secs);
        let clock = self.clock.get_or_insert_with(|| Clock::new(tc));
        clock.tc = tc;
        clock.sync(
            s.white_ms as f64 / 1000.0,
            s.black_ms as f64 / 1000.0,
            if s.playing() || s.relation == 0 {
                running
            } else {
                None
            },
            now,
        );
        if self.tc.is_none() && !(s.base_min == 0 && s.inc_secs == 0) {
            self.tc = Some(tc);
        }
        if s.base_min == 0 && s.inc_secs == 0 {
            self.clock = None;
        }
        // Our turn: play the premove.
        if s.relation == 1 {
            if let Some((from, to)) = self.online.premove.take() {
                let m = self.game.legal_moves().into_iter().find(|m| {
                    m.from == from
                        && m.to == to
                        && m.promotion.is_none_or(|p| p == PieceKind::Queen)
                });
                if let Some(m) = m {
                    self.play(m, true);
                }
            }
        }
    }

    /// Brings the local game to the server's position: one new move, a
    /// takeback, or a jump.
    fn online_sync(&mut self, s: &Style12) {
        if fics::same_board(self.game.position(), s) {
            return;
        }
        let pos = *self.game.position();
        let legal = pos.legal_moves();
        let ours = self.online.game.as_ref().is_some_and(|g| g.playing())
            && pos.side_to_move() == self.human;
        for m in legal {
            if fics::same_board(&pos.make_move(m), s) {
                self.play_local(m, !ours);
                return;
            }
        }
        // A takeback (or "backward" when examining).
        for k in (0..self.game.ply_count()).rev() {
            if fics::same_board(self.game.position_at(k), s) {
                while self.game.ply_count() > k {
                    self.game.undo();
                }
                self.anim = None;
                self.reset_selection();
                return;
            }
        }
        if let Ok(p) = chess_engine::Position::from_fen(&s.fen()) {
            self.game = Game::from_position(p);
            self.anim = None;
            self.reset_selection();
        }
    }

    /// A move list from the server: the moves before we joined a game, or a
    /// game of a history loaded for review.
    fn online_move_list(&mut self, ml: fics::MoveList) {
        let mut game = Game::new();
        for san in &ml.sans {
            let Some(m) = fics::san_to_move(game.position(), san) else {
                break;
            };
            let _ = game.play(m);
        }
        let complete = game.ply_count() == ml.sans.len() && !ml.custom_start;
        let following = self
            .online
            .game
            .as_ref()
            .filter(|g| g.live() && ml.game == g.number.to_string());
        if let Some(g) = following {
            // Keep the moves only if they lead to the position on the board.
            let _ = g;
            if complete && game.position().hash() == self.game.position().hash() {
                self.game = game;
                self.view = None;
            }
            return;
        }
        if !self.online.awaiting_moves {
            return;
        }
        self.online.awaiting_moves = false;
        if !complete {
            self.toast = Some((
                "Cette partie ne peut pas être chargée (variante ou position spéciale)".into(),
                get_time(),
            ));
            return;
        }
        if self.online.playing() {
            return;
        }
        let winner = match ml.result.as_str() {
            "1-0" => Some(Side::White),
            "0-1" => Some(Side::Black),
            _ => None,
        };
        let why = fics::french_reason(&ml.reason, &ml.white, &ml.black);
        self.mode = Mode::Online;
        self.ai = None;
        self.autoplay = false;
        self.review = None;
        self.anim = None;
        self.game = game;
        self.view = None;
        self.clock = None;
        self.tc = None;
        self.result_dismissed = true;
        self.recorded = true;
        self.reset_selection();
        let me = self.online.session.me.clone();
        self.human = if ml.black.eq_ignore_ascii_case(&me) {
            Side::Black
        } else {
            Side::White
        };
        self.flipped = self.human == Side::Black;
        self.online.game = Some(OnlineGame {
            number: 0,
            white: ml.white,
            black: ml.black,
            white_rating: ml.white_rating,
            black_rating: ml.black_rating,
            relation: 0,
            rated: ml.header.starts_with("Rated"),
            kind: String::new(),
            base_min: 0,
            inc_secs: 0,
            result: Some((
                winner,
                if ml.result == "*" {
                    "en cours".into()
                } else {
                    why
                },
            )),
            archived: true,
        });
        // Straight to the review (score out of 100, errors...).
        self.apply(Action::OpenReview);
        if self.review.is_none() {
            self.tab = Tab::Game;
        }
    }

    /// Sends our move to the server (online games).
    pub fn online_send_move(&mut self, m: Move) {
        self.online.session.command(&fics::move_command(m));
    }

    /// MyChess plays our moves when asked to.
    fn update_online_engine(&mut self) {
        let playing = self.mode == Mode::Online && self.online.playing();
        let our_turn = playing
            && self.game.side_to_move() == self.human
            && self.online.game.as_ref().is_some_and(|g| g.relation == 1);
        if !self.online.engine || !our_turn {
            self.online.engine_job = None;
            return;
        }
        match &self.online.engine_job {
            None => {
                let pos = *self.game.position();
                let stop = Arc::new(AtomicBool::new(false));
                let job_stop = stop.clone();
                let (tx, rx) = mpsc::channel();
                let now = get_time();
                let side = pos.side_to_move();
                let white = side == Side::White;
                let threads = self.threads;
                let mut level = chess_engine::strength(chess_engine::MAX_STRENGTH);
                level.time = match &self.clock {
                    Some(c) => std::time::Duration::from_secs_f64(
                        // Keep a margin for the network.
                        (c.budget(side, now) - 0.15).max(0.05),
                    ),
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
                self.online.engine_job = Some(AiJob {
                    rx,
                    started: now,
                    stop: job_stop,
                });
            }
            Some(job) => match job.rx.try_recv() {
                Ok(Some(m)) => {
                    self.online.engine_job = None;
                    self.play(m, true);
                }
                Ok(None) | Err(TryRecvError::Disconnected) => self.online.engine_job = None,
                Err(TryRecvError::Empty) => {}
            },
        }
    }

    /// The online game is live and the board must not be replaced by a
    /// local game.
    pub fn online_busy(&self) -> bool {
        self.mode == Mode::Online && self.online.playing()
    }

    /// Our turn in an online game (or examining).
    pub fn online_my_turn(&self) -> bool {
        let Some(g) = &self.online.game else {
            return false;
        };
        if g.examining() {
            return true;
        }
        g.playing() && !self.online.engine && self.game.side_to_move() == self.human
    }

    /// We play this game and it is the opponent's turn (premoves).
    pub fn online_can_premove(&self) -> bool {
        self.online.game.as_ref().is_some_and(|g| g.playing())
            && !self.online.engine
            && self.game.side_to_move() != self.human
    }

    pub fn apply_online(&mut self, a: OnlineAction) {
        let now = get_time();
        let o = &mut self.online;
        match a {
            OnlineAction::Connect => {
                let user = o.user.text.trim().to_string();
                let password = o.password.text.clone();
                if user.is_empty() {
                    self.toast =
                        Some(("Entrez votre pseudo FICS (ou jouez en invité)".into(), now));
                    return;
                }
                let saved = credentials::Saved {
                    user: user.clone(),
                    remember: o.remember,
                    timeseal: o.timeseal,
                };
                credentials::save(&saved);
                if o.remember && !password.is_empty() {
                    if !credentials::set_password(&user, &password) {
                        self.toast = Some(("Le mot de passe n'a pas pu être mémorisé".into(), now));
                    }
                } else if !o.remember {
                    credentials::forget(&user);
                }
                let login = if password.is_empty() || user.eq_ignore_ascii_case("guest") {
                    Login::Guest
                } else {
                    Login::Account { user, password }
                };
                let login = match login {
                    // A handle without password: unregistered, plays unrated.
                    Login::Guest if !o.user.text.trim().eq_ignore_ascii_case("guest") => {
                        Login::Account {
                            user: o.user.text.trim().to_string(),
                            password: String::new(),
                        }
                    }
                    l => l,
                };
                o.user.focus(false);
                o.password.focus(false);
                let (host, port) = server();
                o.session.connect(&host, port, o.timeseal, login);
            }
            OnlineAction::Guest => {
                credentials::save(&credentials::Saved {
                    user: o.user.text.trim().to_string(),
                    remember: o.remember,
                    timeseal: o.timeseal,
                });
                let (host, port) = server();
                o.session.connect(&host, port, o.timeseal, Login::Guest);
            }
            OnlineAction::Cancel | OnlineAction::Disconnect => {
                o.session.disconnect();
                o.engine_job = None;
            }
            OnlineAction::View(v) => {
                o.view = v;
                o.list_scroll = 0;
                o.log_scroll = 0;
                match v {
                    OnlineView::Games if o.session.games.is_empty() => o.session.refresh_games(),
                    OnlineView::History if o.session.history.is_none() => {
                        let who = if o.who.text.trim().is_empty() {
                            o.session.me.clone()
                        } else {
                            o.who.text.trim().to_string()
                        };
                        o.session.load_history(&who, false);
                    }
                    OnlineView::Chat => o.session.unread_chat = 0,
                    _ => {}
                }
            }
            OnlineAction::AcceptSeek(id) => o.session.command(&format!("play {id}")),
            OnlineAction::Seek => {
                let mut cmd = format!(
                    "seek {} {} {}",
                    o.seek_base,
                    o.seek_inc,
                    if o.seek_rated { "rated" } else { "unrated" }
                );
                match o.seek_color {
                    Some(Side::White) => cmd.push_str(" white"),
                    Some(Side::Black) => cmd.push_str(" black"),
                    None => {}
                }
                if o.seek_min > 0 || o.seek_max < 9999 {
                    cmd.push_str(&format!(" {}-{}", o.seek_min, o.seek_max));
                }
                o.session.command(&cmd);
                o.view = OnlineView::Seeks;
            }
            OnlineAction::Unseek => o.session.command("unseek"),
            OnlineAction::Challenge => {
                let who = o.challenge.text.trim().to_string();
                if who.is_empty() {
                    self.toast = Some(("Entrez le pseudo du joueur à défier".into(), now));
                    return;
                }
                let mut cmd = format!(
                    "match {who} {} {} {}",
                    o.seek_base,
                    o.seek_inc,
                    if o.seek_rated { "rated" } else { "unrated" }
                );
                match o.seek_color {
                    Some(Side::White) => cmd.push_str(" white"),
                    Some(Side::Black) => cmd.push_str(" black"),
                    None => {}
                }
                o.session.command(&cmd);
            }
            OnlineAction::AcceptOffer(id) => o.session.command(&format!("accept {id}")),
            OnlineAction::DeclineOffer(id) => o.session.command(&format!("decline {id}")),
            OnlineAction::WithdrawOffer(id) => o.session.command(&format!("withdraw {id}")),
            OnlineAction::Draw => o.session.command("draw"),
            OnlineAction::Abort => o.session.command("abort"),
            OnlineAction::Takeback => {
                // On our turn the last move is the opponent's: take back two.
                let n = if self.game.side_to_move() == self.human {
                    2
                } else {
                    1
                };
                o.session.command(&format!("takeback {n}"));
            }
            OnlineAction::Resign => o.session.command("resign"),
            OnlineAction::Rematch => o.session.command("rematch"),
            OnlineAction::Observe(n) => o.session.command(&format!("observe {n}")),
            OnlineAction::ObservePlayer => {
                let who = o.who.text.trim().to_string();
                if !who.is_empty() {
                    o.session.command(&format!("observe {who}"));
                }
            }
            OnlineAction::Unobserve => {
                if let Some(g) = &o.game {
                    let cmd = if g.examining() {
                        "unexamine".to_string()
                    } else {
                        format!("unobserve {}", g.number)
                    };
                    o.session.command(&cmd);
                }
            }
            OnlineAction::RefreshGames => o.session.refresh_games(),
            OnlineAction::LoadHistory(kind) => {
                o.history_kind = kind;
                o.list_scroll = 0;
                let who = if o.who.text.trim().is_empty() {
                    o.session.me.clone()
                } else {
                    o.who.text.trim().to_string()
                };
                match kind {
                    HistoryKind::History => o.session.load_history(&who, false),
                    HistoryKind::Journal => o.session.load_history(&who, true),
                    HistoryKind::Finger => o.session.load_finger(&who),
                }
            }
            OnlineAction::LoadGame(i) | OnlineAction::Examine(i) => {
                let Some((who, _, entries)) = &o.session.history else {
                    return;
                };
                let Some(e) = entries.get(i) else {
                    return;
                };
                let (who, slot) = (who.clone(), e.slot.clone());
                if self.online_busy() {
                    self.toast = Some(("Terminez d'abord votre partie en cours".into(), now));
                    return;
                }
                let o = &mut self.online;
                if matches!(a, OnlineAction::Examine(_)) {
                    o.session.command(&format!("examine {who} {slot}"));
                } else {
                    o.awaiting_moves = true;
                    o.session.fetch_moves(&who, &slot);
                }
            }
            OnlineAction::ToggleEngine => {
                o.engine = !o.engine;
                o.premove = None;
                if o.engine {
                    self.toast = Some((
                        "MyChess joue pour vous. Sur FICS, un programme doit utiliser un compte « ordinateur » (C) enregistré auprès des administrateurs.".into(),
                        now,
                    ));
                }
            }
            OnlineAction::SendChat => {
                let text = o.chat_input.text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                let to = o.chat_to.text.trim().to_string();
                o.session.tell(&to, &text);
                o.chat_input.text.clear();
                o.log_scroll = 0;
            }
            OnlineAction::SendCommand => {
                let cmd = o.console_input.text.trim().to_string();
                if cmd.is_empty() {
                    return;
                }
                if cmd == "quit" || cmd == "exit" {
                    o.session.disconnect();
                } else {
                    o.session.command(&cmd);
                }
                o.console_input.text.clear();
                o.log_scroll = 0;
            }
            OnlineAction::ShowGame => self.tab = Tab::Game,
        }
    }

    /// Names, ratings and color of a side in the online game.
    pub fn online_player(&self, side: Side) -> (String, String) {
        let Some(g) = &self.online.game else {
            return (side_name(side).to_string(), String::new());
        };
        let (name, rating) = match side {
            Side::White => (&g.white, &g.white_rating),
            Side::Black => (&g.black, &g.black_rating),
        };
        let mut sub = side_name(side).to_string();
        if !rating.is_empty() && !matches!(rating.as_str(), "0" | "UNR" | "++++" | "----") {
            sub = format!("{rating} · {sub}");
        }
        if g.playing() && side == self.human && self.online.engine {
            if let Some(st) = *self.own_stats.lock().unwrap() {
                sub = format!(
                    "{sub} · MyChess · {} · prof. {}",
                    format_nps(st.nps),
                    st.depth
                );
            } else {
                sub.push_str(" · MyChess joue");
            }
        }
        let shown = if name.eq_ignore_ascii_case(&self.online.session.me) && g.playing() {
            format!("{name} (vous)")
        } else {
            name.clone()
        };
        (shown, sub)
    }

    /// "FICS · classée blitz 5+0 · partie 123".
    pub fn online_title(&self) -> String {
        let Some(g) = &self.online.game else {
            return "FICS".to_string();
        };
        let mut parts = vec!["FICS".to_string()];
        if !g.kind.is_empty() {
            parts.push(format!(
                "{} {}",
                if g.rated { "classée" } else { "amicale" },
                fics::GameType::from_name(&g.kind).label()
            ));
        }
        if g.base_min > 0 || g.inc_secs > 0 {
            parts.push(format!("{}+{}", g.base_min, g.inc_secs));
        }
        if g.number > 0 {
            parts.push(format!("partie {}", g.number));
        }
        parts.join(" · ")
    }
}
