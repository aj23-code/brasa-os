//! Kindling: Brasa's shared UI library, a layer on top of upstream iced.
//!
//! It holds the look every Brasa shell shares (desktop shell, launcher, later the
//! Spark game shell): the colour and glass tokens for the dark and light themes
//! (see [`tokens`]) and the widgets built from them.
//!
//! Glass here is the tint only. Blur, backdrop toning, edge refraction and the
//! rim light are the compositor's job (design doc, "Desktop shell"). Brasa's
//! compositor says it does them by setting `KINDLING_GLASS=liquid` for the
//! programs it starts; anywhere else panels use the heavier solid tint, which
//! keeps text readable on its own, so a Kindling surface works on any compositor.

pub mod app_themes;
pub mod appearance;
pub mod components;
pub mod icons;
pub mod metrics;
pub mod motion;
pub mod shell;
pub mod tokens;
pub mod transform;

use iced::widget::{button, column, container, mouse_area, svg, text, Button, Container, Space, Svg, Text};
use iced::{border, Alignment, Background, Border, Color, Element, Length, Shadow, Theme, Vector};

pub use components::{ButtonKind, Look};
pub use icons::{icon, Icon};
pub use metrics::{radius, space, SizeMode, TextStyle};
pub use tokens::{set_accent, AccentColor, Material, Mode, Palette};

/// Text set in one step of the type scale (`metrics::text`).
pub fn styled<'a>(content: impl text::IntoFragment<'a>, style: TextStyle) -> Text<'a> {
    text(content)
        .size(style.size)
        .line_height(text::LineHeight::Absolute(style.line_height.into()))
        .font(style.font())
}

/// The compositor blurs, tones and bends what is behind glass (Brasa's sets
/// `KINDLING_GLASS=liquid`), so glass can use its light tint.
pub fn liquid_glass() -> bool {
    static LIQUID: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIQUID.get_or_init(|| std::env::var("KINDLING_GLASS").as_deref() == Ok("liquid"))
}

/// Container style for a glass surface.
pub fn glass_style(mode: Mode, material: Material, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let p = mode.palette();
        let g = p.glass(material);
        container::Style {
            text_color: Some(p.text.primary),
            background: Some(Background::Color(if liquid_glass() { g.tint } else { g.solid_tint })),
            // No outline: glass is defined by its tint, blur and shadow alone.
            // (`Glass::rim` stays in the tokens for a future compositor edge light.)
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: radius.into(),
            },
            // Liquid glass casts a lighter shadow; it also has to stay fainter
            // than the tint, which is how the compositor tells glass from shadow.
            shadow: Shadow {
                color: if liquid_glass() { Color { a: p.shadow.a * 0.35, ..p.shadow } } else { p.shadow },
                offset: Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            },
            ..container::Style::default()
        }
    }
}

/// A thin-glass pill, for the status bar and small chips.
pub fn pill<'a, M: 'a>(mode: Mode, content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    container(content)
        .padding([space::XS, space::LG])
        .style(glass_style(mode, Material::Thin, radius::PILL))
}

/// A glass panel, for the dock (thin) and popovers (regular).
pub fn panel<'a, M: 'a>(mode: Mode, material: Material, content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    container(content)
        .padding(space::SM)
        .style(glass_style(mode, material, radius::XL))
}

/// The dock shelf: open, clear glass that app icons sit on directly, like the
/// macOS and Plasma docks. Icons and indicators only; no text on it.
/// No outline: the shelf's edge comes from its glass and soft shadow alone.
pub fn dock_shelf<'a, M: 'a>(mode: Mode, content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    container(content)
        .padding([space::SM, space::MD])
        .style(move |theme| {
            let mut style = glass_style(mode, Material::Clear, radius::XL)(theme);
            style.border.width = 0.0;
            style
        })
}

/// App icon size on the dock, at rest and hovered, in desk px.
pub mod dock_icon {
    pub const REST: f32 = 48.0;
    pub const HOVER: f32 = 54.0;
}

