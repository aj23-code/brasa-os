//! brasa-calculator: Brasa's calculator ("Calculator"), in Kindling's look.
//!
//! Basic: digits, + − × ÷, percent, ±, clear and backspace. Scientific adds
//! brackets, powers, roots, factorial, sin cos tan (degrees or radians), ln,
//! log, π and e, in extra columns on the left. The calculator opens in the
//! mode it was last in, at that mode's size (it doesn't resize itself: a
//! window resized by its own app is drawn stretched until it redraws at the
//! new size, an iced/winit problem on Wayland). The answer
//! shows large, the sum above it; while typing, the answer so far shows
//! there. History lists earlier answers; click one to use it again.
//!
//! Keyboard: digits and . , + - * / ^ % ( ) !, letters for functions (sin,
//! sqrt, pi, ans), Enter or = for the answer, Backspace, Escape to clear,
//! Ctrl+C copies the answer, Ctrl+V pastes a sum.

mod engine;

use engine::Angle;
use iced::keyboard::{self, key::Named, Key};
use iced::widget::{button, column, container, row, scrollable, Space};
use iced::{window, Alignment, Background, Border, Element, Font, Length, Size, Subscription, Task, Theme};
use kindling::components::{self as k, ButtonKind};
use kindling::metrics::text as type_scale;
use kindling::metrics::{DISPLAY_FAMILY, UI_FAMILY};
use kindling::{radius, space, styled, Icon, Look, Mode, SizeMode};

const BASIC: Size = Size::new(340.0, 540.0);
const SCIENTIFIC: Size = Size::new(600.0, 540.0);
/// History entries kept (this session only).
const HISTORY: usize = 50;

fn main() -> iced::Result {
    let size = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
    };
    let scientific = mode_file().and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|m| m.trim() == "scientific");
    let mut app = iced::application(
        move || {
            let follow = kindling::appearance::Follow::new();
            let calc = Calc {
                look: Look::new(follow.current().mode, size),
                follow,
                input: String::new(),
                answer: None,
                ans: 0.0,
                scientific,
                angle: Angle::Degrees,
                history: Vec::new(),
                show_history: false,
                copied: false,
            };
            (calc, Task::none())
        },
        update,
        view,
    )
    .title(|_: &Calc| "Calculator".to_string())
    .subscription(subscription)
    .theme(|c: &Calc| if c.look.theme == Mode::Light { Theme::Light } else { Theme::Dark })
    .window(window::Settings {
        size: if scientific { SCIENTIFIC } else { BASIC },
        min_size: Some(Size::new(300.0, 460.0)),
        platform_specific: window::settings::PlatformSpecific { application_id: "brasa-calculator".into(), ..Default::default() },
        ..Default::default()
    })
    .scale_factor(move |_: &Calc| size.scale())
    .default_font(Font::with_name(UI_FAMILY));
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            match std::fs::read(&path) {
                Ok(bytes) => app = app.font(bytes),
                Err(e) => eprintln!("brasa-calculator: could not read font {path}: {e}"),
            }
        }
    }
    app.run()
}

struct Calc {
    look: Look,
    follow: kindling::appearance::Follow,
    /// The sum being typed, as shown (× ÷ − π √ ²), without spaces.
    input: String,
    /// Set by =: the answer (or why there isn't one) for `input`. Typing on
    /// starts a new sum, or carries the answer on with an operator.
    answer: Option<Result<f64, String>>,
    /// The last answer (`ans`).
    ans: f64,
    scientific: bool,
    angle: Angle,
    /// (sum, answer), newest first.
    history: Vec<(String, f64)>,
    show_history: bool,
    /// "Copied" shows after Ctrl+C until the next key.
    copied: bool,
}

/// What a key puts in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum K {
    Digit(char),
    Dot,
    /// + − × ÷ ^
    Op(char),
    Percent,
    Open,
    Close,
    Factorial,
    Square,
    Inverse,
    /// sin( cos( … √(
    Func(&'static str),
    /// π e
    Const(char),
    Sign,
    Clear,
    Back,
    Equals,
}

