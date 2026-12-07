use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "1091500";

#[derive(Clone, Debug, PartialEq)]
pub enum Vdf {
    Text(String),
    Map(Vec<(String, Vdf)>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(items) => items.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Vdf::Text(_) => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Vdf::Text(s) => Some(s),
            Vdf::Map(_) => None,
        }
    }

    pub fn items(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Map(items) => items,
            Vdf::Text(_) => &[],
        }
    }
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(o) => s.push(o),
                            None => break,
                        },
                        '"' => break,
                        o => s.push(o),
                    }
                }
                out.push(format!("\"{s}"));
            }
            '{' | '}' => out.push(c.to_string()),
            '/' if it.peek() == Some(&'/') => {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn parse(text: &str) -> Vdf {
    fn map(t: &[String], i: &mut usize) -> Vec<(String, Vdf)> {
        let mut items = Vec::new();
        while *i < t.len() {
            let tok = &t[*i];
            if tok == "}" {
                *i += 1;
                break;
            }
            let Some(key) = tok.strip_prefix('"') else {
                *i += 1;
                continue;
            };
            *i += 1;
            match t.get(*i).map(String::as_str) {
                Some("{") => {
                    *i += 1;
                    items.push((key.to_string(), Vdf::Map(map(t, i))));
                }
                Some(v) if v.starts_with('"') => {
                    items.push((key.to_string(), Vdf::Text(v[1..].to_string())));
                    *i += 1;
                }
                _ => {}
            }
        }
        items
    }
    let t = tokens(text);
    let mut i = 0;
    Vdf::Map(map(&t, &mut i))
}

pub fn roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(h) = dirs::home_dir() {
        if cfg!(target_os = "macos") {
            out.push(h.join("Library/Application Support/Steam"));
        } else if cfg!(unix) {
            for rel in [".local/share/Steam", ".steam/steam", ".steam/root", ".var/app/com.valvesoftware.Steam/.local/share/Steam", "snap/steam/common/.local/share/Steam"] {
                out.push(h.join(rel));
            }
        }
    }
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(p) = std::env::var_os(var) {
                out.push(PathBuf::from(p).join("Steam"));
            }
        }
    }
    dedupe(out.into_iter().filter(|p| p.join("steamapps").is_dir()).collect())
}

pub fn dedupe(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for p in paths {
        let key = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if !seen.contains(&key) {
            seen.push(key);
            out.push(p);
        }
    }
    out
}

pub fn libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = roots.to_vec();
    for r in roots {
        for file in [r.join("steamapps/libraryfolders.vdf"), r.join("config/libraryfolders.vdf")] {
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            let v = parse(&text);
            let Some(top) = v.get("libraryfolders") else { continue };
            for (_, lib) in top.items() {
                if let Some(p) = lib.get("path").and_then(Vdf::text) {
                    out.push(PathBuf::from(p));
                }
            }
        }
    }
    dedupe(out.into_iter().filter(|p| p.join("steamapps").is_dir()).collect())
}

#[derive(Clone, Debug)]
pub struct App {
    pub library: PathBuf,
    pub install: PathBuf,
    pub depots: Vec<(String, String)>,
}

pub fn read_app(library: &Path) -> Option<App> {
    let text = std::fs::read_to_string(library.join(format!("steamapps/appmanifest_{APP_ID}.acf"))).ok()?;
    let v = parse(&text);
    let state = v.get("AppState")?;
    let dir = state.get("installdir").and_then(Vdf::text)?;
    let depots = state.get("InstalledDepots").map(|d| d.items().iter().filter_map(|(id, m)| m.get("manifest").and_then(Vdf::text).map(|g| (id.clone(), g.to_string()))).collect()).unwrap_or_default();
    Some(App { library: library.to_path_buf(), install: library.join("steamapps/common").join(dir), depots })
}

