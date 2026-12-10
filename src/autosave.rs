//! Every game played is saved as it goes (one PGN file per game, see
//! `storage.rs`), and the saved games can be opened again from the
//! "Parties" tab.

use super::*;
use crate::storage::{self, GameKind, SavedGame};

impl App {
    /// The name is ours: "Joueur" against the computer, our handle on FICS
    /// or Lichess.
    pub fn is_me(&self, name: &str) -> bool {
        let same = |h: &str| !h.is_empty() && name.eq_ignore_ascii_case(h);
        name == "Joueur"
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
                "Impossible d'enregistrer la partie dans le dossier de MyChess".into(),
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
                        "Impossible d'enregistrer la partie dans le dossier de MyChess".into(),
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
            self.toast = Some(("Impossible de lire cette partie".into(), get_time()));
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
