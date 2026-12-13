//! Shell pieces for Blaze and Forge: the menu bar and the status menus that drop
//! from its icons (network, sound, controllers, notifications). Each status icon
//! opens its own menu, as in Plasma's system tray. Built from the basic
//! components and tokens.

use iced::widget::button as btn;
use iced::widget::{column, container, row, Button, Container, Space};
use iced::{border, Alignment, Background, Color, Element, Font, Length};

use crate::components::Look;
use crate::icons::{self, Icon, Weight};
use crate::metrics::text as type_scale;
use crate::metrics::{radius, space};
use crate::tokens::Material;
use crate::{glass_style, icon, styled};

/// Menu bar height in desk px (scaled by the size mode).
pub const MENU_BAR: f32 = 30.0;
/// Height of the items inside the bar.
const BAR_ITEM: f32 = 24.0;
/// Width of a status menu.
pub const STATUS_MENU_WIDTH: f32 = 280.0;

/// The menu bar: thin glass across the whole top edge, the Brasa menu and the
/// active app on the left, status icons and the clock on the right.
pub fn menu_bar<'a, M: 'a>(look: Look, left: impl Into<Element<'a, M>>, right: impl Into<Element<'a, M>>) -> Container<'a, M> {
    let mode = look.theme;
    let content = row![
        container(left).width(Length::Fill).align_y(Alignment::Center),
        container(right).align_y(Alignment::Center),
    ]
    .align_y(Alignment::Center);
    container(content)
        .width(Length::Fill)
        .height(MENU_BAR)
        .padding([0.0, space::SM])
        .center_y(MENU_BAR)
        .style(move |theme| {
            let mut style = glass_style(mode, Material::Thin, 0.0)(theme);
            // A bar against the screen edge: no outline and no drop shadow; the
            // glass alone separates it from what is behind.
            style.shadow = Default::default();
            style.border.width = 0.0;
            style
        })
}

/// A bar item: transparent until hovered; tinted while its menu is open.
pub fn bar_item<'a, M: Clone + 'a>(look: Look, content: impl Into<Element<'a, M>>, open: bool, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    btn::Button::new(container(content).center_y(Length::Fill))
        .height(BAR_ITEM)
        .padding([0.0, space::SM])
        .on_press(on_press)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            let bg = if open { p.control_hover } else if hovered { p.control } else { Color::TRANSPARENT };
            btn::Style {
                background: Some(Background::Color(bg)),
                text_color: p.text.primary,
                border: border::rounded(radius::SM),
                ..btn::Style::default()
            }
        })
}

/// A status icon in the bar (network, sound, controllers, notifications, search).
pub fn bar_icon<'a, M: Clone + 'a>(look: Look, glyph: Icon, open: bool, on_press: M) -> Button<'a, M> {
    let fg = look.theme.palette().text.primary;
    bar_item(look, icon(glyph, Weight::Regular, icons::size::SM, fg), open, on_press)
}

/// The active app's name, in the bar's bold weight. Plain text, not a button:
/// it only says which app has the keyboard.
pub fn bar_app_name<'a, M: 'a>(name: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    let mut font = type_scale::LABEL.font();
    font.weight = iced::font::Weight::Semibold;
    container(styled(name, type_scale::LABEL).font(Font { ..font }))
        .height(BAR_ITEM)
        .center_y(BAR_ITEM)
        .padding([0.0, space::SM])
        .into()
}

/// A status menu: regular glass under its icon.
pub fn status_menu<'a, M: 'a>(look: Look, items: Vec<Element<'a, M>>) -> Container<'a, M> {
    container(column(items).spacing(2))
        .padding(space::SM)
        .width(STATUS_MENU_WIDTH)
        .style(glass_style(look.theme, Material::Regular, radius::LG))
}

/// A status menu's title row, with an optional on/off switch (Wi-Fi, Bluetooth).
pub fn status_header<'a, M: 'a>(look: Look, title: &'a str, switch: Option<Element<'a, M>>) -> Element<'a, M> {
    let mut font = type_scale::LABEL.font();
    font.weight = iced::font::Weight::Semibold;
    let mut line = row![styled(title, type_scale::LABEL).font(font), Space::new().width(Length::Fill)]
        .align_y(Alignment::Center);
    if let Some(s) = switch {
        line = line.push(s);
    }
    let _ = look;
    container(line).padding([space::XS, space::SM]).into()
}

