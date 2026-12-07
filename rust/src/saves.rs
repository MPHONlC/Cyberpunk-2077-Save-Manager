use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::files;
use crate::gear;
use crate::meta::{self, Meta};
use crate::savefile::{self, Flag, Save};
use crate::stats;
use crate::store;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Manual,
    Auto,
    Quick,
    PointOfNoReturn,
    EndGame,
    Other,
}

pub const KINDS: [Kind; 6] = [Kind::Manual, Kind::Auto, Kind::Quick, Kind::PointOfNoReturn, Kind::EndGame, Kind::Other];

impl Kind {
    pub fn of(name: &str) -> Kind {
        let stem = name.rsplit_once('-').filter(|(_, n)| n.parse::<u64>().is_ok()).map(|(s, _)| s).unwrap_or("");
        match stem.to_lowercase().as_str() {
            "manualsave" => Kind::Manual,
            "autosave" => Kind::Auto,
            "quicksave" => Kind::Quick,
            "pointofnoreturnsave" | "ponrsave" => Kind::PointOfNoReturn,
            "endgamesave" => Kind::EndGame,
            _ => Kind::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Manual => "Manual",
            Kind::Auto => "Auto",
            Kind::Quick => "Quick",
            Kind::PointOfNoReturn => "Point of no return",
            Kind::EndGame => "End game",
            Kind::Other => "Other",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Manual => "manual",
            Kind::Auto => "auto",
            Kind::Quick => "quick",
            Kind::PointOfNoReturn => "ponr",
            Kind::EndGame => "endgame",
            Kind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Checking,
    Clean,
    Modded,
    Sticky,
    NoFlag,
    Unreadable(String),
}

impl Tag {
    pub fn tagged(&self) -> bool {
        matches!(self, Tag::Modded | Tag::Sticky)
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub dir: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub meta: Result<Meta, String>,
    pub has_dat: bool,
    pub size: u64,
    pub modified: SystemTime,
    pub flag: Option<Result<Flag, String>>,
    pub old_files: usize,
}

impl Entry {
    pub fn tag(&self) -> Tag {
        let modded = self.meta.as_ref().map(|m| m.modded).unwrap_or(false);
        match &self.flag {
            None if !self.has_dat => if modded { Tag::Modded } else { Tag::NoFlag },
            None => Tag::Checking,
            Some(Err(e)) => if modded { Tag::Modded } else { Tag::Unreadable(e.clone()) },
            Some(Ok(Flag::Set(_))) => if modded { Tag::Modded } else { Tag::Sticky },
            Some(Ok(Flag::Clean)) => if modded { Tag::Modded } else { Tag::Clean },
            Some(Ok(Flag::Missing)) => if modded { Tag::Modded } else { Tag::NoFlag },
        }
    }

    pub fn when(&self) -> chrono::NaiveDateTime {
        if let Some(w) = self.meta.as_ref().ok().and_then(|m| m.when) {
            return w;
        }
        chrono::DateTime::<chrono::Local>::from(self.modified).naive_local()
    }

    pub fn character(&self) -> String {
        self.meta.as_ref().map(|m| m.playthrough.clone()).unwrap_or_default()
    }
}

pub fn read_entry(dir: &Path) -> Entry {
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let meta = match meta::file_in(dir) {
        Some(f) => meta::read(&f),
        None => Err("no metadata file".into()),
    };
    let dat = dir.join("sav.dat");
    let (size, _) = files::size_of(dir);
    let modified = std::fs::metadata(&dat).or_else(|_| std::fs::metadata(dir)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let old_files = std::fs::read_dir(dir).map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".old")).count()).unwrap_or(0);
    Entry { name: name.clone(), kind: Kind::of(&name), meta, has_dat: dat.is_file(), size, modified, flag: None, old_files, dir: dir.to_path_buf() }
}

pub fn scan(root: &Path) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut out: Vec<Entry> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && (p.join("sav.dat").is_file() || meta::file_in(p).is_some())).map(|p| read_entry(&p)).collect();
    out.sort_by(|a, b| b.when().cmp(&a.when()));
    Ok(out)
}

pub fn read_flag(dir: &Path) -> Result<Flag, String> {
    savefile::peek(&dir.join("sav.dat")).map(|(_, f)| f)
}

