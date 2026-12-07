use crate::tree::{Seg, TNode};
use crate::tweaks::tdbid;

pub const NODE: &str = "inventory";
pub const ITEM_NODE: &str = "itemData";
pub const PLAYER: u64 = 1;
pub const STASH: u64 = 1_000_000;
pub const MONEY: &str = "Items.money";
pub const MONEY_MAX: u32 = 99_999_999;
pub const STACK_MAX: u32 = 99_999;
const SIMPLE_LEN: usize = 29;
const SIMPLE_SEED: u32 = 2;
const MAX_SUBS: usize = 256;
const MAX_ITEMS: usize = 200_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: [u8; 16],
    pub data: Vec<u8>,
}

fn u32_of(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

impl Item {
    pub fn tdb(&self) -> u64 {
        u64::from_le_bytes([self.id[0], self.id[1], self.id[2], self.id[3], self.id[4], self.id[5], self.id[6], self.id[7]])
    }

    pub fn seed(&self) -> u32 {
        u32_of(&self.id, 8)
    }

    pub fn structure(&self) -> u8 {
        self.id[12]
    }

    pub fn counter(&self) -> u16 {
        u16::from_le_bytes([self.id[13], self.id[14]])
    }

    pub fn key(&self) -> (u64, u32, u16) {
        (self.tdb(), self.seed(), self.counter())
    }

    pub fn simple(&self) -> bool {
        self.data.len() == SIMPLE_LEN && self.seed() == SIMPLE_SEED && self.structure() == 0
    }

    pub fn quantity(&self) -> Option<u32> {
        self.simple().then(|| u32_of(&self.data, 25))
    }

    pub fn set_quantity(&mut self, q: u32) -> Result<(), String> {
        if !self.simple() {
            return Err("only items stored as a plain count have a quantity".into());
        }
        self.data[25..29].copy_from_slice(&q.to_le_bytes());
        Ok(())
    }

    pub fn created(&self) -> u32 {
        u32_of(&self.data, 21)
    }

    pub fn new_simple(tdb: u64, quantity: u32, created: u32) -> Item {
        let mut id = [0u8; 16];
        id[..8].copy_from_slice(&tdb.to_le_bytes());
        id[8..12].copy_from_slice(&SIMPLE_SEED.to_le_bytes());
        let mut data = vec![0u8; 4];
        data.extend_from_slice(&id);
        data.push(0);
        data.extend_from_slice(&created.to_le_bytes());
        data.extend_from_slice(&quantity.to_le_bytes());
        Item { id, data }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    pub id: u64,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inventory {
    head: [u8; 4],
    pub subs: Vec<Sub>,
}

struct Cur<'a> {
    segs: &'a [Seg],
    i: usize,
    j: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        match self.segs.get(self.i) {
            Some(Seg::Bytes(b)) if self.j + n <= b.len() => {
                let s = &b[self.j..self.j + n];
                self.j += n;
                if self.j == b.len() {
                    self.i += 1;
                    self.j = 0;
                }
                Ok(s)
            }
            _ => Err("an inventory entry is cut short".into()),
        }
    }

    fn node(&mut self) -> Result<&'a TNode, String> {
        match self.segs.get(self.i) {
            Some(Seg::Node(n)) if self.j == 0 => {
                self.i += 1;
                Ok(n)
            }
            _ => Err("an inventory entry has no item record".into()),
        }
    }
}

