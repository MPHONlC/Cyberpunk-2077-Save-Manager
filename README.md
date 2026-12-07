# Cyberpunk 2077 Save Manager

Backs up, stores, cleans and restores Cyberpunk 2077 saves, and moves mods out of the game folder so the game starts without them. Desktop app for Linux, the Steam Deck, Windows and macOS.

## Key features

- Finds the save folders on its own: Steam (Proton on Linux and the Steam Deck), Heroic, Lutris, Bottles, Wine prefixes, Windows Saved Games and OneDrive, and macOS. Settings takes any other folder.
- Lists every save with its screenshot, level, Street Cred, attributes, life path, body type, difficulty, play time, tracked quest, DLC and game version. Search, pick a character, hide save types, sort by any column. Ctrl-click and Shift-click pick several.
- Shows the modded tag. Red: the game marks the save as modded. Orange: the menus show it clean, but sav.dat still has the modded flag, so the next save made from it gets tagged again. Green: clean. Grey: a save from before the flag existed.
- Clean modded tag clears `isModded` in the metadata and the flag in sav.dat, for one save, the picked saves or every tagged save. The save is backed up first.
- Edit stats changes V's Level, Street Cred, the five attributes, the five skills (Solo, Shinobi, Engineer, Netrunner, Headhunter) and the unspent attribute, perk and relic points, within the game's ranges. It writes both places the game keeps each number (V's development record and V's stat values) and the level and attributes in the metadata. The save is backed up first.
- Edit gear has four tabs. Eddies sets the money V carries. Inventory and stash lists V's items and the stash, changes stack counts, moves items between them, removes items and adds new stackable ones (ammo, crafting parts, consumables, junk). Cyberware shows each body area's slots, installs a piece V owns, uninstalls one, and adds new pieces. Garage locks and unlocks the player vehicles from the game's vehicle list. All changes go into sav.dat in one write, after a backup.
- Back up, Store (moves the save out of the game's folder, so the game no longer lists it), Copy to and Delete (moves it to the Trash). The Stored, Backups and Trash pages put saves back; restoring a backup backs up what is there first.
- Clean up keeps the newest saves of each character for the save types you pick (by default the newest 10 autosaves and quicksaves together) and moves the rest to storage. You see the list and can untick saves first.
- Nicknames for characters, kept in the app; nothing is written into the saves.
- The Mods page groups the game folder into mods: RED4ext, Cyber Engine Tweaks and redscript, RED4ext plugins, CET mods, archive mods (with their .xl files), REDmod mods, redscripts, TweakXL tweaks, input files and bin/x64 plugins. Move out puts them in a folder of your choice so the game starts without them, Move back returns them, and Delete removes them.
- On Steam the app reads Steam's own file lists for the base game, Phantom Liberty and REDmod, so any other file in the game folder counts as a mod. Missing or changed game files are listed with the steps for Steam's Verify. GOG and Epic installs use a built-in list of game 2.5 files.
- Finds the `_MOD_REMOVER_BACKUPS` folders another mod remover leaves in the game folder. It puts back the game files in them that match Steam's copy byte for byte and copies the mods back. It never changes those folders.
- Leaves logs, shader caches, crash reports, DLSS backups and other tools' files alone.
- Writes a line to `log.txt` for every change. Cleaning and moving wait until the game is closed.
- System, Dark and Light themes.

## Requirements

- Linux x86_64 with glibc 2.35 or newer, Windows 10 or newer (64-bit), or macOS (built on a Mac with `rust/build.sh macos`).
- Cyberpunk 2077 on PC: Steam, GOG or Epic.

## VirusTotal scans

- [Windows: cp2077-save-manager.exe](https://www.virustotal.com/gui/file/559b33a814e1692df3714163a99bad1933c85e0551cffe7b6832b8c7ec6a21c5)
- [Linux: Cyberpunk-2077-Save-Manager-x86_64.AppImage](https://www.virustotal.com/gui/file/df94e2773096ccf6ed8a8e2101f017c5569744d89c1e3c6d75764fc8ce878259)

## Use

Start `Cyberpunk-2077-Save-Manager-x86_64.AppImage`, `cp2077-save-manager` or `cp2077-save-manager.exe`. The window has five pages.

- **Saves:** the save folder the app found, with Rescan and Open folder. Pick a save to see its details and its buttons on the right. Double-click opens its folder. Delete moves the picked saves to the Trash.
- **Stored:** saves moved out with Store or Clean up. Restore moves them back into the save folder.
- **Backups:** copies made by Back up and before every clean, stats or gear edit, or restore, with the reason. Restore copies one back over the save it came from.
- **Trash:** deleted saves. Restore moves them back; Delete for good and Empty the Trash remove them.
- **Mods:** the game folder, its mods, the mods you moved out and the files the app leaves alone.

Settings has the theme, extra save and game folders, the storage folders and the Clean up numbers. About shows LICENSE.md and every Rust crate in the build with its license.

## Where things go

| What | Where |
|---|---|
| Backups, Trash, stored saves, settings, nicknames, log | `Documents/Cyberpunk 2077 Save Manager` (`Backups`, `Trash`, `Stored saves`, `settings.txt`, `names.txt`, `log.txt`) |
| Mods you move out | `_mods_moved_out` in the game folder, with `moved.txt`; Settings can pick another folder |

Each backup, stored or deleted save sits in a folder named after the date, the reason and the save, with `from.txt` holding the folder it came from.

## Save folders the app looks in

| System | Folder |
|---|---|
| Windows | `%USERPROFILE%\Saved Games\CD Projekt Red\Cyberpunk 2077`, and the same under OneDrive |
| Linux, Steam Deck | `steamapps/compatdata/1091500/pfx/drive_c/users/steamuser/Saved Games/CD Projekt Red/Cyberpunk 2077` in every Steam library, and the same in the prefix of any game you added to Steam yourself |
| Heroic, Lutris, Bottles, Wine | `drive_c/users/<user>/Saved Games/CD Projekt Red/Cyberpunk 2077` in each prefix |
| macOS | `~/Library/Application Support/CD Projekt Red/Cyberpunk 2077`, the same inside App Store containers, and `~/Documents/CD Projekt Red/Cyberpunk 2077`. Not tested on a Mac. |

## Build

From `rust/`: `./build.sh binary`, `./build.sh appimage`, `./build.sh windows` or, on a Mac, `./build.sh macos`. `packaging/third_party.py` writes `assets/third_party.json` and `THIRD-PARTY-LICENSES.md` after a dependency changes.

## Limits

- Cleaning rewrites only the part of sav.dat that holds the flag. That part is packed again with a simpler compressor, so the file grows a little (18 KB on a 4 MB save). Before writing, the app reads the new file back and compares every byte with the old one.
- While mods are installed, the game tags new saves again.
- Cleaned saves were checked by reading them back, not by loading them in the game.
- Edit stats works on saves from game 2.5 on (save version 277). Older saves keep their stats in another layout, and the window says so instead of showing numbers.
- A changed level, Street Cred or skill starts again at 0 progress toward its next level. Raising Level adds no points; set them in the same window.
- A point count of 0 is not stored in the save, so raising it from 0 adds the number to V's record and repacks the rest of sav.dat (about 8 KB larger on a 4 MB save). Every other part of the file reads back byte for byte.
- Edited saves were checked by reading them back with this app and with a separate decoder, not by loading them in the game.
- Edit gear needs REDmod for item and vehicle names and for adding items. Without it the lists show record numbers, and only eddies, counts, uninstalls and locks work.
- Items V has equipped, items the wardrobe or hotkeys point at, quest items, items the game keeps for itself (V's head models, holstered fists) and items from mods can't be removed or moved. Uninstall a piece first, then remove it.
- New items get no saved stats, so the game builds them fresh when the save loads. Installed cyberware has to fit V's capacity and meet its requirements; the game takes off what doesn't when it loads the save.
- Edited gear was checked by reading the save back with this app and with a separate decoder, not by loading it in the game.
- The app sees a running game on Linux only. On Windows and macOS, close the game before cleaning, editing, moving or deleting.
- Without Steam's file lists (GOG, Epic, or a Steam depot list that is missing), only files in known mod folders count as mods, and missing game files are not listed.

Copyright &#169; 2026 @APHONlC. All rights reserved. See LICENSE.md
