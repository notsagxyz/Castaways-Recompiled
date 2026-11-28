//! English or Spanish. The flag in the window's top bar switches it and the choice is remembered
//! (launcher-language.txt in the default data folder, next to the data-folder note); until the
//! player picks one, it follows the Windows display language.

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
    // SAFETY: no arguments; returns the user's UI language id.
    let windows = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if windows & 0x3ff == 0x0a { SPANISH } else { ENGLISH } // 0x0a = LANG_SPANISH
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
