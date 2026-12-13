//! Every game played is saved as it goes (one PGN file per game, see
//! `storage.rs`), and the saved games can be opened again from the
//! "Parties" tab.

use super::*;
use crate::storage::{self, GameKind, SavedGame};

/// The player's name in the saved games against the computer (kept in
/// French in the files, translated where shown).
pub const PLAYER: &str = n_("Joueur");

impl App {
    /// The name is ours: "Joueur" against the computer, our handle on FICS
    /// or Lichess.
    pub fn is_me(&self, name: &str) -> bool {
        let same = |h: &str| !h.is_empty() && name.eq_ignore_ascii_case(h);
        name == PLAYER
            || same(&self.online.user.text)
            || same(&self.online.session.me)
            || same(&self.online.lichess.me)
    }

    /// The server of the online game on the board.
    pub fn online_kind(&self) -> GameKind {
        if self.online.game.as_ref().is_some_and(|g| g.lichess) {
            GameKind::Lichess
        } else {
            GameKind::Fics
        }
    }

    /// How the game on the board is played, and its online number; `None`
    /// when it isn't ours to save (observed, loaded or opened game).
    fn autosave_kind(&self) -> Option<(GameKind, Option<u32>)> {
        match self.mode {
            Mode::VsComputer => Some((GameKind::Computer, None)),
            Mode::TwoPlayers => Some((GameKind::TwoPlayers, None)),
            Mode::Online => {
                let g = self.online.game.as_ref()?;
                let ours = (g.relation == 1 || g.relation == -1) && !g.archived;
                ours.then_some((self.online_kind(), Some(g.number)))
            }
            Mode::Saved => None,
        }
    }

    /// The file of the game on the board, once it has one (the opened game,
    /// or the one being played and saved as it goes).
    pub fn game_file(&self) -> Option<std::path::PathBuf> {
        if self.mode == Mode::Saved {
            return self.opened.as_ref().map(|o| o.info.path.clone());
        }
        let (kind, number) = self.autosave_kind()?;
        let a = self.autosave.as_ref()?;
        (a.serial == self.game_serial
            && a.online_game == number
            && a.kind == kind
            && a.path.exists())
        .then(|| a.path.clone())
    }

    /// Writes the game on the board to its file when it changed (a move,
    /// the end of the game). Called every frame.
    pub fn autosave_tick(&mut self) {
        let Some((kind, number)) = self.autosave_kind() else {
            return;
        };
        let same = self.autosave.as_ref().is_some_and(|a| {
            a.serial == self.game_serial && a.online_game == number && a.kind == kind
        });
        if !same {
            if self.game.ply_count() == 0 {
                return; // nothing played yet: no file
            }
            let (white, black) = {
                let t = storage::tags(&self.game_pgn());
                let get = |n: &str| {
                    t.iter()
                        .find(|(k, _)| k == n)
                        .map_or(String::new(), |(_, v)| v.clone())
                };
                (get("White"), get("Black"))
            };
            let Some(path) = storage::new_game_path(kind, &white, &black) else {
                return;
            };
            let (date, _) = series::now_stamps();
            let time = utc_time();
            self.autosave = Some(AutoSave {
                path,
                serial: self.game_serial,
                online_game: number,
                kind,
                date,
                time,
                written: String::new(),
            });
        }
        let a = self.autosave.as_ref().unwrap();
        let mut extra = vec![
            ("Date", a.date.clone()),
            ("UTCTime", a.time.clone()),
            ("MyChessMode", kind.tag().to_string()),
        ];
        if kind == GameKind::Lichess {
            extra.push(("Site", "lichess.org".to_string()));
        }
        if kind != GameKind::Computer {
            extra.push(("Round", "-".to_string()));
        }
        let pgn = self.game_pgn_with(&extra);
        if pgn == a.written {
            return;
        }
        let path = a.path.clone();
        if number.is_some() && (self.game.ply_count() == 0 || pgn.contains("[SetUp ")) {
            // Online, the board can lose its moves for a moment (a position
            // from the server before the move list): keep the file as it is.
            return;
        }
        if self.game.ply_count() == 0 {
            // Every move was taken back: no game to keep.
            let _ = std::fs::remove_file(&path);
        } else if storage::write_game(&path, &pgn).is_err() {
            // Tried once per change only.
            self.toast = Some((
                tr("Impossible d'enregistrer la partie dans le dossier de MyChess").into(),
                get_time(),
            ));
        }
        if let Some(a) = self.autosave.as_mut() {
            a.written = pgn;
        }
        self.saved_games = None;
    }

    /// The saved games the "Parties" tab shows (with its filter).
    pub fn shown_saved_games(&mut self) -> Vec<SavedGame> {
        let all = self.saved_games.get_or_insert_with(storage::list_games);
        all.iter()
            .filter(|g| self.games_filter.is_none() || g.kind == self.games_filter)
            .cloned()
            .collect()
    }

