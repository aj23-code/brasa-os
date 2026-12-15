//! Kindling's colours for apps built with other toolkits, so GTK and Qt apps
//! match Brasa's own. This only makes the text of each file from the tokens;
//! `brasa-portal` writes them (see `brasa_services::app_themes`).
//!
//! - GTK 3 (and GTK 4 apps without libadwaita): the adw-gtk3 theme with
//!   Kindling's colours on top, as a theme of its own ([`gtk3_css`]).
//! - libadwaita: its colour variables, for both modes at once ([`gtk4_css`]).
//! - Qt 5 and 6: a qt5ct/qt6ct colour scheme for the Fusion style
//!   ([`qt_colors`]).
//! - KDE apps (Qt apps that read KDE's colour scheme on top): the colour
//!   groups of `kdeglobals` ([`kde_groups`]).
//!
//! Every colour comes from the tokens. Where a toolkit needs a solid colour and
//! Kindling has a see-through one (control tints, borders), it is laid over the
//! surface it sits on.

use iced::Color;

use crate::tokens::{AccentColor, Mode, Palette};

/// `#rrggbb`, or `rgba(...)` when see-through.
fn css(c: Color) -> String {
    let [r, g, b, a] = c.into_rgba8();
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r}, {g}, {b}, {:.2})", c.a)
    }
}

/// A colour as `[r, g, b, a]`, sRGB 0-1, for toolkits that take plain numbers.
pub fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// `#aarrggbb`, as Qt writes colours.
fn qt(c: Color) -> String {
    let [r, g, b, a] = c.into_rgba8();
    format!("#{a:02x}{r:02x}{g:02x}{b:02x}")
}

/// `top` laid over a solid `bottom`.
fn over(top: Color, bottom: Color) -> Color {
    let a = top.a;
    Color::from_rgb(a * top.r + (1.0 - a) * bottom.r, a * top.g + (1.0 - a) * bottom.g, a * top.b + (1.0 - a) * bottom.b)
}

/// The colours both GTK files name, by libadwaita's names (GTK 3's adw-gtk3
/// uses the same ones with underscores).
fn gtk_colors(p: &Palette) -> Vec<(&'static str, String)> {
    let [base, card, panel, popover] = p.surface;
    let fg = css(p.text.primary);
    vec![
        ("accent-bg-color", css(p.accent.fill)),
        ("accent-fg-color", css(p.accent.on_fill)),
        ("accent-color", css(p.text.link)),
        ("destructive-bg-color", css(p.status.danger_fill)),
        ("destructive-fg-color", css(Color::WHITE)),
        ("destructive-color", css(p.status.danger)),
        ("success-color", css(p.status.success)),
        ("warning-color", css(p.status.warning)),
        ("error-bg-color", css(p.status.danger_fill)),
        ("error-fg-color", css(Color::WHITE)),
        ("error-color", css(p.status.danger)),
        // Pages sit on the base surface, as in Brasa's own windows.
        ("window-bg-color", css(base)),
        ("window-fg-color", fg.clone()),
        ("view-bg-color", css(card)),
        ("view-fg-color", fg.clone()),
        // Title bars match the ones the compositor draws: panel when active,
        // card when not.
        ("headerbar-bg-color", css(panel)),
        ("headerbar-fg-color", fg.clone()),
        ("headerbar-border-color", css(p.text.primary)),
        ("headerbar-backdrop-color", css(card)),
        ("headerbar-shade-color", css(p.shadow)),
        ("headerbar-darker-shade-color", css(p.shadow)),
        ("sidebar-bg-color", css(card)),
        ("sidebar-fg-color", fg.clone()),
        ("sidebar-backdrop-color", css(card)),
        ("sidebar-border-color", css(p.border)),
        ("sidebar-shade-color", css(p.shadow)),
        ("secondary-sidebar-bg-color", css(card)),
        ("secondary-sidebar-fg-color", fg.clone()),
        ("secondary-sidebar-backdrop-color", css(card)),
        ("secondary-sidebar-border-color", css(p.border)),
        ("secondary-sidebar-shade-color", css(p.shadow)),
        ("card-bg-color", css(card)),
        ("card-fg-color", fg.clone()),
        ("card-shade-color", css(p.shadow)),
        ("dialog-bg-color", css(panel)),
        ("dialog-fg-color", fg.clone()),
        ("popover-bg-color", css(popover)),
        ("popover-fg-color", fg.clone()),
        ("popover-shade-color", css(p.shadow)),
        ("thumbnail-bg-color", css(popover)),
        ("thumbnail-fg-color", fg),
        ("shade-color", css(p.shadow)),
    ]
}

