use std::path::{Path, PathBuf};

use crate::steam;

const SAVE_TAIL: &str = "Saved Games/CD Projekt Red/Cyberpunk 2077";
const GAME_NAMES: [&str; 3] = ["Cyberpunk 2077", "Cyberpunk2077", "Cyberpunk 2077 GOTY"];

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub source: String,
}

pub fn has_saves(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.flatten().take(5000).any(|e| e.path().join("sav.dat").is_file() || crate::meta::file_in(&e.path()).is_some())
}

fn push(out: &mut Vec<Place>, path: PathBuf, source: &str, need: fn(&Path) -> bool) {
    if !need(&path) {
        return;
    }
    let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if out.iter().any(|p| std::fs::canonicalize(&p.path).unwrap_or_else(|_| p.path.clone()) == key) {
        return;
    }
    out.push(Place { path, source: source.to_string() });
}

fn users_in(prefix: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(prefix.join("drive_c/users")) else { return Vec::new() };
    rd.flatten().map(|e| e.path()).filter(|p| p.file_name().map(|n| n != "Public").unwrap_or(false)).collect()
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default()
}

fn json_values(file: &Path, key: &str) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let mut out = Vec::new();
    fn walk(v: &serde_json::Value, key: &str, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m {
                    if k == key {
                        if let Some(s) = x.as_str() {
                            out.push(s.to_string());
                        }
                    }
                    walk(x, key, out);
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, key, out)),
            _ => {}
        }
    }
    walk(&v, key, &mut out);
    out
}

fn wine_prefixes(home: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut out: Vec<(PathBuf, &'static str)> = vec![(home.join(".wine"), "Wine")];
    for cfg in [home.join(".config/heroic"), home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")] {
        for f in subdirs(&cfg).into_iter().filter(|d| d.ends_with("GamesConfig")).flat_map(|d| std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default()) {
            for p in json_values(&f, "winePrefix") {
                out.push((PathBuf::from(p), "Heroic"));
            }
        }
    }
    for base in [home.join("Games/Heroic/Prefixes"), home.join("Games/Heroic/Prefixes/default")] {
        for d in subdirs(&base) {
            out.push((d, "Heroic"));
        }
    }
    for d in subdirs(&home.join("Games")) {
        out.push((d, "Lutris"));
    }
    if let Ok(rd) = std::fs::read_dir(home.join(".config/lutris/games")) {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_to_string(e.path()) {
                for line in t.lines() {
                    if let Some(p) = line.trim().strip_prefix("prefix:") {
                        out.push((PathBuf::from(p.trim().trim_matches('\'').trim_matches('"')), "Lutris"));
                    }
                }
            }
        }
    }
    for base in [home.join(".local/share/bottles/bottles"), home.join(".var/app/com.usebottles.bottles/data/bottles/bottles")] {
        for d in subdirs(&base) {
            out.push((d, "Bottles"));
        }
    }
    out
}

pub fn save_folders(extra: &[PathBuf]) -> Vec<Place> {
    let mut out = Vec::new();
    for p in extra {
        push(&mut out, p.clone(), "Added by you", |p| p.is_dir());
    }
    let roots = steam::roots();
    for lib in steam::libraries(&roots) {
        push(&mut out, steam::proton_saves(&lib, steam::APP_ID), "Steam (Proton)", has_saves);
        for d in subdirs(&lib.join("steamapps/compatdata")) {
            let id = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if id != steam::APP_ID {
                push(&mut out, steam::proton_saves(&lib, &id), "Steam (Proton, added game)", has_saves);
            }
        }
    }
    let Some(home) = dirs::home_dir() else { return out };
    if cfg!(windows) {
        push(&mut out, home.join(SAVE_TAIL), "Windows", has_saves);
        if let Some(p) = std::env::var_os("USERPROFILE") {
            push(&mut out, PathBuf::from(p).join(SAVE_TAIL), "Windows", has_saves);
        }
        for d in ["OneDrive", "OneDrive - Personal"] {
            push(&mut out, home.join(d).join(SAVE_TAIL), "Windows (OneDrive)", has_saves);
        }
    } else if cfg!(target_os = "macos") {
        let support = home.join("Library/Application Support");
        for rel in ["CD Projekt Red/Cyberpunk 2077", "CD Projekt Red/Cyberpunk 2077/saves", "CD Projekt Red/Cyberpunk2077", "com.cdprojektred.cyberpunk2077"] {
            push(&mut out, support.join(rel), "macOS", has_saves);
        }
        for c in subdirs(&home.join("Library/Containers")) {
            let s = c.join("Data/Library/Application Support/CD Projekt Red/Cyberpunk 2077");
            push(&mut out, s.clone(), "macOS (App Store)", has_saves);
            push(&mut out, s.join("saves"), "macOS (App Store)", has_saves);
        }
        push(&mut out, home.join("Documents/CD Projekt Red/Cyberpunk 2077"), "macOS", has_saves);
    } else {
        for (prefix, source) in wine_prefixes(&home) {
            for user in users_in(&prefix) {
                push(&mut out, user.join(SAVE_TAIL), source, has_saves);
            }
        }
    }
    out
}

