# img2ascii 使用手册

## 1. 功能概览

`img2ascii` 把位图转换成由字符组成的图像。每个字符单元格从原图对应区域采样亮度来决定字符，并从原图采样颜色来决定字色，因此既能看出轮廓和明暗，也保留原图配色。

支持的输入：

- PNG、JPEG、WebP、GIF、BMP、TIFF、ICO、PNM、TGA、QOI
- 动图（GIF/APNG/WebP 动画）只取第一帧
- 带透明通道的图片按透明度保留空白区域

支持的输出（由 `-o` 扩展名或 stdout 决定）：

| 扩展名 | 输出 | 说明 |
| --- | --- | --- |
| `.png`（默认） | RGBA PNG | 无损，支持透明背景，默认 1920 px 宽 |
| `.jpg` / `.jpeg` | RGB JPEG | 可调质量，透明区域会被压平 |
| `.webp` | RGBA WebP | 无损 WebP，支持透明 |
| `.svg` | SVG 矢量图 | 每个字符单独定位，不依赖查看器字体度量 |
| `.txt` / `.text` | 纯文本 | 每行一个字符行，去掉行尾空格 |
| `.ansi` / `.ans` | 24 位真彩色 ANSI 文本 | 适合 `cat`、`less -R` 或写入终端记录 |

## 2. 安装与构建

需要 Rust 1.88 或更新版本。

```bash
cd img2ASCII
cargo build --release
# 二进制：target/release/img2ascii
```

也可以直接安装到 Cargo 的 bin 目录：

```bash
cargo install --path .
```

下文用 `img2ascii` 指代 `target/release/img2ascii`。

## 3. 快速开始

```bash
# 1) 默认：在当前目录生成 KasiaKarate_ascii.png（1920 px 宽）
img2ascii KasiaKarate.jpg

# 2) 指定输出文件
img2ascii KasiaKarate.jpg -o kasia.png

# 3) 生成示例同款 1920×1080、274×77 字符图
img2ascii KasiaKarate.jpg -o kasia.png --width 1920

# 4) 在终端直接查看彩色效果
img2ascii KasiaKarate.jpg --stdout --width 200

# 5) 导出纯文本，120 列宽
img2ascii KasiaKarate.jpg -o kasia.txt --width 120

# 6) 导出 SVG（字号变大时字符格同步变大）
img2ascii KasiaKarate.jpg -o kasia.svg --font-size 16
```

成功写入文件后，会在 stderr 打印一行摘要，例如：

```
Wrote kasia.png (1920x1080 px, 274x77 characters)
```

加 `--quiet` 可关闭这行提示。

## 4. 尺寸与字符网格

### 4.1 图片 / SVG 输出

默认字符格：

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| 字体大小 | 12 px | `--font-size` |
| 单元格宽度 | 7 px | `--cell-width`，默认 `round(font_size × 7 / 12)` |
| 行高 | 14 px | `--line-height`，默认 `round(font_size × 14 / 12)` |
| 边距 | 1 px | `--margin`，四边各留 1 px |
| 画布宽度 | 1920 px | `--width` |

字符格的宽高比约为 1:2，正好对应等宽字体在屏幕上的视觉比例。字符网格保持原图宽高比：

```
行数 = round(列数 × 原图高 / 原图宽 × 单元格宽 / 行高)
```

默认 1920 px 宽时，16:9 图片会得到：

```
列数 = floor((1920 - 2×1) / 7) = 274
行数 = round(274 × 9/16 × 7/14) = 77
画布 = (274×7 + 2) × (77×14 + 2) = 1920 × 1080
```

尺寸参数的优先级和规则：

- `--cols N`：直接固定列数，行数按比例计算；不能与 `--width`、`--height` 同用。
- `--width W`：按像素宽度计算能放下的最大列数。
- `--height H`：按像素高度计算最大行数，再反推列数。
- `--width W --height H`：当作包围盒，取宽高限制中更紧的一个，成品不会超出包围盒。
- 因为字符格是整数像素，成品尺寸可能比给定的 `--width` / `--height` 略小。例如 `--width 1280` 默认得到 182 列，实际画布宽度是 `182×7 + 2 = 1276` px。
- 没有任何尺寸参数时按 1920 px 宽处理。

### 4.2 文本 / ANSI 输出

文本没有像素画布，`--width` 和 `--cols` 都表示“列数”，两者不能同时使用：

- 未指定时默认 120 列。
- 输出到终端（`--stdout` 或 `-o -`）且 stdout 是 TTY 时，自动使用终端宽度减 1（限制在 20–400 列）。
- 行数按终端字符约 1:2 的宽高比计算：`round(列数 × 原图高 / 原图宽 × 0.5)`。
- 文本模式不支持 `--height`。
- 文本 / ANSI 模式不使用 `--font`、`--font-size`、`--cell-width`、`--line-height`、`--margin`、`--background`、`--quality`。