/// A GTK 3 theme: adw-gtk3 (`import`, the path of its `gtk.css` for this
/// mode) with Kindling's colours defined after it, so they win. adw-gtk3
/// works out its other colours (selection, window buttons) from these.
pub fn gtk3_css(mode: Mode, accent: AccentColor, import: &str) -> String {
    let p = mode.palette_in(accent);
    let mut out = format!("/* Brasa's GTK theme: adw-gtk3 in Kindling's colours ({}, {}). Written by brasa-portal; changes are replaced. */\n@import url(\"file://{import}\");\n\n", mode.name(), accent.name());
    for (name, value) in gtk_colors(p) {
        out += &format!("@define-color {} {value};\n", name.replace('-', "_"));
    }
    out
}

/// libadwaita's colours for both modes (GTK picks the one matching the
/// colour scheme the portal gives), in one accent colour.
pub fn gtk4_css(accent: AccentColor) -> String {
    let mut out = format!("/* Kindling's colours for libadwaita and GTK 4 apps ({}). Written by brasa-portal; while this line is here, changes are replaced. */\n", accent.name());
    for (mode, query) in [(Mode::Light, "light"), (Mode::Dark, "dark")] {
        out += &format!("\n@media (prefers-color-scheme: {query}) {{\n  :root {{\n");
        for (name, value) in gtk_colors(mode.palette_in(accent)) {
            out += &format!("    --{name}: {value};\n");
        }
        out += "  }\n}\n";
    }
    out
}

/// A qt5ct/qt6ct colour scheme: Qt's palette roles, in Qt's order (Accent
/// last, which Qt 5 ignores).
pub fn qt_colors(mode: Mode, accent: AccentColor) -> String {
    let p = mode.palette_in(accent);
    let [base, card, panel, popover] = p.surface;
    let button = over(p.control, base);
    let roles = |text: Color, highlight: Color| {
        [
            text,                                 // WindowText
            button,                               // Button
            over(p.control_hover, panel),         // Light
            over(p.control, panel),               // Midlight
            over(p.border_strong, base),          // Dark
            over(p.border, base),                 // Mid
            text,                                 // Text
            Color::WHITE,                         // BrightText
            text,                                 // ButtonText
            card,                                 // Base
            base,                                 // Window
            Color { a: 1.0, ..p.shadow },         // Shadow
            highlight,                            // Highlight
            p.accent.on_fill,                     // HighlightedText
            p.text.link,                          // Link
            p.text.link,                          // LinkVisited
            over(p.control, card),                // AlternateBase
            base,                                 // NoRole
            popover,                              // ToolTipBase
            p.text.primary,                       // ToolTipText
            p.text.muted,                         // PlaceholderText
            highlight,                            // Accent
        ]
        .map(qt)
        .join(", ")
    };
    let active = roles(p.text.primary, p.accent.fill);
    let disabled = roles(p.text.disabled, over(p.control_hover, card));
    format!(
        "# Kindling's colours for Qt apps ({}, {}). Written by brasa-portal.\n[ColorScheme]\nactive_colors={active}\ndisabled_colors={disabled}\ninactive_colors={active}\n",
        mode.name(),
        accent.name()
    )
}

