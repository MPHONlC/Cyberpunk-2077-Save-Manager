use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::lz4;

pub const FLAG_NODE: &str = "ModdingSystem";
const CHUNK_MAGIC: &[u8; 4] = b"4ZLX";
const MAX_CHUNKS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chunk {
    pub offset: usize,
    pub csize: usize,
    pub dsize: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub next: i32,
    pub child: i32,
    pub offset: usize,
    pub size: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flag {
    Clean,
    Set(u8),
    Missing,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub save_version: u32,
    pub game_version: u32,
    pub table_at: usize,
    pub first: usize,
    pub chunks: Vec<Chunk>,
    pub nodes_at: usize,
    pub nodes: Vec<Node>,
    pub fields_at: Vec<usize>,
}

fn u32_at(b: &[u8], i: usize) -> Result<u32, String> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| "the file ends early".to_string())
}

fn i32_at(b: &[u8], i: usize) -> Result<i32, String> {
    u32_at(b, i).map(|v| v as i32)
}

fn vlq(b: &[u8], i: &mut usize) -> Result<(bool, usize), String> {
    let first = *b.get(*i).ok_or("the node table ends early")?;
    *i += 1;
    let neg = first & 0x80 != 0;
    let mut v = (first & 0x3F) as usize;
    if first & 0x40 != 0 {
        let mut shift = 6;
        loop {
            let c = *b.get(*i).ok_or("the node table ends early")?;
            *i += 1;
            v |= ((c & 0x7F) as usize) << shift;
            shift += 7;
            if c & 0x80 == 0 {
                break;
            }
            if shift > 40 {
                return Err("a length in the node table is too long".into());
            }
        }
    }
    Ok((neg, v))
}

