use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::files;
use crate::steam::{self, key, GameFile};

pub const STORE_NAME: &str = "_mods_moved_out";
const LIST: &str = "moved.txt";
const HASH_LIMIT: u64 = 4 * 1024 * 1024;

const CONTAINERS: [&str; 12] = [
    "archive/pc/mod",
    "mods",
    "r6/scripts",
    "r6/tweaks",
    "r6/input",
    "r6/storages",
    "r6/audioware",
    "red4ext",
    "red4ext/plugins",
    "bin/x64/plugins",
    "bin/x64/plugins/cyber_engine_tweaks",
    "bin/x64/plugins/cyber_engine_tweaks/mods",
];

const MOD_ROOTS: [&str; 12] = ["archive/pc/mod", "mods", "r6/scripts", "r6/tweaks", "r6/input", "r6/storages", "r6/audioware", "r6/cache", "r6/config", "red4ext", "bin/x64/plugins", "engine"];

const LOADERS: [&str; 12] = [
    "bin/x64/version.dll",
    "bin/x64/winmm.dll",
    "bin/x64/powrprof.dll",
    "bin/x64/d3d11.dll",
    "bin/x64/dxgi.dll",
    "bin/x64/dinput8.dll",
    "bin/x64/global.ini",
    "bin/x64/license",
    "bin/x64/cyberpunk2077_addresses.json",
    "bin/x64/reshade.ini",
    "bin/x64/reshade-shaders",
    "v2077",
];

const STEAM_TOPS: [&str; 8] = ["archive", "bin", "engine", "mods", "r6", "red4ext", "tools", "v2077"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Framework,
    Red4ext,
    Cet,
    Archive,
    Redmod,
    Redscript,
    Tweak,
    Input,
    Plugin,
    Loader,
    Generated,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Framework => "Framework",
            Kind::Red4ext => "RED4ext plugin",
            Kind::Cet => "Cyber Engine Tweaks mod",
            Kind::Archive => "Archive mod",
            Kind::Redmod => "REDmod",
            Kind::Redscript => "Redscript",
            Kind::Tweak => "TweakXL tweak",
            Kind::Input => "Input Loader file",
            Kind::Plugin => "bin/x64 plugin",
            Kind::Loader => "Loader file",
            Kind::Generated => "Made by mods",
            Kind::Other => "Other",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Framework => "framework",
            Kind::Red4ext => "red4ext",
            Kind::Cet => "cet",
            Kind::Archive => "archive",
            Kind::Redmod => "redmod",
            Kind::Redscript => "redscript",
            Kind::Tweak => "tweak",
            Kind::Input => "input",
            Kind::Plugin => "plugin",
            Kind::Loader => "loader",
            Kind::Generated => "generated",
            Kind::Other => "other",
        }
    }

    fn parse(s: &str) -> Kind {
        [Kind::Framework, Kind::Red4ext, Kind::Cet, Kind::Archive, Kind::Redmod, Kind::Redscript, Kind::Tweak, Kind::Input, Kind::Plugin, Kind::Loader, Kind::Generated].into_iter().find(|k| k.key() == s).unwrap_or(Kind::Other)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub paths: Vec<String>,
    pub size: u64,
    pub files: usize,
}

pub struct Vanilla {
    files: HashMap<String, GameFile>,
    prefixes: Vec<String>,
    pub steam: bool,
    pub depots: usize,
    pub unread: Vec<String>,
}

impl Vanilla {
    pub fn builtin() -> Vanilla {
        let mut files = HashMap::new();
        let mut prefixes = Vec::new();
        for line in include_str!("../assets/vanilla.txt").lines() {
            let Some((t, p)) = line.split_once(' ') else { continue };
            match t {
                "p" => prefixes.push(format!("{}/", key(p))),
                "d" | "f" => {
                    files.insert(key(p), GameFile { path: p.to_string(), size: 0, dir: t == "d", sha1: None });
                }
                _ => {}
            }
        }
        Vanilla { files, prefixes, steam: false, depots: 0, unread: Vec::new() }
    }

    pub fn from_steam(known: steam::Known) -> Vanilla {
        Vanilla { files: known.files, prefixes: Vec::new(), steam: true, depots: known.read, unread: known.missing }
    }

    fn get(&self, k: &str) -> Option<&GameFile> {
        self.files.get(k)
    }

