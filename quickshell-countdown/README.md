# 倒数日桌面组件 (Quickshell Countdown Widget)

一个基于 [quickshell](https://git.outfoxxed.me/quickshell/quickshell-docs.git) 的
**倒数日（countdown）桌面组件**，固定在屏幕**右下角**，采用 **Material Design 3**
美学风格。目标日期与事件名称可在组件内直接设置并持久化保存。

> 已验证于 **Quickshell 0.3.0**（Arch Linux 打包版本）＋ **KDE Plasma (Wayland)**。

## 文件结构

```
quickshell-countdown/
├── shell.qml             # 入口（ShellRoot），运行配置从这里开始
├── CountdownWidget.qml   # 组件主体：PanelWindow + 卡片 UI + 设置 + 持久化
├── Md3Theme.qml          # MD3 配色 / 字号 / 圆角（pragma Singleton）
└── README.md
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
- **持久化**：设置会保存到 shell 目录下的 `countdown.json`（即本项目目录；若按上述方式
  复制到 `~/.config/quickshell/`，则为 `~/.config/quickshell/countdown.json`），重启后自动恢复。

## 自定义

- **配色 / 深浅色**：`Md3Theme.qml` 内置 Material 3（**蓝色种子 #0061A4**）的**浅色 + 深色**两套色板，
  通过 `Qt.styleHints.colorScheme` 自动跟随系统（KDE）配色，切换系统浅/深色时组件**实时自动切换**。
  如需强制某一模式，把 `Md3Theme.qml` 里的 `isDark` 改成 `true`/`false` 即可；
  想换颜色则替换对应的 `lightXxx` / `darkXxx` 色值（可用 material-color-utilities 从任意种子色生成）。
- **字体**：所有文字使用统一的字体，在 `Md3Theme.qml` 的 `fontFamily` 一处修改即可全组件生效；
  设为 `""` 则回退到系统默认字体（如 `"Noto Sans CJK SC"`）。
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
