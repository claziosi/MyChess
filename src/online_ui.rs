//! The "En ligne" tab: choice of the server (FICS or Lichess), login, seek
//! or challenge list with filters, seek and challenge creation, games to
//! observe, history / journal / player card, chat and a console for any
//! server command.

use super::*;
use crate::fics::{ConnState, GameType};
use crate::online::{HistoryKind, OnlineAction as OA, OnlineView, Server, Speed};

const GREEN: Color = Color::new(0.47, 0.71, 0.24, 1.0);
const RED: Color = Color::new(0.86, 0.38, 0.38, 1.0);

fn act(a: OA) -> Option<Action> {
    Some(Action::Online(a))
}

/// Name of a kind of game, in the words of the server.
fn kind_label(k: GameType, lichess: bool) -> &'static str {
    match (k, lichess) {
        (GameType::Lightning, true) => tr("bullet"),
        (GameType::Standard, true) => tr("rapide"),
        (GameType::Untimed, true) => tr("correspondance"),
        _ => k.label(),
    }
}

/// "1500" or "----" for unrated players.
fn rating_label(r: u32, note: char) -> String {
    if r == 0 {
        "----".to_string()
    } else if note == 'P' || note == 'E' {
        format!("{r}{}", note.to_ascii_lowercase())
    } else {
        r.to_string()
    }
}

/// Lines of text drawn bottom-up (chat, console), with wheel scrolling.
fn draw_log(lines: &[(String, Color)], area: Rect, fs: f32, font: &Font, scroll: &mut usize) {
    let lh = (fs * 1.35).round();
    // Wrap every line to the width.
    let mut wrapped: Vec<(String, Color)> = Vec::new();
    for (l, c) in lines {
        for w in wrap(l, font, fs, area.w - fs * 0.5) {
            wrapped.push((w, *c));
        }
        if l.is_empty() {
            wrapped.push((String::new(), *c));
        }
    }
    let fit = ((area.h / lh).floor() as usize).max(1);
    let max_scroll = wrapped.len().saturating_sub(fit);
    if area.contains(mouse()) {
        let wheel = mouse_wheel().1;
        if wheel > 0.0 {
            *scroll = (*scroll + 3).min(max_scroll);
        } else if wheel < 0.0 {
            *scroll = scroll.saturating_sub(3);
        }
    }
    *scroll = (*scroll).min(max_scroll);
    let end = wrapped.len() - *scroll;
    let start = end.saturating_sub(fit);
    for (k, (l, c)) in wrapped[start..end].iter().enumerate() {
        text(l, area.x, area.y + (k as f32 + 0.8) * lh, font, fs, *c);
    }
}

/// A row of a list with a hover highlight. Returns true when clicked.
fn list_row(r: Rect, u: f32) -> bool {
    let hover = r.contains(mouse());
    rounded_rect(
        r,
        u * 0.35,
        if hover {
            Color::new(1.0, 0.92, 0.78, 0.10)
        } else {
            CARD_BG
        },
    );
    clicked_in(r)
}

/// "− value +" stepper. Returns the new value.
#[allow(clippy::too_many_arguments)]
fn stepper(
    r: Rect,
    label: &str,
    value: u32,
    step: u32,
    range: (u32, u32),
    shown: &str,
    gfx: &Gfx,
    u: f32,
) -> u32 {
    let fs = (u * 0.82).round();
    let bw = r.h;
    text(label, r.x, r.y + r.h * 0.68, &gfx.fonts.regular, fs, MUTED);
    let lw = text_width(label, &gfx.fonts.regular, fs) + u * 0.5;
    let minus = Rect::new(r.x + lw, r.y, bw, r.h);
    let plus = Rect::new(r.x + r.w - bw, r.y, bw, r.h);
    let mut v = value;
    if button(minus, "−", &gfx.fonts.bold, fs, false) {
        v = value.saturating_sub(step).max(range.0);
    }
    if button(plus, "+", &gfx.fonts.bold, fs, false) {
        v = (value + step).min(range.1);
    }
    let mid = Rect::new(minus.x + bw, r.y, plus.x - minus.x - bw, r.h);
    text_in(shown, mid, &gfx.fonts.bold, fs, IVORY, true);
    v
}

impl App {
    /// One button per remembered account (one-click login), each with a
    /// "×" to forget it. Returns the height used.
    fn draw_profiles(&self, at: Rect, u: f32, gfx: &Gfx) -> (f32, Option<Action>) {
        let o = &self.online;
        let names = if o.is_lichess() {
            &o.lichess_profiles
        } else {
            &o.fics_profiles
        };
        if names.is_empty() {
            return (0.0, None);
        }
        let mut out = None;
        let fs = (u * 0.9).round();
        let small = (u * 0.78).round();
        text(
            tr("Comptes mémorisés : un clic pour se connecter"),
            at.x,
            at.y + small,
            &gfx.fonts.regular,
            small,
            MUTED,
        );
        let bh = u * 2.2;
        let xw = bh * 0.9;
        let mut flow = Flow::new(at.x, at.y + u * 1.3, at.w, bh, u * 0.4);
        for (i, name) in names.iter().enumerate() {
            let label = name.clone();
            let w = (text_width(&label, &gfx.fonts.regular, fs) + u * 2.0).min(at.w - xw);
            let r = flow.next(w + xw);
            if button(
                Rect::new(r.x, r.y, w, r.h),
                &label,
                &gfx.fonts.regular,
                fs,
                true,
            ) {
                out = act(OA::Profile(i));
            }
            if button(
                Rect::new(r.x + w, r.y, xw, r.h),
                "×",
                &gfx.fonts.regular,
                fs,
                false,
            ) {
                out = act(OA::ForgetProfile(i));
            }
        }
        (flow.bottom() - at.y + u * 0.8, out)
    }

