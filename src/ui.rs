use crate::library::Item;
use crate::loader::Spread;
use cbz_reader::scale::Target;
use cbz_reader::{Raster, layout};
use opentui::native::{CapabilityFlags, Crop, Image, ImageProtocol};
use opentui::prelude::*;
use std::sync::Arc;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MINT: Color = Color::rgb(110, 231, 193);
const INK: Color = Color::rgb(225, 234, 244);
const DIM: Color = Color::rgb(156, 174, 193);
const PANEL: Color = Color::rgb(28, 37, 49);
const BG: Color = Color::rgb(16, 20, 27);
const WARN: Color = Color::rgb(255, 192, 137);

#[derive(Clone, Copy)]
pub struct Camera {
    pub width: bool,
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            width: false,
            zoom: 1.,
            x: 0.5,
            y: 0.,
        }
    }
}

fn clean(s: &str) -> String {
    s.replace(
        |ch: char| ch.is_control() || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'),
        " ",
    )
}

fn clip(s: &str, limit: usize) -> String {
    let s = clean(s);
    if s.width() <= limit {
        return s;
    }
    let mut room = limit.saturating_sub(1);
    let mut out = String::new();
    for ch in s.chars() {
        let Some(left) = room.checked_sub(ch.width().unwrap_or(0)) else {
            break;
        };
        room = left;
        out.push(ch);
    }
    if limit > 0 {
        out.push('…');
    }
    out
}

fn place(w: &impl Widget, x: u32, y: u32, width: u32, height: u32) {
    w.position(Edge::Left, x)
        .position(Edge::Top, y)
        .size(width, height)
        .visible(true);
}

struct Slot {
    view: ImageView,
    note: Text,
    raster: Option<Arc<Raster>>,
    uploaded: Option<Crop>,
    pan_step: (f64, f64),
}

impl Slot {
    // Each RGBA pixel can occupy over five bytes on the wire. For very
    // large zooms and long strips only upload the visible source rectangle.
    fn upload(&mut self, app: &App, crop: Crop, count: usize) -> opentui::Result<()> {
        let pixels = &self.raster.as_ref().unwrap().pixels;
        let (w, h) = pixels.dimensions();
        let limit = 10_000_000 / count as u32;
        let tiled = w * h > limit;
        let region = if tiled {
            crop
        } else {
            Crop {
                left: 0,
                top: 0,
                width: w,
                height: h,
            }
        };
        if self.uploaded != Some(region) {
            let tile;
            let data = if tiled {
                let area =
                    image::imageops::crop_imm(pixels, crop.left, crop.top, crop.width, crop.height);
                let ratio = (f64::from(limit) / f64::from(crop.width * crop.height)).sqrt();
                tile = if ratio < 1.0 {
                    image::imageops::thumbnail(
                        &*area,
                        ((crop.width as f64 * ratio) as u32).max(1),
                        ((crop.height as f64 * ratio) as u32).max(1),
                    )
                } else {
                    area.to_image()
                };
                &tile
            } else {
                pixels
            };
            let image =
                Image::from_rgba(app.session().context(), data.width(), data.height(), data)?;
            self.view.crop(None).image(Some(image));
            self.uploaded = Some(region);
        }
        self.view.crop((!tiled).then_some(crop));
        Ok(())
    }

    fn draw(
        &mut self,
        app: &App,
        index: usize,
        count: usize,
        size: (u32, u32),
        top: u32,
        cam: Camera,
    ) {
        let (cols, rows) = size;
        let width = cols / count as u32;
        let x = if index == 0 { 0 } else { cols - width };
        let Some((iw, ih)) = self.raster.as_ref().map(|page| page.pixels.dimensions()) else {
            place(&self.note, x, top + rows / 2, width, 1);
            return;
        };
        let cell = self.view.cell_aspect();
        let aspect = width as f64 / (rows as f64 * cell);
        let (left, top_px, w, h) = layout::crop(iw, ih, aspect, cam.width, cam.zoom, cam.x, cam.y);
        let step = |n: u32, full: u32| {
            if n >= full {
                0.
            } else {
                0.3 * n as f64 / (full - n) as f64
            }
        };
        self.pan_step = (step(w, iw), step(h, ih));
        let crop = Crop {
            left,
            top: top_px,
            width: w,
            height: h,
        };
        if let Err(e) = self.upload(app, crop, count) {
            self.note.set_text(format!("无法显示 · {e}")).fg(WARN);
            place(&self.note, x, top + rows / 2, width, 1);
            return;
        }
        let (fw, fh) = self.view.fitted_size(width, rows, cell);
        // Align the two inner edges so a scanned spread meets at the spine.
        let start = if count == 1 {
            (cols - fw) / 2
        } else if index == 0 {
            width - fw
        } else {
            x
        };
        place(&self.view, start, top + (rows - fh) / 2, fw, fh);
    }
}