#[derive(Clone, Debug)]
enum Message {
    Key(K),
    /// Letters typed (function names).
    Letter(char),
    Scientific(bool),
    Angle,
    ToggleHistory,
    Recall(usize),
    ClearHistory,
    Copy,
    Paste,
    Pasted(Option<String>),
    Tick,
}

fn update(c: &mut Calc, message: Message) -> Task<Message> {
    // "Copied" stays until the next thing done (the look check doesn't count).
    if !matches!(message, Message::Tick) {
        c.copied = false;
    }
    match message {
        Message::Key(key) => c.press(key),
        Message::Letter(l) => {
            c.carry_on(false);
            c.input.push(l);
        }
        Message::Scientific(on) => {
            c.scientific = on;
            // Remembered for next time, when the window opens at its size.
            if let Some(f) = mode_file() {
                let _ = std::fs::create_dir_all(f.parent().unwrap());
                let _ = std::fs::write(f, if on { "scientific\n" } else { "basic\n" });
            }
        }
        Message::Angle => {
            c.angle = if c.angle == Angle::Degrees { Angle::Radians } else { Angle::Degrees };
        }
        Message::ToggleHistory => c.show_history = !c.show_history,
        Message::Recall(i) => {
            if let Some(&(_, v)) = c.history.get(i) {
                let number = engine::plain(v).replace('-', "−");
                // After an operator it joins the sum; otherwise it starts one.
                let joins = !c.input.is_empty() && c.answer.is_none() && c.input.ends_with(['+', '−', '×', '÷', '^', '(']);
                if !joins {
                    c.input.clear();
                }
                c.answer = None;
                c.input.push_str(&number);
                c.show_history = false;
            }
        }
        Message::ClearHistory => c.history.clear(),
        Message::Copy => {
            let v = match &c.answer {
                Some(Ok(v)) => Some(*v),
                _ => engine::evaluate(&c.input, c.angle, c.ans).ok(),
            };
            if let Some(v) = v {
                c.copied = true;
                return iced::clipboard::write(engine::plain(v));
            }
        }
        Message::Paste => return iced::clipboard::read().map(Message::Pasted),
        Message::Pasted(Some(t)) => {
            let t: String = t.trim().chars().filter(|ch| !ch.is_whitespace()).collect();
            if !t.is_empty() && t.len() < 200 {
                c.carry_on(t.starts_with(['+', '-', '−', '*', '×', '/', '÷', '^']));
                c.input.push_str(&t.replace('-', "−").replace('*', "×").replace('/', "÷"));
            }
        }
        Message::Pasted(None) => {}
        Message::Tick => {
            if let Some(look) = c.follow.changed() {
                c.look.theme = look.mode;
            }
        }
    }
    Task::none()
}

impl Calc {
    /// Before adding to the sum after an answer: carry the answer on
    /// (operators) or start afresh (anything else). After a problem, the
    /// sum stays to be fixed.
    fn carry_on(&mut self, operator: bool) {
        match self.answer.take() {
            Some(Ok(v)) if operator => self.input = engine::plain(v).replace('-', "−"),
            Some(Ok(_)) => self.input.clear(),
            _ => {}
        }
    }

