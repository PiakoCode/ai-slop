# img2ascii

用 Rust 编写的图片转 ASCII 字符画工具：保留原图配色，把每个字符当作一个“像素”，输出可以当壁纸的高清字符画。

原图：

![KasiaKarate 原图](docs/examples/kasia-karate-original.jpg)

转换后的 ASCII 字符画：

![KasiaKarate 转换示例](docs/examples/kasia-karate.png)

字符画由 2048×1152 的 `KasiaKarate.jpg` 生成：默认 1920×1080 画布、274×77 个字符、内置 JetBrains Mono 字体、`#232627` 背景。

高密度 + 提亮版本（639×180 字符，更接近原图观感）：

![KasiaKarate 高密度示例](docs/examples/kasia-karate-dense.png)

```bash
./target/release/img2ascii /path/to/KasiaKarate.jpg -o kasia-dense.png \
  --width 1920 --font-size 5 --brightness 0.18 --gamma 1.15 --contrast 1.05 --dither
```

## 快速开始

```bash
cd img2ASCII
cargo build --release

# 当前目录下生成 KasiaKarate_ascii.png（1920 像素宽）
./target/release/img2ascii /path/to/KasiaKarate.jpg

# 指定输出文件
./target/release/img2ascii /path/to/KasiaKarate.jpg -o kasia.png

# 终端里直接看彩色效果
./target/release/img2ascii /path/to/KasiaKarate.jpg --stdout --width 200
```

输出格式由 `-o` 的扩展名决定：`.png`、`.jpg`/`.jpeg`、`.webp`、`.svg`、`.txt`、`.ansi`。  
完整参数与示例见 [docs/USAGE.md](docs/USAGE.md)，实现原理见 [docs/ALGORITHM.md](docs/ALGORITHM.md)。

## 特性

- 保留原图颜色，逐单元格采样、上色
- 内置 JetBrains Mono 字体，也可加载任意 TTF/OTF 字体
- 支持 PNG / JPEG / WebP / SVG / 纯文本 / 24 位真彩色 ANSI
- 可调字符梯度、饱和度、对比度、亮度、gamma、反相、Floyd–Steinberg 抖动
- 支持透明输入与透明背景；可固定单色输出剪影
- `--width` / `--height` 按包围盒自适应字符网格，`--cols` 直接指定列数

## 文档

- [使用手册](docs/USAGE.md)
- [算法与实现](docs/ALGORITHM.md)

## 许可

- 本项目代码：[GNU 通用公共许可证第 3 版（GPL-3.0-only）](LICENSE) · Copyright (c) 2026 img2ascii contributors
- 内置字体 JetBrains Mono：[SIL Open Font License 1.1](assets/OFL.txt)
