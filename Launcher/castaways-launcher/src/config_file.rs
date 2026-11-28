//! Points the runtime's Config.toml at the extracted disc ([paths] dvd_root), keeping every other
//! setting, comment and the layout of the user's file.

use std::path::Path;

use toml_edit::{DocumentMut, Item, Table, value};

use crate::util::{self, Result};

pub fn set_dvd_root(config: &Path, dvd_root: &Path) -> Result<()> {
    let text = match std::fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Cannot read {}: {e}", config.display())),
    };
    // Files written by Windows tools may start with a UTF-8 byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut document: DocumentMut =
        text.parse().map_err(|e| format!("{} is not valid TOML, so it was left unchanged: {e}", config.display()))?;
    if !document.contains_table("paths") {
        document.insert("paths", Item::Table(Table::new()));
    }
    document["paths"]["dvd_root"] = value(dvd_root.to_string_lossy().as_ref());
    util::write_atomic(config, document.to_string().as_bytes())
}
