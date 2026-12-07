#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about;
mod cyberware;
mod files;
mod garage;
mod gear;
mod gui;
mod inventory;
mod locate;
mod lz4;
mod meta;
mod mods;
mod savefile;
mod saves;
mod settings;
mod stats;
mod steam;
mod store;
mod tree;
mod tweaks;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("cp2077-save-manager {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("cp2077-save-manager {}\nManages Cyberpunk 2077 saves and mods. Run it without options to open the window.\n  --version  print the version\n  --help     print this text", env!("CARGO_PKG_VERSION"));
        return;
    }
    gui::run();
}
