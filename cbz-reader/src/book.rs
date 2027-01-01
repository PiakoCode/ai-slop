use std::borrow::Cow;
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use encoding_rs::GB18030;
use zip::{HasZipMetadata, SUPPORTED_COMPRESSION_METHODS, ZipArchive};

const MAX_PAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DIRECTORY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

pub struct Book {
    source: Source,
}

enum Source {
    Zip {
        archive: ZipArchive<BufReader<File>>,
        pages: Vec<Page<usize>>,
    },
    Directory(Vec<Page<PathBuf>>),
}

struct Page<T> {
    name: String,
    entry: T,
}

impl Book {
    pub fn open(path: &Path) -> Result<Book> {
        let metadata =
            fs::metadata(path).with_context(|| format!("无法访问漫画路径：{}", path.display()))?;
        let source = if metadata.is_dir() {
            Source::Directory(directory_pages(path)?)
        } else {
            ensure!(metadata.is_file(), "漫画路径必须指向普通文件或目录");
            let file = File::open(path)
                .with_context(|| format!("无法打开漫画压缩包：{}", path.display()))?;
            let mut archive = ZipArchive::new(BufReader::new(file))
                .with_context(|| format!("无法读取漫画压缩包目录：{}", path.display()))?;
            ensure!(archive.len() <= MAX_ENTRIES, "漫画压缩包条目过多");
            ensure!(
                metadata
                    .len()
                    .saturating_sub(archive.central_directory_start())
                    <= MAX_DIRECTORY_BYTES,
                "漫画压缩包目录过大"
            );
            let pages = archive_pages(&mut archive);
            Source::Zip { archive, pages }
        };

        let book = Book { source };
        ensure!(!book.is_empty(), "漫画中没有可用的图片");
        Ok(book)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        match &self.source {
            Source::Zip { pages, .. } => pages.len(),
            Source::Directory(pages) => pages.len(),
        }
    }

    /// Returns an empty string if the zero-based page index is out of range.
    pub fn name(&self, index: usize) -> &str {
        match &self.source {
            Source::Zip { pages, .. } => pages.get(index).map(|page| page.name.as_str()),
            Source::Directory(pages) => pages.get(index).map(|page| page.name.as_str()),
        }
        .unwrap_or_default()
    }

    pub fn read(&mut self, index: usize) -> Result<Vec<u8>> {
        ensure!(index < self.len(), "页码超出范围：{index}");
        match &mut self.source {
            Source::Zip { archive, pages } => {
                let Page { name, entry } = &pages[index];
                let directory_start = archive.central_directory_start();
                let raw = archive
                    .by_index_raw(*entry)
                    .with_context(|| format!("无法读取图片条目：{name}"))?;
                let size = raw.size();
                ensure_page_size(size, name)?;
                ensure!(!raw.encrypted(), "图片已加密：{name}");
                ensure!(
                    SUPPORTED_COMPRESSION_METHODS.contains(&raw.compression()),
                    "图片使用了不支持的压缩方式：{name}"
                );
                ensure!(
                    raw.data_start()
                        .and_then(|start| start.checked_add(raw.compressed_size()))
                        .is_some_and(|end| end <= directory_start),
                    "图片数据超出压缩包数据范围：{name}"
                );
                drop(raw);
                let image = archive
                    .by_index(*entry)
                    .with_context(|| format!("无法打开图片条目：{name}"))?;
                read_page(image, size, name)
            }
            Source::Directory(pages) => {
                let Page { name, entry } = &pages[index];
                let metadata =
                    fs::symlink_metadata(entry).with_context(|| format!("无法访问图片：{name}"))?;
                ensure!(metadata.is_file(), "图片路径必须指向普通文件：{name}");
                let file = File::open(entry).with_context(|| format!("无法打开图片：{name}"))?;
                let size = file
                    .metadata()
                    .with_context(|| format!("无法读取图片信息：{name}"))?
                    .len();
                ensure_page_size(size, name)?;
                read_page(file, size, name)
            }
        }
    }
}

