//! Users: the people who use this computer. Everyone can change their own
//! name, picture and password; adding and removing accounts, making someone
//! an administrator, and changing other people's details need administrator
//! rights (polkit asks through Brasa's admin prompt). Through AccountsService
//! (`brasa_services::users`).
//!
//! The last administrator can't be removed or made standard, so someone can
//! always manage the computer.
//!
//! Changing your own password asks for the current one and gives the keyring
//! (saved passwords, oo7) the new one too, so it keeps opening at login. An
//! administrator setting someone else's password can't do that (the keyring
//! needs its old password): it stays as it was, and the keyring prompt asks
//! that person for the old password, or lets them start over.

use std::path::PathBuf;

use iced::widget::{column, container, image, row, Space};
use iced::{Alignment, Background, Element, Length, Task};
use kindling::components::{self as k};
use kindling::metrics::text as type_scale;
use kindling::{space, styled, ButtonKind, Look};
use services::users::{self, Account};

use crate::ui;

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Vec<Account>, String>),
    Select(u64),
    Name(String),
    Rename,
    ChoosePicture,
    Picked(Result<Option<PathBuf>, String>),
    Admin(usize),
    Current(String),
    Password(String),
    Again(String),
    SetPassword,
    AskRemove,
    Remove(bool),
    CancelRemove,
    OpenAdd,
    NewName(String),
    NewUser(String),
    NewAdmin(usize),
    Create,
    Done(Result<&'static str, String>),
}

#[derive(Default)]
pub struct Page {
    accounts: Vec<Account>,
    /// Pictures, read once per refresh. (AccountsService saves them without
    /// a file extension, which iced's path loader needs, so they are read as
    /// bytes and the format is guessed.)
    pictures: std::collections::HashMap<u64, image::Handle>,
    selected: Option<u64>,
    /// The name field for the selected account.
    name: String,
    /// Your current password, when changing your own.
    current: String,
    password: String,
    again: String,
    removing: bool,
    adding: bool,
    new_name: String,
    new_user: String,
    /// The user name was typed, not made from the name.
    new_user_typed: bool,
    new_admin: bool,
    busy: bool,
    note: Option<&'static str>,
    problem: Option<String>,
}

fn err(e: impl std::fmt::Display) -> String {
    // polkit's refusal reads like a programmer's message; say it plainly.
    let s = e.to_string();
    if s.contains("NotAuthorized") || s.contains("not authorized") || s.contains("PermissionDenied") {
        "That needs an administrator's password.".into()
    } else {
        s
    }
}

/// Runs a blocking call (PAM, oo7's socket) on its own thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

/// Your own password: check the current one (PAM, as the lock screen does),
/// change it, then give the keyring the new one.
async fn change_own(a: Account, old: String, new: String) -> Result<&'static str, String> {
    let (user, check) = (a.user_name.clone(), old.clone());
    match blocking(move || brasa_login::pam::authenticate("brasa-lock", &user, &check)).await {
        Some(Ok(())) => {}
        _ => return Err("Your current password isn't right.".into()),
    }
    users::set_password(a.clone(), new.clone()).await.map_err(err)?;
    let user = a.user_name;
    match blocking(move || services::keyring::change_password(&user, &old, &new)).await {
        Some(Ok(())) => Ok("Password changed, for your saved passwords too."),
        Some(Err(e)) => {
            eprintln!("brasa-settings: keyring: {e}");
            Ok("Password changed. Your saved passwords still open with the old one.")
        }
        None => Ok("Password changed. Your saved passwords still open with the old one."),
    }
}

impl Page {
    pub fn load(&self) -> Task<Message> {
        Task::perform(users::list(), |r| Message::Loaded(r.map_err(|e| format!("Accounts aren't available here: {e}"))))
    }

    fn account(&self) -> Option<&Account> {
        self.accounts.iter().find(|a| Some(a.uid) == self.selected)
    }

    fn admins(&self) -> usize {
        self.accounts.iter().filter(|a| a.admin).count()
    }

