use std::collections::HashMap;

use crate::savefile::{Node, Save};

pub const DEVELOPMENT_NODE: &str = "ScriptableSystemsContainer";
pub const STATS_NODE: &str = "StatsSystem";
const MODIFIER: &str = "gameConstantStatModifier";
const PLAYER: u64 = 1;
const FORCED: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Level,
    Attribute,
    Skill,
    Points,
}

pub struct Def {
    pub kind: Kind,
    pub key: &'static str,
    pub label: &'static str,
    pub min: i32,
    pub max: i32,
    pub meta: Option<&'static str>,
}

const fn def(kind: Kind, key: &'static str, label: &'static str, min: i32, max: i32, meta: Option<&'static str>) -> Def {
    Def { kind, key, label, min, max, meta }
}

pub const DEFS: [Def; 15] = [
    def(Kind::Level, "Level", "Level", 1, 60, Some("level")),
    def(Kind::Level, "StreetCred", "Street Cred", 1, 50, Some("streetCred")),
    def(Kind::Attribute, "Strength", "Body", 3, 20, Some("strength")),
    def(Kind::Attribute, "Reflexes", "Reflexes", 3, 20, Some("reflexes")),
    def(Kind::Attribute, "TechnicalAbility", "Technical Ability", 3, 20, Some("technicalAbility")),
    def(Kind::Attribute, "Intelligence", "Intelligence", 3, 20, Some("intelligence")),
    def(Kind::Attribute, "Cool", "Cool", 3, 20, Some("cool")),
    def(Kind::Skill, "StrengthSkill", "Solo", 1, 60, None),
    def(Kind::Skill, "ReflexesSkill", "Shinobi", 1, 60, None),
    def(Kind::Skill, "TechnicalAbilitySkill", "Engineer", 1, 60, None),
    def(Kind::Skill, "IntelligenceSkill", "Netrunner", 1, 60, None),
    def(Kind::Skill, "CoolSkill", "Headhunter", 1, 60, None),
    def(Kind::Points, "Attribute", "Attribute points", 0, 999, None),
    def(Kind::Points, "Primary", "Perk points", 0, 999, None),
    def(Kind::Points, "Espionage", "Relic points", 0, 999, None),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub value: i32,
    pub missing: Option<String>,
    at: Option<usize>,
    exp_at: Option<usize>,
    holder: Option<usize>,
    forced_at: Option<usize>,
    pub forced: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub values: Vec<Value>,
}

pub(crate) fn u16_at(d: &[u8], i: usize) -> Result<usize, String> {
    d.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).ok_or_else(|| "the stats data ends early".to_string())
}

pub(crate) fn u32_at(d: &[u8], i: usize) -> Result<usize, String> {
    d.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or_else(|| "the stats data ends early".to_string())
}

fn i32_at(d: &[u8], i: usize) -> Result<i32, String> {
    u32_at(d, i).map(|v| v as u32 as i32)
}

pub(crate) fn u64_at(d: &[u8], i: usize) -> Result<u64, String> {
    d.get(i..i + 8).map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])).ok_or_else(|| "the stats data ends early".to_string())
}

fn f32_at(d: &[u8], i: usize) -> Result<f32, String> {
    u32_at(d, i).map(|v| f32::from_bits(v as u32))
}

fn put_u32(d: &mut [u8], i: usize, v: u32) {
    d[i..i + 4].copy_from_slice(&v.to_le_bytes());
}

pub fn fnv1a64(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

const ENUMS: [&str; 4] = ["gamedataProficiencyType", "gamedataStatType", "gamedataDevelopmentPointType", "gameStatIDType"];

fn plain_size(ty: &str) -> Option<usize> {
    match ty {
        "Bool" | "Uint8" | "Int8" => Some(1),
        "Uint16" | "Int16" | "CName" => Some(2),
        "Int32" | "Uint32" | "Float" => Some(4),
        "Uint64" | "Int64" | "Double" | "TweakDBID" => Some(8),
        t if ENUMS.contains(&t) => Some(2),
        t if t.starts_with("handle:") || t.starts_with("whandle:") => Some(4),
        _ => None,
    }
}

pub(crate) struct Pkg<'a> {
    pub(crate) d: &'a [u8],
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) names: Vec<String>,
    pub(crate) chunks: Vec<(usize, usize)>,
    pub(crate) desc_at: usize,
}

pub(crate) struct Field {
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) at: usize,
}