impl Inventory {
    pub fn parse(node: &TNode) -> Result<Inventory, String> {
        if node.name != NODE {
            return Err("not the inventory node".into());
        }
        let mut c = Cur { segs: &node.segs, i: 0, j: 0 };
        let mut head = [0u8; 4];
        head.copy_from_slice(c.take(4)?);
        let count = u32_of(c.take(4)?, 0) as usize;
        if count > MAX_SUBS {
            return Err(format!("the inventory lists {count} inventories"));
        }
        let mut subs = Vec::with_capacity(count);
        let mut total = 0;
        for _ in 0..count {
            let h = c.take(12)?;
            let id = u64::from_le_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]]);
            let n = u32_of(h, 8) as usize;
            total += n;
            if total > MAX_ITEMS {
                return Err("the inventory lists too many items".into());
            }
            let mut items = Vec::with_capacity(n);
            for _ in 0..n {
                let mut id = [0u8; 16];
                id.copy_from_slice(c.take(16)?);
                let rec = c.node()?;
                if rec.name != ITEM_NODE {
                    return Err(format!("an inventory entry holds a {} node", rec.name));
                }
                let mut data = rec.own()?.to_vec();
                if data.len() >= 4 {
                    data[..4].fill(0);
                }
                if data.len() < 25 || data[4..20] != id {
                    return Err("an item record does not match its inventory entry".into());
                }
                items.push(Item { id, data });
            }
            subs.push(Sub { id, items });
        }
        if c.i != node.segs.len() {
            return Err("the inventory has data after its last item".into());
        }
        Ok(Inventory { head, subs })
    }

    pub fn to_node(&self) -> TNode {
        let mut segs = Vec::new();
        let mut buf = self.head.to_vec();
        buf.extend_from_slice(&(self.subs.len() as u32).to_le_bytes());
        for s in &self.subs {
            buf.extend_from_slice(&s.id.to_le_bytes());
            buf.extend_from_slice(&(s.items.len() as u32).to_le_bytes());
            for it in &s.items {
                buf.extend_from_slice(&it.id);
                segs.push(Seg::Bytes(std::mem::take(&mut buf)));
                segs.push(Seg::Node(TNode::leaf(ITEM_NODE, it.data.clone())));
            }
        }
        if !buf.is_empty() {
            segs.push(Seg::Bytes(buf));
        }
        TNode { name: NODE.to_string(), segs }
    }

    pub fn sub(&self, id: u64) -> Option<&Sub> {
        self.subs.iter().find(|s| s.id == id)
    }

    fn sub_mut(&mut self, id: u64) -> Result<&mut Sub, String> {
        self.subs.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("this save has no inventory {id}"))
    }

    pub fn latest(&self) -> u32 {
        self.subs.iter().flat_map(|s| &s.items).map(Item::created).max().unwrap_or(0)
    }

    pub fn money(&self) -> u32 {
        let money = tdbid(MONEY);
        self.sub(PLAYER).and_then(|s| s.items.iter().find(|i| i.tdb() == money && i.simple())).and_then(Item::quantity).unwrap_or(0)
    }

    pub fn set_money(&mut self, amount: u32) -> Result<(), String> {
        if amount > MONEY_MAX {
            return Err(format!("eddies go up to {MONEY_MAX}"));
        }
        let money = tdbid(MONEY);
        let created = self.latest();
        let sub = self.sub_mut(PLAYER)?;
        match sub.items.iter().position(|i| i.tdb() == money && i.simple()) {
            Some(k) if amount == 0 => {
                sub.items.remove(k);
            }
            Some(k) => sub.items[k].set_quantity(amount)?,
            None if amount == 0 => {}
            None => sub.items.push(Item::new_simple(money, amount, created)),
        }
        Ok(())
    }

    pub fn add_simple(&mut self, to: u64, tdb: u64, quantity: u32) -> Result<(), String> {
        if quantity == 0 || quantity > STACK_MAX {
            return Err(format!("a quantity goes from 1 to {STACK_MAX}"));
        }
        let created = self.latest();
        let sub = self.sub_mut(to)?;
        match sub.items.iter_mut().find(|i| i.tdb() == tdb && i.simple()) {
            Some(it) => {
                let q = it.quantity().unwrap_or(0).saturating_add(quantity).min(STACK_MAX.max(it.quantity().unwrap_or(0)));
                it.set_quantity(q)
            }
            None => {
                sub.items.push(Item::new_simple(tdb, quantity, created));
                Ok(())
            }
        }
    }

    pub fn remove(&mut self, from: u64, k: usize) -> Result<Item, String> {
        let sub = self.sub_mut(from)?;
        if k >= sub.items.len() {
            return Err("that item is no longer in the list".into());
        }
        Ok(sub.items.remove(k))
    }

    pub fn move_item(&mut self, from: u64, k: usize, to: u64) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        self.sub_mut(to)?;
        let it = self.remove(from, k)?;
        let sub = self.sub_mut(to)?;
        if it.simple() {
            if let Some(same) = sub.items.iter_mut().find(|i| i.tdb() == it.tdb() && i.simple()) {
                let q = same.quantity().unwrap_or(0).saturating_add(it.quantity().unwrap_or(0));
                return same.set_quantity(q);
            }
        } else if sub.items.iter().any(|i| i.key() == it.key()) {
            return Err("the other inventory already holds that item".into());
        }
        sub.items.push(it);
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tree::tests::leaf;

    pub fn parts_item(tdb: u64, seed: u32) -> Item {
        let mut id = [0u8; 16];
        id[..8].copy_from_slice(&tdb.to_le_bytes());
        id[8..12].copy_from_slice(&seed.to_le_bytes());
        let mut data = vec![0u8; 4];
        data.extend_from_slice(&id);
        data.push(0);
        data.extend_from_slice(&500u32.to_le_bytes());
        data.extend_from_slice(&[0u8; 66]);
        Item { id, data }
    }

    pub fn sample() -> Inventory {
        Inventory {
            head: [0; 4],
            subs: vec![
                Sub { id: PLAYER, items: vec![Item::new_simple(tdbid("Items.FirstAidWhiffV0"), 3, 100), Item::new_simple(tdbid(MONEY), 1500, 200), parts_item(tdbid("Items.KiroshiOpticsRare"), 0x1234_5678)] },
                Sub { id: STASH, items: vec![Item::new_simple(tdbid("Items.FirstAidWhiffV0"), 2, 50)] },
                Sub { id: 0x896482, items: vec![] },
            ],
        }
    }

    #[test]
    fn round_trips_through_the_node() {
        let inv = sample();
        let node = inv.to_node();
        assert_eq!(Inventory::parse(&node).unwrap(), inv);
        let mut bad = node.clone();
        bad.segs.push(Seg::Node(leaf("itemData", &[1; 25])));
        assert!(Inventory::parse(&bad).is_err());
    }

    #[test]
    fn edits_money_stacks_and_moves() {
        let mut inv = sample();
        assert_eq!(inv.money(), 1500);
        inv.set_money(250_000).unwrap();
        assert_eq!(inv.money(), 250_000);
        assert!(inv.set_money(MONEY_MAX + 1).is_err());
        inv.set_money(0).unwrap();
        assert_eq!(inv.money(), 0);
        assert_eq!(inv.sub(PLAYER).unwrap().items.len(), 2);
        inv.set_money(42).unwrap();
        assert_eq!(inv.money(), 42);
        assert_eq!(inv.sub(PLAYER).unwrap().items.last().unwrap().created(), 500);
        inv.add_simple(PLAYER, tdbid("Items.FirstAidWhiffV0"), 4).unwrap();
        assert_eq!(inv.sub(PLAYER).unwrap().items[0].quantity(), Some(7));
        inv.add_simple(STASH, tdbid("Items.money"), 9).unwrap();
        assert_eq!(inv.sub(STASH).unwrap().items.len(), 2);
        inv.move_item(PLAYER, 0, STASH).unwrap();
        assert_eq!(inv.sub(STASH).unwrap().items[0].quantity(), Some(9));
        inv.move_item(PLAYER, 0, STASH).unwrap();
        assert!(inv.sub(STASH).unwrap().items.iter().any(|i| !i.simple()));
        assert!(inv.add_simple(PLAYER, 1, 0).is_err());
        assert!(inv.sub(PLAYER).unwrap().items.iter().all(|i| i.data[4..20] == i.id));
    }
}
