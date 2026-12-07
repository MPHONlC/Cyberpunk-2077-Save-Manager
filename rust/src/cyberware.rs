use std::collections::HashSet;

use crate::savefile::Node;
use crate::stats::{get, u16_at, u32_at, u64_at, Pkg, DEVELOPMENT_NODE};

pub const AREAS: [(&str, &str); 11] = [
    ("FrontalCortexCW", "Frontal cortex"),
    ("EyesCW", "Ocular system"),
    ("CardiovascularSystemCW", "Circulatory system"),
    ("ImmuneSystemCW", "Immune system"),
    ("NervousSystemCW", "Nervous system"),
    ("IntegumentarySystemCW", "Integumentary system"),
    ("SystemReplacementCW", "Operating system"),
    ("MusculoskeletalSystemCW", "Skeleton"),
    ("HandsCW", "Hands"),
    ("ArmsCW", "Arms"),
    ("LegsCW", "Legs"),
];
const CHUNK: &str = "EquipmentSystemPlayerData";
const PLAYER: u64 = 1;
const MAX_DEPTH: usize = 8;
const HOLDERS: [&str; 2] = [CHUNK, "Hotkey"];

pub type Key = (u64, u32, u16);

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub area: String,
    pub index: usize,
    pub item: Option<Key>,
    at: usize,
    end: usize,
    area_at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loadout {
    pub slots: Vec<Slot>,
    pub elsewhere: HashSet<Key>,
}

impl Loadout {
    pub fn cyberware(&self) -> impl Iterator<Item = (usize, &Slot)> {
        self.slots.iter().enumerate().filter(|(_, s)| AREAS.iter().any(|(a, _)| *a == s.area))
    }

    pub fn keys(&self) -> HashSet<Key> {
        self.slots.iter().filter_map(|s| s.item).collect()
    }

    pub fn holds(&self, key: Key) -> bool {
        self.slots.iter().any(|s| s.item == Some(key))
    }
}

pub fn label(area: &str) -> &str {
    AREAS.iter().find(|(a, _)| *a == area).map(|(_, l)| *l).unwrap_or(area)
}

fn whole(b: &[u8]) -> Node {
    Node { name: DEVELOPMENT_NODE.to_string(), next: -1, child: -1, offset: 0, size: b.len() }
}

fn plain(ty: &str) -> Option<usize> {
    match ty {
        "Bool" | "Uint8" | "Int8" => Some(1),
        "Uint16" | "Int16" | "CName" | "gamedataEquipmentArea" => Some(2),
        "Int32" | "Uint32" | "Float" => Some(4),
        "Uint64" | "Int64" | "Double" | "TweakDBID" => Some(8),
        _ => None,
    }
}

fn end_of(p: &Pkg, ty: &str, at: usize, depth: usize) -> Result<usize, String> {
    if depth > MAX_DEPTH {
        return Err("the equipment data nests too deep".into());
    }
    if let Some(n) = plain(ty) {
        return Ok(at + n);
    }
    if let Some(inner) = ty.strip_prefix("array:") {
        let count = u32_at(p.d, at)?;
        if count > p.end {
            return Err("an equipment list is too long".into());
        }
        let mut q = at + 4;
        for _ in 0..count {
            q = end_of(p, inner, q, depth + 1)?;
        }
        return Ok(q);
    }
    match ty {
        "gameItemID" | "gameSEquipSlot" | "gameSEquipArea" => {
            let fields = p.fields(at)?;
            let mut end = at + 2 + 8 * fields.len();
            for f in &fields {
                end = end.max(end_of(p, &f.ty, f.at, depth + 1)?);
            }
            if end > p.end {
                return Err("the equipment data runs past its node".into());
            }
            Ok(end)
        }
        _ => Err(format!("the equipment data has a {ty} field, which this app does not know")),
    }
}

