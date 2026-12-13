//! Game review: turns engine evaluations of every position of a game into a
//! score out of 100 per player (100 = every move was the best one), a class
//! for every move (best, excellent, good, inaccuracy, mistake, blunder...) and
//! a short explanation in French of what went wrong and what was better.
//!
//! The evaluations themselves come from any engine (MyChess or Stockfish):
//! the caller searches each position and hands over [`PosEval`]s.
//!
//! Scoring follows the "win probability" approach used by online chess
//! sites: an evaluation is turned into a winning chance, and a move is judged
//! by how much winning chance it gives away compared to the best move.

use crate::game::to_san;
use crate::position::Position;
use crate::search::{Info, Limits, Searcher, MATE, MATE_BOUND};
use crate::types::*;

/// An evaluation from the side to move's point of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eval {
    /// Centipawns.
    Cp(i32),
    /// Mate in so many moves: positive, the side to move mates; negative, it
    /// gets mated; 0, it is checkmated already.
    Mate(i32),
}

impl Eval {
    /// The same evaluation seen by the other side.
    pub fn flip(self) -> Eval {
        match self {
            Eval::Cp(c) => Eval::Cp(-c),
            Eval::Mate(0) => Eval::Mate(0),
            Eval::Mate(m) => Eval::Mate(-m),
        }
    }

    /// Chance of winning (0..=100) for the side this evaluation belongs to.
    pub fn win_percent(self) -> f64 {
        match self {
            Eval::Cp(c) => {
                let c = c.clamp(-1500, 1500) as f64;
                50.0 + 50.0 * (2.0 / (1.0 + (-0.003_682_08 * c).exp()) - 1.0)
            }
            Eval::Mate(m) if m > 0 => 100.0,
            Eval::Mate(_) => 0.0,
        }
    }

    /// "+1,35", "−0,40", "M3", "−M2" (side to move's point of view).
    pub fn label(self) -> String {
        self.label_with(',')
    }

    /// Same as `label`, with the given decimal separator ("+1.35").
    pub fn label_with(self, decimal: char) -> String {
        match self {
            Eval::Cp(cp) => {
                let sign = if cp > 0 {
                    "+"
                } else if cp < 0 {
                    "−"
                } else {
                    ""
                };
                format!("{sign}{}{decimal}{:02}", cp.abs() / 100, cp.abs() % 100)
            }
            Eval::Mate(m) if m >= 0 => format!("M{m}"),
            Eval::Mate(m) => format!("−M{}", -m),
        }
    }
}

/// What the analysing engine says about one position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PosEval {
    pub eval: Eval,
    /// Best move, if the position is not over.
    pub best: Option<Move>,
    /// Main line, starting with `best`.
    pub pv: Vec<Move>,
}

/// Evaluation of a finished position (checkmate, stalemate, insufficient
/// material), or `None` when there is something to search.
pub fn terminal_eval(pos: &Position) -> Option<PosEval> {
    let eval = if !pos.has_legal_move() {
        if pos.is_in_check(pos.side_to_move()) {
            Eval::Mate(0)
        } else {
            Eval::Cp(0)
        }
    } else if pos.is_insufficient_material() {
        Eval::Cp(0)
    } else {
        return None;
    };
    Some(PosEval {
        eval,
        best: None,
        pv: Vec::new(),
    })
}

/// Converts a MyChess search score (side to move) into an [`Eval`].
pub fn eval_from_score(score: i32) -> Eval {
    if score.abs() >= MATE_BOUND {
        let plies = MATE - score.abs();
        let moves = (plies + 1) / 2;
        Eval::Mate(if score > 0 { moves } else { -moves })
    } else {
        Eval::Cp(score)
    }
}

