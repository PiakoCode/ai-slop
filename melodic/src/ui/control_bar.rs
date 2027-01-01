//! The bottom control bar: painting, track state controls, progress/volume bars, and mouse hits.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlAction {
    TogglePlay,
    ToggleShuffle,
    CycleRepeat,
    ToggleMute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ControlHit {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) action: ControlAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlDrag {
    Progress,
    Volume,
}

pub(super) struct ControlBar {
    pub(super) model: Rc<RefCell<Model>>,
    pub(super) icons: PlaybackIcons,
    /// Title color derived from the current cover's dominant color; falls back to the default
    /// foreground when there is no cover.
    pub(super) title_color: Rc<Cell<Color>>,
    pub(super) ui: RefCell<Option<Weak<Ui>>>,
    /// Local geometry of the progress bar from the last paint: (x, y, width).
    pub(super) progress_bar: Cell<Option<(usize, usize, usize)>>,
    /// Local geometry of the volume bar from the last paint: (x, y, width).
    pub(super) volume_bar: Cell<Option<(usize, usize, usize)>>,
    /// Clickable regions painted in the last frame.
    pub(super) hits: RefCell<Vec<ControlHit>>,
    pub(super) drag: Cell<Option<ControlDrag>>,
}

impl ControlBar {
    pub(super) fn bind(&self, ui: Weak<Ui>) {
        *self.ui.borrow_mut() = Some(ui);
    }