fn item_key(p: &Pkg, at: usize) -> Result<Key, String> {
    let f = p.fields(at)?;
    let id = get(&f, "id").filter(|x| x.ty == "TweakDBID").ok_or("an equipped item has no record")?;
    let seed = match get(&f, "rngSeed") {
        Some(x) if x.ty == "Uint32" => u32_at(p.d, x.at)? as u32,
        _ => 0,
    };
    let counter = match get(&f, "uniqueCounter") {
        Some(x) if x.ty == "Uint16" => u16_at(p.d, x.at)? as u16,
        _ => 0,
    };
    if get(&f, "flags").is_some_and(|x| x.ty != "Uint8" || p.d.get(x.at).copied() != Some(0)) {
        return Err("an equipped item carries flags this app does not edit".into());
    }
    Ok((u64_at(p.d, id.at)?, seed, counter))
}

struct Found {
    chunk: usize,
    root: usize,
    loadout: usize,
    areas: (usize, usize),
}

fn find(p: &Pkg) -> Result<Found, String> {
    let mut hit = None;
    for (k, &(ty, at)) in p.chunks.iter().enumerate() {
        if p.name(ty)? != CHUNK {
            continue;
        }
        let fields = p.fields(at)?;
        let Some(owner) = get(&fields, "ownerID") else { continue };
        let inner = p.fields(owner.at)?;
        let hash = match get(&inner, "hash") {
            Some(h) if h.ty == "Uint64" => u64_at(p.d, h.at)?,
            _ => 0,
        };
        if hash == PLAYER {
            if hit.is_some() {
                return Err("this save has two equipment records for V".into());
            }
            hit = Some((k, at, fields));
        }
    }
    let (chunk, root, fields) = hit.ok_or("this save has no equipment record for V")?;
    let eq = get(&fields, "equipment").filter(|f| f.ty == "gameSLoadout").ok_or("V's equipment record has no loadout")?;
    let lf = p.fields(eq.at)?;
    let areas = get(&lf, "equipAreas").filter(|f| f.ty == "array:gameSEquipArea").ok_or("V's loadout has no equipment areas")?;
    let end = end_of(p, &areas.ty, areas.at, 0)?;
    Ok(Found { chunk, root, loadout: eq.at, areas: (areas.at, end) })
}

fn refs(p: &Pkg, skip: (usize, usize)) -> HashSet<Key> {
    let mut out = HashSet::new();
    let (Some(id), Some(tdb), Some(seed), Some(u32_ty)) = (p.index("id"), p.index("TweakDBID"), p.index("rngSeed"), p.index("Uint32")) else { return out };
    let mut starts: Vec<(usize, usize)> = p.chunks.iter().map(|&(ty, at)| (at, ty)).collect();
    starts.sort();
    let mut spans = Vec::new();
    for (k, &(at, ty)) in starts.iter().enumerate() {
        if p.name(ty).is_ok_and(|n| HOLDERS.contains(&n)) {
            spans.push((at, starts.get(k + 1).map(|s| s.0).unwrap_or(p.end)));
        }
    }
    for (a, b) in spans {
        scan(p, a, b, skip, &[id, tdb, seed, u32_ty], &mut out);
    }
    out
}

fn scan(p: &Pkg, from: usize, to: usize, skip: (usize, usize), ix: &[usize; 4], out: &mut HashSet<Key>) {
    let [id, tdb, seed, u32_ty] = *ix;
    let mut q = from;
    while q + 18 <= to {
        if q >= skip.0 && q < skip.1 {
            q = skip.1;
            continue;
        }
        let m = u16_at(p.d, q).unwrap_or(0);
        if (2..=4).contains(&m)
            && u16_at(p.d, q + 2).ok() == Some(id)
            && u16_at(p.d, q + 4).ok() == Some(tdb)
            && u32_at(p.d, q + 6).ok() == Some(2 + 8 * m)
            && u16_at(p.d, q + 10).ok() == Some(seed)
            && u16_at(p.d, q + 12).ok() == Some(u32_ty)
        {
            if let Ok(k) = item_key(p, q) {
                out.insert(k);
            }
        }
        q += 1;
    }
}

