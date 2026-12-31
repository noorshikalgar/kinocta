#!/bin/bash
# Makes dist/: Kinocta.app with its video engine inside, and the disk image.
#   tools/pack-mac.sh
# Needs Homebrew's mpv, dylibbundler and librsvg, and Python.
# The app runs on the macOS of this computer and newer: Homebrew's libraries
# are made for it.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
arch="$(uname -m)"
app="$root/dist/Kinocta.app"
image="$root/dist/Kinocta-$version-macOS-$arch.dmg"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The folders of this computer, with its user name, stay out of the program.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"; rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
remap="--remap-path-prefix=$root=kinocta --remap-path-prefix=$cargo_home=cargo --remap-path-prefix=$rustup_home=rustup"
RUSTFLAGS="$remap" CFLAGS="-ffile-prefix-map=$cargo_home=cargo" \
  cargo build --release --locked --target-dir target/pack

rm -rf "$app" "$image"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
cp target/pack/release/kinocta "$app/Contents/MacOS/"
strip -x "$app/Contents/MacOS/kinocta"
if strings -a "$app/Contents/MacOS/kinocta" | grep -qF "$HOME/"; then
  echo "The program holds a folder of this computer: $HOME"; exit 1
fi

# The engine and everything it needs, so nobody has to install anything.
cp -L "$(brew --prefix mpv)/lib/libmpv.2.dylib" "$app/Contents/Frameworks/"
chmod u+w "$app/Contents/Frameworks/libmpv.2.dylib"
search=(); for d in "$(brew --prefix)"/opt/*/lib; do search+=(-s "$d"); done
dylibbundler -b -of -ns -x "$app/Contents/Frameworks/libmpv.2.dylib" -d "$app/Contents/Frameworks" \
  -p @loader_path/ "${search[@]}" < /dev/null > "$work/bundle.log" || { tail -30 "$work/bundle.log"; exit 1; }
install_name_tool -id @loader_path/libmpv.2.dylib "$app/Contents/Frameworks/libmpv.2.dylib" 2>/dev/null
# Every library is named by its place now. The search paths of dylibbundler are
# there more than once, and macOS opens no library like that.
for f in "$app"/Contents/Frameworks/*.dylib; do
  while path="$(otool -l "$f" | awk '/LC_RPATH/ {r=1} r && $1 == "path" {print $2; exit}')" && [ -n "$path" ]; do
    install_name_tool -delete_rpath "$path" "$f" 2>/dev/null
  done
done
if otool -L "$app"/Contents/Frameworks/*.dylib | grep -E '^\s+(/opt/|/usr/local/|@rpath)'; then
  echo "A library still points outside the app"; exit 1
fi

# The newest system any part asks for.
least="$(for f in "$app"/Contents/MacOS/* "$app"/Contents/Frameworks/*; do otool -l "$f"; done \
  | awk '/minos/ {print $2}' | sort -V | tail -1)"

set="$work/icon.iconset"; mkdir "$set"
for n in 16 32 128 256 512; do
  rsvg-convert -w $n -h $n assets/icon/icon.svg -o "$set/icon_${n}x$n.png"
  rsvg-convert -w $((n * 2)) -h $((n * 2)) assets/icon/icon.svg -o "$set/icon_${n}x$n@2x.png"
done
iconutil -c icns "$set" -o "$app/Contents/Resources/icon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Kinocta</string>
  <key>CFBundleDisplayName</key><string>Kinocta</string>
  <key>CFBundleIdentifier</key><string>io.github.noorshikalgar.kinocta</string>
  <key>CFBundleExecutable</key><string>kinocta</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$least</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Kinocta looks for your Jellyfin server on your network and plays from it.</string>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"

python3 tools/notices.py mac
cp dist/THIRD-PARTY.txt "$app/Contents/Resources/"

# Not from a developer known to Apple, but Apple's processors run nothing
# without any signature. From the inside out.
codesign --force --sign - "$app"/Contents/Frameworks/*.dylib 2>/dev/null
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
# The engine opens from inside the app.
/usr/bin/python3 -c 'import ctypes, sys; print("mpv client API", hex(ctypes.CDLL(sys.argv[1]).mpv_client_api_version()))' "$app/Contents/Frameworks/libmpv.2.dylib"

mkdir "$work/image"
cp -R "$app" "$work/image/"
ln -s /Applications "$work/image/Applications"
# Now and then macOS is still busy with the new files: then once more.
for try in 1 2 3 4 5; do
  hdiutil create -volname Kinocta -srcfolder "$work/image" -format ULMO -ov "$image" && break
  [ "$try" -lt 5 ] || { echo "The disk image could not be made"; exit 1; }
  sleep $((try * 5))
done
echo "macOS $least or newer, $arch"
du -sh "$app" "$image"
shasum -a 256 "$image"
