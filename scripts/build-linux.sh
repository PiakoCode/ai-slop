#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$(node -p 'process.platform + "-" + process.arch')" != linux-x64 ]; then
  echo "请使用 Linux x86_64 环境构建" >&2
  exit 1
fi

name="cbz-reader-$(node -p 'require("./package.json").version')-linux-x64"
mkdir -p dist
stage=$(mktemp -d "$PWD/dist/.build-XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
app="$stage/$name"
mkdir -p "$app/runtime" "$app/docs"
node_path=$(node -p 'process.execPath')
cp "$node_path" "$app/runtime/node"
cp "$(dirname "$node_path")/../LICENSE" "$app/runtime/LICENSE"
cp package.json package-lock.json "$app/"
npm ci --prefix "$app" --omit=dev --ignore-scripts --no-audit --no-fund --prefer-offline
node_modules/.bin/tsc -p tsconfig.build.json --outDir "$app/lib"
sed -i 's/npm start -- /cbz-reader /' "$app/lib/main.js"
sed -e '3c在终端浏览本地漫画。此 Linux x86_64 版本自带 Node.js，解压后在应用目录中运行。' \
    -e 's/npm start --/\.\/cbz-reader/g' -e 's/npm start/\.\/cbz-reader/g' \
    -e '/^## 验证/,$d' docs/usage.md > "$app/docs/usage.md"
printf '%s\n' '{"type":"module","private":true}' > "$app/package.json"
rm "$app/package-lock.json"
cat > "$app/cbz-reader" <<'LAUNCHER'
#!/bin/sh
set -eu
root=$(dirname "$(readlink -f "$0")")
exec "$root/runtime/node" --disable-warning=ExperimentalWarning "$root/lib/main.js" "$@"
LAUNCHER
chmod +x "$app/cbz-reader"
"$app/cbz-reader" --help
tar -C "$stage" -czf "$stage/$name.tar.gz" "$name"
if [ -e "dist/$name" ]; then mv "dist/$name" "$stage/previous"; fi
mv "$app" "$stage/$name.tar.gz" dist/
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "dist/$name.tar.gz"
