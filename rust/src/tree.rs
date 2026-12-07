use crate::savefile::{Node, Save};

#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Bytes(Vec<u8>),
    Node(TNode),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TNode {
    pub name: String,
    pub segs: Vec<Seg>,
}

pub struct Tree {
    pub first: usize,
    pub top: Vec<Seg>,
}

fn chain(nodes: &[Node], start: i32) -> Result<Vec<usize>, String> {
    let mut out = Vec::new();
    let mut at = start;
    while at >= 0 {
        let k = at as usize;
        if k >= nodes.len() || out.len() > nodes.len() {
            return Err("the node links point outside the node list".into());
        }
        out.push(k);
        at = nodes[k].next;
    }
    Ok(out)
}

struct Build<'a> {
    data: &'a [u8],
    nodes: &'a [Node],
    first: usize,
    seen: usize,
}

impl Build<'_> {
    fn span(&self, k: usize) -> Result<(usize, usize), String> {
        let n = &self.nodes[k];
        let a = n.offset.checked_sub(self.first).ok_or("a node points into the header")?;
        let b = a.checked_add(n.size).filter(|&b| b <= self.data.len()).ok_or("a node runs past the save data")?;
        Ok((a, b))
    }

    fn segs(&mut self, list: &[usize], from: usize, to: usize) -> Result<Vec<Seg>, String> {
        let mut out = Vec::new();
        let mut pos = from;
        for &k in list {
            let (a, b) = self.span(k)?;
            if a < pos || b > to {
                return Err("the nodes overlap or are out of order".into());
            }
            if a > pos {
                out.push(Seg::Bytes(self.data[pos..a].to_vec()));
            }
            out.push(Seg::Node(self.node(k)?));
            pos = b;
        }
        if pos < to {
            out.push(Seg::Bytes(self.data[pos..to].to_vec()));
        }
        Ok(out)
    }

    fn node(&mut self, k: usize) -> Result<TNode, String> {
        if k != self.seen {
            return Err("the node list is in an order this app does not know".into());
        }
        self.seen += 1;
        let (a, b) = self.span(k)?;
        if b - a < 4 || i32::from_le_bytes([self.data[a], self.data[a + 1], self.data[a + 2], self.data[a + 3]]) != k as i32 {
            return Err(format!("the {} node does not start with its own number", self.nodes[k].name));
        }
        let kids = chain(self.nodes, self.nodes[k].child)?;
        let segs = self.segs(&kids, a, b)?;
        if !matches!(segs.first(), Some(Seg::Bytes(x)) if x.len() >= 4) {
            return Err(format!("the {} node starts with a child node", self.nodes[k].name));
        }
        Ok(TNode { name: self.nodes[k].name.clone(), segs })
    }
}

impl Tree {
    pub fn parse(data: &[u8], nodes: &[Node], first: usize) -> Result<Tree, String> {
        if nodes.is_empty() {
            return Err("the save has no nodes".into());
        }
        let mut b = Build { data, nodes, first, seen: 0 };
        let tops = chain(nodes, 0)?;
        let top = b.segs(&tops, 0, data.len())?;
        if b.seen != nodes.len() {
            return Err("some nodes are not reachable from the first one".into());
        }
        Ok(Tree { first, top })
    }

    pub fn of(save: &Save) -> Result<Tree, String> {
        Tree::parse(&save.data()?, &save.layout.nodes, save.layout.first)
    }

    pub fn flatten(&self) -> (Vec<u8>, Vec<Node>) {
        let mut out = Vec::new();
        let mut list = Vec::new();
        emit_list(&self.top, self.first, &mut out, &mut list);
        (out, list)
    }

    pub fn top(&self, name: &str) -> Result<&TNode, String> {
        let mut hits = self.top.iter().filter_map(|s| match s {
            Seg::Node(n) if n.name == name => Some(n),
            _ => None,
        });
        let n = hits.next().ok_or(format!("this save has no {name} node"))?;
        if hits.next().is_some() {
            return Err(format!("this save has more than one {name} node"));
        }
        Ok(n)
    }

    pub fn top_mut(&mut self, name: &str) -> Result<&mut TNode, String> {
        self.top(name)?;
        self.top
            .iter_mut()
            .find_map(|s| match s {
                Seg::Node(n) if n.name == name => Some(n),
                _ => None,
            })
            .ok_or(format!("this save has no {name} node"))
    }
}

impl TNode {
    pub fn leaf(name: &str, bytes: Vec<u8>) -> TNode {
        TNode { name: name.to_string(), segs: vec![Seg::Bytes(bytes)] }
    }

    pub fn own(&self) -> Result<&[u8], String> {
        match self.segs.as_slice() {
            [Seg::Bytes(b)] => Ok(b),
            _ => Err(format!("the {} node has child nodes", self.name)),
        }
    }

    pub fn set_own(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.own()?;
        if bytes.len() < 4 {
            return Err(format!("the {} node would be empty", self.name));
        }
        self.segs = vec![Seg::Bytes(bytes)];
        Ok(())
    }
}

