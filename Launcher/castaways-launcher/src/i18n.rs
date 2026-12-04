//! English or Spanish. The flag in the window's top bar switches it and the choice is remembered
//! (launcher-language.txt in the default data folder, next to the data-folder note); until the
//! player picks one, it follows the system's display language.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::layout::Layout;

const FILE: &str = "launcher-language.txt";
const UNSET: u8 = 0;
const ENGLISH: u8 = 1;
const SPANISH: u8 = 2;

static LANGUAGE: AtomicU8 = AtomicU8::new(UNSET);

fn initial() -> u8 {
    let pick = |text: &str| match text.trim().to_ascii_lowercase().as_str() {
        "es" => Some(SPANISH),
        "en" => Some(ENGLISH),
        _ => None,
    };
    if let Some(language) = std::env::var("CASTAWAYS_LAUNCHER_LANG").ok().as_deref().and_then(pick) {
        return language;
    }
    if let Some(language) = std::fs::read_to_string(Layout::default_home().join(FILE)).ok().as_deref().and_then(pick) {
        return language;
    }
    if system_is_spanish() { SPANISH } else { ENGLISH }
}

#[cfg(windows)]
fn system_is_spanish() -> bool {
    // SAFETY: no arguments; returns the user's UI language id.
    let windows = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    windows & 0x3ff == 0x0a // 0x0a = LANG_SPANISH
}

/// macOS: the first of the user's preferred languages ("es", "es-AR", ...).
#[cfg(target_os = "macos")]
fn system_is_spanish() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).split('"').nth(1).map(str::to_owned))
        .is_some_and(|first| first.starts_with("es"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_is_spanish() -> bool {
    std::env::var("LANG").is_ok_and(|lang| lang.starts_with("es"))
}

/// True when the launcher speaks Spanish.
pub fn spanish() -> bool {
    let mut language = LANGUAGE.load(Ordering::Relaxed);
    if language == UNSET {
        language = initial();
        LANGUAGE.store(language, Ordering::Relaxed);
    }
    language == SPANISH
}

/// Switches the language and remembers it for the next start.
pub fn set_spanish(spanish: bool) {
    LANGUAGE.store(if spanish { SPANISH } else { ENGLISH }, Ordering::Relaxed);
    let home = Layout::default_home();
    let _ = std::fs::create_dir_all(&home);
    let _ = std::fs::write(home.join(FILE), if spanish { "es" } else { "en" });
}

/// The text in the launcher's language.
pub fn tr(english: &'static str, spanish_text: &'static str) -> &'static str {
    if spanish() { spanish_text } else { english }
}
