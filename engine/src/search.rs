//! Search: iterative deepening, principal variation search with aspiration
//! windows, a transposition table, null-move pruning, reverse futility,
//! futility and late-move pruning, late-move reductions, check extensions,
//! killer and history move ordering, and a quiescence search with SEE.

use crate::eval::evaluate;
use crate::nnue::Network;
use crate::position::{MoveList, Position};
use crate::types::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MATE: i32 = 1_000_000;
pub const INF: i32 = 2_000_000;
/// Scores beyond this bound are mate scores.
pub const MATE_BOUND: i32 = MATE - 1_000;
pub const MAX_PLY: usize = 120;

/// Piece values used for move ordering, SEE and delta pruning.
const SEE_VALUE: [i32; 6] = [100, 320, 330, 500, 950, 20_000];

/// What limits a search. Everything left as `None` is unlimited.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub depth: Option<u32>,
    /// Do not start a new iteration after this much time.
    pub soft_time: Option<Duration>,
    /// Abort the search after this much time.
    pub hard_time: Option<Duration>,
    pub nodes: Option<u64>,
}

impl Limits {
    pub fn depth(d: u32) -> Limits {
        Limits {
            depth: Some(d),
            ..Default::default()
        }
    }

    /// Think for about `t` (the search may stop earlier between iterations).
    pub fn movetime(t: Duration) -> Limits {
        Limits {
            soft_time: Some(t.mul_f32(0.6)),
            hard_time: Some(t),
            ..Default::default()
        }
    }
}

/// Progress report after each completed iteration.
#[derive(Clone, Debug)]
pub struct Info {
    pub depth: u32,
    pub seldepth: u32,
    pub score: i32,
    pub nodes: u64,
    pub time: Duration,
    pub pv: Vec<Move>,
}

impl Info {
    pub fn nps(&self) -> u64 {
        let ms = self.time.as_millis().max(1) as u64;
        self.nodes * 1000 / ms
    }
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub best_move: Option<Move>,
    pub score: i32,
    pub nodes: u64,
    pub depth: u32,
    pub pv: Vec<Move>,
}

// ----- transposition table ------------------------------------------------------

const EXACT: u8 = 0;
const LOWER: u8 = 1;
const UPPER: u8 = 2;

#[derive(Clone, Copy, Default)]
struct Entry {
    score: i32,
    mv: u16,
    depth: i8,
    flag: u8,
}

impl Entry {
    fn encode(self) -> u64 {
        self.score as u32 as u64
            | (self.mv as u64) << 32
            | (self.depth as u8 as u64) << 48
            | (self.flag as u64) << 56
    }
    fn decode(d: u64) -> Entry {
        Entry {
            score: d as u32 as i32,
            mv: (d >> 32) as u16,
            depth: (d >> 48) as u8 as i8,
            flag: (d >> 56) as u8,
        }
    }
}

/// Transposition table shared by all search threads, without locks: each
/// slot stores `key ^ data` and `data`, so a torn write is simply a miss.
pub struct Tt {
    slots: Vec<[AtomicU64; 2]>,
    mask: usize,
}

impl Tt {
    fn new(mb: usize) -> Tt {
        let entries = (mb.max(1) * 1024 * 1024 / 16).next_power_of_two() / 2;
        Tt {
            slots: (0..entries)
                .map(|_| [AtomicU64::new(0), AtomicU64::new(0)])
                .collect(),
            mask: entries - 1,
        }
    }

    fn clear(&self) {
        for s in &self.slots {
            s[0].store(0, Ordering::Relaxed);
            s[1].store(0, Ordering::Relaxed);
        }
    }

    #[inline]
    fn probe(&self, key: u64) -> Option<Entry> {
        let s = &self.slots[key as usize & self.mask];
        let data = s[1].load(Ordering::Relaxed);
        let k = s[0].load(Ordering::Relaxed);
        (k ^ data == key && data != 0).then(|| Entry::decode(data))
    }