pub fn read(b: &[u8]) -> Result<Loadout, String> {
    let node = whole(b);
    let p = Pkg::open(b, &node, 0)?;
    let f = find(&p)?;
    let count = u32_at(b, f.areas.0)?;
    let mut slots = Vec::new();
    let mut q = f.areas.0 + 4;
    for _ in 0..count {
        let af = p.fields(q)?;
        let area = match get(&af, "areaType") {
            Some(t) if t.ty == "gamedataEquipmentArea" => p.name(u16_at(b, t.at)?)?.to_string(),
            _ => return Err("an equipment area has no type".into()),
        };
        if let Some(list) = get(&af, "equipSlots").filter(|x| x.ty == "array:gameSEquipSlot") {
            let n = u32_at(b, list.at)?;
            let mut s = list.at + 4;
            for index in 0..n {
                let end = end_of(&p, "gameSEquipSlot", s, 1)?;
                let sf = p.fields(s)?;
                let item = match get(&sf, "itemID") {
                    Some(x) if x.ty == "gameItemID" => Some(item_key(&p, x.at)?),
                    Some(_) => return Err("an equipment slot has an item in a layout this app does not know".into()),
                    None => None,
                };
                slots.push(Slot { area: area.clone(), index, item, at: s, end, area_at: q });
                s = end;
            }
        }
        q = end_of(&p, "gameSEquipArea", q, 1)?;
    }
    if q != f.areas.1 {
        return Err("the equipment areas do not end where expected".into());
    }
    Ok(Loadout { slots, elsewhere: refs(&p, f.areas) })
}

fn slot_bytes(p: &Pkg, item: Option<Key>) -> Result<Vec<u8>, String> {
    let Some((tdb, seed, counter)) = item else { return Ok(vec![0, 0]) };
    let idx = |name: &str| -> Result<u16, String> {
        p.index(name).filter(|&i| i <= 0xFFFF).map(|i| i as u16).ok_or_else(|| format!("this save's names lack \"{name}\", so the slot can't be filled"))
    };
    let mut fields = vec![(idx("id")?, idx("TweakDBID")?, tdb.to_le_bytes().to_vec()), (idx("rngSeed")?, idx("Uint32")?, seed.to_le_bytes().to_vec())];
    if counter != 0 {
        fields.push((idx("uniqueCounter")?, idx("Uint16")?, counter.to_le_bytes().to_vec()));
    }
    let mut item = (fields.len() as u16).to_le_bytes().to_vec();
    let mut off = 2 + 8 * fields.len();
    for (n, t, v) in &fields {
        item.extend_from_slice(&n.to_le_bytes());
        item.extend_from_slice(&t.to_le_bytes());
        item.extend_from_slice(&(off as u32).to_le_bytes());
        off += v.len();
    }
    for (_, _, v) in &fields {
        item.extend_from_slice(v);
    }
    let mut out = 1u16.to_le_bytes().to_vec();
    out.extend_from_slice(&idx("itemID")?.to_le_bytes());
    out.extend_from_slice(&idx("gameItemID")?.to_le_bytes());
    out.extend_from_slice(&10u32.to_le_bytes());
    out.extend_from_slice(&item);
    Ok(out)
}

