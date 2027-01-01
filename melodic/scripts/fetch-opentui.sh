#!/usr/bin/env sh
# Download the native OpenTUI library that the Rust crate links against.
# Usage: scripts/fetch-opentui.sh
set -eu

VERSION="${OPENTUI_VERSION:-0.9.19}"
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
DEST="$ROOT/vendor/opentui-native"

case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    *)
        echo "fetch-opentui: unsupported operating system $(uname -s). Download opentui-native-v${VERSION} manually from https://github.com/anomalyco/opentui/releases/tag/v${VERSION} and extract it into vendor/opentui-native." >&2
        exit 1
        ;;
esac

case "$(uname -m)" in
    x86_64 | amd64) arch=x64 ;;
    arm64 | aarch64) arch=arm64 ;;
    *)
        echo "fetch-opentui: unsupported architecture $(uname -m). Download the archive for your platform from https://github.com/anomalyco/opentui/releases/tag/v${VERSION} and extract it into vendor/opentui-native." >&2
        exit 1
        ;;
esac

platform="${os}-${arch}"
archive="opentui-native-v${VERSION}-${platform}.zip"
url="https://github.com/anomalyco/opentui/releases/download/v${VERSION}/${archive}"

if ! command -v curl >/dev/null 2>&1; then
    echo "fetch-opentui: curl is required to download ${url}" >&2
    exit 1
fi
if ! command -v unzip >/dev/null 2>&1; then
    echo "fetch-opentui: unzip is required to extract ${archive}" >&2
    exit 1
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

echo "Downloading ${archive}..."
curl -fL --retry 3 --retry-delay 1 --silent --show-error -o "$tmp/$archive" "$url"
unzip -q "$tmp/$archive" -d "$tmp/native"

if [ ! -f "$tmp/native/opentui.h" ] || [ ! -f "$tmp/native/libopentui.a" ]; then
    echo "fetch-opentui: the archive did not contain the expected OpenTUI files" >&2
    exit 1
fi

rm -rf "$DEST"
mkdir -p "$(dirname -- "$DEST")"
mv "$tmp/native" "$DEST"
echo "OpenTUI ${VERSION} (${platform}) installed in ${DEST}"