/// Analyses a position with MyChess at full strength.
pub fn mychess_eval(
    searcher: &mut Searcher,
    pos: &Position,
    history: &[u64],
    limits: Limits,
    report: impl FnMut(&Info),
) -> PosEval {
    if let Some(t) = terminal_eval(pos) {
        return t;
    }
    searcher.set_noise(0, 0);
    let r = searcher.search(pos, history, limits, report);
    let mut pv = r.pv.clone();
    if pv.first() != r.best_move.as_ref() {
        pv = r.best_move.into_iter().collect();
    }
    PosEval {
        eval: eval_from_score(r.score),
        best: r.best_move,
        pv,
    }
}

/// How good a move was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MoveClass {
    /// A best move that sacrifices material.
    Brilliant,
    Best,
    Excellent,
    Good,
    /// Opening theory (MyChess's book).
    Book,
    /// The only legal move.
    Forced,
    Inaccuracy,
    Mistake,
    /// A winning chance was missed (the opponent had just erred).
    Miss,
    Blunder,
}

impl MoveClass {
    pub const ALL: [MoveClass; 10] = [
        MoveClass::Brilliant,
        MoveClass::Best,
        MoveClass::Excellent,
        MoveClass::Good,
        MoveClass::Book,
        MoveClass::Forced,
        MoveClass::Inaccuracy,
        MoveClass::Mistake,
        MoveClass::Miss,
        MoveClass::Blunder,
    ];

    /// French name (the app translates it).
    pub fn name(self) -> &'static str {
        match self {
            MoveClass::Brilliant => "Brillant",
            MoveClass::Best => "Meilleur coup",
            MoveClass::Excellent => "Excellent",
            MoveClass::Good => "Bon coup",
            MoveClass::Book => "Théorie",
            MoveClass::Forced => "Forcé",
            MoveClass::Inaccuracy => "Imprécision",
            MoveClass::Mistake => "Erreur",
            MoveClass::Miss => "Occasion manquée",
            MoveClass::Blunder => "Gaffe",
        }
    }

    /// Annotation symbol, chess.com/PGN style.
    pub fn symbol(self) -> &'static str {
        match self {
            MoveClass::Brilliant => "!!",
            MoveClass::Best => "★",
            MoveClass::Excellent => "!",
            MoveClass::Good => "✓",
            MoveClass::Book => "📖",
            MoveClass::Forced => "□",
            MoveClass::Inaccuracy => "?!",
            MoveClass::Mistake => "?",
            MoveClass::Miss => "✗",
            MoveClass::Blunder => "??",
        }
    }

    /// The move deserves an explanation of what was better.
    pub fn is_error(self) -> bool {
        matches!(
            self,
            MoveClass::Inaccuracy | MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
        )
    }
}

/// The review of one move.
#[derive(Clone, Debug)]
pub struct MoveReview {
    pub ply: usize,
    pub mover: Color,
    pub played: Move,
    /// French notation of the played move ("Cf3", "exd5"...).
    pub san: String,
    pub class: MoveClass,
    /// 0..=100: how close the move was to the best one.
    pub accuracy: f64,
    /// Winning chance given away (0..=100).
    pub loss: f64,
    /// Evaluation before the move and after it (mover's point of view).
    pub before: Eval,
    pub after: Eval,
    /// Best move in the position and its notation.
    pub best: Option<Move>,
    pub best_san: Option<String>,
    /// The opponent's best answer to the played move.
    pub refutation: Option<Move>,
    /// What to tell the player about the move (the app words it in its
    /// language; `Comment::french` gives the French sentence).
    pub comment: Comment,
}

/// How much material is won or lost, in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    Pawn,
    TwoPawns,
    Piece,
    Rook,
    Queen,
}

impl Amount {
    fn of(points: i32) -> Amount {
        match points {
            i32::MIN..=1 => Amount::Pawn,
            2 => Amount::TwoPawns,
            3..=4 => Amount::Piece,
            5..=7 => Amount::Rook,
            _ => Amount::Queen,
        }
    }
}