fn vlq_str(b: &[u8], i: &mut usize) -> Result<String, String> {
    let (ascii, n) = vlq(b, i)?;
    if ascii {
        let s = b.get(*i..*i + n).ok_or("a node name runs past the table")?;
        *i += n;
        Ok(s.iter().map(|&c| c as char).collect())
    } else {
        let s = b.get(*i..*i + n * 2).ok_or("a node name runs past the table")?;
        *i += n * 2;
        let units: Vec<u16> = s.chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

fn parse_head(head: &[u8], file_len: usize) -> Result<(u32, u32, usize, Vec<Chunk>), String> {
    if head.len() < 16 || &head[..4] != b"VASC" {
        return Err("not a Cyberpunk 2077 save (no VASC header)".into());
    }
    let save_version = u32_at(head, 4)?;
    let game_version = u32_at(head, 8)?;
    let table_at = head[..head.len().min(512)].windows(4).position(|w| w == b"FZLC").ok_or("no chunk table (FZLC) in the header")?;
    let count = u32_at(head, table_at + 4)? as usize;
    if count == 0 || count > MAX_CHUNKS {
        return Err(format!("the chunk table says {count} chunks"));
    }
    let mut chunks = Vec::with_capacity(count);
    for k in 0..count {
        let at = table_at + 8 + 12 * k;
        let c = Chunk { offset: u32_at(head, at)? as usize, csize: u32_at(head, at + 4)? as usize, dsize: u32_at(head, at + 8)? as usize };
        if c.csize < 8 || c.offset + c.csize > file_len {
            return Err(format!("chunk {k} lies outside the file"));
        }
        chunks.push(c);
    }
    if table_at + 8 + 12 * count > chunks[0].offset {
        return Err("the chunk table overlaps the first chunk".into());
    }
    Ok((save_version, game_version, table_at, chunks))
}

fn parse_nodes(tail: &[u8]) -> Result<(Vec<Node>, Vec<usize>), String> {
    if tail.len() < 4 || &tail[..4] != b"EDON" {
        return Err("no node table (EDON)".into());
    }
    let mut i = 4;
    let (_, count) = vlq(tail, &mut i)?;
    if count > 1_000_000 {
        return Err(format!("the node table says {count} nodes"));
    }
    let mut nodes = Vec::with_capacity(count);
    let mut fields_at = Vec::with_capacity(count);
    for _ in 0..count {
        let name = vlq_str(tail, &mut i)?;
        fields_at.push(i);
        let next = i32_at(tail, i)?;
        let child = i32_at(tail, i + 4)?;
        let offset = u32_at(tail, i + 8)? as usize;
        let size = u32_at(tail, i + 12)? as usize;
        i += 16;
        nodes.push(Node { name, next, child, offset, size });
    }
    Ok((nodes, fields_at))
}

pub fn put_vlq(out: &mut Vec<u8>, flag: bool, n: usize) {
    let mut first = (n & 0x3F) as u8 | if flag { 0x80 } else { 0 };
    let mut rest = n >> 6;
    if rest > 0 {
        first |= 0x40;
    }
    out.push(first);
    while rest > 0 {
        let mut b = (rest & 0x7F) as u8;
        rest >>= 7;
        if rest > 0 {
            b |= 0x80;
        }
        out.push(b);
    }
}

pub fn node_table(nodes: &[Node]) -> Vec<u8> {
    let mut out = b"EDON".to_vec();
    put_vlq(&mut out, false, nodes.len());
    for n in nodes {
        if n.name.is_ascii() {
            put_vlq(&mut out, true, n.name.len());
            out.extend_from_slice(n.name.as_bytes());
        } else {
            let units: Vec<u16> = n.name.encode_utf16().collect();
            put_vlq(&mut out, false, units.len());
            for u in units {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        out.extend_from_slice(&n.next.to_le_bytes());
        out.extend_from_slice(&n.child.to_le_bytes());
        out.extend_from_slice(&(n.offset as u32).to_le_bytes());
        out.extend_from_slice(&(n.size as u32).to_le_bytes());
    }
    out
}

fn footer(b: &[u8]) -> Result<usize, String> {
    if b.len() < 8 || &b[b.len() - 4..] != b"ENOD" {
        return Err("no ENOD footer at the end of the file".into());
    }
    Ok(u32_at(b, b.len() - 8)? as usize)
}

impl Layout {
    fn build(head: &[u8], tail: &[u8], nodes_at: usize, file_len: usize) -> Result<Layout, String> {
        let (save_version, game_version, table_at, chunks) = parse_head(head, file_len)?;
        let (nodes, fields_at) = parse_nodes(tail)?;
        let first = chunks[0].offset;
        Ok(Layout { save_version, game_version, table_at, first, chunks, nodes_at, nodes, fields_at })
    }

    pub fn data_len(&self) -> usize {
        self.chunks.iter().map(|c| c.dsize).sum()
    }

    pub fn contiguous(&self) -> bool {
        self.chunks.windows(2).all(|w| w[0].offset + w[0].csize == w[1].offset) && self.chunks.last().map(|c| c.offset + c.csize) == Some(self.nodes_at)
    }

    pub fn find(&self, name: &str) -> Option<(usize, &Node)> {
        self.nodes.iter().enumerate().find(|(_, n)| n.name == name)
    }

    fn locate(&self, at: usize) -> Result<(usize, usize), String> {
        let mut p = at.checked_sub(self.first).ok_or("an offset points into the header")?;
        for (k, c) in self.chunks.iter().enumerate() {
            if p < c.dsize {
                return Ok((k, p));
            }
            p -= c.dsize;
        }
        Err("an offset points past the save data".into())
    }
}

fn chunk_data(raw: &[u8], c: &Chunk) -> Result<Vec<u8>, String> {
    let body = raw.get(..c.csize).ok_or("a chunk is cut short")?;
    if &body[..4] != CHUNK_MAGIC {
        return Err("a chunk does not start with 4ZLX".into());
    }
    if u32_at(body, 4)? as usize != c.dsize {
        return Err("a chunk's size does not match the table".into());
    }
    lz4::decode(&body[8..], c.dsize)
}

fn read_at(f: &mut File, at: u64, len: usize) -> Result<Vec<u8>, String> {
    f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

pub fn peek(path: &Path) -> Result<(Layout, Flag), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len() as usize;
    if len < 64 {
        return Err("the file is too small to be a save".into());
    }
    let head = read_at(&mut f, 0, len.min(64 * 1024))?;
    let foot = read_at(&mut f, (len - 8) as u64, 8)?;
    let nodes_at = footer(&foot)?;
    if nodes_at >= len - 8 {
        return Err("the node table offset points past the file".into());
    }
    let tail = read_at(&mut f, nodes_at as u64, len - 8 - nodes_at)?;
    let layout = Layout::build(&head, &tail, nodes_at, len)?;
    let flag = read_flag(&layout, |c| read_at(&mut f, c.offset as u64, c.csize).and_then(|raw| chunk_data(&raw, c)))?;
    Ok((layout, flag))
}

fn read_flag(l: &Layout, mut chunk: impl FnMut(&Chunk) -> Result<Vec<u8>, String>) -> Result<Flag, String> {
    let Some((index, node)) = l.find(FLAG_NODE) else { return Ok(Flag::Missing) };
    if node.size != 5 {
        return Err(format!("the {FLAG_NODE} node is {} bytes, this app knows the 5-byte layout", node.size));
    }
    let mut bytes = Vec::with_capacity(5);
    for at in node.offset..node.offset + 5 {
        let (k, p) = l.locate(at)?;
        bytes.push(chunk(&l.chunks[k])?[p]);
    }
    if i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize != index {
        return Err(format!("the {FLAG_NODE} node does not start with its own index"));
    }
    Ok(if bytes[4] == 0 { Flag::Clean } else { Flag::Set(bytes[4]) })
}

pub struct Save {
    pub bytes: Vec<u8>,
    pub layout: Layout,
}

impl Save {
    pub fn parse(bytes: Vec<u8>) -> Result<Save, String> {
        let nodes_at = footer(&bytes)?;
        if nodes_at >= bytes.len() - 8 {
            return Err("the node table offset points past the file".into());
        }
        let layout = Layout::build(&bytes[..bytes.len().min(64 * 1024)], &bytes[nodes_at..bytes.len() - 8], nodes_at, bytes.len())?;
        Ok(Save { bytes, layout })
    }

    pub fn open(path: &Path) -> Result<Save, String> {
        Save::parse(std::fs::read(path).map_err(|e| e.to_string())?)
    }

    pub fn chunk(&self, k: usize) -> Result<Vec<u8>, String> {
        let c = &self.layout.chunks[k];
        chunk_data(&self.bytes[c.offset..], c)
    }

    pub fn data(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(self.layout.data_len());
        for k in 0..self.layout.chunks.len() {
            out.extend_from_slice(&self.chunk(k)?);
        }
        Ok(out)
    }

    pub fn flag(&self) -> Result<Flag, String> {
        read_flag(&self.layout, |c| chunk_data(&self.bytes[c.offset..], c))
    }

    pub fn patched(&self, patches: &[(usize, Vec<u8>)]) -> Result<Vec<u8>, String> {
        let l = &self.layout;
        if !l.contiguous() {
            return Err("the chunks are not packed one after another, so this save is left as it is".into());
        }
        let mut changed: Vec<(usize, Vec<u8>)> = Vec::new();
        for (at, bytes) in patches {
            for (j, b) in bytes.iter().enumerate() {
                let (k, p) = l.locate(at + j)?;
                let slot = match changed.iter().position(|(ck, _)| *ck == k) {
                    Some(s) => s,
                    None => {
                        changed.push((k, self.chunk(k)?));
                        changed.len() - 1
                    }
                };
                changed[slot].1[p] = *b;
            }
        }
        let mut out = Vec::with_capacity(self.bytes.len() + 4096);
        out.extend_from_slice(&self.bytes[..l.first]);
        let mut table = Vec::with_capacity(l.chunks.len());
        for (k, c) in l.chunks.iter().enumerate() {
            let at = out.len();
            match changed.iter().find(|(ck, _)| *ck == k) {
                Some((_, data)) => {
                    let enc = lz4::encode(data);
                    out.extend_from_slice(CHUNK_MAGIC);
                    out.extend_from_slice(&(c.dsize as u32).to_le_bytes());
                    out.extend_from_slice(&enc);
                }
                None => out.extend_from_slice(&self.bytes[c.offset..c.offset + c.csize]),
            }
            table.push((at, out.len() - at, c.dsize));
        }
        let nodes_at = out.len();
        out.extend_from_slice(&self.bytes[l.nodes_at..self.bytes.len() - 8]);
        out.extend_from_slice(&u32::try_from(nodes_at).map_err(|_| "the save grew past 4 GB")?.to_le_bytes());
        out.extend_from_slice(b"ENOD");
        for (k, (at, csize, dsize)) in table.iter().enumerate() {
            let p = l.table_at + 8 + 12 * k;
            out[p..p + 4].copy_from_slice(&(*at as u32).to_le_bytes());
            out[p + 4..p + 8].copy_from_slice(&(*csize as u32).to_le_bytes());
            out[p + 8..p + 12].copy_from_slice(&(*dsize as u32).to_le_bytes());
        }
        let check = Save::parse(out.clone())?;
        if check.layout.nodes != l.nodes || check.layout.save_version != l.save_version || check.layout.game_version != l.game_version {
            return Err("the rewritten save does not read back the same".into());
        }
        let mut want = self.data()?;
        for (at, bytes) in patches {
            let p = at - l.first;
            want[p..p + bytes.len()].copy_from_slice(bytes);
        }
        if check.data()? != want {
            return Err("the rewritten save does not read back the same".into());
        }
        Ok(out)
    }

    pub fn rewritten(&self, data: &[u8], nodes: &[Node]) -> Result<Vec<u8>, String> {
        let l = &self.layout;
        if nodes.len() != l.nodes.len() || nodes.iter().zip(&l.nodes).any(|(a, b)| a.name != b.name || a.next != b.next || a.child != b.child) {
            return Err("the node list changed shape".into());
        }
        let mut tail = self.bytes[l.nodes_at..self.bytes.len() - 8].to_vec();
        for (n, at) in nodes.iter().zip(&l.fields_at) {
            tail[at + 8..at + 12].copy_from_slice(&u32::try_from(n.offset).map_err(|_| "the save grew past 4 GB")?.to_le_bytes());
            tail[at + 12..at + 16].copy_from_slice(&(n.size as u32).to_le_bytes());
        }
        self.pack(data, nodes, tail)
    }

    pub fn rebuilt(&self, data: &[u8], nodes: &[Node]) -> Result<Vec<u8>, String> {
        if nodes.iter().any(|n| n.offset > u32::MAX as usize || n.size > u32::MAX as usize) {
            return Err("the save grew past 4 GB".into());
        }
        self.pack(data, nodes, node_table(nodes))
    }

    fn pack(&self, data: &[u8], nodes: &[Node], tail: Vec<u8>) -> Result<Vec<u8>, String> {
        let l = &self.layout;
        if !l.contiguous() {
            return Err("the chunks are not packed one after another, so this save is left as it is".into());
        }
        if nodes.iter().any(|n| n.offset < l.first || n.offset + n.size > l.first + data.len()) {
            return Err("a node lies outside the save data".into());
        }
        let piece = l.chunks.iter().map(|c| c.dsize).max().unwrap_or(0);
        if piece == 0 {
            return Err("the save has an empty chunk".into());
        }
        let old = self.data()?;
        let mut out = Vec::with_capacity(self.bytes.len() + 64 * 1024);
        out.extend_from_slice(&self.bytes[..l.first]);
        let mut table = Vec::new();
        let mut pos = 0;
        for c in &l.chunks {
            let end = pos + c.dsize;
            if end >= data.len() || end > old.len() || data[pos..end] != old[pos..end] {
                break;
            }
            table.push((out.len(), c.csize, c.dsize));
            out.extend_from_slice(&self.bytes[c.offset..c.offset + c.csize]);
            pos = end;
        }
        for part in data[pos..].chunks(piece) {
            let at = out.len();
            out.extend_from_slice(CHUNK_MAGIC);
            out.extend_from_slice(&(part.len() as u32).to_le_bytes());
            out.extend_from_slice(&lz4::encode(part));
            table.push((at, out.len() - at, part.len()));
        }
        if l.table_at + 8 + 12 * table.len() > l.first {
            return Err("the chunk table in the header has no room for the extra chunks".into());
        }
        let nodes_at = out.len();
        out.extend_from_slice(&tail);
        out.extend_from_slice(&u32::try_from(nodes_at).map_err(|_| "the save grew past 4 GB")?.to_le_bytes());
        out.extend_from_slice(b"ENOD");
        out[l.table_at + 4..l.table_at + 8].copy_from_slice(&(table.len() as u32).to_le_bytes());
        for k in table.len()..l.chunks.len() {
            let p = l.table_at + 8 + 12 * k;
            out[p..p + 12].fill(0);
        }
        for (k, (at, csize, dsize)) in table.iter().enumerate() {
            let p = l.table_at + 8 + 12 * k;
            out[p..p + 4].copy_from_slice(&(*at as u32).to_le_bytes());
            out[p + 4..p + 8].copy_from_slice(&(*csize as u32).to_le_bytes());
            out[p + 8..p + 12].copy_from_slice(&(*dsize as u32).to_le_bytes());
        }
        let check = Save::parse(out.clone())?;
        if check.layout.nodes != nodes || check.layout.save_version != l.save_version || check.layout.game_version != l.game_version || check.data()? != data {
            return Err("the rewritten save does not read back the same".into());
        }
        Ok(out)
    }

    pub fn with_flag(&self, value: u8) -> Result<Vec<u8>, String> {
        let (_, node) = self.layout.find(FLAG_NODE).ok_or("this save has no modding flag")?;
        self.flag()?;
        self.patched(&[(node.offset + 4, vec![value])])
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const FIRST: usize = 25 + 8 + 12 * 512;

    pub fn build_linked(data: &[u8], nodes: &[Node], chunk: usize) -> Vec<u8> {
        let flat: Vec<(&str, usize, usize)> = nodes.iter().map(|n| (n.name.as_str(), n.offset - FIRST, n.size)).collect();
        let mut out = build(data, &flat, chunk);
        let nodes_at = u32_at(&out, out.len() - 8).unwrap() as usize;
        out.truncate(nodes_at);
        out.extend_from_slice(&node_table(nodes));
        out.extend_from_slice(&(nodes_at as u32).to_le_bytes());
        out.extend_from_slice(b"ENOD");
        out
    }

    pub fn build(data: &[u8], nodes: &[(&str, usize, usize)], chunk: usize) -> Vec<u8> {
        let first = FIRST;
        let mut out = b"VASC".to_vec();
        out.extend_from_slice(&277u32.to_le_bytes());
        out.extend_from_slice(&2500u32.to_le_bytes());
        out.resize(25, 0);
        out.extend_from_slice(b"FZLC");
        let parts: Vec<&[u8]> = data.chunks(chunk).collect();
        out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
        out.resize(first, 0);
        let mut table = Vec::new();
        for p in &parts {
            let at = out.len();
            out.extend_from_slice(b"4ZLX");
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
            out.extend_from_slice(&lz4::encode(p));
            table.push((at, out.len() - at, p.len()));
        }
        for (k, (at, cs, ds)) in table.iter().enumerate() {
            let p = 33 + 12 * k;
            out[p..p + 4].copy_from_slice(&(*at as u32).to_le_bytes());
            out[p + 4..p + 8].copy_from_slice(&(*cs as u32).to_le_bytes());
            out[p + 8..p + 12].copy_from_slice(&(*ds as u32).to_le_bytes());
        }
        let nodes_at = out.len();
        out.extend_from_slice(b"EDON");
        put_vlq(&mut out, false, nodes.len());
        for (name, off, size) in nodes {
            put_vlq(&mut out, true, name.len());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(-1i32).to_le_bytes());
            out.extend_from_slice(&(-1i32).to_le_bytes());
            out.extend_from_slice(&((first + off) as u32).to_le_bytes());
            out.extend_from_slice(&(*size as u32).to_le_bytes());
        }
        out.extend_from_slice(&(nodes_at as u32).to_le_bytes());
        out.extend_from_slice(b"ENOD");
        out
    }

    pub fn sample(flag: u8, flag_at: usize) -> Vec<u8> {
        let mut data: Vec<u8> = (0..300_000u32).flat_map(|k| (k % 251).to_le_bytes()).take(300_000).collect();
        data[..4].copy_from_slice(&0i32.to_le_bytes());
        data[flag_at..flag_at + 4].copy_from_slice(&1i32.to_le_bytes());
        data[flag_at + 4] = flag;
        build(&data, &[("GameSessionDesc", 0, 58), (FLAG_NODE, flag_at, 5), ("ScriptableSystemsContainer", 1000, 5000)], 0x40000)
    }

    #[test]
    fn reads_the_layout_and_flag() {
        let s = Save::parse(sample(1, 777)).unwrap();
        assert_eq!(s.layout.save_version, 277);
        assert_eq!(s.layout.game_version, 2500);
        assert_eq!(s.layout.chunks.len(), 2);
        assert!(s.layout.contiguous());
        assert_eq!(s.flag().unwrap(), Flag::Set(1));
        assert_eq!(Save::parse(sample(0, 777)).unwrap().flag().unwrap(), Flag::Clean);
    }

    #[test]
    fn clears_the_flag_and_keeps_everything_else() {
        for at in [777usize, 0x40000 - 2, 0x40000 + 10] {
            let s = Save::parse(sample(1, at)).unwrap();
            let before = s.data().unwrap();
            let out = s.with_flag(0).unwrap();
            let c = Save::parse(out).unwrap();
            assert_eq!(c.flag().unwrap(), Flag::Clean);
            let after = c.data().unwrap();
            let diff: Vec<usize> = (0..before.len()).filter(|&i| before[i] != after[i]).collect();
            assert_eq!(diff, vec![at + 4]);
            assert_eq!(c.layout.nodes, s.layout.nodes);
        }
    }

    #[test]
    fn peek_matches_a_full_read() {
        let dir = std::env::temp_dir().join(format!("cp2077-peek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("sav.dat");
        std::fs::write(&p, sample(1, 0x40000 - 2)).unwrap();
        let (l, f) = peek(&p).unwrap();
        assert_eq!(f, Flag::Set(1));
        assert_eq!(l.nodes.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_flag_node_means_missing() {
        let data = vec![0u8; 5000];
        let s = Save::parse(build(&data, &[("GameSessionDesc", 0, 58)], 0x40000)).unwrap();
        assert_eq!(s.flag().unwrap(), Flag::Missing);
        assert!(s.with_flag(0).is_err());
    }

    #[test]
    fn refuses_files_that_are_not_saves() {
        assert!(Save::parse(b"hello world, this is not a save file at all....".to_vec()).is_err());
        let mut bad = sample(0, 777);
        let n = bad.len();
        bad[n - 1] = b'X';
        assert!(Save::parse(bad).is_err());
    }

    #[test]
    fn long_names_and_counts_read() {
        let mut b = Vec::new();
        put_vlq(&mut b, false, 1918);
        put_vlq(&mut b, true, 70);
        let mut i = 0;
        assert_eq!(vlq(&b, &mut i).unwrap(), (false, 1918));
        assert_eq!(vlq(&b, &mut i).unwrap(), (true, 70));
    }

    #[test]
    fn a_copy_of_a_game_save_round_trips() {
        let Ok(path) = std::env::var("CP2077_TEST_SAVE") else { return };
        let s = Save::open(Path::new(&path)).unwrap();
        assert_eq!(s.flag().unwrap(), Flag::Clean);
        let set_bytes = s.with_flag(1).unwrap();
        if let Ok(out) = std::env::var("CP2077_TEST_OUT") {
            std::fs::write(out, &set_bytes).unwrap();
        }
        let set = Save::parse(set_bytes).unwrap();
        assert_eq!(set.flag().unwrap(), Flag::Set(1));
        let back = Save::parse(set.with_flag(0).unwrap()).unwrap();
        assert_eq!(back.data().unwrap(), s.data().unwrap());
        let (_, f) = peek(Path::new(&path)).unwrap();
        assert_eq!(f, Flag::Clean);
    }
}