    fn act(&mut self, done: &'static str, f: impl std::future::Future<Output = Result<(), services::ZbusError>> + Send + 'static) -> Task<Message> {
        self.busy = true;
        self.problem = None;
        self.note = None;
        Task::perform(f, move |r| Message::Done(r.map(|_| done).map_err(err)))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(Ok(accounts)) => {
                self.pictures = accounts.iter().filter_map(|a| Some((a.uid, image::Handle::from_bytes(std::fs::read(a.icon.as_ref()?).ok()?)))).collect();
                self.accounts = accounts;
                if self.account().is_none() {
                    self.selected = self.accounts.first().map(|a| a.uid);
                }
                self.name = self.account().map(|a| a.name().to_string()).unwrap_or_default();
            }
            Message::Loaded(Err(e)) => self.problem = Some(e),
            Message::Select(uid) => {
                self.selected = Some(uid);
                self.adding = false;
                self.removing = false;
                self.current.clear();
                self.password.clear();
                self.again.clear();
                self.problem = None;
                self.note = None;
                self.name = self.account().map(|a| a.name().to_string()).unwrap_or_default();
            }
            Message::Name(n) => self.name = n,
            Message::Rename => {
                if let Some(a) = self.account().cloned() {
                    let name = self.name.trim().to_string();
                    return self.act("Name changed.", users::set_real_name(a, name));
                }
            }
            Message::ChoosePicture => return Task::perform(crate::appearance::pick_picture("Choose a picture"), Message::Picked),
            Message::Picked(Ok(Some(path))) => {
                if let Some(a) = self.account().cloned() {
                    return self.act("Picture changed.", users::set_icon(a, path.to_string_lossy().into()));
                }
            }
            Message::Picked(Ok(None)) => {}
            Message::Picked(Err(e)) => self.problem = Some(format!("Couldn't open the file chooser: {e}")),
            Message::Admin(i) => {
                if i == 0 && self.account().is_some_and(|a| a.admin) && self.admins() <= 1 {
                    self.problem = Some("This is the only administrator, so it stays one.".into());
                    return Task::none();
                }
                if let Some(a) = self.account().cloned() {
                    return self.act("Account type changed.", users::set_admin(a, i == 1));
                }
            }
            Message::Current(p) => self.current = p,
            Message::Password(p) => self.password = p,
            Message::Again(p) => self.again = p,
            Message::SetPassword => {
                if let Some(problem) = users::password_problem(&self.password, &self.again) {
                    self.problem = Some(problem.into());
                    return Task::none();
                }
                if let Some(a) = self.account().cloned() {
                    if a.me && !a.locked {
                        if self.current.is_empty() {
                            self.problem = Some("Enter your current password too.".into());
                            return Task::none();
                        }
                        let (old, new) = (std::mem::take(&mut self.current), std::mem::take(&mut self.password));
                        self.again.clear();
                        self.busy = true;
                        self.problem = None;
                        self.note = None;
                        return Task::perform(change_own(a, old, new), Message::Done);
                    }
                    let done = if a.me { "Password set." } else { "Password changed. Their saved passwords keep the old one until they open them with it, or start over." };
                    let p = std::mem::take(&mut self.password);
                    self.again.clear();
                    return self.act(done, users::set_password(a, p));
                }
            }
            Message::AskRemove => self.removing = true,
            Message::CancelRemove => self.removing = false,
            Message::Remove(files) => {
                if let Some(a) = self.account().cloned() {
                    self.removing = false;
                    self.selected = None;
                    return self.act("Account removed.", users::delete(a, files));
                }
            }
            Message::OpenAdd => {
                self.adding = true;
                self.selected = None;
                self.new_name.clear();
                self.new_user.clear();
                self.new_user_typed = false;
                self.new_admin = false;
                self.password.clear();
                self.again.clear();
                self.problem = None;
                self.note = None;
            }
            Message::NewName(n) => {
                if !self.new_user_typed {
                    self.new_user = users::user_name_for(&n);
                }
                self.new_name = n;
            }
            Message::NewUser(u) => {
                self.new_user = u;
                self.new_user_typed = true;
            }
            Message::NewAdmin(i) => self.new_admin = i == 1,
            Message::Create => {
                if self.new_name.trim().is_empty() {
                    self.problem = Some("Enter their name.".into());
                    return Task::none();
                }
                if !users::user_name_fits(&self.new_user) {
                    self.problem = Some("The user name should start with a letter and use only a-z, 0-9, - and _.".into());
                    return Task::none();
                }
                if self.accounts.iter().any(|a| a.user_name == self.new_user) {
                    self.problem = Some("That user name is taken.".into());
                    return Task::none();
                }
                if let Some(problem) = users::password_problem(&self.password, &self.again) {
                    self.problem = Some(problem.into());
                    return Task::none();
                }
                let (name, user, admin, password) = (self.new_name.trim().to_string(), self.new_user.clone(), self.new_admin, std::mem::take(&mut self.password));
                self.again.clear();
                self.adding = false;
                return self.act("Account added.", users::create(name, user, admin, password));
            }
            Message::Done(result) => {
                self.busy = false;
                match result {
                    Ok(note) => self.note = Some(note),
                    Err(e) => self.problem = Some(e),
                }
                return self.load();
            }
        }
        Task::none()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let mut page = column![ui::title("Users")].spacing(space::LG);
        if let Some(p) = &self.problem {
            page = page.push(ui::problem(look, p.clone()));
        } else if let Some(n) = self.note {
            page = page.push(ui::note(look, n));
        }
        let mut list = column![].spacing(space::XS);
        for a in &self.accounts {
            let mut detail = if a.admin { "Administrator".to_string() } else { "Standard".to_string() };
            if a.me {
                detail.push_str(" · You");
            }
            if a.locked {
                detail.push_str(" · Can't log in yet");
            }
            let open = Some(a.uid) == self.selected;
            list = list.push(ui::list_item(look, None, a.name().to_string(), Some(detail), Some(avatar(look, a, self.pictures.get(&a.uid), 32.0)), open, Some(Message::Select(a.uid))));
        }
        list = list.push(row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Secondary, "Add account…", Message::OpenAdd)]);
        page = page.push(ui::card(look, list));
        if self.adding {
            page = page.push(ui::card(look, self.add_form(look)));
        } else if let Some(a) = self.account() {
            page = page.push(ui::card(look, self.details(look, a)));
        }
        page.into()
    }

    fn details<'a>(&'a self, look: Look, a: &'a Account) -> Element<'a, Message> {
        let last_admin = a.admin && self.admins() <= 1;
        let renamed = self.name.trim() != a.name() && !self.name.trim().is_empty();
        let mut rename = k::button(look, ButtonKind::Secondary, "Rename", Message::Rename);
        if !renamed || self.busy {
            rename = rename.on_press_maybe(None);
        }
        let mut body = column![
            row![
                avatar(look, a, self.pictures.get(&a.uid), 64.0),
                column![styled(a.name(), type_scale::HEADLINE), ui::note(look, a.user_name.clone())].spacing(2),
                Space::new().width(Length::Fill),
                k::button(look, ButtonKind::Secondary, "Choose picture…", Message::ChoosePicture),
            ]
            .spacing(space::MD)
            .align_y(Alignment::Center),
            ui::labelled(look, "Name", row![container(k::field(look, "Name", &self.name, Message::Name).on_submit(Message::Rename)).width(Length::Fill), rename].spacing(space::SM)),
        ]
        .spacing(space::MD);
        let kind = k::segmented(look, &["Standard", "Administrator"], a.admin as usize, Message::Admin);
        body = body.push(ui::setting(look, "Account type", kind));
        if last_admin {
            body = body.push(ui::note(look, "The only administrator stays one, so someone can always manage this computer."));
        }
        body = body.push(ui::heading(if a.locked { "Set a password" } else { "Change password" }));
        if a.me && !a.locked {
            body = body.push(row![
                container(k::field(look, "Current password", &self.current, Message::Current).secure(true)).width(Length::FillPortion(2)),
                Space::new().width(Length::FillPortion(1)),
            ].spacing(space::SM));
        }
        body = body.push(row![
            container(k::field(look, "New password", &self.password, Message::Password).secure(true)).width(Length::Fill),
            container(k::field(look, "Again", &self.again, Message::Again).secure(true).on_submit(Message::SetPassword)).width(Length::Fill),
            k::button(look, ButtonKind::Secondary, "Change", Message::SetPassword),
        ].spacing(space::SM));
        if !a.me && !last_admin {
            body = body.push(if self.removing {
                column![
                    ui::problem(look, format!("Remove {}'s account?", a.name())),
                    row![
                        Space::new().width(Length::Fill),
                        k::button(look, ButtonKind::Secondary, "Cancel", Message::CancelRemove),
                        k::button(look, ButtonKind::Secondary, "Keep their files", Message::Remove(false)),
                        k::button(look, ButtonKind::Destructive, "Delete their files too", Message::Remove(true)),
                    ]
                    .spacing(space::SM),
                ]
                .spacing(space::SM)
                .into()
            } else {
                Element::from(row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Destructive, "Remove account…", Message::AskRemove)])
            });
        }
        body.into()
    }

    fn add_form(&self, look: Look) -> Element<'_, Message> {
        column![
            ui::heading("Add an account"),
            ui::labelled(look, "Name", k::field(look, "e.g. Ada Lovelace", &self.new_name, Message::NewName)),
            ui::labelled(look, "User name (for logging in and their home folder)", k::field(look, "e.g. ada", &self.new_user, Message::NewUser)),
            ui::setting(look, "Account type", k::segmented(look, &["Standard", "Administrator"], self.new_admin as usize, Message::NewAdmin)),
            row![
                container(ui::labelled(look, "Password", k::field(look, "Password", &self.password, Message::Password).secure(true))).width(Length::Fill),
                container(ui::labelled(look, "Again", k::field(look, "Again", &self.again, Message::Again).secure(true).on_submit(Message::Create))).width(Length::Fill),
            ]
            .spacing(space::SM),
            ui::note(look, "Administrators can install apps, change system settings and manage other accounts."),
            row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Primary, "Add account", Message::Create)],
        ]
        .spacing(space::SM)
        .into()
    }
}