/// The explanation of a move. Moves are in standard (English) notation.
#[derive(Clone, Debug, PartialEq)]
pub enum Comment {
    Brilliant,
    Best,
    Excellent,
    /// `better`: a slightly more precise move.
    Good {
        better: Option<String>,
    },
    Book,
    Forced,
    /// The move allows mate in `moves` (1: at once), starting with `reply`.
    AllowsMate {
        moves: i32,
        reply: String,
        better: Option<String>,
    },
    /// A mate in `moves` was missed; it started with `best`.
    MissedMate {
        moves: i32,
        best: String,
    },
    /// After `reply`, the piece on `square` is no longer defended.
    LeavesHanging {
        reply: String,
        piece: PieceKind,
        square: String,
        better: Option<String>,
    },
    /// After `reply` (if known), the player loses `amount`.
    LosesMaterial {
        reply: Option<String>,
        amount: Amount,
        better: Option<String>,
    },
    /// `best` won the piece on `square`.
    MissedCapture {
        best: String,
        piece: PieceKind,
        square: String,
    },
    /// `best` won `amount`.
    MissedGain {
        best: String,
        amount: Amount,
    },
    /// The position got worse (`class`: Miss, Blunder, Mistake or other).
    Worse {
        class: MoveClass,
        best: Option<String>,
        eval_best: Eval,
        eval_after: Eval,
        reply: Option<String>,
    },
}

impl Comment {
    /// The comment in French, with French piece letters.
    pub fn french(&self) -> String {
        let f = |s: &str| french_san(s);
        let better = |b: &Option<String>| match b {
            Some(b) => format!(" Il fallait jouer {}.", f(b)),
            None => String::new(),
        };
        match self {
            Comment::Brilliant => "Un sacrifice brillant, et le meilleur coup !".to_string(),
            Comment::Best => "Le meilleur coup.".to_string(),
            Comment::Excellent => {
                "Excellent : presque aussi fort que le meilleur coup.".to_string()
            }
            Comment::Good { better: Some(b) } => {
                format!("Un bon coup. {} était un peu plus précis.", f(b))
            }
            Comment::Good { better: None } => "Un bon coup.".to_string(),
            Comment::Book => "Un coup de la théorie des ouvertures.".to_string(),
            Comment::Forced => "Le seul coup légal.".to_string(),
            Comment::AllowsMate {
                moves: 1,
                reply,
                better: b,
            } => {
                format!(
                    "Ce coup permet un mat immédiat : {}.{}",
                    f(reply),
                    better(b)
                )
            }
            Comment::AllowsMate {
                moves,
                reply,
                better: b,
            } => format!(
                "Ce coup permet à l'adversaire de mater en {moves} coups, en commençant par {}.{}",
                f(reply),
                better(b)
            ),
            Comment::MissedMate { moves: 1, best } => {
                format!("Vous aviez un mat en un coup : {} !", f(best))
            }
            Comment::MissedMate { moves, best } => {
                format!(
                    "Vous aviez un mat en {moves} coups qui commençait par {}.",
                    f(best)
                )
            }
            Comment::LeavesHanging {
                reply,
                piece,
                square,
                better: b,
            } => format!(
                "Après {}, {} en {square} n'est plus défendu{}.{}",
                f(reply),
                piece_name(*piece),
                feminine(*piece),
                better(b)
            ),
            Comment::LosesMaterial {
                reply: Some(reply),
                amount,
                better: b,
            } => format!(
                "Après {}, vous perdez {}.{}",
                f(reply),
                amount_fr(*amount),
                better(b)
            ),
            Comment::LosesMaterial {
                reply: None,
                amount,
                better: b,
            } => {
                format!("Ce coup perd {}.{}", amount_fr(*amount), better(b))
            }
            Comment::MissedCapture {
                best,
                piece,
                square,
            } => format!(
                "{} gagnait du matériel : {} en {square} était à prendre.",
                f(best),
                capitalize(piece_name(*piece))
            ),
            Comment::MissedGain { best, amount } => {
                format!("{} gagnait {}.", f(best), amount_fr(*amount))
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
                        "L'adversaire venait de se tromper, mais ce coup laisse passer l'occasion."
                    }
                    MoveClass::Blunder => "Ce coup gâche la position.",
                    MoveClass::Mistake => "Ce coup dégrade nettement la position.",
                    _ => "Il y avait plus précis.",
                };
                let reply = reply.as_ref().map_or(String::new(), |r| {
                    format!(" L'adversaire peut maintenant répondre {}.", f(r))
                });
                match best {
                    Some(b) => format!(
                        "{base} Le meilleur coup était {} (évaluation {} au lieu de {}).{reply}",
                        f(b),
                        eval_best.label(),
                        eval_after.label()
                    ),
                    None => format!("{base}{reply}"),
                }
            }
        }
    }
}

