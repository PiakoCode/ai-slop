# 倒数日桌面组件 (Quickshell Countdown Widget)

一个基于 [quickshell](https://git.outfoxxed.me/quickshell/quickshell-docs.git) 的
**倒数日（countdown）桌面组件**，固定在屏幕**右下角**，采用 **Material Design 3**
美学风格。目标日期与事件名称可在组件内直接设置并持久化保存。

> 已验证于 **Quickshell 0.3.0–0.3.1**（Arch Linux 打包版本）＋ **KDE Plasma (Wayland)**。

## 文件结构

```
quickshell-countdown/
├── shell.qml             # 入口（ShellRoot），运行配置从这里开始
├── CountdownWidget.qml   # 组件主体：PanelWindow + 卡片 UI + 设置 + 持久化
├── Md3Theme.qml          # MD3 配色 / 字号 / 圆角（pragma Singleton）
└── README.md

# 注意：持久化文件不在这里，而在 XDG state 目录（见下方「持久化」）。
# 本目录里如果还有 countdown.json，那是迁移前的旧文件，组件已不再读取它。
```

## 运行

```bash
# 从项目目录直接运行（live-reload：保存即热重载）
qs -p ~/Codes/deepseek_playground/quickshell-countdown

# 或安装为默认配置（之后直接运行 `qs` 即可）
mkdir -p ~/.config/quickshell
cp shell.qml CountdownWidget.qml Md3Theme.qml ~/.config/quickshell/
```

> 需要退出时：`pkill quickshell`（或 `qs` 在前台运行时按 Ctrl-C）。

## 使用

- **查看**：卡片显示事件名称和距离目标日期的天数（大数字 + 「天」；当天显示「今天」）。
- **设置目标日期**：点击卡片，弹出编辑面板，填写事件名称与目标日期
  （格式 `YYYY-MM-DD`，如 `2026-01-01`），点「保存」。
- **背景图片 / 模糊**：编辑面板中的「背景图片路径」可填一个本地图片文件路径（可选）。
  设置后卡片显示该图片的**模糊（毛玻璃）背景**；留空则显示**深色毛玻璃**（模糊桌面背景）。
- **模糊度**：编辑面板里的「模糊度」滑块可调背景图片的模糊程度
  （`0` = 完全不模糊，默认 `16`，范围 `0`–`32`）。只在设置了背景图片时有效，会随其他设置
  一起保存到 `countdown.json`。拖动时只改模糊半径，采样数固定，所以不会触发 shader 重编译。
- **持久化**：设置保存到 XDG state 目录，而**不再**放在源码目录里：

  ```
  ~/.local/state/quickshell/by-shell/<md5(shell.qml 绝对路径)>/countdown.json
  ```

  目录名是**该 `shell.qml` 绝对路径的 md5**。所以本项目直跑
  （`qs -p ~/Codes/deepseek_playground/quickshell-countdown`）时是
  `.../by-shell/5f43aec332750f60a5fb83c56487c901/countdown.json`；
  若按上面的方式复制到 `~/.config/quickshell/`，则是另一个哈希目录
  （`b2da4663a413e6e4d6c6e4e75f2b1295`）——**两种运行方式各自保存、互不共享**。
  项目目录一旦改名或移动，哈希随之改变，组件会从默认值开始；迁移时把旧的
  `countdown.json` 复制到对应哈希目录即可（缺失的父目录由组件自己创建）。

  文件字段为 `title` / `targetDate` / `backgroundImage` / `blurRadius`。旧文件若没有
  `blurRadius` 字段，会自动使用 `Md3Theme.blurRadius` 的默认值，**不需要手动迁移**。

## 自定义

- **配色 / 深浅色**：`Md3Theme.qml` 内置 Material 3（**蓝色种子 #0061A4**）的**浅色 + 深色**两套色板。
  深浅判定**不依赖 `Qt.styleHints.colorScheme`**，而是监听 `~/.config/kdeglobals` 里的
  `[Colors:Window] BackgroundNormal` 亮度（感知亮度 < 128 判为深色）——这个文件在每次切主题时
  都会被 KDE / Noctalia 重写，所以 **niri（qt6ct + Noctalia）与 KDE 都能实时跟随**。
  之所以不直接用 Qt 的值：实测在 niri + qt6ct 下，覆写 qt6ct 引用的配色文件后
  `Qt.styleHints.colorScheme` 会一直停留在启动值不变，无论有没有轮询都感知不到切换。
  没有 `kdeglobals` 时（纯 GNOME 等）自动回退到 Qt 的值。
  如需强制某一模式，把 `Md3Theme.qml` 里那三行 `isDark` 绑定替换成
  `readonly property bool isDark: true`（或 `false`）；
  想换颜色则替换对应的 `lightXxx` / `darkXxx` 色值（可用 material-color-utilities 从任意种子色生成）。
- **字体**：所有文字使用统一的字体，在 `Md3Theme.qml` 的 `fontFamily` 一处修改即可全组件生效；
  设为 `""` 则回退到系统默认字体（如 `"Noto Sans CJK SC"`）。
- **模糊度**：`Md3Theme.qml` 的 `blurRadius` 是**默认值**，`blurRadiusMin` / `blurRadiusMax`
  是滑块的取值范围。`blurSamples` 由 `blurRadiusMax` 自动算出（`1 + blurRadiusMax * 2`），
  不需要手改——Qt 文档要求 `samples >= 1 + radius * 2`，且注明该属性运行时改动会重编译
  shader，所以它固定不跟随滑块。
- **位置 / 边距**：编辑 `CountdownWidget.qml` 中 `PanelWindow` 的
  `anchors`（`bottom: true` / `right: true`）与 `margins`（默认距边 24px）。
- **层级**：`aboveWindows: false` 表示位于桌面层（在窗口之下，类似桌面挂件）。
  若想让它始终悬浮在所有窗口之上，改为 `true`。
- **多显示器**：当前仅在一个屏幕显示。若要每个屏幕各一个，可把 `CountdownWidget`
  放进 `Variants { model: Quickshell.screens; ... }`（参见 quickshell 文档
  `Variants` 示例）。

## 说明

- 倒数按**自然日**计算：当天显示「今天」，未来/过去显示绝对天数 + 「天」。
- 日期仅支持 `YYYY-MM-DD`；保存前会做合法性校验（含闰年等），无效时给出红色提示。
- **背景图片模糊**用 `GaussianBlur`（Qt5Compat.GraphicalEffects）实现，与合成器无关；
  **桌面毛玻璃**用 quickshell `BackgroundEffect`（`ext-background-effect-v1`）实现，
  需 KWin 6.7+，不支持时自动退化为普通半透明深色卡片。
