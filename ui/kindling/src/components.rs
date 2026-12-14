//! Kindling's basic components: buttons, toggles, checkboxes, radios, sliders,
//! a segmented control, text fields, list rows and menus.
//!
//! Each is a styled iced widget built only from the tokens, so it follows the
//! theme (dark, light) and the size mode (through iced's scale factor).
//!
//! Decorative outlines are gone: surfaces, buttons, fields and tiles read by tint
//! and shadow alone. Borders stay only where they carry meaning: the focus ring,
//! the destructive button's red outline, and the edges of empty checkboxes,
//! radios, off toggles and the slider thumb, which would otherwise vanish on a
//! light surface (WCAG asks 3:1 for a control's boundary).
//!
//! iced 0.14 has no per-widget transforms, so presses show as a tint change
//! rather than the 97% scale in the motion tokens; whole surfaces (menus,
//! popovers) are scaled by the compositor instead. Text fields show focus as a
//! 2 px border in the focus colour, since iced draws no ring outside them.

use iced::widget::button as btn;
use iced::overlay::menu;
use iced::widget::{checkbox, column, container, pick_list, radio, row, slider, stack, text_input, toggler, Button, Checkbox, Container, PickList, Radio, Slider, Space, TextInput, Toggler};
use iced::{border, Alignment, Background, Border, Color, Element, Length, Shadow, Theme, Vector};

use crate::icons::{self, Icon, Weight};
use crate::metrics::text as type_scale;
use crate::metrics::{radius, space, SizeMode};
use crate::tokens::{Material, Mode};
use crate::{glass_style, icon, styled};

/// Menu rows at desk size: a little tighter than controls, above the 24 px target.
const MENU_ROW: f32 = 28.0;

/// Theme and size mode together: everything a component needs to draw itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub theme: Mode,
    pub size: SizeMode,
}

impl Look {
    pub fn new(theme: Mode, size: SizeMode) -> Self {
        Self { theme, size }
    }

    /// Control height in layout px, so it lands on the mode's on-screen height
    /// (32 desk, 44 handheld, 64 couch) after the scale factor.
    pub fn control(&self) -> f32 {
        self.size.logical(self.size.control_height())
    }

    /// Menu and dense-row height in layout px: 28 on the desk, never under the
    /// mode's minimum target.
    pub fn row(&self) -> f32 {
        MENU_ROW.max(self.size.logical(self.size.min_target()))
    }
}

/// What a button is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one main action in a view (ember fill).
    Primary,
    /// The default.
    Secondary,
    /// No background until hovered: toolbars and the menu bar.
    Ghost,
    /// Deletes or discards: red outline and label at rest, solid red with a
    /// white label when hovered or pressed.
    Destructive,
}

/// Button colours for a kind and state: (background, text, border).
pub fn button_colors(mode: Mode, kind: ButtonKind, status: btn::Status) -> (Color, Color, Color) {
    let p = mode.palette();
    let hovered = matches!(status, btn::Status::Hovered);
    let pressed = matches!(status, btn::Status::Pressed);
    match kind {
        ButtonKind::Primary => {
            let bg = if pressed { p.accent.fill_pressed } else if hovered { p.accent.fill_hover } else { p.accent.fill };
            (bg, p.accent.on_fill, Color::TRANSPARENT)
        }
        ButtonKind::Secondary => {
            // At rest a secondary button is a softer tint than other controls, so a
            // row of them doesn't read heavy next to the one primary button.
            let rest = Color { a: p.control.a * 0.6, ..p.control };
            let bg = if pressed { p.control_pressed } else if hovered { p.control_hover } else { rest };
            (bg, p.text.primary, Color::TRANSPARENT)
        }
        ButtonKind::Destructive => {
            if pressed {
                (p.status.danger_fill_pressed, p.accent.on_fill, Color::TRANSPARENT)
            } else if hovered {
                (p.status.danger_fill, p.accent.on_fill, Color::TRANSPARENT)
            } else {
                (Color::TRANSPARENT, p.status.danger, p.status.danger)
            }
        }
        ButtonKind::Ghost => {
            let bg = if pressed { p.control } else if hovered { p.control_hover } else { Color::TRANSPARENT };
            (bg, p.text.primary, Color::TRANSPARENT)
        }
    }
}

