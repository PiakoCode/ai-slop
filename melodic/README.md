# melodic

用 **Rust** + **OpenTUI** 构建的终端音乐播放器：播放交给 mpv，启动时先快速显示文件名列表、后台补全标签并在界面展示歌曲列表；画面右侧中央展示大幅专辑封面，下方是控制栏；同时通过 MPRIS2 接入桌面媒体控制，并记住音量、播放模式、侧栏状态和上次播放位置。

```text


 ╭────────────────────────────────────────────────────────────────────────────────────────────────╮
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                               ♫                                                │
 │                                                                                                │
 │                                          NO COVER ART                                          │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │                                                                                                │
 │ ╭────────────────────────────────────────────────────────────────────────────────────────────╮ │
 │ │  ■ Nothing playing                                           SHUFFLE  OFF    REPEAT  OFF   │ │
 │ │  00:00 ─────────────────────────────────────────────────────── --:--  VOL ████████░░  80%  │ │
 │ │  tab list  enter play  space pause  n/p next  s shuffle  r repeat  ? help  q quit          │ │
 │ ╰────────────────────────────────────────────────────────────────────────────────────────────╯ │
 │                                                                                                │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────╯


```

## 界面

整体保留适度的边框，但不给每个元素都套框：

- **外框**：一个圆角边框包住整个界面，内侧留出一圈均匀的间距。
- **左侧歌曲列表（启动时自动显示）**：启动后左侧直接显示接近整屏高度的圆角边框 `Library` 侧栏，内含搜索行、曲目列表（每行带封面缩略图）与曲目计数（若上次退出时收起，则按记忆保持隐藏）；按 `Tab` / `Esc` 可收起，隐藏后按 `Tab` 或 `/` 重新展开，此时右侧区域铺满整个外框。
- **右侧 now-playing 列**：上方是居中的大幅封面舞台（内嵌封面优先，其次文件夹封面），四周保留留白（左右各 4 列；高度 ≥ 30 时上下各 4 行，24–29 时上下各 2 行，更矮时上下各 1 行）；当侧栏展开且宽度超过终端宽度的 2/5 时，封面自动忽略留白以使用完整舞台空间。窗口 resize 的布局变更做了 120 ms 防抖且只在数值变化时写入布局属性，避免拖动窗口时反复重排/重传图片导致闪烁；封面保持原图方角；没有封面时显示 `♫ / NO COVER ART` 纯文字占位。下方是与该列等宽的底部控制栏。
- **底部控制栏**：一个圆角边框面板，三行内容——曲目标题与随机/循环徽标（标题和状态图标使用当前封面的主体色）、进度条与音量（进度条和音量条都支持鼠标点击和拖动）、按键提示（出错时第三行显示错误信息）。
- **帮助浮层与小终端提示**：纯文字居中，不加边框。

可见的边框只有三处：外框、歌曲列表侧栏（仅展开时）和底部控制栏；封面不画额外边框、也不做圆角裁切；占位文字、帮助浮层无边框。

展开歌曲列表后（每首歌左侧是对应封面的完整缩略图，两行布局：标题/时长 + 歌手）：

```text


 ╭────────────────────────────────────────────────────────────────────────────────────────────────╮
 │                                                                                                │
 │ ╭─ Library ──────────────────────────╮                                                         │
 │ │  / Search music…                   │                                                         │
 │ │ ▜▄▄▄ Neon Skyline            00:08 │                                                         │
 │ │ ▐▝▙▀ M83                           │                                                         │
 │ │ ▜▄▄▄ Afterglow               00:09 │                                                         │
 │ │ ▐▝▙▀ The Midnight                  │                                                         │
 │ │ ▜▄▄▄ Glass Waves             00:10 │                                                         │
 │ │ ▐▝▙▀ Aurora                        │                                                         │
 │ │ ▀▀▀▛ One More Dawn           00:07 │                            ♫                            │
 │ │ ▀▙▄▌ M83                           │                                                         │
 │ │                                    │                      NO COVER ART                       │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │                                                         │
 │ │                                    │ ╭─────────────────────────────────────────────────────╮ │
 │ │                                    │ │  ■ Nothing playing    SHUFFLE  OFF    REPEAT  OFF   │ │
 │ │                                    │ │  00:00 ──────────────── --:--  VOL ████████░░  80%  │ │
 │ │ 4 tracks                           │ │  tab list  space pause  n/p next  ? help  q quit    │ │
 │ ╰────────────────────────────────────╯ ╰─────────────────────────────────────────────────────╯ │
 │                                                                                                │
 ╰────────────────────────────────────────────────────────────────────────────────────────────────╯


```

### 单色样式

- 不使用任何自定义主题色：只使用终端默认前景色、默认背景色，以及 ANSI `bright black`（dim）表示次要文字与边框；应用主题设为 `Theme::terminal()`。
- 选中行与激活的 `SHUFFLE` / `REPEAT` 徽标使用终端 **反显（reverse）属性**，在深色、浅色终端里都自动保持对比度。
- 有颜色的内容只有封面/缩略图图片本身，以及从当前封面主体色派生的控制栏标题颜色；其余控件不附带任何强调色。

## 特性