fn game_dirs_under(base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for rel in ["GOG Games", "Program Files (x86)/GOG Galaxy/Games", "Program Files/GOG Galaxy/Games", "Games", "Program Files/Epic Games", "Epic Games", "SteamLibrary/steamapps/common", "Program Files (x86)/Steam/steamapps/common"] {
        for name in GAME_NAMES {
            out.push(base.join(rel).join(name));
        }
    }
    out
}

fn mac_bundle_root(app: &Path) -> Option<PathBuf> {
    let mut stack = vec![(app.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        if d.join("archive/pc/content").is_dir() {
            return Some(d);
        }
        if depth < 4 {
            for s in subdirs(&d) {
                stack.push((s, depth + 1));
            }
        }
    }
    None
}

pub fn game_folders(extra: &[PathBuf]) -> Vec<Place> {
    let mut out = Vec::new();
    for p in extra {
        push(&mut out, p.clone(), "Added by you", crate::mods::is_game);
    }
    let roots = steam::roots();
    for lib in steam::libraries(&roots) {
        if let Some(app) = steam::read_app(&lib) {
            if cfg!(target_os = "macos") {
                if let Some(r) = mac_bundle_root(&app.install) {
                    push(&mut out, r, "Steam", crate::mods::is_game);
                }
            }
            push(&mut out, app.install, "Steam", crate::mods::is_game);
        }
    }
    let Some(home) = dirs::home_dir() else { return out };
    if cfg!(windows) {
        if let Ok(rd) = std::fs::read_dir("C:/ProgramData/Epic/EpicGamesLauncher/Data/Manifests") {
            for e in rd.flatten() {
                for p in json_values(&e.path(), "InstallLocation") {
                    push(&mut out, PathBuf::from(p), "Epic Games", crate::mods::is_game);
                }
            }
        }
        for letter in b'C'..=b'Z' {
            let drive = PathBuf::from(format!("{}:/", letter as char));
            if !drive.exists() {
                continue;
            }
            for d in game_dirs_under(&drive) {
                push(&mut out, d, "Found on the disk", crate::mods::is_game);
            }
        }
    } else if cfg!(target_os = "macos") {
        for app in [PathBuf::from("/Applications/Cyberpunk 2077.app"), home.join("Applications/Cyberpunk 2077.app"), PathBuf::from("/Applications/Cyberpunk 2077 Ultimate Edition.app")] {
            if let Some(r) = mac_bundle_root(&app) {
                push(&mut out, r, "macOS", crate::mods::is_game);
            }
        }
    } else {
        for cfg in [home.join(".config/heroic"), home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")] {
            for f in [cfg.join("gog_store/installed.json"), cfg.join("legendaryConfig/legendary/installed.json")] {
                for p in json_values(&f, "install_path") {
                    push(&mut out, PathBuf::from(p), "Heroic", crate::mods::is_game);
                }
            }
        }
        for p in json_values(&home.join(".config/legendary/installed.json"), "install_path") {
            push(&mut out, PathBuf::from(p), "Legendary", crate::mods::is_game);
        }
        for name in GAME_NAMES {
            push(&mut out, home.join("Games").join(name), "Found on the disk", crate::mods::is_game);
            push(&mut out, home.join("GOG Games").join(name), "Found on the disk", crate::mods::is_game);
        }
        for (prefix, source) in wine_prefixes(&home) {
            for d in game_dirs_under(&prefix.join("drive_c")) {
                push(&mut out, d, source, crate::mods::is_game);
            }
        }
    }
    out
}

pub fn steam_app_for(game: &Path) -> Option<(steam::App, Vec<PathBuf>)> {
    let roots = steam::roots();
    let key = std::fs::canonicalize(game).unwrap_or_else(|_| game.to_path_buf());
    let libs = steam::libraries(&roots);
    let app = libs.iter().filter_map(|l| steam::read_app(l)).find(|a| std::fs::canonicalize(&a.install).unwrap_or_else(|_| a.install.clone()) == key || key.starts_with(&a.install))?;
    Some((app, roots))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::scratch;

    #[test]
    fn finds_saves_by_content_not_by_name() {
        let d = scratch("locate");
        std::fs::create_dir_all(d.join("a/ManualSave-1")).unwrap();
        std::fs::write(d.join("a/ManualSave-1/metadata.9.json"), "{}").unwrap();
        std::fs::create_dir_all(d.join("b/Other")).unwrap();
        assert!(has_saves(&d.join("a")));
        assert!(!has_saves(&d.join("b")));
        let got = save_folders(&[d.join("a")]);
        assert_eq!(got[0], Place { path: d.join("a"), source: "Added by you".into() });
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn reads_nested_json_paths() {
        let d = scratch("json");
        std::fs::write(d.join("i.json"), r#"{"installed":[{"appName":"1423049311","install_path":"/games/Cyberpunk 2077"}]}"#).unwrap();
        assert_eq!(json_values(&d.join("i.json"), "install_path"), vec!["/games/Cyberpunk 2077"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
