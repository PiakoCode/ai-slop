import { isAscii, isUtf8 } from 'node:buffer';
import { stat } from 'node:fs/promises';
import { crc32 } from 'node:zlib';
import { getFileNameLowLevel, openPromise, validateFileName } from 'yauzl';
import type { Entry } from 'yauzl';

export interface Book {
  pages: string[];
  read(index: number): Promise<Buffer>;
  close(): void;
}

const MAX_PAGE_BYTES = 64 * 1024 * 1024;
const MAX_DIRECTORY_BYTES = 64 * 1024 * 1024;
const MAX_ENTRIES = 100_000;
const IMAGE_EXTENSION = /\.(?:jpe?g|png|gif|webp|avif|tiff?)$/i;
const UTF8_FLAG = 0x800;
const HAN = /\p{Script=Han}/u;
const collator = new Intl.Collator('zh-CN', { numeric: true, sensitivity: 'base' });
const gb18030 = new TextDecoder('gb18030', { fatal: true });

function decodeName(entry: Entry): string {
  const { fileNameRaw, generalPurposeBitFlag, extraFields } = entry;
  const unicodePath = extraFields.find(({ id, data }) =>
    id === 0x7075 && data.length >= 6 && data[0] === 1 &&
    data.readUInt32LE(1) === crc32(fileNameRaw) && isUtf8(data.subarray(5)),
  );
  if (unicodePath) return unicodePath.data.toString('utf8', 5);
  if ((generalPurposeBitFlag & UTF8_FLAG) || isAscii(fileNameRaw)) {
    return fileNameRaw.toString('utf8');
  }

  const utf8 = isUtf8(fileNameRaw) ? fileNameRaw.toString('utf8') : undefined;
  if (utf8 && HAN.test(utf8)) return utf8;

  // Unmarked legacy Chinese names can also form valid UTF-8, including GBK's 页.
  try {
    const legacy = gb18030.decode(fileNameRaw);
    return HAN.test(legacy) ? legacy : (utf8 ?? legacy);
  } catch {
    return utf8 ?? getFileNameLowLevel(generalPurposeBitFlag, fileNameRaw, [], true);
  }
}

function isImage(name: string, entry: Entry): boolean {
  if (!IMAGE_EXTENSION.test(name) || validateFileName(name) || /[\x00-\x1f\x7f-\x9f]/.test(name)) {
    return false;
  }
  // ZIP attributes can mark hidden files, directories, and Unix special files.
  const attributes = entry.externalFileAttributes;
  const unixType = (attributes >>> 16) & 0xf000;
  if ((attributes & 0x12) || (unixType !== 0 && unixType !== 0x8000)) return false;

  return name.split('/').every((part) => !part.startsWith('.') && part.toLowerCase() !== '__macosx');
}

export async function openBook(path: string): Promise<Book> {
  if (typeof path !== 'string' || path.length === 0 || path.includes('\0')) {
    throw new Error('漫画压缩包路径无效');
  }
  const info = await stat(path).catch((cause: unknown) => {
    throw new Error('无法访问漫画压缩包', { cause });
  });
  if (!info.isFile()) throw new Error('漫画压缩包路径必须指向普通文件');

  const zip = await openPromise(path, { autoClose: false, decodeStrings: false, validateEntrySizes: true })
    .catch((cause: unknown) => {
      throw new Error('无法打开漫画压缩包', { cause });
    });
  let archiveError: Error | undefined;
  // Keep an error listener after the entry iterator detaches, including during close.
  zip.on('error', (cause: Error) => {
    archiveError = new Error('无法读取漫画压缩包目录', { cause });
  });

  const images: { name: string; entry: Entry }[] = [];
  let directoryBytes = 0;
  try {
    if (zip.entryCount > MAX_ENTRIES) throw new Error('漫画压缩包条目过多');
    for await (const entry of zip.eachEntry()) {
      directoryBytes += 46 + entry.fileNameLength + entry.extraFieldLength + entry.fileCommentLength;
      if (directoryBytes > MAX_DIRECTORY_BYTES) throw new Error('漫画压缩包目录过大');

      const name = decodeName(entry).replaceAll('\\', '/');
      if (isImage(name, entry)) images.push({ name, entry });
    }
    if (images.length === 0) throw new Error('漫画压缩包中没有可用的图片');
  } catch (cause) {
    zip.close();
    throw archiveError ?? cause;
  }

  images.sort((a, b) => collator.compare(a.name, b.name));

  return {
    pages: images.map(({ name }) => name),
    async read(index) {
      if (!zip.isOpen) throw new Error('漫画压缩包已关闭');
      if (!Number.isInteger(index) || index < 0 || index >= images.length) {
        throw new RangeError('页码超出范围');
      }
      if (archiveError) throw archiveError;

      const { name, entry } = images[index];
      if (!Number.isSafeInteger(entry.uncompressedSize) || entry.uncompressedSize > MAX_PAGE_BYTES) {
        throw new Error(`图片解压大小超过 64 MiB：${name}`);
      }
      if (entry.relativeOffsetOfLocalHeader + 30 + entry.compressedSize > zip.fileSize) {
        throw new Error(`图片数据超出压缩包范围：${name}`);
      }
      if (entry.isEncrypted()) throw new Error(`图片已加密：${name}`);
      if (!entry.canDecodeFileData()) throw new Error(`图片使用了不支持的压缩方式：${name}`);

      const chunks: Buffer[] = [];
      let size = 0;
      try {
        const stream = await zip.openReadStreamPromise(entry);
        for await (const chunk of stream as AsyncIterable<Buffer>) {
          size += chunk.length;
          if (size > MAX_PAGE_BYTES || size > entry.uncompressedSize) throw new Error('图片解压大小异常');
          chunks.push(chunk);
        }
      } catch (cause) {
        throw new Error(`无法解压图片：${name}`, { cause });
      }
      if (size !== entry.uncompressedSize) throw new Error(`图片解压大小与目录记录不符：${name}`);

      const image = Buffer.concat(chunks, size);
      if (crc32(image) !== entry.crc32) throw new Error(`图片校验失败：${name}`);
      return image;
    },
    close() {
      zip.close();
    },
  };
}
