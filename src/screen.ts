import {
  BoxRenderable, ImageRenderable, TextRenderable, bold, fg, t,
  type CliRenderer, type ImageRenderProtocol, type StyledText,
} from "@opentui/core"
import { clean, type Entry } from "./library.ts"

const ink = "#e5edf5"
const panel = "#1c2531"
const muted = "#9caec1"
const mint = "#6ee7c1"
const amber = "#ffc98a"
const accent = fg(mint)

export class Screen {
  readonly renderer: CliRenderer
  readonly image: ImageRenderable
  private readonly title: TextRenderable
  private readonly counter: TextRenderable
  private readonly footer: TextRenderable
  private readonly track: TextRenderable
  private readonly lines: TextRenderable[] = []
  private readonly root: BoxRenderable

  constructor(renderer: CliRenderer, protocol: ImageRenderProtocol, scroll: (down: boolean) => void) {
    this.renderer = renderer
    this.root = new BoxRenderable(renderer, {
      width: "100%", height: "100%", backgroundColor: "#10141b",
      onMouseScroll: e => {
        if (e.scroll?.direction === "down" || e.scroll?.direction === "up") scroll(e.scroll.direction === "down")
      },
    })
    renderer.root.add(this.root)
    this.image = new ImageRenderable(renderer, {
      position: "absolute", top: 1, left: 0, fit: "fit", protocol, visible: false,
    })
    this.root.add(this.image)
    this.title = this.line(panel)
    this.counter = this.line(panel)
    this.counter.textAlign = "right"
    this.counter.fg = mint
    this.track = this.line()
    this.footer = this.line(panel)
    this.footer.fg = muted
  }

  private line(bg?: string) {
    const line = new TextRenderable(this.renderer, {
      position: "absolute", left: 0, height: 1, width: "100%", bg, fg: ink,
      selectable: false, wrapMode: "none", truncate: true,
    })
    this.root.add(line)
    return line
  }

  get width() { return this.renderer.width }
  get height() { return this.renderer.height }
  get rows() { return Math.max(1, this.height - 3) }

  frame(title: string, count: string, footer: string | StyledText, progress = 0, full = false) {
    this.image.width = Math.max(1, this.width)
    this.image.height = full ? this.height : this.rows
    this.image.top = full ? 0 : 1
    this.image.visible = false
    this.lines.forEach(line => { line.visible = false })
    this.title.visible = this.counter.visible = this.footer.visible = !full
    this.track.visible = !full && progress > 0
    if (full) return

    const size = Math.min(this.width, count.length + 2)
    this.counter.left = this.width - size
    this.counter.width = size
    this.counter.content = count + " "
    this.title.width = Math.max(0, this.width - size)
    this.title.content = t` ${accent(bold("折页"))}  ${clean(title)}`
    this.footer.top = this.height - 1
    this.footer.content = footer
    if (progress > 0) {
      const n = Math.max(1, Math.round(this.width * progress))
      this.track.top = this.height - 2
      this.track.content = t`${accent("━".repeat(n))}${fg("#354456")("─".repeat(this.width - n))}`
    }
  }

  private row(y: number, text: string | StyledText, center = false, selected = false) {
    if (y < 0 || y >= this.rows) return
    const line = this.lines[y] ??= this.line()
    line.top = y + 1
    line.textAlign = center ? "center" : "left"
    line.bg = selected ? "#23403f" : "transparent"
    line.content = text
    line.visible = true
  }

  message(text: string, error = false) {
    this.row(Math.floor(this.rows / 2), t`${fg(error ? amber : mint)(clean(text))}`, true)
  }

  library(items: Entry[], index: number) {
    const padding = this.rows >= 6 ? 1 : 0
    const limit = this.rows - padding
    const start = Math.max(0, Math.min(index - Math.floor(limit / 2), items.length - limit))
    items.slice(start, start + limit).forEach(({ name, directory }, offset) => {
      const active = start + offset === index
      const tag = directory ? (name === ".." ? "返回" : "目录") : "漫画"
      const text = name === ".." ? "上一级" : clean(name)
      this.row(offset + padding,
        t` ${accent(active ? "▸" : " ")}  ${fg(directory ? muted : mint)(tag)}   ${active ? bold(text) : text}`,
        false, active)
    })
    if (!items.some(item => item.name !== "..")) this.row(padding + 2, "  暂无 CBZ 或 ZIP 文件")
  }

  help() {
    const keys = [
      ["← → / 空格", "上一页、下一页"],
      ["↑ ↓ / 滚轮", "滚动，整页时翻页"],
      ["A D", "向左、向右平移"],
      ["+ − / 0", "缩放、还原"],
      ["W / F", "适宽、整页"],
      ["G / 数字", "跳页，回车确认"],
      ["Home / End", "第一页、最后一页"],
      ["Tab", "隐藏或显示工具栏"],
      ["Esc / Q", "返回书架、退出"],
    ]
    const y = Math.max(0, Math.floor((this.rows - keys.length) / 2))
    keys.forEach(([key, description], i) => this.row(y + i, t`    ${accent(key)}   ${description}`))
  }
}
