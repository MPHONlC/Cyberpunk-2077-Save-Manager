use std::collections::HashMap;

use crate::stats::fnv1a64;

pub const NODE: &str = "PersistencySystem2";
pub const CLASS: &str = "vehicleGarageComponentPS";
const LIST_TYPE: &str = "array:vehicleUnlockedVehicle";
const FIXED: [(&str, usize); 14] = [
    ("Bool", 1),
    ("Uint8", 1),
    ("Int8", 1),
    ("Uint16", 2),
    ("Int16", 2),
    ("Uint32", 4),
    ("Int32", 4),
    ("Float", 4),
    ("Uint64", 8),
    ("Int64", 8),
    ("Double", 8),
    ("CName", 8),
    ("TweakDBID", 8),
    ("NodeRef", 8),
];
const STRUCTS: [&str; 4] = ["vehicleGarageVehicleID", "vehicleUnlockedVehicle", "vehicleGarageComponentVehicleData", "entEntityID"];
const MAX_DEPTH: usize = 16;
const MAX_LIST: usize = 4096;

#[derive(Clone, Copy)]
enum Ty {
    Fixed(usize),
    Struct,
    Seq(u64),
}

fn types() -> HashMap<u64, Ty> {
    let mut out = HashMap::new();
    let mut names: Vec<(String, Ty)> = FIXED.iter().map(|&(n, s)| (n.to_string(), Ty::Fixed(s))).collect();
    names.extend(STRUCTS.iter().map(|s| (s.to_string(), Ty::Struct)));
    for (name, ty) in names.clone() {
        out.insert(fnv1a64(&name), ty);
        out.insert(fnv1a64(&format!("array:{name}")), Ty::Seq(fnv1a64(&name)));
        for n in 1..=8 {
            out.insert(fnv1a64(&format!("static:{n},{name}")), Ty::Seq(fnv1a64(&name)));
        }
    }
    out
}

fn u32_at(b: &[u8], i: usize) -> Result<usize, String> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or_else(|| "the garage data ends early".to_string())
}

fn u64_at(b: &[u8], i: usize) -> Result<u64, String> {
    b.get(i..i + 8).map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])).ok_or_else(|| "the garage data ends early".to_string())
}

struct Walk<'a> {
    b: &'a [u8],
    end: usize,
    types: HashMap<u64, Ty>,
}

