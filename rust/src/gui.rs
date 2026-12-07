use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;
use egui::{Color32, RichText};

use crate::files;
use crate::locate::{self, Place};
use crate::meta;
use crate::mods::{self, Item, Scan, Vanilla};
use crate::savefile::Flag;
use crate::saves::{self, Entry, Kind, Tag, KINDS};
use crate::settings::{self, Settings};
use crate::stats::{self, Kind as StatKind};
use crate::store::{self, Kept};

mod gearwin;

const ROW: f32 = 22.0;
const RED: Color32 = Color32::from_rgb(229, 72, 77);
const ORANGE: Color32 = Color32::from_rgb(245, 165, 36);
const GREEN: Color32 = Color32::from_rgb(63, 185, 80);
const GREY: Color32 = Color32::from_rgb(140, 140, 150);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Saves,
    Stored,
    Backups,
    Trash,
    Mods,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Saved,
    Name,
    Level,
    Played,
    Size,
}

enum Ask {
    Trash(Vec<PathBuf>),
    Forget(Vec<Kept>, &'static str),
    EmptyTrash,
    Restore(Kept),
    DeleteMods(Vec<Item>),
    DeleteMoved(Vec<Item>),
    Cleanup(Vec<(PathBuf, bool)>),
    CopyTo(Vec<PathBuf>, String),
}

struct StatsEdit {
    dir: PathBuf,
    name: String,
    read: Result<stats::Stats, String>,
    values: Vec<i32>,
}

pub struct App {
    settings: Settings,
    page: Page,
    places: Vec<Place>,
    games: Vec<Place>,
    entries: Vec<Entry>,
    load_error: String,
    flags: Option<Receiver<(PathBuf, Result<Flag, String>)>>,
    selected: HashSet<PathBuf>,
    anchor: Option<usize>,
    search: String,
    hidden: HashSet<Kind>,
    only_tagged: bool,
    character: String,
    sort: Sort,
    ascending: bool,
    names: HashMap<String, String>,
    nick: Option<(String, String)>,
    shot: Option<(PathBuf, Option<egui::TextureHandle>)>,
    stored: Vec<(Kept, Entry)>,
    backups: Vec<(Kept, Entry)>,
    trash: Vec<(Kept, Entry)>,
    kept_selected: HashSet<PathBuf>,
    scan: Option<Scan>,
    scanning: Option<Receiver<Scan>>,
    mod_selected: HashSet<String>,
    moved_selected: HashSet<String>,
    ask: Option<Ask>,
    stats: Option<StatsEdit>,
    gear: Option<gearwin::GearEdit>,
    tweaks: Option<(PathBuf, std::sync::Arc<Result<gearwin::Names, String>>)>,
    note: String,
    note_bad: bool,
    show_settings: bool,
    show_about: bool,
    new_save_dir: String,
    new_game_dir: String,
    running: bool,
    checked: f64,
}

pub fn dlc_label(id: &str) -> String {
    match id {
        "EP1" => "Phantom Liberty".into(),
        o => o.to_string(),
    }
}

pub fn play_time(secs: f64) -> String {
    let m = (secs / 60.0).floor() as u64;
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn short_path(p: &Path) -> String {
    let parts: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    if parts.len() <= 4 {
        return p.display().to_string();
    }
    format!("\u{2026}/{}", parts[parts.len() - 3..].join("/"))
}

fn tag_color(t: &Tag) -> Color32 {
    match t {
        Tag::Modded => RED,
        Tag::Sticky => ORANGE,
        Tag::Clean => GREEN,
        Tag::Unreadable(_) => Color32::from_rgb(200, 180, 60),
        Tag::Checking | Tag::NoFlag => GREY,
    }
}

fn tag_text(t: &Tag) -> String {
    match t {
        Tag::Modded => "Modded: the game shows the modded mark for this save".into(),
        Tag::Sticky => "Hidden flag: the menus show it as clean, but sav.dat still has the modded flag set, so the next save made from it gets tagged again".into(),
        Tag::Clean => "Clean".into(),
        Tag::Checking => "Checking sav.dat".into(),
        Tag::NoFlag => "No modding flag in this save (older game version, or no sav.dat)".into(),
        Tag::Unreadable(e) => format!("sav.dat could not be read: {e}"),
    }
}

pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let enc: String = s.chars().map(|c| match c {
        ' ' => "%20".to_string(),
        '#' => "%23".to_string(),
        '%' => "%25".to_string(),
        '?' => "%3F".to_string(),
        o => o.to_string(),
    }).collect();
    if enc.starts_with('/') { format!("file://{enc}") } else { format!("file:///{enc}") }
}

fn open_folder(ctx: &egui::Context, p: &Path) {
    ctx.open_url(egui::OpenUrl::new_tab(file_url(p)));
}

fn danger(text: &str) -> RichText {
    RichText::new(format!("\u{26A0} {text}")).color(RED)
}

fn kept_entries(list: Vec<Kept>) -> Vec<(Kept, Entry)> {
    list.into_iter().map(|k| {
        let mut e = saves::read_entry(&k.save);
        if e.has_dat {
            e.flag = Some(saves::read_flag(&k.save));
        }
        (k, e)
    }).collect()
}

pub fn split_label(label: &str) -> (String, String) {
    if let Some(stamp) = label.get(..19) {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H-%M-%S") {
            return (t.format("%Y-%m-%d %H:%M").to_string(), label[19..].trim().to_string());
        }
    }
    (label.to_string(), String::new())
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> App {
        let settings = Settings::load();
        let mut app = App {
            settings,
            page: Page::Saves,
            places: Vec::new(),
            games: Vec::new(),
            entries: Vec::new(),
            load_error: String::new(),
            flags: None,
            selected: HashSet::new(),
            anchor: None,
            search: String::new(),
            hidden: HashSet::new(),
            only_tagged: false,
            character: String::new(),
            sort: Sort::Saved,
            ascending: false,
            names: saves::read_names(&settings::names_file()),
            nick: None,
            shot: None,
            stored: Vec::new(),
            backups: Vec::new(),
            trash: Vec::new(),
            kept_selected: HashSet::new(),
            scan: None,
            scanning: None,
            mod_selected: HashSet::new(),
            moved_selected: HashSet::new(),
            ask: None,
            stats: None,
            gear: None,
            tweaks: None,
            note: String::new(),
            note_bad: false,
            show_settings: false,
            show_about: false,
            new_save_dir: String::new(),
            new_game_dir: String::new(),
            running: false,
            checked: -10.0,
        };
        app.apply_theme(&cc.egui_ctx);
        app.find_places();
        app.load_saves(&cc.egui_ctx);
        app.load_kept();
        app
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.settings.theme.as_str() {
            "dark" => egui::ThemePreference::Dark,
            "light" => egui::ThemePreference::Light,
            _ => egui::ThemePreference::System,
        });
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.note = text.into();
        self.note_bad = bad;
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.say(format!("Settings could not be saved: {e}"), true);
        }
    }

    fn find_places(&mut self) {
        self.places = locate::save_folders(&self.settings.extra_saves);
        self.games = locate::game_folders(&self.settings.extra_games);
        if self.settings.saves.is_empty() || !Path::new(&self.settings.saves).is_dir() {
            if let Some(p) = self.places.first() {
                self.settings.saves = p.path.to_string_lossy().to_string();
            }
        }
        if self.settings.game.is_empty() || !mods::is_game(Path::new(&self.settings.game)) {
            if let Some(g) = self.games.first() {
                self.settings.game = g.path.to_string_lossy().to_string();
            }
        }
    }

    fn live(&self) -> Option<PathBuf> {
        let p = PathBuf::from(&self.settings.saves);
        (!self.settings.saves.is_empty() && p.is_dir()).then_some(p)
    }

    fn load_saves(&mut self, ctx: &egui::Context) {
        self.entries.clear();
        self.load_error.clear();
        self.shot = None;
        let Some(live) = self.live() else {
            self.load_error = "No Cyberpunk 2077 save folder was found. Add yours in Settings.".into();
            return;
        };
        match saves::scan(&live) {
            Ok(list) => self.entries = list,
            Err(e) => self.load_error = e,
        }
        self.selected.retain(|p| p.is_dir());
        self.check_flags(ctx);
    }

    fn check_flags(&mut self, ctx: &egui::Context) {
        let dirs: Vec<PathBuf> = self.entries.iter().filter(|e| e.has_dat).map(|e| e.dir.clone()).collect();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for d in dirs {
                let f = saves::read_flag(&d);
                if tx.send((d, f)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.flags = Some(rx);
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.flags {
            let mut done = false;
            loop {
                match rx.try_recv() {
                    Ok((dir, f)) => {
                        if let Some(e) = self.entries.iter_mut().find(|e| e.dir == dir) {
                            e.flag = Some(f);
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                }
            }
            if done {
                self.flags = None;
            }
        }
        if let Some(rx) = &self.scanning {
            if let Ok(s) = rx.try_recv() {
                self.mod_selected.retain(|k| s.items.iter().any(|i| &i.key == k));
                self.moved_selected.retain(|k| s.moved.iter().any(|i| &i.key == k));
                self.scan = Some(s);
                self.scanning = None;
            }
        }
    }

    fn load_kept(&mut self) {
        self.stored = kept_entries(store::list(&self.settings.storage_dir()));
        self.backups = kept_entries(store::list(&store::backups()));
        self.trash = kept_entries(store::list(&store::trash()));
        self.kept_selected.retain(|p| p.is_dir());
    }

    fn game(&self) -> Option<PathBuf> {
        let p = PathBuf::from(&self.settings.game);
        (!self.settings.game.is_empty() && mods::is_game(&p)).then_some(p)
    }

    fn mod_store(&self, game: &Path) -> PathBuf {
        if self.settings.mod_store.trim().is_empty() { mods::default_store(game) } else { PathBuf::from(self.settings.mod_store.trim()) }
    }

    fn scan_mods(&mut self, ctx: &egui::Context) {
        let Some(game) = self.game() else {
            self.scan = None;
            return;
        };
        let store = self.mod_store(&game);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let v = match locate::steam_app_for(&game) {
                Some((app, roots)) => {
                    let known = crate::steam::game_files(&app, &roots);
                    if known.read > 0 { Vanilla::from_steam(known) } else { Vanilla::builtin() }
                }
                None => Vanilla::builtin(),
            };
            let _ = tx.send(mods::scan(&game, &store, &v));
            ctx.request_repaint();
        });
        self.scanning = Some(rx);
    }

    fn label_for(&self, playthrough: &str) -> String {
        if let Some(n) = self.names.get(playthrough).filter(|n| !n.trim().is_empty()) {
            return n.clone();
        }
        let newest = self.entries.iter().filter(|e| e.character() == playthrough).max_by_key(|e| e.when()).and_then(|e| e.meta.as_ref().ok());
        match newest {
            Some(m) if !playthrough.is_empty() => format!("{} {}, level {:.0} ({})", m.life_path, m.gender, m.level, &playthrough[..playthrough.len().min(8)]),
            _ => "Unknown character".into(),
        }
    }

    fn characters(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for e in &self.entries {
            let c = e.character();
            if !seen.contains(&c) {
                seen.push(c);
            }
        }
        seen
    }

    fn visible(&self) -> Vec<usize> {
        let q = self.search.trim().to_lowercase();
        let mut out: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                if self.hidden.contains(&e.kind) || self.only_tagged && !e.tag().tagged() {
                    return false;
                }
                if !self.character.is_empty() && e.character() != self.character {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                let m = e.meta.as_ref().ok();
                let hay = format!("{} {} {} {} {}", e.name, m.map(|m| m.quest.as_str()).unwrap_or(""), m.map(|m| m.life_path.as_str()).unwrap_or(""), m.map(|m| m.difficulty.as_str()).unwrap_or(""), self.names.get(&e.character()).map(String::as_str).unwrap_or("")).to_lowercase();
                q.split_whitespace().all(|w| hay.contains(w))
            })
            .collect();
        let lvl = |e: &Entry| e.meta.as_ref().map(|m| m.level).unwrap_or(0.0);
        let played = |e: &Entry| e.meta.as_ref().map(|m| m.play_time).unwrap_or(0.0);
        out.sort_by(|&a, &b| {
            let (x, y) = (&self.entries[a], &self.entries[b]);
            let o = match self.sort {
                Sort::Saved => x.when().cmp(&y.when()),
                Sort::Name => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
                Sort::Level => lvl(x).partial_cmp(&lvl(y)).unwrap_or(std::cmp::Ordering::Equal),
                Sort::Played => played(x).partial_cmp(&played(y)).unwrap_or(std::cmp::Ordering::Equal),
                Sort::Size => x.size.cmp(&y.size),
            };
            if self.ascending { o } else { o.reverse() }
        });
        out
    }

    fn picked(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| self.selected.contains(&e.dir)).collect()
    }
}