    fn covered(&self, k: &str) -> bool {
        self.prefixes.iter().any(|p| k.starts_with(p.as_str()) || format!("{k}/") == *p)
    }

    pub fn count(&self) -> usize {
        self.files.values().filter(|f| !f.dir).count()
    }
}

pub const OTHER_TOOL: &str = "_MOD_REMOVER_BACKUPS";

#[derive(Clone, Debug)]
pub struct Foreign {
    pub dir: PathBuf,
    pub game_files: Vec<String>,
    pub other: usize,
    pub items: Vec<Item>,
}

#[derive(Default)]
pub struct Scan {
    pub game: PathBuf,
    pub store: PathBuf,
    pub foreign: Vec<Foreign>,
    pub items: Vec<Item>,
    pub moved: Vec<Item>,
    pub changed: Vec<String>,
    pub missing: Vec<String>,
    pub left: Vec<String>,
    pub errors: Vec<String>,
    pub steam: bool,
    pub depots: usize,
    pub unread: Vec<String>,
    pub known: usize,
}

pub fn is_game(p: &Path) -> bool {
    p.join("bin/x64/Cyberpunk2077.exe").is_file() || p.join("archive/pc/content").is_dir()
}

pub fn default_store(game: &Path) -> PathBuf {
    game.join(STORE_NAME)
}

fn sha1_of(p: &Path) -> Option<[u8; 20]> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().into())
}

pub fn runtime_file(k: &str) -> bool {
    let name = k.rsplit('/').next().unwrap_or(k);
    let in_bin = k.starts_with("bin/x64/") && !k[8..].contains('/');
    name.ends_with(".dlsss")
        || name.starts_with("vkd3d-proton.cache")
        || name.ends_with(".dxvk-cache")
        || name == "dxvk.cache"
        || in_bin && (name.contains(".exe-") && name.ends_with(".txt") || name.ends_with(".log") || name.ends_with(".dmp"))
        || k == "r6/logs"
        || k.starts_with("r6/logs/")
}

fn counts_as_mod(v: &Vanilla, k: &str) -> bool {
    if LOADERS.contains(&k) || k.starts_with("bin/x64/") && (k.ends_with(".asi") || k.ends_with(".asi.ini")) {
        return true;
    }
    if v.steam {
        let top = k.split('/').next().unwrap_or("");
        return STEAM_TOPS.contains(&top);
    }
    MOD_ROOTS.iter().any(|r| k == *r || k.starts_with(&format!("{r}/")))
}

struct Walk<'a> {
    game: &'a Path,
    store: Option<String>,
    v: &'a Vanilla,
    leaves: Vec<String>,
    changed: Vec<String>,
    same: Vec<String>,
    left: Vec<String>,
    errors: Vec<String>,
    full: bool,
}

fn walk(w: &mut Walk, rel: &str) {
    let dir = if rel.is_empty() { w.game.to_path_buf() } else { w.game.join(rel) };
    let rd = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) => {
            w.errors.push(format!("{}: {e}", dir.display()));
            return;
        }
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            w.errors.push(format!("{}: the name is not valid text, left alone", e.path().display()));
            continue;
        };
        let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let k = key(&child);
        let path = e.path();
        if w.store.as_ref().is_some_and(|s| k == *s || k.starts_with(&format!("{s}/"))) {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
        let is_dir = m.is_dir();
        if let Some(gf) = w.v.get(&k) {
            if gf.dir && is_dir {
                walk(w, &child);
            } else if gf.dir != is_dir || w.v.steam && m.len() != gf.size {
                w.changed.push(child);
            } else if w.v.steam && (w.full || m.len() <= HASH_LIMIT && !k.starts_with("tools/")) {
                match (gf.sha1, sha1_of(&path)) {
                    (Some(want), Some(got)) if want != got => w.changed.push(child),
                    (Some(_), Some(_)) => w.same.push(child),
                    _ if w.full => w.changed.push(child),
                    _ => {}
                }
            }
            continue;
        }
        if w.v.covered(&k) {
            continue;
        }
        if is_dir && CONTAINERS.contains(&k.as_str()) {
            walk(w, &child);
            continue;
        }
        if runtime_file(&k) || !counts_as_mod(w.v, &k) {
            w.left.push(child);
            continue;
        }
        if k == "mods/.stub" || is_dir && files::size_of(&path).1 == 0 {
            continue;
        }
        w.leaves.push(child);
    }
}

