import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';
import { crc32 } from 'node:zlib';
import { strToU8, zipSync } from 'fflate';
import { openBook } from '../src/archive.ts';

async function writeArchive(t: TestContext, bytes: Uint8Array): Promise<string> {
  const directory = await mkdtemp(join(tmpdir(), 'cbz-archive-'));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const path = join(directory, '漫画.cbz');
  await writeFile(path, bytes);
  return path;
}

function centralDirectoryOffset(zip: Buffer): number {
  // These fflate fixtures have no ZIP comment or ZIP64 records.
  return zip.readUInt32LE(zip.length - 6);
}

test('lists visible image paths in natural order and reads stored and deflated pages', async (t) => {
  const path = await writeArchive(t, zipSync({
    '章节/页10.TIFF': strToU8('十'),
    '章节/页2.jpeg': [strToU8('二'), { level: 0 }],
    '章节/页1.JPG': strToU8('一'),
    '章节/页3.png': strToU8('三'),
    '章节/页4.gif': strToU8('四'),
    '章节/页5.webp': strToU8('五'),
    '章节\\页6.avif': strToU8('六'),
    '章节/页7.tif': strToU8('七'),
    '.封面.jpg': strToU8('hidden'),
    '章节/.草稿/页8.jpg': strToU8('hidden'),
    '__MACOSX/章节/页8.jpg': strToU8('metadata'),
    '隐藏属性.jpg': [strToU8('hidden'), { attrs: 2 }],
    '目录.png/': new Uint8Array(),
    '链接.jpg': [strToU8('章节/页1.JPG'), { os: 3, attrs: 0xa1ff0000 }],
    '章节/../页8.jpg': strToU8('parent traversal'),
    '/页8.jpg': strToU8('absolute path'),
    'C:\\页8.jpg': strToU8('drive path'),
    '章节/说明.txt': strToU8('text'),
  }));

  const book = await openBook(path);
  try {
    assert.deepEqual(book.pages, [
      '章节/页1.JPG', '章节/页2.jpeg', '章节/页3.png', '章节/页4.gif',
      '章节/页5.webp', '章节/页6.avif', '章节/页7.tif', '章节/页10.TIFF',
    ]);
    assert.deepEqual(await Promise.all([book.read(7), book.read(0), book.read(1)]), [
      Buffer.from('十'), Buffer.from('一'), Buffer.from('二'),
    ]);
  } finally {
    book.close();
  }
});

test('decodes unflagged GB18030 and honors a valid Unicode path field', async (t) => {
  const unicodeName = Buffer.from('章节/封面.png');
  const unicodePath = Buffer.alloc(5 + unicodeName.length);
  unicodePath[0] = 1;
  unicodePath.writeUInt32LE(crc32('cover.png'), 1);
  unicodeName.copy(unicodePath, 5);

  const zip = Buffer.from(zipSync({
    'abc.jpg': strToU8('legacy'),
    'cover.png': [strToU8('unicode'), { extra: { 0x7075: unicodePath } }],
  }));
  const legacyName = Buffer.from([0xd2, 0xb3, ...Buffer.from('2.jpg')]); // 页2.jpg in GB18030
  legacyName.copy(zip, 30);
  legacyName.copy(zip, centralDirectoryOffset(zip) + 46);

  const book = await openBook(await writeArchive(t, zip));
  try {
    assert.deepEqual(new Set(book.pages), new Set(['页2.jpg', '章节/封面.png']));
    assert.deepEqual(await book.read(book.pages.indexOf('页2.jpg')), Buffer.from('legacy'));
  } finally {
    book.close();
  }
});

test('rejects invalid paths, invalid ZIPs, and archives with no visible images', async (t) => {
  const nonZip = await writeArchive(t, strToU8('not a ZIP'));
  const noImages = await writeArchive(t, zipSync({ '.hidden.png': strToU8('hidden') }));
  const brokenDirectory = Buffer.from(zipSync({ '1.png': strToU8('image') }));
  brokenDirectory.writeUInt32LE(0, centralDirectoryOffset(brokenDirectory));

  await assert.rejects(openBook(''), /路径无效/);
  await assert.rejects(openBook(join(nonZip, 'missing')), /无法访问/);
  await assert.rejects(openBook(nonZip), /无法打开漫画压缩包/);
  await assert.rejects(openBook(noImages), /没有可用的图片/);
  await assert.rejects(openBook(await writeArchive(t, brokenDirectory)), /无法读取漫画压缩包目录/);
});

test('rejects invalid indices and allows repeated close', async (t) => {
  const path = await writeArchive(t, zipSync({ '1.png': strToU8('first') }));
  const book = await openBook(path);
  try {
    for (const index of [-1, 0.5, 1, NaN, Infinity]) {
      await assert.rejects(book.read(index), { name: 'RangeError', message: /页码超出范围/ });
    }
  } finally {
    book.close();
  }
  book.close();
  await assert.rejects(book.read(0), /已关闭/);
});

test('checks uncompressed size when reading and leaves other pages accessible', async (t) => {
  const zip = Buffer.from(zipSync({
    '1.png': strToU8('oversized'),
    '2.png': strToU8('underreported'),
    '3.png': strToU8('valid'),
  }));
  const first = centralDirectoryOffset(zip);
  const second = first + 46 + Buffer.byteLength('1.png');
  zip.writeUInt32LE(64 * 1024 * 1024 + 1, first + 24);
  zip.writeUInt32LE(1, second + 24);

  const book = await openBook(await writeArchive(t, zip));
  try {
    assert.deepEqual(book.pages, ['1.png', '2.png', '3.png']);
    await assert.rejects(book.read(0), /解压大小超过 64 MiB/);
    await assert.rejects(book.read(1), /无法解压图片/);
    assert.deepEqual(await book.read(2), Buffer.from('valid'));
  } finally {
    book.close();
  }
});

test('detects a corrupt image during read', async (t) => {
  const zip = Buffer.from(zipSync({ '1.png': strToU8('original') }, { level: 0 }));
  zip[30 + Buffer.byteLength('1.png')] ^= 1;

  const book = await openBook(await writeArchive(t, zip));
  try {
    assert.deepEqual(book.pages, ['1.png']);
    await assert.rejects(book.read(0), /图片校验失败/);
  } finally {
    book.close();
  }
});
