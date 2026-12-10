#!/bin/sh
# Installs Librarian, or updates it to the newest release:
#
#   curl -fsSL https://raw.githubusercontent.com/kamalnrf/librarian/main/install.sh | sh
#
# On a Mac it puts Librarian.app in Applications. On Linux it installs the .deb where there is apt,
# and unpacks the AppImage into your home folder everywhere else. Either way the librarian command
# ends up on your PATH, and Claude Code and Amp, if you have them, are connected to the library.
set -eu

releases=https://github.com/kamalnrf/librarian/releases/latest/download

say() { printf '%s\n' "$*"; }
fail() { printf 'librarian: %s\n' "$*" >&2; exit 1; }
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

# Downloads a file from the release into $tmp and checks it against the release's SHA256SUMS.
fetch() {
	say "Downloading $1"
	curl -fL --progress-bar -o "$tmp/$1" "$releases/$1"
	[ -f "$tmp/SHA256SUMS" ] || curl -fsSL -o "$tmp/SHA256SUMS" "$releases/SHA256SUMS"
	want=$(awk -v name="$1" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
	if command -v sha256sum >/dev/null; then got=$(sha256sum "$tmp/$1"); else got=$(shasum -a 256 "$tmp/$1"); fi
	[ -n "$want" ] && [ "${got%% *}" = "$want" ] || fail "$1 didn't download intact. Run the installer again."
}

install_mac() {
	fetch "Librarian-macos-$arch.zip"
	ditto -xk "$tmp/Librarian-macos-$arch.zip" "$tmp"
	# Admin accounts can write to /Applications without a password; others get their own folder.
	apps=/Applications
	[ -w "$apps" ] || { apps="$HOME/Applications"; mkdir -p "$apps"; }
	app="$apps/Librarian.app"
	rm -rf "$app"
	mv "$tmp/Librarian.app" "$app"
	cli="$app/Contents/MacOS/librarian"
	bin=/usr/local/bin
	if [ "$(readlink "$bin/librarian" 2>/dev/null)" = "$cli" ]; then
		: # an update, so the command already leads to the app
	elif [ -w "$bin" ]; then
		ln -sf "$cli" "$bin/librarian"
	else
		say "Adding the librarian command to $bin, which may ask for your password"
		as_root mkdir -p "$bin"
		as_root ln -sf "$cli" "$bin/librarian"
	fi
}

install_linux() {
	if command -v apt-get >/dev/null; then
		fetch "Librarian-linux-$arch.deb"
		chmod -R a+rX "$tmp" # apt reads the file as its own unprivileged user
		say "Installing Librarian-linux-$arch.deb, which may ask for your password"
		as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "$tmp/Librarian-linux-$arch.deb" >/dev/null
		bin=/usr/bin
	else
		# Unpacked, the AppImage runs without FUSE, which not every distribution has.
		fetch "Librarian-linux-$arch.AppImage"
		chmod +x "$tmp/Librarian-linux-$arch.AppImage"
		(cd "$tmp" && "./Librarian-linux-$arch.AppImage" --appimage-extract >/dev/null)
		bin="$HOME/.local/bin"
		share="$HOME/.local/share"
		mkdir -p "$bin" "$share/applications"
		rm -rf "$share/librarian-app"
		mv "$tmp/squashfs-root" "$share/librarian-app"
		ln -sf "$share/librarian-app/usr/bin/librarian-app" "$bin/librarian-app"
		ln -sf "$share/librarian-app/usr/bin/librarian" "$bin/librarian"
		sed -e "s|^Exec=.*|Exec=$share/librarian-app/usr/bin/librarian-app|" \
			-e "s|^Icon=.*|Icon=$share/librarian-app/librarian.png|" \
			"$share/librarian-app/librarian.desktop" >"$share/applications/librarian.desktop"
	fi
	cli="$bin/librarian"
}

# Adds the library to an agent's MCP servers. An existing "librarian" entry is left as it is.
connect() {
	name=$1
	shift
	command -v "$1" >/dev/null || return 0
	if out=$("$@" </dev/null 2>&1); then
		agents="$agents, $name"
	else
		case $out in
		*"already exists"*) agents="$agents, $name" ;;
		*) say "Couldn't connect $name: $out" ;;
		esac
	fi
}

main() {
	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp"' EXIT
	os=$(uname -s)
	case "$(uname -m)" in
	arm64 | aarch64) arch=arm64 ;;
	x86_64 | amd64) arch=x64 ;;
	*) fail "There is no Librarian for $(uname -m) yet." ;;
	esac
	# A shell running under Rosetta reports x86_64 on Apple silicon.
	[ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] && arch=arm64
	running=$(pgrep -x librarian-app 2>/dev/null || true)
	case "$os" in
	Darwin) install_mac ;;
	Linux) install_linux ;;
	*) fail "This installer is for macOS and Linux. Get Librarian for Windows from https://github.com/kamalnrf/librarian/releases" ;;
	esac

	agents=""
	connect "Claude Code" claude mcp add --scope user librarian -- "$cli" mcp
	connect Amp amp mcp add librarian -- "$cli" mcp

	say ""
	say "$("$cli" --version | sed 's/^librarian/Librarian/') is installed."
	if [ -n "$running" ]; then
		say "Quit Librarian and open it again to use the new version."
	elif [ "$os" = Darwin ]; then
		say "Opening it now."
		open "$app"
	else
		say "Open Librarian from your apps, or run librarian-app."
	fi
	case ":$PATH:" in
	*":$bin:"*) say "Try the command: librarian status" ;;
	*) say "Add $bin to your PATH to use the librarian command." ;;
	esac
	if [ -n "$agents" ]; then
		say "Connected to your library: ${agents#, }."
	else
		say "Connect an agent with: claude mcp add --scope user librarian -- librarian mcp"
	fi
}

main "$@"
