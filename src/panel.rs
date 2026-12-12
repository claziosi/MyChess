//! The side panel: a toolbar of tabs (game, new game, analysis, games,
//! settings) and, in the game tab, the move list with the navigation
//! buttons and a row of small action icons. The player strips (name, clock,
//! captured pieces) sit above and below the board.

use super::*;
use crate::icons::{draw_icon, icon_button, nav_button, Icon};
use crate::storage::{self, GameKind};
use crate::wood::BoardTheme;

/// Tabs of the toolbar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Game,
    New,
    Online,
    Analysis,
    Games,
    Settings,
}

impl Tab {
    const ALL: [Tab; 6] = [
        Tab::Game,
        Tab::New,
        Tab::Online,
        Tab::Analysis,
        Tab::Games,
        Tab::Settings,
    ];

    fn icon(self) -> Icon {
        match self {
            Tab::Game => Icon::Game,
            Tab::New => Icon::NewGame,
            Tab::Online => Icon::Online,
            Tab::Analysis => Icon::Analysis,
            Tab::Games => Icon::Games,
            Tab::Settings => Icon::Settings,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Game => "Partie",
            Tab::New => "Nouvelle partie",
            Tab::Online => "En ligne",
            Tab::Analysis => "Analyse",
            Tab::Games => "Parties",
            Tab::Settings => "Réglages",
        }
    }

    /// Shorter label for narrow toolbars (phones).
    fn short_label(self) -> &'static str {
        match self {
            Tab::New => "Nouvelle",
            t => t.label(),
        }
    }
}

/// Seconds between two moves when the game is replayed.
pub const REPLAY_SECS: f64 = 1.0;
/// Portrait: height of the panel under the board, in units.
pub const PORTRAIT_PANEL_UNITS: f32 = 12.8;
const TOOLBAR_UNITS: f32 = 3.9;
const PORTRAIT_TABBAR_UNITS: f32 = 3.1;

/// Panel background behind the icons' cut-outs.
const ICON_BG: Color = Color::new(0.11, 0.09, 0.07, 1.0);

impl App {
    /// Draws the player strips and the panel. Returns the clicked action.
    pub fn draw_panels(&mut self, l: &Layout, gfx: &mut Gfx) -> Option<Action> {
        let bottom_side = if self.flipped {
            Side::Black
        } else {
            Side::White
        };
        let top_side = bottom_side.opposite();
        let review_done = self.tab == Tab::Analysis && self.review_ready();
        // In portrait the finished review shows scores and curve in place of
        // the strips.
        if !(l.portrait && review_done) {
            self.draw_strip(l.top_strip, top_side, l, gfx);
            self.draw_strip(l.bottom_strip, bottom_side, l, gfx);
        }
        if l.portrait {
            self.draw_portrait_panel(l, gfx)
        } else {
            self.draw_landscape_panel(l, gfx)
        }
    }

