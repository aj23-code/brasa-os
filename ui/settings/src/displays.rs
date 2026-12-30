//! Displays: a picture of how the screens are arranged, and for the chosen
//! screen whether it is used, its resolution, refresh rate and scale.
//!
//! Changes are made through the compositor (wlr-output-management) when you
//! press Apply. Then the page asks whether to keep them and goes back on its
//! own after [`COUNTDOWN`] seconds, in case the new setup leaves a screen
//! black. Kept settings are written to the settings file under each screen's
//! make, model and serial, so they come back after a restart or a re-plug.
//!
//! Screens are dragged into place in the picture: dropped, a screen snaps
//! against the nearest edge of another (beside, above or below), lined up
//! with it when close. Screens in a row stay side by side when one changes
//! size or is turned on; Move left and Move right change a row's order.

use iced::widget::{column, container, row, stack, Space};
use iced::{Alignment, Background, Element, Length, Padding, Shadow, Vector};
use kindling::components::{self as k};
use kindling::metrics::text as type_scale;
use kindling::{radius, space, styled, ButtonKind, Look};

use crate::outputs::{self, Head, Screens, Setup};
use crate::ui;

/// Seconds before changed settings go back unless kept.
pub const COUNTDOWN: u32 = 15;

/// The scales offered.
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];
const SCALE_LABELS: [&str; 5] = ["100%", "125%", "150%", "175%", "200%"];

/// A resolution in the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolution {
    pub width: i32,
    pub height: i32,
    pub recommended: bool,
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} × {}", self.width, self.height)?;
        if self.recommended {
            f.write_str(" (recommended)")?;
        }
        Ok(())
    }
}

/// A refresh rate in the list, in mHz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate(pub i32);

impl std::fmt::Display for Rate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 <= 0 {
            f.write_str("Automatic")
        } else if self.0 % 1000 == 0 {
            write!(f, "{} Hz", self.0 / 1000)
        } else {
            let hz = format!("{:.2}", self.0 as f64 / 1000.0);
            write!(f, "{} Hz", hz.trim_end_matches('0').trim_end_matches('.'))
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Screens(outputs::Event),
    Select(String),
    Enable(bool),
    Resolution(Resolution),
    Refresh(Rate),
    Scale(usize),
    /// Move the chosen screen one place left (-1) or right (+1).
    Move(i32),
    /// Make the chosen screen the main display (saved straight away).
    MakeMain,
    /// Dragging in the picture: the pointer moved, a screen was pressed,
    /// let go.
    Pointer(iced::Point),
    Grab(usize),
    Drop,
    Apply,
    Undo,
    Keep,
    GoBack,
    Tick,
}

/// Applied, waiting to be kept.
struct Waiting {
    previous: Vec<Setup>,
    left: u32,
}

enum Applying {
    Change(Vec<Setup>),
    GoBack,
}

#[derive(Default)]
pub struct Page {
    screens: Option<Screens>,
    unavailable: Option<String>,
    heads: Vec<Head>,
    /// What the controls show; Apply sends it.
    draft: Vec<Setup>,
    selected: String,
    applying: Option<Applying>,
    waiting: Option<Waiting>,
    /// Shown above the screens until the next change.
    problem: Option<String>,
    note: Option<&'static str>,
    /// The pointer over the picture, and the screen being dragged.
    pointer: (f32, f32),
    dragging: Option<Dragging>,
    /// The main display's connector (the menu bar and dock are on it).
    main: Option<String>,
}

/// How the picture maps the screens' space: scale, offset in the picture,
/// and the space's top left corner.
#[derive(Clone, Copy, Debug)]
struct Frame {
    f: f32,
    ox: f32,
    oy: f32,
    min_x: i32,
    min_y: i32,
}

/// A screen being dragged: which, where it was taken hold of (from its top
/// left, picture px), where the pointer is, whether it has moved, and the
/// picture's frame when it started (kept, so the others don't shift).
#[derive(Clone, Copy, Debug)]
struct Dragging {
    index: usize,
    grab: (f32, f32),
    start: (f32, f32),
    at: (f32, f32),
    moved: bool,
    frame: Frame,
}

/// The picture's size.
const PICTURE_W: f32 = 520.0;
const PICTURE_H: f32 = 170.0;

impl Page {
    /// Counting down to going back.
    pub fn counting(&self) -> bool {
        self.waiting.is_some()
    }

    fn current(&self) -> Vec<Setup> {
        self.heads.iter().map(Setup::of).collect()
    }

    fn dirty(&self) -> bool {
        self.draft != self.current()
    }

    /// Whether a screen is being dragged in the picture.
    pub fn dragging(&self) -> bool {
        self.dragging.is_some()
    }

