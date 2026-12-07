//! `key = value` files (the package's `options.ini`, the game's
//! `settings.ini`, `launcher.ini`): read, and a key changed in place with
//! every other line, comment and section kept.

use std::path::{Path, PathBuf};

pub struct Ini {
    path: PathBuf,
    lines: Vec<String>,
    bom: bool,
}

/// The key and value of a `key = value` line (a `;` or `#` starts a comment).
fn split(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    let v = v.split([';', '#']).next().unwrap_or("");
    Some((k.trim(), v.trim()))
}

impl Ini {
    /// The file's lines (none when it is not there yet).
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let bom = text.starts_with('\u{feff}');
        let text = text.trim_start_matches('\u{feff}');
        Self { path: path.to_owned(), lines: text.lines().map(str::to_owned).collect(), bom }
    }

    /// The value of `key` (its first line), lower case.
    pub fn get(&self, key: &str) -> Option<String> {
        self.lines.iter().filter_map(|l| split(l)).find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.to_ascii_lowercase())
    }

    /// Every key and its value as written.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|l| split(l))
    }

    /// Gives the line of an option's old name its new one, unless the new
    /// one has a line already.
    pub fn renamed(mut self, old: &str, new: &str) -> Self {
        if self.get(new).is_none() {
            if let Some(value) = self.get(old) {
                if let Some(i) = self.lines.iter().position(|l| split(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(old))) {
                    self.lines[i] = format!("{new} = {value}");
                }
            }
        }
        self
    }

    /// Sets `key` on its line, or adds a line for it at the end.
    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key} = {value}");
        match self.lines.iter().position(|l| split(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key))) {
            Some(i) => self.lines[i] = line,
            None => self.lines.push(line),
        }
    }

    /// Writes the file (its folder made if need be), CRLF lines.
    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = String::new();
        if self.bom {
            text.push('\u{feff}');
        }
        for l in &self.lines {
            text.push_str(l);
            text.push_str("\r\n");
        }
        std::fs::write(&self.path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_comments_and_changes_one_line() {
        let dir = std::env::temp_dir().join(format!("sas-ini-test-{}", std::process::id()));
        let path = dir.join("options.ini");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "\u{feff}; a comment\r\n[picture]\r\nframe_rate = 60\r\nleave_out =\r\n").unwrap();
        let mut ini = Ini::load(&path);
        assert_eq!(ini.get("frame_rate").as_deref(), Some("60"));
        assert_eq!(ini.get("leave_out").as_deref(), Some(""));
        ini.set("FRAME_RATE", "40");
        ini.set("fg_hudless", "off");
        ini.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "\u{feff}; a comment\r\n[picture]\r\nFRAME_RATE = 40\r\nleave_out =\r\nfg_hudless = off\r\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_old_name_becomes_the_new_one() {
        let ini = |lines: &[&str]| Ini { path: Default::default(), lines: lines.iter().map(|l| l.to_string()).collect(), bom: false };
        assert_eq!(ini(&["anti_lag = on"]).renamed("anti_lag", "antilag2").lines, ["antilag2 = on"]);
        assert_eq!(ini(&["anti_lag = on", "antilag2 = off"]).renamed("anti_lag", "antilag2").get("antilag2").as_deref(), Some("off"));
    }
}
