//! The preferences, kept between launches in "reglages.txt" in MyChess's
//! folder (see `storage.rs`): one `key=value` per line. They are written
//! again as soon as one of them changes; unknown or wrong lines are ignored,
//! so an older or newer file never stops the app.

use super::*;
use crate::online::Speed;
use crate::review_ui::{Analyser, Depth};

const FILE: &str = "reglages.txt";

fn pref_path() -> Option<std::path::PathBuf> {
    storage::data_dir().map(|d| d.join(FILE))
}

// The desktop window is created before App. Share a single read so both
// start in the same mode, without opening a small window and resizing it.
fn initial_text() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        pref_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default()
    })
}

fn fullscreen_choice(text: &str) -> bool {
    text.lines()
        .rev()
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            match (key.trim(), value.trim()) {
                ("plein_ecran", "0") => Some(false),
                ("plein_ecran", "1") => Some(true),
                _ => None,
            }
        })
        .unwrap_or(true)
}

pub fn initial_fullscreen() -> bool {
    DESKTOP && fullscreen_choice(initial_text())
}

/// A value from a fixed list, by its name in the file.
pub(crate) fn pick<T: Copy>(v: &str, all: &[(&str, T)]) -> Option<T> {
    all.iter().find(|(n, _)| *n == v).map(|(_, t)| *t)
}

