//! Desktop sidebar or compact tabs and, in the game tab, the move list with the navigation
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
            Tab::Game => tr("Partie"),
            Tab::New => tr("Nouvelle partie"),
            Tab::Online => tr("En ligne"),
            Tab::Analysis => tr("Analyse"),
            Tab::Games => tr("Historique"),
            Tab::Settings => tr("Réglages"),
        }
    }

    /// Shorter label for narrow toolbars (phones).
    fn short_label(self) -> &'static str {
        match self {
            Tab::New => tr("Créer"),
            Tab::Games => tr("Archives"),
            t => t.label(),
        }
    }
}

/// Seconds between two moves when the game is replayed.
pub const REPLAY_SECS: f64 = 1.0;
const TOOLBAR_UNITS: f32 = 3.9;
const PORTRAIT_TABBAR_UNITS: f32 = 3.1;

/// Panel background behind the icons' cut-outs.
const ICON_BG: Color = PANEL_BG;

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
        let u = l.unit;
        surface(p, u);
        let (tabs, top) = if let Some(sidebar) = l.sidebar {
            (self.draw_sidebar(sidebar, u, gfx), p.y + u)
        } else {
            let bar = Rect::new(p.x, p.y, p.w, u * TOOLBAR_UNITS);
            (
                self.draw_toolbar(bar, u, false, gfx),
                bar.bottom() + u * 0.7,
            )
        };
        let content = Rect::new(p.x + u, top, p.w - 2.0 * u, p.bottom() - top - u);
        let (content, parked) = self.draw_parked_banner(content, u, gfx);
        let action = self.draw_tab(l, content, u, gfx);
        tabs.or(parked).or(action)
    }

    /// A separate column keeps all six destinations visible without taking
    /// height away from the score sheet or the online lobby.
    fn draw_sidebar(&self, bar: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        surface(bar, u);
        let x = bar.x + u * 0.55;
        let width = bar.w - u * 1.1;
        let logo = u * 2.5;
        let logo_y = bar.y + (u * 4.4 - logo) * 0.5;
        draw_texture_ex(
            &gfx.logo,
            x + u * 0.1,
            logo_y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(logo, logo)),
                ..Default::default()
            },
        );
        let name = Rect::new(x + u * 3.0, logo_y, width - u * 3.2, logo);
        let fs = fit_size("MyChess", &gfx.fonts.title, u * 1.25, name.w);
        text_in("MyChess", name, &gfx.fonts.title, fs, IVORY, false);

        let row = |y: f32| Rect::new(x, y, width, u * 2.94);
        let step = u * 3.28;
        let footer = bar.bottom() - 2.0 * step - u * 0.35;
        for y in [bar.y + u * 4.4, bar.y + u * 15.25, footer - u * 0.65] {
            draw_line(
                x + u * 0.5,
                y,
                x + width - u * 0.5,
                y,
                (u * 0.05).max(1.0),
                DIVIDER,
            );
        }
        let mut action = None;
        for (i, tab) in Tab::ALL.into_iter().enumerate() {
            let y = match tab {
                Tab::Settings => footer,
                Tab::Analysis | Tab::Games => bar.y + u * 15.95 + (i - 3) as f32 * step,
                _ => bar.y + u * 5.1 + i as f32 * step,
            };
            if sidebar_button(row(y), tab.icon(), tab.label(), self.tab == tab, u, gfx) {
                action = Some(Action::Tab(tab));
            }
        }
        let (icon, label) = if self.fullscreen {
            (Icon::Windowed, tr("Mode fenêtre"))
        } else {
            (Icon::Fullscreen, tr("Plein écran"))
        };
        let toggle = row(footer + step);
        if sidebar_button(toggle, icon, label, false, u, gfx) {
            action = Some(Action::SetFullscreen(!self.fullscreen));
        }
        if toggle.contains(mouse()) {
            icons::set_tooltip(&format!("{label} · F11"), toggle);
        }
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
        let go = tr("Revenir ›");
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
        let click = clicked_in(r).then_some(Action::ResumeParked);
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
                surface(sheet, u);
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
                    fit_size(s, &gfx.fonts.bold, u * 0.82, w * 0.91)
                })
                .fold(u * 0.82, f32::min)
        };
        // Full labels when they stay readable, else the short ones.
        let short = compact || fits(false) < u * 0.72;
        let size = fits(short);
        let label = |t: Tab| if short { t.short_label() } else { t.label() };
        if compact {
            rounded_rect(bar, u * 0.6, PANEL_BG);
            rounded_outline(bar, u * 0.6, (u * 0.05).max(1.0), DIVIDER);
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
                draw_line(r.x + w * 0.22, y, r.x + w * 0.78, y, u * 0.09, BRASS);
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
                gfx.fonts.label(selected),
                size,
                color,
                true,
            );
            if clicked_in(r) {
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
        let act_h = if portrait { u * 2.2 } else { u * 3.15 };
        let nav_h = if portrait { u * 2.2 } else { u * 2.5 };
        let gap = u * 0.5;
        let actions = Rect::new(area.x, area.y + area.h - act_h, area.w, act_h);
        let nav = Rect::new(area.x, actions.y - gap - nav_h, area.w, nav_h);
        let mut top = area.y;

        if !portrait {
            // Status line, with the evaluation on the right.
            let (status, color) = self.status_text();
            let line_h = u * 2.0;
            let eval = (self.mode == Mode::VsComputer)
                .then(|| self.rival_stats().and_then(|s| s.score))
                .flatten();
            let mut room = area.w - u * 1.35;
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
            // A light or dark stone indicates whose turn it is, including
            // when navigating back through the moves.
            let stone = vec2(area.x + u * 0.52, top + line_h * 0.5);
            let white = self.shown_position().side_to_move() == Side::White;
            draw_circle(stone.x, stone.y, u * 0.4, if white { IVORY } else { BLACK });
            draw_circle_lines(stone.x, stone.y, u * 0.4, u * 0.055, MUTED);
            let ssize = fit_size(&status, &gfx.fonts.bold, u * 1.12, room).max(u * 0.85);
            let status = ellipsize(&status, &gfx.fonts.bold, ssize, room);
            text_in(
                &status,
                Rect::new(area.x + u * 1.35, top, room, line_h),
                &gfx.fonts.bold,
                ssize,
                color,
                false,
            );
            top += line_h;

            let mode = match self.mode {
                Mode::VsComputer if self.autoplay => tr("Match de moteurs"),
                Mode::VsComputer => tr("Contre l’ordinateur"),
                Mode::TwoPlayers => tr("Deux joueurs"),
                Mode::Online => self.online.server.name(),
                Mode::Saved => tr("Partie enregistrée"),
            };
            let details = if self.mode == Mode::Saved {
                let moves = self.game.ply_count().div_ceil(2);
                let n = if moves > 1 {
                    tr!("{n} coups", n = moves)
                } else {
                    tr!("{n} coup", n = moves)
                };
                format!("{mode}  ·  {n}")
            } else {
                let cadence = self
                    .tc
                    .map_or_else(|| tr("Sans pendule").to_owned(), |tc| tc.label());
                format!("{mode}  ·  {cadence}")
            };
            text(
                &details,
                area.x,
                top + u * 0.88,
                &gfx.fonts.regular,
                u * 0.85,
                MUTED,
            );
            top += u * 1.9;

            let tabs = Rect::new(area.x, top, area.w, u * 2.4);
            rounded_rect(tabs, u * 0.5, INK);
            let half = tabs.w * 0.5;
            for (k, (label, info)) in [(tr("Coups"), false), (tr("Détails"), true)]
                .into_iter()
                .enumerate()
            {
                let r = Rect::new(
                    area.x + k as f32 * half + u * 0.15,
                    top + u * 0.15,
                    half - u * 0.3,
                    tabs.h - u * 0.3,
                );
                let on = self.info_tab == info;
                let hover = r.contains(mouse());
                if on || hover {
                    rounded_rect(r, u * 0.38, if on { BUTTON_BG } else { CARD_BG });
                }
                text_in(
                    label,
                    r,
                    gfx.fonts.label(on),
                    u * 0.92,
                    if on {
                        BRASS
                    } else if hover {
                        IVORY
                    } else {
                        MUTED
                    },
                    true,
                );
                if clicked_in(r) {
                    action = Some(Action::InfoTab(info));
                }
            }
            top = tabs.bottom() + u * 0.6;
        }

        // Reserve only as many offer rows as fit above playback. In portrait
        // an offer can temporarily replace the last line of moves.
        let mut bottom = nav.y - gap;
        if self.mode == Mode::Online {
            let room = ((bottom - top) / (2.5 * u)).floor() as usize;
            let n = self.online.lobby().offers.len().min(2).min(room);
            if n > 0 {
                bottom -= n as f32 * u * 2.5;
                let (_, a) =
                    self.draw_offer_cards(Rect::new(area.x, bottom, area.w, 0.0), u, gfx, n);
                action = a.or(action);
            }
        }
        let list = Rect::new(area.x, top, area.w, bottom - top);
        if self.info_tab && !portrait {
            self.draw_infos(list, u, gfx);
        } else if let Some(ply) = self.draw_move_list(list, u, portrait, gfx) {
            action = Some(Action::ViewPly(ply));
        }
        action = self.draw_nav(nav, u).or(action);
        action = self.draw_actions(actions, u, portrait, gfx).or(action);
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
                tr("Début de la partie"),
                Action::ViewStart,
                cur > 0,
            ),
            (Icon::Prev, tr("Coup précédent"), Action::ViewPrev, cur > 0),
            (
                if playing { Icon::Pause } else { Icon::Play },
                if playing {
                    tr("Pause")
                } else {
                    tr("Rejouer les coups")
                },
                Action::ToggleReplay,
                self.game.ply_count() > 0,
            ),
            (Icon::Next, tr("Coup suivant"), Action::ViewNext, !live),
            (Icon::Last, tr("Position actuelle"), Action::ViewEnd, !live),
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
    fn draw_actions(&self, r: Rect, u: f32, compact: bool, gfx: &Gfx) -> Option<Action> {
        use crate::online::OnlineAction as OA;
        let mut actions: Vec<(Icon, &str, Action, bool)> = Vec::new();
        let online_game = self
            .online
            .game
            .as_ref()
            .filter(|_| self.mode == Mode::Online);
        if let Some(g) = online_game {
            if g.playing() {
                actions.push((
                    Icon::Undo,
                    tr("Proposer de reprendre le coup"),
                    Action::Online(OA::Takeback),
                    self.game.ply_count() > 0,
                ));
                actions.push((
                    Icon::Draw,
                    tr("Proposer la nulle"),
                    Action::Online(OA::Draw),
                    true,
                ));
                actions.push((
                    Icon::Abort,
                    tr("Proposer d'annuler la partie"),
                    Action::Online(OA::Abort),
                    true,
                ));
                actions.push((
                    Icon::Resign,
                    tr("Abandonner"),
                    Action::Online(OA::Resign),
                    true,
                ));
                actions.push((
                    Icon::Computer,
                    if self.online.engine {
                        tr("Reprendre la main (MyChess joue)")
                    } else {
                        tr("Faire jouer MyChess")
                    },
                    Action::Online(OA::ToggleEngine),
                    true,
                ));
            } else if g.live() {
                actions.push((
                    Icon::Abort,
                    if g.examining() {
                        tr("Arrêter l'analyse")
                    } else {
                        tr("Arrêter d'observer")
                    },
                    Action::Online(OA::Unobserve),
                    true,
                ));
            }
        } else {
            let resumable = self.mode == Mode::Saved
                && self
                    .opened
                    .as_ref()
                    .is_some_and(|o| self.resume_plan(&o.info).is_some());
            if resumable {
                actions.push((
                    Icon::Play,
                    tr("Reprendre la partie"),
                    Action::ResumeOpened,
                    true,
                ));
            }
            if self.mode != Mode::Saved {
                if self.autoplay {
                    actions.push((
                        Icon::TakeOver,
                        tr("Prendre la main"),
                        Action::TakeOver,
                        !self.is_over(),
                    ));
                } else {
                    actions.push((
                        Icon::Undo,
                        tr("Annuler le coup"),
                        Action::Undo,
                        self.game.ply_count() > 0 && self.flagged.is_none(),
                    ));
                }
                actions.push((
                    Icon::Resign,
                    tr("Abandonner"),
                    Action::Resign,
                    !self.is_over(),
                ));
            }
        }
        actions.push((Icon::Flip, tr("Tourner l'échiquier"), Action::Flip, true));
        if series::save_dir().is_some() {
            actions.push((
                Icon::Save,
                tr("Sauver en PGN"),
                Action::SavePgn,
                self.game.ply_count() > 0,
            ));
        }
        actions.push((
            Icon::Analysis,
            tr("Analyser la partie"),
            Action::OpenReview,
            self.can_review(),
        ));
        actions.push(if online_game.is_some() {
            (Icon::Online, tr("En ligne"), Action::Tab(Tab::Online), true)
        } else {
            (
                Icon::NewGame,
                tr("Nouvelle partie"),
                Action::Tab(Tab::New),
                true,
            )
        });

        let n = actions.len();
        let gap = u * 0.12;
        let width = (r.w + gap) / n as f32 - gap;
        let mut out = None;
        for (k, (icon, label, action, enabled)) in actions.into_iter().enumerate() {
            let b = Rect::new(r.x + k as f32 * (width + gap), r.y, width, r.h);
            let short = match icon {
                Icon::Play => tr("Reprendre"),
                Icon::Abort => tr("Arrêter"),
                Icon::TakeOver => tr("Jouer"),
                Icon::Undo => tr("Annuler|coup"),
                Icon::Resign => tr("Abandon"),
                Icon::Flip => tr("Tourner"),
                Icon::Save => "PGN",
                Icon::Analysis => tr("Analyse"),
                Icon::NewGame => tr("Créer"),
                Icon::Online => tr("En ligne"),
                _ => label,
            };
            let caption = (!compact && n <= 6).then_some((short, &gfx.fonts.regular));
            if icon_button(b, icon, label, enabled, caption) {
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
        if area.h < line {
            return None;
        }
        if sans.is_empty() {
            self.draw_empty_moves(area, u, compact, gfx);
            return None;
        }
        let col_n = area.x + u * 0.4;
        let col_w = area.x + area.w * 0.17;
        let col_b = area.x + area.w * 0.58;
        let header = if compact { 0.0 } else { u * 1.9 };
        if !compact {
            for (x, label) in [(col_n, "N°"), (col_w, tr("Blancs")), (col_b, tr("Noirs"))] {
                text(
                    label,
                    x,
                    area.y + u * 1.16,
                    &gfx.fonts.bold,
                    u * 0.78,
                    MUTED,
                );
            }
            let y = area.y + header - u * 0.2;
            draw_line(area.x, y, area.right(), y, u * 0.05, DIVIDER);
        }
        let area = Rect::new(area.x, area.y + header, area.w, area.h - header);
        let fit = (area.h / line).floor() as usize;
        if fit == 0 {
            return None;
        }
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
        let mut clicked = None;
        let piece_set = self.piece_set;
        for row in start..(start + fit).min(rows) {
            let y = area.y + (row - start) as f32 * line;
            if row % 2 == 1 {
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
                    &i18n::san(rest),
                    tx,
                    baseline,
                    gfx.fonts.label(ply == current),
                    size,
                    color,
                );
                if clicked_in(hit) {
                    clicked = Some(ply);
                }
            }
        }
        // A thin scroll bar when the list is longer than the area.
        if rows > fit {
            let width = (u * 0.14).max(1.0);
            let track = Rect::new(area.right() - width, area.y, width, fit as f32 * line);
            let h = (track.h * fit as f32 / rows as f32).max(u);
            let y = track.y + (track.h - h) * start as f32 / max_start.max(1) as f32;
            rounded_rect(Rect::new(track.x, y, width, h), width / 2.0, BRASS_SOFT);
        }
        clicked
    }

    fn draw_empty_moves(&self, r: Rect, u: f32, compact: bool, gfx: &mut Gfx) {
        let waiting = tr("Les coups apparaîtront ici.");
        if compact || r.h < u * 9.0 {
            text_in(waiting, r, &gfx.fonts.regular, u * 0.9, MUTED, true);
            return;
        }
        let c = r.center() - vec2(0.0, u * 1.8);
        draw_circle(c.x, c.y, u * 2.45, CARD_BG);
        draw_circle_lines(c.x, c.y, u * 2.45, u * 0.05, DIVIDER);
        let d = u * 3.2;
        let knight = gfx
            .art
            .texture(self.piece_set, Side::White, PieceKind::Knight, d);
        draw_texture_ex(
            knight,
            (c.x - d / 2.0).round(),
            (c.y - d / 2.0).round(),
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(d, d)),
                ..Default::default()
            },
        );
        let (title, hint) = if self.is_human_turn() && !self.is_over() {
            (
                tr("Jouez votre premier coup"),
                tr("Glissez une pièce ou cliquez sur deux cases."),
            )
        } else {
            (tr("Feuille de partie"), waiting)
        };
        let row = |y: f32| Rect::new(r.x, c.y + u * y, r.w, u * 1.4);
        text_in(title, row(3.1), &gfx.fonts.bold, u * 1.05, IVORY, true);
        text_in(
            hint,
            row(4.5),
            &gfx.fonts.regular,
            fit_size(hint, &gfx.fonts.regular, u * 0.85, r.w),
            MUTED,
            true,
        );
    }

    /// Game details: engine table, opponent, time control, series.
    fn draw_infos(&self, area: Rect, u: f32, gfx: &Gfx) {
        let mut y = area.y + u * 0.2;
        if self.mode == Mode::VsComputer {
            let card = Rect::new(area.x, y, area.w, u * self.stats_units());
            self.draw_stats(card, u, gfx);
            y += card.h + u * 0.8;
        }
        let mut lines: Vec<(&str, String)> = Vec::new();
        match self.mode {
            Mode::VsComputer => {
                lines.push((tr("Adversaire"), self.rival_name()));
                if self.autoplay {
                    lines.push((tr("Pour vous"), self.engine_label()));
                }
                lines.push((
                    tr("Vous jouez"),
                    match self.human {
                        Side::White => tr("les blancs"),
                        Side::Black => tr("les noirs"),
                    }
                    .to_string(),
                ));
            }
            Mode::TwoPlayers => lines.push((tr("Mode"), tr("deux joueurs").to_string())),
            Mode::Saved => {
                if let Some(o) = self.opened.as_ref() {
                    if let Some(k) = o.info.kind {
                        lines.push((tr("Partie"), k.label().to_string()));
                    }
                    lines.push((tr("Blancs"), i18n::tr_dyn(&o.info.white).to_string()));
                    lines.push((tr("Noirs"), i18n::tr_dyn(&o.info.black).to_string()));
                    if !o.info.date.is_empty() {
                        lines.push(("Date", o.info.date.replace('.', "/")));
                    }
                }
            }
            Mode::Online => {
                lines.push((tr("Partie"), self.online_title()));
                lines.push((tr("Blancs"), self.online_player(Side::White).0));
                lines.push((tr("Noirs"), self.online_player(Side::Black).0));
            }
        }
        lines.push((
            tr("Cadence"),
            self.tc
                .map_or(tr("sans pendule").to_string(), |tc| tc.label()),
        ));
        if self.mode == Mode::VsComputer && self.series.length > 1 {
            lines.push((
                tr("Série"),
                format!(
                    "{} · {}",
                    tr!(
                        "partie {n}/{total}",
                        n = self.game_number(),
                        total = self.series.length
                    ),
                    self.series.score_label()
                ),
            ));
        }
        lines.push((
            tr("Coups joués"),
            self.game.ply_count().div_ceil(2).to_string(),
        ));
        lines.push((tr("Threads moteur"), self.threads.to_string()));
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
        let ts = fit_size(title, &gfx.fonts.title, (u * 1.3).round(), area.w);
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
        let w = r.right() - tx - u * 1.7;
        draw_icon(
            Icon::Next,
            vec2(r.right() - u, r.center().y),
            u,
            if hover { BRASS } else { MUTED },
            PANEL_BG,
        );
        let ts = fit_size(title, &gfx.fonts.regular, u.round(), w);
        text(
            title,
            tx,
            r.center().y - u * 0.15,
            &gfx.fonts.regular,
            ts,
            if hover { BRASS } else { IVORY },
        );
        let ds = fit_size(desc, &gfx.fonts.regular, (u * 0.8).round(), w).max(u * 0.65);
        let desc = ellipsize(desc, &gfx.fonts.regular, ds, w);
        text(
            &desc,
            tx,
            r.center().y + u * 0.94,
            &gfx.fonts.regular,
            ds,
            MUTED,
        );
        clicked_in(r)
    }

    fn draw_new_tab(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut y = self.tab_title(tr("Nouvelle partie"), area, u, gfx);
        let mut entries: Vec<(Icon, &str, String, Action)> = vec![
            (
                Icon::Computer,
                tr("Contre l'ordinateur"),
                tr("Choisissez un adversaire et une cadence").to_string(),
                Action::OpenSetupRival,
            ),
            (
                Icon::Online,
                tr("Jouer en ligne"),
                tr("Défis et parties sur Lichess ou FICS").to_string(),
                Action::Tab(Tab::Online),
            ),
            (
                Icon::Restart,
                tr("Rejouer"),
                match self.mode {
                    Mode::VsComputer => {
                        tr!("Contre {who}, mêmes réglages", who = self.rival_name())
                    }
                    Mode::TwoPlayers => tr("Une nouvelle partie à deux").to_string(),
                    Mode::Saved => tr!("Contre {who}", who = self.rival_name_setup()),
                    Mode::Online => tr("Revanche en ligne contre le même adversaire").to_string(),
                },
                Action::Rematch,
            ),
            (
                Icon::Settings,
                tr("Configurer une série"),
                tr("Cadence, couleur et puissance du moteur").to_string(),
                Action::OpenSetup,
            ),
            (
                Icon::TwoPlayers,
                tr("Deux joueurs"),
                tr("Sur le même appareil, chacun son tour").to_string(),
                Action::TwoPlayers,
            ),
            (
                Icon::Training,
                tr("Match de moteurs"),
                tr("MyChess joue à votre place contre un adversaire").to_string(),
                Action::OpenEngineMatch,
            ),
        ];
        if !DESKTOP {
            entries.retain(|e| e.3 != Action::OpenEngineMatch);
        }
        let gap = u * 0.5;
        let n = entries.len() as f32;
        let h = ((area.bottom() - y - gap * (n - 1.0)) / n).min(u * 4.5);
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
                let y = self.tab_title(tr("Analyse de la partie"), area, u, gfx);
                let msg = if self.game.ply_count() < 2 {
                    tr("Jouez quelques coups : l'analyse note chaque coup et donne une note sur 100 à chaque joueur.")
                } else {
                    tr("L'analyse sera disponible à la fin de la partie (ou en mode deux joueurs). Elle note chaque coup, explique les erreurs et montre le meilleur coup.")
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
                        tr("Abandonner et analyser"),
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
        let mut y = self.tab_title(tr("Historique"), area, u, gfx);
        let fs = (u * 0.9).round();
        let small = (u * 0.75).round().max(pt(9.0));
        let mut out = None;
        let mouse = mouse();
        let series_button =
            self.mode == Mode::VsComputer && self.series.length > 1 && series::save_dir().is_some();
        let mut bottom = area.y + area.h - u * 1.6;
        if series_button {
            bottom -= u * 2.8;
        }
        // The series being played against the computer.
        if self.mode == Mode::VsComputer && self.series.length > 1 {
            let head = tr!(
                "Série en cours : {who} · partie {n}/{total} · {score}",
                who = self.rival_name(),
                n = self.game_number(),
                total = self.series.length,
                score = self.series.score_label()
            );
            let hs = fit_size(&head, &gfx.fonts.bold, fs, area.w);
            text(&head, area.x, y, &gfx.fonts.bold, hs, IVORY);
            y += u * 1.0;
        }

        // Kind of games shown.
        let filters: [(Option<GameKind>, &str); 5] = [
            (None, tr("Toutes")),
            (Some(GameKind::Computer), tr("Ordinateur")),
            (Some(GameKind::TwoPlayers), tr("2 joueurs")),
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
                tr("Aucune partie de ce type pour l'instant.")
            } else {
                tr("Aucune partie enregistrée pour l'instant.")
            };
            text(msg, area.x, y + u * 1.0, &gfx.fonts.regular, fs, MUTED);
            let hint = tr("Chaque partie jouée est enregistrée ici automatiquement.");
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
                (None, _) if here || parked => (tr("En cours").to_string(), BRASS),
                (None, _) => (tr("Interrompue").to_string(), MUTED),
                (Some(None), _) => (tr("Nulle").to_string(), MUTED),
                (Some(Some(w)), Some(m)) if w == m => {
                    (tr("Gain").to_string(), Color::new(0.47, 0.71, 0.24, 1.0))
                }
                (Some(Some(_)), Some(_)) => {
                    (tr("Perte").to_string(), Color::new(0.86, 0.38, 0.38, 1.0))
                }
                (Some(Some(_)), None) => (g.result.clone(), IVORY),
            };
            let rw = text_width(&res, &gfx.fonts.bold, fs);
            let names = format!("{} – {}", i18n::tr_dyn(&g.white), i18n::tr_dyn(&g.black));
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
                0 | 1 => tr!("{n} coup", n = g.moves),
                n => tr!("{n} coups", n),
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
                info.push(i18n::tr_dyn(&g.termination).to_string());
            }
            // Analysed game: each player's score out of 100, White's first
            // (as the names).
            let mut sw = 0.0;
            if let Some((w, b)) = g.analysis {
                let sc = format!("{w} – {b}");
                let lab = tr("Précision ");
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
                let t = tr!("Analyse… {n} %", n = (p * 100.0).round() as u32);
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
                let label = tr("Analyser");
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
                let label = tr("Reprendre");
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
            if clicked_in(r) && !analyse_hit {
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
            if first > 0 && chip(prev, tr("‹ Récentes"), &gfx.fonts.regular, cs, false) {
                out = Some(Action::GamesScroll(-(rows as i32)));
            }
            if first < max_first && chip(next, tr("Anciennes ›"), &gfx.fonts.regular, cs, false) {
                out = Some(Action::GamesScroll(rows as i32));
            }
            let pos = tr!(
                "{from}–{to} sur {total}",
                from = first + 1,
                to = (first + rows).min(games.len()),
                total = games.len()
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
                tr("Sauver la série dans un seul PGN"),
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
        let mut y = self.tab_title(tr("Réglages"), area, u, gfx);
        let mut out = None;
        let mouse = mouse();
        let hs = (u * 0.95).round();
        let gap = u * 0.5;
        let ch = u * 2.1;
        let half = (area.w - gap) / 2.0;
        let heading = |label: &str, detail: &str, y: f32| {
            let fs = u * 0.8;
            let width = text_width(detail, &gfx.fonts.regular, fs);
            let size = fit_size(label, &gfx.fonts.bold, hs, area.w - width - u);
            text(label, area.x, y, &gfx.fonts.bold, size, IVORY);
            text(
                detail,
                area.right() - width,
                y,
                &gfx.fonts.regular,
                fs,
                MUTED,
            );
        };
        // Language: each one named in its own words; "Language" beside the
        // heading helps whoever landed in a language they cannot read.
        let lang = i18n::current();
        heading(
            tr("Langue"),
            if lang == i18n::Lang::En {
                ""
            } else {
                "Language"
            },
            y,
        );
        y += u * 0.65;
        let langs = i18n::Lang::ALL;
        let per_row = if area.w / langs.len() as f32 >= u * 4.6 {
            langs.len()
        } else {
            langs.len().div_ceil(2)
        };
        let lw = (area.w - gap * (per_row - 1) as f32) / per_row as f32;
        for (i, l) in langs.into_iter().enumerate() {
            let (row, col) = (i / per_row, i % per_row);
            let r = Rect::new(
                area.x + col as f32 * (lw + gap),
                y + row as f32 * (ch + gap),
                lw,
                ch,
            );
            let font = if l.is_cjk() {
                &gfx.fonts.native
            } else {
                &gfx.fonts.regular
            };
            if chip(r, l.native_name(), font, u * 0.86, lang == l) {
                out = Some(Action::SetLanguage(l));
            }
        }
        let rows = langs.len().div_ceil(per_row) as f32;
        y += rows * ch + (rows - 1.0) * gap + u * 1.65;

        if DESKTOP {
            heading(tr("Affichage"), "F11", y);
            y += u * 0.65;
            for (i, (label, on)) in [(tr("Fenêtre"), false), (tr("Plein écran"), true)]
                .into_iter()
                .enumerate()
            {
                let r = Rect::new(area.x + i as f32 * (half + gap), y, half, ch);
                if chip(
                    r,
                    label,
                    &gfx.fonts.regular,
                    u * 0.86,
                    self.fullscreen == on,
                ) {
                    out = Some(Action::SetFullscreen(on));
                }
            }
            y += ch + u * 1.65;
        }
        // The window size and the resolution used to draw the board are
        // independent. Show the actual current size, including Retina pixels.
        let pixels = format!("{} × {} px", sw().round(), sh().round());
        heading(tr("Résolution de rendu"), &pixels, y);
        y += u * 0.65;
        let choices = resolution_choices(screen_dpi_scale(), self.resolution);
        let width = (area.w + gap) / choices.len() as f32 - gap;
        for (k, permille) in choices.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (width + gap), y, width, ch);
            let label = if permille == 1000 {
                tr("Native").to_owned()
            } else {
                format!("{} %", (u32::from(permille) + 5) / 10)
            };
            if chip(
                r,
                &label,
                &gfx.fonts.regular,
                u * 0.86,
                self.resolution.abs_diff(permille) <= 5,
            ) {
                out = Some(Action::SetResolution(permille));
            }
        }
        y += ch + u * 1.65;

        // Leave room below the previews for orientation and training.
        let remaining = area.bottom() - y - u * if DESKTOP { 11.4 } else { 8.5 };
        let tile_h = (remaining / 2.0).clamp(u * 3.4, u * 6.5);

        // Pieces.
        text(tr("Pièces"), area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        let n = PieceSet::ALL.len() as f32;
        let tw = (area.w - gap * (n - 1.0)) / n;
        for (k, set) in PieceSet::ALL.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (tw + gap), y, tw, tile_h);
            let on = self.piece_set == set;
            let hover = r.contains(mouse);
            rounded_rect(
                r,
                u * 0.5,
                if on {
                    SELECTED
                } else if hover {
                    BUTTON_HOVER
                } else {
                    CARD_BG
                },
            );
            rounded_outline(
                r,
                u * 0.5,
                if on { u * 0.075 } else { u * 0.05 },
                if on { BRASS } else { DIVIDER },
            );
            let ps = (r.h - u * 1.8).min(tw * 0.45);
            let py = r.y + (tile_h - u * 1.3 - ps) / 2.0;
            let cx = r.x + r.w / 2.0;
            for (dx, side, kind) in [
                (-0.95, Side::White, PieceKind::Knight),
                (-0.05, Side::Black, PieceKind::Queen),
            ] {
                let tex = gfx.art.texture(set, side, kind, ps).clone();
                draw_texture_ex(
                    &tex,
                    cx + dx * ps,
                    py,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(ps, ps)),
                        ..Default::default()
                    },
                );
            }
            let font = gfx.fonts.label(on);
            text_in(
                set.label(),
                Rect::new(r.x, r.y + r.h - u * 1.4, r.w, u * 1.2),
                font,
                fit_size(set.label(), font, u * 0.85, r.w * 0.9),
                if on { BRASS } else { IVORY },
                true,
            );
            if clicked_in(r) {
                out = Some(Action::SetPieces(set));
            }
        }
        y += tile_h + u * 1.65;

        // Board.
        text(tr("Échiquier"), area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        let n = BoardTheme::ALL.len() as f32;
        let tw = (area.w - gap * (n - 1.0)) / n;
        for (k, theme) in BoardTheme::ALL.into_iter().enumerate() {
            let r = Rect::new(area.x + k as f32 * (tw + gap), y, tw, tile_h);
            let on = self.board_theme == theme;
            let hover = r.contains(mouse);
            rounded_rect(
                r,
                u * 0.5,
                if on {
                    SELECTED
                } else if hover {
                    BUTTON_HOVER
                } else {
                    CARD_BG
                },
            );
            rounded_outline(
                r,
                u * 0.5,
                if on { u * 0.075 } else { u * 0.05 },
                if on { BRASS } else { DIVIDER },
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
            let oy = r.y + (tile_h - u * 1.3 - side) / 2.0;
            let rim = u * 0.16;
            draw_rectangle(
                ox - rim,
                oy - rim,
                side + 2.0 * rim,
                side + 2.0 * rim,
                frame,
            );
            for i in 0..4 {
                for j in 0..4 {
                    let c = if (i + j) % 2 == 0 { light } else { dark };
                    draw_rectangle(ox + i as f32 * sq, oy + j as f32 * sq, sq, sq, c);
                }
            }
            let font = gfx.fonts.label(on);
            text_in(
                theme.label(),
                Rect::new(r.x, r.y + r.h - u * 1.4, r.w, u * 1.2),
                font,
                fit_size(theme.label(), font, u * 0.85, r.w * 0.9),
                if on { BRASS } else { IVORY },
                true,
            );
            if clicked_in(r) {
                out = Some(Action::SetBoard(theme));
            }
        }
        y += tile_h + u * 1.65;

        text(tr("Orientation"), area.x, y, &gfx.fonts.bold, hs, IVORY);
        y += u * 0.5;
        for (k, (label, flipped)) in [(tr("Blancs en bas"), false), (tr("Noirs en bas"), true)]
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
                tr("Entraînement NNUE (en cours)")
            } else {
                tr("Entraînement NNUE…")
            };
            let r = Rect::new(area.x, y, area.w, u * 2.3);
            if nav_label_button(r, Icon::Training, label, u, gfx) {
                out = Some(Action::OpenTraining);
            }
        }
        out
    }
}