## 5. 字符梯度（--charset）

`--charset` 是**从最密到最疏**排列的字符序列，默认：

```
@%#*+=-:. 
```

注意最后有一个空格，用来表示空白单元格。亮度到字符的映射：

```
字符下标 = floor((1 - 亮度) × 字符数)，限制在 0..字符数-1
```

- 亮度 1.0（最亮）→ `@`
- 亮度 0.5 → `=`
- 亮度低于约 0.1 → 空格
- 完全透明的像素无论使用什么梯度都输出空格

如果不给末尾留空格，最暗的单元格会使用梯度里最疏的可见字符。例如：

```bash
# 剪影/模板效果：所有不透明单元格都画 '@'
img2ascii logo.png -o logo_silhouette.png --charset '@' --foreground white --background black

# 自定义 10 级渐变（末尾含一个空格）
img2ascii photo.jpg -o custom.png --charset '@#%xo;:,. '
```

Shell 中请用引号包住带空格的梯度。非 ASCII 字符（如盲文、块字符）也可用于文本/SVG 输出；用于栅格图片时需要所选字体包含这些字形，否则会报错并提示缺失字符。

## 6. 颜色与影调

### 6.1 颜色

默认每个字符的颜色来自原图对应单元格的采样色。`--saturation` 只调整字色饱和度，不影响字符选择：

- `1.0`：保持原色（默认）
- `0.0`：字色变灰，相当于灰度字符画
- `1.2`：更鲜艳，适合偏灰的原图

`--foreground` 用固定颜色替代采样色，常用于单色剪影、纯白字符或统一品牌色：

```bash
img2ascii photo.jpg -o mono.png --foreground '#ffffff'
img2ascii photo.jpg -o cyan.png --foreground cyan --background '#0b1020'
```

颜色写法：

- `#rgb`、`#rgba`、`#rrggbb`、`#rrggbbaa`
- 可以省略 `#`：`232627`
- 名称：`transparent` / `none`、`black`、`white`、`red`、`green`、`lime`、`blue`、`yellow`、`cyan` / `aqua`、`magenta` / `fuchsia`、`gray` / `grey`、`orange`

`--background` 默认为 `#232627`（与示例一致的深灰蓝）。设为 `transparent` 时 PNG/WebP/SVG 背景透明；半透明颜色也可以，例如 `#1e1e1ecc`。JPEG 不支持透明，透明区域会按背景 RGB 压平。

### 6.2 亮度

字符选择基于 Rec.709 luma（对 sRGB 分量加权）：

```
luma = 0.2126×R + 0.7152×G + 0.0722×B
```

再乘以源像素覆盖率（透明区域会更淡）。之后依次应用：

1. `--contrast`：围绕 0.5 拉伸或压缩对比度，默认 1.0
2. `--brightness`：加性亮度偏移，范围 -1.0 到 1.0，默认 0
3. `--gamma`：`level = level^(1/gamma)`。大于 1 提亮暗部，小于 1 压暗，默认 1.0
4. `--invert`：反转亮度，深色区域变成密集字符

原图偏暗时，可以这样提亮：

```bash
img2ascii dark.jpg -o bright.png --gamma 1.7 --brightness 0.08 --contrast 1.1 --saturation 1.15
```

### 6.3 抖动

`--dither` 在字符等级之间启用 Floyd–Steinberg 误差扩散。它会让中间调用相邻的两种字符交错排列，在字符级数较少时得到更平滑的渐变；代价是画面出现颗粒纹理，而且压缩后的 PNG 会稍大。

```bash
img2ascii portrait.jpg -o dithered.png --cols 220 --dither
```

## 7. 字体与 SVG

内置字体为 JetBrains Mono Regular 2.304（SIL OFL 1.1，见 `assets/OFL.txt`），无需系统安装字体即可得到一致结果。

```bash
# 使用系统字体（路径以实际安装位置为准）
img2ascii photo.jpg -o art.png \
  --font /usr/share/fonts/TTF/DejaVuSansMono.ttf \
  --font-size 12

# 字体集合（.ttc）可指定面索引
img2ascii photo.jpg -o art.png --font /path/to/fonts.ttc --font-index 2
```

- 若所选字体不包含梯度中的某个非空字符，会报错并指出缺失的字符；请换字体或换 `--charset`。
- SVG 输出不读取 `--font`；它在 SVG 内写入字体族回退列表，并按单元格中心用 `text-anchor="middle"` 定位每个字符。因此在没有 JetBrains Mono 的机器上打开，字形会回退到其他等宽字体，位置和颜色仍然正确。
- 修改 `--font-size` 时，未显式指定的单元格宽度和行高会按比例自动缩放。

## 8. 标准输出与 ANSI

