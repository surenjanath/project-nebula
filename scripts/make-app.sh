#!/bin/bash
# Wraps a ProjectNebula binary into "Project Nebula.app".  Usage: scripts/make-app.sh <binary> <output dir>
set -e
BIN="$1"; OUT="$2"; cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
APP="$OUT/Project Nebula.app"; rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/ProjectNebula"
cp assets/Nebula.icns "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
 <key>CFBundleName</key><string>Project Nebula</string>
 <key>CFBundleDisplayName</key><string>Project Nebula</string>
 <key>CFBundleIdentifier</key><string>com.surenjanath.projectnebula</string>
 <key>CFBundleExecutable</key><string>ProjectNebula</string>
 <key>CFBundleIconFile</key><string>Nebula</string>
 <key>CFBundlePackageType</key><string>APPL</string>
 <key>CFBundleShortVersionString</key><string>$VER</string>
 <key>CFBundleVersion</key><string>$VER</string>
 <key>LSMinimumSystemVersion</key><string>12.0</string>
 <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
 <key>NSHighResolutionCapable</key><true/>
 <key>LSUIElement</key><true/>
 <key>NSHumanReadableCopyright</key><string>Surenjanath Systems</string>
</dict></plist>
PL
codesign --force --deep -s - "$APP"
echo "$APP"
