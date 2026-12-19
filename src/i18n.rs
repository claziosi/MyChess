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
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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

/// The system's language at launch (`follow_system`), or the one the player
/// chose; English when the system's is not one of ours (French in the tests,
/// which check French texts).
static CURRENT: AtomicU8 = AtomicU8::new(if cfg!(test) { 1 } else { 0 });

/// True once the player chose a language (in the settings or in the
/// preferences file): only then is it kept in the preferences, so the
/// interface follows the system's language until a choice is made.
static CHOSEN: AtomicBool = AtomicBool::new(false);

pub fn current() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize]
}

/// Shows the interface in `lang` without saving it as the player's choice.
pub fn show(lang: Lang) {
    store(lang);
}

fn store(lang: Lang) {
    let i = Lang::ALL.iter().position(|&l| l == lang).unwrap_or(0);
    CURRENT.store(i as u8, Ordering::Relaxed);
}

/// The player's choice.
pub fn set(lang: Lang) {
    store(lang);
    CHOSEN.store(true, Ordering::Relaxed);
}

/// Whether the language was chosen rather than taken from the system.
pub fn chosen() -> bool {
    CHOSEN.load(Ordering::Relaxed)
}

/// Shows the interface in the system's language, or in English when MyChess
/// does not have it. Called at launch, before the preferences are read.
pub fn follow_system() {
    store(from_tags(system::languages()).unwrap_or(Lang::En));
}

/// The first of the system's preferred languages that MyChess has.
fn from_tags<I: IntoIterator<Item = String>>(tags: I) -> Option<Lang> {
    tags.into_iter().find_map(|t| from_tag(&t))
}

/// "fr", "fr-CH", "fr_CH.UTF-8", "zh-Hans-CN", "pt_BR@euro"… → its language.
fn from_tag(tag: &str) -> Option<Lang> {
    let code = tag
        .trim()
        .split(['-', '_', '.', '@'])
        .next()?
        .to_ascii_lowercase();
    Lang::from_code(&code)
}

