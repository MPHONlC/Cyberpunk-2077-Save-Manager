use std::collections::HashMap;
use std::path::{Path, PathBuf};

const KEPT: [&str; 5] = ["isSingleInstance", "itemStructure", "equipArea", "itemType", "displayName"];
const ITEM: &str = "RTDB.Item";
const MAX_DEPTH: usize = 64;

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

pub fn tdbid(name: &str) -> u64 {
    crc32(name.as_bytes()) as u64 | ((name.len() as u64 & 0xFF) << 32)
}

pub fn root_in(game: &Path) -> PathBuf {
    game.join("tools").join("redmod").join("tweaks")
}

struct Rec {
    base: Option<String>,
    pkg: usize,
    fields: Vec<(&'static str, String)>,
}

pub struct Db {
    recs: HashMap<String, Rec>,
    pkgs: Vec<(String, Vec<String>)>,
    ids: HashMap<u64, String>,
    pub vehicles: Vec<String>,
}

fn head(line: &str) -> Option<(&str, Option<&str>)> {
    let line = line.trim_end().trim_end_matches('{').trim_end();
    let (name, base) = match line.split_once(':') {
        Some((n, b)) => (n.trim(), Some(b.trim())),
        None => (line.trim(), None),
    };
    let word = |s: &str| !s.is_empty() && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    if !word(name) || name.contains('.') || base.is_some_and(|b| !word(b)) || name == "package" || name == "using" {
        return None;
    }
    Some((name, base))
}

fn field(line: &str) -> Option<(&str, &str)> {
    let (left, right) = line.split_once('=')?;
    if left.ends_with('+') || left.ends_with('!') || left.ends_with('<') || left.ends_with('>') {
        return None;
    }
    let key = left.trim().rsplit(|c: char| c.is_whitespace()).next()?;
    let value = right.trim().trim_end_matches(';').trim().trim_matches('"');
    Some((key, value))
}

fn quoted_list(body: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in body.lines() {
        let mut scan = line;
        if !inside {
            if let Some((left, right)) = line.split_once('=') {
                if left.trim().rsplit(|c: char| c.is_whitespace()).next() == Some(key) {
                    inside = true;
                    scan = right;
                }
            }
            if !inside {
                continue;
            }
        }
        let line = scan;
        let mut rest = line;
        while let Some(a) = rest.find('"') {
            let Some(b) = rest[a + 1..].find('"') else { break };
            out.push(rest[a + 1..a + 1 + b].to_string());
            rest = &rest[a + b + 2..];
        }
        if line.contains(']') {
            break;
        }
    }
    out
}

fn read_tree(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) -> Result<(), String> {
    if depth > 32 {
        return Ok(());
    }
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    list.sort();
    for p in list {
        let meta = std::fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
        if meta.is_dir() {
            read_tree(&p, out, depth + 1)?;
        } else if meta.is_file() && p.extension().is_some_and(|x| x == "tweak") {
            out.push(p);
        }
    }
    Ok(())
}

impl Db {
    pub fn from_texts(texts: &[String]) -> Db {
        let mut db = Db { recs: HashMap::new(), pkgs: Vec::new(), ids: HashMap::new(), vehicles: Vec::new() };
        for text in texts {
            let mut pkg = String::new();
            let mut using: Vec<String> = Vec::new();
            let mut slot: Option<usize> = None;
            let mut current: Option<String> = None;
            let mut depth = 0i32;
            let mut body = String::new();
            for raw in text.lines() {
                let line = raw.split("//").next().unwrap_or("").trim_end();
                if depth == 0 {
                    let t = line.trim_start();
                    if let Some(p) = t.strip_prefix("package ") {
                        pkg = p.trim().to_string();
                        slot = None;
                        continue;
                    }
                    if let Some(u) = t.strip_prefix("using ") {
                        using = u.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                        slot = None;
                        continue;
                    }
                    if !line.starts_with(char::is_whitespace) {
                        if let Some((name, base)) = head(line) {
                            let k = match slot {
                                Some(k) => k,
                                None => {
                                    db.pkgs.push((pkg.clone(), using.clone()));
                                    slot = Some(db.pkgs.len() - 1);
                                    db.pkgs.len() - 1
                                }
                            };
                            let full = if pkg.is_empty() { name.to_string() } else { format!("{pkg}.{name}") };
                            db.recs.insert(full.clone(), Rec { base: base.map(str::to_string), pkg: k, fields: Vec::new() });
                            current = Some(full);
                            body.clear();
                        }
                    }
                }
                if let Some(cur) = &current {
                    if depth >= 1 {
                        body.push_str(line);
                        body.push('\n');
                    }
                    if depth == 1 {
                        if let Some((key, value)) = field(line) {
                            if let Some(kept) = KEPT.iter().find(|k| **k == key) {
                                if let Some(r) = db.recs.get_mut(cur) {
                                    r.fields.push((kept, value.to_string()));
                                }
                            }
                        }
                    }
                }
                depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
                if depth <= 0 {
                    depth = 0;
                    if line.contains('}') {
                        if current.as_deref() == Some("Vehicle.vehicle_list") {
                            db.vehicles = quoted_list(&body, "list");
                        }
                        if let Some(r) = current.as_ref().and_then(|c| db.recs.get_mut(c)) {
                            let tags = quoted_list(&body, "tags");
                            if !tags.is_empty() {
                                r.fields.push(("tags", tags.join(",")));
                            }
                        }
                        current = None;
                    }
                }
            }
        }
        db.ids = db.recs.keys().map(|n| (tdbid(n), n.clone())).collect();
        db
    }