    #[inline]
    fn store(&self, key: u64, e: Entry) {
        let s = &self.slots[key as usize & self.mask];
        let data = e.encode();
        s[0].store(key ^ data, Ordering::Relaxed);
        s[1].store(data, Ordering::Relaxed);
    }
}

fn pack(m: Move) -> u16 {
    let promo = match m.promotion {
        None => 0,
        Some(PieceKind::Knight) => 1,
        Some(PieceKind::Bishop) => 2,
        Some(PieceKind::Rook) => 3,
        _ => 4,
    };
    m.from.0 as u16 | (m.to.0 as u16) << 6 | promo << 12
}

fn same(m: Move, packed: u16) -> bool {
    packed != 0 && pack(m) == packed
}

fn score_to_tt(s: i32, ply: usize) -> i32 {
    if s >= MATE_BOUND {
        s + ply as i32
    } else if s <= -MATE_BOUND {
        s - ply as i32
    } else {
        s
    }
}

fn score_from_tt(s: i32, ply: usize) -> i32 {
    if s >= MATE_BOUND {
        s - ply as i32
    } else if s <= -MATE_BOUND {
        s + ply as i32
    } else {
        s
    }
}

// ----- static exchange evaluation --------------------------------------------------

/// Expected material balance of the capture sequence started by `m` on its
/// target square (positive = good for the side to move).
pub fn see(pos: &Position, m: Move) -> i32 {
    let from = m.from.0;
    let to = m.to.0;
    let Some(mover) = pos.piece_at(m.from) else {
        return 0;
    };
    let mut occ = pos.all_occupancy() ^ (1u64 << from);
    let mut gain = [0i32; 32];
    gain[0] = if m.kind == MoveKind::EnPassant {
        occ ^= 1u64 << (m.from.rank() * 8 + m.to.file());
        SEE_VALUE[0]
    } else {
        pos.piece_at(m.to).map_or(0, |p| SEE_VALUE[p.kind.index()])
    };
    let mut attacker = mover.kind;
    let mut side = mover.color.opposite();
    let mut d = 0;
    loop {
        d += 1;
        if d >= 32 {
            break;
        }
        gain[d] = SEE_VALUE[attacker.index()] - gain[d - 1];
        if (-gain[d - 1]).max(gain[d]) < 0 {
            break;
        }
        let attackers = pos.attackers_to(to, occ) & occ & pos.occupancy(side);
        if attackers == 0 {
            break;
        }
        // Least valuable attacker.
        let mut found = None;
        for kind in [
            PieceKind::Pawn,
            PieceKind::Knight,
            PieceKind::Bishop,
            PieceKind::Rook,
            PieceKind::Queen,
            PieceKind::King,
        ] {
            let b = attackers & pos.pieces_of(side, kind);
            if b != 0 {
                found = Some((kind, 1u64 << b.trailing_zeros()));
                break;
            }
        }
        let (kind, sqbit) = found.expect("attackers is not empty");
        occ ^= sqbit;
        attacker = kind;
        side = side.opposite();
    }
    while d > 1 {
        d -= 1;
        gain[d - 1] = -(-gain[d - 1]).max(gain[d]);
    }
    gain[0]
}

// ----- the searcher -------------------------------------------------------------

/// The state of one search thread.
struct Worker {
    tt: Arc<Tt>,
    id: usize,
    /// Nodes of all threads (each flushes its own count regularly).
    shared_nodes: Arc<AtomicU64>,
    flushed: u64,
    /// Set by the main thread when it is done, to stop the helpers.
    abort: Arc<AtomicBool>,
    killers: [[Option<Move>; 2]; MAX_PLY + 1],
    /// Butterfly history `[color][from][to]`.
    history: Box<[[[i32; 64]; 64]; 2]>,
    lmr: [[u8; 64]; 64],
    evals: [i32; MAX_PLY + 1],
    pv: Box<[[Move; MAX_PLY + 1]; MAX_PLY + 1]>,
    pv_len: [usize; MAX_PLY + 1],
    /// Hashes of earlier positions: the game history, then the search path.
    hist: Vec<u64>,
    nodes: u64,
    seldepth: usize,
    stop: Arc<AtomicBool>,
    stopped: bool,
    can_stop: bool,
    start: Instant,
    limits: Limits,
    /// Amplitude (centipawns) of the deterministic evaluation noise used to
    /// weaken the lower levels, and its seed.
    noise: i32,
    noise_seed: u64,
    /// NNUE accumulators along the search path.
    nn: crate::nnue::AccStack,
    /// The network, when the search uses it instead of the classic evaluation.
    net: Option<Arc<Network>>,
}

