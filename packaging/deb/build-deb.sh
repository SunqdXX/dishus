#!/bin/bash
# build-deb.sh [OUTDIR]: dishus_<version>_<arch>.deb from target/release, with dpkg-deb only.
#
# Build the binaries first (cargo build --release -p dishus-daemon -p dishus-cli) on the OLDEST
# distro the .deb is for: they need that distro's glibc or newer (CI builds on Ubuntu 24.04, so
# Ubuntu 24.04+ and Debian 13+). DEB_MAINTAINER sets the Maintainer field.
set -euo pipefail
cd "$(dirname "$0")/../.."
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ver=${ver%.0} # release numbers are 0.32, 0.69, … (crate version 0.32.0)
arch=$(dpkg --print-architecture)
out=${1:-target/deb}
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT

install -Dm755 target/release/dishus-daemon "$root/usr/bin/dishus-daemon"
install -Dm755 target/release/dishus "$root/usr/bin/dishus"
install -Dm755 packaging/hyprland/dishus-share-picker "$root/usr/bin/dishus-share-picker"
install -Dm644 packaging/systemd/dishus.service "$root/usr/lib/systemd/user/dishus.service"
# not active until `dishus setup-input` copies it to /etc (see the rule's comment for why)
install -Dm644 packaging/udev/70-dishus-uinput.rules "$root/usr/share/dishus/70-dishus-uinput.rules"
doc="$root/usr/share/doc/dishus"
install -Dm644 README.md "$doc/README.md"
install -Dm644 docs/SECURITY.md "$doc/SECURITY.md"
install -Dm644 THIRD-PARTY.md "$doc/THIRD-PARTY.md"
cat > "$doc/copyright" <<COPY
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: DiShus
Source: https://github.com/SunqdXX/dishus

Files: *
Copyright: DiShus contributors
License: MIT or Apache-2.0
 The full texts are in the source repository (LICENSE-MIT, LICENSE-APACHE) and, on Debian
 systems, Apache-2.0 is in /usr/share/common-licenses/Apache-2.0.
COPY

glibc=$(objdump -T target/release/dishus-daemon target/release/dishus | grep -oE 'GLIBC_[0-9.]+' |
  sed 's/GLIBC_//' | sort -Vu | tail -1)
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CTRL
Package: dishus
Version: $ver
Architecture: $arch
Maintainer: ${DEB_MAINTAINER:-DiShus contributors <dishus@invalid>}
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libglib2.0-0t64 | libglib2.0-0, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-bad, gstreamer1.0-pipewire, pipewire, xdg-desktop-portal
Recommends: gstreamer1.0-plugins-ugly
Suggests: gstreamer1.0-plugins-good, xdg-desktop-portal-gnome | xdg-desktop-portal-kde | xdg-desktop-portal-hyprland
Section: net
Priority: optional
Homepage: https://github.com/SunqdXX/dishus
Description: control this Linux PC from your Android phone
 Screen, sound, keyboard and mouse, peer-to-peer and end-to-end encrypted (iroh/QUIC).
 After installing, as your normal user:
   systemctl --user enable --now dishus
   dishus setup-input   (once: lets the phone type and click; asks before sudo)
   dishus pair          (shows the QR code for the DiShus Android app)
CTRL
mkdir -p "$out"
deb="$out/dishus_${ver}_${arch}.deb"
dpkg-deb --root-owner-group --build "$root" "$deb" >/dev/null
echo "$deb"
