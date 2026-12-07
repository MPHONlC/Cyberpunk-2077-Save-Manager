const MIN_MATCH: usize = 4;
const LAST_LITERALS: usize = 5;
const MF_LIMIT: usize = 12;
const MAX_OFFSET: usize = 65535;
const HASH_BITS: u32 = 16;

fn more(src: &[u8], i: &mut usize, mut n: usize) -> Result<usize, String> {
    loop {
        let b = *src.get(*i).ok_or("the block ends inside a length")?;
        *i += 1;
        n += b as usize;
        if b != 255 {
            return Ok(n);
        }
    }
}

pub fn decode(src: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut i = 0;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            lit = more(src, &mut i, lit)?;
        }
        let end = i.checked_add(lit).filter(|&e| e <= src.len()).ok_or("literals run past the block")?;
        if out.len() + lit > size {
            return Err("the block holds more bytes than its size says".into());
        }
        out.extend_from_slice(&src[i..end]);
        i = end;
        if i == src.len() {
            break;
        }
        if i + 2 > src.len() {
            return Err("the block ends inside a match offset".into());
        }
        let off = u16::from_le_bytes([src[i], src[i + 1]]) as usize;
        i += 2;
        if off == 0 || off > out.len() {
            return Err("a match points before the start of the block".into());
        }
        let mut len = (token & 15) as usize;
        if len == 15 {
            len = more(src, &mut i, len)?;
        }
        len += MIN_MATCH;
        if out.len() + len > size {
            return Err("the block holds more bytes than its size says".into());
        }
        let start = out.len() - off;
        if off >= len {
            out.extend_from_within(start..start + len);
        } else {
            for k in 0..len {
                let b = out[start + k];
                out.push(b);
            }
        }
    }
    if out.len() != size {
        return Err(format!("the block holds {} bytes, its size says {size}", out.len()));
    }
    Ok(out)
}

fn length(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn sequence(out: &mut Vec<u8>, lit: &[u8], m: Option<(usize, usize)>) {
    let l = lit.len();
    let ml = m.map(|(_, len)| len - MIN_MATCH).unwrap_or(0);
    out.push(((l.min(15) as u8) << 4) | if m.is_some() { ml.min(15) as u8 } else { 0 });
    if l >= 15 {
        length(out, l - 15);
    }
    out.extend_from_slice(lit);
    if let Some((off, _)) = m {
        out.extend_from_slice(&(off as u16).to_le_bytes());
        if ml >= 15 {
            length(out, ml - 15);
        }
    }
}

fn word(src: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]])
}

pub fn encode(src: &[u8]) -> Vec<u8> {
    let n = src.len();
    let mut out = Vec::with_capacity(n / 2 + 16);
    let mut table = vec![0u32; 1 << HASH_BITS];
    let mut anchor = 0;
    let mut i = 0;
    if n > MF_LIMIT {
        let limit = n - MF_LIMIT;
        while i < limit {
            let seq = word(src, i);
            let h = (seq.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
            let cand = table[h] as usize;
            table[h] = (i + 1) as u32;
            if cand != 0 {
                let c = cand - 1;
                if i - c <= MAX_OFFSET && word(src, c) == seq {
                    let max = n - LAST_LITERALS - i;
                    let mut len = MIN_MATCH;
                    while len < max && src[c + len] == src[i + len] {
                        len += 1;
                    }
                    sequence(&mut out, &src[anchor..i], Some((i - c, len)));
                    i += len;
                    anchor = i;
                    continue;
                }
            }
            i += 1;
        }
    }
    sequence(&mut out, &src[anchor..], None);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(seed: u64, n: usize, alphabet: u8) -> Vec<u8> {
        let mut x = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % alphabet as u64) as u8
            })
            .collect()
    }

    #[test]
    fn round_trips_many_shapes() {
        let mut cases: Vec<Vec<u8>> = vec![Vec::new(), vec![7], b"abcabcabcabcabcabcabcabc".to_vec(), vec![0; 300_000]];
        for (seed, alpha) in [(1, 2), (2, 4), (3, 16), (4, 255)] {
            for n in [5, 12, 13, 17, 64, 1000, 70_000, 262_144] {
                cases.push(noise(seed * 31 + n as u64, n, alpha));
            }
        }
        let mut text = Vec::new();
        for k in 0..20_000 {
            text.extend_from_slice(format!("node {k} = {}; ", k % 97).as_bytes());
        }
        cases.push(text);
        for c in cases {
            let e = encode(&c);
            assert_eq!(decode(&e, c.len()).unwrap(), c, "len {}", c.len());
        }
    }

    #[test]
    fn compresses_repeats() {
        let c = vec![42u8; 262_144];
        assert!(encode(&c).len() < 2_000);
    }

    #[test]
    fn reads_overlapping_matches_and_long_lengths() {
        let block = [0x1F, b'a', 0x01, 0x00, 0xFF, 0x05, 0x10, b'z'];
        let out = decode(&block, 1 + 4 + 15 + 255 + 5 + 1).unwrap();
        assert!(out[..out.len() - 1].iter().all(|&b| b == b'a'));
        assert_eq!(*out.last().unwrap(), b'z');
    }

    #[test]
    fn refuses_broken_blocks() {
        assert!(decode(&[0x10, b'a', 0x05, 0x00], 10).is_err());
        assert!(decode(&[0x50, b'a'], 5).is_err());
        assert!(decode(&[0x10, b'a'], 2).is_err());
        assert!(decode(&[0xF0], 20).is_err());
    }

    #[test]
    fn follows_the_end_of_block_rules() {
        for n in [13usize, 20, 100, 5000] {
            let c = vec![9u8; n];
            let e = encode(&c);
            let mut i = 0;
            let mut pos = 0;
            let mut last_match_start = 0;
            while i < e.len() {
                let t = e[i];
                i += 1;
                let mut l = (t >> 4) as usize;
                if l == 15 {
                    l = more(&e, &mut i, l).unwrap();
                }
                i += l;
                pos += l;
                if i == e.len() {
                    break;
                }
                i += 2;
                let mut m = (t & 15) as usize;
                if m == 15 {
                    m = more(&e, &mut i, m).unwrap();
                }
                last_match_start = pos;
                pos += m + 4;
                assert!(pos <= n - LAST_LITERALS);
            }
            assert!(last_match_start + MF_LIMIT <= n);
        }
    }
}
