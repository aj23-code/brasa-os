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