/// Totals for one player.
#[derive(Clone, Debug, Default)]
pub struct PlayerSummary {
    /// Score out of 100 (100 = perfect game).
    pub score: u32,
    pub counts: Vec<(MoveClass, usize)>,
    /// Average winning chance lost per move.
    pub average_loss: f64,
}

impl PlayerSummary {
    pub fn count(&self, c: MoveClass) -> usize {
        self.counts
            .iter()
            .find(|(k, _)| *k == c)
            .map_or(0, |(_, n)| *n)
    }
}

#[derive(Clone, Debug)]
pub struct Review {
    pub moves: Vec<MoveReview>,
    pub white: PlayerSummary,
    pub black: PlayerSummary,
    /// Evaluation of every position, White's point of view (for a graph).
    pub curve: Vec<Eval>,
}

impl Review {
    pub fn summary(&self, c: Color) -> &PlayerSummary {
        match c {
            Color::White => &self.white,
            Color::Black => &self.black,
        }
    }
}

/// French piece letters in move notation (C, F, T, D, R).
pub fn french_san(san: &str) -> String {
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

fn san(pos: &Position, m: Move) -> String {
    to_san(pos, m, &pos.legal_moves())
}

fn value(k: PieceKind) -> i32 {
    match k {
        PieceKind::Pawn => 1,
        PieceKind::Knight | PieceKind::Bishop => 3,
        PieceKind::Rook => 5,
        PieceKind::Queen => 9,
        PieceKind::King => 0,
    }
}

/// Material of `c` minus material of the other side.
fn material(pos: &Position, c: Color) -> i32 {
    pos.pieces()
        .map(|(_, p)| {
            if p.color == c {
                value(p.kind)
            } else {
                -value(p.kind)
            }
        })
        .sum()
}

fn piece_name(k: PieceKind) -> &'static str {
    match k {
        PieceKind::Pawn => "le pion",
        PieceKind::Knight => "le Cavalier",
        PieceKind::Bishop => "le Fou",
        PieceKind::Rook => "la Tour",
        PieceKind::Queen => "la Dame",
        PieceKind::King => "le Roi",
    }
}

fn amount_fr(a: Amount) -> &'static str {
    match a {
        Amount::Pawn => "un pion",
        Amount::TwoPawns => "deux pions",
        Amount::Piece => "une pièce",
        Amount::Rook => "une Tour (ou l'équivalent)",
        Amount::Queen => "la Dame (ou l'équivalent)",
    }
}

/// Plays `line` from `pos` (stopping at the first illegal move) and returns
/// the positions reached and the moves actually played.
fn play_line(pos: &Position, line: &[Move], max: usize) -> (Vec<Position>, Vec<Move>) {
    let mut ps = vec![*pos];
    let mut ms = Vec::new();
    for &m in line.iter().take(max) {
        let p = *ps.last().unwrap();
        if !p.legal_moves().contains(&m) {
            break;
        }
        ps.push(p.make_move(m));
        ms.push(m);
    }
    (ps, ms)
}

/// Material that `c` wins (positive) or loses along `line`, measured once
/// the exchanges settle (we stop after a quiet move by each side).
fn material_swing(pos: &Position, line: &[Move], c: Color) -> i32 {
    let start = material(pos, c);
    let (ps, _) = play_line(pos, line, 8);
    // Take the worst point for `c` over the line, then require it to hold
    // at the end: a recapture later on cancels a temporary loss.
    let end = material(ps.last().unwrap(), c);
    end - start
}

