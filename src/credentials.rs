//! The FICS account and the Lichess token remembered between sessions.
//!
//! - The handle and the options are in a small settings file.
//! - The password is in the system's keychain on macOS, iOS (Keychain) and
//!   Windows (Credential Manager). On Linux and Android it goes to a file
//!   only this user (Linux, permissions 600) or this app (Android private
//!   storage) can read. It is never written in the project's folders.

use std::path::PathBuf;

const SERVICE: &str = "MyChess FICS";

/// Folder for the app's private settings.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "android") {
        // The app's own internal storage (private to the app; the package
        // name is the one of Cargo.toml's Android section).
        return Some(PathBuf::from("/data/data/io.naja.mychess/files"));
    }
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("MyChess"));
    }
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        return std::env::var_os("HOME")
            .map(|p| PathBuf::from(p).join("Library/Application Support/MyChess"));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("mychess"))
}

/// What is remembered (the password apart).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub user: String,
    pub remember: bool,
    pub timeseal: bool,
    /// The server chosen in the "En ligne" tab: "fics" or "lichess".
    pub server: String,
    /// Keep the Lichess token (in the same secure store as the password).
    pub lichess_remember: bool,
}

pub fn load() -> Saved {
    let mut s = Saved {
        timeseal: true,
        ..Saved::default()
    };
    let Some(text) = config_dir().and_then(|d| std::fs::read_to_string(d.join("fics.txt")).ok())
    else {
        return s;
    };
    for line in text.lines() {
        match line.split_once('=') {
            Some(("user", v)) => s.user = v.trim().to_string(),
            Some(("remember", v)) => s.remember = v.trim() == "1",
            Some(("timeseal", v)) => s.timeseal = v.trim() != "0",
            Some(("server", v)) => s.server = v.trim().to_string(),
            Some(("lichess_remember", v)) => s.lichess_remember = v.trim() == "1",
            _ => {}
        }
    }
    s
}

pub fn save(s: &Saved) {
    let Some(dir) = config_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let text = format!(
        "user={}\nremember={}\ntimeseal={}\nserver={}\nlichess_remember={}\n",
        if s.remember { s.user.as_str() } else { "" },
        u8::from(s.remember),
        u8::from(s.timeseal),
        s.server,
        u8::from(s.lichess_remember)
    );
    let _ = std::fs::write(dir.join("fics.txt"), text);
}

#[cfg(any(target_os = "macos", target_os = "ios", windows))]
mod store {
    use super::SERVICE;

    pub fn get(user: &str) -> Option<String> {
        keyring::Entry::new(SERVICE, user).ok()?.get_password().ok()
    }

    pub fn set(user: &str, password: &str) -> bool {
        keyring::Entry::new(SERVICE, user)
            .and_then(|e| e.set_password(password))
            .is_ok()
    }

    pub fn delete(user: &str) {
        if let Ok(e) = keyring::Entry::new(SERVICE, user) {
            let _ = e.delete_credential();
        }
    }

    pub const WHERE: &str = if cfg!(windows) {
        crate::i18n::n_("Gestionnaire d'identification Windows")
    } else {
        crate::i18n::n_("trousseau du système")
    };
}

#[cfg(not(any(target_os = "macos", target_os = "ios", windows)))]
mod store {
    //! A private file (no system keychain is used here).
    use super::{config_dir, SERVICE};
    use std::path::PathBuf;

    fn path(user: &str) -> Option<PathBuf> {
        let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        config_dir().map(|d| d.join(format!("fics-{safe}.secret")))
    }

    pub fn get(user: &str) -> Option<String> {
        let text = std::fs::read_to_string(path(user)?).ok()?;
        let (svc, pw) = text.split_once('\n')?;
        (svc == SERVICE).then(|| pw.trim_end_matches('\n').to_string())
    }

    pub fn set(user: &str, password: &str) -> bool {
        let Some(p) = path(user) else {
            return false;
        };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let ok = std::fs::write(&p, format!("{SERVICE}\n{password}\n")).is_ok();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        }
        ok
    }

    pub fn delete(user: &str) {
        if let Some(p) = path(user) {
            let _ = std::fs::remove_file(p);
        }
    }

    pub const WHERE: &str = if cfg!(target_os = "android") {
        crate::i18n::n_("stockage privé de l'application")
    } else {
        crate::i18n::n_("fichier privé (~/.config/mychess)")
    };
}

/// Where the password is kept, for the interface.
pub const PASSWORD_STORE: &str = store::WHERE;

pub fn password(user: &str) -> Option<String> {
    if user.is_empty() {
        return None;
    }
    store::get(user)
}

pub fn set_password(user: &str, password: &str) -> bool {
    !user.is_empty() && store::set(user, password)
}

pub fn forget(user: &str) {
    if !user.is_empty() {
        store::delete(user);
    }
}

/// The single Lichess token of the first version (before profiles): read
/// once to fill the token field, then moved to its profile.
const LICHESS_ENTRY: &str = "lichess-token";

pub fn legacy_lichess_token() -> Option<String> {
    store::get(LICHESS_ENTRY).filter(|t| !t.is_empty())
}

pub fn forget_legacy_lichess_token() {
    store::delete(LICHESS_ENTRY);
}

// ----- remembered profiles -----------------------------------------------------
//
// The accounts remembered for a one-click login: their names in
// `profiles.txt` ("lichess=Name", "fics=Name"), their secrets (Lichess
// token, FICS password) in the secure store, never in that file.

/// Store entry of a Lichess profile's token (letters and digits only, so
/// that every name gets its own entry, whatever the store).
fn lichess_entry(name: &str) -> String {
    let hex: String = name
        .to_lowercase()
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("lichess{hex}")
}

/// Names remembered for a server ("lichess" or "fics"), in login order.
pub fn profiles(server: &str) -> Vec<String> {
    let Some(text) =
        config_dir().and_then(|d| std::fs::read_to_string(d.join("profiles.txt")).ok())
    else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| *k == server)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect()
}

fn write_profiles(all: &[(String, String)]) {
    let Some(dir) = config_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let text: String = all.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let _ = std::fs::write(dir.join("profiles.txt"), text);
}

fn all_profiles() -> Vec<(String, String)> {
    ["lichess", "fics"]
        .iter()
        .flat_map(|s| profiles(s).into_iter().map(move |n| (s.to_string(), n)))
        .collect()
}

/// Remembers a profile (most recent first).
pub fn add_profile(server: &str, name: &str) {
    let mut all = all_profiles();
    all.retain(|(k, v)| !(k == server && v.eq_ignore_ascii_case(name)));
    all.insert(0, (server.to_string(), name.to_string()));
    write_profiles(&all);
}

/// Forgets a profile and its secret.
pub fn remove_profile(server: &str, name: &str) {
    let mut all = all_profiles();
    all.retain(|(k, v)| !(k == server && v.eq_ignore_ascii_case(name)));
    write_profiles(&all);
    if server == "lichess" {
        store::delete(&lichess_entry(name));
    } else {
        forget(name);
    }
}

pub fn lichess_token(name: &str) -> Option<String> {
    store::get(&lichess_entry(name)).filter(|t| !t.is_empty())
}

pub fn set_lichess_token(name: &str, token: &str) -> bool {
    !name.is_empty() && store::set(&lichess_entry(name), token)
}
