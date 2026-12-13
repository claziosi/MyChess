//! Online play on FICS or Lichess: the state kept by the app, and how the
//! server's boards, offers and results drive the game on the board. Both
//! servers fill the same lobby (`fics::Lobby`) and send the same notices.

use super::*;
use crate::credentials;
use crate::fics::{self, Lobby, Login, Notice, Session, Style12};
use crate::lichess;
use crate::ui::TextField;

/// The server of the "En ligne" tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Server {
    Fics,
    Lichess,
}

impl Server {
    pub fn name(self) -> &'static str {
        match self {
            Server::Fics => "FICS",
            Server::Lichess => "Lichess",
        }
    }
}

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
            OnlineView::Seeks => tr("Offres"),
            OnlineView::Create => tr("Créer"),
            OnlineView::Games => tr("En cours"),
            OnlineView::History => tr("Historique"),
            OnlineView::Chat => tr("Chat"),
            OnlineView::Console => tr("Console"),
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
    /// Chooses the server (while not connected).
    SetServer(Server),
    /// Logs in with a remembered account (index in the server's list).
    Profile(usize),
    /// Forgets a remembered account and its secret.
    ForgetProfile(usize),
    /// Shows (or hides) the login form to add an account.
    AddAccount,
    Connect,
    /// Lichess: login in the browser (OAuth).
    LichessOAuth,
    /// Lichess: opens the page that creates a personal token.
    LichessTokenPage,
    /// Lichess: a game against its AI.
    ChallengeAi,
    /// Lichess: turns the account into a BOT account (asks twice).
    UpgradeBot,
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
    /// Loads a game of the history shown (index), keeps it in "Parties" and
    /// analyses it.
    AnalyseGame(usize),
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
    /// The game comes from Lichess (else FICS).
    pub lichess: bool,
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
    pub server: Server,
    pub session: Session,
    pub lichess: lichess::Session,
    /// Lichess personal access token.
    pub token: TextField,
    pub lichess_remember: bool,
    /// Level of the Lichess AI (1 to 8).
    pub ai_level: u32,
    /// Accounts remembered for a one-click login.
    pub lichess_profiles: Vec<String>,
    pub fics_profiles: Vec<String>,
    /// The login form is shown although accounts are remembered.
    pub adding_account: bool,
    /// "Compte BOT" was clicked once: when (a second click confirms).
    pub bot_confirm: Option<f64>,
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
        let mut token = TextField::masked(120);
        if saved.lichess_remember {
            // A token remembered before profiles existed: it becomes a
            // profile at the next login.
            if let Some(t) = credentials::legacy_lichess_token() {
                token.text = t;
            }
        }
        Online {
            server: if saved.server == "fics" {
                Server::Fics
            } else {
                Server::Lichess
            },
            session: Session::new(),
            lichess: lichess::Session::new(),
            token,
            lichess_remember: saved.lichess_remember,
            ai_level: 3,
            lichess_profiles: credentials::profiles("lichess"),
            fics_profiles: credentials::profiles("fics"),
            adding_account: false,
            bot_confirm: None,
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

    /// What the tab shows of the server chosen.
    pub fn lobby(&self) -> &Lobby {
        match self.server {
            Server::Fics => &self.session,
            Server::Lichess => &self.lichess,
        }
    }

    pub fn lobby_mut(&mut self) -> &mut Lobby {
        match self.server {
            Server::Fics => &mut self.session,
            Server::Lichess => &mut self.lichess,
        }
    }

    pub fn is_online(&self) -> bool {
        self.lobby().state == fics::ConnState::Online
    }

    pub fn is_lichess(&self) -> bool {
        self.server == Server::Lichess
    }

    /// What is remembered of the login (without secrets).
    fn saved(&self) -> credentials::Saved {
        credentials::Saved {
            user: self.user.text.trim().to_string(),
            remember: self.remember,
            timeseal: self.timeseal,
            server: match self.server {
                Server::Fics => "fics".into(),
                Server::Lichess => "lichess".into(),
            },
            lichess_remember: self.lichess_remember,
        }
    }

    /// Seeks that pass the filters, best rated first.
    pub fn filtered_seeks(&self) -> Vec<fics::Seek> {
        let mut v: Vec<fics::Seek> = self
            .lobby()
            .seeks
            .values()
            .filter(|s| s.name != self.lobby().me)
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
        self.lobby().offers.clone()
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
        let mut notices = self.online.session.poll();
        notices.extend(self.online.lichess.poll());
        // Logged in through the browser: the profile is saved at login.
        self.online.lichess.new_token = None;
        for n in notices {
            self.online_notice(n);
        }
        self.update_online_engine();
    }

    fn online_notice(&mut self, n: Notice) {
        let now = get_time();
        match n {
            Notice::LoggedIn(me) => {
                self.online.adding_account = false;
                let server = self.online.server.name();
                let mut msg = format!("Connecté à {server} : {me}");
                if self.online.is_lichess() {
                    if self.online.lichess.bot {
                        // A BOT account: MyChess plays its games.
                        self.online.engine = true;
                        msg.push_str(tr(" (compte BOT : MyChess joue)"));
                    } else {
                        // Never an engine on a human account on Lichess.
                        self.online.engine = false;
                    }
                }
                if self.online.is_lichess() && self.online.lichess_remember {
                    // Remember this account for a one-click login.
                    if let Some(t) = self.online.lichess.token() {
                        if credentials::set_lichess_token(&me, &t) {
                            credentials::add_profile("lichess", &me);
                            credentials::forget_legacy_lichess_token();
                            self.online.lichess_profiles = credentials::profiles("lichess");
                        } else {
                            msg.push_str(tr(" · le jeton n'a pas pu être mémorisé"));
                        }
                    }
                }
                self.toast = Some((msg, now));
                if self.online.is_lichess() {
                    // Fill the page shown (games, history) now that we know who we are.
                    let v = self.online.view;
                    self.apply_online(OnlineAction::View(v));
                }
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
                self.online.lobby_mut().offers.retain(|o| o.kind == "match");
                if let Some(c) = self.clock.as_mut() {
                    c.stop(now);
                }
                self.result_dismissed = false;
                self.ended_at = Some(now);
            }
            Notice::MoveList(ml) => self.online_move_list(ml),
            Notice::Info(msg) => {
                if !self.online.is_lichess()
                    && (msg.starts_with("Illegal move") || msg.starts_with("It is not your move"))
                {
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
                    self.online.lobby_mut().unread_chat = 0;
                }
            }
            Notice::StoppedFollowing(n) => {
                if let Some(g) = self.online.game.as_mut() {
                    if g.number == n && g.result.is_none() && !g.playing() {
                        g.result = Some((None, tr("partie quittée").to_string()));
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
                        g.result = Some((None, tr("déconnexion").to_string()));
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
        let me = &self.online.lobby().me;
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
        let lichess = self.online.is_lichess();
        let new = current.is_none_or(|g| {
            g.number != s.game || g.archived || g.result.is_some() || g.lichess != lichess
        }) || self.mode != Mode::Online;
        if new {
            if self.mode == Mode::VsComputer || self.mode == Mode::TwoPlayers {
                // The local game goes on in the background.
                self.park_live_game();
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
                lichess: self.online.is_lichess(),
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
                self.online_fetch_game_moves(s.game);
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
                tr("Cette partie ne peut pas être chargée (variante ou position spéciale)").into(),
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
        if self.mode == Mode::VsComputer || self.mode == Mode::TwoPlayers {
            // The local game goes on in the background.
            self.park_live_game();
        }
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
        let me = self.online.lobby().me.clone();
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
                    tr("en cours").into()
                } else {
                    why
                },
            )),
            archived: true,
            lichess: self.online.is_lichess(),
        });
        // Straight to the review (score out of 100, errors...).
        self.apply(Action::OpenReview);
        if self.review.is_none() {
            self.tab = Tab::Game;
        }
    }

    /// Sends our move to the server (online games).
    pub fn online_send_move(&mut self, m: Move) {
        match self.online.server {
            Server::Fics => self.online.session.command(&fics::move_command(m)),
            Server::Lichess => self.online.lichess.send_move(m),
        }
    }

    fn online_fetch_game_moves(&mut self, game: u32) {
        match self.online.server {
            Server::Fics => self.online.session.fetch_game_moves(game),
            Server::Lichess => self.online.lichess.fetch_game_moves(game),
        }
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
        if self.online.is_lichess() && self.apply_lichess(a) {
            return;
        }
        let now = get_time();
        let o = &mut self.online;
        match a {
            OnlineAction::Profile(i) => {
                let Some(name) = o.fics_profiles.get(i).cloned() else {
                    return;
                };
                let Some(password) = credentials::password(&name) else {
                    self.toast = Some((tr!("Mot de passe de {name} introuvable", name), now));
                    return;
                };
                o.user.text = name.clone();
                o.password.text = password.clone();
                credentials::add_profile("fics", &name);
                o.fics_profiles = credentials::profiles("fics");
                credentials::save(&o.saved());
                let (host, port) = server();
                o.session.connect(
                    &host,
                    port,
                    o.timeseal,
                    Login::Account {
                        user: name,
                        password,
                    },
                );
            }
            OnlineAction::ForgetProfile(i) => {
                if let Some(name) = o.fics_profiles.get(i).cloned() {
                    credentials::remove_profile("fics", &name);
                    o.fics_profiles = credentials::profiles("fics");
                    if o.user.text.eq_ignore_ascii_case(&name) {
                        o.password.text.clear();
                    }
                    self.toast = Some((tr!("{name} oublié", name), now));
                }
            }
            OnlineAction::AddAccount => o.adding_account = !o.adding_account,
            OnlineAction::SetServer(sv) => {
                if o.server != sv {
                    o.session.disconnect();
                    o.lichess.disconnect();
                    o.server = sv;
                    o.view = OnlineView::Seeks;
                    o.list_scroll = 0;
                    o.log_scroll = 0;
                    credentials::save(&o.saved());
                }
            }
            // Lichess only (handled above).
            OnlineAction::LichessOAuth
            | OnlineAction::LichessTokenPage
            | OnlineAction::ChallengeAi
            | OnlineAction::UpgradeBot => {}
            OnlineAction::Connect => {
                let user = o.user.text.trim().to_string();
                let password = o.password.text.clone();
                if user.is_empty() {
                    self.toast = Some((
                        tr("Entrez votre pseudo FICS (ou jouez en invité)").into(),
                        now,
                    ));
                    return;
                }
                credentials::save(&o.saved());
                if o.remember && !password.is_empty() {
                    if credentials::set_password(&user, &password) {
                        credentials::add_profile("fics", &user);
                        o.fics_profiles = credentials::profiles("fics");
                    } else {
                        self.toast =
                            Some((tr("Le mot de passe n'a pas pu être mémorisé").into(), now));
                    }
                } else if !o.remember {
                    credentials::remove_profile("fics", &user);
                    o.fics_profiles = credentials::profiles("fics");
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
                credentials::save(&o.saved());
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
                            o.lobby().me.clone()
                        } else {
                            o.who.text.trim().to_string()
                        };
                        o.session.load_history(&who, false);
                    }
                    OnlineView::Chat => o.lobby_mut().unread_chat = 0,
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
                    self.toast = Some((tr("Entrez le pseudo du joueur à défier").into(), now));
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
                    o.lobby().me.clone()
                } else {
                    o.who.text.trim().to_string()
                };
                match kind {
                    HistoryKind::History => o.session.load_history(&who, false),
                    HistoryKind::Journal => o.session.load_history(&who, true),
                    HistoryKind::Finger => o.session.load_finger(&who),
                }
            }
            OnlineAction::LoadGame(i) | OnlineAction::Examine(i) | OnlineAction::AnalyseGame(i) => {
                let Some((who, _, entries)) = &o.session.history else {
                    return;
                };
                let Some(e) = entries.get(i) else {
                    return;
                };
                let (who, slot) = (who.clone(), e.slot.clone());
                self.analyse_when_loaded = matches!(a, OnlineAction::AnalyseGame(_));
                self.loaded_history_date = Some(e.date.clone());
                if self.online_busy() {
                    self.toast = Some((tr("Terminez d'abord votre partie en cours").into(), now));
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
                        tr("MyChess joue pour vous. Sur FICS, un programme doit utiliser un compte « ordinateur » (C) enregistré auprès des administrateurs.").into(),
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

    /// The actions of the "En ligne" tab on Lichess. Returns false for those
    /// that do not depend on the server.
    fn apply_lichess(&mut self, a: OnlineAction) -> bool {
        let now = get_time();
        let o = &mut self.online;
        let color = |c: Option<Side>| c.map(|c| c == Side::White);
        match a {
            OnlineAction::SetServer(_) | OnlineAction::ShowGame | OnlineAction::AddAccount => {
                return false
            }
            OnlineAction::Connect => {
                let token = o.token.text.trim().to_string();
                if token.is_empty() {
                    self.toast = Some((
                        tr("Collez un jeton Lichess, ou « Connexion par le navigateur »").into(),
                        now,
                    ));
                    return true;
                }
                // Remembered at login, under the account's name.
                credentials::save(&o.saved());
                o.token.focus(false);
                if o.lichess_remember {
                    // Kept in the secure store: no need to show it again.
                    o.token.text.clear();
                }
                o.lichess.connect(Some(token));
            }
            OnlineAction::Guest => {
                credentials::save(&o.saved());
                o.lichess.connect(None);
            }
            OnlineAction::Profile(i) => {
                let Some(name) = o.lichess_profiles.get(i).cloned() else {
                    return true;
                };
                let Some(token) = credentials::lichess_token(&name) else {
                    self.toast = Some((tr!("Jeton de {name} introuvable", name), now));
                    return true;
                };
                o.lichess_remember = true;
                o.token.text.clear();
                credentials::save(&o.saved());
                o.lichess.connect(Some(token));
            }
            OnlineAction::ForgetProfile(i) => {
                if let Some(name) = o.lichess_profiles.get(i).cloned() {
                    credentials::remove_profile("lichess", &name);
                    o.lichess_profiles = credentials::profiles("lichess");
                    o.token.text.clear();
                    self.toast = Some((tr!("{name} oublié (jeton effacé)", name), now));
                }
            }
            OnlineAction::LichessOAuth => {
                credentials::save(&o.saved());
                match o.lichess.start_oauth() {
                    Ok(url) => {
                        if !lichess::open_url(&url) {
                            miniquad::window::clipboard_set(&url);
                            self.toast = Some((
                                tr("Ouvrez le lien copié dans le presse-papiers avec votre navigateur")
                                    .into(),
                                now,
                            ));
                        }
                    }
                    Err(e) => self.toast = Some((e, now)),
                }
            }
            OnlineAction::LichessTokenPage => {
                let url = lichess::token_page();
                if !lichess::open_url(&url) {
                    miniquad::window::clipboard_set(&url);
                    self.toast = Some((tr("Lien copié dans le presse-papiers").into(), now));
                }
            }
            OnlineAction::Cancel => {
                o.lichess.cancel_oauth();
                o.lichess.disconnect();
            }
            OnlineAction::Disconnect => {
                o.lichess.disconnect();
                o.engine_job = None;
            }
            OnlineAction::View(v) => {
                o.view = v;
                o.list_scroll = 0;
                o.log_scroll = 0;
                match v {
                    OnlineView::Games if o.lichess.games.is_empty() => o.lichess.refresh_games(),
                    OnlineView::History if o.lichess.history.is_none() => {
                        if o.history_kind == HistoryKind::Journal {
                            o.history_kind = HistoryKind::History;
                        }
                        let who = if o.who.text.trim().is_empty() {
                            o.lichess.me.clone()
                        } else {
                            o.who.text.trim().to_string()
                        };
                        if !who.is_empty() {
                            o.lichess.load_history(&who);
                        }
                    }
                    OnlineView::Chat => o.lichess.unread_chat = 0,
                    _ => {}
                }
            }
            OnlineAction::AcceptSeek(id) | OnlineAction::AcceptOffer(id) => {
                o.lichess.accept_offer(id)
            }
            OnlineAction::DeclineOffer(id) => o.lichess.decline_offer(id),
            OnlineAction::WithdrawOffer(id) => o.lichess.withdraw_offer(id),
            OnlineAction::Seek => {
                let (b, i, r, c) = (o.seek_base, o.seek_inc, o.seek_rated, color(o.seek_color));
                let range = (o.seek_min, o.seek_max);
                o.lichess.seek(b, i, r, c, range);
                o.view = OnlineView::Seeks;
            }
            OnlineAction::Unseek => o.lichess.unseek(),
            OnlineAction::Challenge => {
                let who = o.challenge.text.trim().to_string();
                if who.is_empty() {
                    self.toast = Some((tr("Entrez le pseudo du joueur à défier").into(), now));
                    return true;
                }
                let (b, i, r, c) = (o.seek_base, o.seek_inc, o.seek_rated, color(o.seek_color));
                o.lichess.challenge(&who, b, i, r, c);
            }
            OnlineAction::ChallengeAi => {
                let (l, b, i, c) = (o.ai_level, o.seek_base, o.seek_inc, color(o.seek_color));
                o.lichess.challenge_ai(l, b, i, c);
            }
            OnlineAction::UpgradeBot => {
                if o.bot_confirm.is_some_and(|t| now - t < 6.0) {
                    o.bot_confirm = None;
                    o.lichess.upgrade_bot();
                } else {
                    o.bot_confirm = Some(now);
                    self.toast = Some((
                        tr("Irréversible : le compte devient un BOT (pour un compte qui n'a jamais joué). Cliquez à nouveau pour confirmer.").into(),
                        now,
                    ));
                }
            }
            OnlineAction::Draw => o.lichess.draw(),
            OnlineAction::Abort => o.lichess.abort(),
            OnlineAction::Takeback => o.lichess.takeback(),
            OnlineAction::Resign => o.lichess.resign(),
            OnlineAction::Rematch => o.lichess.rematch(),
            OnlineAction::Observe(n) => o.lichess.observe(n),
            OnlineAction::ObservePlayer => {
                let who = o.who.text.trim().to_string();
                if !who.is_empty() {
                    o.lichess.observe_player(&who);
                }
            }
            OnlineAction::Unobserve => o.lichess.unobserve(),
            OnlineAction::RefreshGames => o.lichess.refresh_games(),
            OnlineAction::LoadHistory(kind) => {
                // No journal on Lichess.
                let kind = if kind == HistoryKind::Journal {
                    HistoryKind::History
                } else {
                    kind
                };
                o.history_kind = kind;
                o.list_scroll = 0;
                o.log_scroll = 0;
                let who = if o.who.text.trim().is_empty() {
                    o.lichess.me.clone()
                } else {
                    o.who.text.trim().to_string()
                };
                match kind {
                    HistoryKind::Finger => o.lichess.load_finger(&who),
                    _ => o.lichess.load_history(&who),
                }
            }
            OnlineAction::LoadGame(i) | OnlineAction::Examine(i) | OnlineAction::AnalyseGame(i) => {
                self.analyse_when_loaded = matches!(a, OnlineAction::AnalyseGame(_));
                self.loaded_history_date = o
                    .lobby()
                    .history
                    .as_ref()
                    .and_then(|(_, _, h)| h.get(i))
                    .map(|e| e.date.clone());
                if self.online_busy() {
                    self.toast = Some((tr("Terminez d'abord votre partie en cours").into(), now));
                    return true;
                }
                let o = &mut self.online;
                o.awaiting_moves = true;
                o.lichess.load_game(i);
            }
            OnlineAction::ToggleEngine => {
                if o.engine {
                    o.engine = false;
                } else if o.lichess.bot {
                    o.engine = true;
                    o.premove = None;
                } else {
                    self.toast = Some((
                        tr("Interdit sur Lichess : un programme ne joue que sur un compte BOT (Bot API). Créez un compte dédié et passez-le en BOT dans « Créer ».").into(),
                        now,
                    ));
                }
            }
            OnlineAction::SendChat => {
                let text = o.chat_input.text.trim().to_string();
                if text.is_empty() {
                    return true;
                }
                let to = o.chat_to.text.trim().to_string();
                o.lichess.tell(&to, &text);
                o.chat_input.text.clear();
                o.log_scroll = 0;
            }
            OnlineAction::SendCommand => {
                let cmd = o.console_input.text.trim().to_string();
                if cmd.is_empty() {
                    return true;
                }
                o.lichess.console(&cmd);
                o.console_input.text.clear();
                o.log_scroll = 0;
            }
        }
        true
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
                    "{sub} · MyChess · {} · {}",
                    format_nps(st.nps),
                    tr!("prof. {depth}", depth = st.depth)
                );
            } else {
                sub.push_str(tr(" · MyChess joue"));
            }
        }
        let shown = if name.eq_ignore_ascii_case(&self.online.lobby().me) && g.playing() {
            tr!("{name} (vous)", name)
        } else {
            name.clone()
        };
        (shown, sub)
    }

    /// "FICS · classée blitz 5+0 · partie 123".
    pub fn online_title(&self) -> String {
        let Some(g) = &self.online.game else {
            return self.online.server.name().to_string();
        };
        let mut parts = vec![if g.lichess { "Lichess" } else { "FICS" }.to_string()];
        if !g.kind.is_empty() {
            parts.push(format!(
                "{} {}",
                if g.rated {
                    tr("classée")
                } else {
                    tr("amicale")
                },
                if g.lichess {
                    // Lichess sends the speed (translated in `lichess.rs`).
                    i18n::tr_dyn(&g.kind)
                } else {
                    fics::GameType::from_name(&g.kind).label()
                }
            ));
        }
        if g.base_min > 0 || g.inc_secs > 0 {
            parts.push(format!("{}+{}", g.base_min, g.inc_secs));
        }
        if g.number > 0 && !g.lichess {
            parts.push(tr!("partie {n}", n = g.number));
        }
        parts.join(" · ")
    }
}
