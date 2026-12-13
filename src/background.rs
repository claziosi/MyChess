//! A local game keeps going while another one is on the board.
//!
//! Opening a saved game, observing or playing online, or loading a game
//! from an online history used to replace the game being played against
//! the computer (or between two players): its search stopped, its clocks
//! froze, and its file stayed "in progress" for good. Now that game is
//! parked: its state is kept aside, and every frame it is swapped back in
//! for a moment to run its clocks, the computer's moves and its automatic
//! save (and, in an engine match, the next games of the series). The
//! player comes back to it in one click.

use super::*;

/// The state of the game on the board that a parked game keeps.
pub struct Parked {
    game: Game,
    mode: Mode,
    human: Side,
    tc: Option<TimeControl>,
    clock: Option<Clock>,
    series: Series,
    view: Option<usize>,
    resigned: Option<Side>,
    flagged: Option<Side>,
    recorded: bool,
    flipped: bool,
    selected: Option<Square>,
    targets: Vec<Move>,
    dragging: Option<Square>,
    promotion: Option<(Square, Square)>,
    promotion_armed: bool,
    result_dismissed: bool,
    ai: Option<AiJob>,
    anim: Option<Anim>,
    autoplay: bool,
    ended_at: Option<f64>,
    review: Option<review_ui::ReviewState>,
    replay: Option<f64>,
    move_scroll: Option<usize>,
    game_serial: u64,
    autosave: Option<AutoSave>,
    opened: Option<OpenedGame>,
}

/// Swaps the board's state between the app and a parked game.
fn swap_board(app: &mut App, p: &mut Parked) {
    use std::mem::swap;
    swap(&mut app.game, &mut p.game);
    swap(&mut app.mode, &mut p.mode);
    swap(&mut app.human, &mut p.human);
    swap(&mut app.tc, &mut p.tc);
    swap(&mut app.clock, &mut p.clock);
    swap(&mut app.series, &mut p.series);
    swap(&mut app.view, &mut p.view);
    swap(&mut app.resigned, &mut p.resigned);
    swap(&mut app.flagged, &mut p.flagged);
    swap(&mut app.recorded, &mut p.recorded);
    swap(&mut app.flipped, &mut p.flipped);
    swap(&mut app.selected, &mut p.selected);
    swap(&mut app.targets, &mut p.targets);
    swap(&mut app.dragging, &mut p.dragging);
    swap(&mut app.promotion, &mut p.promotion);
    swap(&mut app.promotion_armed, &mut p.promotion_armed);
    swap(&mut app.result_dismissed, &mut p.result_dismissed);
    swap(&mut app.ai, &mut p.ai);
    swap(&mut app.anim, &mut p.anim);
    swap(&mut app.autoplay, &mut p.autoplay);
    swap(&mut app.ended_at, &mut p.ended_at);
    swap(&mut app.review, &mut p.review);
    swap(&mut app.replay, &mut p.replay);
    swap(&mut app.move_scroll, &mut p.move_scroll);
    swap(&mut app.game_serial, &mut p.game_serial);
    swap(&mut app.autosave, &mut p.autosave);
    swap(&mut app.opened, &mut p.opened);
}

impl App {
    /// The game on the board is a local one still being played (or an
    /// engine match between two games of its series).
    pub fn local_game_live(&self) -> bool {
        if !matches!(self.mode, Mode::VsComputer | Mode::TwoPlayers) {
            return false;
        }
        if self.is_over() {
            return self.mode == Mode::VsComputer && self.autoplay && !self.series.is_finished();
        }
        self.game.ply_count() > 0 || (self.mode == Mode::VsComputer && self.ai.is_some())
    }

    /// The game on the board is still being played: a local one, or an
    /// online game of ours.
    pub fn local_or_online_live(&self) -> bool {
        match self.mode {
            Mode::Online => self.online_busy(),
            Mode::Saved => false,
            _ => self.local_game_live(),
        }
    }

