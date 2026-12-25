# 算法与实现

本文说明 `img2ascii` 从一张图片到最终字符画的完整流程，以及代码模块的划分。

## 1. 处理管线

```
输入图片
  │  解码为 RGBA8（GIF/APNG 取第一帧）
  ▼
预乘 alpha 的 Lanczos3 重采样
  │  得到 cols × rows 的字符网格：每格一个 RGBA 采样
  ▼
计算亮度并做影调调整
  │  luma × alpha → contrast → brightness → gamma → invert
  ▼
字符量化（可选 Floyd–Steinberg 抖动）
  │  level → 梯度下标 → 字符；同时保留/变换采样颜色
  ▼
AsciiArt { cols, rows, cells: Vec<{ ch, fg }> }
  ├─ 栅格：GlyphAtlas + 逐像素 alpha 混合 → RgbaImage → PNG/JPEG/WebP
  ├─ SVG：逐字符 <text> 定位
  └─ 文本 / ANSI：按行拼接，裁剪行尾空格
```

对应模块：

| 模块 | 职责 |
| --- | --- |
| `src/cli.rs` | clap 参数定义与范围校验 |
| `src/color.rs` | RGBA 类型、CSS 风格颜色解析、source-over 混合 |
| `src/convert.rs` | 重采样、亮度映射、字符量化、抖动、纯文本/ANSI 序列化 |
| `src/render.rs` | 字体加载、字形图集、栅格画布渲染、SVG 生成 |
| `src/output.rs` | PNG/JPEG/WebP 与文本文件编码 |
| `src/lib.rs` | 输出格式判定、网格尺寸求解、整体流程编排 |
| `src/main.rs` | 命令行入口与错误输出 |

## 2. 重采样：每个字符格一个采样

字符格的数量（例如 274×77）通常远小于原图分辨率。`convert::sample_image` 负责把原图缩到字符网格大小。

### 2.1 预乘 alpha

直接对 straight-alpha RGBA 做插值会在透明边界产生黑边或亮边：透明像素的 RGB 可能是任意值，却仍参与加权。这里先把颜色乘以 alpha：

```
R' = R × A / 255
G' = G × A / 255
B' = B × A / 255
```

对 `R' G' B' A` 做缩放后，再除以 alpha 还原为直色。这样：

- 透明区域保持空白，不会因为背景色而生成字符；
- 半透明边缘只按覆盖率着色，和画布背景合成时没有色晕；
- 输出完全透明像素时，画布对应位置保持背景或透明。

### 2.2 缩放滤波器

使用 `image` crate 的 Lanczos3 重采样。相比最近邻和双线性，它能保留细线、发丝、高光点等小结构；每个字符格是覆盖约 `原图宽 / 列数` 像素的加权平均，而不是只取一个点，因此不会产生严重锯齿或闪烁噪点。

### 2.3 字符网格的宽高比

等宽字符的单元格不是正方形。默认 12 px 字号对应约 7×14 px 的单元格，宽高比 1:2。因此字符网格的列数、行数满足：

```
列数 / 行数 = (原图宽 / 原图高) × (行高 / 单元格宽)
行数 = round(列数 × 原图高 / 原图宽 × 单元格宽 / 行高)
```

重采样目标直接设为 `cols × rows`，相当于把画面在水平方向按单元格密度压缩、垂直方向按字符密度压缩，成品因此不会显得“被拉长”。

## 3. 亮度与影调

字符选择使用 gamma 编码 sRGB 上的 Rec.709 luma：

```
luma = (0.2126 R + 0.7152 G + 0.0722 B) / 255
```

再乘源覆盖率 `alpha`，然后按固定顺序调整：

```
level = luma × alpha
level = (level - 0.5) × contrast + 0.5
level = level + brightness
level = clamp(level, 0, 1)
level = level ^ (1 / gamma)      // gamma > 1 提亮
level = 1 - level                // 仅 --invert
```

顺序固定后，参数组合可预测。例如反相放在最后，因此 `--invert --gamma 2` 会先提亮、再反相。

亮度只决定字符疏密；字色独立处理：

- 默认：使用重采样得到的原图颜色，可按 `--saturation` 调整饱和度；
- `--foreground`：统一使用指定颜色，透明度乘以单元格覆盖率。

饱和度调整保持 luma 不变：

```
C' = luma + (C - luma) × saturation
```

## 4. 字符量化

### 4.1 直接量化

字符梯度 `charset[0..N]` 从最密（最亮）排到最疏（最暗），默认：

```
0:@  1:%  2:#  3:*  4:+  5:=  6:-  7::  8:.  9:' '
```

映射公式：

```
index = clamp(floor((1 - level) × N + ε), 0, N - 1)
```

- `level = 1.0` → `0` → `@`
- `level = 0.5` → `N/2` 附近 → `=` / `+`
- `level < 0.1` → `9` → 空格

字符 `' '` 不绘制，单元格保持画布背景。若自定义梯度末尾没有空格，则最暗的可见字符会被用于低亮度区域。完全透明（alpha ≤ 4）的单元格无论梯度如何都强制为空格。

### 4.2 Floyd–Steinberg 抖动

开启 `--dither` 时，每个字符不再对应一个连续亮度区间，而是被量化到该字符区间中点：