/// Someone's picture, or their initial on the accent colour.
fn avatar<'a, M: 'a>(look: Look, a: &Account, picture: Option<&image::Handle>, size: f32) -> Element<'a, M> {
    match picture {
        Some(handle) => image(handle.clone()).width(size).height(size).content_fit(iced::ContentFit::Cover).border_radius(size / 2.0).into(),
        None => {
            let p = look.theme.palette();
            let fill = p.accent.fill;
            let initial: String = a.name().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            container(styled(initial, if size > 40.0 { type_scale::TITLE_2 } else { type_scale::LABEL }).color(p.accent.on_fill))
                .center(size)
                .style(move |_| container::Style { background: Some(Background::Color(fill)), border: iced::border::rounded(size / 2.0), ..container::Style::default() })
                .into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(uid: u64, name: &str, admin: bool, me: bool) -> Account {
        Account { uid, user_name: name.into(), admin, me, ..Account::default() }
    }

    #[test]
    fn own_password_needs_the_current_one() {
        let mut page = Page::default();
        let _ = page.update(Message::Loaded(Ok(vec![acct(1000, "brasauser", true, true)])));
        let _ = page.update(Message::Password("long enough".into()));
        let _ = page.update(Message::Again("long enough".into()));
        let _ = page.update(Message::SetPassword);
        assert_eq!(page.problem.as_deref(), Some("Enter your current password too."));
        assert!(!page.busy);
        let _ = page.update(Message::Current("old one".into()));
        let _ = page.update(Message::SetPassword);
        assert!(page.busy);
        assert!(page.current.is_empty() && page.password.is_empty());
    }

    #[test]
    fn names_follow_until_typed() {
        let mut page = Page::default();
        let _ = page.update(Message::NewName("Ada Lovelace".into()));
        assert_eq!(page.new_user, "ada");
        let _ = page.update(Message::NewUser("lovelace".into()));
        let _ = page.update(Message::NewName("Ada L".into()));
        assert_eq!(page.new_user, "lovelace");
    }

    #[test]
    fn checks_new_accounts_before_asking() {
        let mut page = Page::default();
        let _ = page.update(Message::Loaded(Ok(vec![acct(1000, "brasauser", true, true)])));
        assert_eq!(page.selected, Some(1000));
        assert_eq!(page.admins(), 1);
        let _ = page.update(Message::OpenAdd);
        let _ = page.update(Message::NewName("Brasa User".into()));
        let _ = page.update(Message::NewUser("brasauser".into()));
        let _ = page.update(Message::Password("long enough".into()));
        let _ = page.update(Message::Again("long enough".into()));
        let _ = page.update(Message::Create);
        assert_eq!(page.problem.as_deref(), Some("That user name is taken."));
        assert!(!page.busy);
    }
}
