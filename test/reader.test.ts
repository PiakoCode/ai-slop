import { strict as assert } from "node:assert"
import { mkdtemp, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { test, type TestContext } from "node:test"
import { setTimeout as delay } from "node:timers/promises"
import { createTestRenderer } from "@opentui/core/testing"
import { zipSync } from "fflate"
import sharp from "sharp"
import { clean, resumePage } from "../src/library.ts"
import { Reader } from "../src/reader.ts"

async function setup(t: TestContext) {
  const dir = await mkdtemp(join(tmpdir(), "cbz-test-"))
  const path = join(dir, "试读.cbz")
  const png = await sharp({
    create: { width: 120, height: 480, channels: 3, background: "#ff6600" },
  }).png().toBuffer()
  await writeFile(path, zipSync({
    "10.png": png, "2.png": Buffer.from("bad"), "1.png": png,
  }))
  const view = await createTestRenderer({ width: 80, height: 24, useMouse: true, consoleMode: "disabled", externalOutputMode: "passthrough" })
  const reader = new Reader(view.renderer, "blocks", join(dir, ".history"))
  t.after(async () => {
    await view.dispose()
    await rm(dir, { force: true, recursive: true })
  })
  async function frame(expected: RegExp) {
    let output = ""
    for (let i = 0; i < 100; i++) {
      await view.flush()
      output = view.captureCharFrame()
      if (expected.test(output) && !output.includes("正在")) return output
      await delay(5)
    }
    assert.fail(output)
  }
  return { dir, path, reader, view, frame, keys: view.mockInput }
}

test("browse, read, skip a broken page, jump and resume", async t => {
  const { dir, path, reader, frame, keys } = await setup(t)
  await reader.browse(dir)
  await frame(/试读.cbz/)
  keys.pressArrow("down")
  keys.pressEnter()
  await frame(/1 \/ 3/)
  assert.equal(reader.screen.image.image?.height, 480)
  keys.pressArrow("right")
  await frame(/解码失败/)
  keys.pressKey(" ")
  await frame(/10.png/)
  keys.pressKey("g")
  keys.pressKey("1")
  keys.pressEnter()
  await frame(/1 \/ 3/)
  keys.pressKey("END")
  await frame(/3 \/ 3/)
  keys.pressEscape()
  await frame(/选择/)
  assert.equal(resumePage(join(dir, ".history"), path), 3)
  keys.pressEnter()
  await frame(/3 \/ 3/)
})

test("crop, zoom, pan, resize and return from help and full screen", async t => {
  const { path, reader, frame, keys, view } = await setup(t)
  await reader.open(path)
  await frame(/整页/)
  const ui = reader.screen.image
  assert.equal(ui.crop?.height, 480)
  keys.pressKey("w")
  await frame(/适宽/)
  assert.equal(ui.crop?.height, 63)
  keys.pressArrow("down")
  assert.ok(ui.crop!.top > 0)
  keys.pressKey("+")
  await frame(/125%/)
  assert.equal(ui.crop?.width, 96)
  keys.pressKey("a")
  assert.equal(ui.crop?.left, 0)
  keys.pressTab()
  await view.flush()
  assert.equal(ui.height, 24)
  assert.doesNotMatch(view.captureCharFrame(), /折页/)
  keys.pressTab()
  keys.pressKey("?")
  await frame(/快捷键/)
  keys.pressEscape()
  view.resize(40, 12)
  await frame(/125%/)
  assert.equal(ui.crop?.height, 43)
  keys.pressKey("f")
  await frame(/整页/)
  assert.equal(ui.crop?.height, 480)
})

test("only the latest requested page is shown after fast navigation", async t => {
  const { path, reader, frame, keys, view } = await setup(t)
  await reader.open(path)
  keys.pressArrow("right")
  keys.pressArrow("right")
  await frame(/3 \/ 3/)
  assert.ok(reader.screen.image.image)
  keys.pressKey("HOME")
  keys.pressEscape()
  await frame(/选择/)
  await delay(20)
  await view.flush()
  assert.equal(reader.screen.image.image, null)
  assert.equal(clean("test\x1b\n.cbz"), "test  .cbz")
})

test("mouse wheel turns pages, quit saves progress and an explicit page overrides it", async t => {
  const { dir, path, reader, frame, keys, view } = await setup(t)
  await reader.open(path, 3)
  await frame(/3 \/ 3/)
  await view.mockMouse.scroll(40, 10, "up")
  await frame(/2 \/ 3/)
  keys.pressKey("q")
  await view.renderer.closed
  assert.equal(resumePage(join(dir, ".history"), path), 2)
})

test("an invalid archive reports an error and Esc returns to its folder", async t => {
  const { dir, reader, frame, keys } = await setup(t)
  const path = join(dir, "损坏.cbz")
  await writeFile(path, "bad zip")
  await reader.open(path)
  await frame(/无法打开漫画压缩包/)
  keys.pressEscape()
  await frame(/试读.cbz/)
})
