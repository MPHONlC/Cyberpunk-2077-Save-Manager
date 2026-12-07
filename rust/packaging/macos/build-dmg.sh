#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$HERE"
BIN=cp2077-save-manager
TARGET="${CARGO_TARGET_DIR:-$HERE/target}"
VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
rustup target add x86_64-apple-darwin aarch64-apple-darwin >/dev/null 2>&1 || true
cargo build --release --target x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin
APP="$TARGET/Cyberpunk 2077 Save Manager.app"
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/$BIN" \
    "$TARGET/x86_64-apple-darwin/release/$BIN" "$TARGET/aarch64-apple-darwin/release/$BIN"
mkdir -p "$TARGET/icon.iconset"
for s in 16 32 128 256 512; do
    sips -z $s $s "packaging/$BIN.png" --out "$TARGET/icon.iconset/icon_${s}x${s}.png" >/dev/null
done
iconutil -c icns "$TARGET/icon.iconset" -o "$APP/Contents/Resources/$BIN.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Cyberpunk 2077 Save Manager</string>
  <key>CFBundleExecutable</key><string>$BIN</string>
  <key>CFBundleIconFile</key><string>$BIN</string>
  <key>CFBundleIdentifier</key><string>io.github.mphonlc.CP2077SaveManager</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
cp ../LICENSE.md ../AGENTS.md ../README.md THIRD-PARTY-LICENSES.md "$APP/Contents/Resources/"
mkdir -p dist
hdiutil create -volname "Cyberpunk 2077 Save Manager" -srcfolder "$APP" -ov -format UDZO "dist/Cyberpunk-2077-Save-Manager.dmg"
echo "-> dist/Cyberpunk-2077-Save-Manager.dmg"