/// The style function for a button kind.
pub fn button_style(mode: Mode, kind: ButtonKind) -> impl Fn(&Theme, btn::Status) -> btn::Style {
    move |_theme, status| {
        let (bg, fg, edge) = button_colors(mode, kind, status);
        btn::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border { color: edge, width: 1.0, radius: radius::MD.into() },
            ..btn::Style::default()
        }
    }
}

/// A text button.
pub fn button<'a, M: Clone + 'a>(look: Look, kind: ButtonKind, label: &'a str, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    btn::Button::new(container(styled(label, type_scale::LABEL)).center_y(Length::Fill))
        .height(look.control())
        .padding([0.0, 14.0])
        .on_press(on_press)
        .style(button_style(mode, kind))
}

/// A square icon button.
pub fn icon_button<'a, M: Clone + 'a>(look: Look, kind: ButtonKind, glyph: Icon, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let fg = if kind == ButtonKind::Primary { p.accent.on_fill } else { p.text.primary };
    btn::Button::new(container(icon(glyph, Weight::Regular, icons::size::SM, fg)).center(Length::Fill))
        .width(look.control())
        .height(look.control())
        .padding(0)
        .on_press(on_press)
        .style(button_style(mode, kind))
}

/// An on/off switch. On is the bright ember (an indicator).
pub fn toggle<'a, M: 'a>(look: Look, is_on: bool, on_toggle: impl Fn(bool) -> M + 'a) -> Toggler<'a, M> {
    let mode = look.theme;
    toggler(is_on)
        .on_toggle(on_toggle)
        .size(20)
        .style(move |_theme, status| {
            let p = mode.palette();
            let (on, hovered) = match status {
                toggler::Status::Active { is_toggled } => (is_toggled, false),
                toggler::Status::Hovered { is_toggled } => (is_toggled, true),
                toggler::Status::Disabled { is_toggled } => (is_toggled, false),
            };
            let track = match (on, hovered) {
                (true, _) => p.accent.brand,
                (false, true) => p.border_strong,
                (false, false) => p.control_hover,
            };
            toggler::Style {
                background: Background::Color(track),
                background_border_width: if on { 0.0 } else { 1.0 },
                background_border_color: p.border_strong,
                foreground: Background::Color(Color::WHITE),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: Some(p.text.primary),
                border_radius: Some(radius::PILL.into()),
                padding_ratio: 0.1,
            }
        })
}

/// A checkbox with an optional label.
pub fn check<'a, M: 'a>(look: Look, checked: bool, label: Option<&'a str>, on_toggle: impl Fn(bool) -> M + 'a) -> Checkbox<'a, M> {
    let mode = look.theme;
    let mut c = checkbox(checked).on_toggle(on_toggle).size(18).spacing(space::SM).text_size(type_scale::BODY.size);
    if let Some(l) = label {
        c = c.label(l);
    }
    c.style(move |_theme, status| {
        let p = mode.palette();
        let (on, hovered) = match status {
            checkbox::Status::Active { is_checked } => (is_checked, false),
            checkbox::Status::Hovered { is_checked } => (is_checked, true),
            checkbox::Status::Disabled { is_checked } => (is_checked, false),
        };
        let bg = match (on, hovered) {
            (true, true) => p.accent.fill_hover,
            (true, false) => p.accent.fill,
            (false, true) => p.control_hover,
            (false, false) => field_background(mode),
        };
        checkbox::Style {
            background: Background::Color(bg),
            icon_color: p.accent.on_fill,
            border: Border { color: if on { Color::TRANSPARENT } else { p.border_strong }, width: 1.0, radius: radius::SM.into() },
            text_color: Some(p.text.primary),
        }
    })
}

/// A radio button.
pub fn radio_button<'a, M: Clone + 'a, V: Copy + Eq>(look: Look, label: &str, value: V, selected: Option<V>, on_click: impl FnOnce(V) -> M) -> Radio<'a, M> {
    let mode = look.theme;
    radio(label, value, selected, on_click)
        .size(18)
        .spacing(space::SM)
        .text_size(type_scale::BODY.size)
        .style(move |_theme, status| {
            let p = mode.palette();
            let (on, hovered) = match status {
                radio::Status::Active { is_selected } => (is_selected, false),
                radio::Status::Hovered { is_selected } => (is_selected, true),
            };
            radio::Style {
                background: Background::Color(match (on, hovered) {
                    (true, true) => p.accent.fill_hover,
                    (true, false) => p.accent.fill,
                    (false, true) => p.control_hover,
                    (false, false) => field_background(mode),
                }),
                dot_color: p.accent.on_fill,
                border_width: if on { 0.0 } else { 1.0 },
                border_color: p.border_strong,
                text_color: Some(p.text.primary),
            }
        })
}

