//! The disc builds this launcher release can turn into the game.
//!
//! A build is identified by the disc's game ID and the SHA-256 of its `sys/main.dol`: the
//! translator's function map, hooks and data addresses are all tied to that exact executable.

pub struct SupportedBuild {
    pub game_id: &'static str,
    pub title: &'static str,
    pub region: &'static str,
    pub dol_sha256: &'static str,
}

pub const SUPPORTED: &[SupportedBuild] = &[SupportedBuild {
    game_id: "R42P69",
    title: "The Sims 2: Castaway",
    region: "Europe (PAL)",
    dol_sha256: "0ac9b0d4bec288a959aec78a3130484376b0769066bb348f8238212882a524fa",
}];

pub fn by_game_id(game_id: &str) -> Option<&'static SupportedBuild> {
    SUPPORTED.iter().find(|b| b.game_id == game_id)
}

/// "R42P69 (Europe (PAL))" for every supported build, for error messages.
pub fn describe_all() -> String {
    SUPPORTED.iter().map(|b| format!("{} ({})", b.game_id, b.region)).collect::<Vec<_>>().join(", ")
}
