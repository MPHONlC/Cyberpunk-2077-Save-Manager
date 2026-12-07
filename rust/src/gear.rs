use std::collections::HashSet;

use crate::cyberware::{self, Key, Loadout};
use crate::garage::{self, Garage};
use crate::inventory::{self, Inventory, Item, PLAYER};
use crate::savefile::Save;
use crate::stats;
use crate::tree::{self, Tree};
use crate::tweaks::tdbid;

const ROOT_ITEM: &str = "Items.GenericItemRoot";
const ROOT_SLOT: &str = "AttachmentSlots.GenericItemRoot";
const NONE_NAME: [u8; 5] = [0x84, b'N', b'o', b'n', b'e'];
const END_MARK: [u8; 4] = [0xFF, 0xFF, 0x7F, 0x7F];

#[derive(Clone, Debug, PartialEq)]
pub struct Gear {
    pub inv: Inventory,
    pub garage: Result<Garage, String>,
    pub loadout: Result<Loadout, String>,
}

pub fn read(save: &Save) -> Result<Gear, String> {
    let tree = Tree::of(save)?;
    let inv = Inventory::parse(tree.top(inventory::NODE)?)?;
    let garage = tree.top(garage::NODE).and_then(|n| n.own()).and_then(Garage::read);
    let loadout = tree.top(stats::DEVELOPMENT_NODE).and_then(|n| n.own()).and_then(cyberware::read);
    Ok(Gear { inv, garage, loadout })
}

pub fn in_use(g: &Gear) -> HashSet<Key> {
    match &g.loadout {
        Ok(l) => {
            let mut out = l.keys();
            out.extend(l.elsewhere.iter().copied());
            out
        }
        Err(_) => HashSet::new(),
    }
}

pub fn can_remove(g: &Gear, it: &Item) -> Result<(), String> {
    if g.loadout.is_err() && !it.simple() {
        return Err("V's equipment could not be read, so items with parts stay put".into());
    }
    if in_use(g).contains(&it.key()) {
        return Err("V has it equipped or the game points at it, so it stays put".into());
    }
    Ok(())
}

pub fn new_seed(taken: &HashSet<u32>, salt: u64) -> u32 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mut x = nanos ^ salt.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
    loop {
        x ^= x >> 33;
        x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        x ^= x >> 33;
        let s = x as u32;
        if s > 2 && !taken.contains(&s) {
            return s;
        }
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    }
}

pub fn cyberware_item(tdb: u64, seed: u32, created: u32) -> Item {
    let mut id = [0u8; 16];
    id[..8].copy_from_slice(&tdb.to_le_bytes());
    id[8..12].copy_from_slice(&seed.to_le_bytes());
    let mut data = vec![0u8; 4];
    data.extend_from_slice(&id);
    data.push(0);
    data.extend_from_slice(&created.to_le_bytes());
    data.extend_from_slice(&[0u8; 12]);
    data.extend_from_slice(&END_MARK);
    data.extend_from_slice(&tdbid(ROOT_ITEM).to_le_bytes());
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&[0u8; 4]);
    data.extend_from_slice(&NONE_NAME);
    data.extend_from_slice(&tdbid(ROOT_SLOT).to_le_bytes());
    data.extend_from_slice(&[0u8; 17]);
    data.extend_from_slice(&END_MARK);
    Item { id, data }
}

pub fn add_cyberware(g: &mut Gear, tdb: u64) -> Result<Key, String> {
    let created = g.inv.latest();
    let taken: HashSet<u32> = g.inv.subs.iter().flat_map(|s| &s.items).filter(|i| i.tdb() == tdb).map(Item::seed).collect();
    let seed = new_seed(&taken, tdb);
    let it = cyberware_item(tdb, seed, created);
    let key = it.key();
    g.inv.subs.iter_mut().find(|s| s.id == PLAYER).ok_or("this save has no inventory for V")?.items.push(it);
    Ok(key)
}