    /// Before another game takes the board: keeps the local game being
    /// played going in the background. Without one, a search still
    /// running stops.
    pub fn park_live_game(&mut self) {
        if !self.local_game_live() {
            self.ai = None;
            self.autoplay = false;
            return;
        }
        let mut p = Parked {
            game: Game::new(),
            mode: Mode::TwoPlayers,
            human: Side::White,
            tc: None,
            clock: None,
            series: Series::new(self.series.length),
            view: None,
            resigned: None,
            flagged: None,
            recorded: true,
            flipped: false,
            selected: None,
            targets: Vec::new(),
            dragging: None,
            promotion: None,
            promotion_armed: false,
            result_dismissed: false,
            ai: None,
            anim: None,
            autoplay: false,
            ended_at: None,
            review: None,
            replay: None,
            move_scroll: None,
            // Its own number, so the boards never share a save file.
            game_serial: self.game_serial + 1,
            autosave: None,
            opened: None,
        };
        // The parked game is followed live: no move browsing, no pending
        // promotion choice.
        self.view = None;
        self.replay = None;
        self.promotion = None;
        swap_board(self, &mut p);
        // Only one game goes on in the background: an older one stops.
        self.parked = Some(Box::new(p));
    }

    /// The parked game plays on: clocks, the computer's moves, its file.
    /// Called every frame.
    pub fn tick_parked(&mut self) {
        let Some(mut p) = self.parked.take() else {
            return;
        };
        swap_board(self, &mut p);
        self.tick_board(get_time());
        self.update_ai();
        self.autosave_tick();
        self.anim = None;
        swap_board(self, &mut p);
        self.parked = Some(p);
    }

    /// Back to the parked game: the game shown now is left (an observed
    /// game stops being observed).
    pub fn resume_parked(&mut self) {
        if self.parked.is_none() {
            return;
        }
        if self.online_busy() {
            self.toast = Some((
                tr("Partie en ligne en cours : terminez-la ou abandonnez d'abord").into(),
                get_time(),
            ));
            return;
        }
        if self.mode == Mode::Online && self.online.game.as_ref().is_some_and(|g| g.live()) {
            self.apply_online(online::OnlineAction::Unobserve);
        }
        let mut p = self.parked.take().unwrap();
        swap_board(self, &mut p);
        drop(p); // the game that was shown (a saved or online one)
        self.anim = None;
        self.reset_selection();
        self.tab = Tab::Game;
    }

    /// A new local game starts: the parked one is left where it is.
    pub fn drop_parked(&mut self) {
        self.parked = None;
    }

    /// The file of the parked game, once it has one.
    pub fn parked_file(&self) -> Option<std::path::PathBuf> {
        let p = self.parked.as_ref()?;
        let a = p.autosave.as_ref()?;
        (a.serial == p.game_serial).then(|| a.path.clone())
    }

    /// One line about the parked game, for the banner that brings it back.
    pub fn parked_summary(&self) -> Option<String> {
        let p = self.parked.as_ref()?;
        let names = p
            .autosave
            .as_ref()
            .filter(|a| a.serial == p.game_serial)
            .map(|a| {
                let t = storage::tags(&a.written);
                let get = |n: &str| {
                    t.iter()
                        .find(|(k, _)| k == n)
                        .map_or(String::new(), |(_, v)| v.clone())
                };
                format!("{} – {}", get("White"), get("Black"))
            })
            .filter(|s| s.len() > 3);
        let moves = p.game.ply_count().div_ceil(2);
        let over = p.resigned.is_some()
            || p.flagged.is_some()
            || !matches!(p.game.status(), GameStatus::Ongoing);
        let state = if over {
            tr("Partie terminée")
        } else {
            tr("Partie en cours")
        };
        let mut line = match names {
            Some(n) => format!("{state} : {n}"),
            None => state.to_string(),
        };
        if moves > 0 && !over {
            line.push_str(&tr!(" · coup {moves}", moves));
        }
        Some(line)
    }
}