fn strip_ext(name: &str, exts: &[&str]) -> String {
    let low = name.to_lowercase();
    for e in exts {
        if let Some(i) = low.find(e) {
            if i > 0 {
                return name[..i].to_string();
            }
        }
    }
    name.to_string()
}

pub fn group(rel: &str) -> (String, String, Kind) {
    let k = key(rel);
    let parts: Vec<&str> = rel.split('/').collect();
    let low: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    let at = |n: usize| parts.get(n).copied().unwrap_or("");
    let under = |p: &str| k.starts_with(&format!("{p}/"));
    let fw = |id: &str, name: &str| (format!("fw:{id}"), name.to_string(), Kind::Framework);
    if under("red4ext/plugins") && parts.len() >= 3 {
        return (format!("red4ext/plugins/{}", low[2]), at(2).to_string(), Kind::Red4ext);
    }
    if k == "red4ext" || under("red4ext") || k == "bin/x64/winmm.dll" || k == "bin/x64/powrprof.dll" {
        return fw("red4ext", "RED4ext");
    }
    if under("bin/x64/plugins/cyber_engine_tweaks/mods") && parts.len() >= 6 {
        return (format!("bin/x64/plugins/cyber_engine_tweaks/mods/{}", low[5]), at(5).to_string(), Kind::Cet);
    }
    if k == "bin/x64/plugins/cyber_engine_tweaks" || under("bin/x64/plugins/cyber_engine_tweaks") || ["bin/x64/plugins/cyber_engine_tweaks.asi", "bin/x64/version.dll", "bin/x64/global.ini", "bin/x64/license", "bin/x64/cyberpunk2077_addresses.json"].contains(&k.as_str()) {
        return fw("cet", "Cyber Engine Tweaks");
    }
    if under("bin/x64/plugins") && parts.len() >= 4 {
        let n = strip_ext(at(3), &[".asi", ".dll"]);
        return (format!("bin/x64/plugins/{}", n.to_lowercase()), n, Kind::Plugin);
    }
    if under("archive/pc/mod") && parts.len() >= 4 {
        let n = strip_ext(at(3), &[".archive", ".xl"]);
        return (format!("archive/pc/mod/{}", n.to_lowercase()), n, Kind::Archive);
    }
    if under("mods") && parts.len() >= 2 {
        return (format!("mods/{}", low[1]), at(1).to_string(), Kind::Redmod);
    }
    if under("r6/scripts") && parts.len() >= 3 {
        let n = strip_ext(at(2), &[".reds"]);
        return (format!("r6/scripts/{}", n.to_lowercase()), n, Kind::Redscript);
    }
    if under("r6/tweaks") && parts.len() >= 3 {
        let n = strip_ext(at(2), &[".yaml", ".yml", ".tweak"]);
        return (format!("r6/tweaks/{}", n.to_lowercase()), n, Kind::Tweak);
    }
    if under("r6/input") && parts.len() >= 3 {
        let n = strip_ext(at(2), &[".xml"]);
        return (format!("r6/input/{}", n.to_lowercase()), n, Kind::Input);
    }
    if k == "engine/tools" || under("engine/tools") || k == "engine/config/base/scripts.ini" || under("r6/config/redsuserhints") || k == "r6/config/redsuserhints" || k.starts_with("r6/cache/final.redscripts.") || k == "r6/cache/modded" || under("r6/cache/modded") {
        return fw("redscript", "redscript");
    }
    if k == "r6/config/cybercmd" || under("r6/config/cybercmd") {
        return fw("cybercmd", "cybercmd");
    }
    if under("r6/cache") {
        return ("gen:r6/cache".to_string(), "Files mods made in r6/cache".to_string(), Kind::Generated);
    }
    if k.starts_with("bin/x64/reshade") || k == "bin/x64/dxgi.dll" || k == "bin/x64/d3d11.dll" || k == "bin/x64/dinput8.dll" || k.ends_with(".asi") || k.ends_with(".asi.ini") {
        return (k.clone(), rel.to_string(), Kind::Loader);
    }
    (k.clone(), rel.to_string(), Kind::Other)
}

fn items_from(leaves: &[String], base: &Path) -> Vec<Item> {
    let mut map: Vec<Item> = Vec::new();
    for rel in leaves {
        let (k, name, kind) = group(rel);
        let (size, files) = files::size_of(&base.join(rel));
        match map.iter_mut().find(|i| i.key == k) {
            Some(i) => {
                i.paths.push(rel.clone());
                i.size += size;
                i.files += files;
            }
            None => map.push(Item { key: k, name, kind, paths: vec![rel.clone()], size, files }),
        }
    }
    map.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    map
}

