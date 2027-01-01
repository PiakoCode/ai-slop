use super::*;
use image::{Rgb, RgbImage};
use opentui::{
    prelude::Color,
    testing::{Capture, TestApp},
};
use std::{fs, io::Write, path::Path, time::Duration};
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn fixture() -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    for (name, color) in [
        ("10.png", [0, 0, 255]),
        ("2.png", [0, 255, 0]),
        ("1.png", [255, 0, 0]),
    ] {
        RgbImage::from_pixel(90, 120, Rgb(color))
            .save(temp.path().join(name))
            .unwrap();
    }
    temp
}

fn app(path: &Path, args: &[&str]) -> TestApp {
    let mut a = Args::parse_from(
        ["cbz-reader", "--protocol", "blocks", "--no-history"]
            .into_iter()
            .chain(args.iter().copied()),
    );
    a.path = Some(path.to_owned());
    let app = TestApp::new(92, 26);
    reader::Reader::attach(&app, a).unwrap();
    app
}

fn ready(app: &TestApp) -> Capture {
    for _ in 0..150 {
        let frame = app.render();
        if !frame.text().contains("正在读取") {
            return frame;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("未完成渲染 {}", app.render().text());
}

#[test]
fn folder_spread_reverses_real_pixels_and_arrow_keys() {
    let dir = fixture();
    let view = app(dir.path(), &["--double"]);
    let frame = ready(&view);
    assert!(frame.row(0).contains("1.png │ 2.png"), "{}", frame.text());
    let red = Color::rgb(255, 0, 0);
    let green = Color::rgb(0, 255, 0);
    assert_eq!(frame.cell(40, 10).unwrap().fg, red);
    assert_eq!(frame.cell(51, 10).unwrap().fg, green);
    view.press("r");
    let frame = ready(&view);
    assert_eq!(frame.cell(40, 10).unwrap().fg, green);
    assert_eq!(frame.cell(51, 10).unwrap().fg, red);
    view.press("left");
    let frame = ready(&view);
    assert!(frame.row(0).contains("10.png"));
    assert_eq!(frame.cell(46, 10).unwrap().fg, Color::rgb(0, 0, 255));
    view.press("right");
    assert!(ready(&view).row(0).contains("1–2 / 3"));
    view.press("v");
    assert!(ready(&view).row(0).contains("1 / 3"));
    view.press("left");
    assert!(ready(&view).row(0).contains("2 / 3"));
}

#[test]
fn cbz_jump_contents_zoom_and_resize() {
    let dir = fixture();
    let path = dir.path().join("测试.cbz");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for name in ["1.png", "10.png", "2.png"] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&fs::read(dir.path().join(name)).unwrap())
            .unwrap();
    }
    zip.finish().unwrap();
    let view = app(&path, &["--double", "--rtl"]);
    assert!(ready(&view).row(0).contains("2.png │ 1.png"));
    view.press("t");
    let frame = view.render();
    assert!(frame.row(2).contains("2.png"));
    view.press("down");
    view.press("enter");
    assert!(ready(&view).row(0).contains("10.png │ 2.png"));
    view.type_text("1\n");
    view.type_text("w+");
    view.resize(72, 18);
    assert!(ready(&view).text().contains("125%"));
    view.press("tab");
    assert!(!view.render().text().contains("折页"));
    view.press("escape");
    assert!(view.render().text().contains("书架") || view.render().text().contains("选择"));
}