    pub fn draw_online_tab(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let state = self.online.lobby().state.clone();
        // Title and connection status.
        let y = self.tab_title(tr("En ligne"), area, u, gfx);
        let fs = (u * 0.85).round();
        let (status, color) = match &state {
            ConnState::Online => {
                let o = &self.online;
                let me = if o.lobby().me.is_empty() {
                    tr("sans compte").to_string()
                } else {
                    o.lobby().me.clone()
                };
                let bot = if o.is_lichess() && o.lichess.bot {
                    tr(" (BOT)")
                } else {
                    ""
                };
                (format!("● {} · {me}{bot}", o.server.name()), GREEN)
            }
            ConnState::Connecting => (tr("Connexion…").to_string(), BRASS),
            ConnState::LoggingIn => (tr("Identification…").to_string(), BRASS),
            ConnState::Failed(_) => (tr("Échec").to_string(), RED),
            ConnState::Disconnected => (tr("Hors ligne").to_string(), MUTED),
        };
        let mut out = None;
        let sw_ = text_width(&status, &gfx.fonts.bold, fs);
        let mut sx = area.x + area.w - sw_;
        if state == ConnState::Online {
            let bw = text_width(tr("Déconnexion"), &gfx.fonts.regular, fs) + u * 1.2;
            let b = Rect::new(area.x + area.w - bw, area.y + u * 0.2, bw, u * 1.6);
            if button(b, tr("Déconnexion"), &gfx.fonts.regular, fs, false) {
                out = act(OA::Disconnect);
            }
            sx = b.x - sw_ - u * 0.5;
        }
        if sx > area.x + area.w * 0.45 {
            text(&status, sx, area.y + u * 1.3, &gfx.fonts.bold, fs, color);
        }
        let body = Rect::new(area.x, y - u * 0.6, area.w, area.y + area.h - y + u * 0.6);
        let a = if state == ConnState::Online {
            self.draw_online_session(body, u, gfx)
        } else {
            self.draw_online_login(body, u, gfx, &state)
        };
        a.or(out)
    }

