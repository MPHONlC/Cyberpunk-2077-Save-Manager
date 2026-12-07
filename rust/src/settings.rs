use std::path::PathBuf;

use crate::store;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub saves: String,
    pub extra_saves: Vec<PathBuf>,
    pub storage: String,
    pub game: String,
    pub extra_games: Vec<PathBuf>,
    pub mod_store: String,
    pub theme: String,
    pub keep: usize,
    pub cleanup_kinds: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            saves: String::new(),
            extra_saves: Vec::new(),
            storage: String::new(),
            game: String::new(),
            extra_games: Vec::new(),
            mod_store: String::new(),
            theme: "system".into(),
            keep: 10,
            cleanup_kinds: vec!["auto".into(), "quick".into()],
        }
    }
}

pub fn file() -> PathBuf {
    store::home().join("settings.txt")
}

pub fn names_file() -> PathBuf {
    store::home().join("names.txt")
}

fn paths(v: &str) -> Vec<PathBuf> {
    v.split('|').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect()
}

fn join(v: &[PathBuf]) -> String {
    v.iter().map(|p| p.to_string_lossy().replace(['|', '\n', '\r'], "")).collect::<Vec<_>>().join("|")
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k {
                "saves" => s.saves = v.to_string(),
                "extra_saves" => s.extra_saves = paths(v),
                "storage" => s.storage = v.to_string(),
                "game" => s.game = v.to_string(),
                "extra_games" => s.extra_games = paths(v),
                "mod_store" => s.mod_store = v.to_string(),
                "theme" => s.theme = if ["system", "dark", "light"].contains(&v) { v.to_string() } else { "system".into() },
                "keep" => s.keep = v.parse().unwrap_or(10).clamp(1, 500),
                "cleanup_kinds" => s.cleanup_kinds = v.split(',').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect(),
                _ => {}
            }
        }
        s
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(file()).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    pub fn text(&self) -> String {
        let clean = |v: &str| v.replace(['\n', '\r'], "");
        [
            ("saves", clean(&self.saves)),
            ("extra_saves", join(&self.extra_saves)),
            ("storage", clean(&self.storage)),
            ("game", clean(&self.game)),
            ("extra_games", join(&self.extra_games)),
            ("mod_store", clean(&self.mod_store)),
            ("theme", clean(&self.theme)),
            ("keep", self.keep.to_string()),
            ("cleanup_kinds", self.cleanup_kinds.join(",")),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect()
    }

    pub fn save(&self) -> Result<(), String> {
        let f = file();
        if let Some(p) = f.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(f, self.text()).map_err(|e| e.to_string())
    }

    pub fn storage_dir(&self) -> PathBuf {
        if self.storage.trim().is_empty() { store::default_storage() } else { PathBuf::from(self.storage.trim()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_junk() {
        let s = Settings { saves: "/a/b".into(), extra_saves: vec![PathBuf::from("/x"), PathBuf::from("/y z")], keep: 7, theme: "dark".into(), ..Settings::default() };
        assert_eq!(Settings::parse(&s.text()), s);
        let j = Settings::parse("keep=abc\ntheme=neon\nnope\n");
        assert_eq!((j.keep, j.theme.as_str()), (10, "system"));
    }
}
