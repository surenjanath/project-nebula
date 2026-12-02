#!/bin/zsh
# Local build: builds "Project Nebula.app" and installs it to ~/Applications (with a Desktop shortcut).
# The page files are built into the app and unpacked into ~/.graphify/galaxy on start; your graph data is never touched.
set -e
cd "${0:A:h}"
cargo build --release
mkdir -p ~/.graphify/galaxy
rsync -a web/ ~/.graphify/galaxy/
cp scripts/make-galaxy.py ~/.graphify/ && { [ -f scripts/refresh-all.sh ] && cp scripts/refresh-all.sh ~/.graphify/ && chmod +x ~/.graphify/refresh-all.sh || true; }
scripts/make-app.sh target/release/ProjectNebula target >/dev/null
APP="target/Project Nebula.app"
mkdir -p ~/Applications; rm -rf ~/Applications/"Project Nebula.app"; cp -R "$APP" ~/Applications/
ln -sfn ~/Applications/"Project Nebula.app" ~/Desktop/"Project Nebula.app"
touch ~/Applications/"Project Nebula.app"; /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f ~/Applications/"Project Nebula.app" 2>/dev/null || true
echo "installed ~/Applications/Project Nebula.app"
