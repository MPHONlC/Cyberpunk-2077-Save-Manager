#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE"
BIN=cp2077-save-manager
OUT="$HERE/dist"
TARGET="${CARGO_TARGET_DIR:-$HERE/target}"
RS=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo$RS--remap-path-prefix=$HERE=/build$RS--remap-path-prefix=$TARGET=/target"
GLIBC="${GLIBC:-2.35}"
BUILT="$TARGET/release/$BIN"
mkdir -p "$OUT" "$TARGET"

usage() {
    echo "Usage: $(basename "$0") [binary|appimage|windows|macos]"
    echo "  binary    plain Linux executable (glibc $GLIBC or newer with cargo-zigbuild, else this machine's glibc)"
    echo "  appimage  single-file app that runs on most Linux distros and the Steam Deck"
    echo "  windows   cp2077-save-manager.exe (cargo-zigbuild or mingw-w64 on Linux, or cargo on Windows)"
    echo "  macos     Cyberpunk 2077 Save Manager.app in a .dmg (must run on macOS)"
}

build_binary() {
    if command -v cargo-zigbuild >/dev/null; then
        cargo zigbuild --release --target "x86_64-unknown-linux-gnu.$GLIBC"
        BUILT="$TARGET/x86_64-unknown-linux-gnu/release/$BIN"
    else
        echo "cargo-zigbuild not found: building against this machine's glibc ($(ldd --version | head -1 | awk '{print $NF}'))."
        cargo build --release
    fi
    cp "$BUILT" "$OUT/$BIN-linux-x64"
    echo "-> $OUT/$BIN-linux-x64"
}

build_appimage() {
    build_binary
    local AD="$TARGET/AppDir"
    rm -rf "$AD"; mkdir -p "$AD/usr/bin" "$AD/usr/share/doc/$BIN"
    cp "$BUILT" "$AD/usr/bin/$BIN"
    cp "packaging/$BIN.desktop" "$AD/$BIN.desktop"
    cp "packaging/$BIN.png" "$AD/$BIN.png"
    ln -sf "usr/bin/$BIN" "$AD/AppRun"
    cp ../LICENSE.md ../AGENTS.md ../README.md THIRD-PARTY-LICENSES.md "$AD/usr/share/doc/$BIN/"
    local tool="${APPIMAGETOOL:-}"
    [ -n "$tool" ] || tool="$(command -v appimagetool || true)"
    [ -n "$tool" ] || { echo "appimagetool not found: set APPIMAGETOOL or put it on the PATH"; return 1; }
    local repro=(--mksquashfs-opt -all-time --mksquashfs-opt 0 --mksquashfs-opt -mkfs-time --mksquashfs-opt 0 --mksquashfs-opt -root-time --mksquashfs-opt 0)
    local comp=(--mksquashfs-opt -noI --mksquashfs-opt -noD --mksquashfs-opt -noF --mksquashfs-opt -noX)
    mk() {
        SOURCE_DATE_EPOCH=0 ARCH=x86_64 "$tool" --appimage-extract-and-run "$@" "$AD" "$OUT/Cyberpunk-2077-Save-Manager-x86_64.AppImage" \
            || SOURCE_DATE_EPOCH=0 ARCH=x86_64 "$tool" "$@" "$AD" "$OUT/Cyberpunk-2077-Save-Manager-x86_64.AppImage"
    }
    mk "${comp[@]}" "${repro[@]}" || mk "${comp[@]}"
    echo "-> $OUT/Cyberpunk-2077-Save-Manager-x86_64.AppImage"
}

build_windows() {
    local target=x86_64-pc-windows-gnu
    if [ "${OS:-}" = Windows_NT ]; then
        cargo build --release
        cp "$TARGET/release/$BIN.exe" "$OUT/$BIN.exe"
    else
        rustup target add "$target" >/dev/null 2>&1 || true
        if command -v cargo-zigbuild >/dev/null; then
            cargo zigbuild --release --target "$target"
        elif command -v x86_64-w64-mingw32-gcc >/dev/null; then
            cargo build --release --target "$target"
        else
            echo "cargo-zigbuild or mingw-w64 not found: install one, or build on Windows"
            return 1
        fi
        cp "$TARGET/$target/release/$BIN.exe" "$OUT/$BIN.exe"
    fi
    echo "-> $OUT/$BIN.exe"
}

build_macos() {
    [ "$(uname)" = Darwin ] || { echo "the .dmg must be built on macOS: run 'bash rust/build.sh macos' there"; return 1; }
    bash packaging/macos/build-dmg.sh
}

case "${1:-}" in
    binary) build_binary ;;
    appimage) build_appimage ;;
    windows) build_windows ;;
    macos) build_macos ;;
    *) usage ;;
esac