    fn press(&mut self, key: K) {
        match key {
            K::Clear => {
                self.input.clear();
                self.answer = None;
            }
            K::Back => {
                if self.answer.take().is_some_and(|a| a.is_ok()) {
                    self.input.clear();
                    return;
                }
                if self.input.ends_with('(') {
                    // A function goes as one: "sin(".
                    self.input.pop();
                    while self.input.ends_with(|ch: char| ch.is_ascii_alphabetic() || ch == '√') {
                        self.input.pop();
                    }
                } else {
                    self.input.pop();
                }
            }
            K::Equals => {
                if self.input.is_empty() || self.answer.is_some() {
                    return;
                }
                match engine::evaluate(&self.input, self.angle, self.ans) {
                    Ok(v) => {
                        self.ans = v;
                        self.history.insert(0, (pretty(&self.input), v));
                        self.history.truncate(HISTORY);
                        self.answer = Some(Ok(v));
                    }
                    Err(e) if e.is_empty() => {}
                    Err(e) => self.answer = Some(Err(e)),
                }
            }
            K::Digit(d) => {
                self.carry_on(false);
                // A lone 0 is replaced, not followed: "07" → "7".
                if current_number(&self.input) == "0" {
                    self.input.pop();
                }
                self.input.push(d);
            }
            K::Dot => {
                self.carry_on(false);
                let n = current_number(&self.input);
                if n.contains('.') {
                    return;
                }
                if n.is_empty() {
                    self.input.push('0');
                }
                self.input.push('.');
            }
            K::Op(op) => {
                self.carry_on(true);
                let last = self.input.chars().last();
                match last {
                    // A minus can start a sum or follow × ÷ ^ ( as a sign.
                    None | Some('(') if op == '−' => self.input.push(op),
                    None | Some('(') => {}
                    Some('+' | '−' | '×' | '÷' | '^') => {
                        if op == '−' && last != Some('−') && last != Some('+') {
                            self.input.push(op);
                        } else {
                            // Another operator replaces the last one.
                            self.input.pop();
                            if !self.input.is_empty() {
                                self.input.push(op);
                            }
                        }
                    }
                    _ => self.input.push(op),
                }
            }
            K::Percent | K::Factorial | K::Square | K::Close => {
                self.carry_on(true);
                if self.input.is_empty() {
                    return;
                }
                self.input.push(match key {
                    K::Percent => '%',
                    K::Factorial => '!',
                    K::Square => '²',
                    _ => ')',
                });
            }
            K::Inverse => {
                self.carry_on(true);
                if !self.input.is_empty() {
                    self.input = format!("1÷({})", self.input);
                }
            }
            K::Open => {
                self.carry_on(false);
                self.input.push('(');
            }
            K::Func(f) => {
                self.carry_on(false);
                self.input.push_str(f);
            }
            K::Const(ch) => {
                self.carry_on(false);
                self.input.push(ch);
            }
            K::Sign => {
                if let Some(Ok(v)) = self.answer.take() {
                    self.input = engine::plain(-v).replace('-', "−");
                    return;
                }
                let n = current_number(&self.input).len();
                let at = self.input.len() - n;
                let before = self.input[..at].chars().last();
                let before2 = self.input[..at].chars().rev().nth(1);
                // Drop a sign already there, else add one.
                if before == Some('−') && matches!(before2, None | Some('+' | '−' | '×' | '÷' | '^' | '(')) {
                    self.input.remove(at - '−'.len_utf8());
                } else {
                    self.input.insert(at, '−');
                }
            }
        }
    }

    /// The small line above: the sum when answered, else the answer so far.
    fn above(&self) -> String {
        match &self.answer {
            Some(_) => format!("{} =", pretty(&self.input)),
            None => {
                let has_op = self.input.chars().skip(1).any(|ch| "+−×÷^%!²(√".contains(ch) || ch.is_ascii_alphabetic());
                match engine::evaluate(&self.input, self.angle, self.ans) {
                    Ok(v) if has_op => format!("= {}", engine::format(v)),
                    _ => String::new(),
                }
            }
        }
    }
}

/// Where the last mode is kept: `$XDG_STATE_HOME/brasa/calculator`.
fn mode_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))?;
    Some(base.join("brasa/calculator"))
}

/// The digits (and point) at the end of the sum.
fn current_number(input: &str) -> &str {
    let start = input.rfind(|ch: char| !(ch.is_ascii_digit() || ch == '.')).map(|i| i + input[i..].chars().next().unwrap().len_utf8()).unwrap_or(0);
    &input[start..]
}

/// The sum with spaces around + − × ÷ (not around a minus sign), and
/// typed names as their symbols (sqrt √, pi π).
fn pretty(input: &str) -> String {
    let input = &input.replace("sqrt", "√").replace("pi", "π");
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for ch in input.chars() {
        let binary = matches!(ch, '+' | '×' | '÷') || (ch == '−' && prev.is_some_and(|p| p.is_ascii_digit() || matches!(p, ')' | 'π' | 'e' | '!' | '%' | '²' | '.')));
        if binary {
            out.push(' ');
            out.push(ch);
            out.push(' ');
        } else {
            out.push(ch);
        }
        prev = Some(ch);
    }
    out
}

