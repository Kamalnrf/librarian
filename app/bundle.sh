#!/bin/sh
# Builds Librarian.app, with the `librarian` command inside it for the terminal and for agents.
# Pass --dev for a quicker, slower-running build.
set -e
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"
if [ "$1" = "--dev" ]; then
	cargo build -p librarian -p librarian-app
	built="$target/debug"
else
	cargo build --release -p librarian -p librarian-app
	built="$target/release"
fi
app="$target/Librarian.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp app/Info.plist "$app/Contents/Info.plist"
cp "$built/librarian-app" "$built/librarian" "$app/Contents/MacOS/"
# Signed for this Mac only. Another Mac will ask before opening it until it is signed with a
# Developer ID and notarized.
codesign --force --sign - "$app/Contents/MacOS/librarian"
codesign --force --sign - "$app"
echo "$app"