/// A section label inside a status menu ("Output", "Devices").
pub fn status_label<'a, M: 'a>(look: Look, words: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    container(styled(words, type_scale::FOOTNOTE).color(look.theme.palette().text.on_glass))
        .padding([space::XS, space::SM])
        .into()
}

/// A choice in a status menu: an icon, a name, optional detail on the right,
/// and a tick when it is the one in use (the network, the output device).
/// Hovered, it lights up in ember with white text and icons, like a menu row.
pub fn status_choice<'a, M: Clone + 'a>(
    look: Look,
    glyph: Icon,
    label: impl iced::widget::text::IntoFragment<'a>,
    detail: Option<impl iced::widget::text::IntoFragment<'a>>,
    chosen: bool,
    on_press: M,
) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let label = label.into_fragment();
    let detail = detail.map(|d| d.into_fragment());
    let line = |fg: Color, detail_fg: Color| {
        let mut line = row![
            icon(glyph, Weight::Regular, icons::size::SM, fg),
            styled(label.clone(), type_scale::BODY).color(fg),
            Space::new().width(Length::Fill),
        ]
        .spacing(space::SM)
        .align_y(Alignment::Center);
        if let Some(d) = &detail {
            line = line.push(styled(d.clone(), type_scale::FOOTNOTE).color(detail_fg));
        }
        if chosen {
            line = line.push(icon(Icon::Check, Weight::Bold, 14.0, fg));
        }
        container(line).center_y(Length::Fill)
    };
    let corner = radius::concentric(radius::LG, space::SM);
    let base = btn::Button::new(line(p.text.primary, p.text.on_glass))
        .width(Length::Fill)
        .height(look.control())
        .padding([0.0, space::SM])
        .on_press(on_press)
        .style(move |_theme, _status| btn::Style {
            background: Some(Background::Color(Color::TRANSPARENT)),
            text_color: mode.palette().text.primary,
            border: border::rounded(corner),
            ..btn::Style::default()
        });
    // Drawn over the row while the pointer is on it; clicks go through to it.
    let lit = container(line(p.accent.on_fill, p.accent.on_fill))
        .width(Length::Fill)
        .height(look.control())
        .padding([0.0, space::SM])
        .style(move |_theme| container::Style {
            background: Some(Background::Color(mode.palette().accent.fill)),
            border: border::rounded(corner),
            ..container::Style::default()
        });
    iced::widget::hover(base, lit)
}

/// Width of a notification popup, in desk px.
pub const NOTIFICATION_WIDTH: f32 = 360.0;
/// Size of the app icon or picture in a notification.
pub const NOTIFICATION_ICON: f32 = 32.0;

/// What a notification shows. Text is plain; the caller shortens long text.
pub struct Notice<'a, M> {
    /// The app icon or the picture sent with it, `NOTIFICATION_ICON` square.
    pub icon: Element<'a, M>,
    pub app: &'a str,
    /// "now", "5 min", "14:02".
    pub when: String,
    pub summary: &'a str,
    pub body: String,
    /// Buttons under the text (Reply, Mark as read...).
    pub actions: Vec<(&'a str, M)>,
    pub on_close: M,
}

/// A notification's content: icon; app name, time and close button; title;
/// text; action buttons. Placed in a popup card or a Notifications menu entry.
pub fn notice<'a, M: Clone + 'a>(look: Look, n: Notice<'a, M>) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let mut title_font = type_scale::LABEL.font();
    title_font.weight = iced::font::Weight::Semibold;
    let close = btn::Button::new(container(icon(Icon::Close, Weight::Bold, 10.0, p.text.on_glass)).center(Length::Fill))
        .width(18)
        .height(18)
        .padding(0)
        .on_press(n.on_close)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            btn::Style {
                background: Some(Background::Color(if hovered { p.control_hover } else { Color::TRANSPARENT })),
                text_color: p.text.primary,
                border: border::rounded(radius::PILL),
                ..btn::Style::default()
            }
        });
    let top = row![
        styled(format!("{} · {}", n.app, n.when), type_scale::CAPTION).color(p.text.on_glass),
        Space::new().width(Length::Fill),
        close,
    ]
    .spacing(space::XS)
    .align_y(Alignment::Center);
    let mut text = column![top, styled(n.summary, type_scale::LABEL).font(title_font)].spacing(2);
    if !n.body.is_empty() {
        text = text.push(styled(n.body, type_scale::FOOTNOTE));
    }
    if !n.actions.is_empty() {
        let buttons = n.actions.into_iter().fold(row![].spacing(space::XS), |r, (label, m)| {
            r.push(crate::components::button(look, crate::ButtonKind::Secondary, label, m))
        });
        text = text.push(container(buttons).padding(iced::Padding { top: space::XS, ..Default::default() }));
    }
    row![container(n.icon).width(NOTIFICATION_ICON).height(NOTIFICATION_ICON), text.width(Length::Fill)]
        .spacing(space::SM)
        .into()
}