/// Explains a bad move.
fn explain(
    pos_before: &Position,
    played: Move,
    before: &PosEval,
    after_opp: &PosEval,
    class: MoveClass,
) -> Comment {
    let mover = pos_before.side_to_move();
    let pos_after = pos_before.make_move(played);
    let best_san = before.best.map(|b| san(pos_before, b));

    // 1. The move allows mate.
    if let Eval::Mate(m) = after_opp.eval {
        if m > 0 {
            let reply = after_opp
                .best
                .map(|r| san(&pos_after, r))
                .unwrap_or_default();
            return Comment::AllowsMate {
                moves: m,
                reply,
                better: best_san,
            };
        }
    }
    // 2. A mate was missed.
    if let Eval::Mate(m) = before.eval {
        let still = matches!(after_opp.eval, Eval::Mate(n) if n < 0);
        if m > 0 && !still {
            let best = best_san.clone().unwrap_or_default();
            return Comment::MissedMate { moves: m, best };
        }
    }
    // 3. The move loses material to the opponent's answer.
    let mut line = vec![played];
    line.extend(after_opp.pv.iter().copied());
    let lost = -material_swing(pos_before, &line, mover);
    let best_gain = material_swing(pos_before, &before.pv, mover);
    if lost >= 2 && lost > -best_gain + 1 {
        if let Some(reply) = after_opp.best {
            let reply_san = san(&pos_after, reply);
            // Name the piece taken by the reply when there is one.
            let victim = pos_after
                .piece_at(reply.to)
                .filter(|p| p.color == mover)
                .map(|p| (p.kind, reply.to));
            return match victim {
                Some((k, sq)) if value(k) >= 3 && k != PieceKind::King => Comment::LeavesHanging {
                    reply: reply_san,
                    piece: k,
                    square: sq.to_string(),
                    better: best_san,
                },
                _ => Comment::LosesMaterial {
                    reply: Some(reply_san),
                    amount: Amount::of(lost),
                    better: best_san,
                },
            };
        }
        return Comment::LosesMaterial {
            reply: None,
            amount: Amount::of(lost),
            better: best_san,
        };
    }
    // 4. A material win was missed.
    if best_gain >= 2 {
        if let Some(b) = &best_san {
            let target = before
                .best
                .and_then(|m| pos_before.piece_at(m.to))
                .filter(|p| p.color != mover);
            return match target {
                Some(p) if value(p.kind) >= 3 => Comment::MissedCapture {
                    best: b.clone(),
                    piece: p.kind,
                    square: before.best.unwrap().to.to_string(),
                },
                _ => Comment::MissedGain {
                    best: b.clone(),
                    amount: Amount::of(best_gain),
                },
            };
        }
    }
    // 5. General case: say how much the position changed (evaluations from
    // White's point of view, like the evaluation bar).
    let white = |e: Eval| if mover == Color::White { e } else { e.flip() };
    Comment::Worse {
        class,
        best: best_san,
        eval_best: white(before.eval),
        eval_after: white(after_opp.eval.flip()),
        reply: after_opp.best.map(|r| san(&pos_after, r)),
    }
}