```
quantized(index) = 1 - (index + 0.5) / N
error = clamp(level + carried_error, 0, 1) - quantized(index)
```

误差按经典权重扩散：

```
        当前  7/16
3/16   5/16  1/16
```

实现只保留当前行和下一行两个 `f64` 缓冲区（长度 `cols + 2`，两端留空避免边界判断），逐行滚动交换。透明单元格不接收也不传播误差，避免透明度边界出现抖动噪点。

直接量化（默认）与抖动都只改变字符选择，字色不变。

## 5. 栅格渲染

### 5.1 字形图集

字体通过 `fontdue` 解析。启动时只为梯度中的非空字符各光栅化一次，保存覆盖度位图 `u8`、宽高和 `ymin`。空格跳过。

- 若字体没有某个字符的字形（`lookup_glyph_index == 0`），栅格模式直接报错并指出字符；SVG/文本模式不经过字形图集，不受此限制。
- 字形按 `font-size` 光栅化，但绘制位置由字符单元格决定，而不是依赖字体自身的 advance：
  - 水平：`left = cell_left + floor((cell_width - glyph_width) / 2)`
  - 垂直：`baseline = round(font_size + (line_height - font_size × 14/12) / 2)`，`top = cell_top + baseline - (ymin + glyph_height)`

这样默认 12 px 字体在 14 px 行高里基线位于单元格顶部下方 12 px，和参考图一致；改大行高时多出的行距上下均分。字形宽度与单元格宽度不一致时也始终居中，不会累积水平漂移。

### 5.2 合成

画布是一张 `RgbaImage`，初始填充背景色（可为透明或半透明）。逐单元格把字形位图的覆盖度 `coverage` 乘到字色 alpha 上，然后做 source-over 合成：

```
src_a = coverage × fg_a
out_a = src_a + dst_a × (1 - src_a)
out_rgb = (fg_rgb × src_a + dst_rgb × dst_a × (1 - src_a)) / out_a
```

背景和字色都不透明时走快速路径：`out = fg × coverage + dst × (1 - coverage)`。相邻字符格的位图若有轻微重叠，逐像素合成仍能正确处理。

最后按扩展名编码：

- PNG：`PngEncoder`，RGBA8，`CompressionType::Best` + 自适应滤波；
- JPEG：先去掉 alpha 得到 RGB8，再用指定 quality 编码；
- WebP：`WebPEncoder::new_lossless`（纯 Rust 编码器只提供无损模式）。

## 6. SVG 渲染

SVG 不嵌入字体，也不使用单行 `<text>` 字符串排版，而是为每个非空字符输出一个独立元素：

```xml
<text x="居中x" y="基线y" text-anchor="middle" fill="#rrggbb">@</text>
```

- `x = margin + (col + 0.5) × cell_width`
- `y = margin + row × line_height + baseline`
- 半透明字色写成 `fill-opacity`
- 背景为不透明矩形；透明时不输出矩形；半透明时附带 `fill-opacity`
- `<style>` 中声明等宽字体回退栈
- `<`、`>`、`&`、引号等做 XML 转义

因为每个字符有绝对坐标，查看器即使没有 JetBrains Mono、回退到其他等宽字体，字符位置和整体布局也不会漂移；只有字形轮廓会随字体变化。

## 7. 文本与 ANSI

- 纯文本：逐行拼接字符，去掉行尾空格，保留行首空格以维持形状。每行以 `\n` 结尾，包括空行。
- ANSI：逐行输出，跳过行尾空白；仅在颜色变化时发出 `\x1b[38;2;r;g;bm`，行尾若有字符则补 `\x1b[0m`。空白格不打断当前颜色状态，因此不会产生多余转义序列。
- ANSI 无法表示 alpha，半透明字色按 alpha 向黑色缩放。
- stdout 的格式判定：TTY 且未设置 `NO_COLOR` → ANSI；否则纯文本。显式 `.ansi` / `.ans` 文件始终为 ANSI。

## 8. 复杂度与资源控制

设源图像素数为 `P`，字符格数为 `C`，画布像素数为 `Q`：

- 预乘与还原：`O(P)`
- 重采样：约 `O(P)`（Lanczos 固定半径）
- 字符量化与抖动：`O(C)`
- 字形光栅化：与梯度长度成正比（只做一次）
- 栅格合成：`O(C × 字形位图面积)`，典型 12 px 字体下约 30–80 像素/字符
- 峰值内存：输入图像 + 预乘图像 + 输出画布，均为 RGBA8

为避免异常参数耗尽内存，程序在渲染前检查：

- 画布单边不超过 32768 px；
- 画布总像素不超过 6400 万；
- 字符网格不超过 200 万格；
- 文本输出不超过 2000 万格。

普通 1920×1080 输出在 release 构建下通常不到 1 秒（包含 PNG 压缩）。

## 9. 测试策略

- 单元测试覆盖颜色解析/合成、梯度边界、透明度、抖动、影调、文本/ANSI 输出、字形图集缺失、栅格尺寸与颜色、SVG 转义。
- 集成测试直接运行编译出的二进制，覆盖默认输出命名、尺寸包围盒、纯文本、ANSI、SVG、JPEG/WebP 回读、透明输入不产生背景字符、错误输入退出码等端到端行为。