fn emit_list(segs: &[Seg], first: usize, out: &mut Vec<u8>, list: &mut Vec<Node>) -> Option<usize> {
    let mut head = None;
    let mut prev: Option<usize> = None;
    for s in segs {
        match s {
            Seg::Bytes(b) => out.extend_from_slice(b),
            Seg::Node(n) => {
                let k = emit(n, first, out, list);
                match prev {
                    Some(p) => list[p].next = k as i32,
                    None => head = Some(k),
                }
                prev = Some(k);
            }
        }
    }
    head
}

fn emit(n: &TNode, first: usize, out: &mut Vec<u8>, list: &mut Vec<Node>) -> usize {
    let k = list.len();
    let start = out.len();
    list.push(Node { name: n.name.clone(), next: -1, child: -1, offset: first + start, size: 0 });
    if let Some(c) = emit_list(&n.segs, first, out, list) {
        list[k].child = c as i32;
    }
    out[start..start + 4].copy_from_slice(&(k as i32).to_le_bytes());
    list[k].size = out.len() - start;
    k
}

pub fn write(save: &Save, tree: &Tree) -> Result<Vec<u8>, String> {
    let (data, nodes) = tree.flatten();
    let out = if nodes.len() == save.layout.nodes.len() && nodes.iter().zip(&save.layout.nodes).all(|(a, b)| a.name == b.name && a.next == b.next && a.child == b.child) {
        save.rewritten(&data, &nodes)?
    } else {
        save.rebuilt(&data, &nodes)?
    };
    let back = Save::parse(out.clone())?;
    if back.data()? != data || back.layout.nodes != nodes {
        return Err("the changed save does not read back the same".into());
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::savefile::tests::{build_linked, FIRST};

    fn joined(n: &TNode) -> Vec<u8> {
        let mut out = Vec::new();
        let mut list = Vec::new();
        emit(n, 0, &mut out, &mut list);
        out
    }

    pub fn leaf(name: &str, body: &[u8]) -> TNode {
        let mut b = vec![0u8; 4];
        b.extend_from_slice(body);
        TNode::leaf(name, b)
    }

    pub fn save_of(top: Vec<Seg>) -> Vec<u8> {
        let tree = Tree { first: FIRST, top };
        let (data, nodes) = tree.flatten();
        build_linked(&data, &nodes, 0x4000)
    }

    fn sample() -> Vec<u8> {
        let mut parent = leaf("inventory", b"head");
        for k in 0..3u8 {
            parent.segs.push(Seg::Bytes(vec![k; 3]));
            parent.segs.push(Seg::Node(leaf("itemData", &[k; 25])));
        }
        parent.segs.push(Seg::Bytes(b"tail".to_vec()));
        let filler: Vec<u8> = (0..40_000u32).map(|k| (k % 253) as u8).collect();
        save_of(vec![Seg::Node(leaf("GameSessionDesc", &filler)), Seg::Bytes(vec![9; 7]), Seg::Node(parent), Seg::Node(leaf("ModdingSystem", &[0]))])
    }

    #[test]
    fn parses_and_flattens_back_byte_for_byte() {
        let save = Save::parse(sample()).unwrap();
        let tree = Tree::of(&save).unwrap();
        let (data, nodes) = tree.flatten();
        assert_eq!(data, save.data().unwrap());
        assert_eq!(nodes, save.layout.nodes);
        assert_eq!(nodes[1].child, 2);
        assert_eq!(nodes[2].next, 3);
        assert_eq!(nodes[1].next, 5);
        assert_eq!(write(&save, &tree).unwrap(), save.bytes);
    }

    #[test]
    fn adds_and_removes_nodes_and_renumbers() {
        let save = Save::parse(sample()).unwrap();
        let mut tree = Tree::of(&save).unwrap();
        let inv = tree.top_mut("inventory").unwrap();
        inv.segs.insert(3, Seg::Node(leaf("itemData", &[7; 29])));
        inv.segs.insert(3, Seg::Bytes(vec![5; 16]));
        inv.segs.remove(6);
        inv.segs.remove(6);
        let out = write(&save, &tree).unwrap();
        let back = Save::parse(out).unwrap();
        let names: Vec<&str> = back.layout.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["GameSessionDesc", "inventory", "itemData", "itemData", "itemData", "ModdingSystem"]);
        let d = back.data().unwrap();
        for (k, n) in back.layout.nodes.iter().enumerate() {
            let a = n.offset - FIRST;
            assert_eq!(i32::from_le_bytes([d[a], d[a + 1], d[a + 2], d[a + 3]]), k as i32);
        }
        let again = Tree::of(&back).unwrap();
        let inv = again.top("inventory").unwrap();
        let sizes: Vec<usize> = inv.segs.iter().filter_map(|s| if let Seg::Node(n) = s { Some(joined(n).len()) } else { None }).collect();
        assert_eq!(sizes, [29, 33, 29]);
        assert_eq!(back.layout.nodes[4].next, -1);
    }

    #[test]
    fn refuses_unknown_node_orders() {
        let save = Save::parse(sample()).unwrap();
        let mut nodes = save.layout.nodes.clone();
        nodes[1].child = 3;
        assert!(Tree::parse(&save.data().unwrap(), &nodes, FIRST).is_err());
    }
}