    fn busy(&self) -> bool {
        self.applying.is_some() || self.waiting.is_some()
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Screens(event) => self.screens_event(event),
            Message::Select(name) => self.selected = name,
            Message::Enable(on) if !self.busy() => {
                let others_on = self.draft.iter().filter(|s| s.enabled && s.name != self.selected).count();
                if !on && others_on == 0 {
                    self.problem = Some("At least one screen has to stay on.".into());
                    return;
                }
                if let Some(s) = self.draft.iter_mut().find(|s| s.name == self.selected) {
                    s.enabled = on;
                    if on {
                        // Turned on: it goes to the right of the others.
                        s.position = (i32::MAX / 2, 0);
                    }
                }
                let i = self.draft.iter().position(|s| s.name == self.selected).unwrap_or(0);
                settle(&mut self.draft, i);
            }
            Message::Resolution(r) if !self.busy() => {
                let Some(head) = self.heads.iter().find(|h| h.name == self.selected) else { return };
                let Some(s) = self.draft.iter_mut().find(|s| s.name == self.selected) else { return };
                let keep = s.mode.map(|m| m.2).unwrap_or(0);
                let rates = rates(head, r.width, r.height);
                let refresh = rates.iter().find(|x| x.0 == keep).or(rates.first()).map(|x| x.0).unwrap_or(0);
                s.mode = Some((r.width, r.height, refresh));
                let i = self.draft.iter().position(|s| s.name == self.selected).unwrap_or(0);
                settle(&mut self.draft, i);
            }
            Message::Refresh(rate) if !self.busy() => {
                if let Some(s) = self.draft.iter_mut().find(|s| s.name == self.selected) {
                    if let Some(m) = &mut s.mode {
                        m.2 = rate.0;
                    }
                }
            }
            Message::Scale(i) if !self.busy() => {
                if let Some(s) = self.draft.iter_mut().find(|s| s.name == self.selected) {
                    s.scale = SCALES[i.min(SCALES.len() - 1)];
                }
                let i = self.draft.iter().position(|s| s.name == self.selected).unwrap_or(0);
                settle(&mut self.draft, i);
            }
            Message::Move(step) if !self.busy() => move_screen(&mut self.draft, &self.selected, step),
            Message::MakeMain => {
                let Some(head) = self.heads.iter().find(|h| h.name == self.selected) else { return };
                let id = saved_id(&self.heads, head);
                let path = config::path();
                let (mut settings, problem) = config::load_from(&path);
                if let Some(problem) = problem {
                    // Don't overwrite a file we couldn't read.
                    self.problem = Some(format!("Couldn't save the main display: {problem}"));
                    return;
                }
                settings.set_main_display(&id);
                match config::save_to(&path, &settings) {
                    Ok(()) => self.main = main_display(&settings, &self.heads),
                    Err(e) => self.problem = Some(format!("Couldn't save the main display: {e}")),
                }
            }
            Message::Pointer(p) => {
                self.pointer = (p.x, p.y);
                if let Some(d) = &mut self.dragging {
                    d.at = self.pointer;
                    d.moved |= (d.at.0 - d.start.0).abs() + (d.at.1 - d.start.1).abs() > 3.0;
                }
            }
            Message::Grab(i) => {
                let Some(s) = self.draft.get(i) else { return };
                self.selected = s.name.clone();
                if self.busy() || self.draft.iter().filter(|s| s.enabled).count() < 2 {
                    return;
                }
                let frame = self.frame();
                let left = frame.ox + (s.position.0 - frame.min_x) as f32 * frame.f;
                let top = frame.oy + (s.position.1 - frame.min_y) as f32 * frame.f;
                let grab = (self.pointer.0 - left, self.pointer.1 - top);
                self.dragging = Some(Dragging { index: i, grab, start: self.pointer, at: self.pointer, moved: false, frame });
            }
            Message::Drop => {
                let Some(d) = self.dragging.take() else { return };
                if !d.moved {
                    return;
                }
                let fr = d.frame;
                let x = fr.min_x + ((d.at.0 - d.grab.0 - fr.ox) / fr.f).round() as i32;
                let y = fr.min_y + ((d.at.1 - d.grab.1 - fr.oy) / fr.f).round() as i32;
                self.draft[d.index].position = snap(&self.draft, d.index, (x, y));
                to_origin(&mut self.draft);
            }
            Message::Apply if !self.busy() => {
                let Some(screens) = &self.screens else { return };
                self.problem = None;
                self.note = None;
                match screens.apply(&self.draft) {
                    Ok(()) => self.applying = Some(Applying::Change(self.current())),
                    Err(e) => self.problem = Some(e),
                }
            }
            Message::Undo if !self.busy() => {
                self.draft = self.current();
                self.problem = None;
            }
            Message::Keep => {
                if self.waiting.take().is_some() {
                    self.note = match remember_in_file(&self.heads) {
                        Ok(()) => Some("Brasa will use these settings whenever these screens are connected."),
                        Err(e) => {
                            self.problem = Some(format!("The settings are in use but couldn't be saved: {e}"));
                            None
                        }
                    };
                }
            }
            Message::GoBack => self.go_back(),
            Message::Tick => {
                if let Some(w) = &mut self.waiting {
                    w.left = w.left.saturating_sub(1);
                    if w.left == 0 {
                        self.go_back();
                    }
                }
            }
            _ => {}
        }
    }

    fn go_back(&mut self) {
        let Some(waiting) = self.waiting.take() else { return };
        let Some(screens) = &self.screens else { return };
        // Only screens still connected.
        let previous: Vec<Setup> = waiting.previous.into_iter().filter(|s| self.heads.iter().any(|h| h.name == s.name)).collect();
        match screens.apply(&previous) {
            Ok(()) => self.applying = Some(Applying::GoBack),
            Err(e) => self.problem = Some(format!("Couldn't go back to the previous settings: {e}")),
        }
    }

    fn screens_event(&mut self, event: outputs::Event) {
        match event {
            outputs::Event::Ready(screens) => {
                self.screens = Some(screens);
                self.unavailable = None;
            }
            outputs::Event::Heads(heads) => {
                let had_edits = self.dirty() && !self.busy();
                let same_screens = heads.len() == self.heads.len() && heads.iter().zip(&self.heads).all(|(a, b)| a.name == b.name);
                self.heads = heads;
                self.main = main_display(&config::load_from(&config::path()).0, &self.heads);
                if !(had_edits && same_screens) {
                    self.draft = self.current();
                }
                if !self.heads.iter().any(|h| h.name == self.selected) {
                    // The first screen in use, else the first.
                    self.selected = self.heads.iter().find(|h| h.enabled).or(self.heads.first()).map(|h| h.name.clone()).unwrap_or_default();
                }
            }
            outputs::Event::Applied(result) => match (self.applying.take(), result) {
                (Some(Applying::Change(previous)), Ok(())) => self.waiting = Some(Waiting { previous, left: COUNTDOWN }),
                (Some(Applying::Change(_)), Err(e)) => {
                    self.problem = Some(format!("Those settings didn't work: {e}."));
                    self.draft = self.current();
                }
                (Some(Applying::GoBack), Err(e)) => self.problem = Some(format!("Couldn't go back to the previous settings: {e}.")),
                _ => {}
            },
            outputs::Event::Unavailable(reason) => {
                self.screens = None;
                self.unavailable = Some(reason);
            }
        }
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let p = look.theme.palette();
        let mut page = column![ui::title("Displays")].spacing(space::LG);

        if let Some(reason) = &self.unavailable {
            return page.push(ui::card(look, styled(format!("Display settings aren't available here: {reason}."), type_scale::BODY).color(p.text.secondary))).into();
        }
        if self.heads.is_empty() {
            return page.push(styled("Looking for screens…", type_scale::BODY).color(p.text.secondary)).into();
        }

        if let Some(w) = &self.waiting {
            let ask = column![
                styled("Keep these display settings?", type_scale::HEADLINE),
                styled(format!("Going back to the previous settings in {} s.", w.left), type_scale::BODY).color(p.text.secondary),
            ]
            .spacing(space::XS);
            let buttons = row![k::button(look, ButtonKind::Secondary, "Go back", Message::GoBack), k::button(look, ButtonKind::Primary, "Keep", Message::Keep)].spacing(space::SM);
            page = page.push(ui::card(look, row![ask, Space::new().width(Length::Fill), buttons].align_y(Alignment::Center)));
        }
        if let Some(problem) = &self.problem {
            page = page.push(styled(problem.as_str(), type_scale::BODY).color(p.status.danger));
        }

        page = page.push(ui::card(look, self.arrangement(look)));

        if let (Some(head), Some(setup)) = (self.heads.iter().find(|h| h.name == self.selected), self.draft.iter().find(|s| s.name == self.selected)) {
            page = page.push(ui::card(look, self.screen_settings(look, head, setup)));
        }

        if self.dirty() && !self.busy() {
            page = page.push(
                row![
                    Space::new().width(Length::Fill),
                    k::button(look, ButtonKind::Secondary, "Undo changes", Message::Undo),
                    k::button(look, ButtonKind::Primary, "Apply", Message::Apply),
                ]
                .spacing(space::SM),
            );
        } else if let Some(note) = self.note {
            page = page.push(styled(note, type_scale::FOOTNOTE).color(p.text.secondary));
        }
        page.into()
    }

    /// The screens as boxes, to scale, in their places. Screens that are off
    /// are listed under them.
    /// How the picture fits the screens in use.
    fn frame(&self) -> Frame {
        let rects: Vec<(i32, i32, i32, i32)> = self
            .draft
            .iter()
            .filter(|s| s.enabled)
            .map(|s| {
                let (w, h) = s.logical_size();
                (s.position.0, s.position.1, w, h)
            })
            .collect();
        let min_x = rects.iter().map(|r| r.0).min().unwrap_or(0);
        let min_y = rects.iter().map(|r| r.1).min().unwrap_or(0);
        let max_x = rects.iter().map(|r| r.0 + r.2).max().unwrap_or(1);
        let max_y = rects.iter().map(|r| r.1 + r.3).max().unwrap_or(1);
        let (bw, bh) = ((max_x - min_x).max(1) as f32, (max_y - min_y).max(1) as f32);
        // Room around them, so a screen can be dragged past the others.
        let f = (PICTURE_W / bw).min(PICTURE_H / bh) * 0.6;
        Frame { f, ox: (PICTURE_W - bw * f) / 2.0, oy: (PICTURE_H - bh * f) / 2.0, min_x, min_y }
    }

    fn arrangement(&self, look: Look) -> Element<'_, Message> {
        const W: f32 = PICTURE_W;
        const H: f32 = PICTURE_H;
        let p = look.theme.palette();
        let on: Vec<(usize, &Setup)> = self.draft.iter().enumerate().filter(|(_, s)| s.enabled).collect();
        let rects: Vec<(usize, &Setup, (i32, i32, i32, i32))> = on
            .iter()
            .map(|&(i, s)| {
                let (w, h) = s.logical_size();
                (i, s, (s.position.0, s.position.1, w, h))
            })
            .collect();
        let Frame { f, ox, oy, min_x, min_y } = self.dragging.map_or_else(|| self.frame(), |d| d.frame);

        let mut picture = stack![Space::new().width(W).height(H)];
        // The dragged screen last, over the others.
        let mut order: Vec<_> = rects.into_iter().collect();
        order.sort_by_key(|(i, _, _)| self.dragging.is_some_and(|d| d.index == *i));
        for (i, s, (x, y, w, h)) in order {
            let (mut left, mut top) = (ox + (x - min_x) as f32 * f, oy + (y - min_y) as f32 * f);
            if let Some(d) = self.dragging.filter(|d| d.index == i && d.moved) {
                left = (d.at.0 - d.grab.0).clamp(0.0, W - 24.0);
                top = (d.at.1 - d.grab.1).clamp(0.0, H - 16.0);
            }
            let tile = screen_tile(look, i + 1, &self.heads[i], s.name == self.selected, (w as f32 * f - 4.0).max(24.0), (h as f32 * f - 4.0).max(16.0));
            let tile = iced::widget::mouse_area(tile).on_press(Message::Grab(i)).interaction(iced::mouse::Interaction::Grab);
            picture = picture.push(container(tile).padding(Padding { top, left, right: 0.0, bottom: 0.0 }));
        }
        let picture = iced::widget::mouse_area(picture).on_move(Message::Pointer);
        let mut body = column![container(picture).center_x(Length::Fill)].spacing(space::MD);

        let off: Vec<Element<'_, Message>> = self
            .draft
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.enabled)
            .map(|(i, s)| k::list_row(look, None, format!("{} · {} (off)", i + 1, self.heads[i].label()), s.name == self.selected, Message::Select(s.name.clone())).width(Length::Shrink).into())
            .collect();
        if !off.is_empty() {
            body = body.push(row(off).spacing(space::SM));
        }
        if self.draft.len() > 1 {
            body = body.push(styled("Drag screens to arrange them: beside, above or below each other. Choose one to change it.", type_scale::FOOTNOTE).color(p.text.secondary));
        }
        body.into()
    }

    fn screen_settings<'a>(&'a self, look: Look, head: &'a Head, setup: &'a Setup) -> Element<'a, Message> {
        let p = look.theme.palette();
        let number = self.heads.iter().position(|h| h.name == head.name).map(|i| i + 1).unwrap_or(1);
        let heading = column![
            styled(format!("{number} · {}", head.label()), type_scale::HEADLINE),
            styled(head.name.as_str(), type_scale::FOOTNOTE).color(p.text.secondary),
        ]
        .spacing(2);
        let mut rows = column![row![heading, Space::new().width(Length::Fill), k::toggle(look, setup.enabled, Message::Enable)].align_y(Alignment::Center)].spacing(space::MD);
        if setup.enabled {
            let (w, h, refresh) = setup.mode.unwrap_or((0, 0, 0));
            let sizes = resolutions(head);
            let chosen = sizes.iter().find(|r| r.width == w && r.height == h).copied();
            rows = rows.push(ui::setting(look, "Resolution", k::dropdown(look, sizes, chosen, Message::Resolution).width(240)));
            let rates = rates(head, w, h);
            let chosen = rates.iter().find(|r| r.0 == refresh).copied();
            rows = rows.push(ui::setting(look, "Refresh rate", k::dropdown(look, rates, chosen, Message::Refresh).width(240)));
            let scale = SCALES.iter().enumerate().min_by(|a, b| (a.1 - setup.scale).abs().total_cmp(&(b.1 - setup.scale).abs())).map(|(i, _)| i).unwrap_or(0);
            rows = rows.push(ui::setting(look, "Scale", k::segmented(look, &SCALE_LABELS, scale, Message::Scale)));
            // Its place in the row of screens in use.
            let order = order(&self.draft);
            if order.len() > 1 {
                let at = order.iter().position(|&i| self.draft[i].name == setup.name).unwrap_or(0);
                let mut moves = row![].spacing(space::SM);
                if at > 0 {
                    moves = moves.push(k::button(look, ButtonKind::Secondary, "Move left", Message::Move(-1)));
                }
                if at + 1 < order.len() {
                    moves = moves.push(k::button(look, ButtonKind::Secondary, "Move right", Message::Move(1)));
                }
                rows = rows.push(ui::setting(look, "Position", moves));
                // The menu bar and dock are on the main display.
                let main: Element<'a, Message> = if self.main.as_deref() == Some(head.name.as_str()) {
                    styled("Menu bar and dock are here", type_scale::BODY).color(p.text.secondary).into()
                } else {
                    k::button(look, ButtonKind::Secondary, "Use as main display", Message::MakeMain).into()
                };
                rows = rows.push(ui::setting(look, "Main display", main));
            }
        }
        rows.into()
    }
}