/// A standard slider: 4 px track, ember fill, white thumb.
pub fn slider_bar<'a, M: Clone + 'a>(look: Look, value: f32, on_change: impl Fn(f32) -> M + 'a) -> Slider<'a, f32, M> {
    let mode = look.theme;
    slider(0.0..=1.0, value, on_change)
        .step(0.01_f32)
        .style(move |_theme, status| {
            let p = mode.palette();
            let edge = if matches!(status, slider::Status::Active) { p.border } else { p.border_strong };
            slider::Style {
                rail: slider::Rail {
                    backgrounds: (Background::Color(p.accent.brand), Background::Color(p.control_hover)),
                    width: 4.0,
                    border: border::rounded(2),
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Circle { radius: 9.0 },
                    background: Background::Color(Color::WHITE),
                    border_width: 1.0,
                    border_color: edge,
                },
            }
        })
}

/// The control centre slider: a thick pill that fills with ember, its icon inside.
pub fn control_slider<'a, M: Clone + 'a>(look: Look, glyph: Icon, value: f32, on_change: impl Fn(f32) -> M + 'a) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let bar = slider(0.0..=1.0, value, on_change)
        .step(0.01_f32)
        .height(28)
        .style(move |_theme, _status| {
            let p = mode.palette();
            slider::Style {
                rail: slider::Rail {
                    // The empty part is drawn by the track behind, so the pill
                    // stays whole instead of splitting where the fill ends.
                    backgrounds: (Background::Color(p.accent.brand), Background::Color(Color::TRANSPARENT)),
                    width: 28.0,
                    border: border::rounded(14),
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Rectangle { width: 0, border_radius: 0.0.into() },
                    background: Background::Color(Color::TRANSPARENT),
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
            }
        });
    // The icon sits over the filled end, so it is white on ember.
    let glyph = container(icon(glyph, Weight::Regular, icons::size::SM, p.accent.on_fill))
        .padding([0.0, space::SM])
        .center_y(28);
    let track = container(Space::new().width(Length::Fill).height(28)).style(move |_theme| container::Style {
        background: Some(Background::Color(mode.palette().control_hover)),
        border: border::rounded(14),
        ..container::Style::default()
    });
    stack![track, bar, glyph].into()
}

/// A segmented control: the chosen segment is a raised chip inside a tinted pill.
pub fn segmented<'a, M: Clone + 'a>(look: Look, options: &[&'a str], selected: usize, on_select: impl Fn(usize) -> M) -> Container<'a, M> {
    let mode = look.theme;
    let segments = options.iter().enumerate().fold(row![].spacing(2), |r, (i, label)| {
        let chosen = i == selected;
        r.push(
            btn::Button::new(styled(*label, type_scale::LABEL))
                .padding([4.0, 12.0])
                .on_press(on_select(i))
                .style(move |_theme, status| {
                    let p = mode.palette();
                    let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
                    btn::Style {
                        background: Some(Background::Color(if chosen {
                            p.surface[3]
                        } else if hovered {
                            p.control
                        } else {
                            Color::TRANSPARENT
                        })),
                        text_color: if chosen { p.text.primary } else { p.text.secondary },
                        border: border::rounded(radius::concentric(radius::MD, 2.0)),
                        shadow: if chosen {
                            Shadow { color: p.shadow, offset: Vector::new(0.0, 1.0), blur_radius: 2.0 }
                        } else {
                            Shadow::default()
                        },
                        ..btn::Style::default()
                    }
                }),
        )
    });
    container(segments).padding(2).style(move |_theme| {
        let p = mode.palette();
        container::Style {
            background: Some(Background::Color(p.control)),
            border: border::rounded(radius::MD),
            ..container::Style::default()
        }
    })
}

fn field_background(mode: Mode) -> Color {
    match mode {
        Mode::Dark => mode.palette().control,
        Mode::Light => mode.palette().surface[2],
    }
}

/// A single-line text field.
pub fn field<'a, M: Clone + 'a>(look: Look, placeholder: &str, value: &str, on_input: impl Fn(String) -> M + 'a) -> TextInput<'a, M> {
    let mode = look.theme;
    text_input(placeholder, value)
        .on_input(on_input)
        .padding([((look.control() - type_scale::BODY.line_height) / 2.0 - 1.0).max(4.0), 10.0])
        .size(type_scale::BODY.size)
        .style(move |_theme, status| {
            let p = mode.palette();
            let focused = matches!(status, text_input::Status::Focused { .. });
            text_input::Style {
                // No outline at rest: the field reads by its tint. Focus keeps a
                // 2 px border in the focus colour, so keyboard users can see it.
                background: Background::Color(if mode == Mode::Light { p.control_hover } else { p.control }),
                border: Border {
                    color: if focused { p.focus } else { Color::TRANSPARENT },
                    width: if focused { 2.0 } else { 0.0 },
                    radius: radius::MD.into(),
                },
                icon: p.text.secondary,
                placeholder: p.text.muted,
                value: p.text.primary,
                selection: Color { a: 0.35, ..p.accent.brand },
            }
        })
}

/// A dropdown: the chosen option on the field tint, opening a list on the
/// popover surface where the hovered option is ember. No outline at rest, like
/// the text field. (The list is drawn inside the window, not as a separate
/// surface, so it is solid rather than glass.)
pub fn dropdown<'a, T, L, M>(look: Look, options: L, selected: Option<T>, on_select: impl Fn(T) -> M + 'a) -> PickList<'a, T, L, T, M>
where
    T: ToString + PartialEq + Clone + 'a,
    L: std::borrow::Borrow<[T]> + 'a,
    M: Clone + 'a,
{
    let mode = look.theme;
    pick_list(options, selected, on_select)
        .padding([((look.control() - type_scale::BODY.line_height) / 2.0).max(4.0), 10.0])
        .text_size(type_scale::BODY.size)
        .style(move |_theme, status| {
            let p = mode.palette();
            let rest = if mode == Mode::Light { p.control_hover } else { p.control };
            let background = match status {
                pick_list::Status::Active => rest,
                pick_list::Status::Hovered | pick_list::Status::Opened { .. } => {
                    if mode == Mode::Light { p.control_pressed } else { p.control_hover }
                }
            };
            pick_list::Style {
                text_color: p.text.primary,
                placeholder_color: p.text.muted,
                handle_color: p.text.secondary,
                background: Background::Color(background),
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: radius::MD.into() },
            }
        })
        .menu_style(move |_theme| {
            let p = mode.palette();
            menu::Style {
                background: Background::Color(p.surface[3]),
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: radius::MD.into() },
                text_color: p.text.primary,
                selected_text_color: p.accent.on_fill,
                selected_background: Background::Color(p.accent.fill),
                shadow: Shadow { color: p.shadow, offset: Vector::new(0.0, 4.0), blur_radius: 16.0 },
            }
        })
}

/// A list row, inset with rounded hover and selection, like a sidebar.
pub fn list_row<'a, M: Clone + 'a>(look: Look, glyph: Option<Icon>, label: impl iced::widget::text::IntoFragment<'a>, selected: bool, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let fg = if selected { p.accent.on_fill } else { p.text.primary };
    let mut content = row![].spacing(space::SM).align_y(Alignment::Center);
    if let Some(g) = glyph {
        content = content.push(icon(g, if selected { Weight::Fill } else { Weight::Regular }, icons::size::SM, fg));
    }
    content = content.push(styled(label, type_scale::BODY));
    btn::Button::new(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(look.control())
        .padding([0.0, 10.0])
        .on_press(on_press)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            let bg = if selected { p.accent.fill } else if hovered { p.control } else { Color::TRANSPARENT };
            btn::Style {
                background: Some(Background::Color(bg)),
                text_color: if selected { p.accent.on_fill } else { p.text.primary },
                border: border::rounded(8),
                ..btn::Style::default()
            }
        })
}

/// A menu: regular glass with rows whose corners are concentric with it.
pub fn menu<'a, M: 'a>(look: Look, items: Vec<Element<'a, M>>) -> Container<'a, M> {
    let mode = look.theme;
    container(column(items).spacing(0))
        .padding(space::SM)
        .width(Length::Shrink)
        .style(glass_style(mode, Material::Regular, radius::LG))
}

/// A menu row: tick column, label, then a shortcut or a submenu chevron.
/// The highlighted row is ember with white text.
pub fn menu_item<'a, M: Clone + 'a>(look: Look, label: &'a str, shortcut: Option<&'a str>, checked: bool, submenu: bool, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let tick: Element<'a, M> = if checked {
        icon(Icon::Check, Weight::Bold, 14.0, p.text.primary).into()
    } else {
        Space::new().width(14).into()
    };
    let mut content = row![tick, styled(label, type_scale::BODY), Space::new().width(Length::Fill)]
        .spacing(space::SM)
        .align_y(Alignment::Center);
    if let Some(s) = shortcut {
        content = content.push(styled(s, type_scale::FOOTNOTE));
    }
    if submenu {
        content = content.push(icon(Icon::ChevronRight, Weight::Regular, 14.0, p.text.primary));
    }
    btn::Button::new(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(look.row())
        .padding([0.0, space::SM])
        .on_press(on_press)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hot = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            btn::Style {
                background: Some(Background::Color(if hot { p.accent.fill } else { Color::TRANSPARENT })),
                text_color: if hot { p.accent.on_fill } else { p.text.primary },
                border: border::rounded(radius::concentric(radius::LG, space::SM)),
                ..btn::Style::default()
            }
        })
}

