use image::{Rgb, RgbImage, RgbaImage};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "img2ascii_it_{}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
        name
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 16x8 test card: bright white on the left, saturated coral on the right.
fn make_input(dir: &Path) -> PathBuf {
    let path = dir.join("card.png");
    let img = RgbImage::from_fn(16, 8, |x, _| {
        if x < 8 {
            Rgb([250, 250, 250])
        } else {
            Rgb([255, 80, 80])
        }
    });
    img.save(&path).unwrap();
    path
}

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_img2ascii"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to spawn img2ascii")
}

fn s(value: &Path) -> &str {
    value.to_str().expect("test paths must be UTF-8")
}

#[test]
fn default_output_name_and_dimensions() {
    let dir = scratch_dir("default_name");
    let input = make_input(&dir);
    let output = run(&[s(&input), "--width", "40"], &dir);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let produced = dir.join("card_ascii.png");
    assert!(produced.exists(), "default output file was not created");
    let decoded = image::open(&produced).unwrap().to_rgba8();
    // 40px canvas: 1px margins + 5 columns * 7px = 37px.
    // 16x8 source at 0.5 cell aspect: round(5 * 0.5 * 0.5) = 1 row -> 16px.
    assert_eq!(decoded.dimensions(), (37, 16));
    assert_eq!(decoded.get_pixel(0, 0).0, [35, 38, 39, 255]);
    assert!(
        decoded.pixels().any(|p| p[0] > 150),
        "rendered PNG should contain lit glyph pixels"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("card_ascii.png"));
    assert!(stderr.contains("37x16 px"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stdout_is_plain_text_without_ansi_when_piped() {
    let dir = scratch_dir("stdout_plain");
    let input = make_input(&dir);
    let output = run(&[s(&input), "--stdout", "--cols", "20"], &dir);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        !text.contains('\x1b'),
        "piped output must not contain ANSI escapes"
    );
    // 20 columns, 16:8 source, cell aspect 1:2 -> round(20 * 0.5 * 0.5) = 5 rows.
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(lines.iter().all(|line| line.chars().count() <= 20));
    assert!(text.chars().any(|ch| ch == '@'));
    // Left half is white, so the first column should contain a glyph on the top row.
    assert!(!lines[0].starts_with(' '));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ansi_file_uses_truecolor_and_reset_codes() {
    let dir = scratch_dir("ansi");
    let input = make_input(&dir);
    let out_path = dir.join("out.ansi");
    let output = run(
        &[s(&input), "-o", s(&out_path), "--cols", "20", "--quiet"],
        &dir,
    );
    assert!(output.status.success());
    assert!(
        output.stderr.is_empty(),
        "--quiet should silence confirmations"
    );
    let content = fs::read_to_string(&out_path).unwrap();
    assert!(content.contains("\x1b[38;2;"));
    assert!(content.contains("\x1b[0m\n"));
    assert!(content.contains('@'));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn plain_text_file_has_no_ansi_and_respects_columns() {
    let dir = scratch_dir("plain");
    let input = make_input(&dir);
    let out_path = dir.join("out.txt");
    let output = run(
        &[s(&input), "-o", s(&out_path), "--width", "30", "--quiet"],
        &dir,
    );
    assert!(output.status.success());
    let content = fs::read_to_string(&out_path).unwrap();
    assert!(!content.contains('\x1b'));
    assert_eq!(content.lines().count(), 8); // round(30 * 0.5 * 0.5) = 8
    assert!(content.lines().all(|line| line.chars().count() <= 30));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn svg_output_contains_background_and_glyphs() {
    let dir = scratch_dir("svg");
    let input = make_input(&dir);
    let out_path = dir.join("out.svg");
    let output = run(
        &[s(&input), "-o", s(&out_path), "--cols", "20", "--quiet"],
        &dir,
    );
    assert!(output.status.success());
    let svg = fs::read_to_string(&out_path).unwrap();
    assert!(svg.starts_with("<?xml version=\"1.0\""));
    assert!(svg.contains("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(svg.contains("fill=\"#232627\""));
    assert!(svg.contains("text-anchor=\"middle\""));
    assert!(svg.contains(">@</text>"));
    assert!(svg.trim_end().ends_with("</svg>"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn foreground_and_background_override_sampled_colors() {
    let dir = scratch_dir("colors");
    let out_path = dir.join("mono.png");
    let input = make_input(&dir);
    let output = run(
        &[
            s(&input),
            "-o",
            s(&out_path),
            "--cols",
            "6",
            "-m",
            "0",
            "--foreground",
            "#ff0000",
            "--background",
            "#000000",
            "--charset",
            "@",
            "--quiet",
        ],
        &dir,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let decoded: RgbaImage = image::open(&out_path).unwrap().to_rgba8();
    assert_eq!(decoded.get_pixel(0, 0).0, [0, 0, 0, 255]);
    let mut saw_red_glyph = false;
    for pixel in decoded.pixels() {
        if pixel[0] > 100 {
            saw_red_glyph = true;
            // Fixed red foreground: no green or blue should leak from the source.
            assert_eq!(pixel[1], 0);
            assert_eq!(pixel[2], 0);
        }
    }
    assert!(saw_red_glyph);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn jpeg_and_webp_outputs_can_be_reopened() {
    let dir = scratch_dir("formats");
    let input = make_input(&dir);
    for name in ["out.jpg", "out.webp"] {
        let out_path = dir.join(name);
        let output = run(
            &[s(&input), "-o", s(&out_path), "--cols", "12", "--quiet"],
            &dir,
        );
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let decoded = image::open(&out_path).unwrap().to_rgba8();
        // 2px margins + 12 * 7 = 86px wide; height = 2 + round(12*0.5*0.5)*14 = 44px.
        assert_eq!(decoded.dimensions(), (86, 44));
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn transparent_source_areas_stay_blank_without_dots() {
    let dir = scratch_dir("transparent");
    let input_path = dir.join("alpha.png");
    let img = RgbaImage::from_fn(16, 8, |x, _| {
        if x < 8 {
            image::Rgba([250, 250, 250, 255])
        } else {
            image::Rgba([250, 250, 250, 0])
        }
    });
    img.save(&input_path).unwrap();

    let out_path = dir.join("alpha_ascii.png");
    let output = run(
        &[
            s(&input_path),
            "-o",
            s(&out_path),
            "--cols",
            "12",
            "-m",
            "0",
            "--quiet",
        ],
        &dir,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let decoded = image::open(&out_path).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (84, 42));
    // The right half of the source is fully transparent. Its cells (from
    // column 7 onward) must be pure canvas background, not faint '.' glyphs
    // generated from the background color.
    for y in 0..42 {
        for x in 49..84 {
            assert_eq!(
                decoded.get_pixel(x, y).0,
                [35, 38, 39, 255],
                "unexpected ink at ({x},{y})"
            );
        }
    }
    let has_white_ink = decoded.pixels().any(|p| p[0] > 200 && p[1] > 200);
    assert!(has_white_ink, "opaque half should still render glyphs");

    // With a transparent canvas the blank cells are truly transparent.
    let out_clear = dir.join("alpha_clear.png");
    let output = run(
        &[
            s(&input_path),
            "-o",
            s(&out_clear),
            "--cols",
            "12",
            "-m",
            "0",
            "--background",
            "transparent",
            "--quiet",
        ],
        &dir,
    );
    assert!(output.status.success());
    let decoded = image::open(&out_clear).unwrap().to_rgba8();
    assert_eq!(decoded.get_pixel(60, 10).0, [0, 0, 0, 0]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn width_and_height_act_as_a_bounding_box() {
    let dir = scratch_dir("box");
    let input = make_input(&dir);
    let out_path = dir.join("box.png");
    let output = run(
        &[
            s(&input),
            "-o",
            s(&out_path),
            "--width",
            "200",
            "--height",
            "30",
            "--quiet",
        ],
        &dir,
    );
    assert!(output.status.success());
    let decoded = image::open(&out_path).unwrap().to_rgba8();
    // Width wants 28 cols (2 + 28*7 = 198px), but height allows only
    // 2 rows (2 + 2*14 = 30px), which implies 8 columns -> 58px wide.
    assert_eq!(decoded.dimensions(), (58, 30));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn invalid_inputs_fail_cleanly() {
    let dir = scratch_dir("errors");
    let input = make_input(&dir);

    let missing = run(&["does-not-exist.png", "-o", "x.png"], &dir);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("cannot open input image"));

    let bad_ext = run(&[s(&input), "-o", "x.bmp"], &dir);
    assert!(!bad_ext.status.success());
    assert!(String::from_utf8_lossy(&bad_ext.stderr).contains("unsupported output extension"));

    let tiny = run(&[s(&input), "--width", "5"], &dir);
    assert!(!tiny.status.success());
    assert!(String::from_utf8_lossy(&tiny.stderr).contains("too small"));

    let bad_color = run(&[s(&input), "--foreground", "nope"], &dir);
    assert!(!bad_color.status.success());
    assert!(String::from_utf8_lossy(&bad_color.stderr).contains("invalid color"));

    let bad_charset = run(&[s(&input), "--charset", ""], &dir);
    assert!(!bad_charset.status.success());
    assert!(String::from_utf8_lossy(&bad_charset.stderr).contains("--charset"));

    fs::remove_dir_all(&dir).unwrap();
}