/// One screen in the arrangement picture: its number and name; ember when chosen.
fn screen_tile<'a>(look: Look, number: usize, head: &Head, chosen: bool, w: f32, h: f32) -> Element<'a, Message> {
    let mode = look.theme;
    let p = mode.palette();
    let fg = if chosen { p.accent.on_fill } else { p.text.primary };
    let mut label = column![styled(number.to_string(), type_scale::HEADLINE).color(fg)].align_x(Alignment::Center);
    if h >= 48.0 && w >= 90.0 {
        label = label.push(styled(head.label(), type_scale::CAPTION).color(fg));
    }
    // Pressed through a mouse area around it (choose, or drag).
    container(label)
        .center_x(w)
        .center_y(h)
        .padding(space::XS)
        .style(move |_theme| {
            let p = mode.palette();
            container::Style {
                background: Some(Background::Color(if chosen { p.accent.fill } else { p.surface[3] })),
                text_color: Some(fg),
                border: iced::border::rounded(radius::SM),
                shadow: Shadow { color: p.shadow, offset: Vector::new(0.0, 1.0), blur_radius: 4.0 },
                ..container::Style::default()
            }
        })
        .into()
}

/// The resolutions a screen offers, largest first; its preferred one is
/// recommended.
pub fn resolutions(head: &Head) -> Vec<Resolution> {
    let best = head.preferred();
    let mut sizes: Vec<Resolution> = Vec::new();
    for m in &head.modes {
        if !sizes.iter().any(|r| r.width == m.width && r.height == m.height) {
            let recommended = best.is_some_and(|b| b.width == m.width && b.height == m.height);
            sizes.push(Resolution { width: m.width, height: m.height, recommended });
        }
    }
    sizes.sort_by_key(|r| std::cmp::Reverse((r.width, r.height)));
    sizes
}