pub fn read_moved(store: &Path) -> Vec<Item> {
    let Ok(text) = std::fs::read_to_string(store.join(LIST)) else { return Vec::new() };
    let mut out: Vec<Item> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 4 {
            continue;
        }
        let (size, n) = files::size_of(&store.join(f[3]));
        match out.iter_mut().find(|i| i.key == f[0]) {
            Some(i) => {
                if !i.paths.iter().any(|p| p == f[3]) {
                    i.paths.push(f[3].to_string());
                    i.size += size;
                    i.files += n;
                }
            }
            None => out.push(Item { key: f[0].to_string(), name: f[1].to_string(), kind: Kind::parse(f[2]), paths: vec![f[3].to_string()], size, files: n }),
        }
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

fn write_moved(store: &Path, items: &[Item]) -> Result<(), String> {
    let mut text = String::new();
    for i in items {
        for p in &i.paths {
            text.push_str(&format!("{}\t{}\t{}\t{}\n", i.key, i.name.replace(['\t', '\n'], " "), i.kind.key(), p));
        }
    }
    if text.is_empty() {
        let _ = std::fs::remove_file(store.join(LIST));
        return Ok(());
    }
    std::fs::create_dir_all(store).map_err(|e| e.to_string())?;
    files::write_atomic(&store.join(LIST), text.as_bytes())
}

pub fn scan(game: &Path, store: &Path, v: &Vanilla) -> Scan {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let store_rel = canon(store).strip_prefix(canon(game)).ok().map(|r| key(&r.to_string_lossy())).filter(|r| !r.is_empty()).or_else(|| store.strip_prefix(game).ok().map(|r| key(&r.to_string_lossy())));
    let mut w = Walk { game, store: store_rel, v, leaves: Vec::new(), changed: Vec::new(), same: Vec::new(), left: Vec::new(), errors: Vec::new(), full: false };
    walk(&mut w, "");
    let mut missing = Vec::new();
    if v.steam {
        for f in v.files.values() {
            if !f.dir && std::fs::symlink_metadata(game.join(&f.path)).is_err() {
                missing.push(f.path.clone());
            }
        }
        missing.sort();
    }
    let items = items_from(&w.leaves, game);
    let mut foreign = Vec::new();
    if let Ok(rd) = std::fs::read_dir(game.join(OTHER_TOOL)) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let (same, other, leaves) = {
                let mut fw = Walk { game: &dir, store: None, v, leaves: Vec::new(), changed: Vec::new(), same: Vec::new(), left: Vec::new(), errors: Vec::new(), full: true };
                walk(&mut fw, "");
                (fw.same, fw.changed.len(), fw.leaves)
            };
            let back: Vec<String> = same.into_iter().filter(|r| missing.iter().any(|m| m.eq_ignore_ascii_case(r))).collect();
            let items = items_from(&leaves, &dir);
            if !back.is_empty() || !items.is_empty() {
                foreign.push(Foreign { dir, game_files: back, other, items });
            }
        }
    }
    Scan {
        game: game.to_path_buf(),
        store: store.to_path_buf(),
        foreign,
        items,
        moved: read_moved(store),
        changed: w.changed,
        missing,
        left: w.left,
        errors: w.errors,
        steam: v.steam,
        depots: v.depots,
        unread: v.unread.clone(),
        known: v.count(),
    }
}

pub fn move_out(game: &Path, store: &Path, item: &Item) -> Result<(), String> {
    let mut moved = read_moved(store);
    let mut done = Item { paths: Vec::new(), ..item.clone() };
    let mut err = None;
    for p in &item.paths {
        if let Err(e) = files::move_path(&game.join(p), &store.join(p)) {
            err = Some(e);
            break;
        }
        done.paths.push(p.clone());
    }
    if !done.paths.is_empty() {
        match moved.iter_mut().find(|i| i.key == done.key) {
            Some(i) => i.paths.extend(done.paths.iter().cloned()),
            None => moved.push(done),
        }
        write_moved(store, &moved)?;
    }
    for p in &item.paths {
        if let Some(parent) = game.join(p).parent() {
            if !is_kept_dir(game, parent) {
                files::prune_empty(parent, game);
            }
        }
    }
    err.map_or(Ok(()), Err)
}

