//! English or Spanish, following the Windows display language.

use std::sync::OnceLock;

/// True when Windows shows its interface in Spanish (any region).
pub fn spanish() -> bool {
    static SPANISH: OnceLock<bool> = OnceLock::new();
    *SPANISH.get_or_init(|| {
        if let Ok(value) = std::env::var("CASTAWAYS_LAUNCHER_LANG") {
            return value.eq_ignore_ascii_case("es");
        }
        // SAFETY: no arguments; returns the user's UI language id.
        let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        language & 0x3ff == 0x0a // LANG_SPANISH
    })
}

/// The text in the launcher's language.
pub fn tr(english: &'static str, spanish_text: &'static str) -> &'static str {
    if spanish() { spanish_text } else { english }
}
