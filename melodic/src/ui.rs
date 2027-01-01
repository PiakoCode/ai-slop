//! The OpenTUI interface: a large cover stage, a hidden-by-default song list sidebar, a bottom
//! control bar, and a help sheet.

use crate::covers::{CoverResult, CoverService, MainCover};
use crate::library::{CoverSource, THUMBNAIL_CANVAS, Track};
use crate::model::{Model, Repeat, Status, format_time, format_time_or_dashes};
use crate::mpris::{self, MprisControl, MprisService, MprisState, MprisUpdate};
use crate::player::{Player, PlayerEvent};
use crate::prefs::{SavedSession, SessionPrefs, VolumePrefs};
use mpris_server::{
    LoopStatus as MprisLoopStatus, Metadata as MprisMetadata,
    PlaybackStatus as MprisPlaybackStatus, Time as MprisTime, TrackId as MprisTrackId,
};
use opentui::native::{CapabilityFlags, Context, Image, Multiplexer};
use opentui::prelude::*;
use opentui::widget::{ImageFit, ImageProtocol, ImageView};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

// Monochrome palette: only the terminal's default foreground/background and the ANSI dim
// ("bright black") slot, so melodic follows the terminal's own colors with no accent theme.
const FG: Color = Color::DEFAULT_FOREGROUND;
const BG: Color = Color::DEFAULT_BACKGROUND;
const DIM: Color = Color::BRIGHT_BLACK;

const TICK_MS: u64 = 50;
const MIN_WIDTH: u16 = 56;
const MIN_HEIGHT: u16 = 18;
/// Each song-list row is two cells tall so its thumbnail can show a full cover using real image
/// cells (`ImageView`), while still fitting several tracks in the sidebar.
const LIST_ROW_HEIGHT: u16 = 2;
/// Thumbnail width in terminal cells. With two rows this is a square area in common terminals.
const LIST_THUMB_COLUMNS: u16 = 4;
/// Pool of overlay image views attached to the song list; enough for two rows per item even on
/// very tall terminals (covers lists up to 128 terminal rows).
const MAX_THUMB_OVERLAYS: usize = 64;
/// One wheel notch moves the list selection by a single item.
const WHEEL_STEP: isize = 1;
/// Minimum time between accepted wheel steps. High-resolution wheels and trackpads can emit many
/// scroll events in a burst; throttling keeps the list from flying past the target.
const WHEEL_COOLDOWN: Duration = Duration::from_millis(100);
/// Large libraries debounce filtering while typing; small libraries filter immediately.
const SEARCH_DEBOUNCE_THRESHOLD: usize = 128;
const SEARCH_DEBOUNCE_MS: u64 = 70;

type CoverEntry = (PathBuf, Track);
/// MPRIS `Position` is refreshed every N ticks (4 × 50 ms = 5 Hz) while playing. Clients read it on
/// demand anyway; announcing it at 20 Hz is wasteful.
const MPRIS_POSITION_TICKS: u32 = 4;

/// Whether the terminal actually displays images with a graphics protocol (Kitty/Sixel) rather
/// than Unicode half blocks. In graphics mode we park unused thumbnail overlays on a transparent
/// placeholder instead of hiding them, because removing an image node makes OpenTUI repaint and
/// re-upload every image on the following frame. Blocks mode is plain text, so hiding is cheaper
/// and keeps the fallback clean.
fn thumbnail_graphics_available(app: &App) -> bool {
    let Ok(capabilities) = app.session().capabilities() else {
        return false;
    };
    match capabilities.image_protocol {
        ImageProtocol::Kitty | ImageProtocol::Sixel => true,
        ImageProtocol::Blocks => false,
        ImageProtocol::Auto => {
            capabilities.multiplexer == Multiplexer::None
                && (capabilities.flags.contains(CapabilityFlags::KITTY_GRAPHICS)
                    || capabilities.flags.contains(CapabilityFlags::SIXEL))
        }
    }
}

/// Playback-state glyphs. Nerd Font mode swaps only these icons; every other symbol stays as-is.
#[derive(Clone, Copy)]
struct PlaybackIcons {
    play: &'static str,
    pause: &'static str,
    stop: &'static str,
}

const UNICODE_PLAYBACK_ICONS: PlaybackIcons = PlaybackIcons {
    play: "▶",
    pause: "‖",
    stop: "■",
};

const NERD_PLAYBACK_ICONS: PlaybackIcons = PlaybackIcons {
    play: "\u{f04b}",
    pause: "\u{f04c}",
    stop: "\u{f04d}",
};

impl PlaybackIcons {
    fn for_nerd_font(nerd_font: bool) -> Self {
        if nerd_font {
            NERD_PLAYBACK_ICONS
        } else {
            UNICODE_PLAYBACK_ICONS
        }
    }
}

/// Decoded thumbnails kept by the UI before a slot must request a fresh decode.
const THUMB_CACHE_LIMIT: usize = 256;

/// One pooled overlay image node. Bindings follow the cover key, not the row number, so filtering
/// or scrolling mostly moves existing image nodes instead of rebinding their images.
#[derive(Clone, Debug)]
struct ThumbBinding {
    key: Option<PathBuf>,
    /// Row currently displaying this binding, or `None` while hidden.
    row: Option<usize>,
    /// Last row the overlay node was positioned at.
    placed_row: Option<usize>,
    /// The overlay's current image belongs to `key`.
    image_loaded: bool,
    /// The overlay currently shows the fully transparent placeholder image.
    blank: bool,
}

impl Default for ThumbBinding {
    fn default() -> Self {
        Self {
            key: None,
            row: None,
            placed_row: None,
            image_loaded: false,
            blank: true,
        }
    }
}

fn too_small(width: u16, height: u16) -> bool {
    width < MIN_WIDTH || height < MIN_HEIGHT
}

fn small_message(width: u16, height: u16) -> String {
    format!("Current {width}×{height} — resize to at least {MIN_WIDTH}×{MIN_HEIGHT}")
}

struct LibraryList {
    model: Rc<RefCell<Model>>,
    icons: PlaybackIcons,
    ui: RefCell<Option<Weak<Ui>>>,
    top: Cell<usize>,
    visible_items: Cell<usize>,
    last_wheel: Cell<Option<Instant>>,
    /// Incremented whenever the painted viewport (visible item count or first visible item)
    /// changes, so thumbnail overlays only sync when the list layout actually moved.
    layout_version: Cell<u64>,
    layout_seen: Cell<(usize, usize)>,
}

impl LibraryList {
    fn new(model: Rc<RefCell<Model>>, icons: PlaybackIcons) -> Self {
        Self {
            model,
            icons,
            ui: RefCell::new(None),
            top: Cell::new(0),
            visible_items: Cell::new(0),
            last_wheel: Cell::new(None),
            layout_version: Cell::new(0),
            layout_seen: Cell::new((usize::MAX, usize::MAX)),
        }
    }

    fn note_layout(&self, visible: usize, top: usize) {
        let signature = (visible, top);
        if self.layout_seen.get() != signature {
            self.layout_seen.set(signature);
            self.layout_version
                .set(self.layout_version.get().wrapping_add(1));
        }
    }

    fn bind(&self, ui: Weak<Ui>) {
        *self.ui.borrow_mut() = Some(ui);
    }

    fn scroll(&self, delta: isize) -> bool {
        self.model.borrow_mut().move_selection(delta)
    }

    /// Clamp the first visible item so `selected` stays on screen. Shared by painting and by the
    /// overlay thumbnail sync so both agree on which tracks are visible.
    fn resolve_top(&self, visible: usize, count: usize, selected: usize) -> usize {
        if visible == 0 || count == 0 {
            self.top.set(0);
            return 0;
        }
        let mut top = self.top.get().min(count.saturating_sub(1));
        if selected < top {
            top = selected;
        }
        if selected >= top + visible {
            top = selected + 1 - visible;
        }
        top = top.min(count.saturating_sub(visible));
        self.top.set(top);
        top
    }
}