fn is_kept_dir(game: &Path, dir: &Path) -> bool {
    let rel = dir.strip_prefix(game).map(|r| key(&r.to_string_lossy())).unwrap_or_default();
    rel.is_empty() || CONTAINERS.contains(&rel.as_str()) || ["archive/pc", "archive", "bin/x64", "bin", "r6", "r6/cache", "r6/config", "engine", "engine/config"].contains(&rel.as_str())
}

pub fn move_back(game: &Path, store: &Path, item: &Item) -> Result<Vec<String>, String> {
    let mut moved = read_moved(store);
    let mut kept = Vec::new();
    let mut err = None;
    for p in &item.paths {
        let dst = game.join(p);
        if std::fs::symlink_metadata(&dst).is_ok() {
            kept.push(p.clone());
            continue;
        }
        if let Err(e) = files::move_path(&store.join(p), &dst) {
            kept.push(p.clone());
            err.get_or_insert(e);
            continue;
        }
        if let Some(parent) = store.join(p).parent() {
            files::prune_empty(parent, store);
        }
    }
    if let Some(i) = moved.iter_mut().find(|i| i.key == item.key) {
        i.paths.retain(|p| !item.paths.contains(p) || kept.contains(p));
    }
    moved.retain(|i| !i.paths.is_empty());
    write_moved(store, &moved)?;
    err.map_or(Ok(kept), Err)
}

