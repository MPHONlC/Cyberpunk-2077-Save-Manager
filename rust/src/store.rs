use std::io::Write;
use std::path::{Path, PathBuf};

use crate::files;

pub const FROM: &str = "from.txt";

pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("CP2077SM_HOME") {
        return PathBuf::from(h);
    }
    dirs::document_dir().or_else(|| dirs::home_dir().map(|h| h.join("Documents"))).unwrap_or_else(|| PathBuf::from(".")).join("Cyberpunk 2077 Save Manager")
}

pub fn backups() -> PathBuf {
    home().join("Backups")
}

pub fn trash() -> PathBuf {
    home().join("Trash")
}

pub fn default_storage() -> PathBuf {
    home().join("Stored saves")
}

pub fn log(line: &str) {
    let dir = home();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(f, "{}  {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), line.replace('\n', " "));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub holder: PathBuf,
    pub save: PathBuf,
    pub name: String,
    pub from: PathBuf,
    pub label: String,
}

fn save_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn keep(base: &Path, save: &Path, label: &str, copy: bool) -> Result<PathBuf, String> {
    let name = save_name(save);
    if name.is_empty() || !save.is_dir() {
        return Err(format!("{} is not a save folder", save.display()));
    }
    let stem = format!("{} {}", files::stamp(), label);
    let holder_name = files::free_name(base, &format!("{stem} {name}"));
    let holder = base.join(holder_name);
    std::fs::create_dir_all(&holder).map_err(|e| format!("{}: {e}", holder.display()))?;
    let dst = holder.join(&name);
    let done = if copy { files::copy_tree(save, &dst) } else { files::move_path(save, &dst) };
    if let Err(e) = done {
        let _ = files::remove(&holder);
        return Err(e);
    }
    std::fs::write(holder.join(FROM), save.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    Ok(dst)
}

pub fn back_up(save: &Path, label: &str) -> Result<PathBuf, String> {
    keep(&backups(), save, label, true)
}

pub fn to_trash(save: &Path) -> Result<PathBuf, String> {
    keep(&trash(), save, "Deleted", false)
}

pub fn list(base: &Path) -> Vec<Kept> {
    let Ok(rd) = std::fs::read_dir(base) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let holder = e.path();
        let Ok(from) = std::fs::read_to_string(holder.join(FROM)) else { continue };
        let from = PathBuf::from(from.trim());
        let name = save_name(&from);
        let save = holder.join(&name);
        if !save.is_dir() {
            continue;
        }
        let h = save_name(&holder);
        let label = h.strip_suffix(&format!(" {name}")).unwrap_or(&h).to_string();
        out.push(Kept { holder, save, name, from, label });
    }
    out.sort_by(|a, b| b.label.cmp(&a.label).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn restore_copy(k: &Kept) -> Result<PathBuf, String> {
    let target = k.from.clone();
    let parent = target.parent().ok_or("the original folder has no parent")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let tmp = parent.join(format!("{}.restoring", k.name));
    if tmp.exists() {
        files::remove(&tmp)?;
    }
    files::copy_tree(&k.save, &tmp)?;
    if target.exists() {
        if let Err(e) = back_up(&target, "Before restore") {
            let _ = files::remove(&tmp);
            return Err(e);
        }
        files::remove(&target)?;
    }
    std::fs::rename(&tmp, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    Ok(target)
}

pub fn restore_move(k: &Kept, live: Option<&Path>) -> Result<PathBuf, String> {
    let parent = match live {
        Some(l) => l.to_path_buf(),
        None => k.from.parent().ok_or("the original folder has no parent")?.to_path_buf(),
    };
    let name = files::free_name(&parent, &k.name);
    let target = parent.join(&name);
    files::move_path(&k.save, &target)?;
    let _ = files::remove(&k.holder);
    Ok(target)
}

pub fn forget(k: &Kept) -> Result<(), String> {
    files::remove(&k.holder)
}

pub fn store(save: &Path, storage: &Path) -> Result<PathBuf, String> {
    if files::inside(storage, save) || files::inside(save, storage) {
        return Err("the storage folder and the save folder must not be inside each other".into());
    }
    keep(storage, save, "Stored", false)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::files::tests::scratch;

    fn save_at(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
        let s = dir.join(name);
        std::fs::create_dir_all(&s).unwrap();
        std::fs::write(s.join("sav.dat"), body).unwrap();
        std::fs::write(s.join("metadata.9.json"), b"{}").unwrap();
        s
    }

    pub fn test_home() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| std::env::set_var("CP2077SM_HOME", scratch("home")));
    }

    #[test]
    fn keeps_and_restores_by_copy_and_move() {
        test_home();
        let d = scratch("store");
        let live = d.join("live");
        let s = save_at(&live, "ManualSave-3", b"one");
        let base = d.join("kept");
        let k1 = keep(&base, &s, "Clean tag", true).unwrap();
        assert!(s.exists() && k1.join("sav.dat").exists());
        let got = list(&base);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].from, s);
        assert_eq!(got[0].name, "ManualSave-3");
        assert!(got[0].label.ends_with("Clean tag"));
        std::fs::write(s.join("sav.dat"), b"two").unwrap();
        let back = restore_copy(&got[0]).unwrap();
        assert_eq!(std::fs::read(back.join("sav.dat")).unwrap(), b"one");
        assert!(list(&backups()).iter().any(|k| k.label.ends_with("Before restore") && std::fs::read(k.save.join("sav.dat")).unwrap() == b"two"));
        assert!(list(&base).len() == 1);
        let moved = keep(&base, &s, "Stored", false).unwrap();
        assert!(!s.exists() && moved.exists());
        save_at(&live, "ManualSave-3", b"new");
        let k = list(&base).into_iter().find(|k| k.label.ends_with("Stored")).unwrap();
        let r = restore_move(&k, None).unwrap();
        assert_eq!(r, live.join("ManualSave-4"));
        assert_eq!(std::fs::read(r.join("sav.dat")).unwrap(), b"one");
        assert_eq!(list(&base).len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn storage_must_sit_outside_the_save() {
        let d = scratch("nest");
        let s = save_at(&d, "AutoSave-1", b"x");
        assert!(store(&s, &s.join("inner")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