pub fn clean(entry: &Entry) -> Result<String, String> {
    let dir = &entry.dir;
    let meta_file = meta::file_in(dir);
    let raw = meta_file.as_ref().map(std::fs::read_to_string).transpose().map_err(|e| e.to_string())?;
    let new_meta = match &raw {
        Some(r) if meta::old_value(r, "isModded").map(|v| v == "true").unwrap_or(false) => Some(meta::with_value(r, "isModded", "false")?),
        _ => None,
    };
    let dat = dir.join("sav.dat");
    let new_dat = if dat.is_file() {
        let s = Save::open(&dat)?;
        match s.flag()? {
            Flag::Set(_) => Some(s.with_flag(0)?),
            _ => None,
        }
    } else {
        None
    };
    if new_meta.is_none() && new_dat.is_none() {
        return Ok(format!("{} has no modded tag", entry.name));
    }
    let kept = store::back_up(dir, "Clean tag")?;
    if let Some(bytes) = &new_dat {
        files::write_atomic(&dat, bytes)?;
    }
    if let (Some(text), Some(f)) = (&new_meta, &meta_file) {
        files::write_atomic(f, text.as_bytes())?;
    }
    let parts: Vec<&str> = [new_dat.as_ref().map(|_| "sav.dat flag"), new_meta.as_ref().map(|_| "metadata")].into_iter().flatten().collect();
    store::log(&format!("Cleaned the modded tag of {} ({}), backup in {}", dir.display(), parts.join(" and "), kept.display()));
    Ok(format!("Cleaned {} ({}). Backup kept.", entry.name, parts.join(" and ")))
}

pub fn read_stats(dir: &Path) -> Result<stats::Stats, String> {
    stats::read(&Save::open(&dir.join("sav.dat"))?)
}

pub fn edit_stats(entry: &Entry, wanted: &[i32]) -> Result<String, String> {
    let dir = &entry.dir;
    let dat = dir.join("sav.dat");
    let save = Save::open(&dat)?;
    let before = stats::read(&save)?;
    let changed: Vec<usize> = (0..stats::DEFS.len()).filter(|&k| wanted.get(k).is_some_and(|w| *w != before.values[k].value)).collect();
    if changed.is_empty() {
        return Ok(format!("{} has no stat changes", entry.name));
    }
    let new_dat = stats::edited(&save, wanted)?;
    let meta_file = meta::file_in(dir);
    let mut new_meta = None;
    if let Some(f) = &meta_file {
        let raw = std::fs::read_to_string(f).map_err(|e| e.to_string())?;
        let mut text = raw.clone();
        for &k in &changed {
            if let Some(key) = stats::DEFS[k].meta {
                if meta::old_value(&text, key).is_ok() {
                    text = meta::with_value(&text, key, &format!("{}.0", wanted[k]))?;
                }
            }
        }
        if text != raw {
            new_meta = Some(text);
        }
    }
    let kept = store::back_up(dir, "Edit stats")?;
    files::write_atomic(&dat, &new_dat)?;
    if let (Some(text), Some(f)) = (&new_meta, &meta_file) {
        files::write_atomic(f, text.as_bytes())?;
    }
    let list: Vec<String> = changed.iter().map(|&k| format!("{} {} to {}", stats::DEFS[k].label, before.values[k].value, wanted[k])).collect();
    store::log(&format!("Edited the stats of {} ({}), backup in {}", dir.display(), list.join(", "), kept.display()));
    Ok(format!("Changed {} in {}. Backup kept.", list.join(", "), entry.name))
}

pub fn read_gear(dir: &Path) -> Result<gear::Gear, String> {
    gear::read(&Save::open(&dir.join("sav.dat"))?)
}

pub fn edit_gear(entry: &Entry, wanted: &gear::Gear) -> Result<String, String> {
    let dir = &entry.dir;
    let dat = dir.join("sav.dat");
    let save = Save::open(&dat)?;
    let before = gear::read(&save)?;
    let list = gear::summary(&before, wanted);
    if list.is_empty() {
        return Ok(format!("{} has no gear changes", entry.name));
    }
    let new_dat = gear::edited(&save, wanted)?;
    let kept = store::back_up(dir, "Edit gear")?;
    files::write_atomic(&dat, &new_dat)?;
    store::log(&format!("Edited the gear of {} ({}), backup in {}", dir.display(), list.join(", "), kept.display()));
    Ok(format!("{}: {}. Backup kept.", entry.name, list.join(", ")))
}

pub fn read_names(file: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(file).map(|t| t.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect()).unwrap_or_default()
}

pub fn write_names(file: &Path, names: &HashMap<String, String>) -> Result<(), String> {
    let mut rows: Vec<_> = names.iter().filter(|(_, v)| !v.trim().is_empty()).collect();
    rows.sort();
    let text: String = rows.iter().map(|(k, v)| format!("{k}\t{}\n", v.replace(['\t', '\n'], " "))).collect();
    if let Some(p) = file.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, text).map_err(|e| e.to_string())
}

