//! Pieces every page uses: the page title, cards and setting rows.

use iced::widget::{container, row, text, Container, Space};
use iced::{Alignment, Background, Element, Length};
use kindling::metrics::text as type_scale;
use kindling::{radius, space, styled, Look};

/// A page's title.
pub fn title<'a, M: 'a>(words: &'a str) -> Element<'a, M> {
    styled(words, type_scale::TITLE_2).into()
}

/// A group's heading inside a card.
pub fn heading<'a, M: 'a>(words: &'a str) -> Element<'a, M> {
    styled(words, type_scale::HEADLINE).into()
}

/// A group of settings on the card surface (tint only, no outline).
pub fn card<'a, M: 'a>(look: Look, content: impl Into<Element<'a, M>>) -> Container<'a, M> {
    let mode = look.theme;
    container(content).width(Length::Fill).padding(space::LG).style(move |_| {
        let p = mode.palette();
        container::Style {
            background: Some(Background::Color(p.surface[1])),
            text_color: Some(p.text.primary),
            border: iced::border::rounded(radius::LG),
            ..container::Style::default()
        }
    })
}

/// One setting: its name on the left, its control on the right.
pub fn setting<'a, M: 'a>(look: Look, name: impl text::IntoFragment<'a>, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    row![styled(name, type_scale::BODY), Space::new().width(Length::Fill), control.into()]
        .spacing(space::MD)
        .height(look.control())
        .align_y(Alignment::Center)
        .into()
}

/// A row in a list (a network, a device): an icon, a name with a line under
/// it, and something on the right. Clicking it opens it; open rows and
/// hovered ones take the control tint (no outlines).
pub fn list_item<'a, M: Clone + 'a>(
    look: Look,
    glyph: Option<kindling::Icon>,
    name: String,
    detail: Option<String>,
    trailing: Option<Element<'a, M>>,
    open: bool,
    on_press: Option<M>,
) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let mut content = row![].spacing(space::MD).align_y(Alignment::Center);
    if let Some(g) = glyph {
        content = content.push(kindling::icon(g, kindling::icons::Weight::Regular, kindling::icons::size::MD, p.text.primary));
    }
    let mut words = iced::widget::column![styled(name, type_scale::BODY)];
    if let Some(d) = detail {
        words = words.push(styled(d, type_scale::FOOTNOTE).color(p.text.secondary));
    }
    content = content.push(words).push(Space::new().width(Length::Fill));
    if let Some(t) = trailing {
        content = content.push(t);
    }
    let mut b = iced::widget::button(container(content).center_y(Length::Shrink))
        .width(Length::Fill)
        .padding([space::SM, space::MD])
        .style(move |_, status| {
            let p = mode.palette();
            let hot = open || matches!(status, iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed);
            iced::widget::button::Style {
                background: Some(Background::Color(if hot { p.control } else { iced::Color::TRANSPARENT })),
                text_color: p.text.primary,
                border: iced::border::rounded(radius::MD),
                ..iced::widget::button::Style::default()
            }
        });
    if let Some(m) = on_press {
        b = b.on_press(m);
    }
    b.into()
}

/// A label over a text field.
pub fn labelled<'a, M: 'a>(look: Look, label: &'a str, field: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let p = look.theme.palette();
    iced::widget::column![styled(label, type_scale::FOOTNOTE).color(p.text.secondary), field.into()].spacing(space::XS).into()
}

/// A line of small, secondary text.
pub fn note<'a, M: 'a>(look: Look, words: impl text::IntoFragment<'a>) -> Element<'a, M> {
    styled(words, type_scale::FOOTNOTE).color(look.theme.palette().text.secondary).into()
}

/// A line of text in the danger colour.
pub fn problem<'a, M: 'a>(look: Look, words: impl text::IntoFragment<'a>) -> Element<'a, M> {
    styled(words, type_scale::BODY).color(look.theme.palette().status.danger).into()
}

/// Name and value pairs, as in a connection's details.
pub fn facts<'a, M: 'a>(look: Look, pairs: Vec<(&'a str, String)>) -> Element<'a, M> {
    let p = look.theme.palette();
    pairs
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .fold(iced::widget::column![].spacing(space::XS), |c, (k, v)| {
            c.push(row![container(styled(k, type_scale::FOOTNOTE).color(p.text.secondary)).width(120), styled(v, type_scale::FOOTNOTE)].spacing(space::MD))
        })
        .into()
}
