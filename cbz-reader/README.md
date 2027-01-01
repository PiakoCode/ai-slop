# 折页 · CBZ Reader

折页是一款用 Rust 和 OpenTUI 编写的 Linux 终端漫画阅读器，支持 CBZ、ZIP 和图片目录。可以在书架中浏览文件，切换单页或双页、从左到右或从右到左阅读，并自动保存阅读进度。

## 快速开始

将 Linux x86_64 便携版解压到同一目录，保留可执行文件旁的 `lib/`，然后在终端运行：

```sh
./cbz-reader --browse ~/Comics
./cbz-reader --double --rtl "./漫画.cbz"
```

按空格翻到下一页，按 `?` 查看快捷键。阅读小字时，建议使用支持 Kitty 图像协议的终端。

- [使用说明](docs/usage.md)
- [从源码构建](docs/build.md)