fn subscription(_: &Calc) -> Subscription<Message> {
    let keys = keyboard::listen().filter_map(|event| {
        let keyboard::Event::KeyPressed { key, modifiers, text, .. } = event else { return None };
        if modifiers.alt() || modifiers.logo() {
            return None;
        }
        if modifiers.control() {
            return match key.as_ref() {
                Key::Character("c") => Some(Message::Copy),
                Key::Character("v") => Some(Message::Paste),
                _ => None,
            };
        }
        match key.as_ref() {
            Key::Named(Named::Enter) => return Some(Message::Key(K::Equals)),
            Key::Named(Named::Backspace) => return Some(Message::Key(K::Back)),
            Key::Named(Named::Escape | Named::Delete) => return Some(Message::Key(K::Clear)),
            _ => {}
        }
        // What the key typed, so shifted keys (*, (, %) work on any layout.
        let ch = text.and_then(|t| t.chars().next())?;
        Some(Message::Key(match ch {
            '0'..='9' => K::Digit(ch),
            '.' | ',' => K::Dot,
            '+' => K::Op('+'),
            '-' => K::Op('−'),
            '*' | 'x' | 'X' => K::Op('×'),
            '/' => K::Op('÷'),
            '^' => K::Op('^'),
            '%' => K::Percent,
            '(' => K::Open,
            ')' => K::Close,
            '!' => K::Factorial,
            '=' => K::Equals,
            c if c.is_ascii_alphabetic() => return Some(Message::Letter(c.to_ascii_lowercase())),
            _ => return None,
        }))
    });
    let look = iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Tick);
    Subscription::batch([keys, look])
}

/// How a key looks.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Digits: the softer tint.
    Digit,
    /// Operators and functions: the full control tint.
    Op,
    /// =: the accent.
    Equals,
}

fn key<'a>(look: Look, label: Element<'a, Message>, message: Message, kind: Kind) -> Element<'a, Message> {
    let mode = look.theme;
    button(container(label).center(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(0)
        .on_press(message)
        .style(move |_, status| {
            let p = mode.palette();
            let (bg, fg, _) = match kind {
                Kind::Equals => k::button_colors(mode, ButtonKind::Primary, status),
                Kind::Digit => k::button_colors(mode, ButtonKind::Secondary, status),
                Kind::Op => {
                    let bg = match status {
                        button::Status::Pressed => p.control_pressed,
                        button::Status::Hovered => p.control_hover,
                        _ => p.control,
                    };
                    (bg, p.text.primary, iced::Color::TRANSPARENT)
                }
            };
            button::Style { background: Some(Background::Color(bg)), text_color: fg, border: Border { radius: radius::LG.into(), ..Border::default() }, ..button::Style::default() }
        })
        .into()
}

fn label<'a>(words: &'a str) -> Element<'a, Message> {
    styled(words, type_scale::TITLE_3).font(Font { family: iced::font::Family::Name(DISPLAY_FAMILY), weight: iced::font::Weight::Medium, ..Font::DEFAULT }).into()
}

fn small<'a>(words: &'a str) -> Element<'a, Message> {
    styled(words, type_scale::LABEL).into()
}

fn glyph<'a>(look: Look, g: Icon) -> Element<'a, Message> {
    kindling::icon(g, kindling::icons::Weight::Regular, kindling::icons::size::MD, look.theme.palette().text.primary).into()
}

fn grid<'a>(rows: Vec<Vec<Element<'a, Message>>>) -> Element<'a, Message> {
    rows.into_iter()
        .fold(column![].spacing(space::SM), |col, keys| col.push(keys.into_iter().fold(row![].spacing(space::SM), |r, k| r.push(k)).height(Length::Fill)))
        .height(Length::Fill)
        .into()
}