pub struct Ui {
    title: Text,
    status: Text,
    footer: Text,
    body: Text,
    slots: [Slot; 2],
    protocol: ImageProtocol,
    cols: u32,
    rows: u32,
}

impl Ui {
    pub fn new(app: &App, protocol: ImageProtocol) -> Self {
        app.root().bg(BG);
        let text = || {
            let t = Text::new(app, "")
                .absolute()
                .fg(INK)
                .selectable(false)
                .wrap(WrapMode::None)
                .visible(false);
            app.root().add(&t);
            t
        };
        let slots = std::array::from_fn(|_| {
            let view = ImageView::new(app)
                .absolute()
                .protocol(protocol)
                .visible(false);
            app.root().add(&view);
            Slot {
                view,
                note: text().align(Alignment::Center).truncate(true),
                raster: None,
                uploaded: None,
                pan_step: (0., 0.),
            }
        });
        Self {
            slots,
            protocol,
            title: text().bg(PANEL),
            status: text().bg(PANEL).fg(MINT).align(Alignment::Right),
            footer: text().bg(PANEL).fg(DIM),
            body: text(),
            cols: 0,
            rows: 0,
        }
    }

    pub fn reset(&mut self) {
        for slot in &mut self.slots {
            slot.view.crop(None).image(None).visible(false);
            slot.note.set_text("正在读取…").fg(DIM);
            slot.raster = None;
            slot.uploaded = None;
            slot.pan_step = (0., 0.);
        }
    }

    /// Compute physical pixels per page, including zoom. Text-only output
    /// has just two color samples per cell, so avoid full-size image uploads.
    pub fn target(&self, app: &App, count: usize, cam: Camera, full: bool) -> Target {
        let (cols, rows) = app.size();
        let session = app.session();
        let pixels = session.resolution();
        let blocks = match self.protocol {
            ImageProtocol::Blocks => true,
            ImageProtocol::Auto => session.capabilities().is_ok_and(|c| {
                c.image_protocol == ImageProtocol::Blocks
                    || (c.image_protocol == ImageProtocol::Auto
                        && !c.flags.contains(CapabilityFlags::KITTY_GRAPHICS)
                        && !c.flags.contains(CapabilityFlags::SIXEL))
            }),
            _ => false,
        };
        let (pw, ph) = if blocks {
            // Retain extra samples for the half-block renderer's area filtering.
            (u32::from(cols) * 2, u32::from(rows) * 4)
        } else {
            pixels.unwrap_or((u32::from(cols) * 10, u32::from(rows) * 20))
        };
        let visible_rows = rows.saturating_sub(if full { 0 } else { 2 }).max(1);
        let scale = cam.zoom * if blocks { 1.0 } else { 1.25 };
        Target {
            width: ((pw as f64 / count as f64 * scale).ceil() as u32).max(1),
            height: ((ph as f64 * f64::from(visible_rows) / f64::from(rows.max(1)) * scale).ceil()
                as u32)
                .max(1),
            fit_width: cam.width,
        }
    }