fn archive_pages(archive: &mut ZipArchive<BufReader<File>>) -> Vec<Page<usize>> {
    let mut pages = Vec::new();
    for index in 0..archive.len() {
        if !archive.name_for_index(index).is_some_and(is_image) {
            continue;
        }
        let name = match archive.by_index_raw(index) {
            Ok(file) => {
                let file_type = file.unix_mode().unwrap_or_default() & 0o170000;
                if file.get_metadata().external_attributes & 0x12 != 0
                    || !matches!(file_type, 0 | 0o100000)
                {
                    continue;
                }
                Some(
                    decode_zip_name(file.name_raw(), file.name(), file.get_metadata().is_utf8)
                        .into_owned(),
                )
            }
            Err(_) => None,
        };
        // A bad local header belongs to this page's read error, not the rest of the book.
        let name =
            name.unwrap_or_else(|| archive.name_for_index(index).unwrap_or_default().to_owned());
        let name = if name.contains('\\') {
            name.replace('\\', "/")
        } else {
            name
        };
        let drive_prefix =
            matches!(name.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
        if !drive_prefix && name.split('/').all(visible_name) && is_image(&name) {
            pages.push(Page { name, entry: index });
        }
    }
    pages.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    pages
}

fn directory_pages(path: &Path) -> Result<Vec<Page<PathBuf>>> {
    let path =
        fs::canonicalize(path).with_context(|| format!("无法定位漫画目录：{}", path.display()))?;
    let entries =
        fs::read_dir(&path).with_context(|| format!("无法打开漫画目录：{}", path.display()))?;
    let mut pages = Vec::new();
    for (index, entry) in entries.enumerate() {
        ensure!(index < MAX_ENTRIES, "漫画目录条目过多");
        let entry = entry.context("无法读取漫画目录条目")?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !visible_name(&name) || !is_image(&name) {
            continue;
        }
        if !entry
            .file_type()
            .with_context(|| format!("无法读取图片类型：{name}"))?
            .is_file()
        {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            let metadata = entry
                .metadata()
                .with_context(|| format!("无法读取图片信息：{name}"))?;
            if metadata.file_attributes() & 0x02 != 0 {
                continue;
            }
        }
        pages.push(Page {
            name,
            entry: entry.path(),
        });
    }
    pages.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    Ok(pages)
}

fn visible_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.eq_ignore_ascii_case("__MACOSX")
        && !name.chars().any(char::is_control)
}

fn decode_zip_name<'a>(raw: &'a [u8], decoded: &'a str, marked_utf8: bool) -> Cow<'a, str> {
    if marked_utf8 || raw.is_ascii() {
        return Cow::Borrowed(decoded);
    }
    let utf8 = std::str::from_utf8(raw).ok();
    if let Some(name) = utf8.filter(|name| contains_han(name)) {
        return Cow::Borrowed(name);
    }
    // Unmarked GBK names sometimes also decode as UTF-8, for example 页.
    if let Some(legacy) = GB18030.decode_without_bom_handling_and_without_replacement(raw)
        && (utf8.is_none() || contains_han(&legacy))
    {
        return legacy;
    }
    Cow::Borrowed(utf8.unwrap_or(decoded))
}