    fn paint_inner(&self, painter: &mut Painter<'_>) {
        self.progress_bar.set(None);
        self.volume_bar.set(None);
        self.hits.borrow_mut().clear();
        let (width, height) = painter.size();
        let w = width as usize;
        let h = height as usize;
        if w == 0 || h == 0 {
            return;
        }
        let model = self.model.borrow();
        let current = model.current_track();
        let title_color = if current.is_some() {
            self.title_color.get()
        } else {
            DIM
        };

        // Row 0: state icon, track title, and shuffle/repeat badges on the right.
        let icon = match model.status {
            Status::Playing => self.icons.play,
            Status::Paused => self.icons.pause,
            Status::Stopped => self.icons.stop,
        };
        painter.text(0, 0, icon, Style::new().fg(title_color).bold());
        self.hits.borrow_mut().push(ControlHit {
            x: 0,
            y: 0,
            width: 2,
            action: ControlAction::TogglePlay,
        });

        let shuffle_value = if model.shuffle { "ON" } else { "OFF" };
        let (shuffle_label, repeat_label) = if w >= 44 {
            ("SHUFFLE", "REPEAT")
        } else {
            ("SHF", "RPT")
        };
        let badges_width = badge_width(painter, shuffle_label, shuffle_value)
            + 3
            + badge_width(painter, repeat_label, model.repeat.label());
        let show_badges = w >= badges_width + 8;
        let title_end = if show_badges {
            w.saturating_sub(badges_width + 2)
        } else {
            w
        };
        if show_badges {
            let x = w - badges_width;
            let shuffle_end =
                paint_badge(painter, x, 0, shuffle_label, shuffle_value, model.shuffle);
            self.hits.borrow_mut().push(ControlHit {
                x,
                y: 0,
                width: shuffle_end.saturating_sub(x),
                action: ControlAction::ToggleShuffle,
            });
            let repeat_x = shuffle_end + 3;
            let repeat_end = paint_badge(
                painter,
                repeat_x,
                0,
                repeat_label,
                model.repeat.label(),
                model.repeat != Repeat::Off,
            );
            self.hits.borrow_mut().push(ControlHit {
                x: repeat_x,
                y: 0,
                width: repeat_end.saturating_sub(repeat_x),
                action: ControlAction::CycleRepeat,
            });
        }
        if title_end > 2 {
            let title = match current {
                Some(track) => format!("{} — {}", track.title, track.artist_or_unknown()),
                None => "Nothing playing".to_string(),
            };
            let title_style = Style::new().fg(title_color).bold();
            paint_left(painter, 2, 0, &title, title_end - 2, title_style);
        }

        // Row 1: elapsed time, progress bar, duration, and volume.
        if h >= 2 {
            let y = 1;
            let (current_text, duration_text) = match current {
                Some(track) => {
                    let duration = if model.duration > 0.0 {
                        format_time(model.duration)
                    } else if track.duration_secs() > 0.0 {
                        format_time(track.duration_secs())
                    } else {
                        "--:--".to_string()
                    };
                    (format_time(model.position), duration)
                }
                None => ("00:00".to_string(), "--:--".to_string()),
            };
            let current_width = current_text.len().max(5);
            let duration_width = duration_text.len().max(5);
            let percent = if model.muted {
                "MUTED".to_string()
            } else {
                format!("{:.0}%", model.volume)
            };
            let percent_width = percent.len().max(4);
            let volume_bar_width = 10usize;
            let volume_width = 3 + 1 + volume_bar_width + 1 + percent_width;
            let min_bar_width = 8usize;
            let show_volume =
                w >= current_width + duration_width + 2 + min_bar_width + 2 + volume_width;

            painter.text(
                0,
                y,
                &current_text,
                Style::new().fg(if current.is_some() { FG } else { DIM }),
            );
            let progress_area = if show_volume { w - volume_width - 2 } else { w };
            let total_x = progress_area.saturating_sub(duration_width);
            let bar_x = current_width + 1;
            let bar_width = total_x.saturating_sub(bar_x + 1);
            if bar_width >= 4 {
                if current.is_some() && model.duration > 0.0 {
                    self.progress_bar.set(Some((bar_x, y as usize, bar_width)));
                }
                painter.text(
                    bar_x as i32,
                    y,
                    &"─".repeat(bar_width),
                    Style::new().fg(DIM),
                );
                if current.is_some() && model.duration > 0.0 {
                    let ratio = (model.position / model.duration).clamp(0.0, 1.0);
                    let knob = ((ratio * bar_width.saturating_sub(1) as f64).round() as usize)
                        .min(bar_width - 1);
                    if knob > 0 {
                        painter.text(
                            bar_x as i32,
                            y,
                            &"━".repeat(knob),
                            Style::new().fg(FG).bold(),
                        );
                    }
                    painter.cell((bar_x + knob) as i32, y, '●', Style::new().fg(FG).bold());
                }
                painter.text(total_x as i32, y, &duration_text, Style::new().fg(DIM));
            }

            if show_volume {
                let volume_x = w - volume_width;
                let bar_x = volume_x + 4;
                let percent_x = bar_x + volume_bar_width + 1;
                self.volume_bar
                    .set(Some((bar_x, y as usize, volume_bar_width)));
                self.hits.borrow_mut().push(ControlHit {
                    x: volume_x,
                    y: y as usize,
                    width: 3,
                    action: ControlAction::ToggleMute,
                });
                painter.text(volume_x as i32, y, "VOL", Style::new().fg(DIM).bold());
                let filled = ((model.volume / 100.0) * volume_bar_width as f64)
                    .round()
                    .clamp(0.0, volume_bar_width as f64) as usize;
                let fill_color = if model.muted { DIM } else { FG };
                if filled > 0 {
                    painter.text(
                        bar_x as i32,
                        y,
                        &"█".repeat(filled),
                        Style::new().fg(fill_color),
                    );
                }
                if filled < volume_bar_width {
                    painter.text(
                        (bar_x + filled) as i32,
                        y,
                        &"░".repeat(volume_bar_width - filled),
                        Style::new().fg(DIM),
                    );
                }
                let pad = percent_width.saturating_sub(percent.len());
                let percent_style = if model.muted {
                    Style::new().fg(FG).bold()
                } else {
                    Style::new().fg(FG)
                };
                painter.text((percent_x + pad) as i32, y, &percent, percent_style);
            }
        }

        // Row 2: errors take priority; otherwise a compact key hint line.
        if h >= 3 {
            if let Some(error) = &model.error {
                let text = format!(" ✗ {error}");
                let fitted = fit_text(painter, &text, w);
                painter.text(0, 2, &fitted, Style::new().fg(FG).bold());
            } else {
                let hints: &[(&str, &str)] = if w >= 122 {
                    FULL_HINTS
                } else if w >= 82 {
                    WIDE_HINTS
                } else if w >= 60 {
                    MEDIUM_HINTS
                } else if w >= 48 {
                    SMALL_HINTS
                } else {
                    COMPACT_HINTS
                };
                paint_hints(painter, 0, 2, w, hints);
            }
        }
    }
}
impl Component for ControlBar {
    fn paint(&self, painter: &mut Painter<'_>) {
        self.paint_inner(painter);
    }