fn basic_pad(look: Look) -> Element<'static, Message> {
    let d = |ch: char| -> Element<'static, Message> {
        let s: &'static str = match ch {
            '0' => "0",
            '1' => "1",
            '2' => "2",
            '3' => "3",
            '4' => "4",
            '5' => "5",
            '6' => "6",
            '7' => "7",
            '8' => "8",
            _ => "9",
        };
        key(look, label(s), Message::Key(K::Digit(ch)), Kind::Digit)
    };
    let op = |s: &'static str, k: K| key(look, label(s), Message::Key(k), Kind::Op);
    grid(vec![
        vec![op("C", K::Clear), key(look, glyph(look, Icon::Backspace), Message::Key(K::Back), Kind::Op), op("%", K::Percent), op("÷", K::Op('÷'))],
        vec![d('7'), d('8'), d('9'), op("×", K::Op('×'))],
        vec![d('4'), d('5'), d('6'), op("−", K::Op('−'))],
        vec![d('1'), d('2'), d('3'), op("+", K::Op('+'))],
        vec![key(look, label("±"), Message::Key(K::Sign), Kind::Digit), d('0'), key(look, label("."), Message::Key(K::Dot), Kind::Digit), key(look, label("="), Message::Key(K::Equals), Kind::Equals)],
    ])
}

fn scientific_pad(look: Look, angle: Angle) -> Element<'static, Message> {
    let f = |s: &'static str, k: K| key(look, small(s), Message::Key(k), Kind::Op);
    let angle_label = if angle == Angle::Degrees { "deg" } else { "rad" };
    grid(vec![
        vec![key(look, small(angle_label), Message::Angle, Kind::Op), f("(", K::Open), f(")", K::Close)],
        vec![f("sin", K::Func("sin(")), f("cos", K::Func("cos(")), f("tan", K::Func("tan("))],
        vec![f("ln", K::Func("ln(")), f("log", K::Func("log(")), f("√", K::Func("√("))],
        vec![f("x²", K::Square), f("xʸ", K::Op('^')), f("x!", K::Factorial)],
        vec![f("π", K::Const('π')), f("e", K::Const('e')), f("1/x", K::Inverse)],
    ])
}

fn history_list(c: &Calc) -> Element<'_, Message> {
    let look = c.look;
    let p = look.theme.palette();
    if c.history.is_empty() {
        return container(styled("No answers yet", type_scale::BODY).color(p.text.secondary)).center(Length::Fill).into();
    }
    let mode = look.theme;
    let items = c.history.iter().enumerate().fold(column![].spacing(space::XS), |col, (i, (sum, v))| {
        let entry = column![
            styled(sum.as_str(), type_scale::FOOTNOTE).color(p.text.secondary),
            styled(engine::format(*v), type_scale::TITLE_3).font(Font { family: iced::font::Family::Name(DISPLAY_FAMILY), weight: iced::font::Weight::Medium, ..Font::DEFAULT }),
        ]
        .align_x(Alignment::End)
        .width(Length::Fill);
        col.push(button(entry).width(Length::Fill).padding([space::SM, space::MD]).on_press(Message::Recall(i)).style(k::button_style(mode, ButtonKind::Ghost)))
    });
    column![
        scrollable(items).height(Length::Fill),
        row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Ghost, "Clear history", Message::ClearHistory)],
    ]
    .spacing(space::SM)
    .into()
}