fn contains_han(name: &str) -> bool {
    name.chars().any(|character| {
        matches!(character, '\u{3007}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
    })
}

fn ensure_page_size(size: u64, name: &str) -> Result<()> {
    ensure!(size <= MAX_PAGE_BYTES, "图片大小超过 64 MiB：{name}");
    Ok(())
}

fn read_page(reader: impl Read, size: u64, name: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(size + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("无法读取或校验图片：{name}"))?;
    ensure!(bytes.len() as u64 == size, "图片实际大小与记录不符：{name}");
    Ok(bytes)
}

pub fn is_image(name: &str) -> bool {
    let Some((_, extension)) = name.rsplit_once('.') else {
        return false;
    };
    [
        "jpg", "jpeg", "png", "gif", "webp", "avif", "tiff", "tif", "bmp",
    ]
    .iter()
    .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.as_bytes(), b.as_bytes());
    while let (Some(&x), Some(&y)) = (left.first(), right.first()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (x, left_tail) = digit_run(left);
            let (y, right_tail) = digit_run(right);
            (left, right) = (left_tail, right_tail);
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            (left, right) = (&left[1..], &right[1..]);
            x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

fn digit_run(bytes: &[u8]) -> (&[u8], &[u8]) {
    let (digits, tail) = bytes.split_at(
        bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count(),
    );
    let leading_zeroes = digits.iter().take_while(|&&byte| byte == b'0').count();
    (&digits[leading_zeroes..], tail)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    fn make_zip(entries: &[(&str, &[u8])], method: CompressionMethod) -> Result<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(method);
        for &(name, bytes) in entries {
            zip.start_file(name, options)?;
            zip.write_all(bytes)?;
        }
        Ok(zip.finish()?.into_inner())
    }

    #[test]
    fn detects_image_suffixes_and_compares_long_numbers() {
        for extension in [
            "JPG", "jpeg", "Png", "GIF", "webp", "avif", "tiff", "TIF", "BMP",
        ] {
            assert!(is_image(&format!("章节/页2.{extension}")));
        }
        assert!(!is_image("jpg"));
        assert!(!is_image("页2.jpg.txt"));
        assert_eq!(natural_cmp("章节/页2.jpg", "章节/页10.jpg"), Ordering::Less);
        assert_eq!(
            natural_cmp("A999999999999999999999.png", "a1000000000000000000000.png"),
            Ordering::Less
        );
        assert_eq!(natural_cmp("页001.png", "页1.png"), Ordering::Less);
    }

    #[test]
    fn opens_zip_and_reads_sorted_visible_pages() -> Result<()> {
        let directory = tempdir()?;
        let path = directory.path().join("漫画.cbz");
        let mut zip = ZipWriter::new(File::create(&path)?);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = stored.compression_method(CompressionMethod::Deflated);
        for (name, data, options) in [
            ("章节/页10.BMP", b"ten".as_slice(), deflated),
            ("章节\\页2.jpg", b"two".as_slice(), stored),
            (".hidden.png", b"hidden".as_slice(), stored),
            ("章节/.草稿/page.png", b"hidden".as_slice(), stored),
            ("__MACOSX/page.jpg", b"metadata".as_slice(), stored),
            ("章节/../escape.png", b"unsafe".as_slice(), stored),
            ("/absolute.jpg", b"unsafe".as_slice(), stored),
            ("C:\\absolute.jpg", b"unsafe".as_slice(), stored),
            ("章节/说明.txt", b"text".as_slice(), stored),
        ] {
            zip.start_file(name, options)?;
            zip.write_all(data)?;
        }
        zip.add_symlink("章节/link.png", "页10.BMP", stored)?;
        zip.add_directory("章节/folder.png", stored)?;
        drop(zip.finish()?);

        let mut book = Book::open(&path)?;
        assert_eq!(book.len(), 2);
        assert_eq!(book.name(0), "章节/页2.jpg");
        assert_eq!(book.name(1), "章节/页10.BMP");
        assert_eq!(book.read(1)?, b"ten");
        assert_eq!(book.read(0)?, b"two");
        assert_eq!(book.name(2), "");
        assert!(
            book.read(2)
                .unwrap_err()
                .to_string()
                .contains("页码超出范围")
        );
        Ok(())
    }

    #[test]
    fn decodes_unmarked_gb18030_name() -> Result<()> {
        let directory = tempdir()?;
        let path = directory.path().join("旧漫画.zip");
        let mut bytes = make_zip(&[("abc.jpg", b"legacy")], CompressionMethod::Stored)?;
        let central_start =
            ZipArchive::new(Cursor::new(&bytes))?.central_directory_start() as usize;
        let raw = b"\xd2\xb32.jpg";
        bytes[30..30 + raw.len()].copy_from_slice(raw);
        bytes[central_start + 46..central_start + 46 + raw.len()].copy_from_slice(raw);
        fs::write(&path, bytes)?;

        let mut book = Book::open(&path)?;
        assert_eq!(book.name(0), "页2.jpg");
        assert_eq!(book.read(0)?, b"legacy");
        Ok(())
    }

    #[test]
    fn directory_is_nonrecursive_lazy_and_send() -> Result<()> {
        fn require_send<T: Send>() {}
        require_send::<Book>();

        let directory = tempdir()?;
        let root = directory.path();
        fs::write(root.join("页10.bmp"), b"ten")?;
        fs::write(root.join("页2.JPG"), b"before opening")?;
        fs::write(root.join(".hidden.png"), b"hidden")?;
        fs::write(root.join("notes.txt"), b"text")?;
        fs::create_dir(root.join("sub.png"))?;
        fs::write(root.join("sub.png/nested.png"), b"nested")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("页10.bmp"), root.join("link.png"))?;

        let mut book = Book::open(root)?;
        assert_eq!(book.len(), 2);
        assert_eq!(book.name(0), "页2.JPG");
        fs::write(root.join("页2.JPG"), b"after opening")?;
        assert_eq!(book.read(0)?, b"after opening");
        assert_eq!(book.read(1)?, b"ten");
        File::options()
            .write(true)
            .open(root.join("页10.bmp"))?
            .set_len(MAX_PAGE_BYTES + 1)?;
        assert!(book.read(1).unwrap_err().to_string().contains("64 MiB"));
        Ok(())
    }

    #[test]
    fn rejects_malformed_paths_and_empty_books() -> Result<()> {
        let directory = tempdir()?;
        let root = directory.path();
        let invalid = root.join("invalid.zip");
        fs::write(&invalid, b"not a ZIP")?;
        let empty = root.join("empty");
        fs::create_dir(&empty)?;
        for (path, message) in [
            (invalid, "无法读取漫画压缩包目录"),
            (root.join("missing"), "无法访问漫画路径"),
            (empty, "没有可用的图片"),
        ] {
            let result = Book::open(&path);
            assert!(result.is_err_and(|error| error.to_string().contains(message)));
        }
        let no_images = root.join("no-images.cbz");
        fs::write(
            &no_images,
            make_zip(&[("notes.txt", b"text")], CompressionMethod::Stored)?,
        )?;
        assert!(
            Book::open(&no_images).is_err_and(|error| error.to_string().contains("没有可用的图片"))
        );
        Ok(())
    }

    #[test]
    fn size_and_crc_errors_do_not_block_other_pages() -> Result<()> {
        let directory = tempdir()?;
        let path = directory.path().join("坏页.cbz");
        let mut bytes = make_zip(
            &[
                ("1.png", b"over the limit"),
                ("2.png", b"larger than reported"),
                ("3.png", b"checksum mismatch"),
                ("4.png", b"bad local header"),
                ("5.png", b"readable"),
            ],
            CompressionMethod::Stored,
        )?;
        let (oversize, underreported, corrupt_data, broken_header) = {
            let mut zip = ZipArchive::new(Cursor::new(&bytes))?;
            let oversize = zip.by_index_raw(0)?.central_header_start() as usize + 24;
            let underreported = zip.by_index_raw(1)?.central_header_start() as usize + 24;
            let corrupt_data = zip
                .by_index_raw(2)?
                .data_start()
                .context("missing data offset")? as usize;
            let broken_header = zip.by_index_raw(3)?.header_start() as usize;
            (oversize, underreported, corrupt_data, broken_header)
        };
        bytes[oversize..oversize + 4].copy_from_slice(&(MAX_PAGE_BYTES as u32 + 1).to_le_bytes());
        bytes[underreported..underreported + 4].copy_from_slice(&1u32.to_le_bytes());
        bytes[corrupt_data] ^= 1;
        bytes[broken_header] = 0;
        fs::write(&path, bytes)?;

        let mut book = Book::open(&path)?;
        assert_eq!(book.len(), 5);
        for (index, text) in [(0, "64 MiB"), (1, "实际大小"), (2, "校验"), (3, "图片条目")]
        {
            assert!(book.read(index).unwrap_err().to_string().contains(text));
        }
        assert_eq!(book.read(4)?, b"readable");
        Ok(())
    }
}
