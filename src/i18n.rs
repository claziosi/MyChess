//! Interface languages. The French text written in the code is the key: `tr`
//! looks it up in `translations.rs`, which gives the other languages. A text
//! missing from the table shows in French (a test checks none is missing).
//!
//! ```ignore
//! tr("Réglages")                       // &'static str
//! tr!("Partie {n} sur {total}", n, total = series.len())   // String
//! ```
//! Placeholders are named, so each language can put them in its own order.
//! Texts kept in constants are marked with `n_` and translated where shown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Fr,
    Es,
    Pt,
    Zh,
    Ja,
}

impl Lang {
    /// In the order shown in the settings.
    pub const ALL: [Lang; 6] = [Lang::En, Lang::Fr, Lang::Es, Lang::Pt, Lang::Zh, Lang::Ja];

    /// The language's own name, as shown in the settings.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::Pt => "Português",
            Lang::Zh => "中文",
            Lang::Ja => "日本語",
        }
    }

    /// Code used in the preferences file.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::Pt => "pt",
            Lang::Zh => "zh",
            Lang::Ja => "ja",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Chinese and Japanese need a font with their characters.
    pub fn is_cjk(self) -> bool {
        matches!(self, Lang::Zh | Lang::Ja)
    }

    /// Languages written with a decimal comma.
    pub fn decimal_comma(self) -> bool {
        matches!(self, Lang::Fr | Lang::Es | Lang::Pt)
    }

    /// Column in `translations::STRINGS` (French is the key).
    fn column(self) -> Option<usize> {
        match self {
            Lang::Fr => None,
            Lang::En => Some(0),
            Lang::Es => Some(1),
            Lang::Pt => Some(2),
            Lang::Zh => Some(3),
            Lang::Ja => Some(4),
        }
    }
}

/// English unless the player chose another language (French in the tests,
/// which check French texts).
static CURRENT: AtomicU8 = AtomicU8::new(if cfg!(test) { 1 } else { 0 });

pub fn current() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize]
}

pub fn set(lang: Lang) {
    let i = Lang::ALL.iter().position(|&l| l == lang).unwrap_or(0);
    CURRENT.store(i as u8, Ordering::Relaxed);
}

fn table() -> &'static HashMap<&'static str, &'static [&'static str; 5]> {
    static TABLE: OnceLock<HashMap<&'static str, &'static [&'static str; 5]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        crate::translations::STRINGS
            .iter()
            .map(|(fr, other)| (*fr, other))
            .collect()
    })
}

