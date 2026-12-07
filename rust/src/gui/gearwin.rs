use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use egui::RichText;

use super::{App, GREY, ORANGE, RED, ROW};
use crate::cyberware::{self, Key, AREAS};
use crate::gear::{self, Gear};
use crate::inventory::{Item, MONEY_MAX, PLAYER, STACK_MAX, STASH};
use crate::saves;
use crate::tweaks::{self, tdbid, Db};

const MATCHES: usize = 14;

pub struct Names {
    pub db: Db,
    pub simple: Vec<String>,
    pub cyber: Vec<(String, String)>,
}

impl Names {
    fn load(game: &Path) -> Result<Names, String> {
        let db = Db::load(&tweaks::root_in(game))?;
        let all = db.items(|_| true);
        let simple = all.iter().filter(|n| db.simple(n) == Some(true)).cloned().collect();
        let mut cyber = Vec::new();
        for n in &all {
            if db.simple(n) != Some(false) {
                continue;
            }
            if let Some(a) = db.equip_area(n) {
                if AREAS.iter().any(|(x, _)| *x == a) {
                    cyber.push((a.to_string(), n.clone()));
                }
            }
        }
        Ok(Names { db, simple, cyber })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Eddies,
    Inventory,
    Cyberware,
    Garage,
}

struct Ui {
    tab: Tab,
    sub: u64,
    search: String,
    add_search: String,
    add_qty: u32,
    add_pick: Option<String>,
    cw_search: String,
    car_search: String,
    note: String,
}

pub struct GearEdit {
    dir: PathBuf,
    name: String,
    orig: Option<Gear>,
    gear: Option<Gear>,
    error: String,
    ui: Ui,
    names: Arc<Result<Names, String>>,
}

fn short(name: &str) -> &str {
    name.strip_prefix("Items.").or_else(|| name.strip_prefix("Vehicle.")).unwrap_or(name)
}

fn label_of(names: &Result<Names, String>, tdb: u64) -> String {
    match names.as_ref().ok().and_then(|n| n.db.name(tdb)) {
        Some(n) => short(n).to_string(),
        None => format!("record {tdb:#012x}"),
    }
}

fn matches(text: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || text.to_lowercase().contains(&q)
}

fn name_cell(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.allocate_ui_with_layout(egui::vec2(300.0, ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(300.0);
        ui.set_max_width(300.0);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

fn lock_reason(names: &Result<Names, String>, g: &Gear, it: &Item) -> Option<String> {
    if let Err(e) = gear::can_remove(g, it) {
        return Some(e);
    }
    let Ok(n) = names else {
        return Some("Item names are needed to tell the game's own items apart, so items stay put".into());
    };
    match n.db.name(it.tdb()) {
        None => Some("This record is not in the game's tweak files, so it stays put".into()),
        Some(name) => n.db.internal(name).map(|w| format!("This is {w}, so it stays put")),
    }
}

enum Act {
    Qty(usize, u32),
    Move(usize),
    Remove(usize),
    Add(String, u32),
    Uninstall(usize),
    Install(usize, Key),
    NewPiece(String),
    Car(u64, bool),
}

impl App {
    fn names_db(&mut self) -> Arc<Result<Names, String>> {
        let Some(game) = self.game() else {
            return Arc::new(Err("Set the game folder in Settings to see item names and add items.".into()));
        };
        if let Some((p, n)) = &self.tweaks {
            if *p == game {
                return n.clone();
            }
        }
        let n = Arc::new(Names::load(&game).map_err(|e| format!("Item names come from REDmod's tweak files, which were not found ({e}). Install REDmod from the game's DLC list to see names and add items.")));
        self.tweaks = Some((game, n.clone()));
        n
    }

    pub(super) fn open_gear(&mut self, dir: &Path) {
        if self.running {
            self.say("Close the game before editing saves.", true);
            return;
        }
        let name = self.entries.iter().find(|e| e.dir == dir).map(|e| e.name.clone()).unwrap_or_default();
        let (orig, gear, error) = match saves::read_gear(dir) {
            Ok(g) => (Some(g.clone()), Some(g), String::new()),
            Err(e) => (None, None, e),
        };
        let names = self.names_db();
        let ui = Ui { tab: Tab::Eddies, sub: PLAYER, search: String::new(), add_search: String::new(), add_qty: 1, add_pick: None, cw_search: String::new(), car_search: String::new(), note: String::new() };
        self.gear = Some(GearEdit { dir: dir.to_path_buf(), name, orig, gear, error, ui, names });
    }

    pub(super) fn gear_window(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.gear.take() else { return };
        let running = self.running;
        let mut keep = true;
        let mut save = false;
        let height = (ctx.screen_rect().height() - 120.0).max(240.0);
        egui::Window::new("Edit gear").id(egui::Id::new("edit_gear")).collapsible(false).resizable(false).default_width(760.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_height(height);
            ui.label(RichText::new(&ed.name).strong());
            let (Some(orig), Some(g)) = (&ed.orig, &mut ed.gear) else {
                ui.colored_label(RED, format!("This save's gear can't be edited: {}", ed.error));
                ui.add_space(8.0);
                if ui.button("Close").clicked() {
                    keep = false;
                }
                return;
            };
            let names = ed.names.clone();
            let st = &mut ed.ui;
            if let Err(e) = names.as_ref() {
                ui.colored_label(ORANGE, e);
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.tab, Tab::Eddies, "Eddies");
                ui.selectable_value(&mut st.tab, Tab::Inventory, "Inventory and stash");
                ui.selectable_value(&mut st.tab, Tab::Cyberware, "Cyberware");
                ui.selectable_value(&mut st.tab, Tab::Garage, "Garage");
            });
            ui.separator();
            let mut acts = Vec::new();
            let list_height = (height - 260.0).max(140.0);
            match st.tab {
                Tab::Eddies => eddies(ui, orig, g, st),
                Tab::Inventory => inventory(ui, g, st, &names, list_height, &mut acts),
                Tab::Cyberware => cyber(ui, g, st, &names, list_height, &mut acts),
                Tab::Garage => garage(ui, g, st, &names, list_height, &mut acts),
            }
            for a in acts {
                if let Err(e) = apply(g, st.sub, &names, a) {
                    st.note = e;
                }
            }
            ui.separator();
            if !st.note.is_empty() {
                ui.colored_label(RED, &st.note);
            }
            let pending = gear::summary(orig, g);
            if !pending.is_empty() {
                ui.label(RichText::new(format!("To save: {}", pending.join(", "))).weak());
            }
            ui.label(RichText::new("sav.dat is changed after a backup of the save. The game puts V's equipped items back on when the save loads.").weak());
            if running {
                ui.colored_label(ORANGE, "Close the game before saving.");
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!pending.is_empty() && !running, egui::Button::new("Save changes")).clicked() {
                    save = true;
                }
                if ui.add_enabled(!pending.is_empty(), egui::Button::new("Undo changes")).clicked() {
                    *g = orig.clone();
                    st.note.clear();
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if save {
            if let Some(g) = &ed.gear {
                match self.entries.iter().find(|e| e.dir == ed.dir).cloned() {
                    Some(e) => match saves::edit_gear(&e, g) {
                        Ok(msg) => {
                            self.say(msg, false);
                            self.load_saves(ctx);
                            self.load_kept();
                            keep = false;
                        }
                        Err(err) => ed.ui.note = format!("Not saved: {err}"),
                    },
                    None => {
                        self.say("That save is no longer in the list.", true);
                        keep = false;
                    }
                }
            }
        }
        if keep {
            self.gear = Some(ed);
        }
    }
}

fn apply(g: &mut Gear, sub: u64, names: &Result<Names, String>, a: Act) -> Result<(), String> {
    match a {
        Act::Qty(k, q) => g.inv.subs.iter_mut().find(|s| s.id == sub).and_then(|s| s.items.get_mut(k)).ok_or("that item is no longer in the list")?.set_quantity(q),
        Act::Move(k) => {
            let it = g.inv.sub(sub).and_then(|s| s.items.get(k)).ok_or("that item is no longer in the list")?.clone();
            if let Some(why) = lock_reason(names, g, &it) {
                return Err(why);
            }
            g.inv.move_item(sub, k, if sub == PLAYER { STASH } else { PLAYER })
        }
        Act::Remove(k) => {
            let it = g.inv.sub(sub).and_then(|s| s.items.get(k)).ok_or("that item is no longer in the list")?.clone();
            if let Some(why) = lock_reason(names, g, &it) {
                return Err(why);
            }
            g.inv.remove(sub, k).map(|_| ())
        }
        Act::Add(name, q) => g.inv.add_simple(sub, tdbid(&name), q),
        Act::Uninstall(k) => {
            cyberware::uninstall(g.loadout.as_mut().map_err(|e| e.clone())?, k);
            Ok(())
        }
        Act::Install(k, key) => cyberware::install(g.loadout.as_mut().map_err(|e| e.clone())?, k, key),
        Act::NewPiece(name) => gear::add_cyberware(g, tdbid(&name)).map(|_| ()),
        Act::Car(t, on) => {
            let ga = g.garage.as_mut().map_err(|e| e.clone())?;
            if on {
                ga.unlock(t);
            } else {
                ga.lock(t);
            }
            Ok(())
        }
    }
}

fn eddies(ui: &mut egui::Ui, orig: &Gear, g: &mut Gear, st: &mut Ui) {
    let mut m = g.inv.money();
    ui.horizontal(|ui| {
        ui.label("Eddies");
        ui.add(egui::DragValue::new(&mut m).range(0..=MONEY_MAX).speed(50.0));
        if m != orig.inv.money() {
            ui.label(RichText::new(format!("was {}", orig.inv.money())).weak());
        } else {
            ui.label(RichText::new(format!("0 to {MONEY_MAX}")).weak());
        }
    });
    if m != g.inv.money() {
        if let Err(e) = g.inv.set_money(m) {
            st.note = e;
        }
    }
    ui.label(RichText::new("These are the eddies V carries. Setting 0 takes the money item out of V's inventory.").weak());
}

fn inventory(ui: &mut egui::Ui, g: &Gear, st: &mut Ui, names: &Result<Names, String>, height: f32, acts: &mut Vec<Act>) {
    let size = |id: u64| g.inv.sub(id).map(|s| s.items.len()).unwrap_or(0);
    let has_stash = g.inv.sub(STASH).is_some();
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut st.sub, PLAYER, format!("V's inventory ({})", size(PLAYER)));
        if has_stash {
            ui.selectable_value(&mut st.sub, STASH, format!("Stash ({})", size(STASH)));
        }
        ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Search items").desired_width(200.0));
    });
    if !has_stash {
        st.sub = PLAYER;
    }
    let Some(sub) = g.inv.sub(st.sub) else {
        ui.colored_label(RED, "This save has no inventory for V.");
        return;
    };
    let in_use = gear::in_use(g);
    let rows: Vec<(usize, String)> = sub.items.iter().enumerate().map(|(k, it)| (k, label_of(names, it.tdb()))).filter(|(_, l)| matches(l, &st.search)).collect();
    let other = if st.sub == PLAYER { "To stash" } else { "To V" };
    egui::ScrollArea::vertical().id_salt("gear_items").max_height(height).auto_shrink([false, true]).show_rows(ui, ROW + 4.0, rows.len(), |ui, range| {
        for (k, label) in &rows[range] {
            let it: &Item = &sub.items[*k];
            ui.horizontal(|ui| {
                name_cell(ui, label.as_str()).on_hover_text(label.as_str());
                match it.quantity() {
                    Some(q) => {
                        let mut v = q;
                        if ui.add(egui::DragValue::new(&mut v).range(1..=STACK_MAX.max(q)).speed(1.0)).changed() && v != q {
                            acts.push(Act::Qty(*k, v));
                        }
                    }
                    None => {
                        ui.label(RichText::new("one item").weak());
                    }
                }
                let why = lock_reason(names, g, it);
                if in_use.contains(&it.key()) {
                    ui.label(RichText::new("in use").color(GREY));
                }
                let mv = ui.add_enabled(why.is_none() && has_stash, egui::Button::new(other));
                let rm = ui.add_enabled(why.is_none(), egui::Button::new("Remove"));
                if let Some(w) = &why {
                    mv.clone().on_disabled_hover_text(w.as_str());
                    rm.clone().on_disabled_hover_text(w.as_str());
                }
                if mv.clicked() {
                    acts.push(Act::Move(*k));
                }
                if rm.clicked() {
                    acts.push(Act::Remove(*k));
                }
            });
        }
    });
    ui.add_space(6.0);
    let Ok(n) = names else { return };
    ui.label(RichText::new(if st.sub == PLAYER { "Add to V's inventory" } else { "Add to the stash" }).strong());
    ui.horizontal(|ui| {
        if ui.add(egui::TextEdit::singleline(&mut st.add_search).hint_text("Search item records").desired_width(260.0)).changed() {
            st.add_pick = None;
        }
        ui.add(egui::DragValue::new(&mut st.add_qty).range(1..=STACK_MAX).speed(1.0));
        let pick = st.add_pick.clone();
        if ui.add_enabled(pick.is_some(), egui::Button::new("Add")).clicked() {
            if let Some(p) = pick {
                acts.push(Act::Add(p, st.add_qty));
                st.add_pick = None;
                st.add_search.clear();
                st.note.clear();
            }
        }
    });
    if st.add_search.trim().len() >= 2 {
        let hits: Vec<&String> = n.simple.iter().filter(|x| matches(x, &st.add_search)).take(MATCHES).collect();
        if hits.is_empty() {
            ui.label(RichText::new("No item that stacks as a plain count matches.").weak());
        }
        ui.horizontal_wrapped(|ui| {
            for h in hits {
                if ui.selectable_label(st.add_pick.as_deref() == Some(h.as_str()), short(h)).clicked() {
                    st.add_pick = Some(h.clone());
                }
            }
        });
    }
    ui.label(RichText::new("Only items stored as a plain count (ammo, crafting parts, consumables, junk) can be added here. Cyberware is added on its own tab.").weak());
}

fn cyber(ui: &mut egui::Ui, g: &Gear, st: &mut Ui, names: &Result<Names, String>, height: f32, acts: &mut Vec<Act>) {
    let l = match &g.loadout {
        Ok(l) => l,
        Err(e) => {
            ui.colored_label(RED, format!("V's equipment can't be read: {e}"));
            return;
        }
    };
    let n = names.as_ref().ok();
    let owned: Vec<(Key, &str, String)> = g.inv.sub(PLAYER).map(|s| s.items.iter().filter(|i| !i.simple()).filter_map(|i| n.and_then(|n| n.db.name(i.tdb())).and_then(|name| n.and_then(|n| n.db.equip_area(name)).map(|a| (i.key(), a, short(name).to_string())))).collect()).unwrap_or_default();
    egui::ScrollArea::vertical().id_salt("gear_cw").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
        for (area, title) in AREAS {
            let slots: Vec<usize> = l.cyberware().filter(|(_, s)| s.area == area).map(|(k, _)| k).collect();
            if slots.is_empty() {
                continue;
            }
            ui.label(RichText::new(title).strong());
            for k in slots {
                let s = &l.slots[k];
                ui.horizontal(|ui| {
                    ui.label(format!("Slot {}", s.index + 1));
                    match s.item {
                        Some(key) => {
                            name_cell(ui, label_of(names, key.0));
                            if ui.button("Uninstall").clicked() {
                                acts.push(Act::Uninstall(k));
                            }
                        }
                        None => {
                            name_cell(ui, RichText::new("Empty").weak());
                            ui.add_enabled(false, egui::Button::new("Uninstall"));
                        }
                    }
                    let free: Vec<&(Key, &str, String)> = owned.iter().filter(|(key, a, _)| *a == area && !l.holds(*key)).collect();
                    ui.add_enabled_ui(n.is_some() && !free.is_empty(), |ui| {
                        egui::ComboBox::from_id_salt(("gear_install", k)).selected_text("Install\u{2026}").show_ui(ui, |ui| {
                            for (key, _, name) in &free {
                                if ui.selectable_label(false, name.as_str()).clicked() {
                                    acts.push(Act::Install(k, *key));
                                }
                            }
                        });
                    });
                });
            }
            ui.add_space(4.0);
        }
    });
    ui.add_space(6.0);
    let Some(n) = n else { return };
    ui.label(RichText::new("Add a new piece to V's inventory").strong());
    ui.add(egui::TextEdit::singleline(&mut st.cw_search).hint_text("Search cyberware records").desired_width(260.0));
    if st.cw_search.trim().len() >= 2 {
        let hits: Vec<&(String, String)> = n.cyber.iter().filter(|(_, x)| matches(x, &st.cw_search)).take(MATCHES).collect();
        if hits.is_empty() {
            ui.label(RichText::new("No cyberware record matches.").weak());
        }
        ui.horizontal_wrapped(|ui| {
            for (a, h) in hits {
                if ui.button(short(h)).on_hover_text(format!("{}. Adds it to V's inventory; install it from the list above.", cyberware::label(a))).clicked() {
                    acts.push(Act::NewPiece(h.clone()));
                }
            }
        });
    }
    ui.label(RichText::new("The game checks each piece's requirements and V's capacity when the save loads, and takes off what doesn't fit.").weak());
}

