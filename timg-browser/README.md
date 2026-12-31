# timg-browser

基于 `timg` 的终端图片浏览器，支持键盘和鼠标切图、动图循环和幻灯片播放。

![timg-browser 在终端中浏览图片的示例](screenshot.png)

## 安装

需要 Python 3 和 `timg`，并在交互式终端中运行。要在任意目录使用，可将脚本安装到 `PATH` 中的目录，例如 `~/.local/bin`：

```sh
install -Dm755 timg-browser ~/.local/bin/timg-browser
```

## 使用

```sh
timg-browser                          # 浏览当前目录
timg-browser ~/Pictures/11.png        # 从指定图片开始浏览同目录
timg-browser -r --slideshow=3 ~/Pictures  # 递归浏览，每 3 秒切换
```

用 `←` / `→` 或鼠标滚轮切图，按空格键开始或暂停幻灯片，按 `?` 查看快捷键，按 `q` 退出。命令行选项见 `timg-browser --help`。