/// `r,g,b`, as KDE writes colours (see-through ones laid over `under`).
fn kde(c: Color, under: Color) -> String {
    let [r, g, b, _] = over(c, under).into_rgba8();
    format!("{r},{g},{b}")
}

/// KDE's colour groups (`[Colors:Window]` and the rest, and the title bar
/// colours in `[WM]`) for `kdeglobals` and a `.colors` scheme: KDE apps read
/// these on top of Qt's palette, for list and header backgrounds, "good",
/// "warning" and "bad" text and the like. Each group is its name and its
/// keys, in order.
pub fn kde_groups(mode: Mode, accent: AccentColor) -> Vec<(String, Vec<(&'static str, String)>)> {
    let p = mode.palette_in(accent);
    let [base, card, panel, popover] = p.surface;
    // The text and decoration keys every group has, over a background.
    let common = |bg: Color, alt: Color, fg: Color, inactive: Color, link: Color| {
        vec![
            ("BackgroundAlternate", kde(alt, bg)),
            ("BackgroundNormal", kde(bg, base)),
            ("DecorationFocus", kde(p.accent.fill, bg)),
            ("DecorationHover", kde(p.accent.brand, bg)),
            ("ForegroundActive", kde(link, bg)),
            ("ForegroundInactive", kde(inactive, bg)),
            ("ForegroundLink", kde(link, bg)),
            ("ForegroundNegative", kde(p.status.danger, bg)),
            ("ForegroundNeutral", kde(p.status.warning, bg)),
            ("ForegroundNormal", kde(fg, bg)),
            ("ForegroundPositive", kde(p.status.success, bg)),
            ("ForegroundVisited", kde(link, bg)),
        ]
    };
    let plain = |bg: Color, alt: Color| common(bg, alt, p.text.primary, p.text.secondary, p.text.link);
    let selection = {
        let f = p.accent.on_fill;
        let mut keys = common(p.accent.fill, p.accent.fill_pressed, f, f, f);
        // On the accent, every kind of text is the text-on-accent colour.
        for (key, value) in keys.iter_mut() {
            if key.starts_with("Foreground") {
                *value = kde(f, p.accent.fill);
            }
        }
        keys
    };
    // Complementary areas are the opposite of the page: always dark here,
    // as Brasa's glass panels are.
    let dark = Mode::Dark.palette_in(accent);
    let complementary = common(dark.surface[2], dark.surface[1], dark.text.primary, dark.text.secondary, dark.text.link)
        .into_iter()
        .map(|(k, v)| (k, if k == "BackgroundNormal" { kde(dark.surface[2], dark.surface[0]) } else { v }))
        .collect();
    vec![
        ("Colors:Window".into(), plain(base, card)),
        ("Colors:View".into(), plain(card, over(p.control, card))),
        ("Colors:Button".into(), plain(over(p.control, base), over(p.control_hover, base))),
        ("Colors:Selection".into(), selection),
        ("Colors:Tooltip".into(), plain(popover, panel)),
        ("Colors:Header".into(), plain(panel, card)),
        ("Colors:Header][Inactive".into(), plain(card, base)),
        ("Colors:Complementary".into(), complementary),
        (
            "WM".into(),
            vec![
                ("activeBackground", kde(panel, base)),
                ("activeBlend", kde(p.text.primary, panel)),
                ("activeForeground", kde(p.text.primary, panel)),
                ("inactiveBackground", kde(card, base)),
                ("inactiveBlend", kde(p.text.secondary, card)),
                ("inactiveForeground", kde(p.text.secondary, card)),
            ],
        ),
    ]
}

/// Ember's three tones as Brasa's app icons are drawn (`assets/icons/apps`):
/// glow (amber), brand and fill.
const ICON_EMBER: [&str; 3] = ["#F59F00", "#E8590C", "#C2470A"];

/// A Brasa app icon in another accent colour: ember's glow, brand and fill
/// swapped for the accent's (the coal tile and its rim stay).
pub fn recolour_icon(svg: &str, accent: AccentColor) -> String {
    let p = Mode::Dark.palette_in(accent);
    let hex = |c: Color| {
        let [r, g, b, _] = c.into_rgba8();
        format!("#{r:02X}{g:02X}{b:02X}")
    };
    let to = [hex(p.accent.glow), hex(p.accent.brand), hex(p.accent.fill)];
    let mut out = svg.to_string();
    for (from, to) in ICON_EMBER.iter().zip(to) {
        out = out.replace(from, &to).replace(&from.to_lowercase(), &to);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtk3_imports_then_overrides() {
        let text = gtk3_css(Mode::Dark, AccentColor::Ember, "/x/adw-gtk3-dark/gtk-3.0/gtk.css");
        let import = text.find("@import url(\"file:///x/adw-gtk3-dark/gtk-3.0/gtk.css\")").unwrap();
        let accent = text.find("@define-color accent_bg_color #c2470a;").unwrap();
        assert!(import < accent);
        assert!(text.contains("@define-color window_bg_color #16120f;"));
        assert!(text.contains("@define-color headerbar_bg_color #251f1a;"));
    }

    #[test]
    fn gtk4_has_both_modes() {
        let text = gtk4_css(AccentColor::Blue);
        assert!(text.contains("@media (prefers-color-scheme: dark)"));
        assert!(text.contains("@media (prefers-color-scheme: light)"));
        assert!(text.contains("--window-bg-color: #16120f;"));
        assert!(text.contains("--window-bg-color: #f6f1ec;"));
        assert!(text.contains("--accent-bg-color: #226dd0;"));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
    }

    #[test]
    fn qt_has_every_role() {
        let text = qt_colors(Mode::Light, AccentColor::Ember);
        for key in ["active_colors=", "disabled_colors=", "inactive_colors="] {
            let line = text.lines().find(|l| l.starts_with(key)).unwrap();
            assert_eq!(line.split(", ").count(), 22, "{key}");
        }
        // Window is the base surface, Highlight the accent fill.
        let active: Vec<&str> = text.lines().find(|l| l.starts_with("active_colors=")).unwrap()[14..].split(", ").collect();
        assert_eq!(active[10], "#fff6f1ec");
        assert_eq!(active[12], "#ffc2470a");
    }

    #[test]
    fn kde_groups_are_complete() {
        let groups = kde_groups(Mode::Dark, AccentColor::Ember);
        assert_eq!(groups.len(), 9);
        let window = &groups.iter().find(|(g, _)| g == "Colors:Window").unwrap().1;
        assert_eq!(window.len(), 12);
        assert!(window.contains(&("BackgroundNormal", "22,18,15".to_string())));
        let selection = &groups.iter().find(|(g, _)| g == "Colors:Selection").unwrap().1;
        assert!(selection.contains(&("BackgroundNormal", "194,71,10".to_string())));
        assert!(selection.contains(&("ForegroundNegative", "255,255,255".to_string())));
    }

    #[test]
    fn icons_take_the_accent() {
        let svg = r##"<stop stop-color="#F59F00"/><stop stop-color="#E8590C"/><path fill="#c2470a"/><rect fill="#16120F"/>"##;
        assert_eq!(recolour_icon(svg, AccentColor::Ember).to_uppercase(), svg.to_uppercase());
        let blue = recolour_icon(svg, AccentColor::Blue);
        assert!(blue.contains("#A5ACF4") && blue.contains("#4588E1") && blue.contains("#226DD0"));
        assert!(blue.contains("#16120F"));
        assert!(!blue.contains("#F59F00") && !blue.to_uppercase().contains("#C2470A"));
    }

    #[test]
    fn see_through_colours_stay_see_through_in_css() {
        assert_eq!(css(Color::from_rgba8(0, 0, 0, 0.4)), "rgba(0, 0, 0, 0.40)");
        assert_eq!(qt(Color::from_rgb8(1, 2, 3)), "#ff010203");
    }
}