- **克制的边框 + 单色界面**：只保留外框、侧栏（展开时）和控制栏三处圆角边框；不定义主题色，只用终端默认色、dim 与反显。
- **递归扫描**：支持单个文件或文件夹；跳过隐藏文件/目录与符号链接；按路径自然排序（`track2` 在 `track10` 前）。
- **标签读取**：通过 [lofty](https://crates.io/crates/lofty) 读取标题、歌手、专辑、曲目号、时长与内嵌封面；无标签时从文件名推断标题。
- **封面主体色标题**：控制栏的曲目标题（含状态图标）使用当前封面的主体色，并自动调整到在深色/浅色终端上都清晰可读的亮度；无封面时回退为默认前景色。
- **进度条鼠标控制**：在控制栏进度条上左键点击或按住拖动即可跳转进度，暂停状态下同样可用。
- **音量条鼠标控制**：在控制栏音量条上左键点击或按住拖动即可设置音量（0–100%，拖出范围会夹紧）；静音时点击会取消静音。
- **专辑封面**：优先使用内嵌 Front Cover；没有时在当前目录及上级目录查找 `cover` / `folder` / `front` / `album` / `albumart` / `album_art` / `thumb`（jpg/jpeg/png/webp/gif）。按需加载，通过 OpenTUI `ImageView` 显示（Kitty / Sixel，自动回退到 Unicode 半块）。
- **列表完整封面缩略图**：每一行左侧用真正的 `ImageView` 显示该曲目的完整封面（4 列 × 2 行，保持比例、不裁剪）；非方形封面先合成到正方形透明画布中央（上下或左右自适应留白），保证在缩略图区上下左右都居中。支持 Kitty/Sixel 的终端直接显示图片，其余终端回退为半块字符。无封面的曲目显示暗色 `♪`。
- **MPRIS2 服务**：注册为 `org.mpris.MediaPlayer2.melodic`；`playerctl`、桌面媒体控件、媒体键、状态栏小组件都能读取元数据、封面 URL、进度并控制播放。
- **后台启动扫描**：进入界面时立即用文件名占位列表显示曲库，标签/时长/歌手/专辑/封面来源在后台线程读取完成后一次性补全，期间界面保持响应；扫描完成会保留当前曲目、筛选与选中位置。
- **实时搜索**：展开侧栏并聚焦搜索框；按标题、歌手、专辑、格式、文件名匹配；空格分隔多个关键词时要求全部命中。每个曲目预生成小写搜索索引；曲库超过 128 首时输入做 70 ms 防抖，小曲库保持即时过滤。
- **完整播放控制**：播放/暂停/停止、上一首/下一首、快进/快退 5 秒、音量、静音、随机播放、循环模式（关闭/全部/单曲）。
- **自动切歌**：一首播完自动下一首；单曲循环自动重播当前曲；列表播完且循环关闭时停止。
- **随机播放不重复**：使用洗牌袋（shuffle bag），一轮内每首只播一次；支持后退历史。
- **鼠标**：侧栏展开时，左键点击曲目直接播放；在列表上滚轮移动选择（每格 1 项，100 ms 冷却节流）；点击状态图标切换播放/暂停；点击 `SHUFFLE` 切换随机、点击 `REPEAT` 切换循环模式、点击 `VOL` 切换静音；点击或拖动进度条跳转进度；点击或拖动音量条调整音量。窄宽度下徽标自动缩写为 `SHF` / `RPT` 并保持可点击。
- **状态记忆**：记住上次曲库来源、曲目与进度、随机/循环模式、侧栏开关；音量单独记忆；配置文件异步原子写入。
- **Nerd Font 播放图标（可选）**：检测到系统安装的 Nerd Font 时，控制栏播放状态图标（`▶` / `‖` / `■`）换成 Nerd Font 字形；检测不到或显式关闭时保持现有 Unicode 符号。可用 `--nerd-font` / `--no-nerd-font` 或环境变量 `MELODIC_NERD_FONT=1/0/auto` 覆盖，其余界面符号不替换。
- **帮助浮层**：`?` 打开快捷键说明；`q` / `Esc` / `?` 关闭。
- **小终端保护**：小于 `56×18` 时显示尺寸提示，放大后自动恢复；推荐 `80×24` 以上。

## 依赖

| 依赖 | 是否必需 | 说明 |
| --- | --- | --- |
| Rust 1.89+（edition 2024） | 构建时 | 使用当前 stable 工具链即可 |
| [mpv](https://mpv.io) | 必需 | 音频解码与输出；需在 `PATH` 中，或用 `MELODIC_MPV` 指定路径 |
| D-Bus session bus | MPRIS 需要 | 没有会话总线或名称被占用时，MPRIS 自动停用，播放器仍可使用 |
| Nerd Font | 可选 | 仅用于播放状态图标；自动探测系统已安装字体，未安装或关闭时回退现有 Unicode 符号 |
| OpenTUI native `0.9.19` | 构建时 | Rust crate 只含绑定，需要从 OpenTUI release 下载原生库 |
| Linux / macOS | 运行平台 | 播放后端使用 mpv 的 Unix socket IPC；MPRIS 依赖 D-Bus；Windows 暂未实现 |

当前工作目录已解压好 `vendor/opentui-native/`（Linux x64 的 `0.9.19` 原生库）。该目录被 `.gitignore` 忽略，重新检出、清理后或换平台时执行一次：

```sh
./scripts/fetch-opentui.sh
```

脚本会按操作系统/架构下载 `opentui-native-v0.9.19-<platform>.zip` 并解压到 `vendor/opentui-native/`。`.cargo/config.toml` 已通过 `OPENTUI_LIB_DIR` 指向该目录。

Debian/Ubuntu 上通常可以用 `sudo apt install mpv playerctl` 准备运行时依赖。

## 构建与运行

```sh
# 1. 获取 OpenTUI 原生库（当前目录已带 Linux x64 版本时可跳过）
./scripts/fetch-opentui.sh

# 2. 构建
cargo build --release

# 3. 播放
./target/release/melodic ~/Music
./target/release/melodic "/path/to/song.flac"
./target/release/melodic                  # 默认扫描当前目录
```

也可以安装到 Cargo 的 bin 目录：

```sh
cargo install --path .
melodic ~/Music
```

### 命令行参数

```text
melodic [OPTIONS] [PATH]

Arguments:
  [PATH]  音频文件或文件夹；文件夹递归扫描；省略时为当前目录

Options:
  -h, --help       显示帮助
  -V, --version    显示版本
```

退出码 `0` 表示正常退出，`1` 表示路径不存在、没有音频文件、格式不支持或 mpv 不可用等错误。

### 环境变量

| 变量 | 默认值 | 作用 |
| --- | --- | --- |
| `MELODIC_MPV` | `mpv` | mpv 可执行文件路径 |

识别的扩展名：`mp3`、`flac`、`wav`、`wave`、`ogg`、`oga`、`opus`、`m4a`、`m4b`、`mp4`、`aac`、`wma`、`ape`、`wv`、`mka`、`aiff`、`aif`、`dsf`、`dff`。能否解码取决于 mpv/FFmpeg。

## 快捷键

| 按键 | 功能 |
| --- | --- |
| `Tab` | 列表隐藏时：展开侧栏并聚焦列表；列表聚焦时：收起侧栏；搜索框聚焦时：回到列表 |
| `Shift+Tab` | 列表聚焦时：切到搜索框；列表隐藏时：展开侧栏并聚焦列表 |
| `/` | 展开侧栏（若隐藏）并聚焦搜索框 |
| `Esc` | 搜索框中：清空搜索并回到列表；列表中：有搜索词则清空，否则收起侧栏；列表隐藏时：清空搜索词 |
| `↑`/`k`、`↓`/`j` | 移动选择（列表隐藏时也可用，Enter 播放所选曲目） |
| `PageUp` / `PageDown` | 上/下一整页（侧栏可见时按可见曲目数，隐藏时 10 行） |
| `Ctrl+B` / `Ctrl+F` | Vim 翻页：上/下一整页（与 PageUp / PageDown 一致） |
| `Ctrl+U` / `Ctrl+D` | Vim 半页：上/下半页（移动页大小的一半，至少 1 行） |
| `Home`/`g`、`End`/`G` | 第一首 / 最后一首 |
| `Enter` | 播放选中的曲目（搜索框中为播放当前结果并返回列表） |
| `Space` | 播放 / 暂停；停止状态下重新开始当前曲 |
| `n` / `p` | 下一首 / 上一首（播放超过 3 秒时 `p` 先回到本曲开头；到边界时循环） |
| `←`/`h`、`→`/`l` | 后退 / 前进 5 秒 |
| `+`/`=`、`-`/`_` | 音量 +/− 5%（静音时调整音量会取消静音） |
| `m` | 静音开关 |
| `s` | 随机播放开关 |
| `r` | 循环模式：`OFF → ALL → ONE → OFF` |
| `?` | 打开 / 关闭帮助浮层 |
| `q` / `Ctrl+C` | 退出并恢复终端 |

鼠标：侧栏展开后，左键点击某行会选中并播放它；在列表上滚动滚轮移动选择，每格滚动移动 1 个项目，且两次移动至少间隔 100 ms（高回报率滚轮/触控板连续事件会被节流）；在底部控制栏的进度条上点击或按住拖动，可跳转到对应进度；在音量条上点击或按住拖动，可设置 0–100% 音量（拖出范围夹紧，静音时自动取消静音）。

## 专辑封面

- 扫描时只记录封面来源（内嵌 / 文件路径），播放某首曲目时才读取并解码，不会把整个曲库的封面常驻内存。
- **内嵌封面**：读取音频标签里的图片，优先 `CoverFront`（front cover），否则使用第一张；支持 MP3 (ID3v2)、FLAC、OGG/Opus、M4A/MP4 等 lofty 支持的标签。
- **文件夹封面**：在当前目录查找，找不到时逐级向上查找直到曲库根目录（例如 `Album/Disc 1/track.flac` 可使用 `Album/cover.jpg`）。同名候选按 `cover → folder → front → album → albumart → album_art → thumb` 排序，扩展名按 `jpg → jpeg → png → webp → gif` 排序。
- 图片通过 OpenTUI `ImageView` 显示：终端支持 Kitty graphics 或 Sixel 时使用高质量协议，否则自动退回 Unicode 半块（`▀`/`▄`）模式。
- **非方形封面自适应居中**：封面舞台的 `ImageView` 使用 `ImageFit::Contain` 占满整个舞台并按原始宽高比缩放，宽图上下留白、高图左右留白，由 OpenTUI 在水平和垂直方向居中（cells 取整误差不超过 1 格）。列表缩略图另行合成正方形透明画布（见下节），因此无论宽图、高图还是方图都严格居中。
- OpenTUI 目前解码 PNG、JPEG、WebP、GIF；BMP/TIFF 等内嵌图片无法解码时会回退到占位文字（`♫ / NO COVER ART`）。
- 没有封面的曲目只显示居中的 `♫` 与 `NO COVER ART` 文字，不画占位方框；切歌时布局不会跳动。
- 找到封面时由后台封面线程生成一个临时图片文件（`/tmp/melodic-<pid>-<instance>-cover-<generation>.<ext>`），作为 MPRIS 的 `mpris:artUrl`；切换曲目、退出或释放界面时自动删除旧文件（切歌后才到达的旧结果也会被丢弃并清理）。
- **切换不闪烁**：切到另一首有封面的曲目时，旧封面和旧标题色会保留到新封面解码完成再原子替换，不会先闪回 `NO COVER ART` 占位；两首歌共用同一封面来源时直接复用当前舞台图像，不重复上传。

### 封面主体色与标题颜色

- 生成当前曲目的封面标题色时，`library::dominant_cover_color()` 先把封面缩到 96×96 画布，跳过透明留白，对有色像素按 HSV 色相分成 24 个桶，以 `饱和度 × 亮度` 为权重投票；得票最高的色相桶内像素按权重求平均，作为封面的主体色；没有足够鲜艳的像素时（灰度封面）退回全部可见像素的平均值，保持中性灰。
- 为避免封面颜色过暗/过亮导致标题看不清，主体色会保留色相并适度提高饱和度，再在 HSL 空间二分搜索亮度，使最终颜色的相对亮度约为 **0.21**——对纯黑背景对比度约 5.2:1，对纯白背景约 4.0:1，因此在深色和浅色终端里都保持可读。
- 主体色在封面线程解码封面时一并提取（复用列表缩略图的 96×96 RGBA 像素，不再重复解码）；结果到达 UI 线程后写入 `ControlBar` 共享的 `Rc<Cell<Color>>`。切歌瞬间先回退默认前景色，封面解码完成后切换为该颜色；无封面、封面无法解码或未播放时回退为默认前景色/暗色。
- MPRIS 元数据、列表文字、进度条和徽标仍保持终端默认色、dim 与反显，不随封面变色。

### 歌曲列表缩略图

- 歌曲列表的每个项目占 **两行**：第一行是 `4 列封面 | 标题 | 时长`，第二行在标题下方显示歌手。列表不显示曲目序号列、状态标记列和表头，把宽度留给封面与文字；缩略图区为 4 列 × 2 行（常见终端下近似正方形）。
- 缩略图不是颜色采样，而是给每行挂载一个 OpenTUI `ImageView` 覆盖层，直接显示该曲目的完整封面。
- **非方形封面的居中处理**：`make_centered_thumbnail()` 先把原图按比例完整缩放到 96×96 的透明正方形 RGBA 画布中并放在正中央——宽图上下留透明边，高图左右留透明边，方图铺满；不裁剪、不拉伸。再用 `Image::from_rgba` 创建原生图像，由 4 列 × 2 行的 `ImageView` 显示。这样无论封面的宽高比如何，视觉上都在缩略图区上下左右自适应居中。
- 支持 Kitty graphics / Sixel 的终端显示真实图片（透明留白透出背景），其余终端按 OpenTUI 规则回退为半块字符（此时为 4×4 像素）。
- 覆盖层是 `LibraryList` 的子节点，由 `sync_list_thumbnails()` 与列表可见窗口保持同步：只在可见窗口 / 侧栏状态 / 筛选变化时比较槽位 key，滚动时槽位换成新曲目的封面，移出视野或收起侧栏时隐藏；列表绘制会记录布局版本，未变化时 tick 不会重复同步。列表第一次绘制后才知道可显示多少个两行项目，因此缩略图在侧栏展开后的下一个 50 ms tick 内请求并异步出现。
- **搜索/滚动不闪烁**：OpenTUI 在图像协议下隐藏（`visible(false)`）任一图像节点时，会在下一帧重绘并重新上传场景中的所有图片（包括大幅封面），这是搜索时闪烁的根因。修复方式：
  - 覆盖层按封面 key 池化复用，过滤/滚动时只移动已有节点、复用同一 `Image` 句柄，不重新绑定未变化的图片；重复的 worker 结果直接忽略，避免替换句柄产生新的渲染缓存标识。
  - 在 Kitty/Sixel 图形协议下不再隐藏不用的覆盖层，而是把它们停在 1×1 透明占位图上（节点始终可见），因此搜索过滤不会触发全场景图片重传；在 Unicode 半块回退模式下仍使用普通隐藏。
  - 仍需新封面的槽位保留旧图直到新缩略图到达再替换，不会先清空变黑。
- 封面读取、解码、缩略图生成、主体色提取和主舞台缩放全部在名为 `melodic-covers` 的后台线程完成；同一张封面只解码一次（主封面请求同时产出缩略图、主体色和最大边 1024 的舞台图）。文件夹封面在缓存中共享（键为封面来源：文件夹图片路径或内嵌封面的曲目路径）；线程内 LRU 最多保留 128 个缩略图/主体色，UI 侧使用 256 项 LRU 保留解码后的 `Image`，超出后淘汰最久未用项并按需重新解码。切歌时还会预取当前曲目前后各 2 首的缩略图。
- 无封面来源的曲目在缩略图区显示暗色 `♪` 占位；有封面但无法解码/生成的曲目缩略图区留空。
- 选中行仍以反显空格铺满两行，缩略图作为子节点绘制在反显行之上，保留图片颜色，透明留白处透出反显底色；文字使用反显属性。封面舞台使用同一份原始封面，但尺寸大得多。

## MPRIS2

启动时会在 D-Bus session bus 上注册：

```text
org.mpris.MediaPlayer2.melodic
/org/mpris/MediaPlayer2
```

需要桌面会话总线（`DBUS_SESSION_BUS_ADDRESS`，或在桌面环境/`dbus-run-session` 中运行）。如果总线不可用或名称已被另一个 melodic 实例占用，MPRIS 线程会静默退出，终端界面照常工作。

### 用 playerctl 控制

```sh
playerctl -l                                   # 应包含 melodic
playerctl -p melodic status                    # Playing / Paused / Stopped
playerctl -p melodic metadata                  # 标题、歌手、专辑、时长、artUrl、trackid、url
playerctl -p melodic play-pause
playerctl -p melodic next
playerctl -p melodic previous
playerctl -p melodic position 42               # Seek 到 42 秒（SetPosition）
playerctl -p melodic volume 0.5                # 0.0 – 1.0
playerctl -p melodic loop Track                # None / Track / Playlist
playerctl -p melodic shuffle on
playerctl -p melodic stop
busctl --user call org.mpris.MediaPlayer2.melodic \
  /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2 Quit
```

### 属性与映射

| MPRIS | melodic |
| --- | --- |
| `PlaybackStatus` | `Playing` / `Paused` / `Stopped`（自动播完队列且循环关闭时也变为 `Stopped`） |
| `LoopStatus` | `None` ↔ 循环关闭，`Track` ↔ 单曲循环，`Playlist` ↔ 列表循环 |
| `Shuffle` | 随机播放开关 |
| `Volume` | 线性 0.0–1.0，对应界面音量 0–100%；通过 MPRIS 调音量会取消静音 |
| `Position` | 当前播放位置（微秒）；播放中最多每 200 ms（5 Hz）同步一次且仅在位置变化时发送；跳转后立即发送 `Seeked` 信号 |
| `Metadata` | `mpris:trackid`（`/com/melodic/track/<曲库索引>`）、`mpris:length`、`mpris:artUrl`、`xesam:title`、`xesam:artist`、`xesam:album`、`xesam:trackNumber`、`xesam:url` |
| `CanQuit` | `true`，`Quit` 正常退出并恢复终端 |
| `CanRaise` / `HasTrackList` | `false` |
| `CanPlay` / `CanPause` / `CanGoNext` / `CanGoPrevious` / `CanSeek` / `CanControl` | `true` |
| `Rate` / `MinimumRate` / `MaximumRate` | 固定 `1.0`（不支持变速） |

- 支持的方法：`Play`、`Pause`、`PlayPause`、`Stop`、`Next`、`Previous`、`Seek`（相对偏移）、`SetPosition`、`SetLoopStatus`、`SetShuffle`、`SetVolume`、`Quit`。
- `Stop` 会停掉 mpv 并把进度归零，但保留当前曲目；之后 `Play`/`Space` 从头重播该曲。
- `SetPosition` 只有在传入的 `mpris:trackid` 等于当前曲目时才生效，符合 MPRIS 规范。
- `Next` / `Previous` 与 `n` / `p` 行为一致（`Previous` 在播放超过 3 秒时先回到本曲开头）。
- 静音（`m`）是本地状态，不映射为 MPRIS 属性，也不会触发 `PropertiesChanged`。
- 切换曲目、播放状态、循环、随机或音量变化后，MPRIS 属性会立即更新并发出 `PropertiesChanged`；播放中的 `Position` 通过属性读取，不刷屏发送 `PropertiesChanged`。
- 元数据变化时，`mpris:artUrl` 会换成新曲目的封面临时文件 URL；无封面时省略该字段。

## 播放行为细节

- 列表不再占用最左侧一列显示 `▶` / `‖` / `♪` / `›` 状态标记；封面直接从第一列开始，控制栏第一行左侧保留播放状态图标（`▶` / `‖` / `■`）。
- 选中行与正在播放（或暂停）的列表行都使用整行反显高亮；播放/暂停行在时长前额外显示状态符号（`▶` / `‖`，继承反显），选中播放行也保留该符号，因此两者在浏览时仍可区分；停止状态不显示该符号。
- 控制栏第一行的图标与标题颜色取自当前封面的主体色；切到无封面的曲目时恢复默认色。
- 进度条由鼠标点击/拖动控制：按下位置映射到 `0..时长`；拖动时若指针超出进度条，进度被夹紧到 0% 或 100%。停止状态下点击进度条不会生效。
- 音量条由鼠标点击/拖动控制：按下位置映射到 0–100%，拖动超出范围时夹紧到 0% 或 100%；静音时点击或拖动会自动取消静音。点击 `VOL` 标签会切换静音；点击进度条、标题行或音量条以外区域不会改变音量。
- 列表翻页：`PageUp` / `PageDown` 与 Vim 的 `Ctrl+B` / `Ctrl+F` 每次移动一整页（侧栏可见时为一个可见页的曲目数，隐藏时回退 10 行）；`Ctrl+U` / `Ctrl+D` 移动半页。在底部 / 顶部时自动夹紧。
- 侧栏隐藏或未聚焦时，方向键、Enter、空格和所有播放快捷键仍然生效；聚焦搜索框时，输入会进入搜索框而不触发单键快捷键（`Ctrl+C` 仍退出）。
- 每 50 ms 从后端读取一次进度：只有位置变化时仅重绘控制栏（不重建列表、文本、MPRIS 属性或缩略图同步）；重绘仅在显示秒数变化或最多每 2 个 tick（10 Hz）触发；MPRIS `Position` 节流到约 5 Hz；音量/静音/时长变化只触发控制栏与 MPRIS 属性检查；暂停/停止且无事件时 tick 不产生重绘或 MPRIS 更新。封面解码在后台线程进行，切歌和滚动列表不会在 UI 线程解码图片；列表时长列宽由 `Model` 缓存，不在每次绘制时遍历曲库。
- Nerd Font 检测在启动时读取 `MELODIC_NERD_FONT`；未设置或为 `auto` 时先查询 fontconfig（`fc-list` 的 family 名称是否含 `Nerd`），再扫描常见字体目录（`~/.local/share/fonts`、`~/.fonts`、`~/Library/Fonts`、`/usr/share/fonts` 等，最多 3 层）。`--nerd-font` / `--no-nerd-font` 优先于环境变量。开启后只替换控制栏播放状态图标：播放 `U+F04B`、暂停 `U+F04C`、停止 `U+F04D`；品牌、封面占位、无封面 `♪`、错误 `✗` 等保持原样。
- 下一首：非随机模式按曲库顺序前进；`OFF` 且自然播完时在最后一首停止，手动按 `n` 则回到第一首。
- 随机模式：`s` 开启时以当前曲（若有）为第一首重新生成洗牌袋；一轮播完且 `OFF` 时自然停止，否则重新洗牌（避免立刻重复当前曲）。
- 某首曲目加载失败时：停止在该曲，控制栏第三行显示 `✗ couldn't play "…": …`；播放其他曲目成功后错误消失。
- 搜索无结果时列表显示 `No matches` / `Esc to clear filter`（较宽时显示 `No tracks match your search`），按 `Esc` 清除过滤。
- 终端小于 `56×18` 时显示 `Terminal too small` 和当前尺寸，放大后自动恢复界面；侧栏宽度随终端宽度在 24–42 列之间自适应调整。
- 退出时：MPRIS 线程退出并释放总线名称；mpv 被终止；临时 socket 与封面临时文件被删除；终端恢复。

### 音量与状态记忆

- 音量在启动时从配置文件读取，并直接作为 mpv 的初始 `--volume`，界面与 MPRIS 同步显示恢复后的音量。
- 配置文件路径优先级：`MELODIC_CONFIG_DIR/volume`（设置该环境变量时）→ `$XDG_CONFIG_HOME/melodic/volume` → `~/.config/melodic/volume`。文件内容为一位小数的 0–100 数值（例如 `85.0`）。
- 每次通过键盘（`+`/`-`）、鼠标音量条、MPRIS `SetVolume` 或后端上报改变音量时都会写回；相同数值不重复写盘，I/O 失败静默忽略，不影响播放。
- 配置文件损坏或数值越界时会回退为默认 80%，越界值会被夹紧到 0–100%；静音状态不持久化。
- 其余会话状态写入同目录的 `state.json`：`source`（上次曲库路径，无参数启动时优先恢复）、`track_path` 与 `position_secs`（上次曲目与进度；下次按 Space/播放时从该位置继续）、`shuffle`、`repeat`、`sidebar_visible`。首次默认侧栏可见；`state.json` 损坏或缺失时按默认值启动。
- `state.json` 由 `melodic-prefs` 后台线程异步写入：先写同目录 `.json.tmp` 再 rename 原子替换；播放中每 5 秒以及切歌/暂停/停止/跳转/切换模式/收起侧栏/退出时更新，重复内容不写盘。

## 项目结构

```text
melodic/
├── .cargo/config.toml        # OPENTUI_LIB_DIR 指向 vendor/opentui-native
├── Cargo.toml / Cargo.lock
├── scripts/fetch-opentui.sh  # 下载并解压 OpenTUI 原生库
├── tests/fixtures/           # 测试用封面 PNG 与带内嵌封面的 MP3
├── src/
│   ├── main.rs               # 进程入口与退出码
│   ├── lib.rs                # run() 编排：解析参数 → 扫描 → 启动 mpv/MPRIS → 运行 TUI
│   ├── cli.rs                # 参数解析、帮助与版本文本
│   ├── library.rs            # 递归扫描、自然排序、标签/封面来源、封面加载、居中缩略图画布与封面主体色
│   ├── covers.rs             # 后台封面线程：解码一次产出缩略图/主体色/舞台图、LRU、主封面缓存/预取、下一首预热与临时 MPRIS 文件
│   ├── mpris.rs              # MPRIS2 D-Bus 服务线程、状态/控制消息、TrackId 与 file URL
│   ├── nerd.rs               # Nerd Font 探测、CLI/环境变量覆盖与回退决策
│   ├── player.rs             # 基于 mpv JSON IPC 的后端、快照、事件与测试替身
│   ├── prefs.rs              # 音量与会话状态记忆（XDG 配置目录、异步原子写入）
│   ├── model.rs              # 界面状态、过滤、洗牌袋、时间格式化
│   ├── ui.rs                 # OpenTUI 界面：外框+封面舞台+带缩略图的可隐藏侧栏+键鼠处理
│   └── ui/                   # 控制栏子模块（control_bar.rs）与无头测试（tests.rs）
└── vendor/opentui-native/    # 下载的 OpenTUI 原生库与许可证
```

### 界面实现

- 外框：`outer` 圆角边框（`border_color(DIM)`），`margin(1)` 留出终端边缘间距，`padding(1)` 留出内侧均匀间距；内部只有一个横向 `content` 区，不再绘制顶部信息行。
- 内容区：左侧 `sidebar`（启动时通过 `show_sidebar()` 自动可见并聚焦列表；展开时是接近整屏高度的圆角边框和 `Library` 边框标题，内含搜索行、`LibraryList` 列表和计数，`Tab` 可收起）+ 右侧 `main` 列（上方无边框的封面舞台：`ImageView` 与 `CoverPlaceholder` 二选一显示；下方是该列等宽的 `control_panel`）。
- 控制栏：`control_panel` 圆角边框内放三行高的 `ControlBar` 自绘组件，直接读取 `Model`；侧栏隐藏时随 `main` 列扩展到整个外框宽度。
- 颜色：`ui.rs` 只定义 `FG = Color::DEFAULT_FOREGROUND`、`BG = Color::DEFAULT_BACKGROUND`、`DIM = Color::BRIGHT_BLACK`；`lib.rs` 创建应用时使用 `Theme::terminal()`。边框与次要文字使用 `DIM`；控制栏标题与状态图标使用 `title_color`（由封面主体色计算，无封面时为 `FG`）。
- 封面标题色：`covers.rs` 后台线程在解码封面时调用 `make_centered_thumbnail_from_rgba()` 与 `dominant_color_from_thumbnail()`，随主封面结果返回；`Ui::apply_main_cover()` 把颜色写入 `Ui` 与 `ControlBar` 共享的 `Rc<Cell<Color>>`，`ControlBar::paint_inner()` 每次重绘时读取。
- 进度条/音量条/按钮鼠标：`ControlBar::paint_inner()` 把最近一次绘制的进度条和音量条局部几何 `(x, y, width)` 分别存入 `Cell`，并把状态图标、`SHUFFLE`、`REPEAT`、`VOL` 的点击矩形与动作写入 `hits` 列表；`Component::mouse()` 优先匹配点击动作（播放/暂停、随机、循环、静音），否则处理进度/音量拖动；刻度换算成 0–1 后通过 `cx.defer` 调用对应的 `Ui` 方法。
- 反显：列表选中行与播放行都用反显空格铺满两行，文字用 `Style::inverse()`；激活徽标同样用反显空格块。时长前预留 2 列状态区，当前曲目在播放/暂停时分别显示 `▶` / `‖`（使用与 Nerd Font 配置相同的播放图标集）。
- 列表绘制：`LibraryList` 每个项目占两行：第一行画封面占位（有封面时被覆盖层遮住）、标题与时长，第二行画歌手；行高为 2 格。点击行时通过 `cx.defer` 延后到事件循环再触发播放，避免在组件借用期间重入刷新。
- 封面缩略图：构建侧栏时给 `LibraryList` 添加 64 个绝对定位的 `ImageView` 子节点（足够覆盖最高 128 行终端的全部可见列表项，避免高终端下最后几行没有缩略图）（从第 0 列开始，4 列 × 2 行，`ImageFit::Contain`，`ImageProtocol::Auto`）。`sync_list_thumbnails()` 只在完整刷新（选择/筛选/侧栏等变化）或 `LibraryList` 布局版本变化时运行：为每个槽位比较封面来源 key，命中 UI 缓存则直接显示，未命中则向 `CoverService` 投递一次缩略图请求（`thumb_pending` 去重）并先隐藏；工作线程结果在下一个 tick 由 `pump_cover_results()` 应用到所有匹配槽位。无封面则隐藏并露出暗色 `♪`。
- 居中缩略图：`library::make_centered_thumbnail_from_rgba()` 把已解码图像按比例缩放到 96×96 透明 RGBA 画布并居中；主封面结果由 `Image::from_rgba` 直接转成原生图像，`ImageView` 用 `ImageFit::Contain` 显示，避免 OpenTUI 再次解码 PNG/JPEG。后台线程缩放主舞台图时限制最长边为 1024 像素，且复用同一次解码结果。
- 后台扫描：`library::prepare()` 只做路径校验/收集/排序，`placeholder_tracks()` 立即生成文件名占位曲目；`library::load_prepared()` 在 `melodic-scan` 线程读取标签后通过通道送回，`poll_track_scan()` 在 tick 中替换曲库并保留当前曲目/选中项、清除 MPRIS 缓存并补加载新封面。
- 状态记忆：`SessionPrefs` 读取/序列化 `state.json`，保存请求通过 `melodic-prefs` 线程用临时文件 + rename 原子落盘；`restore_session()` 恢复模式、当前曲目/位置（`Model::resume_position`），`start_track(Restart)` 播放后补发 seek 从记忆位置继续。
- 测量与布局缓存：`Model::replace_tracks()` 重建小写搜索索引与时长列宽；曲库 >128 首时 `on_search_change()` 用 70 ms 定时器防抖，Enter/方向键前自动 flush；进度重绘按秒变化或 10 Hz 节流；侧栏宽度/封面留白只在值变化时写入，resize 120 ms 防抖。
- 封面复用：`covers.rs` 增加 4 项主封面 LRU（缩略图 + 主体色 + 舞台图 + 原始封面字节），主封面命中缓存时只重写临时文件不重复解码；切歌时预取下一首完整主封面与前后各 2 首缩略图。
- 刷新分层：`refresh()` 处理列表/文本/MPRIS 属性/缩略图等语义变化；`refresh_control()` 只重绘控制栏并检查 MPRIS 属性（音量/静音等）；进度变化仅调用 `control_bar.update()`。`sync_texts()` 以列表计数文本签名缓存，`sync_mpris_state()` 以 `MprisKey`（状态、循环、随机、音量、当前曲目、封面 URL）缓存，未变化时不重建 `Metadata`。

### 播放后端

`player.rs` 启动一个 mpv 子进程：

```text
mpv --no-config --no-terminal --really-quiet --msg-level=all=no --idle=yes \
    --no-video --audio-display=no --keep-open=no --volume=80 \
    --input-ipc-server=/tmp/melodic-<pid>-<nonce>.sock
```

- 后台线程通过 Unix socket 写入 JSON 命令（`loadfile`、`stop`、`set_property`、`seek`、`quit` 等）。
- 读线程解析 mpv 消息；`observe_property` 持续更新 `time-pos`、`duration`、`pause`、`volume`、`mute`、`core-idle` 快照。
- `end-file` 事件转成 `TrackEnded` / `TrackFailed`，UI 在 tick 中轮询并自动切歌。
- 播放、暂停、跳转、音量等命令会先同步更新共享快照，避免切换曲目瞬间显示上一首的进度。
- `Player` 丢弃时发送 `quit`、等待子进程退出（超时则 kill）、回收线程并删除 socket 文件；mpv 意外退出后，后续播放请求会提示 `playback engine is not running`。

### MPRIS 线程

- `mpris-server` 的自带 `Player` 负责 D-Bus 对象、属性读取与 `PropertiesChanged`；运行在名为 `melodic-mpris` 的独立线程中（current-thread Tokio runtime + `LocalSet`）。
- UI → 线程：`MprisUpdate::State`（属性或元数据变化时发送）、`MprisUpdate::Position`（播放中更新进度；跳转时带 `seeked` 标志以发出 `Seeked` 信号）、`Shutdown`。
- 线程 → UI：`MprisControl` 经标准 `mpsc` 通道回到界面线程，由下一个 tick 统一修改播放器状态，避免跨线程操作 UI 与 mpv 句柄。
- 线程与 UI 分别由 `MprisService` 的生命周期管理；退出时发送 `Shutdown` 并 `join`。

## 测试

```sh
cargo test
```

当前包含 **72 个通过测试 + 1 个忽略的真实 mpv 集成测试**，覆盖：

- 参数解析与错误输入、`--nerd-font` / `--no-nerd-font` 覆盖与路径顺序；
- 音量/会话记忆配置的保存/重载、一位小数格式化、0–100 夹紧、损坏文件回退、原子写入与禁用模式；
- Nerd Font 自动探测（字体名匹配）、环境变量与 CLI 优先级、未检测到时回退；
- 目录扫描、自然排序、标签读取、内嵌/文件夹封面查找与加载、宽/高/方图在正方形画布中的自适应居中与透明留白、封面主体色提取与可读亮度归一化、标题回退、各错误分支；
- 后台封面线程：一次解码同时产出缩略图/主体色/限边主舞台图、缩略图请求去重与 LRU 复用、主封面缓存/预取避免重复解码、主舞台缩放保持宽高比、临时封面文件清理；
- 模型过滤、时间格式、洗牌袋；
- MPRIS 状态比较、`TrackId`、`file://` URL 转义、服务停用；
- UI（OpenTUI `TestApp` 无头渲染）：后台扫描占位替换并保留当前曲目、会话状态恢复（随机/循环/侧栏/曲目/进度续播）、大曲库搜索防抖、窄控制栏缩写徽标、外框/侧栏/控制栏边框、封面舞台与启动时自动显示的侧栏、列表完整封面缩略图覆盖层的显隐/滚动/收起同步与主封面缩略图复用、控制栏标题色随封面变化与无封面回落、进度条鼠标点击/拖动跳转（含暂停状态与条外点击忽略）、音量条鼠标点击/拖动设置（含夹紧、静音取消与标签/标题行忽略）、音量记忆保存与重启恢复、Vim 翻页 `Ctrl+B/F/U/D` 与 PageUp/PageDown、播放行/选中行共用反显高亮并在时长前显示播放/暂停符号、控制栏状态图标/SHUFFLE/REPEAT/VOL 鼠标点击、侧栏宽度随终端宽度自适应、侧栏超过 2/5 宽度时封面自动忽略留白、resize 防抖与相同布局值不重复写入、高终端下所有可见列表项都有缩略图覆盖层、进度 tick 不重建 MPRIS 属性且 Position 节流到 5 Hz、暂停 tick 不产生 MPRIS 更新、Nerd Font 播放状态图标启用与 Unicode 回退、切歌时旧封面保留到新封面就绪、缩略图等待替换期间不清空旧图、Tab 展开/收起与焦点切换、`/` 自动展开搜索与 Esc 关闭/清空规则、侧栏隐藏时的快捷键、播放/暂停/跳转、上一首/下一首与 3 秒重启规则、自动切歌、循环三种模式、随机播放与历史、帮助面板、音量/静音、鼠标点击与滚轮、封面显示与占位/清理、MPRIS 状态发布与远程控制、播放引擎失联与坏文件提示、尺寸保护与 resize。

真实 mpv 端到端测试默认忽略（需要 mpv 和可用音频输出）：

```sh
cargo test --lib player::imp::tests::mpv_plays_a_wav_to_eof -- --ignored
```

## 已知限制

- 运行时必须安装 mpv；纯 Rust 解码尚未内置。
- 只支持 Unix（Linux/macOS）的 mpv IPC；Windows 会在启动播放器时返回明确错误。MPRIS 依赖 D-Bus，通常只在 Linux/BSD 桌面可用。
- 封面解码支持 PNG/JPEG/WebP/GIF；BMP/TIFF 等格式显示占位图。
- 不保存播放列表/播放进度，不支持歌词、音频可视化/频谱（该功能已移除）。
- 列表缩略图的大小受两行项目高度限制（4 列 × 2 行）；非方形封面的居中依赖透明留白，在只支持半块字符的终端里透明区域会退化成 4×4 像素的色块图，细节有限；支持图形协议的终端则显示带透明留白的完整封面图片。
- 切歌由 UI 在收到 EOF 事件后发起，曲目之间可能有极短间隙；未实现 mpv 的 gapless 预加载。
- 音量限制在 0–100%；MPRIS 不支持变速、静音属性和播放列表接口（`TrackList` / `Playlists`）。
- 同一会话中第二个 melodic 实例仍可播放，但无法再注册相同的 MPRIS 名称，因此没有桌面媒体控制。

## 许可证

项目代码采用 MIT License，见 [LICENSE](LICENSE)。

`vendor/opentui-native/` 中的 OpenTUI 原生库为 MIT 许可，并包含 FFmpeg（LGPL-2.1-or-later）、Yoga、Zig/libc++/MinGW、libwebp 等组件；分发二进制时请一并附带该目录中的许可证文件（`LICENSE-*`、`FFMPEG-SOURCE.md` 等）。Rust 依赖中的 `mpris-server` 使用 MPL-2.0，详情见其 crate 元数据。