const NO_MOVE: Move = Move {
    from: Square(0),
    to: Square(0),
    promotion: None,
    kind: MoveKind::Normal,
};

impl Worker {
    fn new(id: usize, tt: Arc<Tt>, shared_nodes: Arc<AtomicU64>, abort: Arc<AtomicBool>) -> Worker {
        let mut lmr = [[0u8; 64]; 64];
        for (d, row) in lmr.iter_mut().enumerate().skip(1) {
            for (m, r) in row.iter_mut().enumerate().skip(1) {
                *r = (0.75 + (d as f64).ln() * (m as f64).ln() / 2.25) as u8;
            }
        }
        Worker {
            tt,
            id,
            shared_nodes,
            flushed: 0,
            abort,
            killers: [[None; 2]; MAX_PLY + 1],
            history: Box::new([[[0; 64]; 64]; 2]),
            lmr,
            evals: [0; MAX_PLY + 1],
            pv: Box::new([[NO_MOVE; MAX_PLY + 1]; MAX_PLY + 1]),
            pv_len: [0; MAX_PLY + 1],
            hist: Vec::new(),
            nodes: 0,
            seldepth: 0,
            stop: Arc::new(AtomicBool::new(false)),
            stopped: false,
            can_stop: false,
            start: Instant::now(),
            limits: Limits::default(),
            noise: 0,
            noise_seed: 0,
            nn: crate::nnue::AccStack::new(MAX_PLY + 8),
            net: None,
        }
    }

    fn clear(&mut self) {
        *self.history = [[[0; 64]; 64]; 2];
        self.killers = [[None; 2]; MAX_PLY + 1];
    }