impl<'a> Pkg<'a> {
    pub(crate) fn open(d: &'a [u8], node: &Node, first: usize) -> Result<Pkg<'a>, String> {
        let start = node.offset.checked_sub(first).ok_or("a stats node points into the header")?;
        let end = start + node.size;
        if node.size < 40 || end > d.len() {
            return Err(format!("the {} node is cut short", node.name));
        }
        if u32_at(d, start + 4)? != node.size - 8 {
            return Err(format!("the {} node's package size does not match the node", node.name));
        }
        if d[start + 8] != 4 || u16_at(d, start + 10)? != 6 {
            return Err(format!("the {} node uses a package layout this app does not know (version {}, {} sections)", node.name, d[start + 8], u16_at(d, start + 10)?));
        }
        let name_desc = u32_at(d, start + 16)?;
        let name_data = u32_at(d, start + 20)?;
        let chunk_desc = u32_at(d, start + 24)?;
        let chunk_data = u32_at(d, start + 28)?;
        if name_desc != 0 || name_data % 4 != 0 || name_data == 0 || chunk_desc > chunk_data || (chunk_data - chunk_desc) % 8 != 0 {
            return Err(format!("the {} node's package header does not add up", node.name));
        }
        let fits = |base: usize| -> bool { base + chunk_data <= end && u32_at(d, base).map(|x| x & 0xFF_FFFF == name_data).unwrap_or(false) };
        let mut base = start + 32;
        if !fits(base) {
            let skip = u32_at(d, base)?;
            base = base + 4 + 8 * skip;
            if skip > 100_000 || !fits(base) {
                return Err(format!("the {} node's name table was not found", node.name));
            }
        }
        let mut names = Vec::with_capacity(name_data / 4);
        for k in 0..name_data / 4 {
            let x = u32_at(d, base + 4 * k)?;
            let (o, n) = (x & 0xFF_FFFF, x >> 24);
            let raw = d.get(base + o..base + o + n).filter(|_| base + o + n <= base + chunk_desc).ok_or("a name runs past the name table")?;
            names.push(String::from_utf8_lossy(raw.strip_suffix(&[0]).unwrap_or(raw)).into_owned());
        }
        let mut chunks = Vec::with_capacity((chunk_data - chunk_desc) / 8);
        for k in 0..(chunk_data - chunk_desc) / 8 {
            let ty = u32_at(d, base + chunk_desc + 8 * k)?;
            let at = base + u32_at(d, base + chunk_desc + 8 * k + 4)?;
            if ty >= names.len() || at < base + chunk_data || at >= end {
                return Err(format!("chunk {k} of the {} node points outside it", node.name));
            }
            chunks.push((ty, at));
        }
        Ok(Pkg { d, start, end, names, chunks, desc_at: base + chunk_desc })
    }

    pub(crate) fn name(&self, i: usize) -> Result<&str, String> {
        self.names.get(i).map(String::as_str).ok_or_else(|| "a name index is out of range".to_string())
    }

    pub(crate) fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    pub(crate) fn fields(&self, p: usize) -> Result<Vec<Field>, String> {
        let n = u16_at(self.d, p)?;
        let mut out = Vec::with_capacity(n);
        for k in 0..n {
            let q = p + 2 + 8 * k;
            let name = self.name(u16_at(self.d, q)?)?.to_string();
            let ty = self.name(u16_at(self.d, q + 2)?)?.to_string();
            let off = u32_at(self.d, q + 4)?;
            if off < 2 + 8 * n || p + off >= self.end {
                return Err(format!("the {name} field points outside its table"));
            }
            out.push(Field { name, ty, at: p + off });
        }
        Ok(out)
    }

    fn value_end(&self, ty: &str, at: usize) -> Result<usize, String> {
        if let Some(n) = plain_size(ty) {
            return Ok(at + n);
        }
        if let Some(inner) = ty.strip_prefix("array:") {
            let count = u32_at(self.d, at)?;
            if let Some(n) = plain_size(inner) {
                return Ok(at + 4 + count * n);
            }
            let mut p = at + 4;
            for _ in 0..count {
                p = self.struct_end(p)?;
            }
            return Ok(p);
        }
        Err(format!("a field of type {ty} has a layout this app does not know"))
    }

    fn struct_end(&self, p: usize) -> Result<usize, String> {
        let fields = self.fields(p)?;
        let mut end = p + 2 + 8 * fields.len();
        for f in &fields {
            end = end.max(self.value_end(&f.ty, f.at)?);
        }
        if end > self.end {
            return Err("a table runs past the end of its node".into());
        }
        Ok(end)
    }

    fn array(&self, f: &Field) -> Result<Vec<usize>, String> {
        let count = u32_at(self.d, f.at)?;
        let mut out = Vec::with_capacity(count);
        let mut p = f.at + 4;
        for _ in 0..count {
            out.push(p);
            p = self.struct_end(p)?;
        }
        Ok(out)
    }

    fn enum_name(&self, f: &Field) -> Result<String, String> {
        Ok(self.name(u16_at(self.d, f.at)?)?.to_string())
    }
}

pub(crate) fn get<'f>(fields: &'f [Field], name: &str) -> Option<&'f Field> {
    fields.iter().find(|f| f.name == name)
}

fn node<'n>(nodes: &'n [Node], name: &str) -> Result<&'n Node, String> {
    let mut hits = nodes.iter().filter(|n| n.name == name);
    let n = hits.next().ok_or(format!("this save has no {name} node"))?;
    if hits.next().is_some() {
        return Err(format!("this save has more than one {name} node"));
    }
    Ok(n)
}

struct Development {
    chunk: usize,
    proficiencies: Vec<(String, Vec<Field>, usize)>,
    attributes: Vec<(String, Vec<Field>, usize)>,
    points: Vec<(String, Vec<Field>, usize)>,
}

