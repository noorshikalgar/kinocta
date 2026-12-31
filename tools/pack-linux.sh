#!/bin/bash
# Makes dist/kinocta_<version>_<arch>.deb, for the Debian or Ubuntu of this
# computer and newer.
#   tools/pack-linux.sh
# Needs dpkg-dev, librsvg2-bin and Python. README.md lists what the build needs.
set -euo pipefail
umask 022
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
arch="$(dpkg --print-architecture)"
deb="$root/dist/kinocta_${version}_$arch.deb"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The folders of this computer, with its user name, stay out of the program.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"; rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
remap="--remap-path-prefix=$root=kinocta --remap-path-prefix=$cargo_home=cargo --remap-path-prefix=$rustup_home=rustup"
RUSTFLAGS="$remap" CFLAGS="-ffile-prefix-map=$cargo_home=cargo" \
  cargo build --release --locked --target-dir target/pack

tree="$work/tree"
install -Dsm755 target/pack/release/kinocta "$tree/usr/bin/kinocta"
if strings -a "$tree/usr/bin/kinocta" | grep -qF "$HOME/"; then
  echo "The program holds a folder of this computer: $HOME"; exit 1
fi
install -Dm644 assets/icon/icon.svg "$tree/usr/share/icons/hicolor/scalable/apps/kinocta.svg"
for n in 48 128 256; do
  mkdir -p "$tree/usr/share/icons/hicolor/${n}x$n/apps"
  rsvg-convert -w $n -h $n assets/icon/icon.svg -o "$tree/usr/share/icons/hicolor/${n}x$n/apps/kinocta.png"
done
mkdir -p "$tree/usr/share/applications"
cat > "$tree/usr/share/applications/kinocta.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Kinocta
GenericName=Jellyfin player
Comment=Play films and shows from your own Jellyfin server
Exec=kinocta
Icon=kinocta
Categories=AudioVideo;Video;Player;
Keywords=jellyfin;film;movie;series;
StartupWMClass=kinocta
DESKTOP
python3 tools/notices.py linux
install -Dm644 dist/THIRD-PARTY.txt "$tree/usr/share/doc/kinocta/copyright"

# What the program itself is linked with, and what it opens while it runs.
mkdir "$work/debian"
printf 'Source: kinocta\n\nPackage: kinocta\nArchitecture: any\n' > "$work/debian/control"
linked="$(cd "$work" && dpkg-shlibdeps -O "$tree/usr/bin/kinocta" | sed 's/^shlibs:Depends=//')"
mkdir "$tree/DEBIAN"
cat > "$tree/DEBIAN/control" <<CONTROL
Package: kinocta
Version: $version
Architecture: $arch
Maintainer: Kinocta <noreply@github.com>
Installed-Size: $(du -sk "$tree/usr" | cut -f1)
Depends: $linked, libmpv2, libegl1, libvulkan1, libwayland-client0
Recommends: mesa-vulkan-drivers | vulkan-icd, gnome-keyring | kwalletmanager
Section: video
Priority: optional
Homepage: https://github.com/noorshikalgar/kinocta
Description: Fast Jellyfin player
 Kinocta plays films and shows from your own Jellyfin server.
CONTROL
dpkg-deb --root-owner-group -Zxz --build "$tree" "$deb"
dpkg-deb -f "$deb" Depends
ls -lh "$deb"
sha256sum "$deb"
