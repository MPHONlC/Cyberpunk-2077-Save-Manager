use std::io::Read;
use std::path::{Path, PathBuf};

const COMPARE_LIMIT: u64 = 64 * 1024 * 1024;

pub fn size_of(p: &Path) -> (u64, usize) {
    let Ok(m) = std::fs::symlink_metadata(p) else { return (0, 0) };
    if !m.is_dir() {
        return (m.len(), 1);
    }
    let mut total = (0, 0);
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let (b, n) = size_of(&e.path());
            total.0 += b;
            total.1 += n;
        }
    }
    total
}

fn same_file(a: &Path, b: &Path) -> Result<bool, String> {
    let (ma, mb) = (std::fs::metadata(a).map_err(|e| e.to_string())?, std::fs::metadata(b).map_err(|e| e.to_string())?);
    if ma.len() != mb.len() {
        return Ok(false);
    }
    if ma.len() > COMPARE_LIMIT {
        return Ok(true);
    }
    let mut fa = std::fs::File::open(a).map_err(|e| e.to_string())?;
    let mut fb = std::fs::File::open(b).map_err(|e| e.to_string())?;
    let mut ba = vec![0u8; 1 << 16];
    let mut bb = vec![0u8; 1 << 16];
    loop {
        let n = fa.read(&mut ba).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..n]).map_err(|e| e.to_string())?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

#[cfg(unix)]
fn copy_link(src: &Path, dst: &Path) -> Result<(), String> {
    let target = std::fs::read_link(src).map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink(target, dst).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn copy_link(src: &Path, _dst: &Path) -> Result<(), String> {
    Err(format!("{} is a link, copy it by hand", src.display()))
}

pub fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if dst.exists() || std::fs::symlink_metadata(dst).is_ok() {
        return Err(format!("{} is already there", dst.display()));
    }
    if m.file_type().is_symlink() {
        return copy_link(src, dst);
    }
    if m.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        let rd = std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?;
        for e in rd {
            let e = e.map_err(|e| e.to_string())?;
            copy_tree(&e.path(), &dst.join(e.file_name()))?;
        }
        return Ok(());
    }
    std::fs::copy(src, dst).map_err(|e| format!("{}: {e}", src.display()))?;
    if !same_file(src, dst)? {
        return Err(format!("the copy of {} does not match the original", src.display()));
    }
    Ok(())
}

pub fn remove(p: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if m.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
    .map_err(|e| format!("{}: {e}", p.display()))
}

fn other_drive(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(18)) && cfg!(unix) || matches!(e.raw_os_error(), Some(17)) && cfg!(windows)
}

pub fn move_path(src: &Path, dst: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(dst).is_ok() {
        return Err(format!("{} is already there", dst.display()));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if other_drive(&e) => {
            if let Err(err) = copy_tree(src, dst) {
                let _ = remove(dst);
                return Err(err);
            }
            remove(src)
        }
        Err(e) => Err(format!("{}: {e}", src.display())),
    }
}

pub fn prune_empty(dir: &Path, stop: &Path) {
    let mut d = dir.to_path_buf();
    while d.starts_with(stop) && d != stop {
        if std::fs::remove_dir(&d).is_err() {
            break;
        }
        match d.parent() {
            Some(p) => d = p.to_path_buf(),
            None => break,
        }
    }
}

pub fn inside(child: &Path, parent: &Path) -> bool {
    let c = std::fs::canonicalize(child).unwrap_or_else(|_| child.to_path_buf());
    let p = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    c.starts_with(&p)
}

pub fn free_name(dir: &Path, name: &str) -> String {
    if std::fs::symlink_metadata(dir.join(name)).is_err() {
        return name.to_string();
    }
    if let Some((stem, n)) = name.rsplit_once('-') {
        if n.parse::<u64>().is_ok() {
            let mut top = 0u64;
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let f = e.file_name().to_string_lossy().to_string();
                    if let Some(k) = f.strip_prefix(&format!("{stem}-")).and_then(|k| k.parse::<u64>().ok()) {
                        top = top.max(k);
                    }
                }
            }
            return format!("{stem}-{}", top + 1);
        }
    }
    (2..).map(|k| format!("{name} ({k})")).find(|c| std::fs::symlink_metadata(dir.join(c)).is_err()).unwrap_or_else(|| name.to_string())
}

pub fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.0} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp: PathBuf = path.with_extension("cp2077sm-new");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    if std::fs::read(&tmp).map_err(|e| e.to_string())? != bytes {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{} did not write back the same", tmp.display()));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cp2077sm-{tag}-{}-{}", std::process::id(), chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copies_and_moves_trees() {
        let d = scratch("files");
        std::fs::create_dir_all(d.join("a/sub")).unwrap();
        std::fs::write(d.join("a/x.txt"), b"hello").unwrap();
        std::fs::write(d.join("a/sub/y.bin"), vec![3u8; 70_000]).unwrap();
        copy_tree(&d.join("a"), &d.join("b")).unwrap();
        assert_eq!(size_of(&d.join("b")), (70_005, 2));
        assert!(copy_tree(&d.join("a"), &d.join("b")).is_err());
        move_path(&d.join("b"), &d.join("deep/c")).unwrap();
        assert!(!d.join("b").exists());
        assert_eq!(std::fs::read(d.join("deep/c/x.txt")).unwrap(), b"hello");
        remove(&d.join("deep")).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn free_names_follow_the_game_numbering() {
        let d = scratch("names");
        for n in ["ManualSave-3", "ManualSave-12", "AutoSave-0", "Corpo-Female"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
        }
        assert_eq!(free_name(&d, "ManualSave-3"), "ManualSave-13");
        assert_eq!(free_name(&d, "ManualSave-99"), "ManualSave-99");
        assert_eq!(free_name(&d, "AutoSave-0"), "AutoSave-1");
        assert_eq!(free_name(&d, "Corpo-Female"), "Corpo-Female (2)");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn empty_folders_are_pruned_up_to_the_stop() {
        let d = scratch("prune");
        std::fs::create_dir_all(d.join("s/a/b/c")).unwrap();
        prune_empty(&d.join("s/a/b/c"), &d.join("s"));
        assert!(d.join("s").exists() && !d.join("s/a").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(3 * 1024 * 1024 + 1), "3.0 MB");
    }
}