fn development(p: &Pkg) -> Result<Development, String> {
    let mut found = None;
    for (k, &(ty, at)) in p.chunks.iter().enumerate() {
        if p.name(ty)? != "PlayerDevelopmentData" {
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
            if found.is_some() {
                return Err("this save has two development records for V".into());
            }
            found = Some((k, fields));
        }
    }
    let (chunk, fields) = found.ok_or("this save has no development record for V")?;
    let list = |name: &str, kind: &str, default: &str| -> Result<Vec<(String, Vec<Field>, usize)>, String> {
        let f = get(&fields, name).ok_or(format!("V's development record has no {name} list"))?;
        if !f.ty.starts_with("array:") {
            return Err(format!("V's {name} list has an unknown layout"));
        }
        let mut out = Vec::new();
        for at in p.array(f)? {
            let inner = p.fields(at)?;
            let key = match get(&inner, kind) {
                Some(t) => p.enum_name(t)?,
                None => default.to_string(),
            };
            out.push((key, inner, at));
        }
        Ok(out)
    };
    Ok(Development { chunk, proficiencies: list("proficiencies", "type", "Assault")?, attributes: list("attributes", "attributeName", "")?, points: list("devPoints", "type", "Attribute")? })
}

fn forced(p: &Pkg) -> Result<HashMap<u64, (usize, f32)>, String> {
    let (_, at) = *p.chunks.iter().find(|(ty, _)| p.names.get(*ty).map(|n| n == "gameStatsStateMapStructure").unwrap_or(false)).ok_or("the stats node has no stats map")?;
    let fields = p.fields(at)?;
    let values = get(&fields, "valuesOptimized").filter(|f| f.ty == "array:gameSavedStatsDataOptimized").ok_or("this save keeps its stats in the layout from before patch 2.5, which this version does not edit")?;
    let slices = get(&fields, "sharedBufferSlices").filter(|f| f.ty == "array:gameBufferSlice").ok_or("the stats map has no slice list")?;
    let buffer = get(&fields, "sharedDataBuffer").filter(|f| f.ty == "DataBuffer").ok_or("the stats map has no shared buffer")?;
    let mut table = Vec::new();
    for at in p.array(slices)? {
        let inner = p.fields(at)?;
        let combined = match get(&inner, "combined") {
            Some(f) => u32_at(p.d, f.at)?,
            None => 0,
        };
        let offset = match get(&inner, "offset") {
            Some(f) => u32_at(p.d, f.at)?,
            None => 0,
        };
        table.push((combined, offset));
    }
    let mut users = vec![0usize; table.len()];
    let mut player: Option<Vec<usize>> = None;
    for at in p.array(values)? {
        let inner = p.fields(at)?;
        let mut mine = Vec::new();
        if let Some(f) = get(&inner, "bufferSliceIndices") {
            if f.ty != "array:Uint16" {
                return Err("a stats entry has an unknown slice list".into());
            }
            let count = u32_at(p.d, f.at)?;
            for k in 0..count {
                let s = u16_at(p.d, f.at + 4 + 2 * k)?;
                *users.get_mut(s).ok_or("a stats entry names a slice that does not exist")? += 1;
                mine.push(s);
            }
        }
        let hash = match get(&inner, "entityHash") {
            Some(f) => u64_at(p.d, f.at)?,
            None => 0,
        };
        let entity = match get(&inner, "idType") {
            Some(f) => p.enum_name(f)? == "EntityID",
            None => true,
        };
        if hash == PLAYER && entity {
            if player.is_some() {
                return Err("the stats map has two entries for V".into());
            }
            player = Some(mine);
        }
    }
    let mine = player.ok_or("the stats map has no entry for V")?;
    let forced: Vec<usize> = mine.into_iter().filter(|&s| table[s].0 >> 30 == FORCED).collect();
    let &[slice] = forced.as_slice() else { return Err(format!("V has {} forced stat slices, this app knows one", forced.len())) };
    if users[slice] != 1 {
        return Err("V's stat slice is shared with other entries, so it is left as it is".into());
    }
    let size = u32_at(p.d, buffer.at)?;
    let data = buffer.at + 4;
    if data + size > p.end {
        return Err("the shared stats buffer runs past its node".into());
    }
    let (combined, offset) = table[slice];
    let (mut i, end) = (data + offset, data + offset + (combined & 0x3FFF_FFFF));
    if end > data + size {
        return Err("V's stat slice runs past the shared buffer".into());
    }
    let mut out = HashMap::new();
    while i < end {
        let head = p.d[i];
        if head & 0x80 == 0 || head & 0x40 != 0 {
            return Err("V's stat slice holds an entry this app does not know".into());
        }
        let n = (head & 0x3F) as usize;
        let class = p.d.get(i + 1..i + 1 + n).ok_or("V's stat slice is cut short")?;
        if class != MODIFIER.as_bytes() {
            return Err(format!("V's stat slice holds a {} entry this app does not know", String::from_utf8_lossy(class)));
        }
        let at = i + 1 + n;
        if at + 16 > end {
            return Err("V's stat slice is cut short".into());
        }
        let hash = u64_at(p.d, at)?;
        if out.insert(hash, (at + 12, f32_at(p.d, at + 12)?)).is_some() {
            return Err("V's stat slice sets one stat twice".into());
        }
        i = at + 16;
    }
    Ok(out)
}