    fn draw_landscape_panel(&mut self, l: &Layout, gfx: &mut Gfx) -> Option<Action> {
        let p = l.panel;
        // The unit shrinks on short windows so the game tab keeps room for
        // several moves.
        let u = l.unit.min(p.h / 30.0).floor().max(pt(9.0));
        soft_shadow(p, u, u * 1.2, vec2(0.0, u * 0.4), 0.45);
        rounded_rect(p, u * 0.8, PANEL_BG);
        rounded_outline(p, u * 0.8, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
        let bar = Rect::new(p.x, p.y, p.w, u * TOOLBAR_UNITS);
        let mut action = self.draw_toolbar(bar, u, false, gfx);
        let content = Rect::new(
            p.x + u,
            bar.y + bar.h + u * 0.6,
            p.w - 2.0 * u,
            p.h - bar.h - u * 1.6,
        );
        let (content, b) = self.draw_parked_banner(content, u, gfx);
        let a = self.draw_tab(l, content, u, gfx);
        action = action.or(b).or(a);
        action
    }

    /// A game going on in the background: a strip at the top of `area`
    /// brings it back. Returns the room left and the click.
    fn draw_parked_banner(&self, area: Rect, u: f32, gfx: &Gfx) -> (Rect, Option<Action>) {
        let Some(summary) = self.parked_summary() else {
            return (area, None);
        };
        let h = u * 2.2;
        let r = Rect::new(area.x, area.y, area.w, h);
        let hover = r.contains(mouse());
        rounded_rect(
            r,
            u * 0.5,
            if hover {
                Color::new(0.85, 0.70, 0.42, 0.24)
            } else {
                Color::new(0.85, 0.70, 0.42, 0.13)
            },
        );
        rounded_outline(r, u * 0.5, 1.0, BRASS);
        let fs = (u * 0.85).round();
        let go = "Revenir ›";
        let gw = text_width(go, &gfx.fonts.bold, fs);
        text(
            go,
            r.x + r.w - gw - u * 0.6,
            r.y + h * 0.64,
            &gfx.fonts.bold,
            fs,
            BRASS,
        );
        let room = r.w - gw - u * 1.8;
        let size = fit_size(&summary, &gfx.fonts.regular, fs, room).max(u * 0.7);
        let line = ellipsize(&summary, &gfx.fonts.regular, size, room);
        text(
            &line,
            r.x + u * 0.6,
            r.y + h * 0.64,
            &gfx.fonts.regular,
            size,
            IVORY,
        );
        let click =
            (hover && is_mouse_button_released(MouseButton::Left)).then_some(Action::ResumeParked);
        let rest = Rect::new(area.x, area.y + h + u * 0.4, area.w, area.h - h - u * 0.4);
        (rest, click)
    }

    fn draw_portrait_panel(&mut self, l: &Layout, gfx: &mut Gfx) -> Option<Action> {
        let p = l.panel;
        let u = l.unit;
        let bar_h = u * PORTRAIT_TABBAR_UNITS;
        let bar = Rect::new(p.x, p.y + p.h - bar_h, p.w, bar_h);
        let mut action = self.draw_toolbar(bar, u, true, gfx);
        let above = Rect::new(p.x, p.y, p.w, p.h - bar_h - u * 0.5);
        let review_done = self.tab == Tab::Analysis && self.review_ready();
        let a = match self.tab {
            Tab::Game => {
                let (above, b) = self.draw_parked_banner(above, u, gfx);
                b.or(self.draw_game_tab(above, u, true, gfx))
            }
            _ if review_done => self.draw_tab(l, above, u, gfx),
            _ => {
                // Other tabs open as a sheet over the board.
                let sheet = Rect::new(p.x, l.top_strip.y, p.w, bar.y - u * 0.5 - l.top_strip.y);
                soft_shadow(sheet, u, u * 1.2, vec2(0.0, u * 0.4), 0.5);
                rounded_rect(sheet, u * 0.8, Color::new(0.11, 0.09, 0.07, 0.98));
                rounded_outline(sheet, u * 0.8, 1.0, BRASS_SOFT);
                let inner = Rect::new(
                    sheet.x + u,
                    sheet.y + u,
                    sheet.w - 2.0 * u,
                    sheet.h - 2.0 * u,
                );
                let (inner, b) = self.draw_parked_banner(inner, u, gfx);
                b.or(self.draw_tab(l, inner, u, gfx))
            }
        };
        action = action.or(a);
        action
    }

    /// The row of tabs. Returns a tab switch.
    fn draw_toolbar(&self, bar: Rect, u: f32, compact: bool, gfx: &Gfx) -> Option<Action> {
        let n = Tab::ALL.len() as f32;
        let w = bar.w / n;
        let mouse = mouse();
        let mut out = None;
        // The labels share one size, the largest that fits every tab.
        let fits = |short: bool| {
            Tab::ALL
                .iter()
                .map(|t| {
                    let s = if short { t.short_label() } else { t.label() };
                    fit_size(s, &gfx.fonts.regular, u * 0.82, w * 0.92)
                })
                .fold(u * 0.82, f32::min)
        };
        // Full labels when they stay readable, else the short ones.
        let short = compact || fits(false) < u * 0.72;
        let size = fits(short);
        let label = |t: Tab| if short { t.short_label() } else { t.label() };
        if compact {
            rounded_rect(bar, u * 0.6, Color::new(0.08, 0.065, 0.05, 0.92));
            rounded_outline(bar, u * 0.6, 1.0, Color::new(0.85, 0.70, 0.42, 0.18));
        } else {
            draw_line(
                bar.x + u * 0.6,
                bar.y + bar.h,
                bar.x + bar.w - u * 0.6,
                bar.y + bar.h,
                1.0,
                Color::new(0.85, 0.70, 0.42, 0.2),
            );
        }
        for (k, tab) in Tab::ALL.into_iter().enumerate() {
            let r = Rect::new(bar.x + k as f32 * w, bar.y, w, bar.h);
            let selected = self.tab == tab;
            let hover = r.contains(mouse);
            if selected {
                let hl = Rect::new(r.x + u * 0.25, r.y + u * 0.25, r.w - u * 0.5, r.h - u * 0.5);
                rounded_rect(hl, u * 0.5, Color::new(0.85, 0.70, 0.42, 0.13));
                // A brass underline (above the label on phones).
                let y = if compact {
                    r.y + u * 0.25
                } else {
                    r.y + r.h - 2.0
                };
                draw_line(r.x + w * 0.22, y, r.x + w * 0.78, y, 2.5, BRASS);
            } else if hover {
                let hl = Rect::new(r.x + u * 0.25, r.y + u * 0.25, r.w - u * 0.5, r.h - u * 0.5);
                rounded_rect(hl, u * 0.5, Color::new(1.0, 0.92, 0.78, 0.06));
            }
            let color = if selected {
                BRASS
            } else if hover {
                IVORY
            } else {
                MUTED
            };
            let icon_s = (r.h * 0.40).min(w * 0.45);
            let cy = r.y + r.h * 0.38;
            draw_icon(tab.icon(), vec2(r.x + w / 2.0, cy), icon_s, color, ICON_BG);
            text_in(
                label(tab),
                Rect::new(r.x, r.y + r.h * 0.66, w, r.h * 0.28),
                if selected {
                    &gfx.fonts.bold
                } else {
                    &gfx.fonts.regular
                },
                size,
                color,
                true,
            );
            if hover && is_mouse_button_released(MouseButton::Left) {
                out = Some(Action::Tab(tab));
            }
        }
        out
    }

    fn draw_tab(&mut self, l: &Layout, area: Rect, u: f32, gfx: &mut Gfx) -> Option<Action> {
        match self.tab {
            Tab::Game => self.draw_game_tab(area, u, false, gfx),
            Tab::New => self.draw_new_tab(area, u, gfx),
            Tab::Online => self.draw_online_tab(area, u, gfx),
            Tab::Analysis => self.draw_analysis_tab(l, area, u, gfx),
            Tab::Games => self.draw_games_tab(area, u, gfx),
            Tab::Settings => self.draw_settings_tab(area, u, gfx),
        }
    }

    // ----- game tab ------------------------------------------------------------

    fn draw_game_tab(
        &mut self,
        area: Rect,
        u: f32,
        portrait: bool,
        gfx: &mut Gfx,
    ) -> Option<Action> {
        let mut action = None;
        let act_h = if portrait { u * 2.2 } else { u * 2.4 };
        let nav_h = if portrait { u * 2.2 } else { u * 2.5 };
        let gap = u * 0.5;
        let actions = Rect::new(area.x, area.y + area.h - act_h, area.w, act_h);
        let nav = Rect::new(area.x, actions.y - gap - nav_h, area.w, nav_h);
        let mut top = area.y;

        if !portrait {
            // Sub-tabs: moves | information.
            let sub_h = u * 2.2;
            let half = area.w / 2.0;
            for (k, (label, info)) in [("Coups", false), ("Infos", true)].into_iter().enumerate() {
                let r = Rect::new(area.x + k as f32 * half, top, half, sub_h);
                let on = self.info_tab == info;
                let hover = r.contains(mouse());
                text_in(
                    label,
                    r,
                    if on {
                        &gfx.fonts.bold
                    } else {
                        &gfx.fonts.regular
                    },
                    (u * 0.98).round(),
                    if on {
                        IVORY
                    } else if hover {
                        BRASS
                    } else {
                        MUTED
                    },
                    true,
                );
                let (t, c) = if on {
                    (3.0, BRASS)
                } else {
                    (1.0, Color::new(0.85, 0.70, 0.42, 0.18))
                };
                draw_line(r.x, r.y + r.h, r.x + r.w, r.y + r.h, t, c);
                if hover && is_mouse_button_released(MouseButton::Left) {
                    action = Some(Action::InfoTab(info));
                }
            }
            top += sub_h + u * 0.4;
            // Status line, with the evaluation on the right.
            let (status, color) = self.status_text();
            let line_h = u * 1.8;
            let eval = (self.mode == Mode::VsComputer)
                .then(|| self.rival_stats().and_then(|s| s.score))
                .flatten();
            let mut room = area.w;
            if let Some(sc) = eval {
                let t = score_label(sc);
                let fs = (u * 0.85).round();
                let w = text_width(&t, &gfx.fonts.bold, fs) + u * 1.0;
                let r = Rect::new(area.x + area.w - w, top + u * 0.2, w, line_h - u * 0.4);
                let white_ahead = match sc {
                    Score::Cp(c) => c >= 0,
                    Score::Mate(m) => m >= 0,
                };
                let (bg, fg) = if white_ahead {
                    (
                        Color::new(0.93, 0.89, 0.80, 1.0),
                        Color::new(0.12, 0.08, 0.04, 1.0),
                    )
                } else {
                    (Color::new(0.05, 0.04, 0.03, 1.0), IVORY)
                };
                rounded_rect(r, r.h * 0.25, bg);
                text_in(&t, r, &gfx.fonts.bold, fs, fg, true);
                room -= w + u * 0.5;
            }
            let ssize = fit_size(&status, &gfx.fonts.bold, (u * 1.0).round(), room).max(u * 0.75);
            let status = ellipsize(&status, &gfx.fonts.bold, ssize, room);
            text(
                &status,
                area.x,
                top + line_h * 0.68,
                &gfx.fonts.bold,
                ssize,
                color,
            );
            top += line_h + u * 0.2;
            draw_line(
                area.x,
                top,
                area.x + area.w,
                top,
                1.0,
                Color::new(0.85, 0.70, 0.42, 0.12),
            );
            top += u * 0.3;
        }

        // Online: the opponent's offers (draw, takeback...) above the moves.
        if self.mode == Mode::Online && !self.online.lobby().offers.is_empty() {
            let n = self.online.lobby().offers.len().min(2) as f32;
            let h = n * u * 2.5;
            let (_, a) =
                self.draw_offer_cards(Rect::new(area.x, nav.y - gap - h, area.w, 0.0), u, gfx, 2);
            action = a.or(action);
            let list = Rect::new(area.x, top, area.w, nav.y - gap * 2.0 - h - top);
            if let Some(ply) = self.draw_move_list(list, u, portrait, gfx) {
                action = Some(Action::ViewPly(ply));
            }
            action = self.draw_nav(nav, u).or(action);
            action = self.draw_actions(actions, u).or(action);
            return action;
        }
        let list = Rect::new(area.x, top, area.w, nav.y - gap - top);
        if self.info_tab && !portrait {
            self.draw_infos(list, u, gfx);
        } else if let Some(ply) = self.draw_move_list(list, u, portrait, gfx) {
            action = Some(Action::ViewPly(ply));
        }
        action = self.draw_nav(nav, u).or(action);
        action = self.draw_actions(actions, u).or(action);
        action
    }

    /// The five navigation buttons: start, back, replay, forward, end.
    fn draw_nav(&self, r: Rect, u: f32) -> Option<Action> {
        let gap = u * 0.45;
        let bw = (r.w - 4.0 * gap) / 5.0;
        let cur = self.view.unwrap_or(self.game.ply_count());
        let live = self.view.is_none();
        let playing = self.replay.is_some();
        let mut out = None;
        for (k, (icon, label, action, enabled)) in [
            (
                Icon::First,
                "Début de la partie",
                Action::ViewStart,
                cur > 0,
            ),
            (Icon::Prev, "Coup précédent", Action::ViewPrev, cur > 0),
            (
                if playing { Icon::Pause } else { Icon::Play },
                if playing {
                    "Pause"
                } else {
                    "Rejouer les coups"
                },
                Action::ToggleReplay,
                self.game.ply_count() > 0,
            ),
            (Icon::Next, "Coup suivant", Action::ViewNext, !live),
            (Icon::Last, "Position actuelle", Action::ViewEnd, !live),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::new(r.x + k as f32 * (bw + gap), r.y, bw, r.h);
            if nav_button(b, icon, label, enabled) {
                out = Some(action);
            }
        }
        out
    }

    /// Small action icons under the navigation buttons.
    fn draw_actions(&self, r: Rect, u: f32) -> Option<Action> {
        use crate::online::OnlineAction as OA;
        let mut left: Vec<(Icon, &str, Action, bool)> = Vec::new();
        let online_game = self
            .online
            .game
            .as_ref()
            .filter(|_| self.mode == Mode::Online);
        if let Some(g) = online_game {
            if g.playing() {
                left.push((
                    Icon::Undo,
                    "Proposer de reprendre le coup",
                    Action::Online(OA::Takeback),
                    self.game.ply_count() > 0,
                ));
                left.push((
                    Icon::Draw,
                    "Proposer la nulle",
                    Action::Online(OA::Draw),
                    true,
                ));
                left.push((
                    Icon::Abort,
                    "Proposer d'annuler la partie",
                    Action::Online(OA::Abort),
                    true,
                ));
                left.push((Icon::Resign, "Abandonner", Action::Online(OA::Resign), true));
                left.push((
                    Icon::Computer,
                    if self.online.engine {
                        "Reprendre la main (MyChess joue)"
                    } else {
                        "Faire jouer MyChess"
                    },
                    Action::Online(OA::ToggleEngine),
                    true,
                ));
            } else if g.live() {
                left.push((
                    Icon::Abort,
                    if g.examining() {
                        "Arrêter l'analyse"
                    } else {
                        "Arrêter d'observer"
                    },
                    Action::Online(OA::Unobserve),
                    true,
                ));
            }
            left.push((Icon::Flip, "Tourner l'échiquier", Action::Flip, true));
            if series::save_dir().is_some() {
                left.push((
                    Icon::Save,
                    "Sauver en PGN",
                    Action::SavePgn,
                    self.game.ply_count() > 0,
                ));
            }
            let right = [
                (
                    Icon::Analysis,
                    "Analyser la partie",
                    Action::OpenReview,
                    self.can_review(),
                ),
                (Icon::Online, "En ligne", Action::Tab(Tab::Online), true),
            ];
            return Self::action_row(r, u, left, right);
        }
        let resumable = self.mode == Mode::Saved
            && self
                .opened
                .as_ref()
                .is_some_and(|o| self.resume_plan(&o.info).is_some());
        if resumable {
            left.push((
                Icon::Play,
                "Reprendre la partie",
                Action::ResumeOpened,
                true,
            ));
        }
        if self.autoplay {
            left.push((
                Icon::TakeOver,
                "Prendre la main",
                Action::TakeOver,
                !self.is_over(),
            ));
        } else {
            left.push((
                Icon::Undo,
                "Annuler le coup",
                Action::Undo,
                self.game.ply_count() > 0 && self.flagged.is_none(),
            ));
        }
        left.push((Icon::Resign, "Abandonner", Action::Resign, !self.is_over()));
        left.push((Icon::Flip, "Tourner l'échiquier", Action::Flip, true));
        if series::save_dir().is_some() {
            left.push((
                Icon::Save,
                "Sauver en PGN",
                Action::SavePgn,
                self.game.ply_count() > 0,
            ));
        }
        let right = [
            (
                Icon::Analysis,
                "Analyser la partie",
                Action::OpenReview,
                self.can_review(),
            ),
            (
                Icon::NewGame,
                "Nouvelle partie",
                Action::Tab(Tab::New),
                true,
            ),
        ];
        Self::action_row(r, u, left, right)
    }

    fn action_row(
        r: Rect,
        u: f32,
        left: Vec<(Icon, &str, Action, bool)>,
        right: [(Icon, &str, Action, bool); 2],
    ) -> Option<Action> {
        let gap = u * 0.2;
        let n = (left.len() + right.len()) as f32;
        let s = r.h.min((r.w - gap * (n - 1.0)) / n);
        let mut out = None;
        for (k, (icon, label, action, enabled)) in left.into_iter().enumerate() {
            let b = Rect::new(r.x + k as f32 * (s + gap), r.y, s, s);
            if icon_button(b, icon, label, enabled, false) {
                out = Some(action);
            }
        }
        for (k, (icon, label, action, enabled)) in right.into_iter().enumerate() {
            let b = Rect::new(r.x + r.w - (2 - k) as f32 * (s + gap) + gap, r.y, s, s);
            if icon_button(b, icon, label, enabled, false) {
                out = Some(action);
            }
        }
        out
    }

    /// Move list as a numbered score sheet (white | black), with piece
    /// figurines. Clicking a move shows the position after it.
    fn draw_move_list(
        &mut self,
        area: Rect,
        u: f32,
        compact: bool,
        gfx: &mut Gfx,
    ) -> Option<usize> {
        let sans = self.game.san_history();
        let rows = sans.len().div_ceil(2);
        let size = if compact {
            (u * 0.92).round()
        } else {
            (u * 1.0).round()
        };
        let line = (size * if compact { 1.28 } else { 1.75 }).round();
        let fit = ((area.h / line).floor() as usize).max(1);
        let total = self.game.ply_count();
        let current = self.view.unwrap_or(total);
        let focus_row = current.saturating_sub(1) / 2;
        let max_start = rows.saturating_sub(fit);
        // Follow the current move, unless the list was scrolled by hand.
        let auto = (focus_row + 1).saturating_sub(fit).min(max_start);
        let mouse = mouse();
        if area.contains(mouse) {
            let wheel = mouse_wheel().1;
            if wheel != 0.0 {
                let from = self.move_scroll.unwrap_or(auto) as i64;
                let step = if wheel > 0.0 { -1 } else { 1 };
                self.move_scroll = Some((from + step).clamp(0, max_start as i64) as usize);
            }
        }
        let start = self.move_scroll.unwrap_or(auto).min(max_start);
        let released = is_mouse_button_released(MouseButton::Left);
        let mut clicked = None;
        if sans.is_empty() {
            text(
                "Les coups joués s'afficheront ici.",
                area.x + u * 0.3,
                area.y + line * 0.7,
                &gfx.fonts.regular,
                size * 0.92,
                MUTED,
            );
            return None;
        }
        let col_n = area.x + u * 0.4;
        let col_w = area.x + area.w * 0.17;
        let col_b = area.x + area.w * 0.55;
        let piece_set = self.piece_set;
        for row in start..(start + fit).min(rows) {
            let y = area.y + (row - start) as f32 * line;
            if (row - start) % 2 == 1 {
                draw_rectangle(area.x, y, area.w, line, Color::new(1.0, 0.95, 0.85, 0.035));
            }
            let baseline = y + line * 0.5 + size * 0.36;
            text(
                &format!("{}.", row + 1),
                col_n,
                baseline,
                &gfx.fonts.regular,
                size * 0.9,
                MUTED,
            );
            for (k, x, x_end) in [(0, col_w, col_b), (1, col_b, area.x + area.w)] {
                let Some(san) = sans.get(row * 2 + k) else {
                    continue;
                };
                let ply = row * 2 + k + 1;
                let hit = Rect::new(
                    x - u * 0.35,
                    y + line * 0.08,
                    (x_end - x) * 0.9,
                    line * 0.84,
                );
                let hover = hit.contains(mouse);
                if ply == current {
                    rounded_rect(hit, u * 0.3, Color::new(0.85, 0.70, 0.42, 0.22));
                } else if hover {
                    rounded_rect(hit, u * 0.3, Color::new(1.0, 0.95, 0.85, 0.06));
                }
                let color = if ply == current { BRASS } else { IVORY };
                // Figurine for the piece, then the rest of the move.
                let kind = match san.chars().next() {
                    Some('K') => Some(PieceKind::King),
                    Some('Q') => Some(PieceKind::Queen),
                    Some('R') => Some(PieceKind::Rook),
                    Some('B') => Some(PieceKind::Bishop),
                    Some('N') => Some(PieceKind::Knight),
                    _ => None,
                };
                let mut tx = x;
                let rest = if let Some(kind) = kind {
                    let s = size * 1.35;
                    // Light figurines for both sides read best on the dark panel.
                    let side = Side::White;
                    let tex = gfx.art.texture(piece_set, side, kind, s).clone();
                    let iy = y + (line - s) / 2.0 - size * 0.05;
                    draw_texture_ex(
                        &tex,
                        tx,
                        iy,
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(s, s)),
                            ..Default::default()
                        },
                    );
                    tx += s * 0.92;
                    &san[1..]
                } else {
                    &san[..]
                };
                text(
                    &french_san(rest),
                    tx,
                    baseline,
                    &gfx.fonts.bold,
                    size,
                    color,
                );
                if released && hover {
                    clicked = Some(ply);
                }
            }
        }
        // A thin scroll bar when the list is longer than the area.
        if rows > fit {
            let track = Rect::new(area.x + area.w - 3.0, area.y, 3.0, fit as f32 * line);
            let h = (track.h * fit as f32 / rows as f32).max(u);
            let y = track.y + (track.h - h) * start as f32 / max_start.max(1) as f32;
            rounded_rect(Rect::new(track.x, y, 3.0, h), 1.5, BRASS_SOFT);
        }
        clicked
    }

    /// "Infos" sub-tab: engine table, opponent, time control, series.
    fn draw_infos(&self, area: Rect, u: f32, gfx: &Gfx) {
        let mut y = area.y + u * 0.2;
        let l = Layout {
            unit: u,
            ..Layout::compute()
        };
        if self.mode == Mode::VsComputer {
            let card = Rect::new(area.x, y, area.w, u * self.stats_units());
            self.draw_stats(card, &l, gfx);
            y += card.h + u * 0.8;
        }
        let mut lines: Vec<(&str, String)> = Vec::new();
        match self.mode {
            Mode::VsComputer => {
                lines.push(("Adversaire", self.rival_name()));
                if self.autoplay {
                    lines.push(("Pour vous", self.engine_label()));
                }
                lines.push((
                    "Vous jouez",
                    format!("les {}", side_name(self.human).to_lowercase()),
                ));
            }
            Mode::TwoPlayers => lines.push(("Mode", "deux joueurs".to_string())),
            Mode::Saved => {
                if let Some(o) = self.opened.as_ref() {
                    if let Some(k) = o.info.kind {
                        lines.push(("Partie", k.label().to_string()));
                    }
                    lines.push(("Blancs", o.info.white.clone()));
                    lines.push(("Noirs", o.info.black.clone()));
                    if !o.info.date.is_empty() {
                        lines.push(("Date", o.info.date.replace('.', "/")));
                    }
                }
            }
            Mode::Online => {
                lines.push(("Partie", self.online_title()));
                lines.push(("Blancs", self.online_player(Side::White).0));
                lines.push(("Noirs", self.online_player(Side::Black).0));
            }
        }
        lines.push((
            "Cadence",
            self.tc.map_or("sans pendule".to_string(), |tc| tc.label()),
        ));
        if self.mode == Mode::VsComputer && self.series.length > 1 {
            lines.push((
                "Série",
                format!(
                    "partie {}/{} · {}",
                    self.game_number(),
                    self.series.length,
                    self.series.score_label()
                ),
            ));
        }
        lines.push(("Coups joués", self.game.ply_count().div_ceil(2).to_string()));
        lines.push(("Threads moteur", self.threads.to_string()));
        let fs = (u * 0.9).round();
        let lh = u * 1.6;
        for (k, v) in lines {
            if y + lh > area.y + area.h {
                break;
            }
            text(k, area.x, y + lh * 0.65, &gfx.fonts.regular, fs, MUTED);
            let v = ellipsize(&v, &gfx.fonts.bold, fs, area.w * 0.6);
            let w = text_width(&v, &gfx.fonts.bold, fs);
            text(
                &v,
                area.x + area.w - w,
                y + lh * 0.65,
                &gfx.fonts.bold,
                fs,
                IVORY,
            );
            y += lh;
            draw_line(
                area.x,
                y,
                area.x + area.w,
                y,
                1.0,
                Color::new(0.85, 0.70, 0.42, 0.08),
            );
        }
    }

    // ----- other tabs ----------------------------------------------------------

    pub fn tab_title(&self, title: &str, area: Rect, u: f32, gfx: &Gfx) -> f32 {
        let ts = fit_size(title, &gfx.fonts.title, (u * 1.4).round(), area.w);
        text_in(
            title,
            Rect::new(area.x, area.y, area.w, u * 2.0),
            &gfx.fonts.title,
            ts,
            BRASS,
            false,
        );
        area.y + u * 3.4
    }

    /// A large menu entry: icon, title, one line of description.
    fn menu_card(r: Rect, icon: Icon, title: &str, desc: &str, u: f32, gfx: &Gfx) -> bool {
        let mouse = mouse();
        let hover = r.contains(mouse);
        rounded_rect(
            r,
            u * 0.5,
            if hover {
                Color::new(1.0, 0.92, 0.78, 0.10)
            } else {
                CARD_BG
            },
        );
        rounded_outline(
            r,
            u * 0.5,
            1.0,
            if hover {
                BRASS_SOFT
            } else {
                Color::new(0.85, 0.70, 0.42, 0.14)
            },
        );
        let d = (r.h * 0.62).min(u * 2.6);
        let c = vec2(r.x + u * 0.6 + d / 2.0, r.y + r.h / 2.0);
        draw_circle(c.x, c.y, d / 2.0, Color::new(0.85, 0.70, 0.42, 0.16));
        draw_icon(icon, c, d * 0.55, BRASS, ICON_BG);
        let tx = c.x + d / 2.0 + u * 0.8;
        let w = r.x + r.w - tx - u * 0.5;
        let ts = fit_size(title, &gfx.fonts.bold, (u * 1.0).round(), w);
        text(
            title,
            tx,
            r.y + r.h * 0.45,
            &gfx.fonts.bold,
            ts,
            if hover { BRASS } else { IVORY },
        );
        let ds = fit_size(desc, &gfx.fonts.regular, (u * 0.8).round(), w).max(u * 0.65);
        let desc = ellipsize(desc, &gfx.fonts.regular, ds, w);
        text(&desc, tx, r.y + r.h * 0.78, &gfx.fonts.regular, ds, MUTED);
        hover && is_mouse_button_released(MouseButton::Left)
    }

    fn draw_new_tab(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut y = self.tab_title("Nouvelle partie", area, u, gfx);
        let mut entries: Vec<(Icon, &str, String, Action)> = vec![
            (
                Icon::Computer,
                "Contre l'ordinateur",
                "Choisir un adversaire, la cadence et la série".to_string(),
                Action::OpenSetupRival,
            ),
            (
                Icon::Online,
                "Jouer en ligne",
                "Sur FICS (freechess.org) : offres, défis, parties observées".to_string(),
                Action::Tab(Tab::Online),
            ),
            (
                Icon::Restart,
                "Rejouer",
                match self.mode {
                    Mode::VsComputer => format!("Contre {}, mêmes réglages", self.rival_name()),
                    Mode::TwoPlayers => "Une nouvelle partie à deux".to_string(),
                    Mode::Saved => format!("Contre {}", self.rival_name_setup()),
                    Mode::Online => "Revanche en ligne contre le même adversaire".to_string(),
                },
                Action::Rematch,
            ),
            (
                Icon::Settings,
                "Changer les réglages",
                "Cadence, série, couleur, threads".to_string(),
                Action::OpenSetup,
            ),
            (
                Icon::TwoPlayers,
                "Deux joueurs",
                "Sur le même appareil, chacun son tour".to_string(),
                Action::TwoPlayers,
            ),
            (
                Icon::Training,
                "Match de moteurs",
                "MyChess joue à votre place contre un adversaire".to_string(),
                Action::OpenEngineMatch,
            ),
        ];
        if !DESKTOP {
            entries.retain(|e| e.3 != Action::OpenEngineMatch);
        }
        let gap = u * 0.5;
        let n = entries.len() as f32;
        let h = ((area.y + area.h - y - gap * (n - 1.0)) / n).min(u * 3.6);
        let mut out = None;
        for (icon, title, desc, action) in entries {
            if Self::menu_card(Rect::new(area.x, y, area.w, h), icon, title, &desc, u, gfx) {
                out = Some(action);
            }
            y += h + gap;
        }
        out
    }

    fn draw_analysis_tab(&mut self, l: &Layout, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        if self.review.is_none() {
            if self.can_review() {
                self.open_review();
            } else {
                let y = self.tab_title("Analyse de la partie", area, u, gfx);
                let msg = if self.game.ply_count() < 2 {
                    "Jouez quelques coups : l'analyse note chaque coup et donne une note sur 100 à chaque joueur."
                } else {
                    "L'analyse sera disponible à la fin de la partie (ou en mode deux joueurs). Elle note chaque coup, explique les erreurs et montre le meilleur coup."
                };
                let fs = (u * 0.92).round();
                let mut ty = y + u * 0.6;
                for line in wrap(msg, &gfx.fonts.regular, fs, area.w) {
                    text(&line, area.x, ty, &gfx.fonts.regular, fs, MUTED);
                    ty += fs * 1.45;
                }
                if !self.is_over() && self.game.ply_count() >= 2 && self.mode == Mode::VsComputer {
                    let r = Rect::new(area.x, ty + u * 0.6, area.w, u * 2.3);
                    if button(
                        r,
                        "Abandonner et analyser",
                        &gfx.fonts.regular,
                        u * 0.95,
                        false,
                    ) {
                        return Some(Action::ResignAndReview);
                    }
                }
                return None;
            }
        }
        if self.review_ready() {
            self.draw_review_done(l, area, u, gfx)
        } else {
            self.draw_review_setup(area, u, gfx);
            None
        }
    }

    fn draw_games_tab(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut y = self.tab_title("Parties", area, u, gfx);
        let fs = (u * 0.9).round();
        let small = (u * 0.75).round().max(pt(9.0));
        let mut out = None;
        let mouse = mouse();
        let released = is_mouse_button_released(MouseButton::Left);
        let series_button =
            self.mode == Mode::VsComputer && self.series.length > 1 && series::save_dir().is_some();
        let mut bottom = area.y + area.h - u * 1.6;
        if series_button {
            bottom -= u * 2.8;
        }
        // The series being played against the computer.
        if self.mode == Mode::VsComputer && self.series.length > 1 {
            let head = format!(
                "Série en cours : {} · partie {}/{} · {}",
                self.rival_name(),
                self.game_number(),
                self.series.length,
                self.series.score_label()
            );
            let hs = fit_size(&head, &gfx.fonts.bold, fs, area.w);
            text(&head, area.x, y, &gfx.fonts.bold, hs, IVORY);
            y += u * 1.0;
        }

        // Kind of games shown.
        let filters: [(Option<GameKind>, &str); 5] = [
            (None, "Toutes"),
            (Some(GameKind::Computer), "Ordinateur"),
            (Some(GameKind::TwoPlayers), "2 joueurs"),
            (Some(GameKind::Fics), "FICS"),
            (Some(GameKind::Lichess), "Lichess"),
        ];
        let gap = u * 0.35;
        let cw = (area.w - gap * 4.0) / 5.0;
        let cs = filters
            .iter()
            .map(|(_, l)| fit_size(l, &gfx.fonts.regular, u * 0.8, cw * 0.9))
            .fold(u * 0.8, f32::min);
        for (k, (kind, label)) in filters.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (cw + gap), y, cw, u * 1.9);
            if chip(r, label, &gfx.fonts.regular, cs, self.games_filter == kind) {
                out = Some(Action::GamesFilter(kind));
            }
        }
        y += u * 2.6;

        let games = self.shown_saved_games();
        let lh = u * 3.3;
        let rows = (((bottom - y) / lh).floor() as usize).max(1);
        let pager = games.len() > rows;
        let rows = if pager {
            (((bottom - y - u * 2.4) / lh).floor() as usize).max(1)
        } else {
            rows
        };
        let max_first = games.len().saturating_sub(rows);
        if self.games_scroll > max_first {
            self.games_scroll = max_first;
        }
        let first = self.games_scroll;
        let list = Rect::new(area.x, y, area.w, rows as f32 * lh);
        if list.contains(mouse) {
            let w = mouse_wheel().1;
            if w != 0.0 {
                out = Some(Action::GamesScroll(if w > 0.0 { -1 } else { 1 }));
            }
        }
        if games.is_empty() {
            let msg = if self.games_filter.is_some() {
                "Aucune partie de ce type pour l'instant."
            } else {
                "Aucune partie enregistrée pour l'instant."
            };
            text(msg, area.x, y + u * 1.0, &gfx.fonts.regular, fs, MUTED);
            let hint = "Chaque partie jouée est enregistrée ici automatiquement.";
            let hs = fit_size(hint, &gfx.fonts.regular, small, area.w);
            text(hint, area.x, y + u * 2.2, &gfx.fonts.regular, hs, MUTED);
        }
        let opened = self.opened.as_ref().map(|o| o.info.path.clone());
        // The games still being played: the one on the board and the one
        // going on in the background. Any other unfinished game was left.
        let live_here = if self.local_or_online_live() {
            self.game_file()
        } else {
            None
        };
        let live_parked = self.parked_file();
        for (i, g) in games.iter().enumerate().skip(first).take(rows) {
            let here = live_here.as_ref() == Some(&g.path);
            let parked = live_parked.as_ref() == Some(&g.path);
            let r = Rect::new(area.x, y, area.w, lh - u * 0.35);
            let hover = r.contains(mouse);
            rounded_rect(r, u * 0.4, if hover { BUTTON_HOVER } else { CARD_BG });
            if opened.as_ref() == Some(&g.path) || here || parked {
                rounded_outline(r, u * 0.4, 1.5, BRASS);
            }
            // Result: won / lost when one of the players is us.
            let mine = if self.is_me(&g.white) && !self.is_me(&g.black) {
                Some(Side::White)
            } else if self.is_me(&g.black) && !self.is_me(&g.white) {
                Some(Side::Black)
            } else {
                None
            };
            let winner = match g.result.as_str() {
                "1-0" => Some(Some(Side::White)),
                "0-1" => Some(Some(Side::Black)),
                "1/2-1/2" => Some(None),
                _ => None,
            };
            let (res, color) = match (winner, mine) {
                (None, _) if here || parked => ("En cours".to_string(), BRASS),
                (None, _) => ("Interrompue".to_string(), MUTED),
                (Some(None), _) => ("Nulle".to_string(), MUTED),
                (Some(Some(w)), Some(m)) if w == m => {
                    ("Gain".to_string(), Color::new(0.47, 0.71, 0.24, 1.0))
                }
                (Some(Some(_)), Some(_)) => {
                    ("Perte".to_string(), Color::new(0.86, 0.38, 0.38, 1.0))
                }
                (Some(Some(_)), None) => (g.result.clone(), IVORY),
            };
            let rw = text_width(&res, &gfx.fonts.bold, fs);
            let names = format!("{} – {}", g.white, g.black);
            let names = ellipsize(&names, &gfx.fonts.regular, fs, r.w - rw - u * 2.0);
            text(
                &names,
                r.x + u * 0.6,
                r.y + u * 1.25,
                &gfx.fonts.regular,
                fs,
                IVORY,
            );
            text(
                &res,
                r.x + r.w - rw - u * 0.6,
                r.y + u * 1.25,
                &gfx.fonts.bold,
                fs,
                color,
            );
            let mut info: Vec<String> = Vec::new();
            if let Some(k) = g.kind {
                info.push(k.label().to_string());
            }
            if let Some((y, rest)) = g.date.split_once('.') {
                if let Some((m, d)) = rest.split_once('.') {
                    info.push(format!("{d}/{m}/{y}"));
                }
            }
            info.push(match g.moves {
                0 | 1 => format!("{} coup", g.moves),
                n => format!("{n} coups"),
            });
            if let Some((b, inc)) = g.time_control.split_once('+') {
                if let (Ok(b), Ok(inc)) = (b.parse::<u32>(), inc.parse::<u32>()) {
                    info.push(
                        TimeControl {
                            base_secs: b,
                            inc_secs: inc,
                        }
                        .label(),
                    );
                }
            }
            if !g.termination.is_empty() {
                info.push(g.termination.clone());
            }
            // Analysed game: each player's score out of 100, White's first
            // (as the names).
            let mut sw = 0.0;
            if let Some((w, b)) = g.analysis {
                let sc = format!("{w} – {b}");
                let lab = "Précision ";
                let scw = text_width(&sc, &gfx.fonts.bold, small);
                let lw = text_width(lab, &gfx.fonts.regular, small);
                let x = r.x + r.w - scw - u * 0.6;
                text(lab, x - lw, r.y + u * 2.4, &gfx.fonts.regular, small, MUTED);
                text(&sc, x, r.y + u * 2.4, &gfx.fonts.bold, small, BRASS);
                sw = scw + lw + u * 0.6;
            }
            // Not analysed yet: a button starts the analysis from here.
            let mut analyse_hit = false;
            if let Some(p) = self.bg_progress(&g.path) {
                let t = format!("Analyse… {} %", (p * 100.0).round() as u32);
                let tw = text_width(&t, &gfx.fonts.bold, small);
                text(
                    &t,
                    r.x + r.w - tw - u * 0.6,
                    r.y + u * 2.4,
                    &gfx.fonts.bold,
                    small,
                    BRASS,
                );
                sw = tw + u * 0.6;
            } else if g.analysis.is_none() && g.moves >= 1 {
                let label = "Analyser";
                let bw = text_width(label, &gfx.fonts.regular, small) + u * 1.6;
                let b = Rect::new(r.x + r.w - bw - u * 0.4, r.y + u * 1.55, bw, u * 1.35);
                analyse_hit = b.contains(mouse);
                if chip(b, label, &gfx.fonts.regular, small, false) {
                    out = Some(Action::AnalyseSaved(i));
                }
                sw = bw + u * 0.6;
            }
            // Interrupted, and can go on: a button takes it up again.
            if !here && !parked && self.resume_plan(g).is_some() {
                let label = "Reprendre";
                let bw = text_width(label, &gfx.fonts.regular, small) + u * 1.6;
                let b = Rect::new(r.x + r.w - sw - bw - u * 0.4, r.y + u * 1.55, bw, u * 1.35);
                analyse_hit |= b.contains(mouse);
                if chip(b, label, &gfx.fonts.regular, small, true) {
                    out = Some(Action::ResumeSaved(i));
                }
                sw += bw + u * 0.6;
            }
            let line = ellipsize(
                &info.join(" · "),
                &gfx.fonts.regular,
                small,
                r.w - u * 1.2 - sw,
            );
            text(
                &line,
                r.x + u * 0.6,
                r.y + u * 2.4,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            if hover && released && !analyse_hit {
                // A game still being played is shown live, not as a copy.
                out = Some(if here {
                    Action::Tab(Tab::Game)
                } else if parked {
                    Action::ResumeParked
                } else {
                    Action::OpenSaved(i)
                });
            }
            y += lh;
        }
        if pager {
            let py = list.y + list.h + u * 0.2;
            let bw = (area.w - u * 0.6) / 3.0;
            let prev = Rect::new(area.x, py, bw, u * 1.9);
            let next = Rect::new(area.x + area.w - bw, py, bw, u * 1.9);
            if first > 0 && chip(prev, "‹ Récentes", &gfx.fonts.regular, cs, false) {
                out = Some(Action::GamesScroll(-(rows as i32)));
            }
            if first < max_first && chip(next, "Anciennes ›", &gfx.fonts.regular, cs, false) {
                out = Some(Action::GamesScroll(rows as i32));
            }
            let pos = format!(
                "{}–{} sur {}",
                first + 1,
                (first + rows).min(games.len()),
                games.len()
            );
            text_in(
                &pos,
                Rect::new(prev.x + bw, py, area.w - 2.0 * bw, u * 1.9),
                &gfx.fonts.regular,
                small,
                MUTED,
                true,
            );
        }
        if let Some(dir) = storage::games_dir() {
            if DESKTOP {
                let d = format!("Dossier : {}", dir.display());
                let ds = fit_size(&d, &gfx.fonts.regular, small, area.w).max(u * 0.6);
                let d = ellipsize(&d, &gfx.fonts.regular, ds, area.w);
                text(&d, area.x, bottom + u * 1.1, &gfx.fonts.regular, ds, MUTED);
            }
        }
        if series_button {
            let r = Rect::new(area.x, area.y + area.h - u * 2.4, area.w, u * 2.4);
            if button(
                r,
                "Sauver la série dans un seul PGN",
                &gfx.fonts.regular,
                u * 0.95,
                false,
            ) {
                out = Some(Action::SavePgn);
            }
        }
        out
    }

    fn draw_settings_tab(&mut self, area: Rect, u: f32, gfx: &mut Gfx) -> Option<Action> {
        let mut y = self.tab_title("Réglages", area, u, gfx);
        let mut out = None;
        let mouse = mouse();
        let released = is_mouse_button_released(MouseButton::Left);
        let hs = (u * 0.95).round();
        // Squeeze the tiles a little on short panels.
        let tile_h = ((area.h - u * 22.0) / 2.0).clamp(u * 3.4, u * 6.0);

        // Pieces.
        text("Pièces", area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        let n = PieceSet::ALL.len() as f32;
        let gap = u * 0.5;
        let tw = (area.w - gap * (n - 1.0)) / n;
        for (k, set) in PieceSet::ALL.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (tw + gap), y, tw, tile_h);
            let on = self.piece_set == set;
            let hover = r.contains(mouse);
            rounded_rect(r, u * 0.5, if hover { BUTTON_HOVER } else { CARD_BG });
            rounded_outline(
                r,
                u * 0.5,
                if on { 2.0 } else { 1.0 },
                if on { BRASS } else { BRASS_SOFT },
            );
            let ps = (r.h - u * 1.8).min(tw * 0.45);
            let py = r.y + u * 0.3;
            let cx = r.x + r.w / 2.0;
            for (dx, side, kind) in [
                (-0.95, Side::White, PieceKind::Knight),
                (-0.05, Side::Black, PieceKind::Queen),
            ] {
                let tex = gfx.art.texture(set, side, kind, ps).clone();
                draw_texture_ex(
                    &tex,
                    cx + dx * ps * 1.0 + ps * 0.0,
                    py,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(ps, ps)),
                        ..Default::default()
                    },
                );
            }
            text_in(
                set.label(),
                Rect::new(r.x, r.y + r.h - u * 1.4, r.w, u * 1.2),
                if on {
                    &gfx.fonts.bold
                } else {
                    &gfx.fonts.regular
                },
                fit_size(set.label(), &gfx.fonts.regular, u * 0.85, r.w * 0.9),
                if on { BRASS } else { IVORY },
                true,
            );
            if hover && released {
                out = Some(Action::SetPieces(set));
            }
        }
        y += tile_h + u * 1.4;

        // Board.
        text("Échiquier", area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        let n = BoardTheme::ALL.len() as f32;
        let tw = (area.w - gap * (n - 1.0)) / n;
        for (k, theme) in BoardTheme::ALL.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (tw + gap), y, tw, tile_h);
            let on = self.board_theme == theme;
            let hover = r.contains(mouse);
            rounded_rect(r, u * 0.5, if hover { BUTTON_HOVER } else { CARD_BG });
            rounded_outline(
                r,
                u * 0.5,
                if on { 2.0 } else { 1.0 },
                if on { BRASS } else { BRASS_SOFT },
            );
            let (light, dark, frame) = match theme {
                BoardTheme::Walnut => (
                    Color::new(0.90, 0.77, 0.57, 1.0),
                    Color::new(0.47, 0.30, 0.18, 1.0),
                    Color::new(0.36, 0.15, 0.09, 1.0),
                ),
                BoardTheme::Maple => (
                    Color::new(0.94, 0.86, 0.71, 1.0),
                    Color::new(0.81, 0.53, 0.31, 1.0),
                    Color::new(0.45, 0.29, 0.17, 1.0),
                ),
            };
            let side = (r.h - u * 2.0).min(tw * 0.6);
            let sq = side / 4.0;
            let ox = r.x + (r.w - side) / 2.0;
            let oy = r.y + u * 0.3;
            draw_rectangle(ox - 3.0, oy - 3.0, side + 6.0, side + 6.0, frame);
            for i in 0..4 {
                for j in 0..4 {
                    let c = if (i + j) % 2 == 0 { light } else { dark };
                    draw_rectangle(ox + i as f32 * sq, oy + j as f32 * sq, sq, sq, c);
                }
            }
            text_in(
                theme.label(),
                Rect::new(r.x, r.y + r.h - u * 1.4, r.w, u * 1.2),
                if on {
                    &gfx.fonts.bold
                } else {
                    &gfx.fonts.regular
                },
                fit_size(theme.label(), &gfx.fonts.regular, u * 0.85, r.w * 0.9),
                if on { BRASS } else { IVORY },
                true,
            );
            if hover && released {
                out = Some(Action::SetBoard(theme));
            }
        }
        y += tile_h + u * 1.4;

        // Render resolution: the screen's optimal one and lower ones.
        let ch = u * 2.0;
        let half = (area.w - gap) / 2.0;
        text("Résolution", area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        let choices = resolution_choices();
        for (k, (permille, label)) in choices.iter().enumerate() {
            let r = Rect::new(
                area.x + (k % 2) as f32 * (half + gap),
                y + (k / 2) as f32 * (ch + gap),
                half,
                ch,
            );
            let on = (self.resolution as i32 - *permille as i32).abs() <= 5;
            if chip(r, label, &gfx.fonts.regular, u * 0.85, on) {
                out = Some(Action::SetResolution(*permille));
            }
        }
        y += choices.len().div_ceil(2) as f32 * (ch + gap) - gap + u * 1.4;

        // Orientation and mode.
        text("Orientation", area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        for (k, (label, flipped)) in [("Blancs en bas", false), ("Noirs en bas", true)]
            .into_iter()
            .enumerate()
        {
            let r = Rect::new(area.x + k as f32 * (half + gap), y, half, ch);
            if chip(
                r,
                label,
                &gfx.fonts.regular,
                u * 0.9,
                self.flipped == flipped,
            ) {
                out = Some(Action::SetFlipped(flipped));
            }
        }
        y += ch + u * 1.4;
        if DESKTOP && training::dir().is_some() && y + u * 2.3 <= area.y + area.h {
            let label = if self.training.is_running() {
                "Entraînement NNUE (en cours)"
            } else {
                "Entraînement NNUE…"
            };
            let r = Rect::new(area.x, y, area.w, u * 2.3);
            if nav_label_button(r, Icon::Training, label, u, gfx) {
                out = Some(Action::OpenTraining);
            }
        }
        out
    }
}

