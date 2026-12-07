use std::sync::OnceLock;

use eframe::egui;
use egui::RichText;

const DATA: &str = include_str!("../assets/third_party.json");
const LICENSE: &str = include_str!("../../LICENSE.md");

pub struct Crate {
    pub name: String,
    pub version: String,
    pub license: String,
    pub url: String,
    pub os: Vec<String>,
    pub texts: Vec<usize>,
}

pub struct ThirdParty {
    pub crates: Vec<Crate>,
    pub texts: Vec<(String, String)>,
}

fn text_of(v: &serde_json::Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn parse(data: &str) -> Result<ThirdParty, String> {
    let v: serde_json::Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let crates = v
        .get("crates")
        .and_then(|c| c.as_array())
        .ok_or("no crates list")?
        .iter()
        .map(|c| Crate {
            name: text_of(c, "name"),
            version: text_of(c, "version"),
            license: text_of(c, "license"),
            url: text_of(c, "url"),
            os: c.get("os").and_then(|o| o.as_array()).map(|o| o.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            texts: c.get("texts").and_then(|t| t.as_array()).map(|t| t.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect()).unwrap_or_default(),
        })
        .collect();
    let texts = v.get("texts").and_then(|t| t.as_array()).ok_or("no license texts")?.iter().map(|t| (text_of(t, "file"), text_of(t, "text"))).collect();
    Ok(ThirdParty { crates, texts })
}

pub fn third_party() -> Result<&'static ThirdParty, &'static str> {
    static CELL: OnceLock<Result<ThirdParty, String>> = OnceLock::new();
    CELL.get_or_init(|| parse(DATA)).as_ref().map_err(|e| e.as_str())
}

fn current_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

pub fn window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("About").open(open).resizable(true).default_width(620.0).default_height(560.0).show(ctx, |ui| {
        ui.heading(format!("Cyberpunk 2077 Save Manager {}", env!("CARGO_PKG_VERSION")));
        ui.label("By @APHONlC");
        ui.label("Manages Cyberpunk 2077 saves and mods on Linux, the Steam Deck, Windows and macOS: backups, storage, the Trash, modded tag cleaning, and moving mods out to play without them.");
        ui.label(RichText::new("An unofficial fan tool, not made, approved or supported by CD PROJEKT RED. Cyberpunk 2077 is a trademark of CD PROJEKT S.A.").weak());
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::CollapsingHeader::new("License").show(ui, |ui| {
                ui.add(egui::Label::new(LICENSE).wrap());
            });
            match third_party() {
                Ok(tp) => {
                    let os = current_os();
                    let list: Vec<&Crate> = tp.crates.iter().filter(|c| c.os.iter().any(|o| o == os)).collect();
                    egui::CollapsingHeader::new(format!("Third-party libraries in this build ({})", list.len())).show(ui, |ui| {
                        for c in list {
                            egui::CollapsingHeader::new(format!("{} {}  {}", c.name, c.version, c.license)).id_salt((&c.name, &c.version)).show(ui, |ui| {
                                ui.hyperlink(&c.url);
                                for &t in &c.texts {
                                    if let Some((file, text)) = tp.texts.get(t) {
                                        egui::CollapsingHeader::new(file).id_salt((&c.name, t)).show(ui, |ui| {
                                            ui.add(egui::Label::new(RichText::new(text).monospace().small()).wrap());
                                        });
                                    }
                                }
                                if c.texts.is_empty() {
                                    ui.label(RichText::new("The published crate ships no license file.").weak());
                                }
                            });
                        }
                    });
                }
                Err(e) => {
                    ui.colored_label(egui::Color32::from_rgb(229, 72, 77), format!("The library list could not be read: {e}"));
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_library_list_reads() {
        let tp = super::third_party().unwrap();
        assert!(tp.crates.iter().any(|c| c.name == "eframe"));
        assert!(tp.crates.iter().all(|c| c.texts.iter().all(|&t| t < tp.texts.len())));
    }
}
