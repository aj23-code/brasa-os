//! brasa-polkit-agent: Brasa's polkit authentication agent for the session
//! (see `brasa_services::polkit`). Started with the Brasa session; asks
//! polkitd to send it this session's requests for administrator rights.

use std::collections::HashMap;

use brasa_services::polkit::{Agent, AGENT_PATH, AUTHORITY, AUTHORITY_INTERFACE, AUTHORITY_PATH};
use zbus::zvariant::{OwnedValue, Value};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("brasa-polkit-agent: {e}");
        std::process::exit(1);
    }
    std::future::pending::<()>().await;
}

async fn run() -> zbus::Result<()> {
    let conn = zbus::connection::Builder::system()?.serve_at(AGENT_PATH, Agent::default())?.build().await?;
    let session = brasa_services::system::own_session(&conn).await?;
    let reply = conn
        .call_method(Some("org.freedesktop.login1"), session.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.login1.Session", "Id"))
        .await?;
    let id: OwnedValue = reply.body().deserialize()?;
    let id = String::try_from(id)?;
    let subject = ("unix-session", HashMap::from([("session-id", Value::from(id.as_str()))]));
    let locale = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into());
    conn.call_method(Some(AUTHORITY), AUTHORITY_PATH, Some(AUTHORITY_INTERFACE), "RegisterAuthenticationAgent", &(subject, locale, AGENT_PATH)).await?;
    eprintln!("brasa-polkit-agent: registered for session {id}");
    // Keep the connection (and so the agent) alive.
    std::mem::forget(conn);
    Ok(())
}