pub(crate) fn name_of<T: Copy + PartialEq>(t: T, all: &[(&'static str, T)]) -> &'static str {
    all.iter().find(|(_, x)| *x == t).map_or("", |(n, _)| n)
}

const PIECES: [(&str, PieceSet); 3] = [
    ("classiques", PieceSet::Classic),
    ("modernes", PieceSet::Modern),
    ("staunton", PieceSet::Staunton),
];
const BOARDS: [(&str, BoardTheme); 2] =
    [("noyer", BoardTheme::Walnut), ("erable", BoardTheme::Maple)];
const SIDES: [(&str, Side); 2] = [("blancs", Side::White), ("noirs", Side::Black)];
const SPEEDS: [(&str, Speed); 4] = [
    ("toutes", Speed::All),
    ("eclair", Speed::Lightning),
    ("blitz", Speed::Blitz),
    ("standard", Speed::Standard),
];
pub(crate) const ANALYSERS: [(&str, Analyser); 2] = [
    ("mychess", Analyser::MyChess),
    ("stockfish", Analyser::Stockfish),
];
pub(crate) const DEPTHS: [(&str, Depth); 3] = [
    ("rapide", Depth::Quick),
    ("normale", Depth::Normal),
    ("approfondie", Depth::Deep),
];
const KINDS: [(&str, Option<storage::GameKind>); 5] = [
    ("toutes", None),
    ("ordinateur", Some(storage::GameKind::Computer)),
    ("deux-joueurs", Some(storage::GameKind::TwoPlayers)),
    ("fics", Some(storage::GameKind::Fics)),
    ("lichess", Some(storage::GameKind::Lichess)),
];

fn tc_text(tc: Option<TimeControl>) -> String {
    tc.map_or("aucune".to_string(), |t| t.pgn())
}

fn parse_tc(v: &str) -> Option<Option<TimeControl>> {
    if v == "aucune" {
        return Some(None);
    }
    let (b, i) = v.split_once('+')?;
    let base_secs: u32 = b.parse().ok()?;
    let inc_secs: u32 = i.parse().ok()?;
    (base_secs > 0).then_some(Some(TimeControl {
        base_secs,
        inc_secs,
    }))
}

fn rival_text(r: Rival) -> String {
    match r {
        Rival::Bot(i) => format!("personnage:{i}"),
        Rival::Stockfish(SfStrength::Elo(e)) => format!("stockfish:{e}"),
        Rival::Stockfish(SfStrength::Full) => "stockfish:max".to_string(),
    }
}

fn parse_rival(v: &str) -> Option<Rival> {
    let (k, n) = v.split_once(':')?;
    match (k, n) {
        ("personnage", n) => n
            .parse()
            .ok()
            .filter(|&i| i < OPPONENTS.len())
            .map(Rival::Bot),
        ("stockfish", "max") => Some(Rival::Stockfish(SfStrength::Full)),
        ("stockfish", n) => n.parse().ok().map(|e| Rival::Stockfish(SfStrength::Elo(e))),
        _ => None,
    }
}

fn flag(b: bool) -> String {
    u8::from(b).to_string()
}

impl App {
    /// The preferences as the file's text.
    pub fn prefs_text(&self) -> String {
        let o = &self.online;
        let mut lines: Vec<(&str, String)> = vec![
            ("pieces", name_of(self.piece_set, &PIECES).into()),
            ("echiquier", name_of(self.board_theme, &BOARDS).into()),
            ("noirs_en_bas", flag(self.flipped)),
            ("resolution", self.resolution.to_string()),
            ("adversaire", rival_text(self.rival)),
            ("cadence", tc_text(self.tc)),
            ("cadence_perso", tc_text(Some(self.custom_tc))),
            ("serie", self.series.length.to_string()),
            ("couleur", name_of(self.human, &SIDES).into()),
            ("threads", self.threads.to_string()),
            ("nnue", flag(self.use_nnue)),
            ("threads_entrainement", self.training_threads.to_string()),
            ("parties_filtre", name_of(self.games_filter, &KINDS).into()),
            ("en_ligne_vitesse", name_of(o.speed, &SPEEDS).into()),
            (
                "en_ligne_classees",
                match o.rated_filter {
                    None => "toutes".into(),
                    Some(true) => "classees".into(),
                    Some(false) => "amicales".into(),
                },
            ),
            ("en_ligne_elo_min", o.min_rating.to_string()),
            ("en_ligne_elo_max", o.max_rating.to_string()),
            ("en_ligne_standard", flag(o.standard_only)),
            ("en_ligne_sans_ordinateurs", flag(o.hide_computers)),
            ("offre_minutes", o.seek_base.to_string()),
            ("ia_lichess_niveau", o.ai_level.to_string()),
            ("offre_increment", o.seek_inc.to_string()),
            ("offre_classee", flag(o.seek_rated)),
            (
                "offre_couleur",
                o.seek_color
                    .map_or("auto", |s| name_of(s, &SIDES))
                    .to_string(),
            ),
            ("offre_elo_min", o.seek_min.to_string()),
            ("offre_elo_max", o.seek_max.to_string()),
        ];
        // Without a choice, the interface follows the system's language.
        // ("langue=", written by earlier versions even without a choice, is
        // ignored so that those installs follow the system too.)
        if i18n::chosen() {
            lines.insert(0, ("langue_choisie", i18n::current().code().into()));
        }
        if DESKTOP {
            lines.push(("plein_ecran", flag(self.fullscreen)));
        }
        if let Some((a, d)) = self.review_choice {
            lines.push(("analyse_moteur", name_of(a, &ANALYSERS).into()));
            lines.push(("analyse_profondeur", name_of(d, &DEPTHS).into()));
        }
        let mut s = String::from("# Réglages de MyChess (écrits par l'application)\n");
        for (k, v) in lines {
            s.push_str(&format!("{k}={v}\n"));
        }
        s
    }

    /// Reads the preferences file, if there is one.
    pub fn load_prefs(&mut self) {
        self.apply_prefs(initial_text());
        self.prefs_written = self.prefs_text();
    }

    pub fn apply_prefs(&mut self, text: &str) {
        let mut review = (None, None);
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            let num = || v.parse::<u32>().ok();
            let on = v == "1";
            let o = &mut self.online;
            match k.trim() {
                "langue_choisie" => {
                    if let Some(l) = i18n::Lang::from_code(v) {
                        i18n::set(l);
                    }
                }
                "pieces" => self.piece_set = pick(v, &PIECES).unwrap_or(self.piece_set),
                "echiquier" => self.board_theme = pick(v, &BOARDS).unwrap_or(self.board_theme),
                "noirs_en_bas" => self.flipped = on,
                "resolution" => {
                    if let Some(r) = num().filter(|r| (100..=4000).contains(r)) {
                        self.resolution = r as u16;
                    }
                }
                "adversaire" => {
                    if let Some(r) = parse_rival(v) {
                        // Stockfish only where this build has it.
                        if matches!(r, Rival::Bot(_)) || self.stockfish_source.is_some() {
                            self.rival = r;
                        }
                    }
                }
                "cadence" => self.tc = parse_tc(v).unwrap_or(self.tc),
                "cadence_perso" => {
                    if let Some(Some(tc)) = parse_tc(v) {
                        self.custom_tc = tc;
                    }
                }
                "serie" => {
                    if let Some(n) = num().filter(|n| (1..=1000).contains(n)) {
                        self.series = Series::new(n as usize);
                    }
                }
                "couleur" => self.human = pick(v, &SIDES).unwrap_or(self.human),
                "threads" => {
                    if let Some(n) = num() {
                        self.threads = (n as usize).clamp(1, max_threads());
                    }
                }
                "nnue" => self.use_nnue = on && self.nnue.is_some(),
                "threads_entrainement" => {
                    if let Some(n) = num() {
                        self.training_threads = (n as usize).clamp(1, max_threads());
                    }
                }
                "parties_filtre" => {
                    self.games_filter = pick(v, &KINDS).unwrap_or(self.games_filter)
                }
                "en_ligne_vitesse" => o.speed = pick(v, &SPEEDS).unwrap_or(o.speed),
                "en_ligne_classees" => {
                    o.rated_filter = match v {
                        "classees" => Some(true),
                        "amicales" => Some(false),
                        _ => None,
                    }
                }
                "en_ligne_elo_min" => o.min_rating = num().unwrap_or(o.min_rating),
                "en_ligne_elo_max" => o.max_rating = num().unwrap_or(o.max_rating),
                "en_ligne_standard" => o.standard_only = on,
                "en_ligne_sans_ordinateurs" => o.hide_computers = on,
                "offre_minutes" => o.seek_base = num().unwrap_or(o.seek_base),
                "ia_lichess_niveau" => o.ai_level = num().unwrap_or(o.ai_level).clamp(1, 8),
                "offre_increment" => o.seek_inc = num().unwrap_or(o.seek_inc),
                "offre_classee" => o.seek_rated = on,
                "offre_couleur" => o.seek_color = pick(v, &SIDES),
                "offre_elo_min" => o.seek_min = num().unwrap_or(o.seek_min),
                "offre_elo_max" => o.seek_max = num().unwrap_or(o.seek_max),
                "analyse_moteur" => review.0 = pick(v, &ANALYSERS),
                "analyse_profondeur" => review.1 = pick(v, &DEPTHS),
                _ => {}
            }
        }
        if let (Some(a), Some(d)) = review {
            self.review_choice = Some((a, d));
        }
        // The board shows the side chosen for the next game.
        self.flipped = self.flipped || self.human == Side::Black;
    }

    /// Writes the preferences when one changed. Called every frame.
    pub fn prefs_tick(&mut self) {
        if let Some(r) = self.review.as_ref() {
            let c = r.choice();
            if self.review_choice != Some(c) {
                self.review_choice = Some(c);
            }
        }
        let text = self.prefs_text();
        if text == self.prefs_written {
            return;
        }
        if let Some(path) = pref_path() {
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let tmp = path.with_extension("txt.tmp");
            if std::fs::write(&tmp, &text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        // Tried once per change, even if the folder can't be written.
        self.prefs_written = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_starts_fullscreen_unless_windowed_was_selected() {
        assert!(fullscreen_choice("resolution=750\n"));
        assert!(fullscreen_choice("plein_ecran=invalide"));
        assert!(!fullscreen_choice("plein_ecran = 0\nresolution=1000"));
        assert!(fullscreen_choice("plein_ecran=0\nplein_ecran=1"));
    }

    #[test]
    fn values_round_trip() {
        assert_eq!(parse_tc("aucune"), Some(None));
        assert_eq!(parse_tc("300+3"), Some(Some(TimeControl::new(5, 3))));
        assert_eq!(parse_tc("x"), None);
        for r in [
            Rival::Bot(0),
            Rival::Bot(9),
            Rival::Stockfish(SfStrength::Elo(2600)),
            Rival::Stockfish(SfStrength::Full),
        ] {
            assert_eq!(parse_rival(&rival_text(r)), Some(r));
        }
        assert_eq!(parse_rival("personnage:99"), None);
        assert_eq!(pick("erable", &BOARDS), Some(BoardTheme::Maple));
        assert_eq!(name_of(Some(storage::GameKind::Fics), &KINDS), "fics");
    }
}