    pub fn load(root: &Path) -> Result<Db, String> {
        let mut files = Vec::new();
        read_tree(root, &mut files, 0)?;
        if files.is_empty() {
            return Err(format!("no .tweak files in {}", root.display()));
        }
        let mut texts = Vec::with_capacity(files.len());
        for f in &files {
            let bytes = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
            texts.push(String::from_utf8_lossy(&bytes).into_owned());
        }
        Ok(Db::from_texts(&texts))
    }

    pub fn name(&self, id: u64) -> Option<&str> {
        self.ids.get(&id).map(String::as_str)
    }

    fn base_of(&self, name: &str) -> Option<&str> {
        let r = self.recs.get(name)?;
        let b = r.base.as_deref()?;
        let (pkg, using) = &self.pkgs[r.pkg];
        let mut tries: Vec<String> = Vec::new();
        if b.contains('.') {
            tries.push(b.to_string());
        }
        if !pkg.is_empty() {
            tries.push(format!("{pkg}.{b}"));
        }
        for u in using {
            tries.push(format!("{u}.{b}"));
        }
        tries.push(b.to_string());
        tries.into_iter().find(|t| t != name && self.recs.contains_key(t)).and_then(|t| self.recs.get_key_value(&t).map(|(k, _)| k.as_str()))
    }

    pub fn field(&self, name: &str, key: &str) -> Option<&str> {
        let mut at = name;
        for _ in 0..MAX_DEPTH {
            let r = self.recs.get(at)?;
            if let Some((_, v)) = r.fields.iter().rev().find(|(k, _)| *k == key) {
                return Some(v.as_str());
            }
            at = self.base_of(at)?;
        }
        None
    }

    pub fn is_item(&self, name: &str) -> bool {
        let mut at = name;
        for _ in 0..MAX_DEPTH {
            if at == ITEM {
                return true;
            }
            match self.base_of(at) {
                Some(b) => at = b,
                None => return false,
            }
        }
        false
    }

    pub fn simple(&self, name: &str) -> Option<bool> {
        if !self.is_item(name) {
            return None;
        }
        if self.field(name, "itemStructure").is_some_and(|s| s.ends_with("BlueprintStackable")) {
            return Some(false);
        }
        match self.field(name, "isSingleInstance") {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        }
    }

    pub fn equip_area(&self, name: &str) -> Option<&str> {
        let v = self.field(name, "equipArea")?;
        let v = v.strip_prefix("EquipmentArea.").unwrap_or(v);
        (!v.is_empty()).then_some(v)
    }

    pub fn internal(&self, name: &str) -> Option<&'static str> {
        if self.field(name, "tags").is_some_and(|t| t.split(',').any(|x| x == "Quest")) {
            return Some("a quest item");
        }
        if self.field(name, "displayName").is_none_or(str::is_empty) {
            return Some("an item the game keeps for itself");
        }
        None
    }

