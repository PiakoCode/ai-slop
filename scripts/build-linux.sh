#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname -sm)" != "Linux x86_64" ]; then
    echo "此发布脚本适用于 Linux x86_64" >&2
    exit 1
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
name="cbz-reader-$version-linux-x64"
native=${OPENTUI_LIB_DIR:-"$PWD/.build-deps/native"}
if [ ! -f "$native/libopentui.a" ]; then
    echo "未找到 OpenTUI 静态库，请按 docs/build.md 准备依赖" >&2
    exit 1
fi
cargo build --locked --release --bin cbz-reader
binary="${CARGO_TARGET_DIR:-target}/release/cbz-reader"
mkdir -p dist
stage=$(mktemp -d "$PWD/dist/.build-XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
app="$stage/$name"
mkdir -p "$app/lib" "$app/docs" "$app/licenses/opentui"
install -m755 "$binary" "$app/cbz-reader"
cp docs/usage.md "$app/docs/"
cp "$native"/LICENSE* "$native"/AUTHORS* "$native"/PATENTS* "$native"/FFMPEG-SOURCE.md "$app/licenses/opentui/"
dav1d=$(ldd "$binary" | awk '/libdav1d\.so/ {print $3;exit}')
cp -L "$dav1d" "$app/lib/$(basename "$dav1d")"
cp "${DAV1D_LICENSE:-/usr/share/licenses/dav1d/COPYING}" "$app/licenses/dav1d.txt"
"$app/cbz-reader" --version
tar -C "$stage" -czf "$stage/$name.tar.gz" "$name"
if [ -e "dist/$name" ]; then mv "dist/$name" "$stage/previous"; fi
mv "$app" "$stage/$name.tar.gz" dist/
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "dist/$name.tar.gz"