pub fn read_data(d: &[u8], nodes: &[Node], first: usize) -> Result<Stats, String> {
    let dev_pkg = Pkg::open(d, node(nodes, DEVELOPMENT_NODE)?, first)?;
    let dev = development(&dev_pkg)?;
    let stats_pkg = Pkg::open(d, node(nodes, STATS_NODE)?, first)?;
    let forced = forced(&stats_pkg)?;
    let mut values = Vec::with_capacity(DEFS.len());
    for def in &DEFS {
        let (list, field) = match def.kind {
            Kind::Level | Kind::Skill => (&dev.proficiencies, "currentLevel"),
            Kind::Attribute => (&dev.attributes, "value"),
            Kind::Points => (&dev.points, "unspent"),
        };
        let mut v = Value { value: 0, missing: None, at: None, exp_at: None, holder: None, forced_at: None, forced: None };
        let hits: Vec<&(String, Vec<Field>, usize)> = list.iter().filter(|(k, _, _)| k == def.key).collect();
        match hits.as_slice() {
            [] => v.missing = Some("not in this save".into()),
            [(_, fields, at)] => match get(fields, field) {
                Some(f) if f.ty == "Int32" => {
                    v.value = i32_at(d, f.at)?;
                    v.at = Some(f.at);
                    if def.kind != Kind::Points {
                        v.exp_at = get(fields, "currentExp").filter(|e| e.ty == "Int32").map(|e| e.at);
                    }
                }
                Some(_) => v.missing = Some("stored in a layout this app does not know".into()),
                None if def.kind == Kind::Points => v.holder = Some(*at),
                None => v.missing = Some("not set in this save".into()),
            },
            _ => v.missing = Some("listed twice in this save".into()),
        }
        if def.kind != Kind::Points && v.missing.is_none() {
            match forced.get(&fnv1a64(def.key)) {
                Some(&(at, f)) => {
                    v.forced_at = Some(at);
                    v.forced = Some(f);
                }
                None => v.missing = Some("has no stat entry in this save".into()),
            }
        }
        values.push(v);
    }
    Ok(Stats { values })
}

pub fn read(save: &Save) -> Result<Stats, String> {
    read_data(&save.data()?, &save.layout.nodes, save.layout.first)
}

fn insert_points(d: &mut Vec<u8>, nodes: &mut [Node], first: usize, holder: usize, value: i32) -> Result<(), String> {
    let (ssc_start, chunk_start, unspent, int32, end, n, prop_fix, chunk_fix) = {
        let pkg = Pkg::open(d, node(nodes, DEVELOPMENT_NODE)?, first)?;
        let dev = development(&pkg)?;
        let (unspent, int32) = match (pkg.index("unspent"), pkg.index("Int32")) {
            (Some(a), Some(b)) if a <= 0xFFFF && b <= 0xFFFF => (a, b),
            _ => return Err("this save's names lack \"unspent\", so a point count can't be added".into()),
        };
        let fields = pkg.fields(holder)?;
        if get(&fields, "unspent").is_some() {
            return Err("the point count is already there".into());
        }
        let end = pkg.struct_end(holder)?;
        let chunk_start = pkg.chunks[dev.chunk].1;
        let props = pkg.fields(chunk_start)?;
        let prop_fix: Vec<usize> = (0..props.len()).filter(|&k| props[k].at >= end).map(|k| chunk_start + 2 + 8 * k + 4).collect();
        let chunk_fix: Vec<usize> = (0..pkg.chunks.len()).filter(|&k| pkg.chunks[k].1 >= end).map(|k| pkg.desc_at + 8 * k + 4).collect();
        (pkg.start, chunk_start, unspent, int32, end, fields.len(), prop_fix, chunk_fix)
    };
    if holder <= chunk_start {
        return Err("the point entry lies outside V's record".into());
    }
    let grow = 12usize;
    let old = d[holder..end].to_vec();
    let mut new = Vec::with_capacity(old.len() + grow);
    new.extend_from_slice(&((n + 1) as u16).to_le_bytes());
    for k in 0..n {
        let q = 2 + 8 * k;
        new.extend_from_slice(&old[q..q + 4]);
        let off = u32::from_le_bytes([old[q + 4], old[q + 5], old[q + 6], old[q + 7]]) + 8;
        new.extend_from_slice(&off.to_le_bytes());
    }
    new.extend_from_slice(&(unspent as u16).to_le_bytes());
    new.extend_from_slice(&(int32 as u16).to_le_bytes());
    new.extend_from_slice(&((old.len() + 8) as u32).to_le_bytes());
    new.extend_from_slice(&old[2 + 8 * n..]);
    new.extend_from_slice(&value.to_le_bytes());
    for at in prop_fix.iter().chain(&chunk_fix) {
        let v = u32_at(d, *at)? as u32;
        put_u32(d, *at, v + grow as u32);
    }
    let size = u32_at(d, ssc_start + 4)? as u32;
    put_u32(d, ssc_start + 4, size + grow as u32);
    d.splice(holder..end, new);
    for nd in nodes.iter_mut() {
        let o = nd.offset - first;
        if o <= holder && o + nd.size >= end {
            nd.size += grow;
        } else if o >= end {
            nd.offset += grow;
        } else if o > holder {
            return Err("a node starts inside the point entry".into());
        }
    }
    Ok(())
}