pub fn proton_saves(library: &Path, id: &str) -> PathBuf {
    library.join("steamapps/compatdata").join(id).join("pfx/drive_c/users/steamuser/Saved Games/CD Projekt Red/Cyberpunk 2077")
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameFile {
    pub path: String,
    pub size: u64,
    pub dir: bool,
    pub sha1: Option<[u8; 20]>,
}

fn varint(b: &[u8], i: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    let mut s = 0;
    loop {
        let c = *b.get(*i).ok_or("a manifest field is cut short")?;
        *i += 1;
        v |= ((c & 0x7F) as u64) << s;
        if c & 0x80 == 0 {
            return Ok(v);
        }
        s += 7;
        if s > 63 {
            return Err("a manifest number is too long".into());
        }
    }
}

enum Field<'a> {
    Num(u64),
    Bytes(&'a [u8]),
}

fn fields(b: &[u8]) -> Result<Vec<(u64, Field<'_>)>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let key = varint(b, &mut i)?;
        let f = match key & 7 {
            0 => Field::Num(varint(b, &mut i)?),
            1 => {
                i += 8;
                Field::Num(0)
            }
            2 => {
                let n = varint(b, &mut i)? as usize;
                let s = b.get(i..i + n).ok_or("a manifest field runs past the file")?;
                i += n;
                Field::Bytes(s)
            }
            5 => {
                i += 4;
                Field::Num(0)
            }
            t => return Err(format!("the manifest uses field type {t}")),
        };
        out.push((key >> 3, f));
    }
    Ok(out)
}

pub fn key(rel: &str) -> String {
    rel.replace('\\', "/").trim_matches('/').to_lowercase()
}

pub fn read_manifest(bytes: &[u8]) -> Result<HashMap<String, GameFile>, String> {
    let mut i = 0;
    let mut payload = None;
    let mut encrypted = false;
    while i + 8 <= bytes.len() {
        let magic = u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        let n = u32::from_le_bytes([bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]) as usize;
        i += 8;
        if magic == 0x32C4_15AB {
            break;
        }
        let part = bytes.get(i..i + n).ok_or("the manifest is cut short")?;
        i += n;
        match magic {
            0x71F6_17D0 => payload = Some(part),
            0x1F48_12BE => {
                for (f, v) in fields(part)? {
                    if let (4, Field::Num(x)) = (f, v) {
                        encrypted = x != 0;
                    }
                }
            }
            _ => {}
        }
    }
    if encrypted {
        return Err("the manifest's file names are encrypted".into());
    }
    let payload = payload.ok_or("no file list in the manifest")?;
    let mut out = HashMap::new();
    for (f, v) in fields(payload)? {
        let (1, Field::Bytes(m)) = (f, v) else { continue };
        let mut name = None;
        let mut size = 0;
        let mut flags = 0;
        let mut sha1 = None;
        for (ff, vv) in fields(m)? {
            match (ff, vv) {
                (1, Field::Bytes(s)) => name = Some(String::from_utf8_lossy(s).to_string()),
                (2, Field::Num(n)) => size = n,
                (3, Field::Num(n)) => flags = n,
                (5, Field::Bytes(s)) if s.len() == 20 => {
                    let mut h = [0u8; 20];
                    h.copy_from_slice(s);
                    sha1 = Some(h);
                }
                _ => {}
            }
        }
        if let Some(n) = name {
            let dir = flags & 0x40 != 0;
            let path = n.replace('\\', "/").trim_matches('/').to_string();
            out.insert(key(&n), GameFile { path, size, dir, sha1: if dir { None } else { sha1 } });
        }
    }
    Ok(out)
}

pub struct Known {
    pub files: HashMap<String, GameFile>,
    pub read: usize,
    pub missing: Vec<String>,
}

