//! Games and preferences kept on the computer, between launches.
//!
//! - Every game played is saved by itself, as a PGN file, in the "parties"
//!   folder of MyChess's folder (Documents/MyChess on a computer, next to the
//!   NNUE training; the app's private storage on phones). A tag
//!   `[MyChessMode "..."]` says how it was played: against the computer, two
//!   players on this device, online on FICS or on Lichess.
//! - The preferences are in "reglages.txt" in the same folder (one
//!   `key=value` per line, see `prefs.rs`).

use crate::i18n::tr;
use std::path::{Path, PathBuf};

use chess_engine::{Game, Position};

/// MyChess's folder: Documents/MyChess (or ~/MyChess) on a computer, the
/// app's private storage on Android and iOS.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MYCHESS_DATA_DIR") {
        return Some(PathBuf::from(d));
    }
    crate::series::save_dir().or_else(crate::credentials::config_dir)
}

/// Folder of the saved games.
pub fn games_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("parties"))
}

/// How a game was played.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameKind {
    /// Against one of the characters or Stockfish (engine matches too).
    Computer,
    /// Two people on this device.
    TwoPlayers,
    /// Online on FICS (freechess.org).
    Fics,
    /// Online on Lichess (lichess.org).
    Lichess,
}

impl GameKind {
    pub const ALL: [GameKind; 4] = [
        GameKind::Computer,
        GameKind::TwoPlayers,
        GameKind::Fics,
        GameKind::Lichess,
    ];

    /// Value of the `MyChessMode` tag (also in the file names).
    pub fn tag(self) -> &'static str {
        match self {
            GameKind::Computer => "ordinateur",
            GameKind::TwoPlayers => "deux-joueurs",
            GameKind::Fics => "fics",
            GameKind::Lichess => "lichess",
        }
    }

    pub fn from_tag(s: &str) -> Option<GameKind> {
        GameKind::ALL.into_iter().find(|k| k.tag() == s)
    }

    /// "Ordinateur", "Deux joueurs", "FICS", "Lichess".
    pub fn label(self) -> &'static str {
        match self {
            GameKind::Computer => tr("Ordinateur"),
            GameKind::TwoPlayers => tr("Deux joueurs"),
            GameKind::Fics => "FICS",
            GameKind::Lichess => "Lichess",
        }
    }
}

/// A game found in the folder (its tags; the moves are read when opened).
#[derive(Clone, Debug)]
pub struct SavedGame {
    pub path: PathBuf,
    pub kind: Option<GameKind>,
    pub white: String,
    pub black: String,
    pub result: String,
    pub date: String,
    pub termination: String,
    pub time_control: String,
    /// Time left on each clock ("white/black" in seconds) when the game
    /// was last saved, for a game with clocks (tag MyChessClock).
    pub clock: String,
    /// Full moves played.
    pub moves: usize,
    /// Scores out of 100 (White, Black) when the game was analysed.
    pub analysis: Option<(u32, u32)>,
}

/// The tags of a PGN game.
pub fn tags(pgn: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in pgn.lines() {
        let line = line.trim();
        if !line.starts_with('[') {
            if !line.is_empty() {
                break;
            }
            continue;
        }
        let inner = line.trim_start_matches('[').trim_end_matches(']');
        if let Some((k, v)) = inner.split_once(' ') {
            out.push((k.to_string(), v.trim().trim_matches('"').to_string()));
        }
    }
    out
}

fn tag<'a>(tags: &'a [(String, String)], name: &str) -> &'a str {
    tags.iter()
        .find(|(k, _)| k == name)
        .map_or("", |(_, v)| v.as_str())
}