    pub fn items(&self, mut keep: impl FnMut(&str) -> bool) -> Vec<String> {
        let mut out: Vec<String> = self.recs.keys().filter(|n| self.is_item(n) && keep(n)).cloned().collect();
        out.sort();
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const SAMPLE: &str = "package RTDB\nusing BaseStats\n\nItem : BaseObject\n{\n\tbool isSingleInstance = true;\n\tfk< ItemStructure > itemStructure = \"\";\n\tfk< EquipmentArea > equipArea = \"\";\n}\n\nBaseObject\n{\n}\n";
    pub const ITEMS: &str = "package Items\nusing RTDB, Price\n\nmoney : Item\n{\n\tCName[] tags =\n\t[\n\t\t\"Currency\"\n\t];\n}\n\nGenericCyberware : Item\n{\n\tisSingleInstance = false;\n}\n\nKiroshiOpticsRare : GenericCyberware\n{\n\tequipArea = \"EquipmentArea.EyesCW\";\n}\n\nFirstAidWhiffV0 : Item\n{\n\titemType = \"ItemType.Con_Inhaler\";\n}\n\n[ notQueryable ]\nGrenadeFragLegendaryPlus : Item\n{\n\titemStructure = \"ItemStructure.BlueprintStackable\";\n}\n";
    pub const VEHICLES: &str = "package Vehicle\nusing RTDB\n\nvehicle_list\n{\n\tfk< Vehicle >[] list = \n\t[\n\t\t\"Vehicle.v_standard2_archer_hella_player\", \"Vehicle.v_sportbike2_arch_jackie_player\"\n\t];\n\tfk< Vehicle >[] initially_unlocked_list = \n\t[\n\t\t\"Vehicle.v_standard2_archer_hella_player\"\n\t];\n}\n\nv_standard2_archer_hella_player : Car\n{\n}\n";

    pub fn sample() -> Db {
        Db::from_texts(&[SAMPLE.to_string(), ITEMS.to_string(), VEHICLES.to_string()])
    }

    #[test]
    fn spots_quest_and_internal_items() {
        let items = "package Items\nusing RTDB\n\nAmmo : Item\n{\n\tdisplayName = \"LocKey#1\";\n}\n\nHead : Item\n{\n\tdisplayName = \"LocKey#2\";\n\tCName[] tags = \n\t[\n\t\t\"Quest\", \"TppHead\"\n\t];\n}\n\nFists : Item\n{\n}\n\nAmmoPlus : Ammo\n{\n}\n";
        let db = Db::from_texts(&[SAMPLE.to_string(), items.to_string()]);
        assert_eq!(db.internal("Items.Ammo"), None);
        assert_eq!(db.internal("Items.AmmoPlus"), None);
        assert_eq!(db.internal("Items.Head"), Some("a quest item"));
        assert_eq!(db.internal("Items.Fists"), Some("an item the game keeps for itself"));
    }

    #[test]
    fn ids_match_the_game() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(tdbid("Items.money"), crc32(b"Items.money") as u64 | 11 << 32);
    }

    #[test]
    fn reads_records_bases_and_fields() {
        let db = sample();
        assert!(db.name(tdbid("Items.money")).is_some() && db.name(tdbid("RTDB.Item")).is_some());
        assert_eq!(db.name(tdbid("Items.KiroshiOpticsRare")), Some("Items.KiroshiOpticsRare"));
        assert!(db.is_item("Items.KiroshiOpticsRare"));
        assert!(!db.is_item("Vehicle.v_standard2_archer_hella_player"));
        assert_eq!(db.simple("Items.money"), Some(true));
        assert_eq!(db.simple("Items.FirstAidWhiffV0"), Some(true));
        assert_eq!(db.simple("Items.KiroshiOpticsRare"), Some(false));
        assert_eq!(db.simple("Items.GrenadeFragLegendaryPlus"), Some(false));
        assert_eq!(db.equip_area("Items.KiroshiOpticsRare"), Some("EyesCW"));
        assert_eq!(db.equip_area("Items.money"), None);
        assert_eq!(db.vehicles, vec!["Vehicle.v_standard2_archer_hella_player".to_string(), "Vehicle.v_sportbike2_arch_jackie_player".to_string()]);
        assert_eq!(db.items(|n| n.starts_with("Items.K")), vec!["Items.KiroshiOpticsRare".to_string()]);
    }
}