    #[inline]
    fn eval(&mut self, pos: &Position, ply: usize) -> i32 {
        let e = match &self.net {
            Some(net) => self.nn.evaluate(net, pos, ply),
            None => evaluate(pos),
        };
        if self.noise == 0 {
            return e;
        }
        let mut z = pos.hash() ^ self.noise_seed;
        z = (z ^ (z >> 31)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z ^= z >> 29;
        let span = 2 * self.noise as u64 + 1;
        e + (z % span) as i32 - self.noise
    }

    fn tt_probe(&self, key: u64) -> Option<Entry> {
        self.tt.probe(key)
    }

    /// Nodes searched by all threads so far.
    fn total_nodes(&self) -> u64 {
        self.shared_nodes.load(Ordering::Relaxed) + self.nodes - self.flushed
    }

    fn flush_nodes(&mut self) {
        self.shared_nodes
            .fetch_add(self.nodes - self.flushed, Ordering::Relaxed);
        self.flushed = self.nodes;
    }

    fn tt_store(&self, key: u64, depth: i32, score: i32, flag: u8, mv: Option<Move>, ply: usize) {
        let old = self.tt.probe(key);
        if old.is_none_or(|o| depth >= o.depth as i32 - 2 || flag == EXACT) {
            let packed = match (mv, old) {
                (Some(m), _) => pack(m),
                (None, Some(o)) => o.mv,
                (None, None) => 0,
            };
            self.tt.store(
                key,
                Entry {
                    score: score_to_tt(score, ply),
                    mv: packed,
                    depth: depth.clamp(-1, 127) as i8,
                    flag,
                },
            );
        }
    }

    #[inline]
    fn check_stop(&mut self) -> bool {
        if self.stopped {
            return true;
        }
        if !self.can_stop || self.nodes & 1023 != 0 {
            return false;
        }
        self.flush_nodes();
        if self.stop.load(Ordering::Relaxed)
            || self.abort.load(Ordering::Relaxed)
            || self.limits.nodes.is_some_and(|n| self.total_nodes() >= n)
            || self
                .limits
                .hard_time
                .is_some_and(|t| self.start.elapsed() >= t)
        {
            self.stopped = true;
        }
        self.stopped
    }

    fn is_repetition(&self, pos: &Position) -> bool {
        let h = pos.hash();
        let n = self.hist.len();
        let window = (pos.halfmove_clock() as usize).min(n);
        let mut i = 2;
        while i <= window {
            if self.hist[n - i] == h {
                return true;
            }
            i += 2;
        }
        false
    }

    fn search(
        &mut self,
        pos: &Position,
        game_history: &[u64],
        limits: Limits,
        mut report: impl FnMut(&Info),
    ) -> SearchResult {
        self.start = Instant::now();
        self.limits = limits;
        self.nodes = 0;
        self.flushed = 0;
        self.stopped = false;
        self.can_stop = false;
        self.hist.clear();
        self.hist.extend_from_slice(game_history);
        self.killers = [[None; 2]; MAX_PLY + 1];
        // Age the history so old statistics fade.
        for side in self.history.iter_mut() {
            for row in side.iter_mut() {
                for h in row.iter_mut() {
                    *h /= 4;
                }
            }
        }

        let legal = pos.legal_moves();
        let mut result = SearchResult {
            best_move: legal.first().copied(),
            score: 0,
            nodes: 0,
            depth: 0,
            pv: legal.first().copied().into_iter().collect(),
        };
        if legal.is_empty() {
            result.score = if pos.is_in_check(pos.side_to_move()) {
                -MATE
            } else {
                0
            };
            return result;
        }

        let max_depth = limits
            .depth
            .unwrap_or(MAX_PLY as u32 - 10)
            .min(MAX_PLY as u32 - 10);
        let mut prev = 0;
        for iter in 1..=max_depth {
            // Lazy SMP: half of the helper threads search one ply deeper, so
            // the threads explore the tree in a different order and share
            // what they find through the hash table.
            let depth = (iter + (self.id as u32 & 1)).min(max_depth);
            self.seldepth = 0;
            let mut window = 25;
            let (mut alpha, mut beta) = if depth >= 5 {
                (prev - window, prev + window)
            } else {
                (-INF, INF)
            };
            let score = loop {
                let s = self.negamax(pos, depth as i32, alpha, beta, 0, false);
                if self.stopped {
                    break s;
                }
                if s <= alpha {
                    beta = (alpha + beta) / 2;
                    alpha = (s - window).max(-INF);
                } else if s >= beta {
                    beta = (s + window).min(INF);
                } else {
                    break s;
                }
                window *= 2;
                if window > 1500 {
                    alpha = -INF;
                    beta = INF;
                }
            };
            // A depth-1 search is always completed so there is a move.
            self.can_stop = true;
            if self.stopped || self.abort.load(Ordering::Relaxed) {
                break;
            }
            prev = score;
            let pv: Vec<Move> = self.pv[0][..self.pv_len[0]].to_vec();
            result = SearchResult {
                best_move: pv.first().copied().or(result.best_move),
                score,
                nodes: self.total_nodes(),
                depth,
                pv: pv.clone(),
            };
            report(&Info {
                depth,
                seldepth: self.seldepth as u32,
                score,
                nodes: self.total_nodes(),
                time: self.start.elapsed(),
                pv,
            });
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
            if let Some(soft) = limits.soft_time {
                if self.start.elapsed() >= soft {
                    break;
                }
            }
            if limits.nodes.is_some_and(|n| self.total_nodes() >= n) {
                break;
            }
            // Only one legal move, or a forced mate already found.
            if (legal.len() == 1 && limits.soft_time.is_some() && depth >= 4)
                || (score.abs() >= MATE_BOUND && depth as i32 > 2 * (MATE - score.abs()) + 4)
            {
                break;
            }
        }
        self.flush_nodes();
        result.nodes = self.shared_nodes.load(Ordering::Relaxed);
        result
    }

    fn score_moves(
        &self,
        pos: &Position,
        list: &MoveList,
        tt_move: u16,
        ply: usize,
        scores: &mut [i32],
    ) {
        let us = pos.side_to_move().index();
        for (i, &m) in list.as_slice().iter().enumerate() {
            scores[i] = if same(m, tt_move) {
                100_000_000
            } else if pos.is_capture(m) {
                let victim = if m.kind == MoveKind::EnPassant {
                    0
                } else {
                    pos.piece_at(m.to).map_or(0, |p| p.kind.index())
                };
                let attacker = pos.piece_at(m.from).map_or(0, |p| p.kind.index());
                let mvv = SEE_VALUE[victim] * 10 - attacker as i32;
                let promo = if m.promotion == Some(PieceKind::Queen) {
                    5_000
                } else {
                    0
                };
                if see(pos, m) >= 0 {
                    10_000_000 + mvv + promo
                } else {
                    -10_000_000 + mvv
                }
            } else if let Some(p) = m.promotion {
                if p == PieceKind::Queen {
                    9_000_000
                } else {
                    -20_000_000
                }
            } else if self.killers[ply][0] == Some(m) {
                8_000_000
            } else if self.killers[ply][1] == Some(m) {
                7_900_000
            } else {
                self.history[us][m.from.index()][m.to.index()]
            };
        }
    }

    fn update_history(&mut self, us: usize, m: Move, bonus: i32) {
        let h = &mut self.history[us][m.from.index()][m.to.index()];
        *h += bonus - *h * bonus.abs() / 16_384;
    }

    fn negamax(
        &mut self,
        pos: &Position,
        mut depth: i32,
        mut alpha: i32,
        mut beta: i32,
        ply: usize,
        null_ok: bool,
    ) -> i32 {
        self.pv_len[ply] = ply;
        let pv_node = beta - alpha > 1;
        let us = pos.side_to_move();
        let in_check = pos.is_in_check(us);
        if in_check {
            depth += 1;
        }
        if depth <= 0 {
            return self.qsearch(pos, alpha, beta, ply);
        }
        self.nodes += 1;
        if self.check_stop() {
            return 0;
        }
        self.seldepth = self.seldepth.max(ply);

        if ply > 0 {
            if pos.halfmove_clock() >= 100
                || pos.is_insufficient_material()
                || self.is_repetition(pos)
            {
                return 0;
            }
            // Mate distance pruning.
            alpha = alpha.max(-MATE + ply as i32);
            beta = beta.min(MATE - ply as i32 - 1);
            if alpha >= beta {
                return alpha;
            }
            if ply >= MAX_PLY {
                return self.eval(pos, ply);
            }
        }

        let key = pos.hash();
        let tte = self.tt_probe(key);
        let tt_move = tte.map_or(0, |e| e.mv);
        if let Some(e) = tte {
            if !pv_node && e.depth as i32 >= depth {
                let s = score_from_tt(e.score, ply);
                match e.flag {
                    EXACT => return s,
                    LOWER if s >= beta => return s,
                    UPPER if s <= alpha => return s,
                    _ => {}
                }
            }
        }

        let static_eval = if in_check { -INF } else { self.eval(pos, ply) };
        self.evals[ply] = static_eval;
        let improving = !in_check && ply >= 2 && static_eval > self.evals[ply - 2];

        if !pv_node && !in_check && ply > 0 {
            // Reverse futility pruning.
            let margin = 80 * depth - if improving { 60 } else { 0 };
            if depth <= 7 && static_eval - margin >= beta && beta.abs() < MATE_BOUND {
                return static_eval;
            }
            // Null move pruning.
            if null_ok && depth >= 3 && static_eval >= beta && pos.has_non_pawn_material(us) {
                let r = 3 + depth / 4 + ((static_eval - beta) / 200).min(3);
                let null = pos.make_null();
                self.hist.push(key);
                let s = -self.negamax(&null, depth - 1 - r, -beta, -beta + 1, ply + 1, false);
                self.hist.pop();
                if self.stopped {
                    return 0;
                }
                if s >= beta {
                    return if s >= MATE_BOUND { beta } else { s };
                }
            }
            // Razoring.
            if depth <= 2 && static_eval + 250 * depth <= alpha {
                let q = self.qsearch(pos, alpha, alpha + 1, ply);
                if q <= alpha {
                    return q;
                }
            }
        }

        // Internal iterative reduction: without a hash move, search shallower.
        if tt_move == 0 && depth >= 4 {
            depth -= 1;
        }

        let mut list = MoveList::new();
        pos.generate(&mut list, false);
        let mut scores = [0i32; 256];
        self.score_moves(pos, &list, tt_move, ply, &mut scores);

        let orig_alpha = alpha;
        let mut best = -INF;
        let mut best_move = None;
        let mut legal = 0;
        let mut quiets_seen = 0;
        let mut quiets_tried = [NO_MOVE; 64];
        let mut n_quiets = 0;
        let n = list.len();
        let moves = list.as_mut_slice();

        for i in 0..n {
            // Selection sort: bring the best remaining move to position i.
            let mut bi = i;
            for j in i + 1..n {
                if scores[j] > scores[bi] {
                    bi = j;
                }
            }
            moves.swap(i, bi);
            scores.swap(i, bi);
            let m = moves[i];
            let is_quiet = !pos.is_capture(m) && m.promotion.is_none();

            if ply > 0 && best > -MATE_BOUND && !in_check {
                if is_quiet {
                    // Late move pruning.
                    let lmp = (3 + depth * depth) / if improving { 1 } else { 2 };
                    if depth <= 6 && quiets_seen >= lmp {
                        continue;
                    }
                    // Futility pruning.
                    if depth <= 6 && static_eval + 100 + 100 * depth <= alpha {
                        continue;
                    }
                } else if depth <= 6 && scores[i] < 0 && see(pos, m) < -90 * depth {
                    continue;
                }
            }

            let Some(next) = pos.try_make(m) else {
                continue;
            };
            legal += 1;
            if is_quiet {
                quiets_seen += 1;
            }
            let gives_check = next.is_in_check(next.side_to_move());
            self.hist.push(key);
            let mut score;
            if legal == 1 {
                score = -self.negamax(&next, depth - 1, -beta, -alpha, ply + 1, true);
            } else {
                let mut r = 0;
                if depth >= 3 && is_quiet && legal > 1 + pv_node as i32 {
                    r = self.lmr[depth.min(63) as usize][legal.min(63) as usize] as i32;
                    if pv_node {
                        r -= 1;
                    }
                    if !improving {
                        r += 1;
                    }
                    if scores[i] >= 7_900_000 || gives_check {
                        r -= 1;
                    }
                    r -= (scores[i] / 6_000).clamp(-2, 2);
                    r = r.clamp(0, depth - 2);
                }
                score = -self.negamax(&next, depth - 1 - r, -alpha - 1, -alpha, ply + 1, true);
                if score > alpha && r > 0 {
                    score = -self.negamax(&next, depth - 1, -alpha - 1, -alpha, ply + 1, true);
                }
                if score > alpha && score < beta {
                    score = -self.negamax(&next, depth - 1, -beta, -alpha, ply + 1, true);
                }
            }
            self.hist.pop();
            if self.stopped {
                return 0;
            }

            if score > best {
                best = score;
                if score > alpha {
                    alpha = score;
                    best_move = Some(m);
                    // Update the principal variation.
                    self.pv[ply][ply] = m;
                    let child_len = self.pv_len[ply + 1].max(ply + 1);
                    for k in ply + 1..child_len {
                        self.pv[ply][k] = self.pv[ply + 1][k];
                    }
                    self.pv_len[ply] = child_len;
                    if score >= beta {
                        if is_quiet {
                            if self.killers[ply][0] != Some(m) {
                                self.killers[ply][1] = self.killers[ply][0];
                                self.killers[ply][0] = Some(m);
                            }
                            let bonus = (depth * depth).min(400) * 8;
                            let u = us.index();
                            self.update_history(u, m, bonus);
                            for &q in &quiets_tried[..n_quiets] {
                                self.update_history(u, q, -bonus);
                            }
                        }
                        break;
                    }
                }
            }
            if is_quiet && n_quiets < 64 {
                quiets_tried[n_quiets] = m;
                n_quiets += 1;
            }
        }

        if legal == 0 {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }

        let flag = if best >= beta {
            LOWER
        } else if alpha > orig_alpha {
            EXACT
        } else {
            UPPER
        };
        self.tt_store(key, depth, best, flag, best_move, ply);
        best
    }

    fn qsearch(&mut self, pos: &Position, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.pv_len[ply] = ply;
        self.nodes += 1;
        if self.check_stop() {
            return 0;
        }
        self.seldepth = self.seldepth.max(ply);
        if ply >= MAX_PLY {
            return self.eval(pos, ply);
        }
        let key = pos.hash();
        let tte = self.tt_probe(key);
        if let Some(e) = tte {
            let s = score_from_tt(e.score, ply);
            match e.flag {
                EXACT => return s,
                LOWER if s >= beta => return s,
                UPPER if s <= alpha => return s,
                _ => {}
            }
        }
        let us = pos.side_to_move();
        let in_check = pos.is_in_check(us);
        let stand = if in_check {
            -MATE + ply as i32
        } else {
            self.eval(pos, ply)
        };
        if !in_check {
            if stand >= beta {
                return stand;
            }
            alpha = alpha.max(stand);
        }
        let mut best = stand;

        let mut list = MoveList::new();
        pos.generate(&mut list, !in_check);
        let mut scores = [0i32; 256];
        self.score_moves(pos, &list, tte.map_or(0, |e| e.mv), ply, &mut scores);
        let n = list.len();
        let moves = list.as_mut_slice();
        let mut legal = 0;
        for i in 0..n {
            let mut bi = i;
            for j in i + 1..n {
                if scores[j] > scores[bi] {
                    bi = j;
                }
            }
            moves.swap(i, bi);
            scores.swap(i, bi);
            let m = moves[i];
            if !in_check {
                // Delta pruning and bad captures.
                let victim = if m.kind == MoveKind::EnPassant {
                    SEE_VALUE[0]
                } else {
                    pos.piece_at(m.to).map_or(0, |p| SEE_VALUE[p.kind.index()])
                };
                if m.promotion.is_none() && stand + victim + 200 <= alpha {
                    continue;
                }
                if scores[i] < 0 {
                    continue;
                }
            }
            let Some(next) = pos.try_make(m) else {
                continue;
            };
            legal += 1;
            let score = -self.qsearch(&next, -beta, -alpha, ply + 1);
            if self.stopped {
                return 0;
            }
            if score > best {
                best = score;
                if score > alpha {
                    alpha = score;
                    if score >= beta {
                        break;
                    }
                }
            }
        }
        if in_check && legal == 0 {
            return -MATE + ply as i32;
        }
        best
    }
}

// ----- the public searcher: one or more threads --------------------------------

/// The engine's search, on one or several threads sharing a hash table
/// ("Lazy SMP"). Keep it between moves so the hash table stays useful.
pub struct Searcher {
    tt: Arc<Tt>,
    tt_mb: usize,
    workers: Vec<Worker>,
    shared_nodes: Arc<AtomicU64>,
    abort: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    noise: (i32, u64),
    last_nodes: u64,
    net: Option<Arc<Network>>,
}

impl Searcher {
    /// Creates a one-thread searcher with a hash table of about `tt_mb` MB.
    pub fn new(tt_mb: usize) -> Searcher {
        let tt = Arc::new(Tt::new(tt_mb));
        let shared_nodes = Arc::new(AtomicU64::new(0));
        let abort = Arc::new(AtomicBool::new(false));
        let mut s = Searcher {
            workers: Vec::new(),
            tt,
            tt_mb,
            shared_nodes,
            abort,
            stop: Arc::new(AtomicBool::new(false)),
            noise: (0, 0),
            last_nodes: 0,
            net: None,
        };
        s.set_threads(1);
        s
    }