    /// Puts a saved game on the board, to replay or analyse it.
    pub fn open_saved(&mut self, index: usize) {
        let Some(info) = self.shown_saved_games().get(index).cloned() else {
            return;
        };
        self.open_saved_info(info);
    }

    /// Keeps the online game shown (a game of a history, or a finished
    /// observed one) in "Parties" and shows it as a saved game: its
    /// analysis is then kept with it. Returns false if it couldn't be saved.
    pub fn keep_online_game(&mut self) -> bool {
        let Some(g) = self.online.game.clone() else {
            return false;
        };
        if self.mode != Mode::Online || self.game.ply_count() == 0 {
            return false;
        }
        let kind = self.online_kind();
        let mut extra = vec![
            ("MyChessMode", kind.tag().to_string()),
            ("Round", "-".to_string()),
        ];
        if kind == GameKind::Lichess {
            extra.push(("Site", "lichess.org".to_string()));
        }
        // The date of the history entry ("2026-12-10"), else today.
        let date = self
            .loaded_history_date
            .clone()
            .filter(|d| d.len() == 10 && d.as_bytes()[4] == b'-')
            .map_or_else(|| series::now_stamps().0, |d| d.replace('-', "."));
        extra.push(("Date", date));
        if g.base_min > 0 || g.inc_secs > 0 {
            extra.push(("TimeControl", format!("{}+{}", g.base_min * 60, g.inc_secs)));
        }
        let pgn = self.game_pgn_with(&extra);
        // Already kept (same players and moves): that file.
        let moves = self.game.moves().to_vec();
        let existing = storage::list_games().into_iter().find(|s| {
            s.kind == Some(kind)
                && s.white == g.white
                && s.black == g.black
                && std::fs::read_to_string(&s.path)
                    .is_ok_and(|t| storage::game_from_pgn(&t).moves() == moves.as_slice())
        });
        let path = match existing {
            Some(s) => s.path,
            None => {
                let Some(path) = storage::new_game_path(kind, &g.white, &g.black) else {
                    return false;
                };
                if storage::write_game(&path, &pgn).is_err() {
                    self.toast = Some((
                        tr("Impossible d'enregistrer la partie dans le dossier de MyChess").into(),
                        get_time(),
                    ));
                    return false;
                }
                path
            }
        };
        self.saved_games = None;
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        let info = storage::summary(&path, &text);
        self.open_saved_info(info);
        true
    }

    /// Puts a saved game on the board.
    pub fn open_saved_info(&mut self, info: SavedGame) {
        let Ok(text) = std::fs::read_to_string(&info.path) else {
            self.toast = Some((tr("Impossible de lire cette partie").into(), get_time()));
            self.saved_games = None;
            return;
        };
        let game = storage::game_from_pgn(&text);
        let tags = storage::tags(&text);
        let termination = tags
            .iter()
            .find(|(k, _)| k == "Termination")
            .map_or(String::new(), |(_, v)| v.clone());
        let result = match info.result.as_str() {
            "1-0" => Some((Some(Side::White), termination)),
            "0-1" => Some((Some(Side::Black), termination)),
            "1/2-1/2" => Some((None, termination)),
            _ => None,
        };
        // Our side at the bottom: "Joueur" against the computer, our handle
        // online.
        let me = |name: &str| self.is_me(name);
        let human = if me(&info.black) && !me(&info.white) {
            Side::Black
        } else {
            Side::White
        };
        if self.mode != Mode::Saved {
            // The game being played goes on in the background.
            self.park_live_game();
        }
        self.new_game();
        self.mode = Mode::Saved;
        self.autoplay = false;
        self.human = human;
        self.flipped = human == Side::Black;
        self.tc = None;
        self.clock = None;
        self.recorded = true; // not part of a series
        self.game = game;
        self.opened = Some(OpenedGame { info, result });
        // Shown from the start, ready to be replayed.
        self.set_view(0);
        self.result_dismissed = true;
        self.tab = Tab::Game;
    }
}

/// "HH:MM:SS" (UTC), for the PGN tag UTCTime.
fn utc_time() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let t = secs % 86_400;
    format!("{:02}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
}

/// How an interrupted game is taken up again.
pub struct ResumePlan {
    mode: Mode,
    rival: Rival,
    /// The side of the player (or of MyChess in an engine match).
    human: Side,
    autoplay: bool,
    use_nnue: bool,
    tc: Option<TimeControl>,
    /// Time left (White, Black) when it was interrupted.
    clock: Option<(f64, f64)>,
}

/// The opponent a name stands for: a character, or Stockfish.
fn rival_from_name(name: &str) -> Option<Rival> {
    if let Some(i) = OPPONENTS.iter().position(|o| o.name == name) {
        return Some(Rival::Bot(i));
    }
    if name == "Stockfish" {
        return Some(Rival::Stockfish(SfStrength::Full));
    }
    let elo = name.strip_prefix("Stockfish ")?.parse().ok()?;
    Some(Rival::Stockfish(SfStrength::Elo(elo)))
}

