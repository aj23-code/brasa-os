//! brasa-portal: Brasa's xdg-desktop-portal backend. For now it answers the
//! Settings portal from Kindling (dark or light, accent colour, title-bar
//! buttons; see `brasa_services::portal`). xdg-desktop-portal starts it over
//! D-Bus when an app first asks.

use brasa_services::portal;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let settings = portal::Settings { mode: portal::session_mode() };
    let served = async {
        zbus::connection::Builder::session()?.serve_at(portal::PATH, settings)?.name(portal::BUS_NAME)?.build().await
    };
    match served.await {
        Ok(_conn) => std::future::pending::<()>().await,
        Err(e) => {
            eprintln!("brasa-portal: could not serve {}: {e}", portal::BUS_NAME);
            std::process::exit(1);
        }
    }
}
