//! Printers: the printers added to this computer (status, default, test
//! page, resume, remove), what is waiting to print (cancel), and adding a
//! printer, found on the network or plugged in, or by its address. Through
//! CUPS (services::printers); printers are added driverless. Adding,
//! removing and resuming may ask for an administrator's password.

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Icon, Look};
use services::printers::{self, Found, Job, Printer, State};

use crate::ui;

#[derive(Clone, Debug)]
pub enum Message {
    /// Read the printers and jobs again (every few seconds while shown).
    Refresh,
    Loaded(Vec<Printer>, Vec<Job>),
    Open(String),
    MakeDefault(String),
    TestPage(String),
    Resume(String),
    Remove(String),
    Cancel(String),
    Look,
    Found(Vec<Found>),
    Add(String, String),
    Address(String),
    AddAddress,
    /// An action finished: what to say when it worked, or why it didn't.
    Done(Result<String, String>),
}

#[derive(Default)]
pub struct Page {
    printers: Vec<Printer>,
    jobs: Vec<Job>,
    open: Option<String>,
    looking: bool,
    found: Option<Vec<Found>>,
    address: String,
    busy: bool,
    said: Option<Result<String, String>>,
}

fn done<T>(ok: impl Into<String>) -> impl FnOnce(Result<T, String>) -> Message {
    let ok = ok.into();
    move |r| Message::Done(r.map(|_| ok))
}