/// The refresh rates a screen offers at a resolution, fastest first.
pub fn rates(head: &Head, width: i32, height: i32) -> Vec<Rate> {
    let mut rates: Vec<Rate> = head.modes.iter().filter(|m| m.width == width && m.height == height).map(|m| Rate(m.refresh)).collect();
    rates.sort_by_key(|r| std::cmp::Reverse(r.0));
    rates.dedup();
    rates
}

/// The screens in use, left to right (indices).
fn order(setups: &[Setup]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..setups.len()).filter(|&i| setups[i].enabled).collect();
    order.sort_by_key(|&i| (setups[i].position.0, setups[i].position.1));
    order
}

/// Where a dropped screen goes: against the nearest edge of another screen
/// in use (right, left, below or above it), sharing at least part of that
/// edge, lined up with it when within an eighth of its size, and never
/// overlapping a third. Its old place if nothing fits.
pub fn snap(setups: &[Setup], i: usize, (x, y): (i32, i32)) -> (i32, i32) {
    let (w, h) = setups[i].logical_size();
    let rect = |s: &Setup| {
        let (w, h) = s.logical_size();
        (s.position.0, s.position.1, w, h)
    };
    let others: Vec<(i32, i32, i32, i32)> = setups.iter().enumerate().filter(|(j, s)| *j != i && s.enabled).map(|(_, s)| rect(s)).collect();
    if others.is_empty() {
        return (0, 0);
    }
    let near = |v: i32, targets: [i32; 2], reach: i32| targets.into_iter().filter(|t| (t - v).abs() <= reach).min_by_key(|t| (t - v).abs()).unwrap_or(v);
    let overlaps = |(cx, cy): (i32, i32)| others.iter().any(|&(ox, oy, ow, oh)| cx < ox + ow && ox < cx + w && cy < oy + oh && oy < cy + h);
    let mut best: Option<((i32, i32), i64)> = None;
    for &(ox, oy, ow, oh) in &others {
        let side_y = near(y.clamp(oy - h + 1, oy + oh - 1), [oy, oy + oh - h], h / 8);
        let side_x = near(x.clamp(ox - w + 1, ox + ow - 1), [ox, ox + ow - w], w / 8);
        for c in [(ox + ow, side_y), (ox - w, side_y), (side_x, oy + oh), (side_x, oy - h)] {
            if overlaps(c) {
                continue;
            }
            let d = ((c.0 - x) as i64).pow(2) + ((c.1 - y) as i64).pow(2);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((c, d));
            }
        }
    }
    best.map_or(setups[i].position, |(c, _)| c)
}

