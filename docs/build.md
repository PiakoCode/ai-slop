# 构建 Linux x86_64 版

使用 Rust 1.89 以上、Cargo、C 链接器、pkg-config 和 dav1d 开发库。当前版本已在 Rust 1.96 与 dav1d 1.5.5 环境构建。

从 [OpenTUI 0.9.19 发布页](https://github.com/anomalyco/opentui/releases/tag/v0.9.19) 取得 `opentui-native-v0.9.19-linux-x64.zip`。将压缩包解压到本项目的 `.build-deps/native/`，确保该目录直接包含 `opentui.h`、`libopentui.a` 和许可文件。也可以通过 `OPENTUI_LIB_DIR` 指向已有的同版本原生库目录。Rust 绑定构建时会校验头文件版本。

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo run --release -- --double --rtl ./漫画.cbz
sh scripts/build-linux.sh
```

发布脚本将二进制文件、dav1d 动态库、使用说明和许可文件打包到 `dist/`，同时生成 SHA-256 校验文件。若系统将 dav1d 许可存放在其他位置，请用 `DAV1D_LICENSE` 指向对应文件。程序通过相对于可执行文件的 `lib/` 加载 dav1d。