impl App {
    fn report(&mut self, done: usize, total: usize, verb: &str, errors: Vec<String>) {
        let (noun, past) = verb.split_once(' ').unwrap_or((verb, ""));
        let what = if total == 1 { noun.strip_suffix('s').unwrap_or(noun) } else { noun };
        let head = if done == total { format!("{total} {what} {past}.") } else { format!("{done} of {total} {what} {past}.") };
        if errors.is_empty() {
            self.say(head, false);
        } else {
            self.say(format!("{head} {}", errors.join(" | ")), true);
        }
    }

    fn back_up(&mut self, dirs: Vec<PathBuf>) {
        let mut errors = Vec::new();
        let mut done = 0;
        for d in &dirs {
            match store::back_up(d, "Backup") {
                Ok(k) => {
                    store::log(&format!("Backed up {} to {}", d.display(), k.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.load_kept();
        self.report(done, dirs.len(), "saves backed up", errors);
    }

    fn clean(&mut self, ctx: &egui::Context, dirs: Vec<PathBuf>) {
        if self.running {
            self.say("Close the game before cleaning saves.", true);
            return;
        }
        let mut errors = Vec::new();
        let mut done = 0;
        let mut last = String::new();
        for d in &dirs {
            let Some(e) = self.entries.iter().find(|e| &e.dir == d).cloned() else { continue };
            match saves::clean(&e) {
                Ok(msg) => {
                    done += 1;
                    last = msg;
                }
                Err(err) => errors.push(format!("{}: {err}", e.name)),
            }
        }
        self.load_saves(ctx);
        self.load_kept();
        if dirs.len() == 1 && errors.is_empty() {
            self.say(last, false);
        } else {
            self.report(done, dirs.len(), "saves cleaned, each backed up first", errors);
        }
    }

    fn store_saves(&mut self, ctx: &egui::Context, dirs: Vec<PathBuf>) {
        let storage = self.settings.storage_dir();
        let mut errors = Vec::new();
        let mut done = 0;
        for d in &dirs {
            match store::store(d, &storage) {
                Ok(k) => {
                    store::log(&format!("Stored {} in {}", d.display(), k.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.selected.clear();
        self.load_saves(ctx);
        self.load_kept();
        self.report(done, dirs.len(), "saves moved to storage", errors);
    }

    fn trash_saves(&mut self, ctx: &egui::Context, dirs: Vec<PathBuf>) {
        let mut errors = Vec::new();
        let mut done = 0;
        for d in &dirs {
            match store::to_trash(d) {
                Ok(k) => {
                    store::log(&format!("Deleted {} (kept in {})", d.display(), k.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.selected.clear();
        self.load_saves(ctx);
        self.load_kept();
        self.report(done, dirs.len(), "saves moved to the Trash", errors);
    }

    fn copy_to(&mut self, dirs: Vec<PathBuf>, to: &str) {
        let target = PathBuf::from(to.trim());
        if to.trim().is_empty() || !target.is_absolute() {
            self.say("Type a full folder path to copy to.", true);
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&target) {
            self.say(format!("{}: {e}", target.display()), true);
            return;
        }
        let mut errors = Vec::new();
        let mut done = 0;
        for d in &dirs {
            if files::inside(&target, d) {
                errors.push(format!("{} is inside {}", target.display(), d.display()));
                continue;
            }
            let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let dst = target.join(files::free_name(&target, &name));
            match files::copy_tree(d, &dst) {
                Ok(()) => {
                    store::log(&format!("Copied {} to {}", d.display(), dst.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.report(done, dirs.len(), "saves copied", errors);
    }

    fn restore_stored(&mut self, ctx: &egui::Context, list: Vec<Kept>) {
        let live = self.live();
        let mut errors = Vec::new();
        let mut done = 0;
        for k in &list {
            match store::restore_move(k, live.as_deref()) {
                Ok(t) => {
                    store::log(&format!("Restored {} to {}", k.save.display(), t.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.kept_selected.clear();
        self.load_saves(ctx);
        self.load_kept();
        self.report(done, list.len(), "saves restored", errors);
    }

    fn restore_backup(&mut self, ctx: &egui::Context, k: &Kept) {
        match store::restore_copy(k) {
            Ok(t) => {
                store::log(&format!("Restored the backup {} over {}", k.holder.display(), t.display()));
                self.say(format!("Restored {} from the backup. What was there is in Backups as \"Before restore\".", k.name), false);
            }
            Err(e) => self.say(e, true),
        }
        self.load_saves(ctx);
        self.load_kept();
    }

    fn forget(&mut self, list: Vec<Kept>, what: &str) {
        let mut errors = Vec::new();
        let mut done = 0;
        for k in &list {
            match store::forget(k) {
                Ok(()) => {
                    store::log(&format!("Deleted for good: {}", k.holder.display()));
                    done += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        self.kept_selected.clear();
        self.load_kept();
        self.report(done, list.len(), what, errors);
    }

    fn set_nick(&mut self, id: String, name: String) {
        if name.trim().is_empty() {
            self.names.remove(&id);
        } else {
            self.names.insert(id, name.trim().to_string());
        }
        if let Err(e) = saves::write_names(&settings::names_file(), &self.names) {
            self.say(format!("Names could not be saved: {e}"), true);
        }
    }

    fn cleanup_plan(&self) -> Vec<(PathBuf, bool)> {
        let kinds: Vec<Kind> = KINDS.iter().copied().filter(|k| self.settings.cleanup_kinds.iter().any(|c| c == k.key())).collect();
        saves::cleanup_plan(&self.entries, &kinds, self.settings.keep).into_iter().map(|i| (self.entries[i].dir.clone(), true)).collect()
    }

    fn texture(&mut self, ctx: &egui::Context, dir: &Path) -> Option<egui::TextureHandle> {
        if self.shot.as_ref().map(|(p, _)| p != dir).unwrap_or(true) {
            let tex = std::fs::read(dir.join("screenshot.png")).ok().and_then(|b| decode_png(&b)).map(|img| ctx.load_texture(dir.to_string_lossy(), img, egui::TextureOptions::LINEAR));
            self.shot = Some((dir.to_path_buf(), tex));
        }
        self.shot.as_ref().and_then(|(_, t)| t.clone())
    }

    fn click_row(&mut self, pos: usize, rows: &[usize], mods: egui::Modifiers) {
        let dir = self.entries[rows[pos]].dir.clone();
        if mods.shift {
            let a = self.anchor.unwrap_or(pos).min(rows.len() - 1);
            let (lo, hi) = if a <= pos { (a, pos) } else { (pos, a) };
            if !mods.command {
                self.selected.clear();
            }
            for &r in &rows[lo..=hi] {
                self.selected.insert(self.entries[r].dir.clone());
            }
            return;
        }
        if mods.command {
            if !self.selected.remove(&dir) {
                self.selected.insert(dir);
            }
        } else {
            self.selected.clear();
            self.selected.insert(dir);
        }
        self.anchor = Some(pos);
    }
}

pub fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgba.len() == w * h * 4).then(|| egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

const COLS: [(&str, f32); 7] = [("", 18.0), ("Save", 140.0), ("Type", 120.0), ("Level", 50.0), ("Saved", 140.0), ("Play time", 90.0), ("Size", 70.0)];

fn cell(painter: &egui::Painter, rect: egui::Rect, x: f32, w: f32, text: &str, color: Color32, font: &egui::FontId) {
    let r = egui::Rect::from_min_size(egui::pos2(rect.left() + x, rect.top()), egui::vec2(w - 6.0, rect.height()));
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    painter.with_clip_rect(r.intersect(rect)).galley(egui::pos2(r.left(), rect.center().y - galley.size().y / 2.0), galley, color);
}

impl App {
    fn folder_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Saves folder:");
            let current = self.settings.saves.clone();
            let shown = self.places.iter().find(|p| p.path.to_string_lossy() == current).map(|p| format!("{}: {}", p.source, short_path(&p.path))).unwrap_or_else(|| if current.is_empty() { "none found".into() } else { short_path(Path::new(&current)) });
            let mut pick = None;
            let combo = egui::ComboBox::from_id_salt("saves-folder").width(ui.available_width().min(560.0).max(200.0)).truncate().selected_text(shown.clone()).show_ui(ui, |ui| {
                for p in &self.places {
                    let s = p.path.to_string_lossy().to_string();
                    if ui.selectable_label(s == current, format!("{} ({})", p.path.display(), p.source)).clicked() {
                        pick = Some(s);
                    }
                }
            });
            combo.response.on_hover_text(if current.is_empty() { "none found".to_string() } else { current.clone() });
            if let Some(s) = pick {
                self.settings.saves = s;
                self.save_settings();
                self.load_saves(ui.ctx());
            }
            if ui.button("Rescan").on_hover_text("Looks for save folders again and rereads every save").clicked() {
                self.find_places();
                self.load_saves(ui.ctx());
                self.load_kept();
            }
            if let Some(l) = self.live() {
                if ui.button("Open folder").clicked() {
                    open_folder(ui.ctx(), &l);
                }
            }
        });
    }

    fn filter_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search saves, quests, life paths").desired_width(220.0));
            let chars = self.characters();
            if chars.len() > 1 {
                let shown = if self.character.is_empty() { "Every character".to_string() } else { self.label_for(&self.character) };
                let mut pick = None;
                egui::ComboBox::from_id_salt("character").selected_text(shown).show_ui(ui, |ui| {
                    if ui.selectable_label(self.character.is_empty(), "Every character").clicked() {
                        pick = Some(String::new());
                    }
                    for c in &chars {
                        if ui.selectable_label(&self.character == c, self.label_for(c)).clicked() {
                            pick = Some(c.clone());
                        }
                    }
                });
                if let Some(c) = pick {
                    self.character = c;
                }
            }
            for k in KINDS {
                if !self.entries.iter().any(|e| e.kind == k) {
                    continue;
                }
                let on = !self.hidden.contains(&k);
                if ui.selectable_label(on, k.label()).on_hover_text(if on { "Click to hide these saves" } else { "Click to show these saves" }).clicked() {
                    if on {
                        self.hidden.insert(k);
                    } else {
                        self.hidden.remove(&k);
                    }
                }
            }
            let tagged = self.entries.iter().filter(|e| e.tag().tagged()).count();
            if tagged > 0 || self.only_tagged {
                ui.checkbox(&mut self.only_tagged, format!("Only tagged ({tagged})"));
            }
        });
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::hover());
        let mut x = 0.0;
        let sorts = [None, Some(Sort::Name), None, Some(Sort::Level), Some(Sort::Saved), Some(Sort::Played), Some(Sort::Size)];
        for (i, (name, w)) in COLS.iter().enumerate() {
            let r = egui::Rect::from_min_size(egui::pos2(rect.left() + x, rect.top()), egui::vec2(*w, ROW));
            let resp = ui.interact(r, ui.id().with(("head", i)), egui::Sense::click());
            let text = name.to_string();
            if sorts[i] == Some(self.sort) {
                let color = ui.visuals().strong_text_color();
                let tw = ui.painter().layout_no_wrap(text.clone(), egui::TextStyle::Body.resolve(ui.style()), color).size().x;
                let c = egui::pos2(rect.left() + x + tw + 9.0, rect.center().y);
                let (a, b) = if self.ascending { (3.0, -3.0) } else { (-3.0, 3.0) };
                let pts = vec![egui::pos2(c.x - 4.0, c.y + a), egui::pos2(c.x + 4.0, c.y + a), egui::pos2(c.x, c.y + b)];
                ui.painter().add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
            }
            if i == 0 {
                resp.on_hover_text("Red: modded. Orange: the menus show it clean, but sav.dat still has the modded flag, so the next save gets tagged again. Green: clean. Grey: checking, or an older save without the flag.");
            } else if let Some(s) = sorts[i] {
                if resp.on_hover_text("Sort by this column").clicked() {
                    if self.sort == s {
                        self.ascending = !self.ascending;
                    } else {
                        self.sort = s;
                        self.ascending = s == Sort::Name;
                    }
                }
            }
            cell(ui.painter(), rect, x, *w, &text, ui.visuals().strong_text_color(), &egui::TextStyle::Body.resolve(ui.style()));
            x += w;
        }
        cell(ui.painter(), rect, x, (rect.width() - x).max(40.0), "Quest", ui.visuals().strong_text_color(), &egui::TextStyle::Body.resolve(ui.style()));
    }

    fn table(&mut self, ui: &mut egui::Ui, rows: &[usize]) {
        self.header(ui);
        ui.separator();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let mut clicked: Option<(usize, egui::Modifiers)> = None;
        let mut double = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW, rows.len(), |ui, range| {
            for pos in range {
                let e = &self.entries[rows[pos]];
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::click());
                let sel = self.selected.contains(&e.dir);
                if sel {
                    ui.painter().rect_filled(rect, 2.0, ui.visuals().selection.bg_fill);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                let col = if sel { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() };
                let tag = e.tag();
                ui.painter().circle_filled(egui::pos2(rect.left() + 9.0, rect.center().y), 5.0, tag_color(&tag));
                let m = e.meta.as_ref().ok();
                let level = m.map(|m| format!("{:.0}", m.level)).unwrap_or_default();
                let played = m.map(|m| play_time(m.play_time)).unwrap_or_default();
                let quest = m.map(|m| m.quest.clone()).unwrap_or_else(|| e.meta.as_ref().err().cloned().unwrap_or_default());
                let texts = [String::new(), e.name.clone(), e.kind.label().to_string(), level, e.when().format("%Y-%m-%d %H:%M").to_string(), played, files::human(e.size)];
                let mut x = 0.0;
                for (i, (_, w)) in COLS.iter().enumerate() {
                    if i > 0 {
                        cell(ui.painter(), rect, x, *w, &texts[i], col, &font);
                    }
                    x += w;
                }
                cell(ui.painter(), rect, x, (rect.width() - x).max(40.0), &quest, col, &font);
                if resp.clicked() {
                    clicked = Some((pos, ui.input(|i| i.modifiers)));
                }
                if resp.double_clicked() {
                    double = Some(e.dir.clone());
                }
                resp.on_hover_text(tag_text(&tag));
            }
        });
        if let Some((pos, m)) = clicked {
            self.click_row(pos, rows, m);
        }
        if let Some(d) = double {
            open_folder(ui.ctx(), &d);
        }
    }

    fn saves_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        self.folder_row(ui);
        if !self.load_error.is_empty() {
            ui.colored_label(RED, &self.load_error);
            return;
        }
        self.filter_row(ui);
        let rows = self.visible();
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A)) && !ctx.wants_keyboard_input() {
            self.selected = rows.iter().map(|&r| self.entries[r].dir.clone()).collect();
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) && !ctx.wants_keyboard_input() && !self.selected.is_empty() {
            self.ask = Some(Ask::Trash(self.picked().iter().map(|e| e.dir.clone()).collect()));
        }
        ui.horizontal_wrapped(|ui| {
            let tagged: Vec<PathBuf> = self.entries.iter().filter(|e| e.tag().tagged()).map(|e| e.dir.clone()).collect();
            ui.label(format!("{}, {} shown, {} tagged", count(self.entries.len(), "save", "saves"), rows.len(), tagged.len()));
            if self.flags.is_some() {
                ui.spinner();
                ui.label(RichText::new("checking sav.dat files").weak());
            }
            if !tagged.is_empty() && ui.button(format!("Clean every tagged save ({})", tagged.len())).on_hover_text("Backs up each save, then clears the modded flag in sav.dat and metadata").clicked() {
                self.clean(ctx, tagged);
            }
            if ui.button("Clean up\u{2026}").on_hover_text("Moves older autosaves and quicksaves to storage, keeping the newest for each character").clicked() {
                self.ask = Some(Ask::Cleanup(self.cleanup_plan()));
            }
        });
        egui::SidePanel::right("details").resizable(true).default_width(380.0).min_width(300.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.details(ctx, ui));
        });
        let rows = self.visible();
        self.table(ui, &rows);
    }
}

fn row(ui: &mut egui::Ui, k: &str, v: impl Into<String>) {
    ui.label(RichText::new(k).weak());
    ui.add(egui::Label::new(v.into()).wrap());
    ui.end_row();
}

impl App {
    fn actions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, dirs: Vec<PathBuf>, tagged: Vec<PathBuf>) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back up").on_hover_text(format!("Copies to {}", store::backups().display())).clicked() {
                self.back_up(dirs.clone());
            }
            if dirs.len() == 1 && ui.button("Edit stats\u{2026}").on_hover_text("Level, Street Cred, attributes, skills and unspent points").clicked() {
                self.open_stats(&dirs[0]);
            }
            if dirs.len() == 1 && ui.button("Edit gear\u{2026}").on_hover_text("Eddies, inventory and stash, cyberware and garage").clicked() {
                self.open_gear(&dirs[0]);
            }
            if !tagged.is_empty() && ui.button(if dirs.len() > 1 { format!("Clean modded tag ({})", tagged.len()) } else { "Clean modded tag".into() }).on_hover_text("Backs up first, then clears the flag in sav.dat and isModded in the metadata").clicked() {
                self.clean(ctx, tagged.clone());
            }
            if ui.button("Store").on_hover_text(format!("Moves to the storage folder, {}. The game no longer lists it until you restore it.", self.settings.storage_dir().display())).clicked() {
                self.store_saves(ctx, dirs.clone());
            }
            if ui.button("Copy to\u{2026}").on_hover_text("Copies to a folder you type in").clicked() {
                self.ask = Some(Ask::CopyTo(dirs.clone(), String::new()));
            }
            if dirs.len() == 1 && ui.button("Open folder").clicked() {
                open_folder(ctx, &dirs[0]);
            }
            if ui.button(danger("Delete")).on_hover_text("Moves to the Trash, where you can restore it").clicked() {
                self.ask = Some(Ask::Trash(dirs.clone()));
            }
        });
    }

    fn details(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let picked: Vec<Entry> = self.picked().into_iter().cloned().collect();
        if picked.is_empty() {
            ui.label(RichText::new("Pick a save to see its details. Ctrl-click or Shift-click picks several.").weak());
            return;
        }
        let dirs: Vec<PathBuf> = picked.iter().map(|e| e.dir.clone()).collect();
        let tagged: Vec<PathBuf> = picked.iter().filter(|e| e.tag().tagged()).map(|e| e.dir.clone()).collect();
        if picked.len() > 1 {
            ui.heading(format!("{} saves", picked.len()));
            ui.label(format!("Together {}", files::human(picked.iter().map(|e| e.size).sum())));
            if !tagged.is_empty() {
                ui.colored_label(ORANGE, format!("{} of them carry the modded tag", tagged.len()));
            }
            self.actions(ctx, ui, dirs, tagged);
            return;
        }
        let e = &picked[0];
        if let Some(tex) = self.texture(ctx, &e.dir) {
            let w = ui.available_width();
            let size = tex.size_vec2();
            ui.image((tex.id(), egui::vec2(w, w * size.y / size.x.max(1.0))));
        }
        ui.heading(&e.name);
        let tag = e.tag();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, tag_color(&tag));
            ui.add(egui::Label::new(tag_text(&tag)).wrap());
        });
        self.actions(ctx, ui, dirs, tagged);
        ui.separator();
        match &e.meta {
            Ok(m) => {
                let id = m.playthrough.clone();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Character").weak());
                    match &mut self.nick {
                        Some((nid, text)) if *nid == id => {
                            let r = ui.add(egui::TextEdit::singleline(text).hint_text("Nickname").desired_width(160.0));
                            let done = ui.button("Save").clicked() || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if done {
                                let (nid, text) = self.nick.take().unwrap_or_default();
                                self.set_nick(nid, text);
                            } else if ui.button("Cancel").clicked() {
                                self.nick = None;
                            }
                        }
                        _ => {
                            ui.label(self.label_for(&id));
                            if !id.is_empty() && ui.small_button("Rename").on_hover_text("Gives this character a nickname in this app. Nothing is written into the saves.").clicked() {
                                self.nick = Some((id.clone(), self.names.get(&id).cloned().unwrap_or_default()));
                            }
                        }
                    }
                });
                egui::Grid::new("meta").num_columns(2).spacing([12.0, 4.0]).striped(true).show(ui, |ui| {
                    row(ui, "Life path", &m.life_path);
                    row(ui, "Body type", &m.gender);
                    row(ui, "Difficulty", &m.difficulty);
                    row(ui, "Level", format!("{:.0}", m.level));
                    row(ui, "Street Cred", format!("{:.0}", m.street_cred));
                    for (k, (_, label)) in meta::ATTRIBUTES.iter().enumerate() {
                        row(ui, label, format!("{:.0}", m.attributes[k]));
                    }
                    row(ui, "Play time", play_time(m.play_time));
                    row(ui, "Saved", if m.stamp.is_empty() { e.when().format("%Y-%m-%d %H:%M").to_string() } else { m.stamp.clone() });
                    if !m.quest.is_empty() {
                        row(ui, "Quest", &m.quest);
                    }
                    row(ui, "DLC", if m.dlc.is_empty() { "none".to_string() } else { m.dlc.iter().map(|d| dlc_label(d)).collect::<Vec<_>>().join(", ") });
                    row(ui, "Game version", format!("{} (game {}, save {})", m.patch, m.game_version, m.save_version));
                    if m.modio > 0 {
                        row(ui, "In-game mods", format!("{} from the game's own mod menu", m.modio));
                    }
                    if m.point_of_no_return {
                        row(ui, "Point of no return", "yes");
                    }
                    if m.end_game {
                        row(ui, "After the ending", "yes");
                    }
                    if m.story_mode {
                        row(ui, "Story mode", "yes");
                    }
                    row(ui, "Size", files::human(e.size));
                    if e.old_files > 0 {
                        row(ui, "Old files", format!("\u{26A0} {} in the folder", count(e.old_files, ".old file", ".old files")));
                    }
                    row(ui, "Folder", e.dir.display().to_string());
                });
            }
            Err(err) => {
                ui.colored_label(ORANGE, format!("The metadata could not be read: {err}"));
                ui.label(e.dir.display().to_string());
            }
        }
    }

    fn kept_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, page: Page) {
        let list = match page {
            Page::Stored => &self.stored,
            Page::Backups => &self.backups,
            _ => &self.trash,
        };
        let list: Vec<(Kept, Entry)> = list.clone();
        let (intro, base) = match page {
            Page::Stored => ("Saves moved out of the game's folder. The game does not list them until you restore them.", self.settings.storage_dir()),
            Page::Backups => ("Copies made before each change, and by Back up. Restore copies one back over the save it came from; what was there is backed up first.", store::backups()),
            _ => ("Deleted saves. Restore moves one back to the folder it came from.", store::trash()),
        };
        ui.label(intro);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(base.display().to_string()).weak());
            if base.is_dir() && ui.button("Open folder").clicked() {
                open_folder(ctx, &base);
            }
            if ui.button("Rescan").clicked() {
                self.load_kept();
            }
        });
        if list.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new("Nothing here yet.").weak());
            return;
        }
        let picked: Vec<Kept> = list.iter().filter(|(k, _)| self.kept_selected.contains(&k.holder)).map(|(k, _)| k.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}, {} picked", count(list.len(), "save", "saves"), picked.len()));
            if ui.button("Pick all").clicked() {
                self.kept_selected = list.iter().map(|(k, _)| k.holder.clone()).collect();
            }
            if !picked.is_empty() {
                match page {
                    Page::Backups => {
                        if picked.len() == 1 && ui.button("Restore").on_hover_text(format!("Copies it back to {}", picked[0].from.display())).clicked() {
                            self.ask = Some(Ask::Restore(picked[0].clone()));
                        }
                    }
                    _ => {
                        let to = if page == Page::Stored { self.live().map(|l| l.display().to_string()).unwrap_or_default() } else { "the folder it came from".into() };
                        if ui.button("Restore").on_hover_text(format!("Moves back to {to}")).clicked() {
                            if page == Page::Stored {
                                self.restore_stored(ctx, picked.clone());
                            } else {
                                let mut errors = Vec::new();
                                let mut done = 0;
                                for k in &picked {
                                    match store::restore_move(k, None) {
                                        Ok(t) => {
                                            store::log(&format!("Restored {} from the Trash to {}", k.name, t.display()));
                                            done += 1;
                                        }
                                        Err(e) => errors.push(e),
                                    }
                                }
                                self.kept_selected.clear();
                                self.load_saves(ctx);
                                self.load_kept();
                                self.report(done, picked.len(), "saves restored", errors);
                            }
                        }
                    }
                }
                if ui.button(danger("Delete for good")).clicked() {
                    self.ask = Some(Ask::Forget(picked.clone(), match page {
                        Page::Stored => "saves deleted from storage",
                        Page::Backups => "backups deleted",
                        _ => "saves deleted from the Trash",
                    }));
                }
            }
            if page == Page::Trash && ui.button(danger("Empty the Trash")).clicked() {
                self.ask = Some(Ask::EmptyTrash);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let why = page == Page::Backups;
            let heads: &[&str] = if why { &["", "Save", "When", "Why", "Level", "From", "Size"] } else { &["", "Save", "When", "Level", "From", "Size"] };
            egui::Grid::new(("kept", page as u8)).num_columns(heads.len()).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                for h in heads {
                    ui.label(RichText::new(*h).strong());
                }
                ui.end_row();
                for (k, e) in &list {
                    let mut on = self.kept_selected.contains(&k.holder);
                    if ui.checkbox(&mut on, "").changed() {
                        if on {
                            self.kept_selected.insert(k.holder.clone());
                        } else {
                            self.kept_selected.remove(&k.holder);
                        }
                    }
                    let tag = e.tag();
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 5.0, tag_color(&tag));
                        ui.label(&k.name);
                    });
                    let (when, reason) = split_label(&k.label);
                    ui.label(when);
                    if why {
                        ui.label(reason);
                    }
                    ui.label(e.meta.as_ref().map(|m| format!("{:.0}", m.level)).unwrap_or_default());
                    let from = k.from.parent().map(short_path).unwrap_or_default();
                    ui.label(RichText::new(from).weak()).on_hover_text(k.from.display().to_string());
                    ui.label(files::human(e.size));
                    ui.end_row();
                }
            });
        });
    }
}