pub fn check(g: &Gear) -> Result<(), String> {
    if let Ok(l) = &g.loadout {
        let mine: HashSet<Key> = g.inv.sub(PLAYER).map(|s| s.items.iter().map(Item::key).collect()).unwrap_or_default();
        for (_, s) in l.cyberware() {
            if let Some(k) = s.item {
                if !mine.contains(&k) {
                    return Err(format!("a piece in the {} is not in V's inventory", cyberware::label(&s.area)));
                }
            }
        }
    }
    Ok(())
}

fn doubles(g: &Gear) -> usize {
    let mut n = 0;
    for s in &g.inv.subs {
        let mut seen = HashSet::new();
        n += s.items.iter().filter(|it| !it.simple() && !seen.insert(it.key())).count();
    }
    n
}

pub fn edited(save: &Save, wanted: &Gear) -> Result<Vec<u8>, String> {
    check(wanted)?;
    let before = read(save)?;
    if doubles(wanted) > doubles(&before) {
        return Err("an inventory would hold the same item twice".into());
    }
    let stats_before = stats::read(save).is_ok();
    let mut tree = Tree::of(save)?;
    if wanted.inv != before.inv {
        *tree.top_mut(inventory::NODE)? = wanted.inv.to_node();
    }
    if let (Ok(w), Ok(b)) = (&wanted.garage, &before.garage) {
        if w != b {
            let node = tree.top_mut(garage::NODE)?;
            let new = w.written(node.own()?)?;
            node.set_own(new)?;
        }
    }
    if let (Ok(w), Ok(b)) = (&wanted.loadout, &before.loadout) {
        if w.slots.iter().map(|s| s.item).ne(b.slots.iter().map(|s| s.item)) {
            let node = tree.top_mut(stats::DEVELOPMENT_NODE)?;
            let new = cyberware::written(node.own()?, w)?;
            node.set_own(new)?;
        }
    }
    let out = tree::write(save, &tree)?;
    let back = Save::parse(out.clone())?;
    let after = read(&back)?;
    if after.inv != wanted.inv {
        return Err("the changed inventory does not read back the same".into());
    }
    if let (Ok(a), Ok(w)) = (&after.garage, &wanted.garage) {
        if a.list != w.list {
            return Err("the changed garage does not read back the same".into());
        }
    }
    if let (Ok(a), Ok(w)) = (&after.loadout, &wanted.loadout) {
        if a.slots.iter().map(|s| s.item).ne(w.slots.iter().map(|s| s.item)) {
            return Err("the changed equipment does not read back the same".into());
        }
    }
    if stats_before {
        stats::read(&back).map_err(|e| format!("the stats would no longer read after this change: {e}"))?;
    }
    Ok(out)
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn summary(before: &Gear, after: &Gear) -> Vec<String> {
    let mut out = Vec::new();
    if before.inv.money() != after.inv.money() {
        out.push(format!("eddies {} to {}", before.inv.money(), after.inv.money()));
    }
    for (sub, label) in [(PLAYER, "V's inventory"), (inventory::STASH, "the stash")] {
        let money = tdbid(inventory::MONEY);
        let list = |g: &Gear| -> Vec<Item> { g.inv.sub(sub).map(|s| s.items.iter().filter(|i| !(sub == PLAYER && i.tdb() == money)).cloned().collect()).unwrap_or_default() };
        let (a, b) = (list(before), list(after));
        let keys_a: HashSet<Key> = a.iter().map(Item::key).collect();
        let keys_b: HashSet<Key> = b.iter().map(Item::key).collect();
        let added = keys_b.difference(&keys_a).count();
        let removed = keys_a.difference(&keys_b).count();
        let counts = b.iter().filter(|i| a.iter().any(|j| j.key() == i.key() && j.quantity() != i.quantity())).count();
        if added > 0 {
            out.push(format!("{} added to {label}", count(added, "item", "items")));
        }
        if removed > 0 {
            out.push(format!("{} taken from {label}", count(removed, "item", "items")));
        }
        if counts > 0 {
            out.push(format!("{} in {label}", count(counts, "new count", "new counts")));
        }
    }
    if let (Ok(a), Ok(b)) = (&before.garage, &after.garage) {
        let has = |g: &Garage, r: Option<u64>| r.is_some_and(|r| g.has(r));
        let unlocked = b.list.iter().filter(|u| !has(a, u.record)).count();
        let locked = a.list.iter().filter(|u| !has(b, u.record)).count();
        if unlocked > 0 {
            out.push(format!("{} unlocked", count(unlocked, "vehicle", "vehicles")));
        }
        if locked > 0 {
            out.push(format!("{} locked", count(locked, "vehicle", "vehicles")));
        }
    }
    if let (Ok(a), Ok(b)) = (&before.loadout, &after.loadout) {
        let n = a.slots.iter().zip(&b.slots).filter(|(x, y)| x.item != y.item).count();
        if n > 0 {
            out.push(format!("{} changed", count(n, "equipment slot", "equipment slots")));
        }
    }
    if out.is_empty() && before != after {
        out.push("item order".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cyberware::tests::package;
    use crate::garage::tests::ps_with;
    use crate::inventory::tests::sample;
    use crate::tree::tests::{leaf, save_of};
    use crate::tree::{Seg, TNode};

    fn sample_save() -> Vec<u8> {
        let mut ps = ps_with(&["Vehicle.v_standard2_archer_hella_player"], 0);
        ps[..4].copy_from_slice(&[0; 4]);
        let ssc = package(&[None, None], &[None]);
        let filler: Vec<u8> = (0..30_000u32).map(|k| (k % 251) as u8).collect();
        save_of(vec![
            Seg::Node(leaf("GameSessionDesc", &filler)),
            Seg::Node(TNode::leaf(garage::NODE, ps)),
            Seg::Node(sample().to_node()),
            Seg::Node(TNode::leaf(stats::DEVELOPMENT_NODE, ssc)),
            Seg::Node(leaf("ModdingSystem", &[0])),
        ])
    }

    #[test]
    fn edits_everything_in_one_pass() {
        let save = Save::parse(sample_save()).unwrap();
        let g = read(&save).unwrap();
        assert!(g.garage.is_ok() && g.loadout.is_ok());
        let mut w = g.clone();
        w.inv.set_money(123_456).unwrap();
        w.garage.as_mut().unwrap().unlock(tdbid("Vehicle.v_sportbike2_arch_jackie_player"));
        let key = add_cyberware(&mut w, tdbid("Items.KiroshiOpticsRare")).unwrap();
        let k = w.loadout.as_ref().unwrap().cyberware().next().unwrap().0;
        cyberware::install(w.loadout.as_mut().unwrap(), k, key).unwrap();
        let out = edited(&save, &w).unwrap();
        let back = read(&Save::parse(out).unwrap()).unwrap();
        assert_eq!(back.inv.money(), 123_456);
        assert!(back.garage.as_ref().unwrap().has(tdbid("Vehicle.v_sportbike2_arch_jackie_player")));
        assert!(back.loadout.as_ref().unwrap().holds(key));
        let it = back.inv.sub(PLAYER).unwrap().items.iter().find(|i| i.key() == key).unwrap().clone();
        assert_eq!(it.data.len(), 91);
        assert!(can_remove(&back, &it).is_err());
    }

    #[test]
    fn refuses_a_piece_v_does_not_own() {
        let save = Save::parse(sample_save()).unwrap();
        let mut w = read(&save).unwrap();
        let k = w.loadout.as_ref().unwrap().cyberware().next().unwrap().0;
        cyberware::install(w.loadout.as_mut().unwrap(), k, (5, 5, 0)).unwrap();
        assert!(edited(&save, &w).is_err());
    }

    #[test]
    fn a_copy_of_a_game_save_edits() {
        let (Some(path), Some(root)) = (std::env::var_os("CP2077_CHECK_SAVE"), std::env::var_os("CP2077_CHECK_TWEAKS")) else { return };
        let db = crate::tweaks::Db::load(std::path::Path::new(&root)).unwrap();
        let save = Save::open(std::path::Path::new(&path)).unwrap();
        let g = read(&save).unwrap();
        check(&g).unwrap();
        let l = g.loadout.clone().unwrap();
        let ga = g.garage.clone().unwrap();
        let v = g.inv.sub(PLAYER).unwrap();
        eprintln!("V {} items, stash {} items, eddies {}, {} unlocked vehicles, {} cyberware slots, {} referenced elsewhere", v.items.len(), g.inv.sub(inventory::STASH).map(|s| s.items.len()).unwrap_or(0), g.inv.money(), ga.list.len(), l.cyberware().count(), l.elsewhere.len());
        for (_, s) in l.cyberware() {
            if let Some(k) = s.item {
                assert!(v.items.iter().any(|i| i.key() == k), "{} slot {} holds an item V does not have", s.area, s.index);
            }
        }
        let template = cyberware_item(1, 3, 0);
        let same = v.items.iter().filter(|i| i.data.len() == 91 && i.data[25..] == template.data[25..]).count();
        let shaped = v.items.iter().filter(|i| i.data.len() == 91 && i.data[41..49] == template.data[41..49]).count();
        eprintln!("{same} of {shaped} owned 91-byte items with the generic root match the new-piece layout");
        assert!(same > 0);
        let mut w = g.clone();
        w.inv.set_money(250_000).unwrap();
        let car = db.vehicles.iter().map(|n| tdbid(n)).find(|t| !ga.has(*t)).unwrap();
        w.garage.as_mut().unwrap().unlock(car);
        w.inv.add_simple(PLAYER, tdbid("Items.CommonMaterial1"), 100).unwrap();
        let busy = in_use(&w);
        let mv = w.inv.sub(PLAYER).unwrap().items.iter().position(|i| i.simple() && i.tdb() != tdbid(inventory::MONEY) && !busy.contains(&i.key())).unwrap();
        w.inv.move_item(PLAYER, mv, inventory::STASH).unwrap();
        let empty = w.loadout.as_ref().unwrap().cyberware().find(|(_, s)| s.item.is_none()).map(|(k, s)| (k, s.area.clone())).unwrap();
        let rec = db.items(|n| db.equip_area(n) == Some(empty.1.as_str()) && db.simple(n) == Some(false) && n.starts_with("Items.Advanced") && n.contains("Legendary")).into_iter().next().unwrap();
        let key = add_cyberware(&mut w, tdbid(&rec)).unwrap();
        cyberware::install(w.loadout.as_mut().unwrap(), empty.0, key).unwrap();
        eprintln!("edit: {}", summary(&g, &w).join(", "));
        eprintln!("unlocked {}, installed {} in {} slot {}", db.name(car).unwrap(), rec, empty.1, empty.0);
        let out = edited(&save, &w).unwrap();
        let back = Save::parse(out.clone()).unwrap();
        let after = read(&back).unwrap();
        assert_eq!(after.inv, w.inv);
        assert!(after.garage.as_ref().unwrap().has(car));
        assert!(after.loadout.as_ref().unwrap().holds(key));
        assert_eq!(after.loadout.as_ref().unwrap().elsewhere, l.elsewhere);
        assert!(stats::read(&back).is_ok());
        let full = l.cyberware().find(|(_, s)| s.item.is_some()).map(|(k, _)| k).unwrap();
        let mut u = after.clone();
        let was = u.loadout.as_ref().unwrap().slots[full].item.unwrap();
        cyberware::uninstall(u.loadout.as_mut().unwrap(), full);
        let out2 = edited(&back, &u).unwrap();
        let again = read(&Save::parse(out2).unwrap()).unwrap();
        assert!(!again.loadout.as_ref().unwrap().holds(was));
        if let Some(dir) = std::env::var_os("CP2077_CHECK_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("sav.dat"), &out).unwrap();
        }
    }

    #[test]
    fn seeds_avoid_taken_values() {
        let taken: HashSet<u32> = (0..1000).collect();
        let s = new_seed(&taken, 7);
        assert!(s > 2 && !taken.contains(&s));
    }
}