/// Move the arrangement so its top left corner is at 0, 0.
fn to_origin(setups: &mut [Setup]) {
    let on = || setups.iter().filter(|s| s.enabled);
    let (Some(x), Some(y)) = (on().map(|s| s.position.0).min(), on().map(|s| s.position.1).min()) else { return };
    for s in setups.iter_mut().filter(|s| s.enabled) {
        s.position.0 -= x;
        s.position.1 -= y;
    }
}

/// After screen `i` changed size or was turned on: a row stays a row (side
/// by side, in order); otherwise it snaps against the others again.
fn settle(setups: &mut [Setup], i: usize) {
    let on: Vec<&Setup> = setups.iter().enumerate().filter(|(j, s)| s.enabled && *j != i).map(|(_, s)| s).collect();
    let in_a_row = on.windows(2).all(|p| p[0].position.1 == p[1].position.1) && on.first().is_none_or(|s| setups[i].position.1 == s.position.1 || setups[i].position.0 == i32::MAX / 2);
    if in_a_row || !setups[i].enabled {
        side_by_side(setups);
        return;
    }
    setups[i].position = snap(setups, i, setups[i].position);
    to_origin(setups);
}

/// Swap a screen with its neighbour on the left (-1) or right (+1).
pub fn move_screen(setups: &mut [Setup], name: &str, step: i32) {
    let mut order = order(setups);
    let Some(at) = order.iter().position(|&i| setups[i].name == name) else { return };
    let to = at as i32 + step;
    if to < 0 || to as usize >= order.len() {
        return;
    }
    order.swap(at, to as usize);
    place(setups, &order);
}