pub fn edit_data(d: &mut Vec<u8>, nodes: &mut [Node], first: usize, wanted: &[i32]) -> Result<bool, String> {
    if wanted.len() != DEFS.len() {
        return Err("the stats list does not match".into());
    }
    let mut now = read_data(d, nodes, first)?;
    let mut grew = false;
    for (k, def) in DEFS.iter().enumerate() {
        let w = wanted[k];
        let v = &now.values[k];
        if w == v.value {
            continue;
        }
        if let Some(why) = &v.missing {
            return Err(format!("{} can't be changed: {why}", def.label));
        }
        if w < def.min || w > def.max {
            return Err(format!("{} must be between {} and {}", def.label, def.min, def.max));
        }
        if v.at.is_none() {
            let holder = v.holder.ok_or(format!("{} has nowhere to go", def.label))?;
            insert_points(d, nodes, first, holder, w)?;
            grew = true;
            now = read_data(d, nodes, first)?;
        }
    }
    for (k, def) in DEFS.iter().enumerate() {
        let w = wanted[k];
        let v = &now.values[k];
        if w == v.value {
            continue;
        }
        let at = v.at.ok_or(format!("{} has nowhere to go", def.label))?;
        put_u32(d, at, w as u32);
        if let Some(e) = v.exp_at {
            put_u32(d, e, 0);
        }
        if let Some(f) = v.forced_at {
            put_u32(d, f, (w as f32).to_bits());
        }
    }
    let check = read_data(d, nodes, first)?;
    for (k, def) in DEFS.iter().enumerate() {
        let v = &check.values[k];
        let changed = wanted[k] != now.values[k].value;
        if v.value != wanted[k] || (changed && v.forced.is_some() && v.forced != Some(wanted[k] as f32)) {
            return Err(format!("{} did not read back as {}", def.label, wanted[k]));
        }
    }
    Ok(grew)
}

