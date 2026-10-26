#!/bin/sh
# ./build.sh   MDViewer.app, for the machine it runs on. Open it, or: open -a MDViewer notes.md
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=11.0 # LSMinimumSystemVersion in Info.plist

cargo build --release
app=MDViewer.app/Contents
mkdir -p $app/MacOS $app/Resources
rm -f $app/MacOS/mdviewer # a running copy keeps the file it was started from
cp target/release/mdviewer $app/MacOS/
cp Info.plist $app/
cp assets/MDViewer.icns $app/Resources/
codesign --force --sign - MDViewer.app