/// The moves (SAN) of a PGN game: comments, variations, move numbers, NAGs
/// and the result are left out.
fn san_tokens(pgn: &str) -> Vec<String> {
    let body: String = pgn
        .lines()
        .filter(|l| !l.trim_start().starts_with('['))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = Vec::new();
    let mut depth_brace = 0;
    let mut depth_paren = 0;
    let mut cleaned = String::new();
    for c in body.chars() {
        match c {
            '{' => depth_brace += 1,
            '}' => depth_brace = (depth_brace - 1).max(0),
            '(' if depth_brace == 0 => depth_paren += 1,
            ')' if depth_brace == 0 => depth_paren = (depth_paren - 1).max(0),
            _ if depth_brace == 0 && depth_paren == 0 => cleaned.push(c),
            _ => {}
        }
    }
    for tok in cleaned.split_whitespace() {
        // "12." / "12..." / "12.e4"
        let tok = tok.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        if tok.is_empty() || tok.starts_with('$') || matches!(tok, "1-0" | "0-1" | "1/2-1/2" | "*")
        {
            continue;
        }
        out.push(tok.to_string());
    }
    out
}

/// A game rebuilt from its PGN (moves the board doesn't accept stop it).
/// Number of moves written in a game (half-moves).
pub fn san_count(pgn: &str) -> usize {
    san_tokens(pgn).len()
}

pub fn game_from_pgn(pgn: &str) -> Game {
    let t = tags(pgn);
    let mut game = match tag(&t, "FEN") {
        "" => Game::new(),
        fen => Position::from_fen(fen).map_or_else(|_| Game::new(), Game::from_position),
    };
    for san in san_tokens(pgn) {
        let Some(m) = crate::fics::san_to_move(game.position(), &san) else {
            break;
        };
        if game.play(m).is_err() {
            break;
        }
    }
    game
}

pub fn summary(path: &Path, text: &str) -> SavedGame {
    let t = tags(text);
    SavedGame {
        path: path.to_path_buf(),
        kind: GameKind::from_tag(tag(&t, "MyChessMode")),
        white: tag(&t, "White").to_string(),
        black: tag(&t, "Black").to_string(),
        result: tag(&t, "Result").to_string(),
        date: tag(&t, "Date").to_string(),
        termination: tag(&t, "Termination").to_string(),
        time_control: tag(&t, "TimeControl").to_string(),
        clock: tag(&t, "MyChessClock").to_string(),
        moves: san_tokens(text).len().div_ceil(2),
        analysis: analysis_scores(path),
    }
}

/// The scores of a game's analysis, read from the head of its file.
fn analysis_scores(game: &Path) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(analysis_path(game)).ok()?;
    let get = |k: &str| {
        text.lines()
            .take(8)
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.parse().ok())
    };
    Some((get("score_blancs=")?, get("score_noirs=")?))
}

/// The saved games, newest first.
pub fn list_games() -> Vec<SavedGame> {
    let Some(dir) = games_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pgn")))
        .map(|p| {
            let t = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (t, p)
        })
        .collect();
    // The file names start with the date and time the game began.
    files.sort_by(|a, b| b.1.file_name().cmp(&a.1.file_name()).then(b.0.cmp(&a.0)));
    files
        .into_iter()
        .filter_map(|(_, p)| std::fs::read_to_string(&p).ok().map(|t| summary(&p, &t)))
        .collect()
}

/// A new file name for a game starting now: "2026-12-10_06h42m05_fics_A-B.pgn".
pub fn new_game_path(kind: GameKind, white: &str, black: &str) -> Option<PathBuf> {
    let dir = games_dir()?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (_, stamp) = crate::series::now_stamps();
    let base = format!(
        "{stamp}m{:02}_{}_{}-{}",
        secs % 60,
        kind.tag(),
        crate::series::file_safe(white),
        crate::series::file_safe(black)
    );
    let mut path = dir.join(format!("{base}.pgn"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.pgn"));
        n += 1;
    }
    Some(path)
}

/// Writes a game (creates the folder if needed).
pub fn write_game(path: &Path, pgn: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Write then rename: a crash never leaves half a file.
    let tmp = path.with_extension("pgn.tmp");
    std::fs::write(&tmp, pgn)?;
    std::fs::rename(&tmp, path)
}

/// The analysis of a game, kept next to it ("<game>.analyse"), so it is
/// shown again without searching anew. The positions' evaluations are kept
/// (the review is rebuilt from them), not the review itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedAnalysis {
    /// "Stockfish · normale".
    pub label: String,
    /// Names of the analyser and depth (as in the preferences).
    pub analyser: String,
    pub depth: String,
    /// The moves analysed (UCI): the analysis only fits this game.
    pub moves: Vec<String>,
    /// Scores out of 100 of White and Black.
    pub scores: (u32, u32),
    /// One per position: "cp:35" or "mat:-2", best move and main line (UCI).
    pub evals: Vec<(String, String, Vec<String>)>,
}

