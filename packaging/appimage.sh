#!/bin/sh
# Packs the program in a single file that runs on most Linux distributions.
# Usage: appimage.sh BINARY OUTPUT
set -eu

binary=$1
output=$2
here=$(dirname "$0")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

app=$work/app
install -Dm755 "$binary" "$app/usr/bin/rewind-rs"
install -Dm644 "$here/../LICENSE" "$app/usr/share/doc/rewind-rs/LICENSE"
install -m644 "$here/rewind-rs.desktop" "$here/rewind-rs.svg" "$app"
ln -s usr/bin/rewind-rs "$app/AppRun"
ln -s rewind-rs.svg "$app/.DirIcon"

# The part that mounts the rest and starts it. The version is fixed and checked.
curl -fsSL --retry 3 -o "$work/runtime" \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $work/runtime" | sha256sum -c -

mksquashfs "$app" "$work/image" -root-owned -noappend -comp zstd -quiet
cat "$work/runtime" "$work/image" > "$output"
chmod +x "$output"