/// The languages the system prefers, best first.
mod system {
    /// macOS and iOS: the list in System Settings › Language & Region.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub fn languages() -> Vec<String> {
        use std::ffi::{c_char, c_void, CStr};
        type CFIndex = isize;
        const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            fn CFLocaleCopyPreferredLanguages() -> *const c_void;
            fn CFArrayGetCount(array: *const c_void) -> CFIndex;
            fn CFArrayGetValueAtIndex(array: *const c_void, i: CFIndex) -> *const c_void;
            fn CFStringGetCString(
                s: *const c_void,
                buf: *mut c_char,
                size: CFIndex,
                encoding: u32,
            ) -> u8;
            fn CFRelease(cf: *const c_void);
        }
        let mut out = Vec::new();
        // SAFETY: the array comes from a Copy function and is released once;
        // its values are CFStrings, copied into a zeroed buffer of the size
        // given.
        unsafe {
            let array = CFLocaleCopyPreferredLanguages();
            if array.is_null() {
                return out;
            }
            for i in 0..CFArrayGetCount(array) {
                let s = CFArrayGetValueAtIndex(array, i);
                let mut buf = [0 as c_char; 64];
                if !s.is_null()
                    && CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as CFIndex, UTF8) != 0
                {
                    out.push(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned());
                }
            }
            CFRelease(array);
        }
        out
    }

    /// Windows: the display language of the user's account.
    #[cfg(windows)]
    pub fn languages() -> Vec<String> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // SAFETY: no arguments, returns a LANGID.
        let id = unsafe { GetUserDefaultUILanguage() };
        // The primary language is in the low 10 bits.
        let code = match id & 0x3ff {
            0x09 => "en",
            0x0c => "fr",
            0x0a => "es",
            0x16 => "pt",
            0x04 => "zh",
            0x11 => "ja",
            _ => return Vec::new(),
        };
        vec![code.to_string()]
    }

    /// Android: the device's language (`Locale.getDefault()`).
    #[cfg(target_os = "android")]
    pub fn languages() -> Vec<String> {
        use macroquad::miniquad::native::android::attach_jni_env;
        use std::ffi::CStr;
        // SAFETY: JNI calls on java.util.Locale, a system class, as
        // external.rs does for the assets; every exception is cleared and
        // the string's characters are released.
        unsafe {
            let env = attach_jni_env();
            let f = &**env;
            let (Some(find_class), Some(static_mid), Some(call_static), Some(mid), Some(call)) = (
                f.FindClass,
                f.GetStaticMethodID,
                f.CallStaticObjectMethod,
                f.GetMethodID,
                f.CallObjectMethod,
            ) else {
                return Vec::new();
            };
            let failed = || {
                let thrown = f.ExceptionCheck.is_some_and(|c| c(env) != 0);
                if thrown {
                    if let Some(clear) = f.ExceptionClear {
                        clear(env);
                    }
                }
                thrown
            };
            let class = find_class(env, c"java/util/Locale".as_ptr());
            if failed() || class.is_null() {
                return Vec::new();
            }
            let get_default = static_mid(
                env,
                class,
                c"getDefault".as_ptr(),
                c"()Ljava/util/Locale;".as_ptr(),
            );
            if failed() || get_default.is_null() {
                return Vec::new();
            }
            let locale = call_static(env, class, get_default);
            if failed() || locale.is_null() {
                return Vec::new();
            }
            let to_tag = mid(
                env,
                class,
                c"toLanguageTag".as_ptr(),
                c"()Ljava/lang/String;".as_ptr(),
            );
            if failed() || to_tag.is_null() {
                return Vec::new();
            }
            let tag = call(env, locale, to_tag);
            if failed() || tag.is_null() {
                return Vec::new();
            }
            let (Some(get_chars), Some(release)) = (f.GetStringUTFChars, f.ReleaseStringUTFChars)
            else {
                return Vec::new();
            };
            let chars = get_chars(env, tag, std::ptr::null_mut());
            if chars.is_null() {
                return Vec::new();
            }
            let s = CStr::from_ptr(chars).to_string_lossy().into_owned();
            release(env, tag, chars);
            vec![s]
        }
    }

    /// Linux and others: the locale variables, in the order gettext reads
    /// them ("C" and "POSIX" name no language).
    #[cfg(not(any(target_os = "macos", target_os = "ios", windows, target_os = "android")))]
    pub fn languages() -> Vec<String> {
        let mut out = Vec::new();
        for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(v) = std::env::var(var) {
                out.extend(
                    v.split(':')
                        .filter(|t| {
                            !t.is_empty() && *t != "C" && !t.starts_with("C.") && *t != "POSIX"
                        })
                        .map(str::to_string),
                );
            }
        }
        out
    }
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
    fn system_language_tags() {
        assert_eq!(from_tag("fr"), Some(Lang::Fr));
        assert_eq!(from_tag("fr-CH"), Some(Lang::Fr));
        assert_eq!(from_tag("fr_CH.UTF-8"), Some(Lang::Fr));
        assert_eq!(from_tag("pt_BR@euro"), Some(Lang::Pt));
        assert_eq!(from_tag("zh-Hans-CN"), Some(Lang::Zh));
        assert_eq!(from_tag("JA_jp"), Some(Lang::Ja));
        assert_eq!(from_tag("de-CH"), None);
        assert_eq!(from_tag(""), None);
        // The first language MyChess has wins.
        let tags = ["de-CH", "es-ES", "en-GB"].map(String::from);
        assert_eq!(from_tags(tags), Some(Lang::Es));
        assert_eq!(from_tags(Vec::<String>::new()), None);
    }

    #[test]
    fn fill_names() {
        assert_eq!(fill("{a} et {b}", &[("b", &2), ("a", &"x")]), "x et 2");
        assert_eq!(fill("{c}", &[]), "{c}");
        let n = 3;
        assert_eq!(crate::tr!("{n} min", n), "3 min");
    }
}