impl App {
    fn mod_list(&mut self, ui: &mut egui::Ui, items: &[Item], moved: bool) -> Option<Item> {
        let mut act = None;
        let id = if moved { "moved" } else { "installed" };
        egui::Grid::new(id).num_columns(5).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
            for h in ["", "Mod", "Type", "Size", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for i in items {
                let set = if moved { &mut self.moved_selected } else { &mut self.mod_selected };
                let mut on = set.contains(&i.key);
                if ui.checkbox(&mut on, "").changed() {
                    if on {
                        set.insert(i.key.clone());
                    } else {
                        set.remove(&i.key);
                    }
                }
                ui.label(&i.name).on_hover_text(i.paths.join("\n"));
                ui.label(i.kind.label());
                ui.label(format!("{} ({})", files::human(i.size), count(i.files, "file", "files")));
                if ui.small_button(if moved { "Move back" } else { "Move out" }).clicked() {
                    act = Some(i.clone());
                }
                ui.end_row();
            }
        });
        act
    }

    fn rescan_after(&mut self, ctx: &egui::Context, done: usize, total: usize, verb: &str, errors: Vec<String>) {
        self.report(done, total, verb, errors);
        self.scan_mods(ctx);
    }

    fn move_items(&mut self, ctx: &egui::Context, game: PathBuf, store: PathBuf, items: Vec<Item>, out: bool) {
        if self.running {
            self.say("Close the game before moving mods.", true);
            return;
        }
        let mut errors = Vec::new();
        let mut kept = Vec::new();
        let mut done = 0;
        for i in &items {
            let r = if out { mods::move_out(&game, &store, i).map(|_| Vec::new()) } else { mods::move_back(&game, &store, i) };
            match r {
                Ok(k) => {
                    store::log(&format!("{} {} ({})", if out { "Moved out" } else { "Moved back" }, i.name, i.paths.join(", ")));
                    if k.is_empty() { done += 1 } else { kept.extend(k) }
                }
                Err(e) => errors.push(format!("{}: {e}", i.name)),
            }
        }
        if !kept.is_empty() {
            errors.push(format!("already in the game folder, left in storage: {}", kept.join(", ")));
        }
        self.mod_selected.clear();
        self.moved_selected.clear();
        self.rescan_after(ctx, done, items.len(), if out { "mods moved out" } else { "mods moved back" }, errors);
    }

    fn mods_page(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Game folder:");
            let current = self.settings.game.clone();
            let shown = self.games.iter().find(|p| p.path.to_string_lossy() == current).map(|p| format!("{}: {}", p.source, short_path(&p.path))).unwrap_or_else(|| if current.is_empty() { "none found".into() } else { short_path(Path::new(&current)) });
            let mut pick = None;
            let combo = egui::ComboBox::from_id_salt("game-folder").width(ui.available_width().min(560.0).max(200.0)).truncate().selected_text(shown.clone()).show_ui(ui, |ui| {
                for p in &self.games {
                    let s = p.path.to_string_lossy().to_string();
                    if ui.selectable_label(s == current, format!("{} ({})", p.path.display(), p.source)).clicked() {
                        pick = Some(s);
                    }
                }
            });
            combo.response.on_hover_text(if current.is_empty() { "none found".to_string() } else { current.clone() });
            if let Some(s) = pick {
                self.settings.game = s;
                self.save_settings();
                self.scan_mods(ctx);
            }
            if ui.button("Rescan").clicked() {
                self.find_places();
                self.scan_mods(ctx);
            }
            if let Some(g) = self.game() {
                if ui.button("Open folder").clicked() {
                    open_folder(ctx, &g);
                }
            }
        });
        if self.game().is_none() {
            ui.colored_label(RED, "No Cyberpunk 2077 install was found. Add its folder in Settings.");
            return;
        }
        if self.scan.is_none() && self.scanning.is_none() {
            self.scan_mods(ctx);
        }
        if self.scanning.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the game folder");
            });
        }
        let Some(s) = self.scan.take() else { return };
        if s.steam {
            ui.label(RichText::new(format!("Game files: Steam's own lists ({} depot lists, {} files). Anything else in the game folder counts as a mod.", s.depots, s.known)).weak());
            if !s.unread.is_empty() {
                ui.colored_label(ORANGE, format!("Steam's list for depot {} could not be read, so its files may show as mods.", s.unread.join(", ")));
            }
        } else {
            ui.label(RichText::new(format!("Game files: the built-in list of game 2.5 files ({} files). Only files in known mod folders count as mods; other unknown files are left alone.", s.known)).weak());
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if !s.missing.is_empty() || !s.changed.is_empty() {
                ui.add_space(6.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    if !s.missing.is_empty() {
                        ui.colored_label(RED, format!("{} missing.", count(s.missing.len(), "game file is", "game files are")));
                    }
                    if !s.changed.is_empty() {
                        ui.colored_label(ORANGE, format!("{} from Steam's copy.", count(s.changed.len(), "game file differs", "game files differ")));
                    }
                    ui.label("Steam puts them back: Library, right-click Cyberpunk 2077, Properties, Installed Files, Verify integrity of game files.");
                    if s.steam && ui.button("Verify in Steam").on_hover_text("Opens steam://validate/1091500").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab("steam://validate/1091500"));
                    }
                    egui::CollapsingHeader::new("Show the files").id_salt("gamefiles").show(ui, |ui| {
                        for f in &s.missing {
                            ui.label(format!("missing  {f}"));
                        }
                        for f in &s.changed {
                            ui.label(format!("changed  {f}"));
                        }
                    });
                });
            }
            for f in s.foreign.clone() {
                ui.add_space(6.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    let name = f.dir.strip_prefix(&s.game).unwrap_or(&f.dir).display().to_string();
                    ui.label(RichText::new(format!("Backup made by another mod remover: {name}")).strong());
                    ui.label(RichText::new("Everything below is copied from it. The backup itself is left as it is.").weak());
                    if !f.game_files.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} in it, matching Steam's copy byte for byte.", count(f.game_files.len(), "missing game file is", "missing game files are")));
                            if ui.button("Put them back").clicked() {
                                let r = mods::copy_back(&f.dir, &s.game, &f.game_files);
                                match r {
                                    Ok(_) => {
                                        store::log(&format!("Copied {} game files back from {}", f.game_files.len(), f.dir.display()));
                                        self.say(format!("{} put back.", count(f.game_files.len(), "game file", "game files")), false);
                                    }
                                    Err(e) => self.say(e, true),
                                }
                                self.scan_mods(ctx);
                            }
                        });
                    }
                    let offer: Vec<Item> = f.items.iter().filter(|i| i.paths.iter().any(|p| !s.game.join(p).exists())).cloned().collect();
                    let installed = f.items.len() - offer.len();
                    if installed > 0 {
                        ui.label(RichText::new(format!("{} from it {} already in the game folder.", count(installed, "mod", "mods"), if installed == 1 { "is" } else { "are" })).weak());
                    }
                    if !offer.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} in it.", count(offer.len(), "mod is", "mods are")));
                            if ui.button("Copy them all back").clicked() {
                                let mut errors = Vec::new();
                                let mut kept = Vec::new();
                                let mut done = 0;
                                for i in &offer {
                                    match mods::copy_back(&f.dir, &s.game, &i.paths) {
                                        Ok(k) if k.is_empty() => done += 1,
                                        Ok(k) => kept.extend(k),
                                        Err(e) => errors.push(format!("{}: {e}", i.name)),
                                    }
                                }
                                if !kept.is_empty() {
                                    errors.push(format!("already in the game folder, not copied: {}", kept.join(", ")));
                                }
                                store::log(&format!("Copied {done} mods back from {}", f.dir.display()));
                                self.rescan_after(ctx, done, offer.len(), "mods copied back", errors);
                            }
                        });
                        egui::CollapsingHeader::new("Show the mods").id_salt(("foreign", name.clone())).show(ui, |ui| {
                            for i in &offer {
                                ui.horizontal(|ui| {
                                    ui.label(format!("{}  ({}, {})", i.name, i.kind.label(), count(i.files, "file", "files")));
                                    if ui.small_button("Copy back").clicked() {
                                        match mods::copy_back(&f.dir, &s.game, &i.paths) {
                                            Ok(k) if k.is_empty() => self.say(format!("{} copied back.", i.name), false),
                                            Ok(k) => self.say(format!("Already in the game folder, not copied: {}", k.join(", ")), true),
                                            Err(e) => self.say(e, true),
                                        }
                                        self.scan_mods(ctx);
                                    }
                                });
                            }
                        });
                    }
                    if f.other > 0 {
                        ui.label(RichText::new(format!("{} in it {} from Steam's copy, so the app does not offer {}.", count(f.other, "more game file", "more game files"), if f.other == 1 { "differs" } else { "differ" }, if f.other == 1 { "it" } else { "them" })).weak());
                    }
                });
            }
            ui.add_space(8.0);
            ui.heading(format!("Installed mods ({})", s.items.len()));
            if s.items.is_empty() {
                ui.label(RichText::new("No mods in the game folder. The game starts without them.").weak());
            } else {
                let picked: Vec<Item> = s.items.iter().filter(|i| self.mod_selected.contains(&i.key)).cloned().collect();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Move every mod out").on_hover_text(format!("Moves them to {}, so the game starts without them. Game files stay.", s.store.display())).clicked() {
                        self.move_items(ctx, s.game.clone(), s.store.clone(), s.items.clone(), true);
                    }
                    if !picked.is_empty() {
                        if ui.button(format!("Move picked out ({})", picked.len())).clicked() {
                            self.move_items(ctx, s.game.clone(), s.store.clone(), picked.clone(), true);
                        }
                        if ui.button(danger(&format!("Delete picked ({})", picked.len()))).clicked() {
                            self.ask = Some(Ask::DeleteMods(picked.clone()));
                        }
                    }
                });
                if let Some(i) = self.mod_list(ui, &s.items, false) {
                    self.move_items(ctx, s.game.clone(), s.store.clone(), vec![i], true);
                }
            }
            ui.add_space(8.0);
            ui.heading(format!("Moved out ({})", s.moved.len()));
            ui.label(RichText::new(s.store.display().to_string()).weak());
            if s.moved.is_empty() {
                ui.label(RichText::new("Nothing moved out.").weak());
            } else {
                let picked: Vec<Item> = s.moved.iter().filter(|i| self.moved_selected.contains(&i.key)).cloned().collect();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Move every mod back").clicked() {
                        self.move_items(ctx, s.game.clone(), s.store.clone(), s.moved.clone(), false);
                    }
                    if !picked.is_empty() {
                        if ui.button(format!("Move picked back ({})", picked.len())).clicked() {
                            self.move_items(ctx, s.game.clone(), s.store.clone(), picked.clone(), false);
                        }
                        if ui.button(danger(&format!("Delete picked ({})", picked.len()))).clicked() {
                            self.ask = Some(Ask::DeleteMoved(picked.clone()));
                        }
                    }
                    if ui.button("Open folder").clicked() {
                        open_folder(ctx, &s.store);
                    }
                });
                if let Some(i) = self.mod_list(ui, &s.moved, true) {
                    self.move_items(ctx, s.game.clone(), s.store.clone(), vec![i], false);
                }
            }
            if !s.left.is_empty() {
                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!("Left alone ({})", s.left.len())).id_salt("left").show(ui, |ui| {
                    ui.label(RichText::new("Not game files, but not mods either: logs, shader caches, crash reports, DLSS backups and other tools' files. This app never moves them.").weak());
                    for l in &s.left {
                        ui.label(l);
                    }
                });
            }
            if !s.errors.is_empty() {
                for e in &s.errors {
                    ui.colored_label(ORANGE, e);
                }
            }
        });
        if self.scan.is_none() {
            self.scan = Some(s);
        }
    }
}

