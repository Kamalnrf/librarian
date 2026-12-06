#!/bin/sh
# Builds Librarian for Linux as an AppImage and a .deb, in target/dist. Run on the Linux machine
# and architecture to build for. Needs dpkg-deb, and curl to fetch appimagetool the first time.
set -e
cd "$(dirname "$0")/../.."
target="${CARGO_TARGET_DIR:-target}"
cargo build --release -p librarian -p librarian-app
built="$target/release"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case "$(uname -m)" in
	x86_64) arch=x64 deb=amd64 tool=x86_64 ;;
	aarch64) arch=arm64 deb=arm64 tool=aarch64 ;;
	*) echo "No Linux package for $(uname -m)"; exit 1 ;;
esac
dist="$target/dist"
work="$target/linux-bundle"
rm -rf "$work"
mkdir -p "$dist" "$work"

# The AppImage: one file that runs on its own.
app="$work/Librarian.AppDir"
mkdir -p "$app/usr/bin"
cp "$built/librarian-app" "$built/librarian" "$app/usr/bin/"
cp app/linux/librarian.desktop "$app/"
cp app/icon/librarian.png "$app/librarian.png"
printf '#!/bin/sh\nexec "$(dirname "$(readlink -f "$0")")/usr/bin/librarian-app" "$@"\n' > "$app/AppRun"
chmod +x "$app/AppRun"
appimagetool="$target/appimagetool-$tool.AppImage"
if [ ! -x "$appimagetool" ]; then
	curl -sSfL -o "$appimagetool" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$tool.AppImage"
	chmod +x "$appimagetool"
fi
# appimagetool is an AppImage itself; unpacking it first means it runs without FUSE.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$tool "$appimagetool" --no-appstream "$app" "$dist/Librarian-linux-$arch.AppImage"

# The .deb: installs both commands and puts Librarian in the desktop's app list.
pkg="$work/deb"
mkdir -p "$pkg/DEBIAN" "$pkg/usr/bin" "$pkg/usr/share/applications" "$pkg/usr/share/icons/hicolor/512x512/apps"
cp "$built/librarian-app" "$built/librarian" "$pkg/usr/bin/"
cp app/linux/librarian.desktop "$pkg/usr/share/applications/"
cp app/icon/librarian.png "$pkg/usr/share/icons/hicolor/512x512/apps/"
cat > "$pkg/DEBIAN/control" <<EOF
Package: librarian
Version: $version
Architecture: $deb
Maintainer: Kamal <kamalnrf@users.noreply.github.com>
Depends: libc6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libvulkan1
Recommends: libwayland-client0, xdg-utils
Description: A file library you and your agents share, on a machine you own
 Librarian keeps every version of every file, with who added it, and gives
 agents the same access you have through a command line and MCP.
EOF
dpkg-deb --root-owner-group --build "$pkg" "$dist/Librarian-linux-$arch.deb" >/dev/null
ls -la "$dist"