fn garage(ui: &mut egui::Ui, g: &Gear, st: &mut Ui, names: &Result<Names, String>, height: f32, acts: &mut Vec<Act>) {
    let ga = match &g.garage {
        Ok(x) => x,
        Err(e) => {
            ui.colored_label(RED, format!("The garage can't be edited: {e}"));
            return;
        }
    };
    let n = names.as_ref().ok();
    let listed: Vec<&String> = n.map(|n| n.db.vehicles.iter().collect()).unwrap_or_default();
    let known: Vec<u64> = listed.iter().map(|v| tdbid(v)).collect();
    ui.horizontal(|ui| {
        if n.is_some() {
            ui.label(format!("{} of {} player vehicles unlocked", known.iter().filter(|t| ga.has(**t)).count(), known.len()));
        }
        ui.add(egui::TextEdit::singleline(&mut st.car_search).hint_text("Search vehicles").desired_width(200.0));
    });
    egui::ScrollArea::vertical().id_salt("gear_cars").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
        for (v, t) in listed.iter().zip(&known) {
            if !matches(v, &st.car_search) {
                continue;
            }
            let mut on = ga.has(*t);
            if ui.checkbox(&mut on, short(v)).changed() {
                acts.push(Act::Car(*t, on));
            }
        }
        let extra: Vec<_> = ga.list.iter().filter(|u| u.record.map_or(true, |r| !known.contains(&r))).collect();
        if !extra.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Other entries in this save (from mods or quests)").strong());
            for u in extra {
                match u.record {
                    Some(r) => {
                        let label = label_of(names, r);
                        if !matches(&label, &st.car_search) {
                            continue;
                        }
                        let mut on = true;
                        if ui.checkbox(&mut on, label).changed() && !on {
                            acts.push(Act::Car(r, false));
                        }
                    }
                    None => {
                        ui.label(RichText::new("An entry without a vehicle record, kept as it is").weak());
                    }
                }
            }
        }
    });
    ui.label(RichText::new("Checked vehicles can be called from the vehicle menu. The list comes from the game's own vehicle list.").weak());
}