impl App {
    fn open_stats(&mut self, dir: &Path) {
        if self.running {
            self.say("Close the game before editing saves.", true);
            return;
        }
        let name = self.entries.iter().find(|e| e.dir == dir).map(|e| e.name.clone()).unwrap_or_default();
        let read = saves::read_stats(dir);
        let values = read.as_ref().map(|s| s.values.iter().map(|v| v.value).collect()).unwrap_or_default();
        self.stats = Some(StatsEdit { dir: dir.to_path_buf(), name, read, values });
    }

    fn stats_window(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.stats.take() else { return };
        let running = self.running;
        let mut keep = true;
        let mut save = false;
        egui::Window::new("Edit stats").id(egui::Id::new("edit_stats")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(RichText::new(&ed.name).strong());
            match &ed.read {
                Err(e) => {
                    ui.colored_label(RED, format!("This save's stats can't be edited: {e}"));
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
                Ok(st) => {
                    egui::Grid::new("stats_grid").num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
                        for (title, kind) in [("Character", StatKind::Level), ("Attributes", StatKind::Attribute), ("Skills", StatKind::Skill), ("Unspent points", StatKind::Points)] {
                            ui.label(RichText::new(title).strong());
                            ui.end_row();
                            for (k, def) in stats::DEFS.iter().enumerate().filter(|(_, d)| d.kind == kind) {
                                let v = &st.values[k];
                                ui.label(def.label);
                                match &v.missing {
                                    Some(why) => {
                                        ui.label(RichText::new(why).weak());
                                        ui.label("");
                                    }
                                    None => {
                                        ui.add(egui::DragValue::new(&mut ed.values[k]).range(def.min..=def.max).speed(0.1));
                                        if ed.values[k] != v.value {
                                            ui.label(RichText::new(format!("was {}", v.value)).weak());
                                        } else {
                                            ui.label(RichText::new(format!("{} to {}", def.min, def.max)).weak());
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("A changed level starts again at 0 progress toward the next one. Raising Level adds no points, so set them here.").weak());
                    ui.label(RichText::new("sav.dat and the metadata are both changed, after a backup of the save.").weak());
                    if running {
                        ui.colored_label(ORANGE, "Close the game before saving.");
                    }
                    let changed = ed.values.iter().zip(&st.values).any(|(a, b)| *a != b.value);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(changed && !running, egui::Button::new("Save changes")).clicked() {
                            save = true;
                        }
                        if ui.add_enabled(changed, egui::Button::new("Undo changes")).clicked() {
                            ed.values = st.values.iter().map(|v| v.value).collect();
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
            }
        });
        if save {
            match self.entries.iter().find(|e| e.dir == ed.dir).cloned() {
                Some(e) => match saves::edit_stats(&e, &ed.values) {
                    Ok(msg) => {
                        self.say(msg, false);
                        self.load_saves(ctx);
                        self.load_kept();
                        keep = false;
                    }
                    Err(err) => self.say(format!("{}: {err}", e.name), true),
                },
                None => {
                    self.say("That save is no longer in the list.", true);
                    keep = false;
                }
            }
        }
        if keep {
            self.stats = Some(ed);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.ask.take() else { return };
        let mut keep = true;
        let mut go = false;
        let mut next: Option<Ask> = None;
        let title = match &ask {
            Ask::Trash(_) => "Delete saves",
            Ask::Forget(..) => "Delete for good",
            Ask::EmptyTrash => "Empty the Trash",
            Ask::Restore(_) => "Restore a backup",
            Ask::DeleteMods(_) | Ask::DeleteMoved(_) => "Delete mods",
            Ask::Cleanup(_) => "Clean up",
            Ask::CopyTo(..) => "Copy saves",
        };
        egui::Window::new(title).collapsible(false).resizable(true).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            match &ask {
                Ask::Trash(d) => {
                    ui.label(format!("Move {} to the Trash? The Trash page can put {} back.", count(d.len(), "save", "saves"), if d.len() == 1 { "it" } else { "them" }));
                }
                Ask::Forget(list, _) => {
                    ui.label(format!("Delete {} for good? This cannot be undone.", count(list.len(), "save", "saves")));
                    for k in list.iter().take(12) {
                        let (when, reason) = split_label(&k.label);
                        ui.label(RichText::new(format!("{}  {when}  {reason}", k.name)).weak());
                    }
                }
                Ask::EmptyTrash => {
                    ui.label(format!("Delete the {} in the Trash for good? This cannot be undone.", count(self.trash.len(), "save", "saves")));
                }
                Ask::Restore(k) => {
                    let (when, reason) = split_label(&k.label);
                    ui.label(format!("Copy the {when} backup ({reason}) of {} back to {}?", k.name, k.from.display()));
                    ui.label(RichText::new("If a save is there now, it is backed up first as \"Before restore\".").weak());
                }
                Ask::DeleteMods(list) | Ask::DeleteMoved(list) => {
                    let size: u64 = list.iter().map(|i| i.size).sum();
                    ui.label(format!("Delete {} ({}) for good? This cannot be undone. Moving out keeps the files instead.", count(list.len(), "mod", "mods"), files::human(size)));
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for i in list {
                            ui.label(RichText::new(format!("{}  ({})", i.name, i.paths.join(", "))).weak());
                        }
                    });
                }
                Ask::Cleanup(plan) => {
                    let kinds: Vec<&str> = KINDS.iter().filter(|k| self.settings.cleanup_kinds.iter().any(|c| c == k.key())).map(|k| k.label()).collect();
                    ui.label(format!("Keeps the newest {} {} saves of each character and moves the older ones to storage.", self.settings.keep, kinds.join(" and ").to_lowercase()));
                    ui.label(RichText::new("Change the number and the save types in Settings.").weak());
                    if plan.is_empty() {
                        ui.label("Nothing to do: every character is within the limit.");
                    } else {
                        let mut p = plan.clone();
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for (dir, on) in p.iter_mut() {
                                let e = self.entries.iter().find(|e| &e.dir == dir);
                                let label = e.map(|e| format!("{}  {}  level {}  {}", e.name, e.when().format("%Y-%m-%d %H:%M"), e.meta.as_ref().map(|m| format!("{:.0}", m.level)).unwrap_or_default(), self.label_for(&e.character()))).unwrap_or_default();
                                ui.checkbox(on, label);
                            }
                        });
                        next = Some(Ask::Cleanup(p));
                    }
                }
                Ask::CopyTo(d, to) => {
                    ui.label(format!("Copy {} to this folder:", count(d.len(), "save", "saves")));
                    let mut t = to.clone();
                    ui.add(egui::TextEdit::singleline(&mut t).hint_text("Full folder path").desired_width(420.0));
                    next = Some(Ask::CopyTo(d.clone(), t));
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = match &ask {
                    Ask::Trash(_) => danger("Delete"),
                    Ask::Forget(..) | Ask::EmptyTrash | Ask::DeleteMods(_) | Ask::DeleteMoved(_) => danger("Delete for good"),
                    Ask::Restore(_) => RichText::new("Restore"),
                    Ask::Cleanup(_) => RichText::new("Move to storage"),
                    Ask::CopyTo(..) => RichText::new("Copy"),
                };
                let can = !matches!(&ask, Ask::Cleanup(p) if p.is_empty());
                if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        let ask = next.unwrap_or(ask);
        if go {
            match ask {
                Ask::Trash(d) => self.trash_saves(ctx, d),
                Ask::Forget(list, what) => self.forget(list, what),
                Ask::EmptyTrash => {
                    let all: Vec<Kept> = self.trash.iter().map(|(k, _)| k.clone()).collect();
                    self.forget(all, "saves deleted from the Trash");
                }
                Ask::Restore(k) => self.restore_backup(ctx, &k),
                Ask::DeleteMods(list) => {
                    if let Some(game) = self.scan.as_ref().map(|s| s.game.clone()) {
                        let mut errors = Vec::new();
                        let mut done = 0;
                        for i in &list {
                            match mods::delete_installed(&game, i) {
                                Ok(()) => {
                                    store::log(&format!("Deleted the mod {} ({})", i.name, i.paths.join(", ")));
                                    done += 1;
                                }
                                Err(e) => errors.push(e),
                            }
                        }
                        self.mod_selected.clear();
                        self.rescan_after(ctx, done, list.len(), "mods deleted", errors);
                    }
                }
                Ask::DeleteMoved(list) => {
                    if let Some(st) = self.scan.as_ref().map(|s| s.store.clone()) {
                        let mut errors = Vec::new();
                        let mut done = 0;
                        for i in &list {
                            match mods::delete_moved(&st, i) {
                                Ok(()) => {
                                    store::log(&format!("Deleted the moved-out mod {}", i.name));
                                    done += 1;
                                }
                                Err(e) => errors.push(e),
                            }
                        }
                        self.moved_selected.clear();
                        self.rescan_after(ctx, done, list.len(), "mods deleted", errors);
                    }
                }
                Ask::Cleanup(plan) => {
                    let dirs: Vec<PathBuf> = plan.into_iter().filter(|(_, on)| *on).map(|(d, _)| d).collect();
                    self.store_saves(ctx, dirs);
                }
                Ask::CopyTo(d, to) => self.copy_to(d, &to),
            }
        } else if keep {
            self.ask = Some(ask);
        }
    }

    fn path_list(ui: &mut egui::Ui, id: &str, list: &mut Vec<PathBuf>, input: &mut String, check: fn(&Path) -> bool, bad: &str) -> (bool, Option<String>) {
        let mut changed = false;
        let mut problem = None;
        let mut drop = None;
        for (i, p) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(p.display().to_string());
                if ui.small_button("Remove").clicked() {
                    drop = Some(i);
                }
            });
        }
        if let Some(i) = drop {
            list.remove(i);
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(input).id_salt(id).hint_text("Full folder path").desired_width(380.0));
            if ui.button("Add").clicked() && !input.trim().is_empty() {
                let p = PathBuf::from(input.trim());
                if check(&p) {
                    list.push(p);
                    input.clear();
                    changed = true;
                } else {
                    problem = Some(bad.to_string());
                }
            }
        });
        (changed, problem)
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut changed = false;
        let mut problem = None;
        egui::Window::new("Settings").open(&mut open).resizable(true).default_width(560.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Look");
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    for (k, label) in [("system", "System"), ("dark", "Dark"), ("light", "Light")] {
                        if ui.selectable_label(self.settings.theme == k, label).clicked() {
                            self.settings.theme = k.into();
                            self.apply_theme(ctx);
                            changed = true;
                        }
                    }
                });
                ui.separator();
                ui.heading("Save folders");
                ui.label(RichText::new("Found on their own: Steam and Proton, Heroic, Lutris, Bottles, Wine, Windows and macOS folders. Add any other folder that holds Cyberpunk 2077 saves here.").weak());
                let (c, p) = Self::path_list(ui, "add-save", &mut self.settings.extra_saves, &mut self.new_save_dir, |p| p.is_dir(), "That folder does not exist.");
                changed |= c;
                problem = problem.take().or(p);
                ui.separator();
                ui.heading("Game folders");
                ui.label(RichText::new("Found on their own: Steam, GOG, Epic, Heroic and Lutris installs. Add another install here.").weak());
                let (c, p) = Self::path_list(ui, "add-game", &mut self.settings.extra_games, &mut self.new_game_dir, mods::is_game, "That folder has no bin/x64/Cyberpunk2077.exe or archive/pc/content.");
                changed |= c;
                problem = problem.take().or(p);
                ui.separator();
                ui.heading("Storage");
                ui.label("Stored saves go to");
                let mut s = self.settings.storage.clone();
                if ui.add(egui::TextEdit::singleline(&mut s).hint_text(store::default_storage().display().to_string()).desired_width(420.0)).changed() {
                    self.settings.storage = s;
                    changed = true;
                }
                ui.label("Mods you move out go to");
                let hint = self.game().map(|g| mods::default_store(&g).display().to_string()).unwrap_or_else(|| format!("<game folder>/{}", mods::STORE_NAME));
                let mut m = self.settings.mod_store.clone();
                if ui.add(egui::TextEdit::singleline(&mut m).hint_text(hint).desired_width(420.0)).changed() {
                    self.settings.mod_store = m;
                    changed = true;
                }
                ui.label(RichText::new("Inside the game folder, moving is instant. Uninstalling the game can remove that folder too.").weak());
                ui.separator();
                ui.heading("Clean up");
                ui.horizontal(|ui| {
                    ui.label("Keep the newest");
                    let mut k = self.settings.keep;
                    if ui.add(egui::DragValue::new(&mut k).range(1..=500)).changed() {
                        self.settings.keep = k;
                        changed = true;
                    }
                    ui.label("saves of each character, counting");
                });
                ui.horizontal_wrapped(|ui| {
                    for k in KINDS {
                        let mut on = self.settings.cleanup_kinds.iter().any(|c| c == k.key());
                        if ui.checkbox(&mut on, k.label()).changed() {
                            self.settings.cleanup_kinds.retain(|c| c != k.key());
                            if on {
                                self.settings.cleanup_kinds.push(k.key().into());
                            }
                            changed = true;
                        }
                    }
                });
                ui.separator();
                ui.heading("This app's files");
                ui.horizontal_wrapped(|ui| {
                    ui.label(store::home().display().to_string());
                    if ui.button("Open folder").clicked() {
                        let _ = std::fs::create_dir_all(store::home());
                        open_folder(ctx, &store::home());
                    }
                });
                ui.label(RichText::new("Backups, Trash, settings.txt, names.txt (character nicknames) and log.txt, a line for every change.").weak());
            });
        });
        self.show_settings = open;
        if let Some(p) = problem {
            self.say(p, true);
        }
        if changed {
            self.save_settings();
            self.find_places();
            self.load_kept();
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Cyberpunk 2077 Save Manager");
                ui.separator();
                for (p, label) in [(Page::Saves, format!("Saves ({})", self.entries.len())), (Page::Stored, format!("Stored ({})", self.stored.len())), (Page::Backups, format!("Backups ({})", self.backups.len())), (Page::Trash, format!("Trash ({})", self.trash.len())), (Page::Mods, "Mods".to_string())] {
                    if ui.selectable_label(self.page == p, label).clicked() {
                        self.page = p;
                        self.kept_selected.clear();
                        if p == Page::Mods && self.scan.is_none() {
                            self.scan_mods(ctx);
                        }
                    }
                }
                ui.separator();
                if ui.button("Settings").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if ui.button("About").clicked() {
                    self.show_about = !self.show_about;
                }
            });
            if self.running {
                ui.colored_label(ORANGE, "Cyberpunk 2077 is running. Close it before you clean, move or delete saves or mods.");
            }
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.note.is_empty() {
                    ui.label(RichText::new("Ready.").weak());
                } else {
                    ui.add(egui::Label::new(RichText::new(&self.note).color(if self.note_bad { RED } else { ui.visuals().text_color() })).truncate()).on_hover_text(&self.note);
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        let now = ctx.input(|i| i.time);
        if now - self.checked > 5.0 {
            self.checked = now;
            self.running = mods::game_running();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
        self.top_bar(ctx);
        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Saves => self.saves_page(ctx, ui),
            Page::Mods => self.mods_page(ctx, ui),
            p => self.kept_page(ctx, ui, p),
        });
        self.dialogs(ctx);
        self.stats_window(ctx);
        self.gear_window(ctx);
        if self.show_settings {
            self.settings_window(ctx);
        }
        if self.show_about {
            let mut open = self.show_about;
            crate::about::window(ctx, &mut open);
            self.show_about = open;
        }
    }
}

