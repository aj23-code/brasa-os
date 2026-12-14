//! brasa-portal: Brasa's xdg-desktop-portal backend. For now it answers the
//! Settings portal from Kindling and the look chosen in Settings (dark or
//! light, accent colour, title-bar buttons; see `brasa_services::portal`),
//! and tells apps when that look changes. xdg-desktop-portal starts it over
//! D-Bus when an app first asks.

use brasa_services::portal;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // The look chosen in Settings (else the session's), followed while running.
    let mut look = kindling::appearance::Follow::new();
    let settings = portal::Settings { mode: look.current().mode };
    let served = async {
        zbus::connection::Builder::session()?.serve_at(portal::PATH, settings)?.name(portal::BUS_NAME)?.build().await
    };
    match served.await {
        Ok(conn) => loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if let Some(now) = look.changed() {
                if let Err(e) = portal::look_changed(&conn, now.mode).await {
                    eprintln!("brasa-portal: could not announce the new look: {e}");
                }
            }
        },
        Err(e) => {
            eprintln!("brasa-portal: could not serve {}: {e}", portal::BUS_NAME);
            std::process::exit(1);
        }
    }
}