/// One dock entry: the app's own icon, standing open on the shelf with no tile
/// behind it, and a small dot under it while the app runs. The caller sizes the
/// icon (`dock_icon::REST` or `HOVER`) from the hover messages; the slot keeps a
/// fixed size so the shelf never jumps.
pub fn dock_item<'a, M: Clone + 'a>(
    mode: Mode,
    icon: impl Into<Element<'a, M>>,
    running: bool,
    on_press: M,
    on_enter: M,
    on_exit: M,
) -> Element<'a, M> {
    let body = button(dock_item_body(mode, icon, usize::from(running)))
        .padding(0)
        .on_press(on_press)
        .style(|_theme, _status| button::Style::default());
    mouse_area(body).on_enter(on_enter).on_exit(on_exit).into()
}

/// A dock entry's look without its button, for a dock that handles presses
/// itself (to tell a click from a drag): the icon in its fixed slot, and the
/// running dot.
/// `windows` is how many it has open: a dot for one, a short line for more.
pub fn dock_item_body<'a, M: 'a>(mode: Mode, icon: impl Into<Element<'a, M>>, windows: usize) -> Element<'a, M> {
    let p = mode.palette();
    let running = windows > 0;
    let dot_color = if running { p.text.primary } else { Color::TRANSPARENT };
    let width = if windows > 1 { DOCK_LINE_WIDTH } else { 4.0 };
    let dot = container(Space::new().width(width).height(4)).style(move |_theme| container::Style {
        background: Some(Background::Color(dot_color)),
        border: border::rounded(2),
        shadow: Shadow {
            color: if running { p.shadow } else { Color::TRANSPARENT },
            offset: Vector::new(0.0, 0.0),
            blur_radius: 3.0,
        },
        ..container::Style::default()
    });
    let slot = container(icon)
        .width(dock_icon::HOVER)
        .height(dock_icon::HOVER)
        .align_x(Alignment::Center)
        .align_y(Alignment::End);
    column![slot, dot].spacing(space::XS).align_x(Alignment::Center).into()
}

/// The mark under a dock app with more than one window.
pub const DOCK_LINE_WIDTH: f32 = 14.0;

/// A square tile button (44 px, the touch target). `accent` marks the primary one.
/// Its corners are concentric with a panel padded `space::SM`. No longer used by the
/// dock, which shows open app icons on [`dock_shelf`].
pub fn tile<'a, M: Clone + 'a>(
    mode: Mode,
    content: impl Into<Element<'a, M>>,
    accent: bool,
    on_press: M,
) -> Button<'a, M> {
    button(
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill),
    )
    .width(44)
    .height(44)
    .padding(0)
    .on_press(on_press)
    .style(move |_theme, status| {
        let p = mode.palette();
        let (background, text) = match (accent, status) {
            (true, button::Status::Hovered) => (p.accent.fill_hover, p.accent.on_fill),
            (true, button::Status::Pressed) => (p.accent.fill_pressed, p.accent.on_fill),
            (true, _) => (p.accent.fill, p.accent.on_fill),
            (false, button::Status::Hovered | button::Status::Pressed) => (p.control_hover, p.text.primary),
            (false, _) => (p.control, p.text.primary),
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: text,
            border: border::rounded(radius::concentric(radius::XL, space::SM)),
            ..button::Style::default()
        }
    })
}

static MARK: &str = include_str!("../../../assets/branding/brasa-mark.svg");

/// The Brasa mark (the coal hexagon), in ember.
pub fn mark<'a>(size: f32) -> Svg<'a> {
    svg(svg::Handle::from_memory(MARK.as_bytes())).width(size).height(size)
}

/// The Brasa mark in the accent colour this program draws in, as Brasa's app
/// icons are (ember stays ember).
pub fn accent_mark<'a>(size: f32) -> Svg<'a> {
    let recoloured = app_themes::recolour_icon(MARK, tokens::accent());
    svg(svg::Handle::from_memory(recoloured.into_bytes())).width(size).height(size)
}
