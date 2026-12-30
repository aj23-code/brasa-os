//! The bar's tray: icons of apps running in the background (from
//! `services::tray`). Up to [`MAX_SHOWN`] sit in the bar, left of the status
//! icons; the rest, and those the person moved there, go in the drawer, an
//! arrow menu at the tray's left end. Each icon's menu is the app's own,
//! drawn as a Kindling menu, with Brasa's "Move to tray drawer" / "Show in
//! bar" at the end.

use services::tray::{EntryKind, Item, MenuEntry, Status};

use crate::apps::AppIcon;

/// Icons in the bar before the rest go in the drawer.
pub const MAX_SHOWN: usize = 4;

/// The open tray menu: whose, its entries (`None` while being read), and the
/// submenus opened inside it (indices, from the top).
#[derive(Clone, Debug)]
pub struct Menu {
    pub key: String,
    pub entries: Option<Vec<MenuEntry>>,
    pub trail: Vec<usize>,
}

impl Menu {
    pub fn new(key: String) -> Self {
        Menu { key, entries: None, trail: Vec::new() }
    }

    /// The entries of the submenu being looked at, and its title (for "Back").
    pub fn level(&self) -> Option<(&[MenuEntry], Option<&str>)> {
        let mut entries = self.entries.as_deref()?;
        let mut title = None;
        for &i in &self.trail {
            let e = entries.get(i)?;
            title = Some(e.label.as_str());
            entries = &e.children;
        }
        Some((entries, title))
    }
}

/// Which icons sit in the bar and which in the drawer (indices into `items`,
/// in order). Asking for attention always puts an icon in the bar.
pub fn split(items: &[Item], drawer: &[String]) -> (Vec<usize>, Vec<usize>) {
    let mut shown = Vec::new();
    let mut tucked = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let wants_bar = item.status == Status::NeedsAttention || (item.status == Status::Active && !drawer.contains(&item.key()));
        if wants_bar && (shown.len() < MAX_SHOWN || item.status == Status::NeedsAttention) {
            shown.push(i);
        } else {
            tucked.push(i);
        }
    }
    (shown, tucked)
}

/// An icon's picture: by name (the theme, or the app's own folder), else the
/// pixels it sent.
pub fn icon(item: &Item, dark: bool) -> AppIcon {
    match crate::apps::tray_icon(&item.icon_name, &item.theme_path, dark) {
        AppIcon::Missing => match &item.pixmap {
            Some(p) => AppIcon::Pixels(iced::widget::image::Handle::from_rgba(p.width, p.height, (*p.rgba).clone())),
            None => AppIcon::Missing,
        },
        found => found,
    }
}

/// Whether a click should open the menu rather than tell the app.
pub fn click_opens_menu(item: &Item) -> bool {
    item.item_is_menu && item.menu.is_some()
}

/// Entries worth drawing: no separators at the start or end, nor two in a row.
pub fn tidy(entries: &[MenuEntry]) -> Vec<(usize, &MenuEntry)> {
    let mut out: Vec<(usize, &MenuEntry)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let sep = e.kind == EntryKind::Separator;
        if sep && out.last().is_none_or(|(_, l)| l.kind == EntryKind::Separator) {
            continue;
        }
        out.push((i, e));
    }
    while out.last().is_some_and(|(_, l)| l.kind == EntryKind::Separator) {
        out.pop();
    }
    out
}

/// Keep an icon in the drawer, or put it back in the bar.
pub fn save_drawer(key: &str, in_drawer: bool) {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        eprintln!("kindling: not saving the tray: {problem}");
        return;
    }
    let drawer = &mut settings.tray.drawer;
    drawer.retain(|k| k != key);
    if in_drawer {
        drawer.push(key.to_string());
    }
    if let Err(e) = config::save_to(&path, &settings) {
        eprintln!("kindling: could not save the tray: {e}");
    }
}

pub fn drawer() -> Vec<String> {
    config::load_from(&config::path()).0.tray.drawer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, status: Status) -> Item {
        Item {
            service: String::new(),
            path: String::new(),
            program: "app".into(),
            id: id.into(),
            title: String::new(),
            status,
            icon_name: String::new(),
            theme_path: String::new(),
            pixmap: None,
            menu: None,
            item_is_menu: false,
        }
    }

    #[test]
    fn crowded_trays_overflow_into_the_drawer() {
        let items: Vec<Item> = (0..6).map(|i| item(&i.to_string(), Status::Active)).collect();
        assert_eq!(split(&items, &[]), (vec![0, 1, 2, 3], vec![4, 5]));
        // Moved to the drawer: the next one takes its place in the bar.
        assert_eq!(split(&items, &["app/1".into()]), (vec![0, 2, 3, 4], vec![1, 5]));
    }

    #[test]
    fn passive_icons_wait_and_attention_shows() {
        let items = vec![item("a", Status::Passive), item("b", Status::NeedsAttention), item("c", Status::Active)];
        assert_eq!(split(&items, &["app/b".into()]), (vec![1, 2], vec![0]));
    }

    #[test]
    fn menus_lose_stray_separators() {
        let e = |kind| MenuEntry { id: 0, label: String::new(), enabled: true, kind, children: Vec::new() };
        let entries = vec![e(EntryKind::Separator), e(EntryKind::Normal), e(EntryKind::Separator), e(EntryKind::Separator), e(EntryKind::Normal), e(EntryKind::Separator)];
        assert_eq!(tidy(&entries).iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![1, 2, 4]);
    }
}
