import { createHash, randomUUID } from "node:crypto"
import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs"
import { readdir } from "node:fs/promises"
import { homedir } from "node:os"
import { dirname, join } from "node:path"

export interface Entry {
  name: string
  directory: boolean
}

const collator = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" })

export async function listBooks(folder: string): Promise<Entry[]> {
  const files = await readdir(folder, { withFileTypes: true })
  const items = files
    .filter(file => !file.name.startsWith(".") &&
      (file.isDirectory() || (file.isFile() && /\.(cbz|zip)$/i.test(file.name))))
    .map(file => ({ name: file.name, directory: file.isDirectory() }))
    .sort((a, b) => Number(b.directory) - Number(a.directory) || collator.compare(a.name, b.name))
  if (dirname(folder) !== folder) items.unshift({ name: "..", directory: true })
  return items
}

// One file per book lets separate instances save progress independently.
export function progressDir() {
  return join(process.env.XDG_STATE_HOME || join(homedir(), ".local", "state"), "cbz-reader")
}

function recordPath(folder: string, book: string) {
  return join(folder, createHash("sha256").update(book).digest("hex") + ".json")
}

export function resumePage(folder: string | undefined, book: string): number {
  if (!folder) return 1
  try {
    const { page } = JSON.parse(readFileSync(recordPath(folder, book), "utf8"))
    if (Number.isSafeInteger(page) && page > 0) return page
  } catch {
    // A missing or damaged record should never stop the reader from opening.
  }
  return 1
}

export function savePage(folder: string | undefined, book: string, page: number) {
  if (!folder) return
  mkdirSync(folder, { recursive: true, mode: 0o700 })
  const target = recordPath(folder, book)
  const tmp = target + "." + randomUUID()
  writeFileSync(tmp, JSON.stringify({ page }), { mode: 0o600, flag: "wx" })
  renameSync(tmp, target)
}

export function clean(text: string) {
  return text.replace(/[\p{Cc}\p{Zl}\p{Zp}\u202a-\u202e\u2066-\u2069]/gu, " ")
}