pub fn game_files(app: &App, roots: &[PathBuf]) -> Known {
    let mut files = HashMap::new();
    let mut read = 0;
    let mut missing = Vec::new();
    let mut places: Vec<PathBuf> = roots.iter().map(|r| r.join("depotcache")).collect();
    places.push(app.library.join("steamapps/depotcache"));
    places.push(app.library.join("depotcache"));
    for (depot, gid) in &app.depots {
        let name = format!("{depot}_{gid}.manifest");
        let found = places.iter().map(|p| p.join(&name)).find(|p| p.is_file());
        match found.and_then(|p| std::fs::read(p).ok()).map(|b| read_manifest(&b)) {
            Some(Ok(m)) => {
                files.extend(m);
                read += 1;
            }
            _ => missing.push(depot.clone()),
        }
    }
    Known { files, read, missing }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIBS: &str = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/home/a/.local/share/Steam\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"228980\"\t\t\"1\"\n\t\t}\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\\\\SteamLibrary\"\n\t}\n}\n";

    #[test]
    fn reads_library_paths_and_escapes() {
        let v = parse(LIBS);
        let top = v.get("libraryfolders").unwrap();
        let paths: Vec<&str> = top.items().iter().filter_map(|(_, l)| l.get("path").and_then(Vdf::text)).collect();
        assert_eq!(paths, vec!["/home/a/.local/share/Steam", "D:\\Games\\SteamLibrary"]);
    }

    #[test]
    fn reads_an_app_manifest() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"1091500\"\n\t\"installdir\"\t\t\"Cyberpunk 2077\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"1091501\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"352\"\n\t\t\t\"size\"\t\t\"6\"\n\t\t}\n\t\t\"2138330\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"556\"\n\t\t\t\"dlcappid\"\t\t\"2138330\"\n\t\t}\n\t}\n}\n";
        let dir = std::env::temp_dir().join(format!("cp2077-acf-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("steamapps")).unwrap();
        std::fs::write(dir.join("steamapps/appmanifest_1091500.acf"), acf).unwrap();
        let app = read_app(&dir).unwrap();
        assert_eq!(app.install, dir.join("steamapps/common/Cyberpunk 2077"));
        assert_eq!(app.depots, vec![("1091501".to_string(), "352".to_string()), ("2138330".to_string(), "556".to_string())]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn put(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }

    fn entry(name: &str, size: u64, flags: u64, sha: &[u8]) -> Vec<u8> {
        let mut m = Vec::new();
        put(&mut m, 1 << 3 | 2);
        put(&mut m, name.len() as u64);
        m.extend_from_slice(name.as_bytes());
        put(&mut m, 2 << 3);
        put(&mut m, size);
        put(&mut m, 3 << 3);
        put(&mut m, flags);
        put(&mut m, 5 << 3 | 2);
        put(&mut m, sha.len() as u64);
        m.extend_from_slice(sha);
        m
    }

    pub fn manifest(entries: &[(&str, u64, u64)], encrypted: bool) -> Vec<u8> {
        let mut payload = Vec::new();
        for (n, s, f) in entries {
            let e = entry(n, *s, *f, &[7u8; 20]);
            put(&mut payload, 1 << 3 | 2);
            put(&mut payload, e.len() as u64);
            payload.extend_from_slice(&e);
        }
        let mut meta = Vec::new();
        put(&mut meta, 1 << 3);
        put(&mut meta, 1091501);
        put(&mut meta, 4 << 3);
        put(&mut meta, encrypted as u64);
        let mut out = Vec::new();
        for (magic, part) in [(0x71F6_17D0u32, &payload), (0x1F48_12BE, &meta)] {
            out.extend_from_slice(&magic.to_le_bytes());
            out.extend_from_slice(&(part.len() as u32).to_le_bytes());
            out.extend_from_slice(part);
        }
        out.extend_from_slice(&0x1B81_B817u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0x32C4_15ABu32.to_le_bytes());
        out
    }

    #[test]
    fn reads_depot_manifests() {
        let m = read_manifest(&manifest(&[("r6\\cache", 0, 64), ("r6\\cache\\tweakdb.bin", 1234, 0), ("bin\\x64\\Cyberpunk2077.exe", 99, 0)], false)).unwrap();
        assert!(m["r6/cache"].dir);
        assert_eq!(m["r6/cache/tweakdb.bin"].size, 1234);
        assert_eq!(m["bin/x64/cyberpunk2077.exe"].path, "bin/x64/Cyberpunk2077.exe");
        assert_eq!(m["bin/x64/cyberpunk2077.exe"].sha1, Some([7u8; 20]));
        assert!(read_manifest(&manifest(&[("a", 1, 0)], true)).is_err());
    }
}
