import { stat } from "node:fs/promises"
import { resolve } from "node:path"
import { parseArgs } from "node:util"
import { clean, progressDir } from "./library.ts"

const help = `折页  /  CBZ Reader

用法    npm start -- [选项] [漫画.cbz 或目录]

  -p, --page N         从指定页开始（从 1 计）
      --protocol MODE  auto、kitty、sixel 或 blocks
      --no-history     本次不读写阅读进度
  -h, --help           显示帮助

不传路径时浏览当前目录。阅读中按 ? 查看快捷键，按 q 退出。`

async function main() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      page: { type: "string", short: "p" },
      protocol: { type: "string", default: "auto" },
      "no-history": { type: "boolean" },
      help: { type: "boolean", short: "h" },
    },
  })
  if (values.help) return console.log(help)
  if (positionals.length > 1) throw new Error("每次请指定一个文件或目录")
  const page = values.page === undefined ? undefined : Number(values.page)
  if (page !== undefined && (!Number.isSafeInteger(page) || page < 1)) {
    throw new Error("起始页必须是正整数")
  }
  const protocol = values.protocol
  if (protocol !== "auto" && protocol !== "kitty" && protocol !== "sixel" && protocol !== "blocks") {
    throw new Error("图像协议必须是 auto、kitty、sixel 或 blocks")
  }
  const path = resolve(positionals[0] ?? ".")
  const info = await stat(path)
  if (!info.isDirectory() && !info.isFile()) throw new Error("请选择普通文件或目录")
  if (!process.stdin.isTTY || !process.stdout.isTTY) throw new Error("请在交互式终端中运行")
  const { createCliRenderer } = await import("@opentui/core")
  const { Reader } = await import("./reader.ts")
  const renderer = await createCliRenderer({
    backgroundColor: "#10141b", consoleMode: "disabled", exitOnCtrlC: true,
    useMouse: true, enableMouseMovement: false,
  })
  try {
    const reader = new Reader(renderer, protocol, values["no-history"] ? undefined : progressDir())
    if (info.isDirectory()) await reader.browse(path)
    else await reader.open(path, page)
    await renderer.closed
    if (reader.saveError) throw new Error("无法保存阅读进度 " + reader.saveError)
  } finally {
    renderer.destroy()
  }
}

main().catch(error => {
  console.error("折页 · " + clean(error.message))
  process.exitCode = 1
})