impl Component for LibraryList {
    fn paint(&self, painter: &mut Painter<'_>) {
        let (width, height) = painter.size();
        let w = width as usize;
        let h = height as usize;
        if w == 0 || h == 0 {
            self.visible_items.set(0);
            self.note_layout(0, 0);
            return;
        }
        let visible = h / LIST_ROW_HEIGHT as usize;
        self.visible_items.set(visible);
        if visible == 0 {
            self.note_layout(0, 0);
            return;
        }
        let model = self.model.borrow();
        let selected = model.selected;

        let dur_width = model.duration_width;
        // Row layout: [4-cell cover][gap][title ...][gap][state icon][gap][time], with the artist
        // on the second line. The cover cells are drawn by overlay image views.
        let thumb_x = 0usize;
        let x_title = thumb_x + LIST_THUMB_COLUMNS as usize + 1;
        let dur_x = w.saturating_sub(dur_width);
        let state_x = dur_x.saturating_sub(2);
        let title_width = state_x.saturating_sub(x_title + 1);

        let count = model.view.len();
        if count == 0 {
            self.top.set(0);
            self.note_layout(visible, 0);
            let (message, hint) = if model.tracks.is_empty() {
                ("Library is empty", None)
            } else {
                ("No tracks match your search", Some("Esc to clear filter"))
            };
            let wide_message = if model.tracks.is_empty() {
                "Library is empty"
            } else if painter.text_width(message) as usize <= w {
                message
            } else {
                "No matches"
            };
            let message_width = painter.text_width(wide_message) as usize;
            let x = w.saturating_sub(message_width) / 2;
            let has_hint = hint.is_some_and(|hint| {
                h >= 2 && !model.query.trim().is_empty() && painter.text_width(hint) as usize <= w
            });
            let y = (h / 2).saturating_sub(usize::from(has_hint));
            painter.text(x as i32, y as i32, wide_message, Style::new().fg(FG));
            if let Some(hint) = hint
                && has_hint
                && y + 1 < h
            {
                let hint_width = painter.text_width(hint) as usize;
                let hint_x = w.saturating_sub(hint_width) / 2;
                painter.text(hint_x as i32, (y + 1) as i32, hint, Style::new().fg(DIM));
            }
            return;
        }

        let top = self.resolve_top(visible, count, selected);
        self.note_layout(visible, top);
        for row in 0..visible {
            let Some(&library_index) = model.view.get(top + row) else {
                break;
            };
            let track = &model.tracks[library_index];
            let y = (row * LIST_ROW_HEIGHT as usize) as i32;
            let is_selected = top + row == selected;
            let is_current = model.current == Some(library_index);
            let is_playing = is_current && model.status != Status::Stopped;
            // Both the selected row and the playing row use ordinary full-row inverse highlight;
            // the animated note before the playing title keeps them distinguishable.
            let is_highlighted = is_selected || is_playing;
            if is_highlighted {
                // Inverse video without fixed colors: reverse spaces fill both lines and every
                // text cell is drawn with the terminal's reverse attribute.
                let inverse_spaces: Vec<PaintCell> = (0..width)
                    .map(|_| PaintCell::new(' ', Style::new().inverse()))
                    .collect();
                painter.cells(0, y, width, &inverse_spaces);
                painter.cells(0, y + 1, width, &inverse_spaces);
            }
            let solid = if is_highlighted {
                Style::new().inverse()
            } else {
                Style::new()
            };
            let dim = if is_highlighted {
                Style::new().inverse()
            } else {
                Style::new().fg(DIM)
            };

            // Tracks without cover art get a note placeholder; cover tracks stay blank here
            // and are filled by their overlay image view.
            if track.cover.is_none() {
                painter.text(
                    (thumb_x + 1) as i32,
                    y,
                    "♪",
                    if is_highlighted {
                        solid
                    } else {
                        Style::new().fg(DIM)
                    },
                );
            }

            let title_style = if is_current { solid.bold() } else { solid };
            paint_left(painter, x_title, y, &track.title, title_width, title_style);
            if is_playing && state_x > x_title {
                let icon = match model.status {
                    Status::Playing => self.icons.play,
                    Status::Paused => self.icons.pause,
                    Status::Stopped => self.icons.stop,
                };
                painter.text(state_x as i32, y, icon, solid.bold());
            }
            let duration = format_time_or_dashes(track.duration_secs());
            paint_right(painter, dur_x, y, &duration, dur_width, dim);
            paint_left(
                painter,
                x_title,
                y + 1,
                track.artist_or_unknown(),
                w.saturating_sub(x_title),
                dim,
            );
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_>, event: &MouseEvent, local: (i32, i32)) -> bool {
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if local.1 < 0 {
                    return false;
                }
                let row = local.1 as usize / LIST_ROW_HEIGHT as usize;
                if row >= self.visible_items.get() {
                    return false;
                }
                let position = self.top.get() + row;
                let (library_index, ui) = {
                    let mut model = self.model.borrow_mut();
                    let Some(&library_index) = model.view.get(position) else {
                        return false;
                    };
                    model.selected = position;
                    (
                        library_index,
                        self.ui.borrow().as_ref().and_then(Weak::upgrade),
                    )
                };
                // The widget is borrowed while its mouse handler runs. Deferring the UI refresh avoids
                // re-entering the widget's RefCell and keeps activation on the event-loop thread.
                if let Some(ui) = ui {
                    cx.defer(move |_cx| ui.activate_library_index(library_index));
                }
                true
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let now = cx.now();
                if self
                    .last_wheel
                    .get()
                    .is_some_and(|last| now.saturating_duration_since(last) < WHEEL_COOLDOWN)
                {
                    // Consume the burst event silently instead of letting it pile up.
                    return true;
                }
                self.last_wheel.set(Some(now));
                let delta = if matches!(event.kind, MouseEventKind::ScrollUp) {
                    -WHEEL_STEP
                } else {
                    WHEEL_STEP
                };
                self.scroll(delta);
                true
            }
            _ => false,
        }
    }
}

struct CoverPlaceholder;

impl Component for CoverPlaceholder {
    fn paint(&self, painter: &mut Painter<'_>) {
        let (width, height) = painter.size();
        let w = width as usize;
        let h = height as usize;
        if w < 4 || h < 2 {
            return;
        }
        let note = "♫";
        let note_width = painter.text_width(note) as usize;
        let note_x = w.saturating_sub(note_width) / 2;
        let show_label = h >= 4 && w >= 13;
        let note_y = if show_label { h / 2 - 1 } else { h / 2 };
        painter.text(
            note_x as i32,
            note_y as i32,
            note,
            Style::new().fg(FG).bold(),
        );
        if show_label && note_y + 2 < h {
            let label = "NO COVER ART";
            let label_width = painter.text_width(label) as usize;
            let label_x = w.saturating_sub(label_width) / 2;
            painter.text(
                label_x as i32,
                (note_y + 2) as i32,
                label,
                Style::new().fg(DIM),
            );
        }
    }
}

mod control_bar;
use control_bar::{ControlAction, ControlBar};

fn paint_hints(
    painter: &mut Painter<'_>,
    x_start: usize,
    y: i32,
    max_x: usize,
    hints: &[(&str, &str)],
) -> usize {
    let mut x = x_start;
    for (index, (key, description)) in hints.iter().enumerate() {
        let key_width = painter.text_width(key) as usize;
        let description_width = painter.text_width(description) as usize;
        let segment = key_width + 1 + description_width;
        let needed = if index == 0 { segment } else { 2 + segment };
        if x + needed > max_x {
            break;
        }
        if index > 0 {
            x += 2;
        }
        painter.text(x as i32, y, key, Style::new().fg(FG).bold());
        x += key_width + 1;
        painter.text(x as i32, y, description, Style::new().fg(DIM));
        x += description_width;
    }
    x
}

#[derive(Clone, PartialEq)]
struct MprisKey {
    playback_status: MprisPlaybackStatus,
    loop_status: MprisLoopStatus,
    shuffle: bool,
    volume_ppm: i64,
    current: Option<usize>,
    cover_url: Option<String>,
}

pub struct Ui {
    model: Rc<RefCell<Model>>,
    player: Rc<Player>,
    search: Input,
    search_slash: Text,
    sidebar: View,
    cover_stage: View,
    terminal_size: Cell<(u16, u16)>,
    sidebar_width: Cell<u16>,
    cover_padding: Cell<(u16, u16)>,
    resize_timer: Cell<Option<TimerId>>,
    progress_repaint_ticks: Cell<u32>,
    last_progress_second: Cell<u64>,
    track_scan: RefCell<Option<Receiver<Vec<Track>>>>,
    session_prefs: SessionPrefs,
    session_source: RefCell<Option<PathBuf>>,
    last_session_save: Cell<Instant>,
    search_timer: Cell<Option<TimerId>>,
    pending_search: RefCell<Option<String>>,
    library_list: Custom<LibraryList>,
    library_count: Text,
    title_color: Rc<Cell<Color>>,
    context: Context,
    thumb_overlays: Vec<ImageView>,
    /// Graphics mode parks unused overlays on this 1×1 transparent image instead of hiding them,
    /// because hiding an image node makes OpenTUI re-upload every image next frame (including the
    /// large cover stage). Blocks mode uses `visible(false)` instead.
    thumb_blank: Image,
    thumb_graphics: bool,
    thumb_cache: RefCell<HashMap<PathBuf, Option<Image>>>,
    thumb_cache_order: RefCell<VecDeque<PathBuf>>,
    thumb_bindings: RefCell<Vec<ThumbBinding>>,
    thumb_pending: RefCell<HashSet<PathBuf>>,
    thumb_layout_seen: Cell<(bool, u64)>,
    cover_service: CoverService,
    cover_view: ImageView,
    cover_placeholder: Custom<CoverPlaceholder>,
    mpris: MprisService,
    last_mpris_state: RefCell<Option<MprisState>>,
    last_mpris_key: RefCell<Option<MprisKey>>,
    last_mpris_position_us: Cell<i64>,
    mpris_position_ticks: Cell<u32>,
    last_count_text: RefCell<Option<String>>,
    loaded_cover_index: Cell<Option<usize>>,
    cover_settled_generation: Cell<Option<u64>>,
    cover_file: RefCell<Option<PathBuf>>,
    cover_url: RefCell<Option<String>>,
    displayed_cover_key: RefCell<Option<PathBuf>>,
    volume_prefs: VolumePrefs,
    control_bar: Custom<ControlBar>,
    help_overlay: View,
    small_overlay: View,
    small_detail: Text,
}

fn sidebar_width_for(terminal_width: u16) -> u16 {
    if terminal_width >= 120 {
        42
    } else if terminal_width >= 96 {
        38
    } else if terminal_width >= 80 {
        32
    } else if terminal_width >= 66 {
        28
    } else {
        24
    }
}

const COVER_HORIZONTAL_PADDING: u16 = 4;
/// Layout changes driven by terminal resizing are applied once the resize settles, avoiding
/// repeated sidebar/cover re-layout and image re-uploads while the window is being dragged.
const RESIZE_SETTLE_MS: u64 = 120;

fn cover_vertical_padding(terminal_height: u16) -> u16 {
    if terminal_height >= 30 {
        4
    } else if terminal_height >= 24 {
        2
    } else {
        1
    }
}

/// Gutters around the stage cover. When the sidebar is visible and takes more than 2/5 of the
/// terminal width, the cover gets the whole stage instead so it does not become too narrow.
fn cover_padding_for(
    terminal_width: u16,
    terminal_height: u16,
    sidebar_visible: bool,
) -> (u16, u16) {
    if sidebar_visible
        && u32::from(sidebar_width_for(terminal_width)) * 5 > u32::from(terminal_width) * 2
    {
        (0, 0)
    } else {
        (
            COVER_HORIZONTAL_PADDING,
            cover_vertical_padding(terminal_height),
        )
    }
}

#[derive(Clone, Copy)]
enum StartKind {
    Pick,
    Advance,
    Replay,
    Restart,
}

enum Decision {
    Play(usize),
    Replay(usize),
    StopAtEnd,
}

enum PlayToggle {
    Pause,
    Resume,
    Restart(usize),
    PlaySelected,
}

