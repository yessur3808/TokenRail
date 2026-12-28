#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked
arch=$(dpkg --print-architecture)
version=$(target/release/tokenrail --version | cut -d' ' -f2)
stage=$(mktemp -d)
trap 'rm -r "$stage"' EXIT
mkdir -p "$stage/DEBIAN" "$stage/usr/share/tokenrail/icons" dist
install -Dm755 target/release/tokenrail "$stage/usr/bin/tokenrail"
install -m644 linux/rail.py linux/desktop.py "$stage/usr/share/tokenrail/"
install -m644 icons/*.svg icons/orb.png icons/orb-light.png icons/traces.json icons/colors.json icons/LICENSE "$stage/usr/share/tokenrail/icons/"
install -Dm644 icons/TokenRail.svg "$stage/usr/share/icons/hicolor/scalable/apps/tokenrail.svg"
install -Dm644 linux/tokenrail.desktop "$stage/usr/share/applications/tokenrail.desktop"
cat > "$stage/DEBIAN/control" <<META
Package: tokenrail
Version: $version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: TokenRail <yessur3808@users.noreply.github.com>
Homepage: https://yessur3808.github.io/TokenRail/
Depends: libc6 (>= 2.39), libgcc-s1, python3, python3-gi, python3-gi-cairo, python3-xlib, gir1.2-gtk-3.0, librsvg2-common, sqlite3
Description: Desktop AI token usage and budget tracker
 A compact GTK panel and Rust command line tools for recording
 local coding agent activity and tracking costs.
META
dpkg-deb --build --root-owner-group "$stage" "dist/TokenRail-ubuntu-$arch.deb"