fn shift(b: &mut [u8], at: usize, delta: i64) -> Result<(), String> {
    let v = u32_at(b, at)? as i64 + delta;
    let v = u32::try_from(v).map_err(|_| "an offset went out of range")?;
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn with_slot(b: &[u8], k: usize, item: Option<Key>) -> Result<Vec<u8>, String> {
    let node = whole(b);
    let p = Pkg::open(b, &node, 0)?;
    let f = find(&p)?;
    let now = read(b)?;
    let slot = now.slots.get(k).ok_or("that slot is no longer there")?.clone();
    let new = slot_bytes(&p, item)?;
    let delta = new.len() as i64 - (slot.end - slot.at) as i64;
    let mut fix = Vec::new();
    for table in [slot.area_at, f.loadout, f.root] {
        let fields = p.fields(table)?;
        for (n, fl) in fields.iter().enumerate() {
            if fl.at >= slot.end {
                fix.push(table + 2 + 8 * n + 4);
            }
        }
    }
    for (n, &(_, at)) in p.chunks.iter().enumerate() {
        if at >= slot.end {
            fix.push(p.desc_at + 8 * n + 4);
        }
    }
    if p.chunks[f.chunk].1 > slot.at {
        return Err("the slot lies outside V's equipment record".into());
    }
    let mut out = b.to_vec();
    for at in fix {
        shift(&mut out, at, delta)?;
    }
    shift(&mut out, 4, delta)?;
    out.splice(slot.at..slot.end, new);
    Ok(out)
}

pub fn written(b: &[u8], wanted: &Loadout) -> Result<Vec<u8>, String> {
    let now = read(b)?;
    if now.slots.len() != wanted.slots.len() || now.slots.iter().zip(&wanted.slots).any(|(a, c)| a.area != c.area || a.index != c.index) {
        return Err("the equipment slots changed since they were read".into());
    }
    let mut out = b.to_vec();
    for (k, s) in wanted.slots.iter().enumerate() {
        if now.slots[k].item != s.item {
            out = with_slot(&out, k, s.item)?;
        }
    }
    let back = read(&out)?;
    if back.slots.iter().map(|s| s.item).ne(wanted.slots.iter().map(|s| s.item)) {
        return Err("the changed equipment does not read back the same".into());
    }
    let (old, new) = (Pkg::open(b, &whole(b), 0)?, Pkg::open(&out, &whole(&out), 0)?);
    if old.chunks.len() != new.chunks.len() || old.chunks.iter().zip(&new.chunks).any(|(a, c)| a.0 != c.0) {
        return Err("the changed equipment record broke the chunk list".into());
    }
    Ok(out)
}

pub fn uninstall(l: &mut Loadout, k: usize) {
    if let Some(key) = l.slots.get(k).and_then(|s| s.item) {
        for s in l.slots.iter_mut() {
            if s.item == Some(key) {
                s.item = None;
            }
        }
    }
}

pub fn install(l: &mut Loadout, k: usize, key: Key) -> Result<(), String> {
    if l.cyberware().any(|(_, s)| s.item == Some(key)) {
        return Err("that piece is already installed".into());
    }
    if !l.cyberware().any(|(j, _)| j == k) {
        return Err("that slot is not a cyberware slot".into());
    }
    uninstall(l, k);
    l.slots[k].item = Some(key);
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn names() -> Vec<&'static str> {
        vec!["None", CHUNK, "ownerID", "entEntityID", "hash", "Uint64", "equipment", "gameSLoadout", "equipAreas", "array:gameSEquipArea", "areaType", "gamedataEquipmentArea", "equipSlots", "array:gameSEquipSlot", "itemID", "gameItemID", "id", "TweakDBID", "rngSeed", "Uint32", "uniqueCounter", "Uint16", "EyesCW", "QuickWheel", "Hotkey", "Int32", "after"]
    }

    fn ix(n: &str) -> u16 {
        names().iter().position(|x| *x == n).unwrap() as u16
    }

    fn table(fields: &[(&str, &str, Vec<u8>)]) -> Vec<u8> {
        let mut out = (fields.len() as u16).to_le_bytes().to_vec();
        let mut off = 2 + 8 * fields.len();
        for (n, t, v) in fields {
            out.extend_from_slice(&ix(n).to_le_bytes());
            out.extend_from_slice(&ix(t).to_le_bytes());
            out.extend_from_slice(&(off as u32).to_le_bytes());
            off += v.len();
        }
        for (_, _, v) in fields {
            out.extend_from_slice(v);
        }
        out
    }

    fn slot(item: Option<Key>) -> Vec<u8> {
        match item {
            None => vec![0, 0],
            Some((t, s, c)) => {
                let mut f = vec![("id", "TweakDBID", t.to_le_bytes().to_vec()), ("rngSeed", "Uint32", s.to_le_bytes().to_vec())];
                if c != 0 {
                    f.push(("uniqueCounter", "Uint16", c.to_le_bytes().to_vec()));
                }
                table(&[("itemID", "gameItemID", table(&f))])
            }
        }
    }

    fn area(name: &str, slots: &[Option<Key>]) -> Vec<u8> {
        let mut list = (slots.len() as u32).to_le_bytes().to_vec();
        for s in slots {
            list.extend_from_slice(&slot(*s));
        }
        table(&[("areaType", "gamedataEquipmentArea", ix(name).to_le_bytes().to_vec()), ("equipSlots", "array:gameSEquipSlot", list)])
    }

    pub fn package(eyes: &[Option<Key>], wheel: &[Option<Key>]) -> Vec<u8> {
        let mut areas = 2u32.to_le_bytes().to_vec();
        areas.extend_from_slice(&area("QuickWheel", wheel));
        areas.extend_from_slice(&area("EyesCW", eyes));
        let root = table(&[("ownerID", "entEntityID", table(&[("hash", "Uint64", 1u64.to_le_bytes().to_vec())])), ("equipment", "gameSLoadout", table(&[("equipAreas", "array:gameSEquipArea", areas)])), ("after", "Int32", 77i32.to_le_bytes().to_vec())]);
        let other = table(&[("after", "Int32", 5i32.to_le_bytes().to_vec()), ("itemID", "gameItemID", slot(Some((9, 9, 0)))[10..].to_vec())]);
        let mut name_tbl = Vec::new();
        let mut blob = Vec::new();
        let count = names().len();
        for n in names() {
            let o = 4 * count + blob.len();
            name_tbl.extend_from_slice(&((o as u32) | (((n.len() + 1) as u32) << 24)).to_le_bytes());
            blob.extend_from_slice(n.as_bytes());
            blob.push(0);
        }
        while blob.len() % 4 != 0 {
            blob.push(0);
        }
        let name_data = name_tbl.len();
        let chunk_desc = name_data + blob.len();
        let chunk_data = chunk_desc + 16;
        let mut body = name_tbl;
        body.extend_from_slice(&blob);
        body.extend_from_slice(&(ix(CHUNK) as u32).to_le_bytes());
        body.extend_from_slice(&(chunk_data as u32).to_le_bytes());
        body.extend_from_slice(&(ix("Hotkey") as u32).to_le_bytes());
        body.extend_from_slice(&((chunk_data + root.len()) as u32).to_le_bytes());
        body.extend_from_slice(&root);
        body.extend_from_slice(&other);
        let mut out = vec![0u8; 32];
        out[8] = 4;
        out[10..12].copy_from_slice(&6u16.to_le_bytes());
        out[20..24].copy_from_slice(&(name_data as u32).to_le_bytes());
        out[24..28].copy_from_slice(&(chunk_desc as u32).to_le_bytes());
        out[28..32].copy_from_slice(&(chunk_data as u32).to_le_bytes());
        out.extend_from_slice(&body);
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    #[test]
    fn reads_installs_and_uninstalls() {
        let kiroshi = (0x11_2233_4455u64, 0xABCD, 0);
        let other = (0x22_0000_0001u64, 0x1234, 7);
        let b = package(&[Some(kiroshi), None], &[Some(kiroshi), None]);
        let l = read(&b).unwrap();
        assert_eq!(l.slots.len(), 4);
        assert_eq!(l.cyberware().count(), 2);
        assert!(l.elsewhere.contains(&(9, 9, 0)));
        assert!(!l.elsewhere.contains(&kiroshi));
        assert_eq!(written(&b, &l).unwrap(), b);
        let mut w = l.clone();
        uninstall(&mut w, 2);
        assert!(!w.holds(kiroshi));
        install(&mut w, 3, other).unwrap();
        assert!(install(&mut w, 2, other).is_err());
        let out = written(&b, &w).unwrap();
        let back = read(&out).unwrap();
        assert_eq!(back.slots.iter().map(|s| s.item).collect::<Vec<_>>(), [None, None, None, Some(other)]);
        let p = Pkg::open(&out, &whole(&out), 0).unwrap();
        let root = p.fields(p.chunks[0].1).unwrap();
        assert_eq!(i32::from_le_bytes(out[get(&root, "after").unwrap().at..][..4].try_into().unwrap()), 77);
        let o = p.fields(p.chunks[1].1).unwrap();
        assert_eq!(i32::from_le_bytes(out[get(&o, "after").unwrap().at..][..4].try_into().unwrap()), 5);
        assert!(read(&out).unwrap().elsewhere.contains(&(9, 9, 0)));
        let mut again = back.clone();
        install(&mut again, 2, kiroshi).unwrap();
        let round = written(&out, &again).unwrap();
        assert_eq!(read(&round).unwrap().slots[2].item, Some(kiroshi));
    }
}
