#!/bin/bash
# Builds a universal (Apple Silicon + Intel) "Project Nebula.app" and a .dmg into dist/.
set -e
cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin
mkdir -p dist; lipo -create -output dist/ProjectNebula target/aarch64-apple-darwin/release/ProjectNebula target/x86_64-apple-darwin/release/ProjectNebula
scripts/make-app.sh dist/ProjectNebula dist >/dev/null
STAGE=$(mktemp -d); cp -R "dist/Project Nebula.app" "$STAGE/"; ln -s /Applications "$STAGE/Applications"
rm -f "dist/Project-Nebula-mac.dmg"
hdiutil create -quiet -volname "Project Nebula" -srcfolder "$STAGE" -ov -format UDZO "dist/Project-Nebula-mac.dmg"
rm -rf "$STAGE" dist/ProjectNebula
echo "dist/Project-Nebula-mac.dmg"