/// A menu row that can't be chosen now (greyed, no highlight).
pub fn menu_item_disabled<'a, M: 'a>(look: Look, label: &'a str, shortcut: Option<&'a str>) -> Element<'a, M> {
    let muted = look.theme.palette().text.muted;
    let mut content = row![Space::new().width(14), styled(label, type_scale::BODY).color(muted), Space::new().width(Length::Fill)]
        .spacing(space::SM)
        .align_y(Alignment::Center);
    if let Some(s) = shortcut {
        content = content.push(styled(s, type_scale::FOOTNOTE).color(muted));
    }
    container(content).center_y(look.row()).width(Length::Fill).padding([0.0, space::SM]).into()
}

/// A thin divider between menu groups.
pub fn menu_separator<'a, M: 'a>(look: Look) -> Element<'a, M> {
    let mode = look.theme;
    container(container(Space::new().height(1).width(Length::Fill)).style(move |_theme| container::Style {
        background: Some(Background::Color(mode.palette().border)),
        ..container::Style::default()
    }))
    .padding([space::XS, space::SM])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(c: f32) -> f32 {
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }
    fn lum(c: Color) -> f32 {
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }
    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
    fn over(top: Color, bottom: Color) -> Color {
        let a = top.a;
        Color::from_rgb(a * top.r + (1.0 - a) * bottom.r, a * top.g + (1.0 - a) * bottom.g, a * top.b + (1.0 - a) * bottom.b)
    }

    const KINDS: [ButtonKind; 4] = [ButtonKind::Primary, ButtonKind::Secondary, ButtonKind::Ghost, ButtonKind::Destructive];
    const MODES: [Mode; 2] = [Mode::Dark, Mode::Light];

    #[test]
    fn every_button_state_looks_different() {
        for mode in MODES {
            for kind in KINDS {
                let rest = button_colors(mode, kind, btn::Status::Active).0;
                let hover = button_colors(mode, kind, btn::Status::Hovered).0;
                let press = button_colors(mode, kind, btn::Status::Pressed).0;
                assert_ne!(rest, hover, "{mode:?} {kind:?}: hover looks like rest");
                assert_ne!(hover, press, "{mode:?} {kind:?}: press looks like hover");
            }
        }
    }

    #[test]
    fn button_labels_meet_contrast_on_every_surface() {
        for mode in MODES {
            let p = mode.palette();
            for kind in KINDS {
                for status in [btn::Status::Active, btn::Status::Hovered, btn::Status::Pressed] {
                    let (bg, fg, _) = button_colors(mode, kind, status);
                    for surface in p.surface {
                        let ratio = contrast(fg, over(bg, surface));
                        assert!(ratio >= 4.5, "{mode:?} {kind:?} {status:?}: {ratio:.2}:1");
                    }
                }
            }
        }
    }

    #[test]
    fn controls_fit_the_size_modes() {
        for size in [SizeMode::Desk, SizeMode::Handheld, SizeMode::Couch] {
            let look = Look::new(Mode::Dark, size);
            let on_screen = |v: f32| v * size.scale();
            assert!((on_screen(look.control()) - size.control_height()).abs() < 0.01, "{size:?} control height");
            assert!(on_screen(look.row()) >= size.min_target() - 0.01, "{size:?} menu rows under the target");
        }
    }
}