impl Walk<'_> {
    fn value(&self, i: usize, ty: u64, depth: usize) -> Result<usize, String> {
        if depth > MAX_DEPTH {
            return Err("the garage data nests too deep".into());
        }
        let out = match self.types.get(&ty) {
            Some(Ty::Fixed(n)) => i + n,
            Some(Ty::Struct) => self.fields(i, depth + 1, |_, _, _, _| {})?,
            Some(Ty::Seq(inner)) => {
                let n = u32_at(self.b, i)?;
                if n > MAX_LIST {
                    return Err("a garage list is too long".into());
                }
                let mut j = i + 4;
                for _ in 0..n {
                    j = self.value(j, *inner, depth + 1)?;
                }
                j
            }
            None => return Err(format!("the garage data has a field type this app does not know ({ty:016x})")),
        };
        if out > self.end {
            return Err("the garage data ends early".into());
        }
        Ok(out)
    }

    fn fields(&self, mut i: usize, depth: usize, mut each: impl FnMut(u64, u64, usize, usize)) -> Result<usize, String> {
        loop {
            let name = u64_at(self.b, i)?;
            if name == 0 {
                return Ok(i + 8);
            }
            let ty = u64_at(self.b, i + 8)?;
            let j = self.value(i + 16, ty, depth)?;
            each(name, ty, i, j);
            i = j;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unlocked {
    pub record: Option<u64>,
    pub health: Option<f32>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Garage {
    pub list: Vec<Unlocked>,
    slot_at: usize,
    list_at: usize,
    list_end: usize,
}

fn read_unlocked(w: &Walk, a: usize, b: usize) -> Result<Unlocked, String> {
    let (vid, vid_ty, rec, rec_ty, hp, float) = (fnv1a64("vehicleID"), fnv1a64("vehicleGarageVehicleID"), fnv1a64("recordID"), fnv1a64("TweakDBID"), fnv1a64("health"), fnv1a64("Float"));
    let mut inner = None;
    let mut health = None;
    let end = w.fields(a, 1, |name, ty, at, _| {
        if name == vid && ty == vid_ty {
            inner = Some(at + 16);
        } else if name == hp && ty == float {
            health = Some(at + 16);
        }
    })?;
    if end != b {
        return Err("a garage entry does not end where expected".into());
    }
    let mut record = None;
    if let Some(i) = inner {
        let mut found = None;
        w.fields(i, 2, |name, ty, at, _| {
            if name == rec && ty == rec_ty {
                found = Some(at + 16);
            }
        })?;
        if let Some(at) = found {
            record = Some(u64_at(w.b, at)?);
        }
    }
    let health = match health {
        Some(at) => Some(f32::from_bits(u32_at(w.b, at)? as u32)),
        None => None,
    };
    Ok(Unlocked { record, health, bytes: w.b[a..b].to_vec() })
}

pub fn entry(tdb: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(56);
    for h in [fnv1a64("vehicleID"), fnv1a64("vehicleGarageVehicleID"), fnv1a64("recordID"), fnv1a64("TweakDBID"), tdb, 0, 0] {
        out.extend_from_slice(&h.to_le_bytes());
    }
    out
}

impl Garage {
    pub fn read(ps: &[u8]) -> Result<Garage, String> {
        let n1 = u32_at(ps, 4)?;
        let mut i = 8usize.checked_add(n1.checked_mul(4).ok_or("the persistency header is too long")?).ok_or("the persistency header is too long")?;
        if u32_at(ps, i)? != 0 {
            return Err("the persistency data has a layout this app does not know".into());
        }
        let slots = u32_at(ps, i + 4)?;
        if slots > ps.len() / 8 {
            return Err("the persistency data lists more entries than it holds".into());
        }
        i += 8;
        let class = fnv1a64(CLASS);
        let mut hits = Vec::new();
        for _ in 0..slots {
            if u64_at(ps, i)? == 0 {
                i += 8;
                continue;
            }
            let size = u32_at(ps, i + 16)?;
            let end = (i + 20).checked_add(size).filter(|&e| e <= ps.len()).ok_or("a persistency entry runs past its node")?;
            if u64_at(ps, i + 8)? == class {
                hits.push(i);
            }
            i = end;
        }
        if i != ps.len() {
            return Err("the persistency data does not end where expected".into());
        }
        let slot_at = match hits.as_slice() {
            [one] => *one,
            [] => return Err("this save has no garage record yet".into()),
            _ => return Err("this save has more than one garage record".into()),
        };
        let size = u32_at(ps, slot_at + 16)?;
        let body = slot_at + 20;
        let w = Walk { b: ps, end: body + size, types: types() };
        let list_ty = fnv1a64(LIST_TYPE);
        let mut lists = Vec::new();
        let mut j = body;
        while j < body + size {
            let ty = u64_at(ps, j + 8)?;
            let k = w.value(j + 16, ty, 0)?;
            if ty == list_ty {
                lists.push((j + 16, k));
            }
            j = k;
        }
        if j != body + size {
            return Err("the garage record does not end where expected".into());
        }
        let (list_at, list_end) = match lists.as_slice() {
            [one] => *one,
            _ => return Err("the garage record has no single unlocked-vehicle list".into()),
        };
        let n = u32_at(ps, list_at)?;
        let mut list = Vec::with_capacity(n);
        let mut a = list_at + 4;
        for _ in 0..n {
            let b = w.value(a, fnv1a64("vehicleUnlockedVehicle"), 1)?;
            list.push(read_unlocked(&w, a, b)?);
            a = b;
        }
        if a != list_end {
            return Err("the unlocked-vehicle list does not end where expected".into());
        }
        Ok(Garage { list, slot_at, list_at, list_end })
    }

    pub fn has(&self, tdb: u64) -> bool {
        self.list.iter().any(|u| u.record == Some(tdb))
    }

    pub fn unlock(&mut self, tdb: u64) {
        if !self.has(tdb) {
            self.list.push(Unlocked { record: Some(tdb), health: None, bytes: entry(tdb) });
        }
    }

    pub fn lock(&mut self, tdb: u64) {
        self.list.retain(|u| u.record != Some(tdb));
    }

    pub fn written(&self, ps: &[u8]) -> Result<Vec<u8>, String> {
        let old = Garage::read(ps)?;
        if old.slot_at != self.slot_at || old.list_at != self.list_at || old.list_end != self.list_end {
            return Err("the garage record moved since it was read".into());
        }
        if self.list.len() > MAX_LIST {
            return Err("the unlocked-vehicle list is too long".into());
        }
        let mut list = (self.list.len() as u32).to_le_bytes().to_vec();
        for u in &self.list {
            list.extend_from_slice(&u.bytes);
        }
        let old_len = self.list_end - self.list_at;
        let size = u32_at(ps, self.slot_at + 16)?;
        let new_size = u32::try_from(size - old_len + list.len()).map_err(|_| "the garage record grew too large")?;
        let mut out = Vec::with_capacity(ps.len() + list.len());
        out.extend_from_slice(&ps[..self.list_at]);
        out.extend_from_slice(&list);
        out.extend_from_slice(&ps[self.list_end..]);
        out[self.slot_at + 16..self.slot_at + 20].copy_from_slice(&new_size.to_le_bytes());
        let back = Garage::read(&out)?;
        if back.list != self.list {
            return Err("the changed garage does not read back the same".into());
        }
        Ok(out)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tweaks::tdbid;

    fn field(out: &mut Vec<u8>, name: &str, ty: &str, value: &[u8]) {
        out.extend_from_slice(&fnv1a64(name).to_le_bytes());
        out.extend_from_slice(&fnv1a64(ty).to_le_bytes());
        out.extend_from_slice(value);
    }

    pub fn ps_with(records: &[&str], with_health: usize) -> Vec<u8> {
        let mut body = Vec::new();
        let mut data = 0u32.to_le_bytes().to_vec();
        field(&mut body, "vehiclesData", "array:vehicleGarageComponentVehicleData", &data);
        let mut list = (records.len() as u32).to_le_bytes().to_vec();
        for (k, r) in records.iter().enumerate() {
            let mut e = entry(tdbid(r));
            if k < with_health {
                e.truncate(48);
                field(&mut e, "health", "Float", &0.5f32.to_le_bytes());
                e.extend_from_slice(&[0; 8]);
            }
            list.extend_from_slice(&e);
        }
        field(&mut body, "unlockedVehicleArray", LIST_TYPE, &list);
        data = 1u32.to_le_bytes().to_vec();
        let mut vid = Vec::new();
        field(&mut vid, "recordID", "TweakDBID", &tdbid("Vehicle.v_delamain_taxi").to_le_bytes());
        vid.extend_from_slice(&[0; 8]);
        data.extend_from_slice(&vid);
        field(&mut body, "mountedVehicles", "array:vehicleGarageVehicleID", &data);
        let mut ps = vec![4, 0, 0, 0];
        ps.extend_from_slice(&2u32.to_le_bytes());
        ps.extend_from_slice(&[7, 0, 0, 0, 9, 0, 0, 0]);
        ps.extend_from_slice(&0u32.to_le_bytes());
        ps.extend_from_slice(&3u32.to_le_bytes());
        ps.extend_from_slice(&[0; 8]);
        let other = [1u8; 12];
        ps.extend_from_slice(&5u64.to_le_bytes());
        ps.extend_from_slice(&fnv1a64("gameDeviceComponentPS").to_le_bytes());
        ps.extend_from_slice(&(other.len() as u32).to_le_bytes());
        ps.extend_from_slice(&other);
        ps.extend_from_slice(&6u64.to_le_bytes());
        ps.extend_from_slice(&fnv1a64(CLASS).to_le_bytes());
        ps.extend_from_slice(&(body.len() as u32).to_le_bytes());
        ps.extend_from_slice(&body);
        ps
    }

    #[test]
    fn reads_and_edits_the_unlocked_list() {
        let ps = ps_with(&["Vehicle.v_sport2_quadra_type66_player", "Vehicle.v_standard2_archer_hella_player"], 1);
        let g = Garage::read(&ps).unwrap();
        assert_eq!(g.list.len(), 2);
        assert_eq!(g.list[0].health, Some(0.5));
        assert_eq!(g.list[0].bytes.len(), 76);
        assert!(g.has(tdbid("Vehicle.v_standard2_archer_hella_player")));
        assert_eq!(g.written(&ps).unwrap(), ps);
        let mut e = g.clone();
        e.unlock(tdbid("Vehicle.v_sportbike1_yaiba_kusanagi_player"));
        e.unlock(tdbid("Vehicle.v_sportbike1_yaiba_kusanagi_player"));
        e.lock(tdbid("Vehicle.v_sport2_quadra_type66_player"));
        let out = e.written(&ps).unwrap();
        assert_eq!(out.len(), ps.len() + 56 - 76);
        let back = Garage::read(&out).unwrap();
        let recs: Vec<u64> = back.list.iter().filter_map(|u| u.record).collect();
        assert_eq!(recs, [tdbid("Vehicle.v_standard2_archer_hella_player"), tdbid("Vehicle.v_sportbike1_yaiba_kusanagi_player")]);
    }

    #[test]
    fn refuses_unknown_types() {
        let mut ps = ps_with(&["Vehicle.v_standard2_archer_hella_player"], 0);
        let at = ps.len() - 24;
        ps[at..at + 8].copy_from_slice(&fnv1a64("String").to_le_bytes());
        assert!(Garage::read(&ps).is_err());
    }
}