/// Lay the screens in use side by side, top-aligned, keeping their
/// left-to-right order.
pub fn side_by_side(setups: &mut [Setup]) {
    let order = order(setups);
    place(setups, &order);
}

fn place(setups: &mut [Setup], order: &[usize]) {
    let mut x = 0;
    for &i in order {
        setups[i].position = (x, 0);
        x += setups[i].logical_size().0;
    }
}

/// What a screen is saved as: make, model and serial, or its connector when
/// another screen looks the same (as `remember` does).
fn saved_id(heads: &[Head], head: &Head) -> String {
    if heads.iter().filter(|h| h.id() == head.id()).count() > 1 { head.name.clone() } else { head.id() }
}

/// The main display among the screens in use (its connector): the one saved
/// as main, else the leftmost.
fn main_display(settings: &config::Settings, heads: &[Head]) -> Option<String> {
    let on: Vec<&Head> = heads.iter().filter(|h| h.enabled).collect();
    let ids: Vec<String> = on.iter().map(|h| saved_id(heads, h)).collect();
    let screens: Vec<config::Screen> =
        on.iter().zip(&ids).map(|(h, id)| config::Screen { id, connector: &h.name, x: h.position.0, y: h.position.1 }).collect();
    settings.main_display(&screens).map(str::to_owned)
}