- `--stdout` 或 `-o -`：写到标准输出，不生成文件。
- stdout 是终端时输出 24 位真彩色 ANSI（`\x1b[38;2;r;g;bm`），行尾重置颜色。
- stdout 被管道/重定向时自动输出纯文本；设置了 `NO_COLOR` 环境变量时也输出纯文本。
- 需要强制保存彩色文本时，使用 `.ansi` / `.ans` 扩展名；需要纯文本文件时使用 `.txt`。
- ANSI 文本无法表达透明度，半透明字符会按 alpha 向黑色压暗。
- 空白单元格不会输出颜色转义序列，行尾空格会省略。

```bash
# 管道得到纯文本
img2ascii photo.jpg --stdout --width 100 > photo.txt

# 保存 ANSI 彩色文本
img2ascii photo.jpg -o photo.ansi --width 160
less -R photo.ansi
```

## 9. 参数速查

| 参数 | 默认 | 说明 |
| --- | --- | --- |
| `<INPUT>` | 必填 | 输入图片路径 |
| `-o, --output <PATH>` | `<名>_ascii.png` | 输出路径；`-` 表示 stdout；扩展名决定格式 |
| `--stdout` | 关 | 输出到 stdout（与 `-o` 互斥） |
| `-w, --width <N>` | 图片 1920 / 文本 120 | 图片/SVG 为像素宽；文本/ANSI 为列数 |
| `--height <N>` | 按比例 | 图片/SVG 的像素高；与 `--width` 同用为包围盒 |
| `-c, --cols <N>` | 按宽度或比例 | 字符列数；与 `--width`、`--height` 互斥 |
| `-m, --margin <PX>` | `1` | 图片/SVG 四边留白像素 |
| `--background <COLOR>` | `#232627` | 画布背景色，可设为 `transparent` |
| `--foreground <COLOR>` | 原图采样 | 固定字符颜色 |
| `--charset <RAMP>` | `@%#*+=-:. ` | 从密到疏的字符梯度（末尾空格表示空白） |
| `--saturation <F>` | `1.0` | 字色饱和度倍率，0–4 |
| `--contrast <F>` | `1.0` | 亮度对比度，0–4 |
| `--brightness <F>` | `0.0` | 亮度偏移，-1–1 |
| `--gamma <F>` | `1.0` | 亮度 gamma，0.1–5，大于 1 提亮 |
| `--invert` | 关 | 反转明暗 |
| `--dither` | 关 | Floyd–Steinberg 抖动 |
| `--font <PATH>` | 内置 JetBrains Mono | 栅格输出使用的 TTF/OTF 字体 |
| `--font-index <N>` | `0` | 字体集合中的面索引 |
| `--font-size <PX>` | `12` | 字体像素大小，4–512 |
| `--cell-width <PX>` | `round(size×7/12)` | 单元宽，1–512 |
| `--line-height <PX>` | `round(size×14/12)` | 行高，1–512 |
| `-q, --quality <1-100>` | `92` | JPEG 质量 |
| `--quiet` | 关 | 不打印写文件确认信息 |

## 10. 更多示例

```bash
# 更鲜艳的 2560 px 壁纸
img2ascii wallpaper.jpg -o wallpaper_2k.png --width 2560 --saturation 1.2

# 固定分辨率附近的包围盒
img2ascii art.jpg -o art_1080.png --width 1920 --height 1080

# 竖图做手机壁纸
img2ascii phone.jpg -o phone.png --width 1170 --saturation 1.1

# 透明背景 PNG，用于叠加到其他壁纸上
img2ascii sticker.png -o sticker_ascii.png --background transparent --width 1600

# 白字、深色背景、反相的单色海报
img2ascii photo.jpg -o poster.png --foreground '#f2efe9' --background '#111315' \
  --invert --contrast 1.2 --width 2400

# 灰度字符画（字符本身仍是采样灰度色）
img2ascii photo.jpg -o gray.png --saturation 0

# 用大字号减少列数、让每个字符更明显
img2ascii photo.jpg -o coarse.png --width 1280 --font-size 20
```

## 11. 限制与说明

- 动图只取第一帧；本工具不生成动画 GIF/视频。
- 不读取 ICC 色彩配置，假设输入是 sRGB；广色域图片可能与专业软件显示略有差异。
- SVG 中文字依赖查看器安装的等宽字体；像素级精确还原请用 PNG/WebP。
- 为了防误用内存，画布单边上限 32768 px、总像素上限 6400 万、字符网格上限 200 万格；超限会给出明确错误。
- 默认输出名 `<原文件名>_ascii.png` 写在**当前工作目录**，不是输入文件所在目录；同名文件会被覆盖，重要文件请用 `-o` 指定。
- 退出码：`0` 成功；`1` 运行时错误（读图、参数校验、写入等）；`2` 命令行语法错误（由 clap 返回）。