/// File of a game's analysis.
pub fn analysis_path(game: &Path) -> PathBuf {
    game.with_extension("analyse")
}

pub fn write_analysis(game: &Path, a: &SavedAnalysis) -> std::io::Result<()> {
    let mut s = String::from("# Analyse MyChess (écrite par l'application)\n");
    s.push_str(&format!("moteur={}\n", a.label));
    s.push_str(&format!("analyseur={}\n", a.analyser));
    s.push_str(&format!("profondeur={}\n", a.depth));
    s.push_str(&format!(
        "score_blancs={}\nscore_noirs={}\n",
        a.scores.0, a.scores.1
    ));
    s.push_str(&format!("coups={}\n", a.moves.join(" ")));
    for (eval, best, pv) in &a.evals {
        s.push_str(&format!("position={eval}|{best}|{}\n", pv.join(" ")));
    }
    let path = analysis_path(game);
    let tmp = path.with_extension("analyse.tmp");
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, &path)
}

pub fn read_analysis(game: &Path) -> Option<SavedAnalysis> {
    let text = std::fs::read_to_string(analysis_path(game)).ok()?;
    let mut a = SavedAnalysis::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "moteur" => a.label = v.to_string(),
            "analyseur" => a.analyser = v.to_string(),
            "profondeur" => a.depth = v.to_string(),
            "score_blancs" => a.scores.0 = v.parse().unwrap_or(0),
            "score_noirs" => a.scores.1 = v.parse().unwrap_or(0),
            "coups" => a.moves = v.split_whitespace().map(String::from).collect(),
            "position" => {
                let mut parts = v.splitn(3, '|');
                let eval = parts.next().unwrap_or("").to_string();
                let best = parts.next().unwrap_or("").to_string();
                let pv = parts
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(String::from)
                    .collect();
                a.evals.push((eval, best, pv));
            }
            _ => {}
        }
    }
    (a.evals.len() == a.moves.len() + 1).then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pgn_round_trip() {
        let mut g = Game::new();
        for m in ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "e1g1"] {
            g.play_uci(m).unwrap();
        }
        let pgn = g.to_pgn(
            &[
                ("White", "Ana".to_string()),
                ("Black", "Bob".to_string()),
                ("MyChessMode", GameKind::Fics.tag().to_string()),
            ],
            "*",
        );
        let back = game_from_pgn(&pgn);
        assert_eq!(back.ply_count(), 7);
        assert_eq!(back.position().hash(), g.position().hash());
        let s = summary(Path::new("x.pgn"), &pgn);
        assert_eq!(s.kind, Some(GameKind::Fics));
        assert_eq!(s.white, "Ana");
        assert_eq!(s.moves, 4);
        assert_eq!(s.result, "*");
    }

    #[test]
    fn analysis_round_trip() {
        let d = std::env::temp_dir().join(format!("mychess-an-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let game = d.join("g.pgn");
        let a = SavedAnalysis {
            label: "Stockfish · normale".into(),
            analyser: "stockfish".into(),
            depth: "normale".into(),
            moves: vec!["e2e4".into()],
            scores: (91, 64),
            evals: vec![
                (
                    "cp:30".into(),
                    "e2e4".into(),
                    vec!["e2e4".into(), "e7e5".into()],
                ),
                ("mat:-2".into(), String::new(), vec![]),
            ],
        };
        write_analysis(&game, &a).unwrap();
        assert_eq!(read_analysis(&game), Some(a));
        assert_eq!(analysis_scores(&game), Some((91, 64)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn comments_and_variations_are_skipped() {
        let pgn = "[White \"a\"]\n\n1. e4 {best} e5 (1... c5 2. Nf3) 2. Nf3 $1 Nc6 1-0\n";
        let g = game_from_pgn(pgn);
        assert_eq!(g.ply_count(), 4);
    }
}