/// Write the screens as they are now into the settings, by screen. Screens
/// that look alike (same make and model, no serial numbers) can't be told
/// apart, so those are saved by connector instead, and any entry they would
/// share is dropped (the compositor would give it to both).
pub fn remember(settings: &mut config::Settings, heads: &[Head]) {
    let shared = |id: &str| heads.iter().filter(|h| h.id() == id).count() > 1;
    settings.displays.retain(|d| !shared(&d.id));
    for h in heads {
        let id = if shared(&h.id()) { h.name.clone() } else { h.id() };
        let i = match settings.displays.iter().position(|d| d.id == id).or_else(|| settings.displays.iter().position(|d| d.id == h.name)) {
            Some(i) => i,
            None => {
                settings.displays.push(config::Display { id: id.clone(), enabled: true, width: None, height: None, refresh: None, x: None, y: None, scale: None, main: false });
                settings.displays.len() - 1
            }
        };
        let d = &mut settings.displays[i];
        d.id = id;
        d.enabled = h.enabled;
        if h.enabled {
            if let Some(m) = h.mode() {
                d.width = Some(m.width as u32);
                d.height = Some(m.height as u32);
                d.refresh = (m.refresh > 0).then(|| m.refresh as f64 / 1000.0);
            }
            d.x = Some(h.position.0);
            d.y = Some(h.position.1);
            d.scale = Some(h.scale);
        }
    }
}