    /// Number of search threads (at least 1).
    pub fn threads(&self) -> usize {
        self.workers.len()
    }

    pub fn set_threads(&mut self, n: usize) {
        let n = n.clamp(1, 256);
        self.workers.truncate(n);
        while self.workers.len() < n {
            let mut w = Worker::new(
                self.workers.len(),
                self.tt.clone(),
                self.shared_nodes.clone(),
                self.abort.clone(),
            );
            w.stop = self.stop.clone();
            w.net = self.net.clone();
            self.workers.push(w);
        }
    }

    /// Size of the hash table in MB.
    pub fn hash_mb(&self) -> usize {
        self.tt_mb
    }

    /// Clears the hash table and move-ordering statistics (new game).
    pub fn clear(&mut self) {
        self.tt.clear();
        for w in &mut self.workers {
            w.clear();
        }
    }

    /// Adds a pseudo-random term of up to `amplitude` centipawns to every
    /// evaluation (0 = full strength). The same position always gets the same
    /// noise for a given seed, so the search stays consistent.
    pub fn set_noise(&mut self, amplitude: i32, seed: u64) {
        self.noise = (amplitude.max(0), seed);
    }

    /// Evaluates with this network (`None`: the classic evaluation).
    pub fn set_network(&mut self, net: Option<Arc<Network>>) {
        let same = match (&self.net, &net) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        for w in &mut self.workers {
            w.net = net.clone();
            // Accumulators of another network are meaningless.
            w.nn.reset();
        }
        self.net = net;
        // Scores in the hash table came from the other evaluation.
        self.clear();
    }

