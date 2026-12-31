import assert from "node:assert/strict";
import test from "node:test";
import sharp from "sharp";
import { decodePage, pageCrop } from "../src/image.ts";

test("decodePage adds opaque alpha to RGB pixels", async () => {
  const bytes = await sharp(Buffer.from([12, 34, 56, 78, 90, 123]), {
    raw: { width: 2, height: 1, channels: 3 },
  }).png().toBuffer();

  assert.deepEqual(await decodePage(bytes), {
    data: Buffer.from([12, 34, 56, 255, 78, 90, 123, 255]),
    width: 2,
    height: 1,
  });
});

test("decodePage applies EXIF orientation and preserves alpha", async () => {
  const bytes = await sharp(Buffer.from([255, 0, 0, 96, 0, 255, 0, 255]), {
    raw: { width: 1, height: 2, channels: 4 },
  }).withMetadata({ orientation: 6 }).png().toBuffer();

  assert.deepEqual(await decodePage(bytes), {
    data: Buffer.from([0, 255, 0, 255, 255, 0, 0, 96]),
    width: 2,
    height: 1,
  });
});

test("decodePage returns only the first frame of an animated GIF", async () => {
  const bytes = await sharp(Buffer.from([255, 0, 0, 0, 255, 0]), {
    raw: { width: 1, height: 2, channels: 3, pageHeight: 1 },
  }).gif().toBuffer();

  assert.equal((await sharp(bytes).metadata()).pages, 2);
  assert.deepEqual(await decodePage(bytes), {
    data: Buffer.from([255, 0, 0, 255]),
    width: 1,
    height: 1,
  });
});

test("decodePage reports malformed input and the pixel limit in Chinese", async () => {
  await assert.rejects(decodePage(Buffer.from("invalid image")), {
    message: "页面图像解码失败",
  });

  const oversized = Buffer.from(
    '<svg xmlns="http://www.w3.org/2000/svg" width="8000" height="6000"></svg>',
  );
  await assert.rejects(decodePage(oversized), { message: "页面图像超过像素上限" });
});

test("pageCrop shows the whole page at base fit for either orientation", () => {
  assert.deepEqual(pageCrop(600, 1200, 1.5, "fit", 1, 1, 1), {
    left: 0, top: 0, width: 600, height: 1200,
  });
  assert.deepEqual(pageCrop(1200, 600, 0.5, "fit", 1, 0, 0), {
    left: 0, top: 0, width: 1200, height: 600,
  });
});

test("pageCrop zooms from the fit scale, accounting for unused viewport space", () => {
  assert.deepEqual(pageCrop(600, 1200, 1.5, "fit", 2, 1, 0.5), {
    left: 0, top: 300, width: 600, height: 600,
  });
  assert.deepEqual(pageCrop(1200, 600, 0.5, "fit", 2, 0.5, 1), {
    left: 300, top: 0, width: 600, height: 600,
  });
  assert.deepEqual(pageCrop(600, 1200, 1.5, "fit", 4, 1, 1), {
    left: 150, top: 900, width: 450, height: 300,
  });
});

test("pageCrop fits short pages to width and clips tall pages vertically", () => {
  assert.deepEqual(pageCrop(1200, 300, 2, "width", 1, 1, 1), {
    left: 0, top: 0, width: 1200, height: 300,
  });
  assert.deepEqual(pageCrop(1200, 900, 2, "width", 1, 1, 1), {
    left: 0, top: 300, width: 1200, height: 600,
  });
});

test("pageCrop maps each scroll position to its available range", () => {
  assert.deepEqual(pageCrop(1200, 900, 2, "width", 2, 0, 0), {
    left: 0, top: 0, width: 600, height: 300,
  });
  assert.deepEqual(pageCrop(1200, 900, 2, "width", 2, 0.25, 0.75), {
    left: 150, top: 450, width: 600, height: 300,
  });
  assert.deepEqual(pageCrop(1200, 900, 2, "width", 2, 1, 1), {
    left: 600, top: 600, width: 600, height: 300,
  });
});

test("pageCrop rounds fractional rectangles and keeps a minimum of one pixel", () => {
  assert.deepEqual(pageCrop(7, 5, 1, "width", 2, 0.5, 0.5), {
    left: 2, top: 1, width: 4, height: 4,
  });
  assert.deepEqual(pageCrop(3, 5, 2, "fit", 100, 1, 1), {
    left: 2, top: 4, width: 1, height: 1,
  });
});
