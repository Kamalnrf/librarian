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
# With CARGO_BUILD_TARGET set, such as x86_64-apple-darwin, cargo puts the build under its name.
[ -n "$CARGO_BUILD_TARGET" ] && built="$target/$CARGO_BUILD_TARGET/${built##*/}"
app="$target/Librarian.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp app/Info.plist "$app/Contents/Info.plist"
# The app shows the version in Cargo.toml.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
# The icon: macOS 26 and later draw it from Assets.car, earlier ones from Librarian.icns. Without
# Assets.car, macOS 26 puts the small sizes in a grey tile. Assets.car is compiled from
# Librarian.icon, on a Mac with Xcode 26 or later:
#   xcrun actool app/icon/Librarian.icon --compile app/icon --app-icon Librarian --platform macosx \
#     --target-device mac --minimum-deployment-target 11.0 --include-all-app-icons \
#     --enable-on-demand-resources NO --development-region en --output-partial-info-plist /dev/null
# It also writes a Librarian.icns there; put back the one in git, which has a simpler drawing
# for 16 and 32 px.
cp app/icon/Assets.car app/icon/Librarian.icns "$app/Contents/Resources/"
cp "$built/librarian-app" "$built/librarian" "$app/Contents/MacOS/"
# Signed for this Mac only. Another Mac will ask before opening it until it is signed with a
# Developer ID and notarized.
codesign --force --sign - "$app/Contents/MacOS/librarian"
codesign --force --sign - "$app"
echo "$app"