#[test]
fn cbz_rtl_publishes_complete_spreads_with_a_partial_cache_hit() {
    use cbz_reader::{book::Book, layout, scale::Target};
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("双页.cbz");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, size, rgb) in [("2.png", 96, [0, 255, 0]), ("1.png", 32, [255, 0, 0])] {
        let pixels = RgbImage::from_pixel(size, size, Rgb(rgb));
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(pixels.as_raw(), size, size, ExtendedColorType::Rgb8)
            .unwrap();
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&png).unwrap();
    }
    zip.finish().unwrap();

    let app = TestApp::new(80, 24);
    let book = Book::open(&path).unwrap();
    let pages = layout::spread(0, book.len(), true, true);
    let loader = loader::Loader::new(
        book,
        app.proxy(),
        loader::Options {
            budget: 1024 * 1024,
            ahead: 0,
        },
    );
    let received = Rc::new(RefCell::new(Vec::new()));
    let messages = received.clone();
    app.on_message::<loader::Spread>(move |_, spread| {
        messages
            .borrow_mut()
            .push((spread.ticket, spread.slots.clone()));
    });

    // The small page stays suitable as the target grows. The final request also
    // drains messages from the preceding request without a timing-based sleep.
    for (ticket, size) in [(1, 32), (2, 64), (3, 96)] {
        let view = loader::View {
            pages: pages.clone(),
            target: Target {
                width: size,
                height: size,
                fit_width: false,
            },
            double: true,
        };
        assert!(loader.load(ticket, view, true).is_none(), "ticket {ticket}");
        assert!(
            app.wait_until(Duration::from_secs(3), || {
                received.borrow().iter().any(|(id, _)| *id == ticket)
            }),
            "ticket {ticket} did not publish"
        );
    }

    let received = received.borrow();
    assert_eq!(
        received.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let mut previous = None;
    for ((_, slots), width) in received.iter().zip([32, 64, 96]) {
        let [left, right] = slots.as_slice() else {
            panic!("expected two slots")
        };
        let (left, right) = (left.as_ref().unwrap(), right.as_ref().unwrap());
        assert_eq!(left.pixels.get_pixel(0, 0).0, [0, 255, 0, 255]);
        assert_eq!(right.pixels.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!((left.pixels.width(), right.pixels.width()), (width, 32));
        if let Some(warm) = previous {
            assert!(
                Arc::ptr_eq(warm, right),
                "right slot should reuse the cached raster"
            );
        }
        previous = Some(right);
    }
}

#[test]
fn directory_browse_and_broken_page() {
    let dir = fixture();
    fs::write(dir.path().join("2.png"), b"bad").unwrap();
    let view = app(dir.path(), &["--browse"]);
    let frame = view.render();
    assert!(frame.row(2).contains("1.png"), "{}", frame.text());
    view.press("down");
    view.press("enter");
    assert!(ready(&view).row(0).contains("1 / 3"));
    view.press("right");
    assert!(ready(&view).text().contains("无法显示"));
    view.press("right");
    assert!(ready(&view).text().contains("10.png"));
}

#[test]
fn resume_uses_legacy_progress_format() {
    let temp = fixture();
    let path = Path::new("/book.cbz");
    library::save(temp.path(), path, 4).unwrap();
    assert_eq!(library::resume(Some(temp.path()), path), Some(4));
    assert_eq!(library::resume(None, path), None);
}

#[test]
fn rapid_turns_never_paint_a_mixed_spread() {
    let dir = fixture();
    for (name, rgb) in [
        ("11.png", [255, 255, 0]),
        ("12.png", [0, 255, 255]),
        ("13.png", [255, 0, 255]),
    ] {
        RgbImage::from_pixel(150, 200, Rgb(rgb))
            .save(dir.path().join(name))
            .unwrap();
    }
    let view = app(dir.path(), &["--double", "--cache-mib", "0"]);
    let first = ready(&view);
    assert!(first.row(0).contains("1–2 / 6"));
    let pair = |f: &Capture| (f.cell(40, 10).unwrap().fg, f.cell(51, 10).unwrap().fg);
    let last = (Color::rgb(0, 255, 255), Color::rgb(255, 0, 255));
    for _ in 0..8 {
        view.press("right");
        view.press("left");
    }
    view.press("end");
    // Before the last spread arrives, either the old pair or the new pair is
    // valid. An empty slot, intermediate spread or partial update is not.
    for _ in 0..150 {
        let frame = view.render();
        if frame.row(0).contains("5–6 / 6") {
            assert_eq!(pair(&frame), last);
            return;
        }
        assert_eq!(pair(&frame), pair(&first), "{}", frame.text());
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("last spread did not arrive");
}

#[test]
fn target_matches_physical_pixels_zoom_and_toolbar() {
    use crate::ui::{Camera, Ui};
    let app = TestApp::new(120, 40);
    app.session()
        .set_image_resolution(120, 40, 1200, 800)
        .unwrap();
    let ui = Ui::new(&app, ImageProtocol::Kitty);
    let mut camera = Camera::default();
    let target = ui.target(&app, 2, camera, false);
    assert_eq!((target.width, target.height), (750, 950));
    camera.width = true;
    camera.zoom = 2.;
    let target = ui.target(&app, 1, camera, true);
    assert_eq!((target.width, target.height), (3000, 2000));
    assert!(target.fit_width);
}

#[test]
fn long_strip_upload_tracks_the_visible_region() {
    use crate::ui::{Camera, Ui};
    use cbz_reader::Raster;
    use image::{Rgba, RgbaImage};
    use std::sync::Arc;

    let app = TestApp::new(100, 32);
    let mut ui = Ui::new(&app, ImageProtocol::Blocks);
    let page = Arc::new(Raster {
        source: (200, 26_000),
        pixels: RgbaImage::from_fn(200, 26_000, |_, y| {
            if y < 13_000 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        }),
    });
    ui.present(&loader::Spread {
        ticket: 1,
        slots: vec![Ok(page.clone()), Ok(page)],
    });
    for (y, color) in [(0., Color::rgb(255, 0, 0)), (1., Color::rgb(0, 0, 255))] {
        ui.begin(&app);
        ui.pages(
            &app,
            2,
            Camera {
                width: true,
                y,
                ..Camera::default()
            },
            false,
        );
        let frame = app.render();
        for x in [30, 70] {
            assert_eq!(frame.cell(x, 15).unwrap().fg, color);
        }
    }
}