    fn draw_online_login(
        &mut self,
        area: Rect,
        u: f32,
        gfx: &Gfx,
        state: &ConnState,
    ) -> Option<Action> {
        let mut out = None;
        let fs = (u * 0.9).round();
        let small = (u * 0.78).round();
        let mut y = area.y;
        let busy = matches!(state, ConnState::Connecting | ConnState::LoggingIn);
        // The server.
        let mut flow = Flow::new(area.x, y, area.w, u * 1.9, u * 0.4);
        for (label, sv) in [("Lichess", Server::Lichess), ("FICS", Server::Fics)] {
            let w = text_width(label, &gfx.fonts.regular, fs) + u * 2.0;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                fs,
                self.online.server == sv,
            ) && !busy
            {
                out = act(OA::SetServer(sv));
            }
        }
        y = flow.bottom() + u * 0.7;
        if !busy {
            let (h, a) = self.draw_profiles(Rect::new(area.x, y, area.w, 0.0), u, gfx);
            y += h;
            out = a.or(out);
            let li = self.online.is_lichess();
            let has = if li {
                !self.online.lichess_profiles.is_empty()
            } else {
                !self.online.fics_profiles.is_empty()
            };
            if has {
                // Accounts remembered: their buttons only, the login form
                // (token, password) folds away until "Ajouter un compte".
                let adding = self.online.adding_account;
                if let (ConnState::Failed(why), false) = (state, adding) {
                    for l in wrap(why, &gfx.fonts.bold, small, area.w) {
                        text(&l, area.x, y + small, &gfx.fonts.bold, small, RED);
                        y += small * 1.4;
                    }
                    y += u * 0.3;
                }
                let bh = u * 2.2;
                let half = (area.w - u * 0.5) / 2.0;
                if button(
                    Rect::new(area.x, y, half, bh),
                    if adding {
                        tr("Masquer")
                    } else {
                        tr("Ajouter un compte")
                    },
                    &gfx.fonts.regular,
                    small,
                    false,
                ) {
                    out = act(OA::AddAccount);
                }
                if button(
                    Rect::new(area.x + half + u * 0.5, y, half, bh),
                    if li {
                        tr("Sans compte")
                    } else {
                        tr("Jouer en invité")
                    },
                    &gfx.fonts.regular,
                    small,
                    false,
                ) {
                    out = act(OA::Guest);
                }
                y += bh + u * 0.9;
                if !adding {
                    return out;
                }
            }
        }
        if self.online.is_lichess() {
            return self
                .draw_lichess_login(
                    Rect::new(area.x, y, area.w, area.y + area.h - y),
                    u,
                    gfx,
                    state,
                )
                .or(out);
        }
        if let ConnState::Failed(why) = state {
            for l in wrap(why, &gfx.fonts.bold, fs, area.w) {
                text(&l, area.x, y + fs, &gfx.fonts.bold, fs, RED);
                y += fs * 1.4;
            }
            y += u * 0.3;
        }
        let fh = u * 2.2;
        text(
            tr("Pseudo"),
            area.x,
            y + fs,
            &gfx.fonts.regular,
            small,
            MUTED,
        );
        y += u * 1.3;
        let o = &mut self.online;
        o.user.draw(
            Rect::new(area.x, y, area.w, fh),
            tr("votre pseudo FICS"),
            &gfx.fonts.regular,
            fs,
        );
        y += fh + u * 0.6;
        text(
            tr("Mot de passe"),
            area.x,
            y + fs,
            &gfx.fonts.regular,
            small,
            MUTED,
        );
        y += u * 1.3;
        let enter = o.password.draw(
            Rect::new(area.x, y, area.w, fh),
            tr("laisser vide pour un pseudo non enregistré"),
            &gfx.fonts.regular,
            fs,
        );
        if enter && !busy {
            out = act(OA::Connect);
        }
        y += fh + u * 0.7;
        // Options.
        let mut flow = Flow::new(area.x, y, area.w, u * 1.9, u * 0.4);
        let remember = tr!(
            "Mémoriser ({store})",
            store = tr(credentials::PASSWORD_STORE)
        );
        let rw = text_width(&remember, &gfx.fonts.regular, small) + u * 1.6;
        if chip(
            flow.next(rw),
            &remember,
            &gfx.fonts.regular,
            small,
            o.remember,
        ) {
            o.remember = !o.remember;
        }
        let tw = text_width("Timeseal", &gfx.fonts.regular, small) + u * 1.6;
        if chip(
            flow.next(tw),
            "Timeseal",
            &gfx.fonts.regular,
            small,
            o.timeseal,
        ) {
            o.timeseal = !o.timeseal;
        }
        y = flow.bottom() + u * 0.8;
        let bh = u * 2.3;
        let half = (area.w - u * 0.5) / 2.0;
        if busy {
            if button(
                Rect::new(area.x, y, area.w, bh),
                tr("Annuler"),
                &gfx.fonts.regular,
                fs,
                false,
            ) {
                out = act(OA::Cancel);
            }
        } else {
            if button(
                Rect::new(area.x, y, half, bh),
                tr("Se connecter"),
                &gfx.fonts.bold,
                fs,
                true,
            ) {
                out = act(OA::Connect);
            }
            if button(
                Rect::new(area.x + half + u * 0.5, y, half, bh),
                tr("Jouer en invité"),
                &gfx.fonts.regular,
                fs,
                false,
            ) {
                out = act(OA::Guest);
            }
        }
        y += bh + u * 0.9;
        let notes = [
            tr("Serveur freechess.org, port 5000. Compte gratuit sur www.freechess.org (« Register »). En invité, les parties ne sont pas classées."),
            tr("Timeseal : la pendule ne vous compte pas le temps de transit sur le réseau (recommandé)."),
            tr("Le mot de passe n'est enregistré que si « Mémoriser » est coché, dans le stockage sécurisé du système, jamais dans un fichier du projet."),
        ];
        for n in notes {
            for l in wrap(n, &gfx.fonts.regular, small, area.w) {
                if y + small * 1.4 > area.y + area.h {
                    break;
                }
                text(&l, area.x, y + small, &gfx.fonts.regular, small, MUTED);
                y += small * 1.35;
            }
            y += small * 0.5;
        }
        out
    }

    fn draw_lichess_login(
        &mut self,
        area: Rect,
        u: f32,
        gfx: &Gfx,
        state: &ConnState,
    ) -> Option<Action> {
        let mut out = None;
        let fs = (u * 0.9).round();
        let small = (u * 0.78).round();
        let mut y = area.y;
        let busy = matches!(state, ConnState::Connecting | ConnState::LoggingIn);
        if let ConnState::Failed(why) = state {
            for l in wrap(why, &gfx.fonts.bold, fs, area.w) {
                text(&l, area.x, y + fs, &gfx.fonts.bold, fs, RED);
                y += fs * 1.4;
            }
            y += u * 0.3;
        }
        let bh = u * 2.3;
        let fh = u * 2.2;
        if busy {
            let msg = if *state == ConnState::Connecting {
                tr("Autorisez MyChess dans la page Lichess ouverte dans votre navigateur…")
            } else {
                tr("Connexion à Lichess…")
            };
            for l in wrap(msg, &gfx.fonts.regular, fs, area.w) {
                text(&l, area.x, y + fs, &gfx.fonts.regular, fs, BRASS);
                y += fs * 1.4;
            }
            y += u * 0.5;
            if button(
                Rect::new(area.x, y, area.w, bh),
                tr("Annuler"),
                &gfx.fonts.regular,
                fs,
                false,
            ) {
                out = act(OA::Cancel);
            }
            return out;
        }
        let o = &mut self.online;
        if lichess::OAUTH_AVAILABLE {
            if button(
                Rect::new(area.x, y, area.w, bh),
                tr("Connexion par le navigateur (lichess.org)"),
                &gfx.fonts.bold,
                fs,
                true,
            ) {
                out = act(OA::LichessOAuth);
            }
            y += bh + u * 0.8;
            text(
                tr("ou avec un jeton d'accès personnel"),
                area.x,
                y + small,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
        } else {
            text(
                tr("Jeton d'accès personnel Lichess"),
                area.x,
                y + small,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
        }
        y += u * 1.3;
        let enter = o.token.draw(
            Rect::new(area.x, y, area.w, fh),
            tr("lip_… (collez votre jeton)"),
            &gfx.fonts.regular,
            fs,
        );
        if enter {
            out = act(OA::Connect);
        }
        y += fh + u * 0.6;
        let mut flow = Flow::new(area.x, y, area.w, u * 1.9, u * 0.4);
        let remember = tr!(
            "Mémoriser le jeton ({store})",
            store = tr(credentials::PASSWORD_STORE)
        );
        let rw = text_width(&remember, &gfx.fonts.regular, small) + u * 1.6;
        if chip(
            flow.next(rw),
            &remember,
            &gfx.fonts.regular,
            small,
            o.lichess_remember,
        ) {
            o.lichess_remember = !o.lichess_remember;
        }
        y = flow.bottom() + u * 0.8;
        let third = (area.w - u * 1.0) / 3.0;
        if button(
            Rect::new(area.x, y, third, bh),
            tr("Avec le jeton"),
            &gfx.fonts.bold,
            small,
            !lichess::OAUTH_AVAILABLE,
        ) {
            out = act(OA::Connect);
        }
        if button(
            Rect::new(area.x + third + u * 0.5, y, third, bh),
            tr("Créer un jeton"),
            &gfx.fonts.regular,
            small,
            false,
        ) {
            out = act(OA::LichessTokenPage);
        }
        if button(
            Rect::new(area.x + 2.0 * (third + u * 0.5), y, third, bh),
            tr("Sans compte"),
            &gfx.fonts.regular,
            small,
            false,
        ) {
            out = act(OA::Guest);
        }
        y += bh + u * 0.9;
        let notes = [
            tr("Compte gratuit sur lichess.org. MyChess ne voit jamais votre mot de passe : il reçoit un jeton limité au jeu, aux défis et aux messages, que vous pouvez révoquer à tout moment dans les réglages Lichess."),
            tr("Vous jouez vous-même avec un compte normal (Board API). Pour que MyChess joue à votre place, il faut un compte BOT dédié (Bot API) : règle de Lichess."),
            tr("Sans compte : observer des parties (Lichess TV), consulter historiques et fiches."),
        ];
        for n in notes {
            for l in wrap(n, &gfx.fonts.regular, small, area.w) {
                if y + small * 1.4 > area.y + area.h {
                    break;
                }
                text(&l, area.x, y + small, &gfx.fonts.regular, small, MUTED);
                y += small * 1.35;
            }
            y += small * 0.5;
        }
        out
    }

    fn draw_online_session(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.8).round();
        // Page chips.
        let mut flow = Flow::new(area.x, area.y, area.w, u * 1.8, u * 0.3);
        for v in OnlineView::ALL {
            let label = match v {
                OnlineView::Seeks if self.online.is_lichess() => {
                    tr!("Défis ({n})", n = self.online.filtered_seeks().len())
                }
                OnlineView::Seeks => tr!("Offres ({n})", n = self.online.filtered_seeks().len()),
                OnlineView::Chat if self.online.lobby().unread_chat > 0 => {
                    tr!("Chat ({n})", n = self.online.lobby().unread_chat)
                }
                _ => v.label().to_string(),
            };
            let w = text_width(&label, &gfx.fonts.regular, small) + u * 1.3;
            if chip(
                flow.next(w),
                &label,
                &gfx.fonts.regular,
                small,
                self.online.view == v,
            ) {
                out = act(OA::View(v));
            }
        }
        let mut y = flow.bottom() + u * 0.6;
        // Back to the game when one is going on.
        if self.mode == Mode::Online && self.online.game.as_ref().is_some_and(|g| g.live()) {
            let r = Rect::new(area.x, y, area.w, u * 2.0);
            let label = tr!("Retour à la partie · {game}", game = self.online_title());
            if button(r, &label, &gfx.fonts.bold, small, true) {
                out = act(OA::ShowGame);
            }
            y += r.h + u * 0.5;
        }
        // Offers waiting for an answer.
        let (h, a) = self.draw_offer_cards(Rect::new(area.x, y, area.w, 0.0), u, gfx, 3);
        y += h;
        out = a.or(out);
        let content = Rect::new(area.x, y, area.w, area.y + area.h - y);
        let a = match self.online.view {
            OnlineView::Seeks => self.draw_seeks(content, u, gfx),
            OnlineView::Create => self.draw_create(content, u, gfx),
            OnlineView::Games => self.draw_games(content, u, gfx),
            OnlineView::History => self.draw_history(content, u, gfx),
            OnlineView::Chat => self.draw_chat(content, u, gfx),
            OnlineView::Console => self.draw_console(content, u, gfx),
        };
        a.or(out)
    }

    /// Cards for the pending offers (draw, takeback, challenges...), with
    /// their buttons. Returns the height used.
    pub fn draw_offer_cards(
        &self,
        at: Rect,
        u: f32,
        gfx: &Gfx,
        max: usize,
    ) -> (f32, Option<Action>) {
        let mut out = None;
        let small = (u * 0.8).round();
        let area = at;
        let mut y = at.y;
        let offers = self.online.pending_offers();
        for o in offers.iter().take(max) {
            let h = u * 2.2;
            let r = Rect::new(area.x, y, area.w, h);
            rounded_rect(r, u * 0.4, Color::new(0.85, 0.70, 0.42, 0.14));
            rounded_outline(r, u * 0.4, 1.0, BRASS_SOFT);
            let bw = u * 4.6;
            let nb = if o.from_me { 1.0 } else { 2.0 };
            let tw = area.w - nb * (bw + u * 0.3) - u * 0.8;
            let d = ellipsize(&o.describe(), &gfx.fonts.regular, small, tw);
            text(
                &d,
                r.x + u * 0.5,
                r.y + h * 0.64,
                &gfx.fonts.regular,
                small,
                IVORY,
            );
            let mut bx = r.x + r.w - u * 0.3 - bw;
            let br = |x: f32| Rect::new(x, r.y + u * 0.3, bw, h - u * 0.6);
            if o.from_me {
                if button(br(bx), tr("Retirer"), &gfx.fonts.regular, small, false) {
                    out = act(OA::WithdrawOffer(o.id));
                }
            } else {
                if button(br(bx), tr("Refuser"), &gfx.fonts.regular, small, false) {
                    out = act(OA::DeclineOffer(o.id));
                }
                bx -= bw + u * 0.3;
                if button(br(bx), tr("Accepter"), &gfx.fonts.bold, small, true) {
                    out = act(OA::AcceptOffer(o.id));
                }
            }
            y += h + u * 0.3;
        }
        (y - at.y, out)
    }

    fn draw_seeks(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.78).round();
        let o = &mut self.online;
        let li = o.is_lichess();
        // Filters.
        let mut flow = Flow::new(area.x, area.y, area.w, u * 1.7, u * 0.3);
        for (label, sp) in [
            (tr("Toutes"), Speed::All),
            (
                if li { tr("Bullet") } else { tr("Éclair") },
                Speed::Lightning,
            ),
            (tr("Blitz"), Speed::Blitz),
            (
                if li { tr("Rapides") } else { tr("Lentes") },
                Speed::Standard,
            ),
        ] {
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                small,
                o.speed == sp,
            ) {
                o.speed = sp;
            }
        }
        for (label, r) in [(tr("Classées"), Some(true)), (tr("Amicales"), Some(false))] {
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                small,
                o.rated_filter == r,
            ) {
                o.rated_filter = if o.rated_filter == r { None } else { r };
            }
        }
        for (label, on) in [
            (tr("Échecs classiques seuls"), o.standard_only),
            (
                if li {
                    tr("Sans BOT")
                } else {
                    tr("Sans ordinateurs")
                },
                o.hide_computers,
            ),
        ] {
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(flow.next(w), label, &gfx.fonts.regular, small, on) {
                if label.starts_with(tr("Échecs")) {
                    o.standard_only = !o.standard_only;
                } else {
                    o.hide_computers = !o.hide_computers;
                }
            }
        }
        let mut y = flow.bottom() + u * 0.4;
        let half = (area.w - u * 0.6) / 2.0;
        let sh_ = u * 1.7;
        o.min_rating = stepper(
            Rect::new(area.x, y, half, sh_),
            tr("Elo min"),
            o.min_rating,
            100,
            (0, o.max_rating),
            &o.min_rating.to_string(),
            gfx,
            u,
        );
        o.max_rating = stepper(
            Rect::new(area.x + half + u * 0.6, y, half, sh_),
            tr("max"),
            o.max_rating,
            100,
            (o.min_rating, 3500),
            &if o.max_rating >= 3500 {
                "∞".to_string()
            } else {
                o.max_rating.to_string()
            },
            gfx,
            u,
        );
        y += sh_ + u * 0.5;
        // The list.
        let seeks = o.filtered_seeks();
        let lh = u * 2.1;
        let bottom = area.y + area.h - u * 0.2;
        if seeks.is_empty() {
            let msg = if li && o.lichess.guest {
                tr("Connectez-vous avec un compte Lichess pour recevoir des défis et jouer.")
            } else if li && o.lichess.seeks.is_empty() {
                tr("Aucun défi reçu. Lichess ne publie pas la liste de ses offres : cherchez un adversaire, défiez un joueur ou l'IA dans « Créer ».")
            } else if o.lobby().seeks.is_empty() {
                tr("Aucune offre pour l'instant. Créez la vôtre dans « Créer ».")
            } else {
                tr("Aucune offre ne correspond aux filtres.")
            };
            for l in wrap(msg, &gfx.fonts.regular, small, area.w) {
                text(
                    &l,
                    area.x,
                    y + small * 1.2,
                    &gfx.fonts.regular,
                    small,
                    MUTED,
                );
                y += small * 1.4;
            }
            return out;
        }
        let fit = (((bottom - y) / lh).floor() as usize).max(1);
        let max_scroll = seeks.len().saturating_sub(fit);
        let list = Rect::new(area.x, y, area.w, bottom - y);
        if list.contains(mouse()) {
            let w = mouse_wheel().1;
            if w > 0.0 {
                o.list_scroll = o.list_scroll.saturating_sub(1);
            } else if w < 0.0 {
                o.list_scroll = (o.list_scroll + 1).min(max_scroll);
            }
        }
        o.list_scroll = o.list_scroll.min(max_scroll);
        let fs = (u * 0.85).round();
        for s in seeks.iter().skip(o.list_scroll).take(fit) {
            let r = Rect::new(area.x, y, area.w - u * 0.4, lh - u * 0.25);
            if list_row(r, u) {
                out = act(OA::AcceptSeek(s.id));
            }
            let mut name = s.name.clone();
            if !s.titles.is_empty() && s.titles != "U" {
                name = format!("{name} ({})", s.titles);
            }
            let tc = if s.base_min == 0 && s.inc_secs == 0 {
                "—".to_string()
            } else {
                format!("{}+{}", s.base_min, s.inc_secs)
            };
            let kind = if s.kind == GameType::Variant || (li && !s.kind_name.is_empty()) {
                s.kind_name.clone()
            } else {
                s.kind.label().to_string()
            };
            let color = match s.color {
                'W' => tr(" · blancs"),
                'B' => tr(" · noirs"),
                _ => "",
            };
            let right = format!(
                "{tc} · {} {kind}{color}",
                if s.rated {
                    tr("classée")
                } else {
                    tr("amicale")
                }
            );
            let rw = text_width(&right, &gfx.fonts.regular, small);
            let rating = rating_label(s.rating, s.rating_note);
            let rtw = u * 2.8;
            text(
                &rating,
                r.x + u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.bold,
                fs,
                BRASS,
            );
            let nw = r.w - rtw - rw - u * 1.6;
            let n = ellipsize(&name, &gfx.fonts.regular, fs, nw);
            text(
                &n,
                r.x + u * 0.4 + rtw,
                r.y + r.h * 0.66,
                &gfx.fonts.regular,
                fs,
                IVORY,
            );
            text(
                &right,
                r.x + r.w - rw - u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            y += lh;
        }
        out
    }

    fn draw_create(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.8).round();
        let o = &mut self.online;
        let li = o.is_lichess();
        let mut y = area.y;
        if li && o.lichess.guest {
            let msg = tr("Connectez-vous avec un compte Lichess (jeton ou navigateur) pour chercher un adversaire, défier un joueur ou l'IA.");
            for l in wrap(msg, &gfx.fonts.regular, small, area.w) {
                text(
                    &l,
                    area.x,
                    y + small * 1.2,
                    &gfx.fonts.regular,
                    small,
                    MUTED,
                );
                y += small * 1.4;
            }
            return out;
        }
        text(
            tr("Cadence"),
            area.x,
            y + small,
            &gfx.fonts.bold,
            small,
            IVORY,
        );
        y += u * 1.2;
        let mut flow = Flow::new(area.x, y, area.w, u * 1.7, u * 0.3);
        for (b, i) in [
            (1, 0),
            (2, 1),
            (3, 0),
            (3, 2),
            (5, 0),
            (5, 3),
            (10, 0),
            (15, 10),
            (30, 0),
        ] {
            let label = format!("{b}+{i}");
            let w = text_width(&label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(
                flow.next(w),
                &label,
                &gfx.fonts.regular,
                small,
                (o.seek_base, o.seek_inc) == (b, i),
            ) {
                (o.seek_base, o.seek_inc) = (b, i);
            }
        }
        y = flow.bottom() + u * 0.4;
        let half = (area.w - u * 0.6) / 2.0;
        let sh_ = u * 1.7;
        o.seek_base = stepper(
            Rect::new(area.x, y, half, sh_),
            tr("Minutes"),
            o.seek_base,
            1,
            (0, 120),
            &o.seek_base.to_string(),
            gfx,
            u,
        );
        o.seek_inc = stepper(
            Rect::new(area.x + half + u * 0.6, y, half, sh_),
            tr("Incrément"),
            o.seek_inc,
            1,
            (0, 60),
            &format!("{} s", o.seek_inc),
            gfx,
            u,
        );
        y += sh_ + u * 0.5;
        let mut flow = Flow::new(area.x, y, area.w, u * 1.7, u * 0.3);
        let guest = o.lobby().guest;
        for (label, rated) in [(tr("Amicale"), false), (tr("Classée"), true)] {
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                small,
                o.seek_rated == rated,
            ) && !(rated && guest)
            {
                o.seek_rated = rated;
            }
        }
        if guest {
            o.seek_rated = false;
        }
        for (label, c) in [
            (tr("Couleur au hasard"), None),
            (tr("Blancs"), Some(Side::White)),
            (tr("Noirs"), Some(Side::Black)),
        ] {
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.2;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                small,
                o.seek_color == c,
            ) {
                o.seek_color = c;
            }
        }
        y = flow.bottom() + u * 0.4;
        o.seek_min = stepper(
            Rect::new(area.x, y, half, sh_),
            tr("Adv. Elo min"),
            o.seek_min,
            100,
            (0, o.seek_max.min(9999)),
            &o.seek_min.to_string(),
            gfx,
            u,
        );
        let max_label = if o.seek_max >= 9999 {
            "∞".to_string()
        } else {
            o.seek_max.to_string()
        };
        let m = stepper(
            Rect::new(area.x + half + u * 0.6, y, half, sh_),
            tr("max"),
            o.seek_max.min(3500),
            100,
            (o.seek_min, 3500),
            &max_label,
            gfx,
            u,
        );
        o.seek_max = if m >= 3500 { 9999 } else { m };
        y += sh_ + u * 0.6;
        let bh = u * 2.2;
        let wide = (area.w - u * 0.5) * 0.6;
        let bot = li && o.lichess.bot;
        if !bot {
            let seeking = li && o.lichess.seeking();
            if button(
                Rect::new(area.x, y, wide, bh),
                if !li {
                    tr("Publier l'offre")
                } else if seeking {
                    tr("Recherche en cours…")
                } else {
                    tr("Chercher un adversaire")
                },
                &gfx.fonts.bold,
                small,
                true,
            ) {
                out = act(OA::Seek);
            }
            if button(
                Rect::new(area.x + wide + u * 0.5, y, area.w - wide - u * 0.5, bh),
                if li {
                    tr("Annuler la recherche")
                } else {
                    tr("Retirer mes offres")
                },
                &gfx.fonts.regular,
                small,
                false,
            ) {
                out = act(OA::Unseek);
            }
            y += bh + u * 0.7;
        }
        // Challenge a player.
        text(
            tr("Défier un joueur (mêmes réglages)"),
            area.x,
            y + small,
            &gfx.fonts.bold,
            small,
            IVORY,
        );
        y += u * 1.3;
        let bw = u * 5.0;
        let enter = o.challenge.draw(
            Rect::new(area.x, y, area.w - bw - u * 0.4, bh),
            tr("pseudo"),
            &gfx.fonts.regular,
            small,
        );
        if button(
            Rect::new(area.x + area.w - bw, y, bw, bh),
            tr("Défier"),
            &gfx.fonts.regular,
            small,
            false,
        ) || enter
        {
            out = act(OA::Challenge);
        }
        y += bh + u * 0.7;
        if li {
            // Lichess's own AI.
            o.ai_level = stepper(
                Rect::new(area.x, y, area.w * 0.55, bh * 0.8),
                tr("IA Lichess niveau"),
                o.ai_level,
                1,
                (1, 8),
                &o.ai_level.to_string(),
                gfx,
                u,
            );
            let bx = area.x + area.w * 0.55 + u * 0.5;
            if button(
                Rect::new(bx, y, area.x + area.w - bx, bh * 0.8),
                tr("Défier l'IA"),
                &gfx.fonts.regular,
                small,
                false,
            ) {
                out = act(OA::ChallengeAi);
            }
            y += bh * 0.8 + u * 0.7;
        }
        // MyChess plays the account.
        let label = tr("MyChess joue pour moi");
        let w = text_width(label, &gfx.fonts.regular, small) + u * 1.4;
        if chip(
            Rect::new(area.x, y, w, u * 1.8),
            label,
            &gfx.fonts.regular,
            small,
            o.engine,
        ) {
            out = act(OA::ToggleEngine);
        }
        if li && !bot {
            let label = if o.bot_confirm.is_some_and(|t| get_time() - t < 6.0) {
                "Confirmer : BOT"
            } else {
                tr("Passer en BOT…")
            };
            let bw = text_width(label, &gfx.fonts.regular, small) + u * 1.6;
            let mut bx = area.x + w + u * 0.5;
            if bx + bw > area.x + area.w {
                y += u * 2.2;
                bx = area.x;
            }
            if button(
                Rect::new(bx, y, bw, u * 1.8),
                label,
                &gfx.fonts.regular,
                small,
                false,
            ) {
                out = act(OA::UpgradeBot);
            }
        }
        y += u * 2.2;
        let note = if bot {
            tr("Compte BOT : MyChess joue vos parties (Bot API). Un BOT ne cherche pas d'adversaire : il défie des joueurs ou accepte leurs défis. Pas de reprise de coup.")
        } else if li {
            tr("Règle Lichess : un programme ne joue que sur un compte BOT. « Passer ce compte en BOT » est irréversible et réservé à un compte qui n'a jamais joué : créez un compte dédié. Sur votre compte, jouez vous-même.")
        } else {
            tr("Règle FICS : un programme ne doit jouer que sur un compte « ordinateur » (titre C), demandé aux administrateurs (help computers). Sur un compte normal, jouez vous-même.")
        };
        for l in wrap(note, &gfx.fonts.regular, small * 0.92, area.w) {
            if y + small * 1.3 > area.y + area.h {
                break;
            }
            text(
                &l,
                area.x,
                y + small,
                &gfx.fonts.regular,
                small * 0.92,
                MUTED,
            );
            y += small * 1.3;
        }
        out
    }

    fn draw_games(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.8).round();
        let o = &mut self.online;
        let li = o.is_lichess();
        let bh = u * 2.0;
        let bw = u * 5.4;
        let mut y = area.y;
        if button(
            Rect::new(area.x + area.w - bw, y, bw, bh),
            if o.lobby().games_loading {
                tr("Chargement…")
            } else {
                tr("Actualiser")
            },
            &gfx.fonts.regular,
            small,
            false,
        ) {
            out = act(OA::RefreshGames);
        }
        let ow = u * 4.6;
        let enter = o.who.draw(
            Rect::new(area.x, y, area.w - bw - ow - u * 0.8, bh),
            tr("observer un joueur"),
            &gfx.fonts.regular,
            small,
        );
        if button(
            Rect::new(area.x + area.w - bw - ow - u * 0.4, y, ow, bh),
            tr("Observer"),
            &gfx.fonts.regular,
            small,
            false,
        ) || enter
        {
            out = act(OA::ObservePlayer);
        }
        y += bh + u * 0.5;
        let games: Vec<_> = o
            .lobby()
            .games
            .iter()
            .filter(|g| !o.standard_only || g.kind != GameType::Variant)
            .cloned()
            .collect();
        let lh = u * 2.1;
        let bottom = area.y + area.h;
        if games.is_empty() {
            text(
                if o.lobby().games_loading {
                    tr("Chargement de la liste…")
                } else {
                    tr("Aucune partie à afficher.")
                },
                area.x,
                y + small * 1.2,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            return out;
        }
        let fit = (((bottom - y) / lh).floor() as usize).max(1);
        let max_scroll = games.len().saturating_sub(fit);
        if Rect::new(area.x, y, area.w, bottom - y).contains(mouse()) {
            let w = mouse_wheel().1;
            if w > 0.0 {
                o.list_scroll = o.list_scroll.saturating_sub(2);
            } else if w < 0.0 {
                o.list_scroll = (o.list_scroll + 2).min(max_scroll);
            }
        }
        o.list_scroll = o.list_scroll.min(max_scroll);
        for g in games.iter().skip(o.list_scroll).take(fit) {
            let r = Rect::new(area.x, y, area.w - u * 0.4, lh - u * 0.25);
            if list_row(r, u) {
                out = act(OA::Observe(g.id));
            }
            let left = if g.black.is_empty() {
                format!("{} {}", g.white, g.white_rating)
            } else {
                format!(
                    "{} {} – {} {}",
                    g.white, g.white_rating, g.black, g.black_rating
                )
            };
            let right = if li {
                format!(
                    "{}{}",
                    g.status,
                    if g.rated { tr(" · classée") } else { "" }
                )
            } else if g.examined {
                tr("analyse").to_string()
            } else {
                format!(
                    "{}+{} {}{}",
                    g.base_min,
                    g.inc_secs,
                    g.kind.label(),
                    if g.rated { tr(" classée") } else { "" }
                )
            };
            let rw = text_width(&right, &gfx.fonts.regular, small);
            let l = ellipsize(&left, &gfx.fonts.regular, small, r.w - rw - u * 1.4);
            text(
                &l,
                r.x + u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.regular,
                small,
                IVORY,
            );
            text(
                &right,
                r.x + r.w - rw - u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            y += lh;
        }
        out
    }

    fn draw_history(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.8).round();
        let o = &mut self.online;
        let li = o.is_lichess();
        let bh = u * 2.0;
        let mut y = area.y;
        let enter = o.who.draw(
            Rect::new(area.x, y, area.w * 0.4, bh),
            tr("pseudo (vous)"),
            &gfx.fonts.regular,
            small,
        );
        if enter {
            out = act(OA::LoadHistory(o.history_kind));
        }
        let mut flow = Flow::new(
            area.x + area.w * 0.4 + u * 0.4,
            y + (bh - u * 1.7) / 2.0,
            area.w * 0.6 - u * 0.4,
            u * 1.7,
            u * 0.3,
        );
        for (label, k) in [
            (tr("Historique"), HistoryKind::History),
            (tr("Journal"), HistoryKind::Journal),
            (tr("Fiche"), HistoryKind::Finger),
        ] {
            if li && k == HistoryKind::Journal {
                continue;
            }
            let w = text_width(label, &gfx.fonts.regular, small) + u * 1.1;
            if chip(
                flow.next(w),
                label,
                &gfx.fonts.regular,
                small,
                o.history_kind == k,
            ) {
                out = act(OA::LoadHistory(k));
            }
        }
        y = flow.bottom().max(y + bh) + u * 0.5;
        let bottom = area.y + area.h;
        if o.history_kind == HistoryKind::Finger {
            let lines: Vec<(String, Color)> = match &o.lobby().finger {
                Some((_, t)) => t.lines().map(|l| (l.to_string(), IVORY)).collect(),
                None => vec![(tr("Chargement…").to_string(), MUTED)],
            };
            let mut scroll = o.log_scroll;
            // The card reads from the top: scroll counts from its end.
            draw_log(
                &lines,
                Rect::new(area.x, y, area.w, bottom - y),
                small * 0.95,
                &gfx.fonts.regular,
                &mut scroll,
            );
            o.log_scroll = scroll;
            return out;
        }
        let Some((who, _, entries)) = o.lobby().history.clone() else {
            text(
                if o.lobby().history_loading || !li {
                    tr("Chargement…")
                } else {
                    tr("Entrez un pseudo Lichess")
                },
                area.x,
                y + small * 1.2,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            return out;
        };
        let head = if o.history_kind == HistoryKind::Journal {
            tr!("Journal de {who} · touchez une partie pour l'analyser", who)
        } else {
            tr!(
                "Historique de {who} · touchez une partie pour l'analyser",
                who
            )
        };
        let hs = fit_size(&head, &gfx.fonts.regular, small, area.w).max(small * 0.8);
        text(&head, area.x, y + small, &gfx.fonts.regular, hs, MUTED);
        y += u * 1.3;
        if entries.is_empty() {
            text(
                tr("Aucune partie."),
                area.x,
                y + small * 1.2,
                &gfx.fonts.regular,
                small,
                MUTED,
            );
            return out;
        }
        let lh = u * 2.1;
        let fit = (((bottom - y) / lh).floor() as usize).max(1);
        let max_scroll = entries.len().saturating_sub(fit);
        if Rect::new(area.x, y, area.w, bottom - y).contains(mouse()) {
            let w = mouse_wheel().1;
            if w > 0.0 {
                o.list_scroll = o.list_scroll.saturating_sub(1);
            } else if w < 0.0 {
                o.list_scroll = (o.list_scroll + 1).min(max_scroll);
            }
        }
        // Most recent first.
        let order: Vec<usize> = (0..entries.len()).rev().collect();
        o.list_scroll = o.list_scroll.min(max_scroll);
        let ex_w = if li { 0.0 } else { u * 4.4 };
        // "Analyser": keeps the game in "Parties" with its analysis.
        let an_w = u * 4.4;
        for &i in order.iter().skip(o.list_scroll).take(fit) {
            let e = &entries[i];
            let r = Rect::new(
                area.x,
                y,
                area.w - u * 0.4 - ex_w - an_w - u * 0.6,
                lh - u * 0.25,
            );
            if button(
                Rect::new(area.x + area.w - u * 0.4 - an_w, r.y, an_w, r.h),
                tr("Analyser"),
                &gfx.fonts.regular,
                small * 0.9,
                false,
            ) {
                out = act(OA::AnalyseGame(i));
            }
            if list_row(r, u) {
                out = act(OA::LoadGame(i));
            }
            if !li
                && button(
                    Rect::new(r.x + r.w + u * 0.3, r.y, ex_w, r.h),
                    tr("Examiner"),
                    &gfx.fonts.regular,
                    small * 0.9,
                    false,
                )
            {
                out = act(OA::Examine(i));
            }
            let (res, rc) = match e.result.as_str() {
                "+" => (tr("Gain"), GREEN),
                "-" => (tr("Perte"), RED),
                "=" => (tr("Nulle"), MUTED),
                "*" => (tr("Annulée"), MUTED),
                other => (other, IVORY),
            };
            text(
                res,
                r.x + u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.bold,
                small,
                rc,
            );

            let left = if o.history_kind == HistoryKind::Journal {
                e.opponent.clone()
            } else {
                format!("{} {}", e.opponent, e.opp_rating)
            };
            let right = format!(
                "{}{}+{} {}{}",
                if li && e.date.len() == 10 {
                    // "2026-12-10" → "10/12"
                    format!("{}/{} · ", &e.date[8..10], &e.date[5..7])
                } else {
                    String::new()
                },
                e.base_min,
                e.inc_secs,
                kind_label(e.kind, li),
                match e.end_label() {
                    "" => String::new(),
                    l => format!(" · {l}"),
                }
            );
            let rw = text_width(&right, &gfx.fonts.regular, small * 0.9);
            let lx = r.x + u * 3.4;
            let l = ellipsize(
                &left,
                &gfx.fonts.regular,
                small,
                r.x + r.w - rw - u * 0.8 - lx,
            );
            text(&l, lx, r.y + r.h * 0.66, &gfx.fonts.regular, small, IVORY);
            text(
                &right,
                r.x + r.w - rw - u * 0.4,
                r.y + r.h * 0.66,
                &gfx.fonts.regular,
                small * 0.9,
                MUTED,
            );
            y += lh;
        }
        out
    }

    fn draw_chat(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.8).round();
        let o = &mut self.online;
        let li = o.is_lichess();
        o.lobby_mut().unread_chat = 0;
        let bh = u * 2.1;
        let input_y = area.y + area.h - bh;
        let to_w = area.w * 0.3;
        o.chat_to.draw(
            Rect::new(area.x, input_y, to_w, bh),
            if li {
                tr("à : pseudo (message)")
            } else {
                tr("à : pseudo, n° canal")
            },
            &gfx.fonts.regular,
            small,
        );
        let enter = o.chat_input.draw(
            Rect::new(
                area.x + to_w + u * 0.3,
                input_y,
                area.w - to_w - u * 0.3,
                bh,
            ),
            if o.chat_to.text.trim().is_empty() {
                if li {
                    tr("message à l'adversaire (chat de la partie)")
                } else {
                    tr("message à l'adversaire (say)")
                }
            } else {
                "message"
            },
            &gfx.fonts.regular,
            small,
        );
        if enter {
            out = act(OA::SendChat);
        }
        // Quick addressees: the opponent, the last people who wrote.
        let mut flow = Flow::new(area.x, input_y - u * 2.0, area.w, u * 1.6, u * 0.3);
        let mut targets: Vec<String> = Vec::new();
        for m in o.lobby().chat.iter().rev() {
            if !m.reply_to.is_empty() && m.kind != "me" && !targets.contains(&m.reply_to) {
                targets.push(m.reply_to.clone());
            }
            if targets.len() >= 4 {
                break;
            }
        }
        let mut quick: Vec<(String, String)> = vec![(tr("Adversaire").into(), String::new())];
        quick.extend(targets.into_iter().map(|t| {
            let label = if t.chars().all(|c| c.is_ascii_digit()) {
                tr!("Canal {t}", t)
            } else {
                t.clone()
            };
            (label, t)
        }));
        for (label, t) in quick {
            let w = text_width(&label, &gfx.fonts.regular, small * 0.9) + u * 1.1;
            let r = flow.next(w);
            if r.y > input_y - u * 2.0 + 0.5 {
                break;
            }
            if chip(
                r,
                &label,
                &gfx.fonts.regular,
                small * 0.9,
                o.chat_to.text.trim() == t,
            ) {
                o.chat_to.text = t;
            }
        }
        let lines: Vec<(String, Color)> = if o.lobby().chat.is_empty() {
            vec![(
                if li {
                    tr("Le chat de vos parties Lichess s'affiche ici. Un pseudo dans « à » envoie un message privé (lu sur lichess.org).")
                } else {
                    tr("Les messages reçus s'affichent ici : « tell » privés, canaux (+channel 53 dans la console), et ce que dit votre adversaire.")
                }
                .to_string(),
                MUTED,
            )]
        } else {
            o.lobby()
                .chat
                .iter()
                .map(|m| {
                    let (s, c) = match m.kind.as_str() {
                        "me" => (
                            tr!(
                                "vous → {to} : {text}",
                                to = if m.reply_to.is_empty() {
                                    tr("adversaire")
                                } else {
                                    &m.reply_to
                                },
                                text = m.text
                            ),
                            MUTED,
                        ),
                        "tell" => (format!("{} : {}", m.from, m.text), BRASS),
                        "say" => (
                            tr!("{from} (partie) : {text}", from = m.from, text = m.text),
                            BRASS,
                        ),
                        k => (format!("[{k}] {} : {}", m.from, m.text), IVORY),
                    };
                    (s, c)
                })
                .collect()
        };
        let log = Rect::new(area.x, area.y, area.w, input_y - u * 2.3 - area.y);
        let mut scroll = o.log_scroll;
        draw_log(&lines, log, small, &gfx.fonts.regular, &mut scroll);
        o.log_scroll = scroll;
        out
    }

    fn draw_console(&mut self, area: Rect, u: f32, gfx: &Gfx) -> Option<Action> {
        let mut out = None;
        let small = (u * 0.75).round();
        let o = &mut self.online;
        let bh = u * 2.1;
        let input_y = area.y + area.h - bh;
        let enter = o.console_input.draw(
            Rect::new(area.x, input_y, area.w, bh),
            if o.is_lichess() {
                "API Lichess : GET /api/user/pseudo · POST /api/… a=1&b=2"
            } else {
                tr("commande FICS (help, who, finger, +channel 53, examine…)")
            },
            &gfx.fonts.regular,
            small,
        );
        if enter {
            out = act(OA::SendCommand);
        }
        let lines: Vec<(String, Color)> = o
            .lobby()
            .console
            .iter()
            .map(|l| {
                let c = if l.starts_with("> ") { BRASS } else { IVORY };
                (l.clone(), c)
            })
            .collect();
        let log = Rect::new(area.x, area.y, area.w, input_y - u * 0.4 - area.y);
        let mut scroll = o.log_scroll;
        draw_log(&lines, log, small, &gfx.fonts.regular, &mut scroll);
        o.log_scroll = scroll;
        out
    }
}