/// Relative to the native framebuffer. Keep the one-pixel-per-point
/// option on monitors where it differs noticeably from a standard preset.
fn resolution_choices(dpi: f32, current: u16) -> Vec<u16> {
    let mut values = vec![1000u16, 750, 500];
    if dpi > 1.05 {
        let standard = (1000.0 / dpi).round() as u16;
        if values.iter().all(|p| p.abs_diff(standard) >= 60) {
            values.push(standard);
        }
    }
    // Keep a saved monitor-specific choice visible after switching screens.
    if values.iter().all(|p| p.abs_diff(current) > 5) {
        values.push(current);
    }
    values.sort_unstable_by(|a, b| b.cmp(a));
    values
}

fn sidebar_button(r: Rect, icon: Icon, label: &str, selected: bool, u: f32, gfx: &Gfx) -> bool {
    let hover = r.contains(mouse());
    let (bg, fg) = if selected {
        (SELECTED, BRASS)
    } else if hover {
        (BUTTON_HOVER, IVORY)
    } else {
        (PANEL_BG, MUTED)
    };
    if hover || selected {
        rounded_rect(r, u * 0.48, bg);
    }
    draw_icon(
        icon,
        vec2(r.x + u * 1.46, r.center().y),
        u * 1.24,
        fg,
        if selected { PANEL_BG } else { bg },
    );
    let area = Rect::new(r.x + u * 2.8, r.y, r.w - u * 3.2, r.h);
    let font = gfx.fonts.label(selected);
    let fs = fit_size(label, font, u * 0.92, area.w);
    text_in(label, area, font, fs, fg, false);
    clicked_in(r)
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

#[cfg(test)]
mod tests {
    use super::resolution_choices;

    #[test]
    fn native_and_reduced_resolutions_follow_the_monitor() {
        assert_eq!(resolution_choices(1.0, 1000), [1000, 750, 500]);
        assert_eq!(resolution_choices(2.0, 500), [1000, 750, 500]);
        assert_eq!(resolution_choices(1.5, 1000), [1000, 750, 667, 500]);
        assert_eq!(resolution_choices(1.0, 667), [1000, 750, 667, 500]);
    }
}