/// A notification popup: a regular-glass card at the top right of the screen.
pub fn notification_popup<'a, M: 'a>(look: Look, content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    container(content)
        .padding(space::MD)
        .width(NOTIFICATION_WIDTH)
        .clip(true)
        .style(glass_style(look.theme, Material::Regular, radius::LG))
}

/// A notification in the Notifications menu; pressing it opens it.
pub fn notification_entry<'a, M: Clone + 'a>(look: Look, content: impl Into<Element<'a, M>>, on_press: M) -> Button<'a, M> {
    let mode = look.theme;
    btn::Button::new(content)
        .width(Length::Fill)
        .padding(space::SM)
        .on_press(on_press)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            btn::Style {
                background: Some(Background::Color(if hovered { p.control_hover } else { Color::TRANSPARENT })),
                text_color: p.text.primary,
                border: border::rounded(radius::concentric(radius::LG, space::SM)),
                ..btn::Style::default()
            }
        })
}

/// A fact in a status menu or About panel: its label small, its value under
/// it (wraps when long).
pub fn status_fact<'a, M: 'a>(look: Look, label: &'a str, value: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    let p = look.theme.palette();
    container(column![styled(label, type_scale::CAPTION).color(p.text.on_glass), styled(value, type_scale::FOOTNOTE).color(p.text.primary)])
        .padding([2.0, space::SM])
        .into()
}

/// Size of a calendar day cell, in desk px.
const DAY: f32 = 32.0;

/// A month for the clock's menu: the month name with back and forward
/// buttons, weekday initials, and the days in weeks (`None` pads the first
/// and last week). `today` is ringed in ember when this month holds it.
pub fn calendar<'a, M: Clone + 'a>(
    look: Look,
    title: String,
    weekdays: [&'a str; 7],
    weeks: Vec<[Option<u32>; 7]>,
    today: Option<u32>,
    on_back: M,
    on_forward: M,
) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let mut font = type_scale::LABEL.font();
    font.weight = iced::font::Weight::Semibold;
    let arrow = |glyph: Icon, msg: M| {
        btn::Button::new(container(icon(glyph, Weight::Bold, 14.0, p.text.primary)).center(Length::Fill))
            .width(28)
            .height(28)
            .padding(0)
            .on_press(msg)
            .style(move |_theme, status| {
                let p = mode.palette();
                let hovered = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
                btn::Style {
                    background: Some(Background::Color(if hovered { p.control_hover } else { Color::TRANSPARENT })),
                    border: border::rounded(14),
                    ..btn::Style::default()
                }
            })
    };
    let header = row![
        styled(title, type_scale::LABEL).font(font),
        Space::new().width(Length::Fill),
        arrow(Icon::ChevronLeft, on_back),
        arrow(Icon::ChevronRight, on_forward),
    ]
    .align_y(Alignment::Center);

    let cell = |content: Element<'a, M>| container(content).center_x(DAY).center_y(DAY);
    let mut grid = column![row(weekdays.iter().map(|d| cell(styled(*d, type_scale::CAPTION).color(p.text.on_glass).into()).into()))].spacing(2);
    for week in weeks {
        grid = grid.push(row(week.iter().map(|day| match day {
            None => cell(Space::new().into()).into(),
            Some(d) if Some(*d) == today => container(styled(d.to_string(), type_scale::FOOTNOTE).color(p.accent.on_fill))
                .center_x(DAY)
                .center_y(DAY)
                .style(move |_theme| iced::widget::container::Style {
                    background: Some(Background::Color(mode.palette().accent.fill)),
                    border: border::rounded(DAY / 2.0),
                    ..iced::widget::container::Style::default()
                })
                .into(),
            Some(d) => cell(styled(d.to_string(), type_scale::FOOTNOTE).color(p.text.primary).into()).into(),
        })));
    }
    container(column![header, grid].spacing(space::XS)).padding([space::XS, space::SM]).into()
}