impl Page {
    pub fn load(&self) -> Task<Message> {
        Task::perform(async { (printers::printers().await, printers::jobs().await) }, |(p, j)| Message::Loaded(p, j))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => return self.load(),
            Message::Loaded(p, j) => {
                self.printers = p;
                self.jobs = j;
            }
            Message::Open(q) => self.open = if self.open.as_deref() == Some(q.as_str()) { None } else { Some(q) },
            Message::MakeDefault(q) => return self.act(printers::make_default(q), done("")),
            Message::TestPage(q) => return self.act(printers::test_page(q), done("Test page sent.")),
            Message::Resume(q) => return self.act(printers::resume(q), done("")),
            Message::Remove(q) => {
                self.open = None;
                return self.act(printers::remove(q), done(""));
            }
            Message::Cancel(id) => return self.act(printers::cancel(id), done("")),
            Message::Look => {
                self.looking = true;
                self.said = None;
                return Task::perform(printers::find(), Message::Found);
            }
            Message::Found(f) => {
                self.looking = false;
                self.found = Some(f);
            }
            Message::Add(uri, name) => {
                let said = format!("{name} added.");
                return self.act(printers::add(uri, name), done(said));
            }
            Message::Address(a) => self.address = a,
            Message::AddAddress => {
                let Some(uri) = printers::address_uri(&self.address) else {
                    self.said = Some(Err("Type the printer's address, like 192.168.1.20 or printer.local.".into()));
                    return Task::none();
                };
                let name = self.address.trim().split("://").last().unwrap_or("").split('/').next().unwrap_or("Printer").to_string();
                return self.act(printers::add_by_address(uri, name), |r| Message::Done(r.map(|model| format!("{model} added."))));
            }
            Message::Done(r) => {
                self.busy = false;
                if r.is_ok() && !self.address.is_empty() {
                    self.address.clear();
                }
                self.said = match r {
                    Ok(s) if s.is_empty() => None,
                    other => Some(other),
                };
                return self.load();
            }
        }
        Task::none()
    }

    fn act<T: Send + 'static>(
        &mut self,
        work: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
        then: impl FnOnce(Result<T, String>) -> Message + Send + 'static,
    ) -> Task<Message> {
        if self.busy {
            return Task::none();
        }
        self.busy = true;
        self.said = None;
        Task::perform(work, then)
    }

    fn button<'a>(&self, look: Look, kind: ButtonKind, label: &'a str, m: Message) -> Element<'a, Message> {
        let b = k::button(look, kind, label, m);
        if self.busy { b.on_press_maybe(None).into() } else { b.into() }
    }

    fn printers_card(&self, look: Look) -> Element<'_, Message> {
        let mut card = column![ui::heading("Printers")].spacing(space::SM);
        if self.printers.is_empty() {
            card = card.push(ui::note(look, "No printers added yet. Printers on your network often show up in apps' print dialogs by themselves; add one below to keep it."));
        }
        for p in &self.printers {
            let state = match &p.state {
                State::Idle => "Ready".to_string(),
                State::Printing => "Printing".to_string(),
                State::Stopped(why) if why.is_empty() => "Stopped".to_string(),
                State::Stopped(why) => format!("Stopped: {why}"),
            };
            let waiting = self.jobs.iter().filter(|j| j.queue == p.queue).count();
            let mut detail = if p.default { format!("Default · {state}") } else { state };
            if waiting > 0 {
                detail.push_str(&format!(" · {waiting} waiting"));
            }
            let open = self.open.as_deref() == Some(p.queue.as_str());
            card = card.push(ui::list_item(look, Some(Icon::Printer), p.name.clone(), Some(detail), None, open, Some(Message::Open(p.queue.clone()))));
            if open {
                let mut actions = row![].spacing(space::SM).align_y(Alignment::Center);
                if matches!(p.state, State::Stopped(_)) {
                    actions = actions.push(self.button(look, ButtonKind::Primary, "Resume", Message::Resume(p.queue.clone())));
                }
                if !p.default {
                    actions = actions.push(self.button(look, ButtonKind::Secondary, "Make default", Message::MakeDefault(p.queue.clone())));
                }
                actions = actions
                    .push(self.button(look, ButtonKind::Secondary, "Print test page", Message::TestPage(p.queue.clone())))
                    .push(Space::new().width(Length::Fill))
                    .push(self.button(look, ButtonKind::Destructive, "Remove", Message::Remove(p.queue.clone())));
                card = card.push(iced::widget::container(actions).padding([0.0, space::MD]));
            }
        }
        ui::card(look, card).into()
    }

    fn queue_card(&self, look: Look) -> Option<Element<'_, Message>> {
        if self.jobs.is_empty() {
            return None;
        }
        let mut card = column![ui::heading("Waiting to print")].spacing(space::SM);
        for j in &self.jobs {
            let printer = self.printers.iter().find(|p| p.queue == j.queue).map(|p| p.name.clone()).unwrap_or_else(|| j.queue.clone());
            let title = if j.title.is_empty() { "Untitled".to_string() } else { j.title.clone() };
            let cancel = self.button(look, ButtonKind::Secondary, "Cancel", Message::Cancel(j.id.clone()));
            card = card.push(ui::list_item(look, None, title, Some(format!("{printer} · {} · {}", j.owner, j.size)), Some(cancel), false, None));
        }
        Some(ui::card(look, card).into())
    }

    fn add_card(&self, look: Look) -> Element<'_, Message> {
        let look_label = if self.looking { "Looking…" } else if self.found.is_some() { "Look again" } else { "Look for printers" };
        let mut look_button = k::button(look, ButtonKind::Secondary, look_label, Message::Look);
        if self.looking || self.busy {
            look_button = look_button.on_press_maybe(None);
        }
        let mut card = column![
            row![ui::heading("Add a printer"), Space::new().width(Length::Fill), look_button].align_y(Alignment::Center),
        ]
        .spacing(space::SM);
        if let Some(found) = &self.found {
            let new: Vec<&Found> = found.iter().filter(|f| !self.printers.iter().any(|p| p.name == f.name)).collect();
            if new.is_empty() {
                card = card.push(ui::note(look, "No other printers found. Check that the printer is on and on the same network, or type its address."));
            }
            for f in new {
                let add = self.button(look, ButtonKind::Primary, "Add", Message::Add(f.uri.clone(), f.name.clone()));
                card = card.push(ui::list_item(look, Some(Icon::Printer), f.name.clone(), Some(f.kind.clone()), Some(add), false, None));
            }
        }
        let field = k::field(look, "Or type its address, like 192.168.1.20", &self.address, Message::Address).on_submit(Message::AddAddress);
        card = card.push(row![field, self.button(look, ButtonKind::Secondary, "Add", Message::AddAddress)].spacing(space::SM).align_y(Alignment::Center));
        ui::card(look, card).into()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let mut page = column![ui::title("Printers"), self.printers_card(look)].spacing(space::LG);
        if let Some(q) = self.queue_card(look) {
            page = page.push(q);
        }
        page = page.push(self.add_card(look));
        match &self.said {
            Some(Ok(s)) => page = page.push(ui::note(look, s.as_str())),
            Some(Err(e)) => page = page.push(ui::problem(look, e.as_str())),
            None => {}
        }
        page = page.push(ui::note(look, "Printers are added without drivers (driverless printing), which nearly every printer made since about 2015 supports. Adding or removing one may ask for an administrator's password."));
        page.into()
    }
}