pub fn run() {
    let mut viewport = egui::ViewportBuilder::default().with_app_id("cp2077-save-manager").with_inner_size([1240.0, 780.0]).with_min_inner_size([760.0, 480.0]);
    let rgba = include_bytes!("../assets/icon.rgba").to_vec();
    if rgba.len() == 256 * 256 * 4 {
        viewport = viewport.with_icon(egui::IconData { rgba, width: 256, height: 256 });
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let _ = eframe::run_native("Cyberpunk 2077 Save Manager", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_read_well() {
        assert_eq!(play_time(110_351.5), "30 h 39 min");
        assert_eq!(play_time(59.0), "0 min");
        assert_eq!(file_url(Path::new("/mnt/a b/#x")), "file:///mnt/a%20b/%23x");
        assert_eq!(file_url(Path::new("C:\\Users\\a")), "file:///C:/Users/a");
        assert_eq!(dlc_label("EP1"), "Phantom Liberty");
        assert_eq!(count(1, "save", "saves"), "1 save");
        assert_eq!(count(3, "save", "saves"), "3 saves");
        assert_eq!(short_path(Path::new("/a/b/c/d/e/f")), "\u{2026}/d/e/f");
        assert_eq!(short_path(Path::new("/a/b")), "/a/b");
        assert_eq!(split_label("2026-11-25 10-14-44 Clean tag"), ("2026-11-25 10:14".to_string(), "Clean tag".to_string()));
        assert_eq!(split_label("odd"), ("odd".to_string(), String::new()));
    }

    #[test]
    fn screenshots_decode() {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, 2, 1);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 0, 255, 0]).unwrap();
        }
        let img = decode_png(&out).unwrap();
        assert_eq!(img.size, [2, 1]);
        assert_eq!(img.pixels[1], Color32::from_rgb(0, 255, 0));
    }
}