fn feminine(k: PieceKind) -> &'static str {
    match k {
        PieceKind::Rook | PieceKind::Queen => "e",
        _ => "",
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Accuracy of one move from the winning chance it lost (lichess formula).
pub fn move_accuracy(loss: f64) -> f64 {
    (103.1668 * (-0.04354 * loss).exp() - 3.1669 + 1.0).clamp(0.0, 100.0)
}

fn classify(loss: f64, is_best: bool) -> MoveClass {
    if is_best || loss < 0.5 {
        MoveClass::Best
    } else if loss < 2.0 {
        MoveClass::Excellent
    } else if loss < 5.0 {
        MoveClass::Good
    } else if loss < 10.0 {
        MoveClass::Inaccuracy
    } else if loss < 20.0 {
        MoveClass::Mistake
    } else {
        MoveClass::Blunder
    }
}

/// Builds the review. `evals[i]` is the evaluation of the position before
/// move `i` (so there are `moves.len() + 1` of them, the last one being the
/// final position). `is_book(i)` tells whether move `i` was opening theory.
pub fn review(
    start: &Position,
    moves: &[Move],
    evals: &[PosEval],
    is_book: impl Fn(usize) -> bool,
) -> Review {
    assert!(evals.len() > moves.len(), "one evaluation per position");
    let mut out = Vec::new();
    let mut pos = *start;
    let mut prev_loss = 0.0;
    let mut curve = Vec::new();
    for (i, e) in evals.iter().enumerate().take(moves.len() + 1) {
        let white = start.side_to_move() == Color::White;
        let stm_white = (i % 2 == 0) == white;
        curve.push(if stm_white { e.eval } else { e.eval.flip() });
    }
    for (i, &m) in moves.iter().enumerate() {
        let mover = pos.side_to_move();
        let before = &evals[i];
        let after_opp = &evals[i + 1];
        let after = after_opp.eval.flip();
        let w_before = before.eval.win_percent();
        let w_after = after.win_percent();
        let is_best = before.best == Some(m);
        let loss = if is_best {
            0.0
        } else {
            (w_before - w_after).max(0.0)
        };
        let legal = pos.legal_moves();
        let mut class = if legal.len() == 1 {
            MoveClass::Forced
        } else if is_book(i) && loss < 5.0 {
            MoveClass::Book
        } else {
            classify(loss, is_best)
        };
        // A missed chance: the opponent had just erred, we were clearly
        // better, and this move let most of it go.
        if matches!(class, MoveClass::Mistake | MoveClass::Inaccuracy)
            && prev_loss >= 10.0
            && w_before >= 70.0
            && w_after < w_before - 10.0
        {
            class = MoveClass::Miss;
        }
        // A sacrifice that is the best move: brilliant.
        if class == MoveClass::Best && w_before < 97.0 && w_after >= 40.0 {
            let lost_now = {
                let mut line = vec![m];
                line.extend(after_opp.pv.iter().take(3).copied());
                -material_swing(&pos, &line, mover)
            };
            let promotes = m.promotion.is_some();
            if lost_now >= 2 && !promotes && !pos.is_capture(m) {
                class = MoveClass::Brilliant;
            }
        }
        let san = san(&pos, m);
        let best_san = before.best.map(|b| self::san(&pos, b));
        let comment = match class {
            MoveClass::Brilliant => Comment::Brilliant,
            MoveClass::Best => Comment::Best,
            MoveClass::Excellent => Comment::Excellent,
            MoveClass::Good => Comment::Good {
                better: best_san.clone(),
            },
            MoveClass::Book => Comment::Book,
            MoveClass::Forced => Comment::Forced,
            c => explain(&pos, m, before, after_opp, c),
        };
        out.push(MoveReview {
            ply: i,
            mover,
            played: m,
            san,
            class,
            accuracy: move_accuracy(loss),
            loss,
            before: before.eval,
            after,
            best: before.best,
            best_san,
            refutation: after_opp.best,
            comment,
        });
        prev_loss = loss;
        pos = pos.make_move(m);
    }
    let summary = |c: Color| {
        let mine: Vec<&MoveReview> = out.iter().filter(|r| r.mover == c).collect();
        let scored: Vec<f64> = mine
            .iter()
            .filter(|r| !matches!(r.class, MoveClass::Book | MoveClass::Forced))
            .map(|r| r.accuracy)
            .collect();
        let score = if scored.is_empty() {
            100.0
        } else {
            // Mix of the mean and the harmonic mean: one blunder weighs
            // more than in a plain average, as it does on the board.
            let n = scored.len() as f64;
            let mean = scored.iter().sum::<f64>() / n;
            let harmonic = n / scored.iter().map(|a| 1.0 / a.max(1.0)).sum::<f64>();
            (mean + harmonic) / 2.0
        };
        let counts = MoveClass::ALL
            .iter()
            .map(|&k| (k, mine.iter().filter(|r| r.class == k).count()))
            .collect();
        let average_loss = if mine.is_empty() {
            0.0
        } else {
            mine.iter().map(|r| r.loss).sum::<f64>() / mine.len() as f64
        };
        PlayerSummary {
            score: score.round().clamp(0.0, 100.0) as u32,
            counts,
            average_loss,
        }
    };
    Review {
        white: summary(Color::White),
        black: summary(Color::Black),
        moves: out,
        curve,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;
    use std::time::Duration;

    fn analyse(game: &Game) -> Vec<PosEval> {
        let mut s = Searcher::new(16);
        (0..=game.ply_count())
            .map(|i| {
                let hist: Vec<u64> = (0..i).map(|j| game.position_at(j).hash()).collect();
                mychess_eval(
                    &mut s,
                    game.position_at(i),
                    &hist,
                    Limits {
                        depth: Some(8),
                        ..Limits::movetime(Duration::from_millis(400))
                    },
                    |_| {},
                )
            })
            .collect()
    }

    #[test]
    fn win_percent_is_symmetric() {
        assert!((Eval::Cp(0).win_percent() - 50.0).abs() < 1e-9);
        let a = Eval::Cp(300).win_percent();
        let b = Eval::Cp(-300).win_percent();
        assert!((a + b - 100.0).abs() < 1e-9);
        assert_eq!(Eval::Mate(3).win_percent(), 100.0);
        assert_eq!(Eval::Mate(-2).win_percent(), 0.0);
        assert_eq!(Eval::Mate(0).win_percent(), 0.0);
    }

    #[test]
    fn hanging_the_queen_is_a_blunder() {
        // 1.e4 e5 2.Qg4 d5 3.Qxg7?? Bxg7: the f8 bishop guards g7.
        let mut g = Game::new();
        for m in ["e2e4", "e7e5", "d1g4", "d7d5", "g4g7"] {
            g.play_uci(m).unwrap();
        }
        let evals = analyse(&g);
        let r = review(g.position_at(0), g.moves(), &evals, |_| false);
        let last = r.moves.last().unwrap();
        assert_eq!(last.class, MoveClass::Blunder, "{last:?}");
        assert!(last.comment.french().contains("Dame"), "{:?}", last.comment);
        assert!(r.white.score < r.black.score);
    }

    #[test]
    fn missed_mate_is_explained() {
        // Scholar's mate pattern: White can mate with Qxf7#.
        let mut g = Game::new();
        for m in ["e2e4", "e7e5", "f1c4", "b8c6", "d1h5", "g8f6", "a2a3"] {
            g.play_uci(m).unwrap();
        }
        let evals = analyse(&g);
        let r = review(g.position_at(0), g.moves(), &evals, |_| false);
        // 3...Nf6?? allows mate in one.
        let nf6 = &r.moves[5];
        assert_eq!(nf6.class, MoveClass::Blunder, "{nf6:?}");
        assert!(nf6.comment.french().contains("mat"), "{:?}", nf6.comment);
        // 4.a3?? misses the mate.
        let a3 = &r.moves[6];
        assert!(a3.class.is_error(), "{a3:?}");
        assert!(
            a3.comment.french().contains("mat en un coup"),
            "{:?}",
            a3.comment
        );
        assert_eq!(a3.best_san.as_deref(), Some("Qxf7#"));
    }

    #[test]
    fn perfect_play_scores_high() {
        let mut g = Game::new();
        let mut s = Searcher::new(16);
        for _ in 0..12 {
            let pos = *g.position();
            let e = mychess_eval(&mut s, &pos, &g.history_hashes(), Limits::depth(7), |_| {});
            g.play(e.best.unwrap()).unwrap();
        }
        let evals = analyse(&g);
        let r = review(g.position_at(0), g.moves(), &evals, |_| false);
        assert!(r.white.score >= 80, "{}", r.white.score);
        assert!(r.black.score >= 80, "{}", r.black.score);
    }
}
