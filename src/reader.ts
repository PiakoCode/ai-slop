import { basename, dirname, resolve } from "node:path"
import { NativeImage, fg, t, type CliRenderer, type ImageRenderProtocol, type KeyEvent } from "@opentui/core"
import { openBook, type Book } from "./archive.ts"
import { decodePage, pageCrop } from "./image.ts"
import { clean, listBooks, resumePage, savePage, type Entry } from "./library.ts"
import { Screen } from "./screen.ts"

const clamp = (n: number, max = 1) => Math.max(0, Math.min(n, max))
const reason = (error: unknown) => clean(error instanceof Error ? error.message : String(error))
const key = fg("#6ee7c1")

export class Reader {
  readonly screen: Screen
  saveError = ""
  private renderer: CliRenderer
  private history?: string
  private path = ""
  private items: Entry[] = []
  private selected = 0
  private book?: Book
  private page = 0
  private mode: "fit" | "width" = "fit"
  private zoom = 1
  private x = 0.5
  private y = 0
  private full = false
  private help = false
  private jump?: string
  private error = ""
  private busy = false
  private generation = 0
  private pending?: number
  private decoding = false

  constructor(renderer: CliRenderer, protocol: ImageRenderProtocol = "auto", history?: string) {
    this.renderer = renderer
    this.history = history
    this.screen = new Screen(renderer, protocol, down => this.navigate(down ? "down" : "up"))
    renderer.on("resize", () => this.render())
    renderer.on("capabilities", () => this.render())
    renderer.keyInput.on("keypress", event => this.handle(event))
    renderer.once("destroy", () => this.close())
  }

  private close() {
    this.generation++
    this.pending = undefined
    if (this.book) {
      try {
        savePage(this.history, this.path, this.page + 1)
      } catch (error) {
        this.saveError = reason(error)
      }
      this.book.close()
      this.book = undefined
    }
    this.jump = undefined
    this.help = this.full = false
    this.error = ""
    if (!this.screen.image.isDestroyed) this.screen.image.source = undefined
  }

  async browse(folder: string, highlight?: string) {
    this.close()
    const id = this.generation
    this.path = folder
    this.busy = true
    this.items = []
    this.selected = 0
    this.render()
    try {
      const items = await listBooks(folder)
      if (id !== this.generation) return
      this.items = items
      this.selected = Math.max(0, items.findIndex(entry => entry.name === highlight))
    } catch (error) {
      if (id === this.generation) this.error = reason(error)
    } finally {
      if (id === this.generation) {
        this.busy = false
        this.render()
      }
    }
  }

  async open(path: string, page?: number) {
    this.close()
    const id = this.generation
    this.path = path
    this.items = []
    this.busy = true
    this.render()
    try {
      const book = await openBook(path)
      if (id !== this.generation) return book.close()
      this.book = book
      this.busy = false
      this.zoom = 1
      this.showPage((page ?? resumePage(this.history, path)) - 1)
    } catch (error) {
      if (id !== this.generation) return
      this.busy = false
      this.error = reason(error)
      this.render()
    }
  }

  private showPage(index: number) {
    if (!this.book) return
    this.page = clamp(index, this.book.pages.length - 1)
    this.x = 0.5
    this.y = 0
    this.error = ""
    this.screen.image.source = undefined
    this.screen.image.crop = undefined
    this.pending = ++this.generation
    this.render()
    if (!this.decoding) void this.loadPages()
  }

  // Coalesce rapid key repeats. Only one decompression and decode may run at a time.
  private async loadPages() {
    this.decoding = true
    try {
      while (this.pending !== undefined && this.book) {
        const id = this.pending
        this.pending = undefined
        try {
          const bytes = await this.book.read(this.page)
          if (id !== this.generation) continue
          const { data, width, height } = await decodePage(bytes)
          if (id !== this.generation) continue
          const image = this.screen.image
          const native = NativeImage.fromRgba(data, width, height)
          try {
            image.source = native
            await image.loadPromise
            if (id === this.generation && image.loadError) throw image.loadError
          } finally {
            native.dispose()
          }
        } catch (error) {
          if (id === this.generation) this.error = reason(error)
        }
        if (id === this.generation) this.render()
      }
    } finally {
      this.decoding = false
    }
  }

  private handle(event: KeyEvent) {
    const name = event.shift && event.name === "/" ? "?" : event.name
    if (name === "q" || (name === "c" && event.ctrl)) return this.renderer.destroy()
    if (event.ctrl || event.meta) return
    this.navigate(name)
  }