pub fn build_ui(
    app: &App,
    tracks: Vec<Track>,
    player: Player,
    mpris: MprisService,
    nerd_font: bool,
    volume_prefs: VolumePrefs,
    session_prefs: SessionPrefs,
) -> Rc<Ui> {
    let icons = PlaybackIcons::for_nerd_font(nerd_font);
    let saved_session = session_prefs.initial().clone();
    let sidebar_visible = saved_session.sidebar_visible.unwrap_or(true);
    let model = Rc::new(RefCell::new(Model::new(tracks)));
    {
        let mut model = model.borrow_mut();
        if let Some(volume) = volume_prefs.initial_volume() {
            model.volume = volume;
        }
        if let Some(shuffle) = saved_session.shuffle {
            model.shuffle = shuffle;
        }
        if let Some(repeat) = saved_session.repeat.as_deref().and_then(Repeat::from_saved) {
            model.repeat = repeat;
        }
    }
    let player = Rc::new(player);
    let context = app.session().context().clone();
    let (initial_width, initial_height) = app.size();

    // Song list sidebar: hidden by default, revealed with Tab or by searching with `/`.
    let search = Input::new(app)
        .placeholder("Search music…")
        .colors(FG, Color::TRANSPARENT)
        .focused_colors(FG, Color::TRANSPARENT)
        .placeholder_color(DIM)
        .cursor_color(FG)
        .grow(1.0)
        .height(1);
    let slash = Text::new(app, " / ").fg(DIM).bold();
    let search_row = View::new(app)
        .row()
        .align_items(Align::Center)
        .height(1)
        .child(&slash)
        .child(&search);

    let library_list = Custom::new(app, LibraryList::new(Rc::clone(&model), icons))
        .focusable(true)
        .grow(1.0)
        .min_height(1);
    // Overlay image views paint each visible row's complete cover into the thumbnail column of
    // the custom-drawn list, using the terminal's best image protocol (or half blocks).
    let thumb_graphics = thumbnail_graphics_available(app);
    let thumb_blank = Image::from_rgba(&context, 1, 1, &[0, 0, 0, 0])
        .expect("1x1 transparent thumbnail placeholder");
    let thumb_overlays: Vec<ImageView> = (0..MAX_THUMB_OVERLAYS)
        .map(|_| {
            let overlay = ImageView::new(app)
                .absolute()
                .position(Edge::Left, 0u32)
                .position(Edge::Top, 0u32)
                .width(LIST_THUMB_COLUMNS)
                .height(LIST_ROW_HEIGHT)
                .fit(ImageFit::Contain)
                .protocol(ImageProtocol::Auto);
            if thumb_graphics {
                overlay.image(Some(thumb_blank.clone()));
            } else {
                overlay.visible(false);
            }
            let _ = library_list.child(&overlay);
            overlay
        })
        .collect();
    let library_count = Text::new(app, "")
        .wrap(WrapMode::None)
        .truncate(true)
        .fg(DIM);
    let sidebar = View::new(app)
        .column()
        .width(sidebar_width_for(initial_width))
        .min_width(24)
        .border(BorderStyle::Rounded)
        .border_color(DIM)
        .title(" Library ")
        .title_color(FG)
        .padding_x(1)
        .visible(sidebar_visible)
        .child(&search_row)
        .child(&library_list)
        .child(&library_count);

    // Cover stage: the cover floats in the open area; it gets no frame of its own.
    let cover_view = ImageView::new(app)
        .grow(1.0)
        .fit(ImageFit::Contain)
        .protocol(ImageProtocol::Auto)
        .visible(false);
    let cover_placeholder = Custom::new(app, CoverPlaceholder).grow(1.0).visible(true);
    let (cover_pad_x, cover_pad_y) =
        cover_padding_for(initial_width, initial_height, sidebar_visible);
    let cover_stage = View::new(app)
        .column()
        .grow(1.0)
        .padding_x(cover_pad_x)
        .padding_y(cover_pad_y)
        .child(&cover_view)
        .child(&cover_placeholder);

    // Control bar: title, progress, volume, mode badges, and key hints.
    let title_color = Rc::new(Cell::new(FG));
    let control_bar = Custom::new(
        app,
        ControlBar {
            model: Rc::clone(&model),
            icons,
            title_color: Rc::clone(&title_color),
            ui: RefCell::new(None),
            progress_bar: Cell::new(None),
            volume_bar: Cell::new(None),
            hits: RefCell::new(Vec::new()),
            drag: Cell::new(None),
        },
    )
    .height(3);
    let control_panel = View::new(app)
        .column()
        .height(5)
        .margin_edge(Edge::Top, 1)
        .border(BorderStyle::Rounded)
        .border_color(DIM)
        .padding_x(2)
        .child(&control_bar);

    // Main column: rounded cover stage above the control bar, to the right of the sidebar.
    let main = View::new(app)
        .column()
        .grow(1.0)
        .min_height(4)
        .child(&cover_stage)
        .child(&control_panel);

    // Content: playlist sidebar (hidden by default) + the now-playing column.
    let content = View::new(app)
        .row()
        .grow(1.0)
        .gap(1)
        .child(&sidebar)
        .child(&main);

    // Outer frame: one rounded border around the whole interface with an even inner gutter.
    let outer = View::new(app)
        .column()
        .grow(1.0)
        .margin(1)
        .border(BorderStyle::Rounded)
        .border_color(DIM)
        .padding(1)
        .child(&content);

    // Help overlay, hidden until `?` is pressed.
    let help_overlay = build_help_overlay(app);

    // Covers the interface when the terminal is too small for the layout.
    let small_detail = Text::new(app, small_message(initial_width, initial_height)).fg(DIM);
    let small_overlay = View::new(app)
        .absolute()
        .position(Edge::Left, 0)
        .position(Edge::Top, 0)
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .z_index(20)
        .bg(BG)
        .column()
        .justify(Justify::Center)
        .align_items(Align::Center)
        .gap(1)
        .visible(too_small(initial_width, initial_height))
        .child(&Text::new(app, "Terminal too small").fg(FG).bold())
        .child(&small_detail);

    app.root()
        .column()
        .child(&outer)
        .child(&help_overlay)
        .child(&small_overlay);

    let ui = Rc::new(Ui {
        model,
        player,
        search,
        search_slash: slash,
        sidebar,
        cover_stage,
        terminal_size: Cell::new((initial_width, initial_height)),
        sidebar_width: Cell::new(sidebar_width_for(initial_width)),
        cover_padding: Cell::new((cover_pad_x, cover_pad_y)),
        resize_timer: Cell::new(None),
        progress_repaint_ticks: Cell::new(0),
        last_progress_second: Cell::new(0),
        track_scan: RefCell::new(None),
        session_prefs,
        session_source: RefCell::new(None),
        last_session_save: Cell::new(Instant::now()),
        search_timer: Cell::new(None),
        pending_search: RefCell::new(None),
        library_list,
        library_count,
        title_color,
        context,
        thumb_bindings: RefCell::new(vec![ThumbBinding::default(); thumb_overlays.len()]),
        thumb_overlays,
        thumb_blank,
        thumb_graphics,
        thumb_cache: RefCell::new(HashMap::new()),
        thumb_cache_order: RefCell::new(VecDeque::new()),
        thumb_pending: RefCell::new(HashSet::new()),
        thumb_layout_seen: Cell::new((false, 0)),
        cover_service: CoverService::spawn(),
        cover_view,
        cover_placeholder,
        mpris,
        last_mpris_state: RefCell::new(None),
        last_mpris_key: RefCell::new(None),
        last_mpris_position_us: Cell::new(0),
        mpris_position_ticks: Cell::new(0),
        last_count_text: RefCell::new(None),
        loaded_cover_index: Cell::new(None),
        cover_settled_generation: Cell::new(None),
        cover_file: RefCell::new(None),
        cover_url: RefCell::new(None),
        displayed_cover_key: RefCell::new(None),
        volume_prefs,
        control_bar,
        help_overlay,
        small_overlay,
        small_detail,
    });
    ui.wire(app);
    ui.restore_session(&saved_session);
    if sidebar_visible {
        ui.sync_cover_padding();
        ui.library_list.focus();
    }
    ui.refresh();
    ui
}

fn help_pair(key_a: &str, text_a: &str, key_b: &str, text_b: &str) -> Content {
    vec![
        format!("  {key_a:<7} ").fg(FG).bold(),
        format!("{text_a:<8} ").fg(DIM),
        format!("{key_b:<7} ").fg(FG).bold(),
        text_b.to_string().fg(DIM),
    ]
    .into()
}

fn build_help_overlay(app: &App) -> View {
    let sheet = View::new(app)
        .column()
        .width(Length::Percent(82.0))
        .max_width(52)
        .child(
            &Text::new(app, "Keyboard Shortcuts")
                .fg(FG)
                .bold()
                .align(Alignment::Center),
        )
        .child(
            &Text::new(app, "NAVIGATION")
                .fg(FG)
                .bold()
                .margin_edge(Edge::Top, 1),
        )
        .child(&Text::new(
            app,
            help_pair("↑/k ↓/j", "move", "Enter", "play"),
        ))
        .child(&Text::new(
            app,
            help_pair("Ctrl+B/F", "page", "Ctrl+U/D", "half page"),
        ))
        .child(&Text::new(app, help_pair("/", "search", "Tab", "list")))
        .child(&Text::new(
            app,
            help_pair("Esc", "close", "Space", "play/pause"),
        ))
        .child(
            &Text::new(app, "PLAYBACK")
                .fg(FG)
                .bold()
                .margin_edge(Edge::Top, 1),
        )
        .child(&Text::new(app, help_pair("n / p", "next", "?", "help")))
        .child(&Text::new(
            app,
            help_pair("←/h →/l", "seek 5s", "+ / -", "volume"),
        ))
        .child(&Text::new(app, help_pair("m", "mute", "s", "shuffle")))
        .child(&Text::new(app, help_pair("r", "repeat", "q", "quit")))
        .child(
            &Text::new(app, "? / Esc close")
                .fg(DIM)
                .align(Alignment::Center)
                .margin_edge(Edge::Top, 1),
        );

    View::new(app)
        .absolute()
        .position(Edge::Left, 0)
        .position(Edge::Top, 0)
        .width(Length::Percent(100.0))
        .height(Length::Percent(100.0))
        .z_index(10)
        .bg(BG)
        .justify(Justify::Center)
        .align_items(Align::Center)
        .visible(false)
        .focusable(true)
        .child(&sheet)
}