/// Resolutions offered in the settings, in thousandths of the screen's
/// optimal one, with their labels ("2960 × 1880 (optimale)").
pub fn resolution_choices() -> Vec<(u16, String)> {
    let dpi = screen_dpi_scale().max(0.25);
    let (w, h) = (screen_width() * dpi, screen_height() * dpi);
    let mut v: Vec<u16> = vec![1000, 750, 500];
    // "Standard": one drawing unit per point, as before (high-DPI screens).
    let standard = (1000.0 / dpi).round() as u16;
    if dpi > 1.05 && !v.iter().any(|p| (*p as i32 - standard as i32).abs() < 60) {
        v.push(standard);
    }
    v.sort_unstable_by(|a, b| b.cmp(a));
    v.into_iter()
        .map(|p| {
            let k = p as f32 / 1000.0;
            let size = format!("{} × {}", (w * k).round(), (h * k).round());
            let label = if p == 1000 {
                format!("{size} (optimale)")
            } else if p == standard && dpi > 1.05 {
                format!("{size} (standard)")
            } else {
                size
            };
            (p, label)
        })
        .collect()
}

/// A full-width button with an icon before its label.
fn nav_label_button(r: Rect, icon: Icon, label: &str, u: f32, gfx: &Gfx) -> bool {
    let clicked = button(r, "", &gfx.fonts.regular, u, false);
    let hover = r.contains(mouse());
    let color = if hover { BRASS } else { IVORY };
    let fs = fit_size(label, &gfx.fonts.regular, u * 0.95, r.w - u * 4.0);
    let tw = text_width(label, &gfx.fonts.regular, fs);
    let total = u * 1.6 + tw;
    let x = r.x + (r.w - total) / 2.0;
    draw_icon(
        icon,
        vec2(x + u * 0.5, r.y + r.h / 2.0),
        u * 1.1,
        color,
        BUTTON_BG,
    );
    text(
        label,
        x + u * 1.6,
        r.y + r.h * 0.5 + fs * 0.35,
        &gfx.fonts.regular,
        fs,
        color,
    );
    clicked
}