    fn mouse(&mut self, cx: &mut Cx<'_>, event: &MouseEvent, local: (i32, i32)) -> bool {
        let on_bar = |geometry: Option<(usize, usize, usize)>| -> bool {
            let Some((bar_x, bar_y, bar_width)) = geometry else {
                return false;
            };
            bar_width > 0
                && local.1 == bar_y as i32
                && local.0 >= bar_x as i32
                && local.0 < (bar_x + bar_width) as i32
        };
        let dispatch = |cx: &mut Cx<'_>, drag: ControlDrag| -> bool {
            let geometry = match drag {
                ControlDrag::Progress => self.progress_bar.get(),
                ControlDrag::Volume => self.volume_bar.get(),
            };
            let Some((bar_x, _, bar_width)) = geometry else {
                return false;
            };
            if bar_width == 0 {
                return false;
            }
            let offset = (local.0 - bar_x as i32).clamp(0, (bar_width - 1) as i32) as f64;
            let fraction = offset / bar_width.saturating_sub(1).max(1) as f64;
            if let Some(ui) = self.ui.borrow().as_ref().and_then(Weak::upgrade) {
                cx.defer(move |_cx| match drag {
                    ControlDrag::Progress => ui.seek_fraction(fraction),
                    ControlDrag::Volume => ui.set_volume_fraction(fraction),
                });
            }
            true
        };
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let hit_action = self.hits.borrow().iter().find_map(|hit| {
                    (local.1 == hit.y as i32
                        && local.0 >= hit.x as i32
                        && local.0 < (hit.x + hit.width) as i32)
                        .then_some(hit.action)
                });
                if let Some(action) = hit_action {
                    if let Some(ui) = self.ui.borrow().as_ref().and_then(Weak::upgrade) {
                        cx.defer(move |_cx| ui.perform_control_action(action));
                    }
                    return true;
                }
                if on_bar(self.progress_bar.get()) {
                    self.drag.set(Some(ControlDrag::Progress));
                    return dispatch(cx, ControlDrag::Progress);
                }
                if on_bar(self.volume_bar.get()) {
                    self.drag.set(Some(ControlDrag::Volume));
                    return dispatch(cx, ControlDrag::Volume);
                }
                false
            }
            MouseEventKind::Drag(MouseButton::Left) => match self.drag.get() {
                Some(drag) => dispatch(cx, drag),
                None => false,
            },
            MouseEventKind::Up(MouseButton::Left) => self.drag.take().is_some(),
            _ => false,
        }
    }
}

fn badge_width(painter: &Painter<'_>, label: &str, value: &str) -> usize {
    painter.text_width(label) as usize + 1 + value.len() + 2
}

fn paint_badge(
    painter: &mut Painter<'_>,
    x: usize,
    y: i32,
    label: &str,
    value: &str,
    active: bool,
) -> usize {
    painter.text(
        x as i32,
        y,
        label,
        Style::new().fg(if active { FG } else { DIM }).bold(),
    );
    let value_x = x + painter.text_width(label) as usize + 1;
    let text = format!(" {value} ");
    let text_width = painter.text_width(&text) as usize;
    if active {
        let inverse_spaces: Vec<PaintCell> = (0..text_width)
            .map(|_| PaintCell::new(' ', Style::new().inverse()))
            .collect();
        painter.cells(value_x as i32, y, text_width as u32, &inverse_spaces);
        painter.text(value_x as i32, y, &text, Style::new().inverse().bold());
    } else {
        painter.text(value_x as i32, y, &text, Style::new().fg(DIM));
    }
    value_x + text_width
}

const FULL_HINTS: &[(&str, &str)] = &[
    ("tab", "list"),
    ("enter", "play"),
    ("space", "pause"),
    ("n/p", "next"),
    ("←/→", "seek"),
    ("+/-", "volume"),
    ("s", "shuffle"),
    ("r", "repeat"),
    ("m", "mute"),
    ("/", "search"),
    ("?", "help"),
    ("q", "quit"),
];
const WIDE_HINTS: &[(&str, &str)] = &[
    ("tab", "list"),
    ("enter", "play"),
    ("space", "pause"),
    ("n/p", "next"),
    ("s", "shuffle"),
    ("r", "repeat"),
    ("?", "help"),
    ("q", "quit"),
];
const MEDIUM_HINTS: &[(&str, &str)] = &[
    ("tab", "list"),
    ("enter", "play"),
    ("space", "pause"),
    ("n/p", "next"),
    ("?", "help"),
    ("q", "quit"),
];
const SMALL_HINTS: &[(&str, &str)] = &[
    ("tab", "list"),
    ("space", "pause"),
    ("n/p", "next"),
    ("?", "help"),
    ("q", "quit"),
];
const COMPACT_HINTS: &[(&str, &str)] = &[
    ("tab", "list"),
    ("space", "pause"),
    ("?", "help"),
    ("q", "quit"),
];