impl Ui {
    fn wire(self: &Rc<Self>, app: &App) {
        self.library_list
            .with(|list| list.bind(Rc::downgrade(self)));
        self.control_bar.with(|bar| bar.bind(Rc::downgrade(self)));

        {
            let weak = Rc::downgrade(self);
            self.search.on_key(move |cx, key| {
                if let Some(ui) = weak.upgrade() {
                    ui.handle_search_key(cx, key);
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            self.search.on_change(move |cx, text| {
                if let Some(ui) = weak.upgrade() {
                    ui.on_search_change(cx, text);
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            self.search.on_focus(move |_cx, focused| {
                if let Some(ui) = weak.upgrade() {
                    ui.search_slash.fg(if focused { FG } else { DIM });
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            app.on_key(move |cx, key| {
                if let Some(ui) = weak.upgrade() {
                    ui.handle_key(cx, key);
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            app.on_resize(move |cx, width, height| {
                if let Some(ui) = weak.upgrade() {
                    ui.small_overlay.visible(too_small(width, height));
                    ui.small_detail.set_text(small_message(width, height));
                    let timer_weak = weak.clone();
                    let timer =
                        cx.set_timeout(Duration::from_millis(RESIZE_SETTLE_MS), move |_cx| {
                            if let Some(ui) = timer_weak.upgrade() {
                                ui.apply_resize(width, height);
                            }
                        });
                    if let Some(previous) = ui.resize_timer.replace(Some(timer)) {
                        cx.cancel_timer(previous);
                    }
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            app.set_interval(Duration::from_millis(TICK_MS), move |cx| {
                if let Some(ui) = weak.upgrade() {
                    ui.tick(cx);
                }
            });
        }
    }

    fn refresh(self: &Rc<Self>) {
        // Custom widgets read the model when they paint, so touching them is enough to queue a repaint.
        self.library_list.update(|_| ());
        self.control_bar.update(|_| ());
        self.sync_texts();
        self.sync_mpris_state();
        self.sync_list_thumbnails();
    }

    fn perform_control_action(self: &Rc<Self>, action: ControlAction) {
        match action {
            ControlAction::TogglePlay => self.toggle_play(),
            ControlAction::ToggleShuffle => self.toggle_shuffle(),
            ControlAction::CycleRepeat => self.cycle_repeat(),
            ControlAction::ToggleMute => self.toggle_mute(),
        }
    }

    /// Lighter refresh for control-bar-only changes (progress, volume, mute) that cannot affect
    /// the song list, header statistics, or thumbnail window.
    fn refresh_control(&self) {
        self.control_bar.update(|_| ());
        self.sync_mpris_state();
    }

    /// Apply a settled terminal resize. Only changed values touch OpenTUI layout properties.
    fn apply_resize(self: &Rc<Self>, width: u16, height: u16) {
        self.terminal_size.set((width, height));
        let new_sidebar_width = sidebar_width_for(width);
        if self.sidebar_width.get() != new_sidebar_width {
            self.sidebar_width.set(new_sidebar_width);
            self.sidebar.width(new_sidebar_width);
        }
        self.sync_cover_padding();
        self.control_bar.update(|_| ());
    }

    /// Receives tracks after the background startup tag scan completes.
    pub fn attach_track_scan(&self, receiver: Receiver<Vec<Track>>) {
        *self.track_scan.borrow_mut() = Some(receiver);
    }

    fn poll_track_scan(self: &Rc<Self>) {
        let received = {
            let scan = self.track_scan.borrow();
            let Some(receiver) = scan.as_ref() else {
                return;
            };
            receiver.try_recv()
        };
        let tracks = match received {
            Ok(tracks) => tracks,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.track_scan.borrow_mut().take();
                return;
            }
        };
        self.track_scan.borrow_mut().take();
        let (current_path, selected_path) = {
            let model = self.model.borrow();
            let current = model
                .current
                .and_then(|index| model.tracks.get(index).map(|track| track.path.clone()));
            let selected = model
                .selected_library_index()
                .and_then(|index| model.tracks.get(index).map(|track| track.path.clone()));
            (current, selected)
        };
        let (needs_cover, cover_generation, cover_index) = {
            let mut model = self.model.borrow_mut();
            let current_index = current_path
                .as_ref()
                .and_then(|path| tracks.iter().position(|track| &track.path == path));
            model.replace_tracks(tracks);
            if let Some(index) = current_index {
                model.current = Some(index);
                model.select_library_index(index);
                if model.duration <= 0.0
                    && let Some(track) = model.tracks.get(index)
                    && track.duration.is_some()
                {
                    model.duration = track.duration_secs();
                }
                if model.duration > 0.0 {
                    model.position = model.position.min(model.duration);
                    if let Some(resume) = model.resume_position {
                        model.resume_position = Some(resume.min(model.duration));
                    }
                }
            }
            if let Some(path) = selected_path
                && let Some(index) = model.tracks.iter().position(|track| track.path == path)
                && let Some(position) = model.view.iter().position(|&candidate| candidate == index)
            {
                model.selected = position;
            }
            let current_index = model.current;
            let needs_cover = current_index.is_some_and(|index| {
                model
                    .tracks
                    .get(index)
                    .is_some_and(|track| track.cover.is_some())
            }) && self.displayed_cover_key.borrow().is_none();
            (needs_cover, model.generation, current_index)
        };
        // Track metadata changed, so MPRIS needs to publish a fresh State.
        *self.last_mpris_key.borrow_mut() = None;
        if needs_cover && let Some(index) = cover_index {
            self.loaded_cover_index.set(None);
            self.cover_settled_generation.set(None);
            self.load_cover_for(index, cover_generation);
        }
        self.refresh();
    }

    pub fn set_session_source(&self, path: PathBuf) {
        *self.session_source.borrow_mut() = Some(path);
    }

    fn session_snapshot(&self) -> SavedSession {
        let model = self.model.borrow();
        SavedSession {
            source: self.session_source.borrow().clone(),
            track_path: model.current_track().map(|track| track.path.clone()),
            position_secs: model.position.max(0.0),
            shuffle: Some(model.shuffle),
            repeat: Some(model.repeat.as_str().to_string()),
            sidebar_visible: Some(self.sidebar.is_visible()),
        }
    }

    fn save_session(&self) {
        self.session_prefs.save(&self.session_snapshot());
    }

    fn restore_session(self: &Rc<Self>, saved: &SavedSession) {
        let Some(path) = &saved.track_path else {
            return;
        };
        let (index, has_cover, generation) = {
            let mut model = self.model.borrow_mut();
            let Some(index) = model.tracks.iter().position(|track| &track.path == path) else {
                return;
            };
            let has_cover = model.tracks[index].cover.is_some();
            let duration = model.tracks[index].duration_secs();
            let mut position = saved.position_secs.max(0.0);
            if duration > 0.0 {
                position = position.min(duration);
            }
            model.current = Some(index);
            model.position = position;
            model.duration = duration;
            model.resume_position = (position > 0.0).then_some(position);
            model.select_library_index(index);
            (index, has_cover, model.generation)
        };
        if has_cover {
            self.load_cover_for(index, generation);
        }
    }

    /// Recompute cover gutters for the current size and sidebar visibility.
    fn sync_cover_padding(&self) {
        let (width, height) = self.terminal_size.get();
        let (pad_x, pad_y) = cover_padding_for(width, height, self.sidebar.is_visible());
        if self.cover_padding.get() != (pad_x, pad_y) {
            self.cover_padding.set((pad_x, pad_y));
            self.cover_stage.padding_x(pad_x);
            self.cover_stage.padding_y(pad_y);
        }
    }

    fn touch_thumb_cache(&self, key: &PathBuf) {
        let mut order = self.thumb_cache_order.borrow_mut();
        order.retain(|existing| existing != key);
        order.push_back(key.clone());
    }

    fn thumb_cache_get(&self, key: &PathBuf) -> Option<Option<Image>> {
        let cached = self.thumb_cache.borrow().get(key).cloned()?;
        self.touch_thumb_cache(key);
        Some(cached)
    }

    /// Insert a decoded thumbnail while keeping an existing handle stable: replacing an image
    /// handle gives OpenTUI a fresh render-cache identity and makes the terminal re-upload it.
    fn insert_thumb_cache(&self, key: PathBuf, image: Option<Image>) {
        let mut cache = self.thumb_cache.borrow_mut();
        if let Some(existing) = cache.get(&key) {
            let keep_existing = existing.is_some() || image.is_none();
            if keep_existing {
                drop(cache);
                self.touch_thumb_cache(&key);
                return;
            }
        }
        cache.insert(key.clone(), image);
        let mut order = self.thumb_cache_order.borrow_mut();
        order.retain(|existing| existing != &key);
        order.push_back(key);
        while cache.len() > THUMB_CACHE_LIMIT {
            let Some(oldest) = order.pop_front() else {
                break;
            };
            cache.remove(&oldest);
        }
    }

    /// Store a worker thumbnail result. If the key already has a decoded image, keep its existing
    /// handle and skip rebinding overlay nodes; duplicate worker results must not flash the list.
    fn store_thumbnail_result(&self, key: &PathBuf, thumb_rgba: Option<Vec<u8>>) {
        if matches!(self.thumb_cache.borrow().get(key), Some(Some(_))) {
            self.touch_thumb_cache(key);
            return;
        }
        if thumb_rgba.is_none() && matches!(self.thumb_cache.borrow().get(key), Some(None)) {
            self.touch_thumb_cache(key);
            return;
        }
        let image = thumb_rgba.and_then(|pixels| {
            Image::from_rgba(&self.context, THUMBNAIL_CANVAS, THUMBNAIL_CANVAS, &pixels).ok()
        });
        self.insert_thumb_cache(key.clone(), image.clone());
        self.apply_thumbnail_to_slots(key, image.as_ref());
    }

    /// Apply a thumbnail to every overlay currently bound to `key`.
    fn apply_thumbnail_to_slots(&self, key: &PathBuf, image: Option<&Image>) {
        let mut bindings = self.thumb_bindings.borrow_mut();
        for (index, binding) in bindings.iter_mut().enumerate() {
            if binding.key.as_ref() != Some(key) {
                continue;
            }
            let Some(overlay) = self.thumb_overlays.get(index) else {
                break;
            };
            match image {
                Some(image) => {
                    overlay.image(Some(image.clone()));
                    overlay.visible(true);
                    binding.image_loaded = true;
                    binding.blank = false;
                }
                None => {
                    if self.thumb_graphics {
                        overlay.image(Some(self.thumb_blank.clone()));
                    } else {
                        overlay.image(None);
                        overlay.visible(false);
                    }
                    binding.image_loaded = false;
                    binding.blank = true;
                }
            }
        }
    }

    /// Prefetch thumbnails for the tracks next to the one that just started, so opening the list
    /// or stepping through nearby tracks usually finds them already decoded.
    fn prefetch_neighbors(&self, index: usize) {
        let (candidates, next_main): (Vec<CoverEntry>, Option<CoverEntry>) = {
            let model = self.model.borrow();
            let count = model.tracks.len();
            let mut candidates = Vec::new();
            let mut next_main = None;
            for offset in [-2isize, -1, 1, 2] {
                let Some(target) = index.checked_add_signed(offset) else {
                    continue;
                };
                if target >= count {
                    continue;
                }
                let track = &model.tracks[target];
                if let Some(key) = cover_key(track) {
                    if offset == 1 {
                        next_main = Some((key.clone(), track.clone()));
                    }
                    candidates.push((key, track.clone()));
                }
            }
            (candidates, next_main)
        };
        if let Some((key, track)) = next_main {
            self.cover_service.prefetch_main(track, key);
        }
        for (key, track) in candidates {
            if self.thumb_cache.borrow().contains_key(&key) {
                continue;
            }
            if self.thumb_pending.borrow_mut().insert(key.clone()) {
                self.cover_service.request_thumbnail(track, key);
            }
        }
    }

    /// Match the pooled overlay image nodes to the rows currently visible in the song list.
    /// Nodes follow cover keys: search/filter changes mostly move already-loaded image nodes to
    /// new rows instead of swapping their image handles, which keeps terminal image uploads stable.
    fn sync_list_thumbnails(&self) {
        let layout = (
            self.sidebar.is_visible(),
            self.library_list.with(|list| list.layout_version.get()),
        );
        self.thumb_layout_seen.set(layout);

        let overlays = &self.thumb_overlays;
        if overlays.is_empty() {
            return;
        }
        if !self.sidebar.is_visible() {
            let mut bindings = self.thumb_bindings.borrow_mut();
            for (index, binding) in bindings.iter_mut().enumerate() {
                binding.row = None;
                if !self.thumb_graphics && overlays[index].is_visible() {
                    overlays[index].visible(false);
                }
            }
            return;
        }

        let visible = self.library_list.with(|list| list.visible_items.get());
        let slot_count = visible.min(overlays.len());
        let (desired, top, count) = {
            let model = self.model.borrow();
            let count = model.view.len();
            let top = if count == 0 || visible == 0 {
                0
            } else {
                self.library_list
                    .with(|list| list.resolve_top(visible, count, model.selected))
            };
            let desired: Vec<Option<PathBuf>> = (0..slot_count)
                .map(|slot| {
                    model.view.get(top + slot).and_then(|&index| {
                        let track = &model.tracks[index];
                        cover_key(track)
                    })
                })
                .collect();
            (desired, top, count)
        };

        let mut requests: Vec<(PathBuf, Track)> = Vec::new();
        let mut bindings = self.thumb_bindings.borrow_mut();
        if bindings.len() != overlays.len() {
            bindings.resize(overlays.len(), ThumbBinding::default());
        }
        let previous_rows: Vec<Option<usize>> =
            bindings.iter().map(|binding| binding.row).collect();
        for binding in bindings.iter_mut() {
            binding.row = None;
        }
        let mut used = vec![false; overlays.len()];

        for (row, key) in desired.iter().enumerate() {
            let Some(key) = key else {
                continue;
            };
            // Prefer an existing overlay already bound to this cover key, especially one that was
            // already at this row.
            let mut chosen = None;
            for index in 0..bindings.len() {
                if !used[index] && bindings[index].key.as_ref() == Some(key) {
                    if previous_rows[index] == Some(row) {
                        chosen = Some(index);
                        break;
                    }
                    if chosen.is_none() {
                        chosen = Some(index);
                    }
                }
            }
            if chosen.is_none() {
                let mut fallback = None;
                for index in 0..bindings.len() {
                    if used[index] {
                        continue;
                    }
                    if previous_rows[index] == Some(row) {
                        chosen = Some(index);
                        break;
                    }
                    if fallback.is_none()
                        && (bindings[index].key.is_none() || previous_rows[index].is_none())
                    {
                        fallback = Some(index);
                    }
                    if fallback.is_none() {
                        fallback = Some(index);
                    }
                }
                chosen = chosen.or(fallback);
            }
            let Some(index) = chosen else {
                break;
            };
            used[index] = true;
            let binding = &mut bindings[index];
            let overlay = &overlays[index];
            let same_key = binding.key.as_ref() == Some(key);
            let was_loaded = same_key && binding.image_loaded;
            let was_visible_here = previous_rows[index] == Some(row) && !binding.blank;
            if !same_key {
                binding.key = Some(key.clone());
                binding.image_loaded = false;
            }
            binding.row = Some(row);

            if was_loaded {
                if !overlay.is_visible() {
                    overlay.visible(true);
                }
                binding.blank = false;
            } else {
                match self.thumb_cache_get(key) {
                    Some(Some(image)) => {
                        overlay.image(Some(image));
                        overlay.visible(true);
                        binding.image_loaded = true;
                        binding.blank = false;
                    }
                    Some(None) => {
                        if self.thumb_graphics {
                            overlay.image(Some(self.thumb_blank.clone()));
                        } else {
                            overlay.image(None);
                            overlay.visible(false);
                        }
                        binding.image_loaded = false;
                        binding.blank = true;
                    }
                    None => {
                        // Keep the old image on this row visible until the replacement arrives;
                        // recycled overlays use the transparent blank in graphics mode or hide in
                        // blocks mode.
                        if !was_visible_here {
                            if self.thumb_graphics {
                                if !binding.blank {
                                    overlay.image(Some(self.thumb_blank.clone()));
                                    binding.blank = true;
                                }
                            } else {
                                overlay.image(None);
                                overlay.visible(false);
                                binding.blank = true;
                            }
                        }
                        binding.image_loaded = false;
                        if self.thumb_pending.borrow_mut().insert(key.clone())
                            && count > 0
                            && let Some(&library_index) = self.model.borrow().view.get(top + row)
                            && let Some(track) =
                                self.model.borrow().tracks.get(library_index).cloned()
                        {
                            requests.push((key.clone(), track));
                        }
                    }
                }
            }
            let row_y = row * LIST_ROW_HEIGHT as usize;
            if binding.placed_row != Some(row) {
                overlay.translate(0.0, row_y as f64);
                binding.placed_row = Some(row);
            }
        }

        for (index, binding) in bindings.iter_mut().enumerate() {
            if !used[index] && binding.row.is_none() {
                if self.thumb_graphics {
                    if !binding.blank {
                        overlays[index].image(Some(self.thumb_blank.clone()));
                        binding.blank = true;
                        binding.image_loaded = false;
                    }
                } else if overlays[index].is_visible() || !binding.blank {
                    overlays[index].image(None);
                    overlays[index].visible(false);
                    binding.blank = true;
                    binding.image_loaded = false;
                }
            }
        }
        drop(bindings);

        for (key, track) in requests {
            self.cover_service.request_thumbnail(track, key);
        }
    }

    /// Apply cover-worker results on the UI thread. Thumbnails update cached slots directly; the
    /// main cover updates the stage, title color, MPRIS art file, and published state.
    fn pump_cover_results(&self) {
        while let Some(result) = self.cover_service.try_recv() {
            match result {
                CoverResult::Thumbnail { key, thumb_rgba } => {
                    self.thumb_pending.borrow_mut().remove(&key);
                    self.store_thumbnail_result(&key, thumb_rgba);
                }
                CoverResult::Main(main) => self.apply_main_cover(main),
            }
        }
    }

    fn apply_main_cover(&self, main: MainCover) {
        let current_generation = self.model.borrow().generation;
        if main.generation != current_generation {
            // The user moved on before this cover finished; clean up its temporary art file.
            if let Some(path) = main.art_path {
                let _ = fs::remove_file(path);
            }
            return;
        }

        self.thumb_pending.borrow_mut().remove(&main.key);
        self.store_thumbnail_result(&main.key, main.thumb_rgba.clone());
        self.cover_settled_generation.set(Some(main.generation));

        let same_displayed_cover = self.displayed_cover_key.borrow().as_ref() == Some(&main.key);
        let mut stage_applied = false;
        if let Some(stage) = main.stage.as_ref()
            && let Ok(image) =
                Image::from_rgba(&self.context, stage.width, stage.height, &stage.pixels)
        {
            if !same_displayed_cover {
                self.cover_view.image(Some(image));
            }
            self.cover_view.visible(true);
            self.cover_placeholder.visible(false);
            *self.displayed_cover_key.borrow_mut() = Some(main.key.clone());
            self.title_color.set(
                main.color
                    .map(|[red, green, blue]| Color::rgb(red, green, blue))
                    .unwrap_or(FG),
            );
            stage_applied = true;
        }
        if !stage_applied {
            self.show_cover_placeholder();
            self.title_color.set(FG);
        }

        if let Some(path) = main.art_path {
            let url = mpris::file_url(&path);
            *self.cover_url.borrow_mut() = Some(url);
            *self.cover_file.borrow_mut() = Some(path);
        }
        self.control_bar.update(|_| ());
        self.sync_mpris_state();
    }

    fn build_mpris_state(&self, model: &Model) -> MprisState {
        let playback_status = match model.status {
            Status::Playing => MprisPlaybackStatus::Playing,
            Status::Paused => MprisPlaybackStatus::Paused,
            Status::Stopped => MprisPlaybackStatus::Stopped,
        };
        let loop_status = match model.repeat {
            Repeat::Off => MprisLoopStatus::None,
            Repeat::All => MprisLoopStatus::Playlist,
            Repeat::One => MprisLoopStatus::Track,
        };
        let mut builder = MprisMetadata::builder();
        if let (Some(index), Some(track)) = (model.current, model.current_track()) {
            let track_id = MprisTrackId::try_from(mpris::track_object_path(index))
                .unwrap_or(MprisTrackId::NO_TRACK);
            builder = builder
                .trackid(track_id)
                .title(track.title.clone())
                .artist([track.artist_or_unknown().to_string()])
                .url(mpris::file_url(&track.path));
            if let Some(album) = &track.album {
                builder = builder.album(album.clone());
            }
            if let Some(number) = track.track_no {
                builder = builder.track_number(number as i32);
            }
            if track.duration_secs() > 0.0 {
                builder = builder.length(MprisTime::from_micros(
                    (track.duration_secs() * 1_000_000.0).round() as i64,
                ));
            }
            if let Some(art_url) = self.cover_url.borrow().as_deref() {
                builder = builder.art_url(art_url.to_string());
            }
        } else {
            builder = builder.trackid(MprisTrackId::NO_TRACK);
        }
        MprisState {
            playback_status,
            loop_status,
            shuffle: model.shuffle,
            volume: (model.volume / 100.0).clamp(0.0, 1.0),
            metadata: builder.build(),
            position_us: (model.position.max(0.0) * 1_000_000.0).round() as i64,
        }
    }

    fn build_mpris_key(&self, model: &Model) -> MprisKey {
        MprisKey {
            playback_status: match model.status {
                Status::Playing => MprisPlaybackStatus::Playing,
                Status::Paused => MprisPlaybackStatus::Paused,
                Status::Stopped => MprisPlaybackStatus::Stopped,
            },
            loop_status: match model.repeat {
                Repeat::Off => MprisLoopStatus::None,
                Repeat::All => MprisLoopStatus::Playlist,
                Repeat::One => MprisLoopStatus::Track,
            },
            shuffle: model.shuffle,
            volume_ppm: ((model.volume / 100.0).clamp(0.0, 1.0) * 1_000_000.0).round() as i64,
            current: model.current,
            cover_url: self.cover_url.borrow().clone(),
        }
    }

    fn sync_mpris_state(&self) {
        let key = {
            let model = self.model.borrow();
            self.build_mpris_key(&model)
        };
        if self.last_mpris_key.borrow().as_ref() == Some(&key) {
            return;
        }
        let state = {
            let model = self.model.borrow();
            self.build_mpris_state(&model)
        };
        self.mpris.update(MprisUpdate::State(state.clone()));
        self.last_mpris_position_us.set(state.position_us);
        self.mpris_position_ticks.set(0);
        *self.last_mpris_key.borrow_mut() = Some(key);
        *self.last_mpris_state.borrow_mut() = Some(state);
    }

    fn sync_texts(&self) {
        let model = self.model.borrow();
        let total = model.tracks.len();
        let plural = if total == 1 { "" } else { "s" };
        let filtering = !model.query.trim().is_empty();
        let count_text = if filtering {
            format!("{} of {} tracks", model.view.len(), total)
        } else {
            format!("{total} track{plural}")
        };
        if self.last_count_text.borrow().as_deref() != Some(count_text.as_str()) {
            self.library_count.set_text(count_text.clone());
            *self.last_count_text.borrow_mut() = Some(count_text);
        }
    }

    fn move_selection(self: &Rc<Self>, delta: isize) {
        let changed = self.model.borrow_mut().move_selection(delta);
        if changed {
            self.refresh();
        }
    }

    fn move_selection_to(self: &Rc<Self>, position: usize) {
        let changed = self.model.borrow_mut().move_selection_to(position);
        if changed {
            self.refresh();
        }
    }

    /// Rows moved by one full page: the visible list height when the sidebar is open, otherwise a
    /// fixed fallback of 10 rows.
    fn list_page_size(&self) -> usize {
        let visible = self.library_list.with(|list| list.visible_items.get());
        if self.sidebar.is_visible() && visible > 0 {
            visible
        } else {
            10
        }
    }

    fn play_selected(self: &Rc<Self>) {
        let selected = self.model.borrow().selected_library_index();
        if let Some(index) = selected {
            self.start_track(index, StartKind::Pick);
        }
    }

    fn activate_library_index(self: &Rc<Self>, index: usize) {
        self.start_track(index, StartKind::Pick);
    }

    /// Load `index` and start it. `Pick` starts a new shuffle bag, `Advance` follows one already adjusted
    /// by next/previous, and `Replay` restarts the track without touching shuffle history.
    fn start_track(self: &Rc<Self>, index: usize, kind: StartKind) {
        if !self.player.is_alive() {
            let mut model = self.model.borrow_mut();
            model.status = Status::Stopped;
            model.error = Some("playback engine is not running (mpv exited)".to_string());
            drop(model);
            self.refresh();
            return;
        }
        let command = {
            let mut model = self.model.borrow_mut();
            if index >= model.tracks.len() {
                return;
            }
            let starts_new_bag = matches!(kind, StartKind::Pick)
                || (matches!(kind, StartKind::Advance) && model.current.is_none());
            if model.shuffle && starts_new_bag {
                model.reshuffle_with_current(Some(index));
            }
            let (path, duration) = {
                (
                    model.tracks[index].path.clone(),
                    model.tracks[index].duration_secs(),
                )
            };
            let resume = if matches!(kind, StartKind::Restart) {
                model.resume_position.take()
            } else {
                model.resume_position = None;
                None
            };
            model.current = Some(index);
            model.generation = model.generation.wrapping_add(1);
            model.status = Status::Playing;
            model.position = resume.unwrap_or(0.0);
            model.duration = duration;
            model.error = None;
            model.select_library_index(index);
            (model.generation, path, duration, resume)
        };
        self.load_cover_for(index, command.0);
        self.player.play(command.0, command.1, command.2);
        if let Some(position) = command.3
            && position > 0.0
        {
            self.player.seek_absolute(position);
        }
        self.refresh();
        self.save_session();
    }

    /// Load and decode cover art for `index` (if needed), then publish it both to the `ImageView`
    /// and, for MPRIS clients, as a `file://` URI backed by a temporary image file.
    fn load_cover_for(self: &Rc<Self>, index: usize, generation: u64) {
        // Replaying the same track keeps its already loaded cover and temporary art file.
        if self.loaded_cover_index.get() == Some(index)
            && self.cover_settled_generation.get().is_some()
        {
            self.cover_settled_generation.set(Some(generation));
            return;
        }
        self.loaded_cover_index.set(Some(index));
        self.clear_cover_file();
        self.cover_settled_generation.set(None);

        let track = { self.model.borrow().tracks.get(index).cloned() };
        let Some(track) = track else {
            self.show_cover_placeholder();
            self.title_color.set(FG);
            return;
        };
        if let Some(key) = cover_key(&track) {
            // Keep the previous cover and title color on screen while the next one decodes, so
            // switching tracks never blinks through the empty placeholder.
            self.cover_service.request_main(track, key, generation);
        } else {
            // A track with no cover art switches to the placeholder immediately.
            self.title_color.set(FG);
            self.show_cover_placeholder();
            self.cover_settled_generation.set(Some(generation));
        }
        self.prefetch_neighbors(index);
    }

    fn show_cover_placeholder(&self) {
        self.cover_view.visible(false);
        self.cover_placeholder.visible(true);
        self.displayed_cover_key.borrow_mut().take();
    }

    fn clear_cover_file(&self) {
        if let Some(path) = self.cover_file.borrow_mut().take() {
            let _ = fs::remove_file(path);
        }
        *self.cover_url.borrow_mut() = None;
    }

    fn stop_at_end(self: &Rc<Self>) {
        {
            let mut model = self.model.borrow_mut();
            model.status = Status::Stopped;
            if model.duration > 0.0 {
                model.position = model.duration;
            }
        }
        self.refresh();
    }

    fn on_track_ended(self: &Rc<Self>, generation: u64) {
        let should_advance = {
            let model = self.model.borrow();
            model.generation == generation && model.status == Status::Playing
        };
        if should_advance {
            self.next_track(true);
        }
    }

    fn next_track(self: &Rc<Self>, auto: bool) {
        let decision = {
            let mut model = self.model.borrow_mut();
            let count = model.tracks.len();
            if count == 0 {
                return;
            }
            let Some(current) = model.current else {
                drop(model);
                self.play_selected();
                return;
            };
            if auto && model.repeat == Repeat::One {
                Decision::Replay(current)
            } else if model.shuffle {
                if model.shuffle_order.len() != count
                    || model.shuffle_order.get(model.shuffle_pos).copied() != Some(current)
                {
                    model.reshuffle_with_current(Some(current));
                }
                if model.shuffle_pos + 1 < model.shuffle_order.len() {
                    model.shuffle_history.push(current);
                    model.shuffle_pos += 1;
                    Decision::Play(model.shuffle_order[model.shuffle_pos])
                } else if auto && model.repeat == Repeat::Off {
                    Decision::StopAtEnd
                } else {
                    let mut order = model.shuffle_indices();
                    if count > 1 && order.first() == Some(&current) {
                        order.swap(0, 1);
                    }
                    let next = order[0];
                    model.shuffle_order = order;
                    model.shuffle_pos = 0;
                    model.shuffle_history.clear();
                    Decision::Play(next)
                }
            } else if current + 1 < count {
                Decision::Play(current + 1)
            } else if auto && model.repeat == Repeat::Off {
                Decision::StopAtEnd
            } else {
                Decision::Play(0)
            }
        };

        match decision {
            Decision::Play(index) => self.start_track(index, StartKind::Advance),
            Decision::Replay(index) => self.start_track(index, StartKind::Replay),
            Decision::StopAtEnd => self.stop_at_end(),
        }
    }

    fn previous_or_restart(self: &Rc<Self>) {
        enum Previous {
            SeekStart,
            Play(usize),
        }

        let decision = {
            let mut model = self.model.borrow_mut();
            let count = model.tracks.len();
            if count == 0 {
                return;
            }
            let Some(current) = model.current else {
                drop(model);
                self.play_selected();
                return;
            };
            if model.status != Status::Stopped && model.position > 3.0 {
                model.position = 0.0;
                Previous::SeekStart
            } else if model.shuffle {
                if model.shuffle_order.len() != count
                    || model.shuffle_order.get(model.shuffle_pos).copied() != Some(current)
                {
                    model.reshuffle_with_current(Some(current));
                }
                if let Some(previous) = model.shuffle_history.pop() {
                    if let Some(position) = model
                        .shuffle_order
                        .iter()
                        .position(|candidate| *candidate == previous)
                    {
                        model.shuffle_pos = position;
                    } else {
                        model.reshuffle_with_current(Some(previous));
                    }
                    Previous::Play(previous)
                } else if model.shuffle_pos > 0 {
                    model.shuffle_pos -= 1;
                    Previous::Play(model.shuffle_order[model.shuffle_pos])
                } else {
                    model.shuffle_pos = count.saturating_sub(1);
                    Previous::Play(
                        model.shuffle_order[model.shuffle_pos.min(model.shuffle_order.len() - 1)],
                    )
                }
            } else if current > 0 {
                Previous::Play(current - 1)
            } else {
                Previous::Play(count - 1)
            }
        };

        match decision {
            Previous::SeekStart => {
                self.player.seek_absolute(0.0);
                self.refresh();
            }
            Previous::Play(index) => self.start_track(index, StartKind::Advance),
        }
    }

    fn toggle_play(self: &Rc<Self>) {
        let action = {
            let mut model = self.model.borrow_mut();
            match model.status {
                Status::Playing => {
                    model.status = Status::Paused;
                    PlayToggle::Pause
                }
                Status::Paused => {
                    model.status = Status::Playing;
                    PlayToggle::Resume
                }
                Status::Stopped => match model.current {
                    Some(index) => PlayToggle::Restart(index),
                    None => PlayToggle::PlaySelected,
                },
            }
        };
        match action {
            PlayToggle::Pause => {
                self.player.pause();
                self.refresh();
                self.save_session();
            }
            PlayToggle::Resume => {
                self.player.resume();
                self.refresh();
                self.save_session();
            }
            PlayToggle::Restart(index) => self.start_track(index, StartKind::Restart),
            PlayToggle::PlaySelected => self.play_selected(),
        }
    }

    fn seek_by(self: &Rc<Self>, delta: f64) {
        let target = {
            let model = self.model.borrow();
            if model.current.is_none() || model.status == Status::Stopped || model.duration <= 0.0 {
                None
            } else {
                Some(model.position + delta)
            }
        };
        if let Some(target) = target {
            self.seek_absolute_seconds(target);
        }
    }

    /// Seek to a fraction (0.0–1.0) of the current track, used by mouse clicks and drags on the
    /// progress bar.
    fn seek_fraction(self: &Rc<Self>, fraction: f64) {
        let duration = self.model.borrow().duration;
        if duration > 0.0 {
            self.seek_absolute_seconds(fraction.clamp(0.0, 1.0) * duration);
        }
    }

    /// Set the volume from a fraction (0.0–1.0), used by mouse clicks and drags on the volume bar.
    fn set_volume_fraction(self: &Rc<Self>, fraction: f64) {
        self.apply_volume(fraction.clamp(0.0, 1.0) * 100.0);
    }

    fn seek_absolute_seconds(self: &Rc<Self>, seconds: f64) {
        let target = {
            let model = self.model.borrow();
            if model.current.is_none() || model.status == Status::Stopped || model.duration <= 0.0 {
                return;
            }
            seconds.clamp(0.0, model.duration)
        };
        self.player.seek_absolute(target);
        self.model.borrow_mut().position = target;
        self.control_bar.update(|_| ());
        let micros = (target * 1_000_000.0).round() as i64;
        self.mpris.update(MprisUpdate::Position {
            micros,
            seeked: true,
        });
        self.last_mpris_position_us.set(micros);
        self.mpris_position_ticks.set(0);
        self.save_session();
    }

    fn apply_volume(self: &Rc<Self>, volume: f64) {
        let (volume, was_muted) = {
            let mut model = self.model.borrow_mut();
            let volume = volume.clamp(0.0, 100.0);
            model.volume = volume;
            let was_muted = model.muted;
            model.muted = false;
            (volume, was_muted)
        };
        self.player.set_volume(volume);
        if was_muted {
            self.player.set_muted(false);
        }
        self.volume_prefs.save(volume);
        self.refresh_control();
    }

    fn adjust_volume(self: &Rc<Self>, delta: f64) {
        let volume = self.model.borrow().volume + delta;
        self.apply_volume(volume);
    }

    fn set_repeat(self: &Rc<Self>, repeat: Repeat) {
        {
            let mut model = self.model.borrow_mut();
            if model.repeat == repeat {
                return;
            }
            model.repeat = repeat;
        }
        self.refresh();
        self.save_session();
    }

    /// MPRIS Stop: stop mpv and park the current track at the start without clearing it, so Play
    /// (or Space) can start it again.
    fn stop_playback(self: &Rc<Self>) {
        self.player.stop();
        {
            let mut model = self.model.borrow_mut();
            model.status = Status::Stopped;
            model.position = 0.0;
            model.resume_position = None;
        }
        self.refresh();
        self.save_session();
    }

    fn mpris_play(self: &Rc<Self>) {
        if self.model.borrow().status != Status::Playing {
            self.toggle_play();
        }
    }

    fn mpris_pause(self: &Rc<Self>) {
        if self.model.borrow().status == Status::Playing {
            self.toggle_play();
        }
    }

    fn handle_mpris_control(self: &Rc<Self>, cx: &mut Cx<'_>, control: MprisControl) {
        match control {
            MprisControl::Play => self.mpris_play(),
            MprisControl::Pause => self.mpris_pause(),
            MprisControl::PlayPause => self.toggle_play(),
            MprisControl::Stop => self.stop_playback(),
            MprisControl::Next => self.next_track(false),
            MprisControl::Previous => self.previous_or_restart(),
            MprisControl::SeekByMicros(offset) => self.seek_by(offset as f64 / 1_000_000.0),
            MprisControl::SetPosition { track_id, micros } => {
                let matches_current = {
                    let model = self.model.borrow();
                    model
                        .current
                        .is_some_and(|index| mpris::track_object_path(index) == track_id)
                };
                if matches_current {
                    self.seek_absolute_seconds(micros as f64 / 1_000_000.0);
                }
            }
            MprisControl::SetLoopStatus(loop_status) => {
                let repeat = match loop_status {
                    MprisLoopStatus::None => Repeat::Off,
                    MprisLoopStatus::Track => Repeat::One,
                    MprisLoopStatus::Playlist => Repeat::All,
                };
                self.set_repeat(repeat);
            }
            MprisControl::SetShuffle(shuffle) => {
                if self.model.borrow().shuffle != shuffle {
                    self.toggle_shuffle();
                }
            }
            MprisControl::SetVolume(volume) => self.apply_volume(volume * 100.0),
            MprisControl::Quit => cx.quit(),
        }
    }

    fn toggle_mute(self: &Rc<Self>) {
        let muted = {
            let mut model = self.model.borrow_mut();
            model.muted = !model.muted;
            model.muted
        };
        self.player.set_muted(muted);
        self.refresh();
    }

    fn toggle_shuffle(self: &Rc<Self>) {
        {
            let mut model = self.model.borrow_mut();
            model.shuffle = !model.shuffle;
            if model.shuffle {
                let current = model.current;
                model.reshuffle_with_current(current);
            } else {
                model.shuffle_order.clear();
                model.shuffle_pos = 0;
                model.shuffle_history.clear();
            }
        }
        self.refresh();
        self.save_session();
    }

    fn cycle_repeat(self: &Rc<Self>) {
        let next = self.model.borrow().repeat.cycle();
        self.set_repeat(next);
    }

    fn open_help(self: &Rc<Self>) {
        self.model.borrow_mut().help_open = true;
        self.help_overlay.visible(true);
        self.help_overlay.focus();
        self.refresh();
    }

    fn close_help(self: &Rc<Self>) {
        self.model.borrow_mut().help_open = false;
        self.help_overlay.visible(false);
        if self.sidebar.is_visible() {
            self.library_list.focus();
        }
        self.refresh();
    }

    /// Show the song list sidebar and focus its list.
    fn show_sidebar(self: &Rc<Self>) {
        self.sidebar.visible(true);
        self.sync_cover_padding();
        self.library_list.focus();
        self.refresh();
        self.save_session();
    }

    /// Hide the song list sidebar. Any focus inside it is dropped automatically, after which
    /// global playback keys keep working through the app handler.
    fn hide_sidebar(self: &Rc<Self>) {
        self.sidebar.visible(false);
        self.sync_cover_padding();
        self.refresh();
        self.save_session();
    }

    fn focus_search(self: &Rc<Self>) {
        let was_visible = self.sidebar.is_visible();
        self.sidebar.visible(true);
        if !was_visible {
            self.sync_cover_padding();
        }
        let query = self.model.borrow().query.clone();
        // Re-setting the value puts the cursor at the end of any existing query.
        self.search.set_value(&query);
        self.search.focus();
        if !was_visible {
            self.refresh();
        }
    }

    fn leave_search(self: &Rc<Self>, clear: bool) {
        self.pending_search.borrow_mut().take();
        if clear {
            self.search.set_value("");
            let mut model = self.model.borrow_mut();
            if !model.query.is_empty() {
                model.query.clear();
                model.refilter();
            }
        }
        self.library_list.focus();
        self.refresh();
    }

    fn clear_search(self: &Rc<Self>) {
        self.pending_search.borrow_mut().take();
        let had_query = {
            let mut model = self.model.borrow_mut();
            let had_query = !model.query.is_empty();
            if had_query {
                model.query.clear();
                model.refilter();
            }
            had_query
        };
        if had_query {
            self.search.set_value("");
            self.refresh();
        }
    }

    fn apply_search_query(self: &Rc<Self>, text: &str) {
        {
            let mut model = self.model.borrow_mut();
            model.query = text.to_string();
            model.refilter();
        }
        self.refresh();
    }

    fn flush_search_change(self: &Rc<Self>) {
        let pending = self.pending_search.borrow_mut().take();
        if let Some(text) = pending {
            self.apply_search_query(&text);
        }
    }

    fn on_search_change(self: &Rc<Self>, cx: &mut Cx<'_>, text: &str) {
        let large_library = self.model.borrow().tracks.len() > SEARCH_DEBOUNCE_THRESHOLD;
        if !large_library {
            if let Some(timer) = self.search_timer.replace(None) {
                cx.cancel_timer(timer);
            }
            self.pending_search.borrow_mut().take();
            self.apply_search_query(text);
            return;
        }
        *self.pending_search.borrow_mut() = Some(text.to_string());
        let weak = Rc::downgrade(self);
        let timer = cx.set_timeout(Duration::from_millis(SEARCH_DEBOUNCE_MS), move |_cx| {
            if let Some(ui) = weak.upgrade() {
                ui.flush_search_change();
            }
        });
        if let Some(previous) = self.search_timer.replace(Some(timer)) {
            cx.cancel_timer(previous);
        }
    }

    fn handle_search_key(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        if key.matches("escape") {
            cx.stop_propagation();
            self.pending_search.borrow_mut().take();
            self.leave_search(true);
        } else if key.matches("enter") {
            cx.stop_propagation();
            self.flush_search_change();
            self.play_selected();
            self.library_list.focus();
        } else if key.matches("up") {
            cx.stop_propagation();
            self.flush_search_change();
            self.move_selection(-1);
        } else if key.matches("down") {
            cx.stop_propagation();
            self.flush_search_change();
            self.move_selection(1);
        }
    }

    fn handle_key(self: &Rc<Self>, cx: &mut Cx<'_>, key: &KeyEvent) {
        if key.matches("ctrl+c") {
            cx.quit();
            cx.stop_propagation();
            return;
        }

        if self.model.borrow().help_open {
            if key.matches("escape") || key.matches("?") || key.matches("q") {
                self.close_help();
                cx.stop_propagation();
            }
            return;
        }

        let search_focused = self.search.is_focused();
        let list_focused = self.library_list.is_focused();
        if key.matches("tab") || key.matches("shift+tab") {
            if search_focused {
                self.library_list.focus();
            } else if list_focused {
                if key.matches("tab") {
                    self.hide_sidebar();
                } else {
                    self.focus_search();
                }
            } else {
                self.show_sidebar();
            }
            cx.stop_propagation();
            return;
        }
        if search_focused {
            return;
        }

        let handled = if key.matches("q") {
            cx.quit();
            true
        } else if key.matches("?") {
            self.open_help();
            true
        } else if key.matches("up") || key.matches("k") {
            self.move_selection(-1);
            true
        } else if key.matches("down") || key.matches("j") {
            self.move_selection(1);
            true
        } else if key.matches("pageup") || key.matches("ctrl+b") {
            let step = self.list_page_size() as isize;
            self.move_selection(-step);
            true
        } else if key.matches("pagedown") || key.matches("ctrl+f") {
            let step = self.list_page_size() as isize;
            self.move_selection(step);
            true
        } else if key.matches("ctrl+u") {
            let step = (self.list_page_size() / 2).max(1) as isize;
            self.move_selection(-step);
            true
        } else if key.matches("ctrl+d") {
            let step = (self.list_page_size() / 2).max(1) as isize;
            self.move_selection(step);
            true
        } else if key.matches("home") || key.matches("g") {
            self.move_selection_to(0);
            true
        } else if key.matches("end") || key.matches("G") {
            self.move_selection_to(usize::MAX);
            true
        } else if key.matches("enter") {
            self.play_selected();
            true
        } else if key.matches("space") {
            self.toggle_play();
            true
        } else if key.matches("n") {
            self.next_track(false);
            true
        } else if key.matches("p") {
            self.previous_or_restart();
            true
        } else if key.matches("s") {
            self.toggle_shuffle();
            true
        } else if key.matches("r") {
            self.cycle_repeat();
            true
        } else if key.matches("m") {
            self.toggle_mute();
            true
        } else if key.matches("left") || key.matches("h") {
            self.seek_by(-5.0);
            true
        } else if key.matches("right") || key.matches("l") {
            self.seek_by(5.0);
            true
        } else if key.matches("+") || key.matches("=") {
            self.adjust_volume(5.0);
            true
        } else if key.matches("-") || key.matches("_") {
            self.adjust_volume(-5.0);
            true
        } else if key.matches("/") {
            self.focus_search();
            true
        } else if key.matches("escape") {
            let has_query = !self.model.borrow().query.is_empty();
            if list_focused && !has_query {
                // Esc on the unfiltered list closes the sidebar (when it is open).
                if self.sidebar.is_visible() {
                    self.hide_sidebar();
                }
            } else if has_query {
                self.clear_search();
            }
            true
        } else {
            false
        };

        if handled {
            cx.stop_propagation();
        }
    }

    fn tick(self: &Rc<Self>, cx: &mut Cx<'_>) {
        for control in self.mpris.drain_controls() {
            self.handle_mpris_control(cx, control);
        }
        if cx.is_quitting() {
            return;
        }

        self.pump_cover_results();
        self.poll_track_scan();

        let snapshot = self.player.snapshot();
        let events = self.player.drain_events();
        let backend_alive = self.player.is_alive();

        let mut full_dirty = false;
        let mut control_dirty = false;
        let mut progress_dirty = false;
        let mut volume_changed = false;
        {
            let mut model = self.model.borrow_mut();
            if !backend_alive {
                if model.status != Status::Stopped {
                    model.status = Status::Stopped;
                    full_dirty = true;
                }
                if model.error.is_none() {
                    model.error = Some("playback engine is not running (mpv exited)".to_string());
                    full_dirty = true;
                }
            }
            if (model.volume - snapshot.volume).abs() > 0.01 {
                model.volume = snapshot.volume;
                volume_changed = true;
                control_dirty = true;
            }
            if model.muted != snapshot.muted {
                model.muted = snapshot.muted;
                control_dirty = true;
            }
            if model.status != Status::Stopped {
                if snapshot.duration > 0.0 && (model.duration - snapshot.duration).abs() > 0.05 {
                    model.duration = snapshot.duration;
                    control_dirty = true;
                }
                let upper = if model.duration > 0.0 {
                    model.duration
                } else {
                    snapshot.position.max(0.0)
                };
                let position = snapshot.position.clamp(0.0, upper);
                if (model.position - position).abs() > 0.005 {
                    model.position = position;
                    progress_dirty = true;
                }
            }
        }

        if volume_changed {
            let volume = self.model.borrow().volume;
            self.volume_prefs.save(volume);
        }

        let mut ended = Vec::new();
        let mut failed = Vec::new();
        let mut backend_error = None;
        for event in events {
            match event {
                PlayerEvent::TrackEnded { generation } => ended.push(generation),
                PlayerEvent::TrackFailed {
                    generation,
                    message,
                } => failed.push((generation, message)),
                PlayerEvent::BackendError { message } => {
                    if backend_error.is_none() {
                        backend_error = Some(message);
                    }
                }
            }
        }

        for generation in ended {
            let current = {
                let model = self.model.borrow();
                model.generation == generation && model.status == Status::Playing
            };
            if current {
                self.on_track_ended(generation);
            }
        }
        for (generation, message) in failed {
            let mut model = self.model.borrow_mut();
            if model.generation == generation {
                let title = model
                    .current_track()
                    .map(|track| track.title.clone())
                    .unwrap_or_else(|| "Track".to_string());
                model.status = Status::Stopped;
                model.error = Some(format!("couldn't play \"{title}\": {message}"));
                full_dirty = true;
            }
        }
        if let Some(message) = backend_error {
            let mut model = self.model.borrow_mut();
            model.status = Status::Stopped;
            model.error = Some(format!("playback engine error: {message}"));
            full_dirty = true;
        }

        if full_dirty {
            self.last_progress_second
                .set(self.model.borrow().position.max(0.0).floor() as u64);
            self.progress_repaint_ticks.set(0);
            self.refresh();
        } else if control_dirty {
            self.refresh_control();
        } else if progress_dirty {
            // Only repaint for progress when the displayed second or knob cell can change; cap
            // sub-second updates at 10 Hz.
            let second = self.model.borrow().position.max(0.0).floor() as u64;
            let second_changed = second != self.last_progress_second.get();
            let ticks = self.progress_repaint_ticks.get().wrapping_add(1);
            if second_changed || ticks >= 2 {
                self.last_progress_second.set(second);
                self.progress_repaint_ticks.set(0);
                self.control_bar.update(|_| ());
            } else {
                self.progress_repaint_ticks.set(ticks);
            }
        }

        // The list's height and scroll position are only known after it paints; sync thumbnail
        // overlays only when that layout actually changed (or the sidebar was toggled).
        let layout = (
            self.sidebar.is_visible(),
            self.library_list.with(|list| list.layout_version.get()),
        );
        if layout != self.thumb_layout_seen.get() {
            self.sync_list_thumbnails();
        }

        // MPRIS Position is read on demand; refresh it at 5 Hz while playing and only when it moved.
        let (status, position) = {
            let model = self.model.borrow();
            (model.status, model.position)
        };
        if status != Status::Stopped
            && self.last_session_save.get().elapsed() >= Duration::from_secs(5)
        {
            self.last_session_save.set(Instant::now());
            self.save_session();
        }
        if status == Status::Playing {
            let ticks = self.mpris_position_ticks.get().wrapping_add(1);
            if ticks >= MPRIS_POSITION_TICKS {
                self.mpris_position_ticks.set(0);
                let micros = (position.max(0.0) * 1_000_000.0).round() as i64;
                if micros != self.last_mpris_position_us.get() {
                    self.last_mpris_position_us.set(micros);
                    self.mpris.update(MprisUpdate::Position {
                        micros,
                        seeked: false,
                    });
                }
            } else {
                self.mpris_position_ticks.set(ticks);
            }
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        self.save_session();
        self.cover_service.shutdown();
        while let Some(result) = self.cover_service.try_recv() {
            if let CoverResult::Main(main) = result
                && let Some(path) = main.art_path
            {
                let _ = fs::remove_file(path);
            }
        }
        if let Some(path) = self.cover_file.borrow_mut().take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn cover_key(track: &Track) -> Option<PathBuf> {
    match track.cover.as_ref()? {
        CoverSource::File(path) => Some(path.clone()),
        CoverSource::Embedded => Some(track.path.clone()),
    }
}

fn paint_left(
    painter: &mut Painter<'_>,
    x: usize,
    y: i32,
    text: &str,
    column_width: usize,
    style: Style,
) {
    if column_width == 0 {
        return;
    }
    let fitted = fit_text(painter, text, column_width);
    painter.text(x as i32, y, &fitted, style);
}

fn paint_right(
    painter: &mut Painter<'_>,
    x: usize,
    y: i32,
    text: &str,
    column_width: usize,
    style: Style,
) {
    if column_width == 0 {
        return;
    }
    let fitted = fit_text(painter, text, column_width);
    let width = painter.text_width(&fitted) as usize;
    painter.text(
        (x + column_width.saturating_sub(width)) as i32,
        y,
        &fitted,
        style,
    );
}

/// Shorten `text` to fit `max_width` display cells, ending with an ellipsis when cut.
fn fit_text(painter: &Painter<'_>, text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if painter.text_width(text) as usize <= max_width {
        return text.to_string();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let mut fitted = String::new();
    let mut used = 0usize;
    for character in text.chars() {
        let mut buffer = [0u8; 4];
        let piece = character.encode_utf8(&mut buffer);
        let width = painter.text_width(piece) as usize;
        if used + width > max_width - 1 {
            break;
        }
        fitted.push(character);
        used += width;
    }
    fitted.push('…');
    fitted
}

#[cfg(test)]
mod tests;