impl App {
    /// How to take up `g` again, when it can be: a game against the
    /// computer, an engine match or a game between two players, not
    /// finished, whose clocks (if any) were saved with time left. Not the
    /// game being played (on the board or in the background).
    pub fn resume_plan(&self, g: &SavedGame) -> Option<ResumePlan> {
        if g.result != "*" && !g.result.is_empty() {
            return None;
        }
        if self.parked_file().as_ref() == Some(&g.path)
            || (self.local_or_online_live() && self.game_file().as_ref() == Some(&g.path))
        {
            return None;
        }
        let tc = match g.time_control.split_once('+') {
            Some((b, i)) => {
                let (b, i): (u32, u32) = (b.parse().ok()?, i.parse().ok()?);
                Some(TimeControl {
                    base_secs: b,
                    inc_secs: i,
                })
            }
            None if g.time_control.is_empty() || g.time_control == "-" => None,
            None => return None,
        };
        // With clocks, the time left must be known and not run out.
        let clock = match tc {
            Some(_) => {
                let (w, b) = g.clock.split_once('/')?;
                let (w, b): (f64, f64) = (w.parse().ok()?, b.parse().ok()?);
                if w <= 0.0 || b <= 0.0 {
                    return None;
                }
                Some((w, b))
            }
            None => None,
        };
        let (mode, rival, human, autoplay, use_nnue) = match g.kind? {
            GameKind::TwoPlayers => (Mode::TwoPlayers, self.rival, Side::White, false, false),
            GameKind::Computer => {
                let ours = |n: &str| n == PLAYER || n.starts_with("MyChess");
                let human = match (ours(&g.white), ours(&g.black)) {
                    (true, false) => Side::White,
                    (false, true) => Side::Black,
                    _ => return None,
                };
                let (mine, theirs) = if human == Side::White {
                    (&g.white, &g.black)
                } else {
                    (&g.black, &g.white)
                };
                let rival = rival_from_name(theirs)?;
                if matches!(rival, Rival::Stockfish(_)) && self.stockfish_source.is_none() {
                    return None;
                }
                let autoplay = mine != PLAYER;
                let use_nnue = mine.starts_with("MyChess NNUE") && self.nnue.is_some();
                (Mode::VsComputer, rival, human, autoplay, use_nnue)
            }
            _ => return None,
        };
        Some(ResumePlan {
            mode,
            rival,
            human,
            autoplay,
            use_nnue,
            tc,
            clock,
        })
    }

    /// Takes up an interrupted game again, in its own file, where it was
    /// left (clocks included). The game being played is left, as when a
    /// new game starts.
    pub fn resume_saved(&mut self, info: SavedGame) {
        let Some(plan) = self.resume_plan(&info) else {
            self.toast = Some((
                tr("Cette partie ne peut pas être reprise").into(),
                get_time(),
            ));
            return;
        };
        let Ok(text) = std::fs::read_to_string(&info.path) else {
            self.toast = Some((tr("Impossible de lire cette partie").into(), get_time()));
            return;
        };
        let game = storage::game_from_pgn(&text);
        if game.ply_count() != storage::san_count(&text) {
            self.toast = Some((
                tr("Cette partie ne peut pas être reprise").into(),
                get_time(),
            ));
            return;
        }
        let tags = storage::tags(&text);
        let tag = |n: &str| {
            tags.iter()
                .find(|(k, _)| k == n)
                .map_or(String::new(), |(_, v)| v.clone())
        };
        self.drop_parked();
        self.mode = plan.mode;
        self.rival = plan.rival;
        self.human = plan.human;
        self.autoplay = plan.autoplay;
        self.use_nnue = plan.use_nnue;
        self.tc = plan.tc;
        // A single game (the rest of a series is not kept).
        self.series = Series::new(1);
        self.new_game();
        self.game = game;
        if let (Some(c), Some((w, b))) = (self.clock.as_mut(), plan.clock) {
            c.set_left(w, b);
        }
        let (date, time) = series::now_stamps();
        let date = Some(tag("Date")).filter(|d| !d.is_empty()).unwrap_or(date);
        let time = Some(tag("UTCTime"))
            .filter(|t| !t.is_empty())
            .unwrap_or(time);
        // Saved on in the same file.
        self.autosave = Some(AutoSave {
            path: info.path,
            serial: self.game_serial,
            online_game: None,
            kind: if plan.mode == Mode::TwoPlayers {
                GameKind::TwoPlayers
            } else {
                GameKind::Computer
            },
            date,
            time,
            written: String::new(),
        });
        self.saved_games = None;
        self.tab = Tab::Game;
        self.toast = Some((tr("Partie reprise").into(), get_time()));
    }
}
