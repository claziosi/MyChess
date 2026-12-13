//! Chess clocks: standard and Fischer (increment) time controls.

use crate::i18n::tr;
use chess_engine::Color as Side;

/// A time control: base time plus an increment added after each move
/// (Fischer). `None` in the app means "no clock".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimeControl {
    pub base_secs: u32,
    pub inc_secs: u32,
}

impl TimeControl {
    pub const fn new(base_min: u32, inc_secs: u32) -> TimeControl {
        TimeControl {
            base_secs: base_min * 60,
            inc_secs,
        }
    }

    /// "5+3", "10 min", "90+30".
    pub fn label(&self) -> String {
        let m = self.base_secs / 60;
        if self.inc_secs == 0 {
            tr!("{n} min", n = m)
        } else {
            format!("{m}+{}", self.inc_secs)
        }
    }

    /// Bullet / Blitz / Rapide / Classique, from the expected game length
    /// (base + 40 increments, as FIDE does).
    pub fn family(&self) -> &'static str {
        let t = self.base_secs + 40 * self.inc_secs;
        match t {
            0..=179 => "Bullet",
            180..=599 => "Blitz",
            600..=3599 => tr("Rapide"),
            _ => tr("Classique"),
        }
    }

    /// PGN TimeControl tag, e.g. "300+3".
    pub fn pgn(&self) -> String {
        format!("{}+{}", self.base_secs, self.inc_secs)
    }
}

/// The usual time controls offered in the setup screen.
pub const TIME_CONTROLS: [TimeControl; 10] = [
    TimeControl::new(1, 0),
    TimeControl::new(2, 1),
    TimeControl::new(3, 0),
    TimeControl::new(3, 2),
    TimeControl::new(5, 0),
    TimeControl::new(5, 3),
    TimeControl::new(10, 0),
    TimeControl::new(10, 5),
    TimeControl::new(15, 10),
    TimeControl::new(30, 0),
];

/// Two running clocks. Times are in seconds; `now` is the app clock.
pub struct Clock {
    pub tc: TimeControl,
    remaining: [f64; 2],
    /// Side whose clock runs, and since when.
    running: Option<(Side, f64)>,
}

impl Clock {
    pub fn new(tc: TimeControl) -> Clock {
        let t = tc.base_secs as f64;
        Clock {
            tc,
            remaining: [t, t],
            running: None,
        }
    }

    /// Time left for `side` at `now`.
    pub fn remaining(&self, side: Side, now: f64) -> f64 {
        let mut t = self.remaining[side.index()];
        if let Some((s, since)) = self.running {
            if s == side {
                t -= now - since;
            }
        }
        t.max(0.0)
    }

    pub fn is_running(&self, side: Side) -> bool {
        self.running.is_some_and(|(s, _)| s == side)
    }

    /// Starts the clock of `side` (when it is its turn).
    pub fn start(&mut self, side: Side, now: f64) {
        if self.running.is_none() {
            self.running = Some((side, now));
        }
    }

    /// `side` has moved: its time is charged, the increment added, and the
    /// other clock starts.
    pub fn moved(&mut self, side: Side, now: f64) {
        let left = self.remaining(side, now);
        self.remaining[side.index()] = left + self.tc.inc_secs as f64;
        self.running = Some((side.opposite(), now));
    }

    /// Time left on each clock (White, Black) at the last move: the time
    /// of the side to move does not count down here.
    pub fn at_last_move(&self) -> (f64, f64) {
        (self.remaining[0], self.remaining[1])
    }

    /// Sets both clocks, stopped (a game taken up again).
    pub fn set_left(&mut self, white: f64, black: f64) {
        self.remaining = [white.max(0.0), black.max(0.0)];
        self.running = None;
    }

    /// Sets both clocks as the server reports them (online games).
    pub fn sync(&mut self, white: f64, black: f64, running: Option<Side>, now: f64) {
        self.remaining = [white.max(0.0), black.max(0.0)];
        self.running = running.map(|s| (s, now));
    }

    pub fn stop(&mut self, now: f64) {
        if let Some((s, _)) = self.running {
            self.remaining[s.index()] = self.remaining(s, now);
        }
        self.running = None;
    }

    /// The side whose flag fell, if any.
    pub fn flagged(&self, now: f64) -> Option<Side> {
        self.running
            .map(|(s, _)| s)
            .filter(|&s| self.remaining(s, now) <= 0.0)
    }

    /// Thinking time for an engine on `side`, in seconds (classic budget:
    /// a 30th of the remaining time plus most of the increment).
    pub fn budget(&self, side: Side, now: f64) -> f64 {
        let left = self.remaining(side, now);
        let inc = self.tc.inc_secs as f64;
        let soft = left / 30.0 + inc * 0.75;
        soft.min(left / 4.0).max(0.05)
    }
}

/// "4:59", "0:09.3" under ten seconds, "1:02:00" over an hour.
pub fn format_time(secs: f64) -> String {
    let s = secs.max(0.0);
    if s < 10.0 {
        let tenths = (s * 10.0).floor() as u32;
        return format!("0:{:02}.{}", tenths / 10, tenths % 10);
    }
    let total = s.ceil() as u32;
    let (h, m, sec) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fischer_increment_and_flag() {
        let mut c = Clock::new(TimeControl::new(1, 2));
        c.start(Side::White, 0.0);
        assert_eq!(c.remaining(Side::White, 10.0), 50.0);
        c.moved(Side::White, 10.0);
        assert_eq!(c.remaining(Side::White, 20.0), 52.0);
        assert_eq!(c.remaining(Side::Black, 20.0), 50.0);
        assert_eq!(c.flagged(70.0), Some(Side::Black));
    }

    #[test]
    fn time_format() {
        assert_eq!(format_time(299.2), "5:00");
        assert_eq!(format_time(9.34), "0:09.3");
        assert_eq!(format_time(3725.0), "1:02:05");
    }
}