fn remember_in_file(heads: &[Head]) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        // Don't overwrite a file we couldn't read.
        return Err(problem);
    }
    remember(&mut settings, heads);
    config::save_to(&path, &settings).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::Mode;

    fn head(name: &str) -> Head {
        Head {
            name: name.into(),
            make: "QEMU".into(),
            model: "QEMU Monitor".into(),
            modes: vec![
                Mode { width: 1280, height: 800, refresh: 60_000, preferred: true },
                Mode { width: 1920, height: 1080, refresh: 60_000, preferred: false },
                Mode { width: 1920, height: 1080, refresh: 59_940, preferred: false },
                Mode { width: 1920, height: 1080, refresh: 144_001, preferred: false },
                Mode { width: 800, height: 600, refresh: 75_000, preferred: false },
            ],
            enabled: true,
            current: Some(0),
            position: (0, 0),
            scale: 1.0,
            ..Head::default()
        }
    }

    #[test]
    fn lists_resolutions_and_rates() {
        let h = head("A");
        let sizes = resolutions(&h);
        assert_eq!(sizes.iter().map(|r| (r.width, r.height)).collect::<Vec<_>>(), vec![(1920, 1080), (1280, 800), (800, 600)]);
        // Widest first, then tallest.
        let mut wide = h.clone();
        wide.modes = vec![Mode { width: 1920, height: 1080, refresh: 0, preferred: false }, Mode { width: 1920, height: 1200, refresh: 0, preferred: false }, Mode { width: 2048, height: 1152, refresh: 0, preferred: false }];
        assert_eq!(resolutions(&wide).iter().map(|r| (r.width, r.height)).collect::<Vec<_>>(), vec![(2048, 1152), (1920, 1200), (1920, 1080)]);
        assert!(sizes[1].recommended && !sizes[0].recommended);
        assert_eq!(sizes[1].to_string(), "1280 × 800 (recommended)");
        let r = rates(&h, 1920, 1080);
        assert_eq!(r, vec![Rate(144_001), Rate(60_000), Rate(59_940)]);
        assert_eq!(r[0].to_string(), "144 Hz");
        assert_eq!(r[1].to_string(), "60 Hz");
        assert_eq!(r[2].to_string(), "59.94 Hz");
    }

    #[test]
    fn screens_sit_side_by_side_in_order() {
        let mut s = vec![
            Setup { name: "B".into(), enabled: true, mode: Some((1920, 1080, 60_000)), position: (1280, 0), scale: 1.0 },
            Setup { name: "A".into(), enabled: true, mode: Some((2560, 1440, 60_000)), position: (0, 0), scale: 2.0 },
            Setup { name: "C".into(), enabled: false, mode: None, position: (0, 0), scale: 1.0 },
        ];
        side_by_side(&mut s);
        assert_eq!(s[1].position, (0, 0));
        assert_eq!(s[0].position, (1280, 0));
        // A at 100% pushes B along.
        s[1].scale = 1.0;
        side_by_side(&mut s);
        assert_eq!(s[0].position, (2560, 0));
        assert_eq!(s[2].position, (0, 0));
    }

    #[test]
    fn dropped_screens_snap_to_an_edge() {
        let setup = |name: &str, x, y| Setup { name: name.into(), enabled: true, mode: Some((1920, 1080, 60_000)), position: (x, y), scale: 1.0 };
        let s = vec![setup("A", 0, 0), setup("B", 1920, 0)];
        // Dropped a little below and left of A's bottom: under A, lined up.
        assert_eq!(snap(&s, 1, (100, 1200)), (0, 1080));
        // Dropped to the right, a bit low: beside A, lined up with its top.
        assert_eq!(snap(&s, 1, (2000, 90)), (1920, 0));
        // Dropped far up and right: above, still touching A's top edge.
        assert_eq!(snap(&s, 1, (1500, -2000)), (1500, -1080));
        let mut s = s;
        s[1].position = (0, -1080);
        to_origin(&mut s);
        assert_eq!((s[0].position, s[1].position), ((0, 1080), (0, 0)));
    }

    #[test]
    fn screens_move_left_and_right() {
        let setup = |name: &str, x| Setup { name: name.into(), enabled: true, mode: Some((1920, 1080, 60_000)), position: (x, 0), scale: 1.0 };
        let mut s = vec![setup("A", 0), setup("B", 1920), setup("C", 3840)];
        move_screen(&mut s, "C", -1);
        assert_eq!(s.iter().map(|s| s.position.0).collect::<Vec<_>>(), vec![0, 3840, 1920]);
        // Already at the left end: nothing moves.
        move_screen(&mut s, "A", -1);
        assert_eq!(s[0].position.0, 0);
        move_screen(&mut s, "A", 1);
        assert_eq!(s.iter().map(|s| s.position.0).collect::<Vec<_>>(), vec![1920, 3840, 0]);
    }

    #[test]
    fn remembers_screens_by_identity() {
        let mut a = head("Virtual-1");
        a.serial = "1".into();
        a.position = (0, 0);
        a.scale = 1.5;
        let mut b = head("Virtual-2");
        b.serial = "2".into();
        b.enabled = false;
        b.current = None;
        let mut settings = config::Settings::default();
        settings.displays.push(config::Display { id: "Virtual-2".into(), enabled: true, width: Some(800), height: Some(600), refresh: None, x: Some(1280), y: Some(0), scale: Some(1.0), main: false });
        remember(&mut settings, &[a, b]);
        assert_eq!(settings.displays.len(), 2);
        let first = settings.display("QEMU QEMU Monitor 1", "Virtual-1").unwrap();
        assert_eq!((first.width, first.height, first.refresh, first.scale), (Some(1280), Some(800), Some(60.0), Some(1.5)));
        // The old entry under the connector moves to the screen's identity and
        // keeps its last mode while the screen is off.
        let second = settings.display("QEMU QEMU Monitor 2", "nothing").unwrap();
        assert!(!second.enabled);
        assert_eq!(second.width, Some(800));
        // And the compositor reads back what was written.
        assert_eq!(config::Settings::parse(&settings.to_toml()).unwrap(), settings);
    }

    #[test]
    fn look_alike_screens_are_saved_by_connector() {
        let a = head("Virtual-1");
        let mut b = head("Virtual-2");
        b.position = (1280, 0);
        b.scale = 1.5;
        let mut settings = config::Settings::default();
        settings.displays.push(config::Display { id: "QEMU QEMU Monitor".into(), enabled: true, width: None, height: None, refresh: None, x: Some(1280), y: Some(0), scale: Some(1.5), main: false });
        remember(&mut settings, &[a, b]);
        let ids: Vec<&str> = settings.displays.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["Virtual-1", "Virtual-2"]);
        // The compositor finds each by connector, since the shared id is gone.
        assert_eq!(settings.display("QEMU QEMU Monitor", "Virtual-1").and_then(|d| d.scale), Some(1.0));
        assert_eq!(settings.display("QEMU QEMU Monitor", "Virtual-2").and_then(|d| d.scale), Some(1.5));
    }

    #[test]
    fn last_screen_stays_on_and_apply_waits_for_keep() {
        let mut page = Page::default();
        page.update(Message::Screens(outputs::Event::Heads(vec![head("A")])));
        assert_eq!(page.selected, "A");
        page.update(Message::Enable(false));
        assert!(page.draft[0].enabled && page.problem.is_some());
        page.update(Message::Scale(2));
        assert!(page.dirty());
        // Without a connection Apply does nothing; fake the round trip.
        page.applying = Some(Applying::Change(page.current()));
        page.update(Message::Screens(outputs::Event::Applied(Ok(()))));
        assert!(page.counting());
        for _ in 0..COUNTDOWN {
            page.update(Message::Tick);
        }
        assert!(!page.counting());
    }
}
