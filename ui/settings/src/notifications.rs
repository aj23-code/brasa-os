//! Notifications: a sound with each one or not, and for each app that has
//! sent one, whether its notifications show at all, pop up, or play the
//! sound (the settings file's `[notifications]`). The notification server
//! reads them for each notification, so a change counts straight away. The
//! apps are the ones it remembers (`brasa_services::notifications::apps`).

use iced::widget::column;
use iced::Element;
use kindling::components::{self as k};
use kindling::{space, Look};

use crate::ui;
use services::notifications::{self as server, KnownApp};

#[derive(Clone, Debug)]
pub enum Message {
    Sounds(bool),
    Allowed(String, bool),
    Popups(String, bool),
    Sound(String, bool),
}

pub struct Page {
    choices: config::Notifications,
    apps: Vec<KnownApp>,
    problem: Option<String>,
}

impl Page {
    pub fn load() -> Page {
        let (settings, problem) = config::load_from(&config::path());
        let mut apps = server::apps();
        apps.sort_by_key(|a| name(a).to_lowercase());
        Page { choices: settings.notifications, apps, problem: problem.map(|p| format!("The settings file couldn't be read: {p}")) }
    }

    pub fn update(&mut self, message: Message) {
        let c = &mut self.choices;
        match message {
            Message::Sounds(on) => c.sounds = on,
            Message::Allowed(key, on) => c.apps.entry(key.clone()).or_insert_with(|| config::AppNotifications::default_for(&key)).allowed = on,
            Message::Popups(key, on) => c.apps.entry(key.clone()).or_insert_with(|| config::AppNotifications::default_for(&key)).popups = on,
            Message::Sound(key, on) => c.apps.entry(key.clone()).or_insert_with(|| config::AppNotifications::default_for(&key)).sound = on,
        }
        // An app back to how it starts needs no entry.
        c.apps.retain(|key, a| *a != config::AppNotifications::default_for(key));
        self.problem = save(&self.choices).err();
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let c = &self.choices;
        let general = column![
            ui::setting(look, "Play a sound", k::toggle(look, c.sounds, Message::Sounds)),
            ui::note(look, "Not for low-priority notifications, or while Do not disturb is on (in the bar's notifications menu)."),
        ]
        .spacing(space::SM);
        let mut page = column![ui::title("Notifications"), ui::card(look, general)].spacing(space::LG);

        let mut apps = column![ui::heading("Apps")].spacing(space::SM);
        if self.apps.is_empty() {
            apps = apps.push(ui::note(look, "Apps show here once they send a notification."));
        }
        for app in &self.apps {
            let a = c.app(&app.key);
            let key = app.key.clone();
            apps = apps.push(ui::setting(look, name(app), k::toggle(look, a.allowed, move |on| Message::Allowed(key.clone(), on))));
            if a.allowed {
                let (k1, k2) = (app.key.clone(), app.key.clone());
                let mut details = column![ui::setting(look, "    Pop up", k::toggle(look, a.popups, move |on| Message::Popups(k1.clone(), on)))].spacing(space::SM);
                if c.sounds {
                    details = details.push(ui::setting(look, "    Play the sound", k::toggle(look, a.sound, move |on| Message::Sound(k2.clone(), on))));
                }
                apps = apps.push(details);
            }
        }
        apps = apps.push(ui::note(look, "An app turned off sends nothing. Without pop-ups, its notifications only collect in the notifications menu."));
        page = page.push(ui::card(look, apps));
        if let Some(problem) = &self.problem {
            page = page.push(ui::problem(look, problem.as_str()));
        }
        page.into()
    }
}

/// What to call an app: the name it gives, or its id.
fn name(app: &KnownApp) -> &str {
    if app.name.trim().is_empty() { &app.key } else { &app.name }
}

/// Write the notification choices, keeping everything else in the file.
fn save(choices: &config::Notifications) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        return Err(format!("Not saved, because the settings file couldn't be read: {problem}"));
    }
    settings.notifications = choices.clone();
    config::save_to(&path, &settings).map_err(|e| format!("Not saved: {e}"))
}