    /// Install both slots within a single event, before the next paint.
    pub fn present(&mut self, spread: &Spread) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            slot.pan_step = (0., 0.);
            let next = spread.slots.get(i);
            if let Some(Ok(page)) = next {
                if slot
                    .raster
                    .as_ref()
                    .is_some_and(|old| Arc::ptr_eq(old, page))
                {
                    continue;
                }
                slot.raster = Some(page.clone());
            } else {
                slot.view.crop(None).image(None).visible(false);
                slot.raster = None;
                if let Some(Err(e)) = next {
                    slot.note
                        .set_text(format!("无法显示 · {}", clean(e)))
                        .fg(WARN);
                }
            }
            slot.uploaded = None;
        }
    }

    pub fn step(&self, horizontal: bool) -> f64 {
        self.slots
            .iter()
            .map(|s| {
                if horizontal {
                    s.pan_step.0
                } else {
                    s.pan_step.1
                }
            })
            .filter(|s| *s > 0.)
            .reduce(f64::min)
            .unwrap_or(0.)
    }

    pub fn begin(&mut self, app: &App) -> bool {
        let (cols, rows) = app.size();
        self.cols = cols.into();
        self.rows = rows.into();
        for line in [&self.title, &self.status, &self.footer, &self.body] {
            line.visible(false);
        }
        for slot in &self.slots {
            slot.note.visible(false);
            slot.view.visible(false);
        }
        if cols < 24 || rows < 5 {
            place(&self.body, 0, 0, self.cols, self.rows);
            self.body.set_text("请放大终端 · Q 退出");
            return false;
        }
        true
    }

    pub fn bars(&self, title: &str, status: &str, footer: &str) {
        let count = (status.width() as u32 + 2).min(self.cols - 7);
        place(&self.title, 0, 0, self.cols - count, 1);
        place(&self.status, self.cols - count, 0, count, 1);
        place(&self.footer, 0, self.rows - 1, self.cols, 1);
        self.title.set_text(vec![
            " 折页 ".fg(MINT).bold(),
            clip(title, (self.cols - count - 6) as usize).fg(INK),
        ]);
        self.status
            .set_text(format!("{} ", clip(status, count as usize - 1)));
        self.footer.set_text(clip(footer, self.cols as usize));
    }

    pub fn pages(&mut self, app: &App, count: usize, cam: Camera, full: bool) {
        let top = if full { 0 } else { 1 };
        for (i, slot) in self.slots.iter_mut().enumerate().take(count) {
            slot.draw(app, i, count, (self.cols, self.rows - 2 * top), top, cam);
        }
    }

    pub fn shelf(&self, dir: &str, items: &[Item], selected: usize, error: &str) {
        let count = if items.is_empty() { 0 } else { selected + 1 };
        self.bars(
            dir,
            &format!("{count} / {}", items.len()),
            if error.is_empty() {
                " ↑↓ 选择   Enter 阅读   → 进入目录   ← 上级   ? 帮助   Q 退出"
            } else {
                error
            },
        );
        let limit = (self.rows - 2) as usize;
        let start = selected
            .saturating_sub(limit / 2)
            .min(items.len().saturating_sub(limit));
        let mut lines = Vec::<Span>::new();
        for (i, item) in items.iter().enumerate().skip(start).take(limit) {
            let active = selected == i;
            let name = clip(&item.name, self.cols as usize - 11);
            let label = format!(
                " {}  {}  {name}\n",
                if active { "▸" } else { " " },
                item.kind.label()
            );
            lines.push(if active {
                label.fg(MINT).bold()
            } else {
                label.fg(INK)
            });
        }
        if items.iter().all(|i| i.kind == crate::library::Kind::Parent) {
            lines.push("  此处没有漫画或图片".fg(DIM));
        }
        place(&self.body, 0, 1, self.cols, self.rows - 2);
        self.body.set_text(lines);
    }

    pub fn help(&self) {
        self.bars("阅读快捷键", "?", " 按任意键返回");
        place(&self.body, 0, 1, self.cols, self.rows - 2);
        self.body.set_text("  V          单页 / 双页\n  R          从左到右 / 从右到左\n  ← → 或 H L 按阅读方向翻页\n  空格 / PgDn 下一组    PgUp 上一组\n  ↑ ↓ / 滚轮 滚动，整页时翻页\n  W / F      适宽 / 整页\n  + - / 0    缩放 / 还原    A D 横移\n  G 或数字   跳到指定页，回车确认\n  Home / End 首组 / 末组\n  Tab        隐藏或显示工具栏\n  Esc / B    返回书架    Q 退出\n  书架 Enter 阅读文件或图片目录，→ 浏览目录");
    }
}

impl Ui {
    pub fn contents(&self, names: &[String], selected: usize) {
        self.bars(
            "页目录",
            &format!("{} / {}", selected + 1, names.len()),
            " ↑↓ 选择   Enter 跳转   Esc 返回",
        );
        let limit = (self.rows - 2) as usize;
        let start = selected
            .saturating_sub(limit / 2)
            .min(names.len().saturating_sub(limit));
        let mut lines = Vec::<Span>::new();
        for (i, name) in names.iter().enumerate().skip(start).take(limit) {
            let active = selected == i;
            let label = format!(
                " {} {:>5}  {}\n",
                if active { "▸" } else { " " },
                i + 1,
                clip(name, self.cols as usize - 11)
            );
            lines.push(if active {
                label.fg(MINT).bold()
            } else {
                label.fg(INK)
            });
        }
        place(&self.body, 0, 1, self.cols, self.rows - 2);
        self.body.set_text(lines);
    }
}