    /// The network in use, if any.
    pub fn network(&self) -> Option<&Arc<Network>> {
        self.net.as_ref()
    }

    /// The flag that aborts the running search when set.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn set_stop_flag(&mut self, flag: Arc<AtomicBool>) {
        for w in &mut self.workers {
            w.stop = flag.clone();
        }
        self.stop = flag;
    }

    /// Nodes searched by the last search (all threads).
    pub fn nodes(&self) -> u64 {
        self.last_nodes
    }

    /// Runs an iterative-deepening search. `game_history` holds the hashes of
    /// the positions played before `pos` (oldest first), for repetitions.
    /// `report` is called by the main thread after each completed iteration.
    pub fn search(
        &mut self,
        pos: &Position,
        game_history: &[u64],
        limits: Limits,
        report: impl FnMut(&Info),
    ) -> SearchResult {
        self.shared_nodes.store(0, Ordering::Relaxed);
        self.abort.store(false, Ordering::Relaxed);
        let (amp, seed) = self.noise;
        for w in &mut self.workers {
            w.noise = amp;
            w.noise_seed = seed;
        }
        let abort = self.abort.clone();
        let (main, helpers) = self.workers.split_first_mut().expect("one worker");
        let result = std::thread::scope(|scope| {
            for h in helpers.iter_mut() {
                // Helpers have no depth or node limit of their own: they run
                // until the main thread is done.
                let helper_limits = Limits {
                    depth: limits.depth.map(|d| d + 1),
                    nodes: None,
                    ..limits
                };
                scope.spawn(move || {
                    h.search(pos, game_history, helper_limits, |_| {});
                });
            }
            let r = main.search(pos, game_history, limits, report);
            abort.store(true, Ordering::Relaxed);
            r
        });
        self.last_nodes = self.shared_nodes.load(Ordering::Relaxed);
        SearchResult {
            nodes: self.last_nodes,
            ..result
        }
    }
}