fn view(c: &Calc) -> Element<'_, Message> {
    let look = c.look;
    let p = look.theme.palette();

    let mut history_button = k::icon_button(look, ButtonKind::Ghost, Icon::History, Message::ToggleHistory);
    if c.show_history {
        history_button = history_button.style(k::button_style(look.theme, ButtonKind::Secondary));
    }
    let top = row![
        k::segmented(look, &["Basic", "Scientific"], c.scientific as usize, |i| Message::Scientific(i == 1)),
        Space::new().width(Length::Fill),
        history_button,
    ]
    .align_y(Alignment::Center);

    // The big line: the answer, the sum being typed, or 0.
    let (big, problem) = match &c.answer {
        Some(Ok(v)) => (engine::format(*v), false),
        Some(Err(e)) => (e.clone(), true),
        None if c.input.is_empty() => ("0".to_string(), false),
        None => (pretty(&c.input), false),
    };
    let chars = big.chars().count();
    let style = if problem {
        type_scale::TITLE_2
    } else if chars <= 10 {
        type_scale::DISPLAY
    } else if chars <= 16 {
        type_scale::TITLE_1
    } else {
        type_scale::TITLE_2
    };
    let big_text = styled(big, style)
        .font(Font { family: iced::font::Family::Name(DISPLAY_FAMILY), weight: iced::font::Weight::Medium, ..Font::DEFAULT })
        .color(if problem { p.status.danger } else { p.text.primary });
    let mut small_line = c.above();
    if c.copied {
        small_line = "Copied".into();
    }
    let mut corner = row![].spacing(space::SM);
    if c.scientific {
        corner = corner.push(styled(if c.angle == Angle::Degrees { "DEG" } else { "RAD" }, type_scale::CAPTION).color(p.text.muted));
    }
    let display = column![
        row![corner, Space::new().width(Length::Fill), styled(small_line, type_scale::BODY).color(p.text.secondary)].align_y(Alignment::Center),
        container(big_text).width(Length::Fill).align_right(Length::Fill),
    ]
    .spacing(space::XS)
    .padding([space::SM, space::XS]);

    let body: Element<'_, Message> = if c.show_history {
        history_list(c)
    } else if c.scientific {
        row![container(scientific_pad(look, c.angle)).width(Length::FillPortion(3)), container(basic_pad(look)).width(Length::FillPortion(4))]
            .spacing(space::MD)
            .into()
    } else {
        basic_pad(look)
    };

    let bg = p.surface[0];
    let fg = p.text.primary;
    container(column![top, display, container(body).height(Length::Fill)].spacing(space::MD))
        .padding(space::LG)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style { background: Some(Background::Color(bg)), text_color: Some(fg), ..container::Style::default() })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc() -> Calc {
        Calc {
            look: Look::new(Mode::Dark, SizeMode::Desk),
            follow: kindling::appearance::Follow::new(),
            input: String::new(),
            answer: None,
            ans: 0.0,
            scientific: false,
            angle: Angle::Degrees,
            history: Vec::new(),
            show_history: false,
            copied: false,
        }
    }

    fn keys(c: &mut Calc, ks: &[K]) {
        for &k in ks {
            c.press(k);
        }
    }

    #[test]
    fn typing_a_sum() {
        let mut c = calc();
        keys(&mut c, &[K::Digit('0'), K::Digit('7'), K::Op('+'), K::Op('×'), K::Digit('3'), K::Dot, K::Dot, K::Digit('5')]);
        assert_eq!(c.input, "7×3.5");
        assert_eq!(pretty(&c.input), "7 × 3.5");
        assert_eq!(c.above(), "= 24.5");
        c.press(K::Equals);
        assert_eq!(c.answer, Some(Ok(24.5)));
        assert_eq!(c.history[0].0, "7 × 3.5");
        // An operator carries the answer on; a digit starts afresh.
        keys(&mut c, &[K::Op('÷'), K::Digit('2'), K::Equals]);
        assert_eq!(c.answer, Some(Ok(12.25)));
        c.press(K::Digit('4'));
        assert_eq!(c.input, "4");
    }

    #[test]
    fn signs_and_minus() {
        let mut c = calc();
        keys(&mut c, &[K::Op('−'), K::Digit('2'), K::Op('×'), K::Op('−'), K::Digit('3')]);
        assert_eq!(c.input, "−2×−3");
        assert_eq!(pretty(&c.input), "−2 × −3");
        keys(&mut c, &[K::Sign]);
        assert_eq!(c.input, "−2×3");
        keys(&mut c, &[K::Sign, K::Equals]);
        assert_eq!(c.answer, Some(Ok(6.0)));
        c.press(K::Sign);
        assert_eq!(c.input, "−6");
    }

    #[test]
    fn functions_and_backspace() {
        let mut c = calc();
        keys(&mut c, &[K::Func("sin("), K::Digit('3'), K::Digit('0'), K::Close, K::Equals]);
        assert_eq!(c.answer, Some(Ok(0.5)));
        let mut c = calc();
        keys(&mut c, &[K::Digit('2'), K::Op('×'), K::Func("√("), K::Back]);
        assert_eq!(c.input, "2×");
        keys(&mut c, &[K::Digit('1'), K::Op('÷'), K::Digit('0'), K::Equals]);
        assert_eq!(c.answer, Some(Err("Can't divide by zero".into())));
        // After a problem the sum stays to be fixed.
        keys(&mut c, &[K::Back, K::Digit('4'), K::Equals]);
        assert_eq!(c.input, "2×1÷4");
        assert_eq!(c.answer, Some(Ok(0.5)));
    }
}