  private navigate(name: string) {
    if (this.busy) return
    if (this.help) {
      this.help = false
      return this.render()
    }
    if (name === "?" || name === "f1") {
      this.help = true
      return this.render()
    }
    if (!this.book) {
      const selected = this.items[this.selected]
      if (["backspace", "left", "escape"].includes(name)) {
        void this.browse(dirname(this.path), basename(this.path))
      } else if ((name === "return" || name === "right") && selected) {
        const path = resolve(this.path, selected.name)
        if (selected.directory) void this.browse(path, selected.name === ".." ? basename(this.path) : undefined)
        else void this.open(path)
      } else {
        const step = Math.max(1, this.screen.rows - 1)
        const offsets: Record<string, number> = {
          up: -1, k: -1, down: 1, j: 1, pageup: -step, pagedown: step,
          home: -this.items.length, end: this.items.length,
        }
        this.selected = clamp(this.selected + (offsets[name] ?? 0), this.items.length - 1)
        this.render()
      }
      return
    }

    if (this.jump !== undefined) {
      if (/^\d$/.test(name)) this.jump = (this.jump + name).slice(0, 8)
      if (name === "backspace") this.jump = this.jump.slice(0, -1)
      if (name === "escape") this.jump = undefined
      if (name === "return" && this.jump) {
        const page = Number(this.jump)
        if (page > 0 && page <= this.book.pages.length) {
          this.jump = undefined
          return this.showPage(page - 1)
        }
      }
      return this.render()
    }

    switch (name) {
      case "escape": case "b": return void this.browse(dirname(this.path), basename(this.path))
      case "left": case "h": case "pageup": return this.turn(-1)
      case "right": case "l": case "pagedown": case "space": return this.turn(1)
      case "home": return this.showPage(0)
      case "end": return this.showPage(this.book.pages.length - 1)
      case "g": this.jump = ""; break
      case "tab": this.full = !this.full; break
      case "w": case "f": case "0":
        if (name !== "0") this.mode = name === "w" ? "width" : "fit"
        this.zoom = 1
        this.x = 0.5
        this.y = 0
        break
      case "=": case "+": this.zoom = Math.min(8, this.zoom * 1.25); break
      case "-": this.zoom = Math.max(1, this.zoom / 1.25); break
      case "a": case "d": case "up": case "down": case "j": case "k":
        this.pan(name)
        break
      default:
        if (/^[1-9]$/.test(name)) this.jump = name
        else return
    }
    this.render()
  }

  private turn(delta: number) {
    if (this.book && this.page + delta >= 0 && this.page + delta < this.book.pages.length) {
      this.showPage(this.page + delta)
    }
  }

  private pan(name: string) {
    const { image, crop } = this.screen.image
    const horizontal = name === "a" || name === "d"
    const delta = ["a", "up", "k"].includes(name) ? -1 : 1
    if (horizontal) {
      if (image && crop && crop.width < image.width) {
        this.x = clamp(this.x + delta * 0.3 * crop.width / (image.width - crop.width))
      }
    } else if (image && crop && crop.height < image.height) {
      this.y = clamp(this.y + delta * 0.3 * crop.height / (image.height - crop.height))
    } else {
      this.turn(delta)
    }
  }

  private render() {
    if (this.renderer.isDestroyed) return
    const ui = this.screen
    if (ui.width < 24 || ui.height < 6) {
      ui.frame("", "", " Q 退出")
      return ui.message("请放大终端", true)
    }
    if (this.help) {
      ui.frame("快捷键", "?", " 按任意键返回")
      return ui.help()
    }
    if (!this.book) {
      const count = this.items.filter(item => !item.directory).length
      ui.frame(this.path, count + " CBZ", t` ${key("↑↓")} 选择  ${key("Enter")} 打开  ${key("←")} 上级  ${key("Q")} 退出`)
      if (this.busy) return ui.message("正在打开…")
      if (this.error) return ui.message(this.error + "  ·  Esc 返回", true)
      return ui.library(this.items, this.selected)
    }

    const pages = this.book.pages
    const count = (this.page + 1) + " / " + pages.length
    const full = this.full && this.jump === undefined && !this.error
    const mode = this.mode === "fit" ? "整页" : "适宽"
    const status = mode + " " + Math.round(this.zoom * 100) + "%"
    const invalid = this.jump && (+this.jump < 1 || +this.jump > pages.length)
    const footer = this.jump !== undefined
      ? t` ${key("跳到")} ${this.jump}▏  ${invalid ? "请输入 1–" + pages.length : "Enter 确认  Esc 取消"}`
      : t` ${key(status)}  ${ui.width >= 64 ? ui.image.effectiveProtocol + "   " : ""}${key("← →")} 翻页  ${key("?")} 帮助  ${key("Q")} 退出  ${ui.width >= 50 ? " Esc 书架" : ""}`
    const title = basename(this.path) + "  /  " + pages[this.page]
    ui.frame(title, count, footer, (this.page + 1) / pages.length, full)
    if (this.error) return ui.message(this.error + "  ·  ← → 切换页面", true)
    const image = ui.image.image
    if (!image) return ui.message("正在读取…")
    const aspect = ui.width / ((full ? ui.height : ui.rows) * ui.image.cellAspectRatio)
    ui.image.crop = pageCrop(image.width, image.height, aspect, this.mode, this.zoom, this.x, this.y)
    ui.image.visible = true
  }
}