pub fn copy_back(from: &Path, game: &Path, paths: &[String]) -> Result<Vec<String>, String> {
    let mut kept = Vec::new();
    for p in paths {
        let dst = game.join(p);
        if std::fs::symlink_metadata(&dst).is_ok() {
            kept.push(p.clone());
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        if let Err(e) = files::copy_tree(&from.join(p), &dst) {
            let _ = files::remove(&dst);
            return Err(e);
        }
    }
    Ok(kept)
}

pub fn delete_installed(game: &Path, item: &Item) -> Result<(), String> {
    for p in &item.paths {
        files::remove(&game.join(p))?;
        if let Some(parent) = game.join(p).parent() {
            if !is_kept_dir(game, parent) {
                files::prune_empty(parent, game);
            }
        }
    }
    Ok(())
}

pub fn delete_moved(store: &Path, item: &Item) -> Result<(), String> {
    let mut moved = read_moved(store);
    for p in &item.paths {
        let path = store.join(p);
        if std::fs::symlink_metadata(&path).is_ok() {
            files::remove(&path)?;
        }
        if let Some(parent) = path.parent() {
            files::prune_empty(parent, store);
        }
    }
    moved.retain(|i| i.key != item.key);
    write_moved(store, &moved)
}

pub fn game_running() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let Ok(rd) = std::fs::read_dir("/proc") else { return false };
    rd.flatten().filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit())).any(|e| std::fs::read_to_string(e.path().join("comm")).map(|c| c.trim().to_lowercase().starts_with("cyberpunk2077.e")).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::scratch;

    fn fake_game(d: &Path) {
        for f in ["bin/x64/Cyberpunk2077.exe", "archive/pc/content/basegame_1_engine.archive", "r6/cache/tweakdb.bin", "r6/cache/final.redscripts", "r6/config/inputContexts.xml", "mods/.stub", "engine/config/base/general.ini"] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"game").unwrap();
        }
        for f in [
            "archive/pc/mod/Cool Jacket.archive",
            "archive/pc/mod/Cool Jacket.archive.xl",
            "archive/pc/mod/other.archive",
            "mods/BetterLoot/info.json",
            "r6/scripts/NightCoopFlight/main.reds",
            "r6/scripts/single.reds",
            "r6/tweaks/foo.yaml",
            "red4ext/RED4ext.dll",
            "red4ext/plugins/ArchiveXL/ArchiveXL.dll",
            "red4ext/plugins/TweakXL/TweakXL.dll",
            "bin/x64/winmm.dll",
            "bin/x64/version.dll",
            "bin/x64/global.ini",
            "bin/x64/plugins/cyber_engine_tweaks/cet.log",
            "bin/x64/plugins/cyber_engine_tweaks.asi",
            "bin/x64/plugins/cyber_engine_tweaks/mods/AMM/init.lua",
            "engine/tools/scc.exe",
            "r6/cache/final.redscripts.modded",
            "r6/cache/inputUserMappings.xml",
            "r6/config/redsUserHints/a.json",
            "loose.txt",
            "bin/x64/nvngx_dlss.dlsss",
            "bin/x64/vkd3d-proton.cache",
            "bin/x64/Cyberpunk2077.exe-20261123-195814-1268-1272.txt",
            "r6/logs/redscript_rCURRENT.log",
        ] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"mod!").unwrap();
        }
    }

    fn names(s: &Scan) -> Vec<(String, Kind, usize)> {
        s.items.iter().map(|i| (i.name.clone(), i.kind, i.paths.len())).collect()
    }

    #[test]
    fn groups_mods_and_leaves_game_files() {
        let d = scratch("mods");
        fake_game(&d);
        let v = Vanilla::builtin();
        let s = scan(&d, &default_store(&d), &v);
        let n = names(&s);
        assert!(n.contains(&("RED4ext".into(), Kind::Framework, 2)), "{n:?}");
        assert!(n.contains(&("Cyber Engine Tweaks".into(), Kind::Framework, 4)), "{n:?}");
        assert!(n.contains(&("redscript".into(), Kind::Framework, 3)), "{n:?}");
        assert!(n.contains(&("Cool Jacket".into(), Kind::Archive, 2)), "{n:?}");
        assert!(n.contains(&("AMM".into(), Kind::Cet, 1)), "{n:?}");
        assert!(n.contains(&("ArchiveXL".into(), Kind::Red4ext, 1)), "{n:?}");
        assert!(n.contains(&("BetterLoot".into(), Kind::Redmod, 1)), "{n:?}");
        assert!(n.contains(&("NightCoopFlight".into(), Kind::Redscript, 1)) && n.contains(&("single".into(), Kind::Redscript, 1)), "{n:?}");
        assert!(n.contains(&("Files mods made in r6/cache".into(), Kind::Generated, 1)), "{n:?}");
        assert!(!s.items.iter().any(|i| i.paths.iter().any(|p| p.contains("tweakdb.bin") || p.ends_with("final.redscripts") || p.contains("inputContexts") || p.contains(".stub") || p.contains("general.ini"))));
        std::fs::create_dir_all(d.join("engine/tools2")).unwrap();
        let s = scan(&d, &default_store(&d), &v);
        assert!(!s.items.iter().any(|i| i.paths.iter().any(|p| p.contains("tools2"))));
        assert_eq!(s.left, vec!["bin/x64/Cyberpunk2077.exe-20261123-195814-1268-1272.txt", "bin/x64/nvngx_dlss.dlsss", "bin/x64/vkd3d-proton.cache", "loose.txt", "r6/logs"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn moves_out_and_back_without_losing_anything() {
        let d = scratch("vanilla");
        fake_game(&d);
        let v = Vanilla::builtin();
        let store = default_store(&d);
        let before = scan(&d, &store, &v);
        for i in &before.items {
            move_out(&d, &store, i).unwrap();
        }
        let out = scan(&d, &store, &v);
        assert!(out.items.is_empty(), "{:?}", names(&out));
        assert_eq!(out.moved.len(), before.items.len());
        assert!(d.join("r6/cache/tweakdb.bin").exists() && d.join("bin/x64/Cyberpunk2077.exe").exists());
        assert!(std::fs::read_dir(d.join("r6/scripts")).map(|mut r| r.next().is_none()).unwrap_or(true));
        assert!(store.join("red4ext/plugins/ArchiveXL/ArchiveXL.dll").is_file() && store.join("bin/x64/winmm.dll").is_file());
        std::fs::create_dir_all(d.join("r6/tweaks")).unwrap();
        std::fs::write(d.join("r6/tweaks/foo.yaml"), b"new").unwrap();
        for i in &out.moved {
            let kept = move_back(&d, &store, i).unwrap();
            if i.name == "foo" {
                assert_eq!(kept, vec!["r6/tweaks/foo.yaml"]);
            } else {
                assert!(kept.is_empty());
            }
        }
        let back = scan(&d, &store, &v);
        assert_eq!(names(&back), names(&before));
        assert_eq!(back.moved.len(), 1);
        assert_eq!(std::fs::read(d.join("archive/pc/mod/Cool Jacket.archive.xl")).unwrap(), b"mod!");
        delete_moved(&store, &back.moved[0]).unwrap();
        assert!(scan(&d, &store, &v).moved.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn steam_lists_find_changed_and_missing_files() {
        let d = scratch("steam");
        fake_game(&d);
        let mut files = HashMap::new();
        for (p, size, dir) in [("bin", 0, true), ("bin/x64", 0, true), ("bin/x64/Cyberpunk2077.exe", 4, false), ("r6", 0, true), ("r6/cache", 0, true), ("r6/cache/tweakdb.bin", 99, false), ("r6/cache/tweakdb_ep1.bin", 5, false), ("archive", 0, true), ("archive/pc", 0, true)] {
            files.insert(key(p), GameFile { path: p.to_string(), size, dir, sha1: None });
        }
        let ep1 = b"ep1!!";
        files.insert(key("r6/cache/tweakdb_ep1.bin"), GameFile { path: "r6/cache/tweakdb_ep1.bin".into(), size: 5, dir: false, sha1: Some(Sha1::digest(ep1).into()) });
        let b = d.join(OTHER_TOOL).join("2026-11-25_04-05-51");
        for (f, body) in [("r6/cache/tweakdb_ep1.bin", &ep1[..]), ("r6/cache/tweakdb.bin", b"nope"), ("archive/pc/mod/x.archive", b"mod!")] {
            std::fs::create_dir_all(b.join(f).parent().unwrap()).unwrap();
            std::fs::write(b.join(f), body).unwrap();
        }
        let v = Vanilla::from_steam(steam::Known { files, read: 1, missing: Vec::new() });
        let s = scan(&d, &default_store(&d), &v);
        assert_eq!(s.changed, vec!["r6/cache/tweakdb.bin"]);
        assert_eq!(s.missing, vec!["r6/cache/tweakdb_ep1.bin"]);
        assert!(s.items.iter().any(|i| i.paths.iter().any(|p| p == "r6/cache/final.redscripts")));
        assert!(s.left.contains(&OTHER_TOOL.to_string()));
        assert_eq!(s.foreign.len(), 1);
        let f = &s.foreign[0];
        assert_eq!((f.game_files.clone(), f.other), (vec!["r6/cache/tweakdb_ep1.bin".to_string()], 1));
        assert!(f.items.iter().any(|i| i.name == "x" && i.kind == Kind::Archive));
        assert!(copy_back(&f.dir, &d, &f.game_files).unwrap().is_empty());
        assert_eq!(copy_back(&f.dir, &d, &f.game_files).unwrap(), vec!["r6/cache/tweakdb_ep1.bin"]);
        assert!(copy_back(&f.dir, &d, &f.items[0].paths).unwrap().is_empty());
        assert!(b.join("archive/pc/mod/x.archive").is_file());
        let again = scan(&d, &default_store(&d), &v);
        assert!(again.missing.is_empty() && again.foreign[0].game_files.is_empty());
        assert!(again.items.iter().any(|i| i.name == "x"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_game_install_scans_read_only() {
        let Ok(game) = std::env::var("CP2077_TEST_GAME") else { return };
        let game = PathBuf::from(game);
        let roots = steam::roots();
        let libs = steam::libraries(&roots);
        let app = libs.iter().filter_map(|l| steam::read_app(l)).find(|a| a.install == game).expect("steam app");
        let v = Vanilla::from_steam(steam::game_files(&app, &roots));
        let s = scan(&game, &default_store(&game), &v);
        let mut out = format!("depots {} unread {:?} known {} items {} changed {:?} missing {:?} left {:?} errors {:?}\n", s.depots, s.unread, s.known, s.items.len(), s.changed, s.missing, s.left, s.errors);
        for i in &s.items {
            out.push_str(&format!("  {:?} {} {:?}\n", i.kind, i.name, i.paths));
        }
        for f in &s.foreign {
            out.push_str(&format!("foreign {} game files {:?} other {} items {}\n", f.dir.display(), f.game_files, f.other, f.items.len()));
            for i in &f.items {
                out.push_str(&format!("  {:?} {} {} files\n", i.kind, i.name, i.files));
            }
        }
        std::fs::write(std::env::var("CP2077_TEST_REPORT").unwrap(), out).unwrap();
    }

    #[test]
    fn the_built_in_list_knows_the_game_folders() {
        let v = Vanilla::builtin();
        assert!(v.get("r6/cache/tweakdb_ep1.bin").is_some() && v.get("mods/.stub").is_some() && v.covered("archive/pc/content/basegame_1_engine.archive") && v.covered("tools/redmod/bin/redmod.exe"));
        assert!(v.get("r6/scripts").is_none() && v.get("red4ext").is_none());
    }
}
