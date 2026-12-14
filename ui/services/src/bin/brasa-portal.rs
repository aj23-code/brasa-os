//! brasa-portal: Brasa's xdg-desktop-portal backend. For now it answers the
//! Settings portal from Kindling and the look chosen in Settings (dark or
//! light, accent colour, GTK theme, title-bar buttons; see
//! `brasa_services::portal`), writes the GTK and Qt theme files for that look
//! (`brasa_services::app_themes`), and tells apps when the look changes.
//! It also tells COSMIC apps when their settings files change, as COSMIC's
//! settings daemon would (`brasa_services::cosmic_settings`). It starts with
//! the session (`brasa-portal.service`), or over D-Bus when an app asks first.

use brasa_services::{cosmic_settings, portal};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // The look chosen in Settings (else the session's), followed while running.
    let mut look = kindling::appearance::Follow::new();
    portal::write_themes(look.current());
    let settings = portal::Settings { look: look.current() };
    let served = async {
        zbus::connection::Builder::session()?.serve_at(portal::PATH, settings)?.name(portal::BUS_NAME)?.build().await
    };
    match served.await {
        Ok(conn) => {
            // COSMIC's settings-change service, unless COSMIC's own daemon has
            // it (a COSMIC session).
            let watches = cosmic_settings::Watches::default();
            let daemon = cosmic_settings::Daemon { watches: watches.clone() };
            let cosmic = async {
                conn.object_server().at(cosmic_settings::PATH, daemon).await?;
                conn.request_name(cosmic_settings::BUS_NAME).await
            };
            if let Err(e) = cosmic.await {
                eprintln!("brasa-portal: not serving {}: {e}", cosmic_settings::BUS_NAME);
            }
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                cosmic_settings::poll(&conn, &watches).await;
                if let Some(now) = look.changed() {
                    if let Err(e) = portal::look_changed(&conn, now).await {
                        eprintln!("brasa-portal: could not announce the new look: {e}");
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("brasa-portal: could not serve {}: {e}", portal::BUS_NAME);
            std::process::exit(1);
        }
    }
}
