use crate::{
    Args,
    library::{self, Item, Kind},
    loader::{Loader, Page},
    ui::{Camera, Ui},
};
use anyhow::{Context, Result};
use cbz_reader::{
    book::{Book, is_image},
    layout,
};
use opentui::{
    app::App,
    input::{KeyCode, KeyEventKind, MouseEventKind},
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

struct Reading {
    path: PathBuf,
    names: Vec<String>,
    loader: Loader,
    page: usize,
    camera: Camera,
    full: bool,
    jump: Option<String>,
    contents: Option<usize>,
}

pub struct Reader {
    ui: Ui,
    dir: PathBuf,
    items: Vec<Item>,
    selected: usize,
    reading: Option<Reading>,
    double: bool,
    rtl: bool,
    ticket: u64,
    history: Option<PathBuf>,
    help: bool,
    error: String,
}

impl Reader {
    pub fn attach(app: &App, args: Args) -> Result<Rc<RefCell<Self>>> {
        let mut state = Self {
            ui: Ui::new(app, args.protocol.into()),
            dir: std::env::current_dir()?,
            items: vec![],
            selected: 0,
            reading: None,
            double: args.double,
            rtl: args.rtl,
            ticket: 0,
            history: if args.no_history {
                None
            } else {
                library::state_dir()
            },
            help: false,
            error: String::new(),
        };
        let path = args.path.as_deref().unwrap_or(&state.dir).to_owned();
        let page = args.page.map(|n| n.get() - 1);
        if let Err(e) = state.visit(app, &path, args.browse || args.path.is_none(), page) {
            let _ = state.browse(path.parent().unwrap_or(&path), Some(&path));
            state.error = e.to_string();
        }
        state.draw(app);
        let state = Rc::new(RefCell::new(state));
        let reader = state.clone();
        app.on_key(move |cx, event| {
            if event.kind == KeyEventKind::Release {
                return;
            }
            if event.matches("q") || event.matches("Q") {
                cx.quit();
                return;
            }
            if event.modifiers.contains(opentui::input::Modifiers::CTRL) {
                return;
            }
            let code = match event.code {
                KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
                c => c,
            };
            reader.borrow_mut().input(cx.app(), code);
        });
        let reader = state.clone();
        app.on_mouse(move |cx, event| {
            let code = match event.kind {
                MouseEventKind::ScrollDown => KeyCode::Down,
                MouseEventKind::ScrollUp => KeyCode::Up,
                _ => return,
            };
            reader.borrow_mut().input(cx.app(), code);
        });
        let reader = state.clone();
        app.on_resize(move |cx, _, _| reader.borrow_mut().draw(cx.app()));
        let reader = state.clone();
        app.on_message::<Page>(move |cx, page| {
            let mut state = reader.borrow_mut();
            if state.ticket == page.ticket && state.reading.is_some() {
                state.ui.loaded(cx.app(), page);
                state.draw(cx.app());
            }
        });
        Ok(state)
    }

    pub fn save(&self) -> Result<()> {
        if let (Some(dir), Some(r)) = (&self.history, &self.reading) {
            library::save(dir, &r.path, r.page).context("无法保存阅读进度")?;
        }
        Ok(())
    }

    fn browse(&mut self, path: &Path, highlight: Option<&Path>) -> Result<()> {
        self.items = library::list(path)?;
        self.dir = path.to_owned();
        self.selected = self
            .items
            .iter()
            .position(|i| Some(i.path.as_path()) == highlight)
            .unwrap_or(0);
        Ok(())
    }

    fn visit(&mut self, app: &App, path: &Path, browse: bool, page: Option<usize>) -> Result<()> {
        let directory = path.is_dir();
        if directory && (browse || !library::list(path)?.iter().any(|i| i.kind == Kind::Image)) {
            return self.browse(path, None);
        }
        let image = !directory && is_image(&path.to_string_lossy());
        let source = if image {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        let book = Book::open(source)?;
        let names: Vec<_> = (0..book.len()).map(|i| book.name(i).to_owned()).collect();
        let selected = if image {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            Some(
                names
                    .iter()
                    .position(|n| *n == name)
                    .context("目录中没有此图片")?,
            )
        } else {
            None
        };
        let index = page
            .or(selected)
            .or_else(|| library::resume(self.history.as_deref(), source))
            .unwrap_or(0)
            .min(names.len() - 1);
        self.reading = Some(Reading {
            path: source.into(),
            names,
            loader: Loader::new(book, app.proxy()),
            page: index,
            camera: Camera::default(),
            full: false,
            jump: None,
            contents: None,
        });
        self.reload();
        Ok(())
    }

    fn reload(&mut self) {
        let Some(r) = &mut self.reading else { return };
        self.ticket += 1;
        self.ui.reset();
        let pages = layout::spread(r.page, r.names.len(), self.double, self.rtl);
        r.loader.load(self.ticket, pages);
    }

    fn input(&mut self, app: &App, key: KeyCode) {
        self.error.clear();
        if self.help {
            self.help = false;
        } else if matches!(key, KeyCode::Char('?') | KeyCode::F(1)) {
            self.help = true;
        } else if self.reading.is_some() {
            self.read_key(app, key);
        } else if let Err(e) = self.shelf_key(app, key) {
            self.error = e.to_string();
        }
        self.draw(app);
    }

    fn shelf_key(&mut self, app: &App, key: KeyCode) -> Result<()> {
        use KeyCode::*;
        match key {
            Left | Escape | Backspace => {
                let old = self.dir.clone();
                if let Some(parent) = old.parent() {
                    self.browse(parent, Some(&old))?;
                }
            }
            Right | Enter => {
                if let Some(item) = self.items.get(self.selected) {
                    let path = item.path.clone();
                    if item.kind == Kind::Parent {
                        self.browse(&path, Some(&self.dir.clone()))?;
                    } else {
                        self.visit(app, &path, key == Right, None)?;
                    }
                }
            }
            _ => self.selected = move_index(key, self.selected, self.items.len(), app.size().1),
        }
        Ok(())
    }

    fn read_key(&mut self, app: &App, key: KeyCode) {
        use KeyCode::*;
        let r = self.reading.as_mut().unwrap();
        let total = r.names.len();
        let old = r.page;
        if let Some(ref mut cursor) = r.contents {
            match key {
                Escape | Char('t') => r.contents = None,
                Enter => {
                    r.page = *cursor;
                    r.contents = None;
                }
                _ => *cursor = move_index(key, *cursor, total, app.size().1),
            }
        } else if let Some(ref mut input) = r.jump {
            match key {
                Escape => r.jump = None,
                Backspace => {
                    input.pop();
                }
                Char(c @ '0'..='9') if input.len() < 9 => input.push(c),
                Enter => {
                    if let Ok(n) = input.parse::<usize>()
                        && (1..=total).contains(&n)
                    {
                        r.page = n - 1;
                        r.jump = None;
                    }
                }
                _ => {}
            }
        } else {
            let cam = &mut r.camera;
            let turn = |forward| layout::turn(old, total, self.double, forward);
            match key {
                Left | Char('h') => r.page = turn(self.rtl),
                Right | Char('l') => r.page = turn(!self.rtl),
                PageUp => r.page = turn(false),
                PageDown | Char(' ') => r.page = turn(true),
                Home => r.page = 0,
                End => r.page = layout::last(total, self.double),
                Char('v') => {
                    self.double = !self.double;
                    self.reload();
                    return;
                }
                Char('r') => {
                    self.rtl = !self.rtl;
                    if self.double {
                        self.reload();
                    }
                    return;
                }
                Char('t') => r.contents = Some(old),
                Char('g') => r.jump = Some(String::new()),
                Char(c @ '1'..='9') => r.jump = Some(c.to_string()),
                Tab => r.full = !r.full,
                Char('w' | 'f' | '0') => {
                    let width = key == Char('w') || (key == Char('0') && cam.width);
                    *cam = Camera {
                        width,
                        ..Default::default()
                    };
                }
                Char('+' | '=') => cam.zoom = (cam.zoom * 1.25).min(8.),
                Char('-') => cam.zoom = (cam.zoom / 1.25).max(1.),
                Char('a' | 'd') => {
                    let delta = if key == Char('a') { -1. } else { 1. };
                    cam.x = (cam.x + delta * self.ui.step(true)).clamp(0., 1.);
                }
                Down | Up | Char('j' | 'k') => {
                    let down = matches!(key, Down | Char('j'));
                    let step = self.ui.step(false);
                    if step == 0. {
                        r.page = turn(down);
                    } else {
                        cam.y = (cam.y + if down { step } else { -step }).clamp(0., 1.);
                    }
                }
                Escape | Char('b') => {
                    let path = r.path.clone();
                    let saved = self.save();
                    self.reading = None;
                    self.ui.reset();
                    let parent = path.parent().unwrap_or(&path);
                    if let Err(e) = self.browse(parent, Some(&path)).and(saved) {
                        self.error = e.to_string();
                    }
                    return;
                }
                _ => {}
            }
        }
        if r.page != old {
            r.camera.x = 0.5;
            r.camera.y = 0.;
            self.reload();
        }
    }

    fn draw(&mut self, app: &App) {
        if !self.ui.begin(app) {
            return;
        }
        if self.help {
            return self.ui.help();
        }
        let Some(r) = &self.reading else {
            return self.ui.shelf(
                &self.dir.to_string_lossy(),
                &self.items,
                self.selected,
                &self.error,
            );
        };
        if let Some(selected) = r.contents {
            return self.ui.contents(&r.names, selected);
        }
        let total = r.names.len();
        let order = layout::spread(r.page, total, self.double, self.rtl);
        let full = r.full && r.jump.is_none();
        if !full {
            let page = r.page + 1;
            let count = if order.len() == 2 {
                format!("{page}–{} / {total}", page + 1)
            } else {
                format!("{page} / {total}")
            };
            let name = r.path.file_name().unwrap_or_default().to_string_lossy();
            let pages = order
                .iter()
                .map(|&i| r.names[i].as_str())
                .collect::<Vec<_>>()
                .join(" │ ");
            let footer = if let Some(jump) = &r.jump {
                format!(" 跳到 {jump}▏  1–{total}  Enter 确认  Esc 取消")
            } else {
                let display = if self.double { "双页" } else { "单页" };
                let direction = if self.rtl { "右→左" } else { "左→右" };
                let fit = if r.camera.width { "适宽" } else { "整页" };
                format!(
                    " V {display}   R {direction}   T 目录   {fit} {:.0}%   ? 帮助   Esc 书架   Q 退出",
                    r.camera.zoom * 100.
                )
            };
            self.ui
                .bars(&format!("{name}  /  {pages}"), &count, &footer);
        }
        self.ui.pages(order.len(), r.camera, full);
    }
}

fn move_index(key: KeyCode, cur: usize, len: usize, rows: u16) -> usize {
    use KeyCode::*;
    let step = rows.saturating_sub(3).max(1) as usize;
    let end = len.saturating_sub(1);
    match key {
        Up | Char('k') => cur.saturating_sub(1),
        Down | Char('j') => (cur + 1).min(end),
        PageUp => cur.saturating_sub(step),
        PageDown => (cur + step).min(end),
        Home => 0,
        End => end,
        _ => cur,
    }
}
