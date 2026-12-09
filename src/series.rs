//! A series of games against the same opponent (colors alternate), with the
//! running score and PGN export.

/// How a finished game ended, from the human player's point of view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Draw,
    Loss,
}

pub struct Record {
    pub outcome: Outcome,
    pub pgn: String,
}

pub struct Series {
    /// Number of games planned (1 = a single game).
    pub length: usize,
    pub records: Vec<Record>,
    /// Date the series started, "YYYY.MM.DD" (PGN style).
    pub date: String,
    /// File name stamp, "YYYY-MM-DD_HHhMM".
    pub stamp: String,
}

pub const SERIES_LENGTHS: [usize; 5] = [1, 2, 4, 6, 10];

impl Series {
    pub fn new(length: usize) -> Series {
        let (date, stamp) = now_stamps();
        Series {
            length: length.max(1),
            records: Vec::new(),
            date,
            stamp,
        }
    }

    /// Wins, draws, losses so far.
    pub fn score(&self) -> (usize, usize, usize) {
        let count = |o| self.records.iter().filter(|r| r.outcome == o).count();
        (
            count(Outcome::Win),
            count(Outcome::Draw),
            count(Outcome::Loss),
        )
    }

    /// Points of the human player (1 per win, ½ per draw).
    pub fn points(&self) -> f32 {
        let (w, d, _) = self.score();
        w as f32 + d as f32 * 0.5
    }

    pub fn is_finished(&self) -> bool {
        self.records.len() >= self.length
    }

    /// "+2 =1 −0".
    pub fn score_label(&self) -> String {
        let (w, d, l) = self.score();
        format!("+{w} ={d} −{l}")
    }

    pub fn all_pgn(&self) -> String {
        self.records.iter().map(|r| r.pgn.as_str()).collect()
    }
}

/// Folder where games are saved: Documents/MyChess (or ~/MyChess).
pub fn save_dir() -> Option<std::path::PathBuf> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return None;
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)?;
    let docs = home.join("Documents");
    let base = if docs.is_dir() { docs } else { home };
    Some(base.join("MyChess"))
}

/// Writes `content` to `name` in the save folder and returns the full path.
pub fn save_file(name: &str, content: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = save_dir().ok_or_else(|| std::io::Error::other("no save folder"))?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Turns a name into something safe for a file name.
pub fn file_safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

/// Local date "YYYY.MM.DD" and a file stamp, from the system clock (UTC,
/// which is close enough for file names).
pub fn now_stamps() -> (String, String) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (
        format!("{y:04}.{m:02}.{d:02}"),
        format!(
            "{y:04}-{m:02}-{d:02}_{:02}h{:02}",
            tod / 3600,
            (tod / 60) % 60
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_and_progress() {
        let mut s = Series::new(4);
        for o in [Outcome::Win, Outcome::Draw, Outcome::Loss] {
            s.records.push(Record {
                outcome: o,
                pgn: String::new(),
            });
        }
        assert_eq!(s.score(), (1, 1, 1));
        assert_eq!(s.points(), 1.5);
        assert!(!s.is_finished());
    }

    #[test]
    fn dates() {
        let (d, st) = now_stamps();
        assert_eq!(d.len(), 10);
        assert!(st.contains('h'));
        assert_eq!(file_safe("L'Oracle"), "L_Oracle");
    }
}