/// `fr` in the current language.
pub fn tr(fr: &'static str) -> &'static str {
    tr_in(current(), fr)
}

pub fn tr_in(lang: Lang, fr: &'static str) -> &'static str {
    match lang
        .column()
        .and_then(|col| table().get(fr).map(|row| row[col]))
    {
        Some(t) => t,
        None => without_context(fr),
    }
}

/// A key can carry a context after `|` when one French word needs two
/// translations ("Annuler|coup": undo, not cancel); French shows the part
/// before it.
fn without_context(fr: &str) -> &str {
    fr.split('|').next().unwrap_or(fr)
}

/// Same as `tr` for a text that is not `'static` (it is returned as is when
/// the table does not have it).
pub fn tr_dyn(fr: &str) -> &str {
    match current()
        .column()
        .and_then(|col| table().get(fr).map(|row| row[col]))
    {
        Some(t) => t,
        None => without_context(fr),
    }
}

/// Marks a text for translation where it is written (in a constant); it is
/// translated with `tr` where it is shown.
pub const fn n_(fr: &'static str) -> &'static str {
    fr
}

/// Replaces each `{name}` of `template` by its value.
pub fn fill(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                match args.iter().find(|(n, _)| *n == name) {
                    Some((_, value)) => out.push_str(&value.to_string()),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A number with its decimals: "1,5" in French, "1.5" in English.
pub fn decimal(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if current().decimal_comma() {
        s.replace('.', ",")
    } else {
        s
    }
}

/// A move in standard notation with the piece letters of the current
/// language (French: R, D, T, F, C).
pub fn san(san: &str) -> String {
    san_in(current(), san)
}

fn san_in(lang: Lang, san: &str) -> String {
    let letters = match lang {
        Lang::Fr => ['R', 'D', 'T', 'F', 'C'],
        Lang::Es => ['R', 'D', 'T', 'A', 'C'],
        Lang::Pt => ['R', 'D', 'T', 'B', 'C'],
        Lang::En | Lang::Zh | Lang::Ja => return san.to_string(),
    };
    san.chars()
        .map(|c| match c {
            'K' => letters[0],
            'Q' => letters[1],
            'R' => letters[2],
            'B' => letters[3],
            'N' => letters[4],
            other => other,
        })
        .collect()
}

/// The decimal separator of the current language.
pub fn decimal_sep() -> char {
    if current().decimal_comma() {
        ','
    } else {
        '.'
    }
}

/// The full stop that ends a sentence.
pub fn period() -> &'static str {
    if current().is_cjk() {
        "。"
    } else {
        "."
    }
}

/// `tr!("…")` is `tr("…")`; with arguments, it fills the named
/// placeholders: `tr!("{who} réfléchit", who)` or `tr!("{n} min", n = x)`.
#[macro_export]
macro_rules! tr {
    (@value $name:ident) => {
        $name
    };
    (@value $name:ident $value:expr) => {
        $value
    };
    ($fr:literal) => {
        $crate::i18n::tr($fr)
    };
    ($fr:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::tr($fr),
            &[$((stringify!($name), &$crate::tr!(@value $name $($value)?) as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The French keys used in the code: `tr("…")`, `tr!("…"` and `n_("…")`.
    fn keys_in_code() -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs")
                || path
                    .file_name()
                    .is_some_and(|n| n == "translations.rs" || n == "i18n.rs")
            {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            // Tests may use French texts freely.
            let src = src.split("#[cfg(test)]\nmod tests").next().unwrap();
            for marker in ["tr(", "tr!(", "n_(", "tr_dyn("] {
                let mut rest = src;
                while let Some(i) = rest.find(marker) {
                    let before = rest[..i].chars().last();
                    rest = &rest[i + marker.len()..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    // The text may start on the next line.
                    let Some(r) = rest.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    rest = r;
                    let mut key = String::new();
                    let mut chars = rest.chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => key.push('\n'),
                                Some(c) => key.push(c),
                                None => {}
                            },
                            c => key.push(c),
                        }
                    }
                    keys.insert(key);
                }
            }
        }
        keys
    }

    #[test]
    fn every_text_is_translated() {
        let missing: Vec<_> = keys_in_code()
            .into_iter()
            .filter(|k| !table().contains_key(k.as_str()))
            .collect();
        assert!(missing.is_empty(), "missing translations: {missing:#?}");
    }

    #[test]
    fn no_unused_or_duplicate_translation() {
        let used = keys_in_code();
        let mut seen = BTreeSet::new();
        for (fr, _) in crate::translations::STRINGS {
            assert!(seen.insert(*fr), "duplicate: {fr}");
            assert!(used.contains(*fr), "unused: {fr}");
        }
    }

    fn placeholders(s: &str) -> BTreeSet<&str> {
        s.split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(n, _)| n))
            .collect()
    }

    #[test]
    fn translations_keep_the_placeholders() {
        for (fr, other) in crate::translations::STRINGS {
            for t in other.iter() {
                assert!(!t.is_empty(), "empty translation of {fr}");
                assert_eq!(placeholders(fr), placeholders(t), "{fr} -> {t}");
            }
        }
    }

    #[test]
    fn cjk_font_has_every_character() {
        let chars = include_str!("../assets/fonts/cjk-chars.txt");
        for (fr, other) in crate::translations::STRINGS {
            for t in &other[3..] {
                for c in t.chars().filter(|c| !c.is_ascii()) {
                    assert!(
                        chars.contains(c),
                        "{c} ({t}, from {fr}) is not in the CJK fonts: run tools/cjk_fonts.py"
                    );
                }
            }
        }
    }

    #[test]
    fn piece_letters_follow_the_language() {
        assert_eq!(san_in(Lang::Fr, "Nxe5+"), "Cxe5+");
        assert_eq!(san_in(Lang::Es, "Bb5"), "Ab5");
        assert_eq!(san_in(Lang::Es, "Kxe2"), "Rxe2");
        assert_eq!(san_in(Lang::Pt, "Rd1"), "Td1");
        assert_eq!(san_in(Lang::En, "e8=Q#"), "e8=Q#");
        assert_eq!(san_in(Lang::Fr, "e8=Q#"), "e8=D#");
    }

    #[test]
    fn languages_round_trip_through_their_code() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.code()), Some(l));
        }
        assert_eq!(tr_in(Lang::En, "Réglages"), "Settings");
        assert_eq!(tr_in(Lang::Fr, "Réglages"), "Réglages");
        assert_eq!(tr_in(Lang::Fr, "Annuler|coup"), "Annuler");
        assert_eq!(tr_in(Lang::En, "Annuler|coup"), "Undo");
    }

    #[test]
    fn fill_names() {
        assert_eq!(fill("{a} et {b}", &[("b", &2), ("a", &"x")]), "x et 2");
        assert_eq!(fill("{c}", &[]), "{c}");
        let n = 3;
        assert_eq!(crate::tr!("{n} min", n), "3 min");
    }
}