pub fn cleanup_plan(entries: &[Entry], kinds: &[Kind], keep: usize) -> Vec<usize> {
    let mut by_char: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if kinds.contains(&e.kind) {
            by_char.entry(e.character()).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (_, mut list) in by_char {
        list.sort_by(|&a, &b| entries[b].when().cmp(&entries[a].when()));
        out.extend(list.into_iter().skip(keep));
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::scratch;
    use crate::savefile::tests::sample;

    const META: &str = "{\n    \"Data\": {\n        \"metadata\": {\n            \"name\": \"NAME\",\n            \"isModded\": MOD,\n            \"playthroughID\": \"PT\",\n            \"timestampString\": \"STAMP\",\n            \"level\": 10.0\n        }\n    }\n}";

    fn make(root: &Path, name: &str, modded: bool, flag: u8, pt: &str, stamp: &str) -> PathBuf {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("metadata.9.json"), META.replace("NAME", name).replace("MOD", if modded { "true" } else { "false" }).replace("PT", pt).replace("STAMP", stamp)).unwrap();
        std::fs::write(d.join("sav.dat"), sample(flag, 777)).unwrap();
        d
    }

    #[test]
    fn kinds_come_from_folder_names() {
        assert_eq!(Kind::of("ManualSave-12"), Kind::Manual);
        assert_eq!(Kind::of("AutoSave-0"), Kind::Auto);
        assert_eq!(Kind::of("QuickSave-3"), Kind::Quick);
        assert_eq!(Kind::of("EndGameSave-0"), Kind::EndGame);
        assert_eq!(Kind::of("PointOfNoReturnSave-1"), Kind::PointOfNoReturn);
        assert_eq!(Kind::of("Corpo-Female"), Kind::Other);
    }

    #[test]
    fn tags_and_cleans_saves_with_a_backup() {
        crate::store::tests::test_home();
        let d = scratch("saves");
        make(&d, "ManualSave-1", true, 1, "a", "10:00:00, 01.11.2026");
        make(&d, "ManualSave-2", false, 1, "a", "11:00:00, 01.11.2026");
        make(&d, "AutoSave-0", false, 0, "b", "12:00:00, 01.11.2026");
        let mut list = scan(&d).unwrap();
        assert_eq!(list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["AutoSave-0", "ManualSave-2", "ManualSave-1"]);
        for e in list.iter_mut() {
            e.flag = Some(read_flag(&e.dir));
        }
        let tags: Vec<Tag> = list.iter().map(|e| e.tag()).collect();
        assert_eq!(tags, vec![Tag::Clean, Tag::Sticky, Tag::Modded]);
        for e in &list[1..] {
            clean(e).unwrap();
        }
        let mut again = scan(&d).unwrap();
        for e in again.iter_mut() {
            e.flag = Some(read_flag(&e.dir));
        }
        assert!(again.iter().all(|e| e.tag() == Tag::Clean));
        assert!(std::fs::read_to_string(d.join("ManualSave-1/metadata.9.json")).unwrap().contains("\"isModded\": false"));
        assert_eq!(clean(&again[0]).unwrap(), "AutoSave-0 has no modded tag");
        let backups = store::list(&store::backups());
        assert!(backups.iter().any(|k| k.name == "ManualSave-1" && read_flag(&k.save) == Ok(Flag::Set(1))));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn edits_stats_with_a_backup_and_metadata() {
        crate::store::tests::test_home();
        let d = scratch("stats");
        let dir = make(&d, "ManualSave-4", false, 0, "a", "10:00:00, 01.11.2026");
        std::fs::write(dir.join("sav.dat"), crate::stats::tests::sample(None, Some(2), false)).unwrap();
        let entry = scan(&d).unwrap().remove(0);
        let mut want: Vec<i32> = read_stats(&dir).unwrap().values.iter().map(|v| v.value).collect();
        assert_eq!(edit_stats(&entry, &want).unwrap(), "ManualSave-4 has no stat changes");
        want[0] = 24;
        want[12] = 6;
        let msg = edit_stats(&entry, &want).unwrap();
        assert_eq!(msg, "Changed Level 20 to 24, Attribute points 0 to 6 in ManualSave-4. Backup kept.");
        let got: Vec<i32> = read_stats(&dir).unwrap().values.iter().map(|v| v.value).collect();
        assert_eq!(got, want);
        assert!(std::fs::read_to_string(dir.join("metadata.9.json")).unwrap().contains("\"level\": 24.0"));
        let backups = store::list(&store::backups());
        assert!(backups.iter().any(|k| k.name == "ManualSave-4" && read_stats(&k.save).map(|s| s.values[0].value) == Ok(20)));
        want[0] = 70;
        assert!(edit_stats(&entry, &want).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cleanup_keeps_the_newest_per_character() {
        let d = scratch("cleanup");
        for (n, pt, s) in [("AutoSave-0", "a", "10:00:00, 01.11.2026"), ("AutoSave-1", "a", "11:00:00, 01.11.2026"), ("AutoSave-2", "a", "12:00:00, 01.11.2026"), ("AutoSave-3", "b", "09:00:00, 01.11.2026"), ("ManualSave-0", "a", "08:00:00, 01.11.2026")] {
            make(&d, n, false, 0, pt, s);
        }
        let list = scan(&d).unwrap();
        let plan: Vec<&str> = cleanup_plan(&list, &[Kind::Auto], 2).into_iter().map(|i| list[i].name.as_str()).collect();
        assert_eq!(plan, vec!["AutoSave-0"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