pub fn edited(save: &Save, wanted: &[i32]) -> Result<Vec<u8>, String> {
    let l = &save.layout;
    let before = save.data()?;
    let mut d = before.clone();
    let mut nodes = l.nodes.clone();
    let grew = edit_data(&mut d, &mut nodes, l.first, wanted)?;
    let out = if grew {
        save.rewritten(&d, &nodes)?
    } else {
        let mut patches = Vec::new();
        let mut i = 0;
        while i < d.len() {
            if d[i] == before[i] {
                i += 1;
                continue;
            }
            let s = i;
            while i < d.len() && d[i] != before[i] {
                i += 1;
            }
            patches.push((l.first + s, d[s..i].to_vec()));
        }
        save.patched(&patches)?
    };
    let back = Save::parse(out.clone())?;
    if back.data()? != d {
        return Err("the changed save does not read back the same".into());
    }
    let got = read(&back)?;
    if got.values.iter().zip(wanted).any(|(v, w)| v.value != *w) {
        return Err("the changed save does not hold the new values".into());
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::savefile::tests::build;

    pub struct Names(pub Vec<String>);

    impl Names {
        pub fn id(&mut self, n: &str) -> u16 {
            if let Some(i) = self.0.iter().position(|x| x == n) {
                return i as u16;
            }
            self.0.push(n.to_string());
            (self.0.len() - 1) as u16
        }
    }

    pub fn class(names: &mut Names, fields: &[(&str, &str, Vec<u8>)]) -> Vec<u8> {
        let n = fields.len();
        let mut out = (n as u16).to_le_bytes().to_vec();
        let mut off = 2 + 8 * n;
        for (name, ty, v) in fields {
            out.extend_from_slice(&names.id(name).to_le_bytes());
            out.extend_from_slice(&names.id(ty).to_le_bytes());
            out.extend_from_slice(&(off as u32).to_le_bytes());
            off += v.len();
        }
        for (_, _, v) in fields {
            out.extend_from_slice(v);
        }
        out
    }

    pub fn array(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (items.len() as u32).to_le_bytes().to_vec();
        for i in items {
            out.extend_from_slice(i);
        }
        out
    }

    pub fn package(index: i32, mut names: Names, roots: Option<usize>, chunks: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let types: Vec<u16> = chunks.iter().map(|(t, _)| names.id(t)).collect();
        let count = names.0.len();
        let mut pool = Vec::new();
        let mut desc = Vec::new();
        for n in &names.0 {
            desc.push(((4 * count + pool.len()) as u32) | (((n.len() + 1) as u32) << 24));
            pool.extend_from_slice(n.as_bytes());
            pool.push(0);
        }
        let name_data = 4 * count;
        let chunk_desc = name_data + pool.len();
        let chunk_data = chunk_desc + 8 * chunks.len();
        let mut body = Vec::new();
        for d in &desc {
            body.extend_from_slice(&d.to_le_bytes());
        }
        body.extend_from_slice(&pool);
        let mut at = chunk_data;
        for (k, (_, c)) in chunks.iter().enumerate() {
            body.extend_from_slice(&(types[k] as u32).to_le_bytes());
            body.extend_from_slice(&(at as u32).to_le_bytes());
            at += c.len();
        }
        for (_, c) in chunks {
            body.extend_from_slice(c);
        }
        let mut pkg = vec![4u8, 0, 6, 0];
        pkg.extend_from_slice(&(roots.unwrap_or(1) as u32).to_le_bytes());
        for v in [0, name_data, chunk_desc, chunk_data] {
            pkg.extend_from_slice(&(v as u32).to_le_bytes());
        }
        if let Some(r) = roots {
            pkg.extend_from_slice(&(r as u32).to_le_bytes());
            for k in 0..r {
                pkg.extend_from_slice(&(0x1234_5678_9abc_0000u64 + k as u64).to_le_bytes());
            }
        }
        pkg.extend_from_slice(&body);
        let mut out = index.to_le_bytes().to_vec();
        out.extend_from_slice(&(pkg.len() as u32).to_le_bytes());
        out.extend_from_slice(&pkg);
        out
    }

    fn i32b(v: i32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }

    pub fn development_node(index: i32, attribute_points: Option<i32>, relic: Option<i32>) -> Vec<u8> {
        let mut nm = Names(Vec::new());
        let mut prof = Vec::new();
        for (ty, level, exp) in [(None, 1, 0), (Some("CoolSkill"), 12, 300), (Some("IntelligenceSkill"), 5, 0), (Some("Level"), 20, 1500), (Some("ReflexesSkill"), 7, 0), (Some("StreetCred"), 18, 40), (Some("StrengthSkill"), 9, 0), (Some("TechnicalAbilitySkill"), 3, 0)] {
            let mut f: Vec<(&str, &str, Vec<u8>)> = Vec::new();
            if let Some(t) = ty {
                let id = nm.id(t);
                f.push(("type", "gamedataProficiencyType", id.to_le_bytes().to_vec()));
            }
            f.push(("currentLevel", "Int32", i32b(level)));
            if exp > 0 {
                f.push(("currentExp", "Int32", i32b(exp)));
            }
            prof.push(class(&mut nm, &f));
        }
        let mut attrs = Vec::new();
        for (name, v) in [("Cool", 6), ("Espionage", 0), ("Intelligence", 4), ("Reflexes", 8), ("Strength", 10), ("TechnicalAbility", 3)] {
            let id = nm.id(name);
            let mut f: Vec<(&str, &str, Vec<u8>)> = vec![("attributeName", "gamedataStatType", id.to_le_bytes().to_vec())];
            if v > 0 {
                f.push(("value", "Int32", i32b(v)));
            }
            f.push(("id", "TweakDBID", 0x0102_0304_0506_0708u64.to_le_bytes().to_vec()));
            attrs.push(class(&mut nm, &f));
        }
        let mut points = Vec::new();
        let mut a: Vec<(&str, &str, Vec<u8>)> = vec![("spent", "Int32", i32b(30))];
        if let Some(p) = attribute_points {
            a.push(("unspent", "Int32", i32b(p)));
        }
        points.push(class(&mut nm, &a));
        let esp = nm.id("Espionage");
        let mut e: Vec<(&str, &str, Vec<u8>)> = vec![("type", "gamedataDevelopmentPointType", esp.to_le_bytes().to_vec()), ("spent", "Int32", i32b(2))];
        if let Some(r) = relic {
            e.push(("unspent", "Int32", i32b(r)));
        }
        points.push(class(&mut nm, &e));
        let pri = nm.id("Primary");
        points.push(class(&mut nm, &[("type", "gamedataDevelopmentPointType", pri.to_le_bytes().to_vec()), ("spent", "Int32", i32b(40)), ("unspent", "Int32", i32b(4))]));
        let owner = class(&mut nm, &[("hash", "Uint64", 1u64.to_le_bytes().to_vec())]);
        let other_owner = class(&mut nm, &[("hash", "Uint64", 77u64.to_le_bytes().to_vec())]);
        let other = class(&mut nm, &[("ownerID", "entEntityID", other_owner), ("highestCompletedMinigameLevel", "Int32", i32b(2))]);
        let mine = class(&mut nm, &[("ownerID", "entEntityID", owner), ("proficiencies", "array:SProficiency", array(&prof)), ("attributes", "array:SAttribute", array(&attrs)), ("devPoints", "array:SDevelopmentPoints", array(&points)), ("highestCompletedMinigameLevel", "Int32", i32b(3))]);
        let system = class(&mut nm, &[("playerData", "array:handle:PlayerDevelopmentData", [1u32.to_le_bytes(), 2u32.to_le_bytes()].concat().to_vec())]);
        let after = class(&mut nm, &[("note", "Int32", i32b(99))]);
        package(index, nm, Some(3), &[("PlayerDevelopmentSystem", system), ("PlayerDevelopmentData", mine), ("PlayerDevelopmentData", other), ("SomeLaterSystem", after)])
    }

    pub fn modifier(stat: &str, v: f32) -> Vec<u8> {
        let mut out = vec![0x80 | MODIFIER.len() as u8];
        out.extend_from_slice(MODIFIER.as_bytes());
        out.extend_from_slice(&fnv1a64(stat).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
        out
    }

    pub fn stats_node(index: i32, shared: bool) -> Vec<u8> {
        let mut nm = Names(Vec::new());
        let other = modifier("Quality", 2.0);
        let mut forced = Vec::new();
        for (s, v) in [("CoolSkill", 12.0), ("IntelligenceSkill", 5.0), ("ReflexesSkill", 7.0), ("StreetCred", 18.0), ("StrengthSkill", 9.0), ("TechnicalAbilitySkill", 3.0), ("Cool", 6.0), ("Intelligence", 4.0), ("Reflexes", 8.0), ("Strength", 10.0), ("TechnicalAbility", 3.0), ("Level", 20.0)] {
            forced.extend_from_slice(&modifier(s, v));
        }
        let mut buf = other.clone();
        buf.extend_from_slice(&forced);
        let slices = vec![class(&mut nm, &[("combined", "Uint32", (other.len() as u32).to_le_bytes().to_vec())]), class(&mut nm, &[("combined", "Uint32", ((forced.len() as u32) | (1 << 30)).to_le_bytes().to_vec()), ("offset", "Uint32", (other.len() as u32).to_le_bytes().to_vec())])];
        let idx = |list: &[u16]| -> Vec<u8> {
            let mut out = (list.len() as u32).to_le_bytes().to_vec();
            for i in list {
                out.extend_from_slice(&i.to_le_bytes());
            }
            out
        };
        let item = nm.id("ItemID");
        let mut values = vec![class(&mut nm, &[("bufferSliceIndices", "array:Uint16", idx(&[0])), ("entityHash", "Uint64", 55u64.to_le_bytes().to_vec()), ("seed", "Uint32", 9u32.to_le_bytes().to_vec()), ("idType", "gameStatIDType", item.to_le_bytes().to_vec())])];
        values.push(class(&mut nm, &[("bufferSliceIndices", "array:Uint16", idx(&[0, 1])), ("inactiveStatsIndices", "array:Uint16", idx(&[0])), ("entityHash", "Uint64", 1u64.to_le_bytes().to_vec()), ("seed", "Uint32", 7u32.to_le_bytes().to_vec())]));
        if shared {
            values.push(class(&mut nm, &[("bufferSliceIndices", "array:Uint16", idx(&[1])), ("entityHash", "Uint64", 66u64.to_le_bytes().to_vec())]));
        }
        let mut data_buffer = (buf.len() as u32).to_le_bytes().to_vec();
        data_buffer.extend_from_slice(&buf);
        let map = class(&mut nm, &[("valuesOptimized", "array:gameSavedStatsDataOptimized", array(&values)), ("sharedBufferSlices", "array:gameBufferSlice", array(&slices)), ("sharedDataBuffer", "DataBuffer", data_buffer)]);
        package(index, nm, None, &[("gameStatsStateMapStructure", map)])
    }

    pub fn sample(attribute_points: Option<i32>, relic: Option<i32>, shared: bool) -> Vec<u8> {
        let lead = vec![7u8; 1000];
        let dev = development_node(1, attribute_points, relic);
        let stats = stats_node(2, shared);
        let tail: Vec<u8> = (0..600_000u32).map(|k| (k % 247) as u8).collect();
        let mut data = lead.clone();
        let dev_at = data.len();
        data.extend_from_slice(&dev);
        let stats_at = data.len();
        data.extend_from_slice(&stats);
        let tail_at = data.len();
        data.extend_from_slice(&tail);
        build(&data, &[("GameSessionDesc", 0, 58), (DEVELOPMENT_NODE, dev_at, dev.len()), (STATS_NODE, stats_at, stats.len()), ("ModdingSystem", tail_at, 5), ("Later", tail_at + 5, tail.len() - 5)], 0x10000)
    }

    fn values(s: &Stats) -> Vec<i32> {
        s.values.iter().map(|v| v.value).collect()
    }

    fn key(k: &str) -> usize {
        DEFS.iter().position(|d| d.key == k).unwrap()
    }

    #[test]
    fn reads_vs_numbers() {
        let s = Save::parse(sample(Some(5), None, false)).unwrap();
        let st = read(&s).unwrap();
        assert_eq!(values(&st), vec![20, 18, 10, 8, 3, 4, 6, 9, 7, 3, 5, 12, 5, 4, 0]);
        assert_eq!(st.values[key("Level")].forced, Some(20.0));
        assert!(st.values.iter().all(|v| v.missing.is_none()));
        assert_eq!(fnv1a64("Level"), 0xaa8a_a81a_d6f0_55fd);
    }

    #[test]
    fn in_place_edits_change_only_those_numbers() {
        let s = Save::parse(sample(Some(5), Some(1), false)).unwrap();
        let mut want = values(&read(&s).unwrap());
        want[key("Level")] = 31;
        want[key("Strength")] = 15;
        want[key("CoolSkill")] = 60;
        want[key("Primary")] = 9;
        let out = edited(&s, &want).unwrap();
        let back = Save::parse(out).unwrap();
        let st = read(&back).unwrap();
        assert_eq!(values(&st), want);
        assert_eq!(st.values[key("Level")].forced, Some(31.0));
        assert_eq!(st.values[key("Strength")].forced, Some(15.0));
        assert_eq!(st.values[key("CoolSkill")].forced, Some(60.0));
        let before = s.data().unwrap();
        let after = back.data().unwrap();
        assert_eq!(before.len(), after.len());
        let changed = (0..before.len()).filter(|&i| before[i] != after[i]).count();
        assert!(changed <= 4 * 4 + 3 * 4 + 2 * 4, "{changed} bytes changed");
        assert_eq!(back.layout.nodes, s.layout.nodes);
    }

    #[test]
    fn a_zero_point_count_is_added() {
        let s = Save::parse(sample(None, None, false)).unwrap();
        let st = read(&s).unwrap();
        assert_eq!(st.values[key("Attribute")].value, 0);
        assert_eq!(st.values[key("Espionage")].value, 0);
        let mut want = values(&st);
        want[key("Attribute")] = 7;
        want[key("Espionage")] = 3;
        want[key("Level")] = 21;
        let out = edited(&s, &want).unwrap();
        let back = Save::parse(out).unwrap();
        assert_eq!(values(&read(&back).unwrap()), want);
        let grow = 24;
        for (a, b) in s.layout.nodes.iter().zip(&back.layout.nodes) {
            match a.name.as_str() {
                DEVELOPMENT_NODE => assert_eq!((b.offset, b.size), (a.offset, a.size + grow)),
                "GameSessionDesc" => assert_eq!(b, a),
                _ => assert_eq!((b.offset, b.size), (a.offset + grow, a.size)),
            }
        }
        let (old, new) = (s.data().unwrap(), back.data().unwrap());
        let later = |sv: &Save, d: &[u8]| {
            let n = sv.layout.find("Later").unwrap().1;
            d[n.offset - sv.layout.first..n.offset - sv.layout.first + n.size].to_vec()
        };
        assert_eq!(later(&s, &old), later(&back, &new));
        let stats = |sv: &Save, d: &[u8]| {
            let n = sv.layout.find(STATS_NODE).unwrap().1;
            d[n.offset - sv.layout.first + 8..n.offset - sv.layout.first + n.size].to_vec()
        };
        let (so, sn) = (stats(&s, &old), stats(&back, &new));
        assert_eq!(so.len(), sn.len());
        let pkg = Pkg::open(&new, back.layout.find(DEVELOPMENT_NODE).unwrap().1, back.layout.first).unwrap();
        let later_chunk = pkg.chunks.iter().find(|(t, _)| pkg.names[*t] == "SomeLaterSystem").unwrap().1;
        let f = pkg.fields(later_chunk).unwrap();
        assert_eq!(i32_at(&new, f[0].at).unwrap(), 99);
        let other = pkg.chunks.iter().filter(|(t, _)| pkg.names[*t] == "PlayerDevelopmentData").nth(1).unwrap().1;
        let f = pkg.fields(other).unwrap();
        assert_eq!(i32_at(&new, get(&f, "highestCompletedMinigameLevel").unwrap().at).unwrap(), 2);
    }

    #[test]
    fn refuses_what_it_cannot_do_safely() {
        let s = Save::parse(sample(Some(5), None, true)).unwrap();
        assert!(read(&s).unwrap_err().contains("shared"));
        let s = Save::parse(sample(Some(5), None, false)).unwrap();
        let mut want = values(&read(&s).unwrap());
        want[key("Level")] = 61;
        assert!(edited(&s, &want).unwrap_err().contains("between 1 and 60"));
        want[key("Level")] = 20;
        want[key("Strength")] = 2;
        assert!(edited(&s, &want).is_err());
        assert!(edited(&s, &want[..3]).is_err());
    }

    #[test]
    fn unchanged_values_give_the_same_data() {
        let s = Save::parse(sample(Some(5), None, false)).unwrap();
        let want = values(&read(&s).unwrap());
        let out = edited(&s, &want).unwrap();
        assert_eq!(Save::parse(out).unwrap().data().unwrap(), s.data().unwrap());
    }

    #[test]
    fn a_copy_of_a_game_save_edits() {
        let Ok(path) = std::env::var("CP2077_TEST_SAVE") else { return };
        let s = Save::open(std::path::Path::new(&path)).unwrap();
        let st = read(&s).unwrap();
        println!("{:?}", values(&st));
        for (d, v) in DEFS.iter().zip(&st.values) {
            println!("{} = {} forced {:?} missing {:?}", d.label, v.value, v.forced, v.missing);
        }
        let Ok(spec) = std::env::var("CP2077_TEST_EDIT") else { return };
        let mut want = values(&st);
        for part in spec.split(',') {
            let (k, v) = part.split_once('=').unwrap();
            want[key(k)] = v.parse().unwrap();
        }
        let out = edited(&s, &want).unwrap();
        assert_eq!(values(&read(&Save::parse(out.clone()).unwrap()).unwrap()), want);
        if let Ok(o) = std::env::var("CP2077_TEST_OUT") {
            std::fs::write(o, out).unwrap();
        }
    }
}
